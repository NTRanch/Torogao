//! The estate's in-crate anime face detector: the
//! gated `anime-face-yolov3` artefact (Darknet-53 +
//! YOLOv3, converted from the mmdetection checkpoint of
//! record) run on CPU through candle, following the
//! mmdetection test pipeline of record: letterbox to
//! 608x608 keeping aspect, pad bottom/right with 128,
//! decode per level (sigmoid centre, exp size times
//! anchor), objectness-prefilter, class-times-objectness
//! scoring, NMS at IoU 0.45, at most 100 detections.
//!
//! The network wiring was pinned against the upstream
//! mmdetection v2.28.2 sources the artefact's header
//! names (Darknet backbone, YOLOV3Neck, YOLOV3Head):
//! the neck's upsample path taps each detection block's
//! full five-conv output. The decode and NMS halves are
//! pure functions over plain buffers, unit-tested on
//! synthetic prediction tensors; the network half is
//! exercised end-to-end by the lane's planted controls.
//!
//! CPU-only by design: detection is one bounded pass
//! per image (608x608 in, at most 100 boxes out) and
//! never contends with the diffusion run for the GPU.

use std::collections::HashMap;
use std::path::Path;

use candle_core::{DType, Device, Tensor};

use crate::detail::FaceBox;
use crate::error::{GraphError, Result};

/// The detector's fixed input side, in pixels.
pub const INPUT_SIZE: u32 = 608;

/// Batch-norm epsilon, the PyTorch default the
/// checkpoint was trained and converted under.
const BN_EPS: f64 = 1e-5;

/// LeakyReLU negative slope, from the architecture
/// config of record.
const LEAKY_SLOPE: f64 = 0.1;

/// Objectness prefilter: candidates below this never
/// reach scoring (the pipeline-of-record's conf_thr).
const CONF_FLOOR: f32 = 0.005;

/// Score floor: class-times-objectness below this is
/// dropped before NMS (the pipeline's score_thr).
const SCORE_FLOOR: f32 = 0.05;

/// NMS IoU threshold of record.
const NMS_IOU: f32 = 0.45;

/// Hard cap on detections per image.
const MAX_DETECTIONS: usize = 100;

/// Feature strides per level, coarse to fine.
const STRIDES: [u32; 3] = [32, 16, 8];

/// Anchor (width, height) pairs per level, in input
/// pixels, from the architecture config of record.
const ANCHORS: [[(f32, f32); 3]; 3] = [
    [(116.0, 90.0), (156.0, 198.0), (373.0, 326.0)],
    [(30.0, 61.0), (62.0, 45.0), (59.0, 119.0)],
    [(10.0, 13.0), (16.0, 30.0), (33.0, 23.0)],
];

/// The loaded detector: its weights, resident on CPU.
/// One instance is cached per executor; the artefact
/// is 246 MB of f32 and loads in seconds, and the pass
/// runs at most once per FaceDetail node evaluation.
pub struct FaceDetector {
    weights: HashMap<String, Tensor>,
}

impl FaceDetector {
    /// Load the detector artefact (a safetensors file)
    /// onto the CPU, converting any non-f32 tensor to
    /// f32. Refuses a file that lacks the architecture's
    /// sentinel tensors.
    ///
    /// # Errors
    /// Returns the candle error for an unreadable or
    /// malformed file, and a `registry` error naming the
    /// artefact when a sentinel tensor is absent.
    pub fn load(path: &Path) -> Result<Self> {
        let raw = candle_core::safetensors::load(path, &Device::Cpu)?;
        let mut weights = HashMap::with_capacity(raw.len());
        for (name, tensor) in raw {
            let tensor = if tensor.dtype() == DType::F32 {
                tensor
            } else {
                tensor.to_dtype(DType::F32)?
            };
            weights.insert(name, tensor);
        }
        for sentinel in [
            "backbone.conv1.conv.weight",
            "bbox_head.convs_pred.2.weight",
        ] {
            if !weights.contains_key(sentinel) {
                return Err(GraphError::Registry {
                    artefact: "anime-face-yolov3".into(),
                    detail: format!("detector weights lack sentinel tensor {sentinel}"),
                });
            }
        }
        Ok(Self { weights })
    }

