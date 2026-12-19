//! The face-detail pass's pure geometry: crop planning
//! around a detected face box, the crop/resize moves
//! between source, run, and patch sizes, and the
//! feathered composite that pastes a re-diffused crop
//! back into the source image.
//!
//! No tensors, no model state, no IO beyond the `image`
//! crate's in-memory resampling: every function here is
//! deterministic math over plain RGB buffers, so the
//! whole surface is unit-tested without any weights.
//! The executor ([`crate::exec`]) owns the diffusion;
//! this module owns where it happens and how the result
//! lands back.

/// One detected face box in source-image pixels, plus
/// the detector score that produced it. Coordinates are
/// continuous (the detector works in float space);
/// [`plan_crop`] is where they become integer pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceBox {
    /// Left edge, pixels from the image's left edge.
    pub x0: f32,
    /// Top edge, pixels from the image's top edge.
    pub y0: f32,
    /// Right edge, pixels from the image's left edge.
    pub x1: f32,
    /// Bottom edge, pixels from the image's top edge.
    pub y1: f32,
    /// Detector confidence, in [0, 1].
    pub score: f32,
}

/// A planned crop: the source rectangle to cut, and the
/// dimensions the crop is resized to for the
/// re-diffusion run. The run's output is resized back
/// to the source rectangle before compositing, so a
/// plan fully determines one face's pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropPlan {
    /// Source rectangle's left edge, in pixels.
    pub x0: u32,
    /// Source rectangle's top edge, in pixels.
    pub y0: u32,
    /// Source rectangle's width, in pixels (a multiple
    /// of 8, at least 64).
    pub width: u32,
    /// Source rectangle's height, in pixels (a multiple
    /// of 8, at least 64).
    pub height: u32,
    /// Run width the crop is resized to (a multiple of
    /// 8).
    pub run_width: u32,
    /// Run height the crop is resized to (a multiple of
    /// 8).
    pub run_height: u32,
}

/// The smallest crop side the pass will re-diffuse.
/// Below this the VAE latent is under 8x8 and the pass
/// would spend a full sampling run inventing detail
/// the source does not constrain.
pub const MIN_CROP_SIDE: u32 = 64;

/// Order faces for processing: highest score first,
/// ties broken top-to-bottom then left-to-right, so the
/// per-face seed assignment (seed + index) is a pure
/// function of the detection set, never of the
/// detector's emission order.
pub fn sort_faces(faces: &mut [FaceBox]) {
    faces.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.y0.partial_cmp(&b.y0).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.x0.partial_cmp(&b.x0).unwrap_or(std::cmp::Ordering::Equal))
    });
}

/// Plan one face's crop: expand the box by `margin` on
/// every side (a fraction of the box's own size), clamp
/// to the image, snap the size down to a multiple of 8
/// keeping the top-left anchor, and choose run
/// dimensions whose longer side is `target` when the
/// crop is smaller than that (crops already at or above
/// target run at native size, snapped).
///
/// Returns `None` when the box is degenerate, lies
/// wholly outside the image, or the snapped crop falls
/// below [`MIN_CROP_SIDE`] on either side — the caller
/// skips such a face rather than running a meaningless
/// pass.
pub fn plan_crop(
    face: &FaceBox,
    image_width: u32,
    image_height: u32,
    margin: f32,
    target: u32,
) -> Option<CropPlan> {
    let face_w = face.x1 - face.x0;
    let face_h = face.y1 - face.y0;
    // Strictly positive, NaN included in the refusal:
    // a NaN side is not greater than zero.
    let positive = |v: f32| v.partial_cmp(&0.0) == Some(std::cmp::Ordering::Greater);
    if !positive(face_w) || !positive(face_h) || image_width < 8 || image_height < 8 {
        return None;
    }
    let grow = 1.0 + 2.0 * margin;
    let centre_x = (face.x0 + face.x1) / 2.0;
    let centre_y = (face.y0 + face.y1) / 2.0;
    let raw_x0 = (centre_x - face_w * grow / 2.0).floor() as i64;
    let raw_y0 = (centre_y - face_h * grow / 2.0).floor() as i64;
    let raw_x1 = (centre_x + face_w * grow / 2.0).ceil() as i64;
    let raw_y1 = (centre_y + face_h * grow / 2.0).ceil() as i64;
    let x0 = raw_x0.clamp(0, i64::from(image_width));
    let y0 = raw_y0.clamp(0, i64::from(image_height));
    let x1 = raw_x1.clamp(0, i64::from(image_width));
    let y1 = raw_y1.clamp(0, i64::from(image_height));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    // Both differences are in [1, 2^32), so the i64
    // division and the u32 cast cannot wrap.
    let width = ((x1 - x0) / 8 * 8) as u32;
    let height = ((y1 - y0) / 8 * 8) as u32;
    if width < MIN_CROP_SIDE || height < MIN_CROP_SIDE {
        return None;
    }
    let longer = width.max(height);
    let (run_width, run_height) = if longer >= target {
        (width, height)
    } else {
        let scale = f64::from(target) / f64::from(longer);
        (snap8_scaled(width, scale), snap8_scaled(height, scale))
    };
    Some(CropPlan {
        x0: x0 as u32,
        y0: y0 as u32,
        width,
        height,
        run_width,
        run_height,
    })
}