    /// Detect faces in an RGB image. Returns boxes in
    /// source-image pixels, unsorted (the caller applies
    /// its own threshold and the deterministic processing
    /// order of [`crate::detail::sort_faces`]).
    ///
    /// # Errors
    /// Returns a typed error when the image buffer does
    /// not match its dimensions, or a candle error when
    /// the network forward fails.
    pub fn detect(&self, rgb: &[u8], width: u32, height: u32) -> Result<Vec<FaceBox>> {
        let (input, scale) = letterbox(rgb, width, height)?;
        let (c3, c4, c5) = backbone(&self.weights, &input)?;
        let (o1, o2, o3) = neck(&self.weights, &c3, &c4, &c5)?;
        let mut candidates = Vec::new();
        for (level, feat) in [o1, o2, o3].iter().enumerate() {
            let pred = head(&self.weights, level, feat)?;
            let (_, _, rows, cols) = pred.dims4()?;
            let data = pred.flatten_all()?.to_vec1::<f32>()?;
            candidates.extend(decode_level(
                &data,
                rows,
                cols,
                STRIDES[level],
                &ANCHORS[level],
            ));
        }
        let kept = nms(candidates, NMS_IOU, MAX_DETECTIONS);
        let image_w = width as f32;
        let image_h = height as f32;
        Ok(kept
            .iter()
            .filter_map(|b| {
                let mapped = FaceBox {
                    x0: (b.x0 / scale).clamp(0.0, image_w),
                    y0: (b.y0 / scale).clamp(0.0, image_h),
                    x1: (b.x1 / scale).clamp(0.0, image_w),
                    y1: (b.y1 / scale).clamp(0.0, image_h),
                    score: b.score,
                };
                (mapped.x1 > mapped.x0 && mapped.y1 > mapped.y0).then_some(mapped)
            })
            .collect())
    }
}

/// Look up one weight tensor by its artefact name.
fn weight<'w>(weights: &'w HashMap<String, Tensor>, name: &str) -> Result<&'w Tensor> {
    weights.get(name).ok_or_else(|| GraphError::Registry {
        artefact: "anime-face-yolov3".into(),
        detail: format!("detector weights lack tensor {name}"),
    })
}

/// LeakyReLU with the architecture's slope, expressed
/// as relu(x) - slope * relu(-x): exact, branch-free,
/// and free of comparison ops.
fn leaky(x: &Tensor) -> Result<Tensor> {
    let positive = x.relu()?;
    let negative = x.neg()?.relu()? * LEAKY_SLOPE;
    Ok((positive - negative)?)
}

/// One ConvModule of record: convolution, batch-norm
/// in inference form, LeakyReLU. `stride` is 1 or 2;
/// padding is 1 for 3x3 kernels, 0 for 1x1 (the caller
/// passes it explicitly so the call sites read as the
/// architecture reads).
fn conv_bn(
    weights: &HashMap<String, Tensor>,
    prefix: &str,
    x: &Tensor,
    stride: usize,
    padding: usize,
) -> Result<Tensor> {
    let conv_weight = weight(weights, &format!("{prefix}.conv.weight"))?;
    let y = x.conv2d(conv_weight, padding, stride, 1, 1)?;
    let channels = y.dim(1)?;
    let shape = (1, channels, 1, 1);
    let gamma = weight(weights, &format!("{prefix}.bn.weight"))?.reshape(shape)?;
    let beta = weight(weights, &format!("{prefix}.bn.bias"))?.reshape(shape)?;
    let mean = weight(weights, &format!("{prefix}.bn.running_mean"))?.reshape(shape)?;
    let var = weight(weights, &format!("{prefix}.bn.running_var"))?.reshape(shape)?;
    let denom = var.affine(1.0, BN_EPS)?.sqrt()?;
    let scale = (&gamma / &denom)?;
    let y = y
        .broadcast_sub(&mean)?
        .broadcast_mul(&scale)?
        .broadcast_add(&beta)?;
    leaky(&y)
}

/// One plain convolution with bias (the head's
/// prediction layers): no norm, no activation.
fn conv_raw(weights: &HashMap<String, Tensor>, prefix: &str, x: &Tensor) -> Result<Tensor> {
    let conv_weight = weight(weights, &format!("{prefix}.weight"))?;
    let bias = weight(weights, &format!("{prefix}.bias"))?;
    let channels = conv_weight.dim(0)?;
    let y = x.conv2d(conv_weight, 0, 1, 1, 1)?;
    Ok(y.broadcast_add(&bias.reshape((1, channels, 1, 1))?)?)
}

/// One residual unit: 1x1 reduce, 3x3 restore, skip add.
fn res_unit(weights: &HashMap<String, Tensor>, prefix: &str, x: &Tensor) -> Result<Tensor> {
    let y = conv_bn(weights, &format!("{prefix}.conv1"), x, 1, 0)?;
    let y = conv_bn(weights, &format!("{prefix}.conv2"), &y, 1, 1)?;
    Ok((x + &y)?)
}

/// One backbone stage: a stride-2 downsample conv then
/// `units` residual units.
fn res_layer(
    weights: &HashMap<String, Tensor>,
    prefix: &str,
    x: &Tensor,
    units: usize,
) -> Result<Tensor> {
    let mut y = conv_bn(weights, &format!("{prefix}.conv"), x, 2, 1)?;
    for i in 1..=units {
        y = res_unit(weights, &format!("{prefix}.res{i}"), &y)?;
    }
    Ok(y)
}

/// The Darknet-53 backbone: returns the stride-8,
/// stride-16, and stride-32 features the neck consumes.
fn backbone(weights: &HashMap<String, Tensor>, x: &Tensor) -> Result<(Tensor, Tensor, Tensor)> {
    let x = conv_bn(weights, "backbone.conv1", x, 1, 1)?;
    let x = res_layer(weights, "backbone.conv_res_block1", &x, 1)?;
    let x = res_layer(weights, "backbone.conv_res_block2", &x, 2)?;
    let c3 = res_layer(weights, "backbone.conv_res_block3", &x, 8)?;
    let c4 = res_layer(weights, "backbone.conv_res_block4", &c3, 8)?;
    let c5 = res_layer(weights, "backbone.conv_res_block5", &c4, 4)?;
    Ok((c3, c4, c5))
}

/// One neck detection block: the five-conv sequence
/// (1x1, 3x3, 1x1, 3x3, 1x1).
fn detect_block(weights: &HashMap<String, Tensor>, prefix: &str, x: &Tensor) -> Result<Tensor> {
    let y = conv_bn(weights, &format!("{prefix}.conv1"), x, 1, 0)?;
    let y = conv_bn(weights, &format!("{prefix}.conv2"), &y, 1, 1)?;
    let y = conv_bn(weights, &format!("{prefix}.conv3"), &y, 1, 0)?;
    let y = conv_bn(weights, &format!("{prefix}.conv4"), &y, 1, 1)?;
    conv_bn(weights, &format!("{prefix}.conv5"), &y, 1, 0)
}

/// The YOLOv3 neck: detection blocks from the deepest
/// feature up, each shallower level fed by a 1x1 conv,
/// nearest-neighbour upsample, and concatenation with
/// the matching backbone feature. Returns the three
/// level features in stride order (32, 16, 8).
fn neck(
    weights: &HashMap<String, Tensor>,
    c3: &Tensor,
    c4: &Tensor,
    c5: &Tensor,
) -> Result<(Tensor, Tensor, Tensor)> {
    let out1 = detect_block(weights, "neck.detect1", c5)?;
    let up = conv_bn(weights, "neck.conv1", &out1, 1, 0)?
        .upsample_nearest2d(c4.dim(2)? * 2, c4.dim(3)? * 2)?;
    let cat = Tensor::cat(&[&up, c4], 1)?;
    let out2 = detect_block(weights, "neck.detect2", &cat)?;
    let up2 = conv_bn(weights, "neck.conv2", &out2, 1, 0)?
        .upsample_nearest2d(c3.dim(2)? * 2, c3.dim(3)? * 2)?;
    let cat2 = Tensor::cat(&[&up2, c3], 1)?;
    let out3 = detect_block(weights, "neck.detect3", &cat2)?;
    Ok((out1, out2, out3))
}