/// Scale a side by `scale` and snap to the nearest
/// multiple of 8, at least 8. Used only for the upscale
/// branch of [`plan_crop`], where the result is bounded
/// by the node's `crop_target` literal (at most 4096).
fn snap8_scaled(side: u32, scale: f64) -> u32 {
    let scaled = (f64::from(side) * scale / 8.0).round() as u32;
    scaled.max(1) * 8
}

/// The composite weight of a patch pixel whose
/// distance to the nearest crop edge is `d` pixels:
/// a smoothstep ramp from the edge inward over
/// `feather_px` pixels. `feather_px` 0 is a hard seam
/// (weight 1 everywhere). The border pixel itself
/// (d = 0) keeps weight 1/(feather+1) smoothed, so the
/// patch always contributes at its own edge.
pub fn feather_alpha(d: f32, feather_px: u32) -> f32 {
    if feather_px == 0 {
        return 1.0;
    }
    let t = ((d + 1.0) / (feather_px as f32 + 1.0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Cut `plan`'s source rectangle out of an RGB image
/// and resize it to the plan's run dimensions
/// (Lanczos3, the crate's one resampling filter).
/// Returns `None` only when the buffer does not match
/// the stated dimensions — a producer invariant the
/// caller turns into a typed error.
pub fn crop_resize(
    rgb: &[u8],
    image_width: u32,
    image_height: u32,
    plan: &CropPlan,
) -> Option<Vec<u8>> {
    let img = image::RgbImage::from_raw(image_width, image_height, rgb.to_vec())?;
    let crop =
        image::imageops::crop_imm(&img, plan.x0, plan.y0, plan.width, plan.height).to_image();
    if plan.run_width == plan.width && plan.run_height == plan.height {
        return Some(crop.into_raw());
    }
    let resized = image::imageops::resize(
        &crop,
        plan.run_width,
        plan.run_height,
        image::imageops::FilterType::Lanczos3,
    );
    Some(resized.into_raw())
}

/// Resize an RGB buffer to target dimensions
/// (Lanczos3); a same-size request returns a plain
/// copy, so the common VAE round-trip case is exact.
pub fn resize_rgb(
    rgb: &[u8],
    width: u32,
    height: u32,
    target_width: u32,
    target_height: u32,
) -> Option<Vec<u8>> {
    if width == target_width && height == target_height {
        return Some(rgb.to_vec());
    }
    let img = image::RgbImage::from_raw(width, height, rgb.to_vec())?;
    let resized = image::imageops::resize(
        &img,
        target_width,
        target_height,
        image::imageops::FilterType::Lanczos3,
    );
    Some(resized.into_raw())
}

/// Composite a patch (exactly `plan.width` by
/// `plan.height`) into `base` at the plan's source
/// rectangle, blended by [`feather_alpha`] on each
/// pixel's distance to the rectangle's edge. Channel
/// math is f32 with round-to-nearest on store; the
/// function is a pure function of its inputs.
pub fn composite(
    base: &mut [u8],
    base_width: u32,
    base_height: u32,
    patch: &[u8],
    plan: &CropPlan,
    feather_px: u32,
) {
    debug_assert_eq!(
        base.len(),
        (base_width * base_height * 3) as usize,
        "base buffer must match its dimensions"
    );
    debug_assert_eq!(
        patch.len(),
        (plan.width * plan.height * 3) as usize,
        "patch buffer must match the plan"
    );
    for py in 0..plan.height {
        for px in 0..plan.width {
            let d = px
                .min(py)
                .min(plan.width - 1 - px)
                .min(plan.height - 1 - py) as f32;
            let a = feather_alpha(d, feather_px);
            if a <= 0.0 {
                continue;
            }
            let base_idx = (((plan.y0 + py) * base_width + (plan.x0 + px)) * 3) as usize;
            let patch_idx = ((py * plan.width + px) * 3) as usize;
            for c in 0..3 {
                let b = f32::from(base[base_idx + c]);
                let p = f32::from(patch[patch_idx + c]);
                base[base_idx + c] = (a * p + (1.0 - a) * b).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CropPlan, FaceBox, composite, feather_alpha, plan_crop, sort_faces};

    fn face(x0: f32, y0: f32, x1: f32, y1: f32, score: f32) -> FaceBox {
        FaceBox {
            x0,
            y0,
            x1,
            y1,
            score,
        }
    }

    #[test]
    fn plan_crop_centred_face_expands_and_upscales() {
        // 200x200 face at the centre of a 1000x1000
        // image, margin 0.30: expanded side 320, run at
        // the 1024 target on both sides.
        let plan = plan_crop(
            &face(400.0, 400.0, 600.0, 600.0, 0.9),
            1000,
            1000,
            0.30,
            1024,
        )
        .expect("plan");
        assert_eq!(
            plan,
            CropPlan {
                x0: 340,
                y0: 340,
                width: 320,
                height: 320,
                run_width: 1024,
                run_height: 1024,
            }
        );
    }

    #[test]
    fn plan_crop_clamps_at_the_image_edge() {
        // Face in the corner: the expanded box runs off
        // the top-left; the plan clamps to the edge and
        // snaps 130 down to 128.
        let plan =
            plan_crop(&face(0.0, 0.0, 100.0, 100.0, 0.9), 800, 600, 0.30, 1024).expect("plan");
        assert_eq!(
            plan,
            CropPlan {
                x0: 0,
                y0: 0,
                width: 128,
                height: 128,
                run_width: 1024,
                run_height: 1024,
            }
        );
    }

    #[test]
    fn plan_crop_keeps_native_size_above_target() {
        // A 1200x900 crop against a 1024 target runs at
        // native size (snapped), never downscaled.
        let plan = plan_crop(
            &face(100.0, 100.0, 1300.0, 1000.0, 0.9),
            2000,
            2000,
            0.0,
            1024,
        )
        .expect("plan");
        assert_eq!((plan.width, plan.height), (1200, 896));
        assert_eq!((plan.run_width, plan.run_height), (1200, 896));
    }

    #[test]
    fn plan_crop_refuses_tiny_and_degenerate_boxes() {
        assert!(plan_crop(&face(10.0, 10.0, 20.0, 20.0, 0.9), 100, 100, 0.0, 1024).is_none());
        assert!(plan_crop(&face(50.0, 50.0, 50.0, 90.0, 0.9), 100, 100, 0.3, 1024).is_none());
        assert!(plan_crop(&face(500.0, 10.0, 600.0, 90.0, 0.9), 100, 100, 0.3, 1024).is_none());
    }

    #[test]
    fn sort_faces_orders_by_score_then_position() {
        let mut faces = vec![
            face(500.0, 100.0, 600.0, 200.0, 0.8),
            face(100.0, 300.0, 200.0, 400.0, 0.9),
            face(100.0, 100.0, 200.0, 200.0, 0.9),
        ];
        sort_faces(&mut faces);
        assert_eq!(faces[0].y0, 100.0);
        assert_eq!(faces[1].y0, 300.0);
        assert_eq!(faces[2].score, 0.8);
    }

    #[test]
    fn feather_alpha_ramps_smoothly() {
        assert_eq!(feather_alpha(0.0, 0), 1.0);
        assert_eq!(feather_alpha(100.0, 16), 1.0);
        // d=0, feather=4: t = 1/5, smoothstep = 0.104.
        assert!((feather_alpha(0.0, 4) - 0.104).abs() < 1e-6);
    }

    #[test]
    fn composite_hard_seam_replaces_and_feather_blends() {
        let plan = CropPlan {
            x0: 0,
            y0: 0,
            width: 16,
            height: 16,
            run_width: 16,
            run_height: 16,
        };
        let patch = vec![255u8; 16 * 16 * 3];
        let mut base = vec![0u8; 16 * 16 * 3];
        composite(&mut base, 16, 16, &patch, &plan, 0);
        assert!(base.iter().all(|&v| v == 255));
        let mut base = vec![0u8; 16 * 16 * 3];
        composite(&mut base, 16, 16, &patch, &plan, 4);
        // Corner: alpha 0.104 -> 27. Centre: alpha 1.
        assert_eq!(base[0], 27);
        let centre = ((8 * 16 + 8) * 3) as usize;
        assert_eq!(base[centre], 255);
    }
}