/// One head level: the 3x3 bridge ConvModule then the
/// 1x1 prediction conv (3 anchors x 6 attributes).
fn head(weights: &HashMap<String, Tensor>, level: usize, feat: &Tensor) -> Result<Tensor> {
    let y = conv_bn(
        weights,
        &format!("bbox_head.convs_bridge.{level}"),
        feat,
        1,
        1,
    )?;
    conv_raw(weights, &format!("bbox_head.convs_pred.{level}"), &y)
}

/// Letterbox an RGB image into the detector's
/// 608x608 input tensor: resize keeping aspect (the
/// longer side lands on 608), paste at the top-left of
/// a 128-filled canvas, scale to [0, 1] in CHW order.
/// Returns the tensor and the resize scale (divide
/// canvas coordinates by it to return to image space).
fn letterbox(rgb: &[u8], width: u32, height: u32) -> Result<(Tensor, f32)> {
    let img =
        image::RgbImage::from_raw(width, height, rgb.to_vec()).ok_or_else(|| GraphError::Io {
            what: "detector input image".into(),
            detail: "buffer size mismatch".into(),
        })?;
    let scale = INPUT_SIZE as f32 / width.max(height) as f32;
    let new_w = ((f64::from(width) * f64::from(scale)).round() as u32).max(1);
    let new_h = ((f64::from(height) * f64::from(scale)).round() as u32).max(1);
    let resized =
        image::imageops::resize(&img, new_w, new_h, image::imageops::FilterType::Triangle);
    let size = INPUT_SIZE as usize;
    let mut canvas = vec![128u8; size * size * 3];
    let raw = resized.into_raw();
    let row_bytes = new_w as usize * 3;
    for row in 0..new_h as usize {
        let dst = row * size * 3;
        canvas[dst..dst + row_bytes].copy_from_slice(&raw[row * row_bytes..(row + 1) * row_bytes]);
    }
    let mut chw = vec![0f32; 3 * size * size];
    for px in 0..size * size {
        for c in 0..3 {
            chw[c * size * size + px] = f32::from(canvas[px * 3 + c]) / 255.0;
        }
    }
    let tensor = Tensor::from_vec(chw, (1, 3, size, size), &Device::Cpu)?;
    Ok((tensor, scale))
}

/// The logistic function, on plain floats.
fn sigmoid(v: f32) -> f32 {
    1.0 / (1.0 + (-v).exp())
}

/// Decode one level's raw prediction tensor (channel-
/// major, 18 channels = 3 anchors x [tx, ty, tw, th,
/// objectness, class]) into canvas-space boxes,
/// applying the objectness prefilter and the score
/// floor. Pure: the same buffer always yields the same
/// candidates in the same (row, column, anchor) order.
pub fn decode_level(
    pred: &[f32],
    rows: usize,
    cols: usize,
    stride: u32,
    anchors: &[(f32, f32); 3],
) -> Vec<FaceBox> {
    let cells = rows * cols;
    let mut out = Vec::new();
    for gy in 0..rows {
        for gx in 0..cols {
            for (a, &(anchor_w, anchor_h)) in anchors.iter().enumerate() {
                let at = |k: usize| pred[(a * 6 + k) * cells + gy * cols + gx];
                let objectness = sigmoid(at(4));
                if objectness < CONF_FLOOR {
                    continue;
                }
                let score = objectness * sigmoid(at(5));
                if score < SCORE_FLOOR {
                    continue;
                }
                let centre_x = (sigmoid(at(0)) + gx as f32) * stride as f32;
                let centre_y = (sigmoid(at(1)) + gy as f32) * stride as f32;
                let w = at(2).exp() * anchor_w;
                let h = at(3).exp() * anchor_h;
                out.push(FaceBox {
                    x0: (centre_x - w / 2.0).clamp(0.0, INPUT_SIZE as f32),
                    y0: (centre_y - h / 2.0).clamp(0.0, INPUT_SIZE as f32),
                    x1: (centre_x + w / 2.0).clamp(0.0, INPUT_SIZE as f32),
                    y1: (centre_y + h / 2.0).clamp(0.0, INPUT_SIZE as f32),
                    score,
                });
            }
        }
    }
    out
}

/// Intersection-over-union of two boxes.
fn iou(a: &FaceBox, b: &FaceBox) -> f32 {
    let x0 = a.x0.max(b.x0);
    let y0 = a.y0.max(b.y0);
    let x1 = a.x1.min(b.x1);
    let y1 = a.y1.min(b.y1);
    let inter = (x1 - x0).max(0.0) * (y1 - y0).max(0.0);
    let area_a = (a.x1 - a.x0).max(0.0) * (a.y1 - a.y0).max(0.0);
    let area_b = (b.x1 - b.x0).max(0.0) * (b.y1 - b.y0).max(0.0);
    let union = area_a + area_b - inter;
    if union <= 0.0 { 0.0 } else { inter / union }
}

/// Greedy non-maximum suppression: keep boxes in
/// descending score order, suppressing any later box
/// whose IoU with a kept box exceeds `iou_threshold`,
/// and stop at `max` kept boxes. Pure and
/// deterministic: score ties keep emission order
/// (the sort is stable).
pub fn nms(mut boxes: Vec<FaceBox>, iou_threshold: f32, max: usize) -> Vec<FaceBox> {
    boxes.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut kept: Vec<FaceBox> = Vec::new();
    for candidate in boxes {
        if kept.len() >= max {
            break;
        }
        if kept.iter().all(|k| iou(k, &candidate) <= iou_threshold) {
            kept.push(candidate);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::{INPUT_SIZE, decode_level, nms};
    use crate::detail::FaceBox;

    fn blank_pred(rows: usize, cols: usize) -> Vec<f32> {
        // Every logit deeply negative: sigmoid ~ 0, so
        // no candidate can pass the prefilters.
        vec![-20.0; 18 * rows * cols]
    }

    #[test]
    fn decode_level_finds_a_planted_cell() {
        // One hot cell at (gy=2, gx=3), anchor 1 of the
        // stride-16 level: centre ((3.5)*16, (2.5)*16),
        // size = anchor (62, 45), score ~ 1.
        let (rows, cols) = (4, 5);
        let mut pred = blank_pred(rows, cols);
        let cells = rows * cols;
        let set = |pred: &mut Vec<f32>, k: usize, v: f32| {
            pred[(6 + k) * cells + 2 * cols + 3] = v;
        };
        set(&mut pred, 0, 0.0);
        set(&mut pred, 1, 0.0);
        set(&mut pred, 2, 0.0);
        set(&mut pred, 3, 0.0);
        set(&mut pred, 4, 10.0);
        set(&mut pred, 5, 10.0);
        let anchors = [(30.0, 61.0), (62.0, 45.0), (59.0, 119.0)];
        let found = decode_level(&pred, rows, cols, 16, &anchors);
        assert_eq!(found.len(), 1);
        let b = found[0];
        assert!((b.x0 - (56.0 - 31.0)).abs() < 0.01);
        assert!((b.y0 - (40.0 - 22.5)).abs() < 0.01);
        assert!((b.x1 - (56.0 + 31.0)).abs() < 0.01);
        assert!((b.y1 - (40.0 + 22.5)).abs() < 0.01);
        assert!(b.score > 0.99);
    }

    #[test]
    fn decode_level_empty_prediction_yields_nothing() {
        let pred = blank_pred(19, 19);
        let anchors = [(116.0, 90.0), (156.0, 198.0), (373.0, 326.0)];
        assert!(decode_level(&pred, 19, 19, 32, &anchors).is_empty());
    }

    #[test]
    fn nms_suppresses_overlap_and_keeps_disjoint() {
        let a = FaceBox {
            x0: 0.0,
            y0: 0.0,
            x1: 100.0,
            y1: 100.0,
            score: 0.9,
        };
        let near_a = FaceBox {
            x0: 5.0,
            y0: 5.0,
            x1: 105.0,
            y1: 105.0,
            score: 0.8,
        };
        let far = FaceBox {
            x0: 300.0,
            y0: 300.0,
            x1: 400.0,
            y1: 400.0,
            score: 0.7,
        };
        let kept = nms(vec![a, near_a, far], 0.45, 100);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].score, 0.9);
        assert_eq!(kept[1].score, 0.7);
        // The input size constant is the pipeline's.
        assert_eq!(INPUT_SIZE, 608);
    }
}
