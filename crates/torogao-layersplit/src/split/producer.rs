//! Producer port of the former `tools/layersplit/split.py`:
//! flat character image -> `layersplit/1` artefact set.
//!
//! Route: silhouette from input alpha when usable, else the
//! ISNet anime ONNX (gate-checked before load, via the system
//! onnxruntime through the `ort` crate in load-dynamic mode).
//! Face box: layout prior (the Python driver's OpenCV LBP cascade
//! evaluator is not ported; a supplied cascade file is hashed and
//! recorded, and the prior is used, exactly the Python fallback
//! when the cascade misses or is absent). Part assignment is the
//! Python driver's deterministic colour + zone model with the
//! same named constants, echoed into the manifest. Occlusion
//! completion: boundary-median flat fill plus an iterative
//! diffusion fill at the seam (the Python driver used OpenCV
//! Telea inpainting there; the fill affects only the RGB of
//! completed-only pixels, never any mask).

use crate::{TAXONOMY, sha256_hex};
use std::collections::BTreeMap;
use std::path::Path;

pub const ALPHA_THRESHOLD: i32 = 10;
pub const HEAD_FRAC: f64 = 0.30;
pub const FACE_W_FRAC: f64 = 0.60;
pub const EYE_BAND: (f64, f64) = (0.35, 0.68);
pub const BROW_BAND: (f64, f64) = (0.10, 0.36);
pub const MOUTH_BAND: (f64, f64) = (0.68, 0.97);
pub const DARK_LUM: f64 = 70.0;
pub const SAT_HI: f64 = 90.0;
pub const FEAT_MIN_AREA: usize = 6;
pub const FEAT_MAX_FRAC: f64 = 0.03;
pub const FEAT_MIN_AREA_EYE: usize = 12;
pub const BROW_MAX_H: i32 = 14;
pub const SKIN_MIN_LUM: f64 = 110.0;
pub const SKIN_LAB_DIST: f64 = 30.0;
pub const HAIR_LAB_DIST: f64 = 16.0;
pub const HAIR_MIN_CLUSTER: usize = 30;
pub const HAIR_MIN_LUM: f64 = 25.0;
pub const HEM_FRAC: f64 = 0.70;
pub const TORSO_HALF_FRAC: f64 = 0.22;
pub const ARM_TOP_SLACK: i32 = 24;
pub const ARM_BELOW_HEM: i32 = 40;
pub const ACC_MIN_AREA: usize = 40;
pub const ISNET_SIZE: usize = 1024;
pub const ISNET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];

pub fn zone_pad(name: &str) -> i32 {
    match name {
        "hair_back" => 56,
        "legs" => 24,
        "arm_l" | "arm_r" => 36,
        "clothes" => 24,
        "face" => 24,
        "hair_front" => 32,
        "accessory" => 36,
        _ => 16,
    }
}
pub fn z_of(name: &str) -> i32 {
    TAXONOMY.iter().position(|n| *n == name).unwrap() as i32
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rgb(pub u8, pub u8, pub u8);

pub struct Img {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<[u8; 3]>,
    pub alpha: Vec<u8>,
}

pub type Mask = Vec<bool>;
pub fn mnew(n: usize) -> Mask {
    vec![false; n]
}

pub fn dilate(mask: &Mask, w: usize, h: usize, k: i32) -> Mask {
    if k <= 0 || !mask.iter().any(|b| *b) {
        return mask.clone();
    }
    let mut out = mnew(w * h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            if !mask[(y as usize) * w + x as usize] {
                continue;
            }
            for dy in -k..=k {
                for dx in -k..=k {
                    if (dx * dx + dy * dy) as f64 > (k as f64 + 0.5) * (k as f64 + 0.5) {
                        continue;
                    }
                    let (nx, ny) = (x + dx, y + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                        out[(ny as usize) * w + nx as usize] = true;
                    }
                }
            }
        }
    }
    out
}

pub fn erode(mask: &Mask, w: usize, h: usize, iters: usize) -> Mask {
    let mut cur = mask.clone();
    for _ in 0..iters {
        let mut out = mnew(w * h);
        for y in 0..h {
            for x in 0..w {
                let mut all = true;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        if nx < 0
                            || ny < 0
                            || nx as usize >= w
                            || ny as usize >= h
                            || !cur[(ny as usize) * w + nx as usize]
                        {
                            all = false;
                        }
                    }
                }
                out[y * w + x] = all;
            }
        }
        cur = out;
    }
    cur
}

pub struct Comp {
    pub area: usize,
    pub bbox: (i32, i32, i32, i32),
    pub cent: (f64, f64),
    pub mask: Mask,
}
pub fn components(mask: &Mask, w: usize, h: usize) -> Vec<Comp> {
    let n = w * h;
    let mut lab = vec![-1i32; n];
    let mut comps: Vec<Comp> = Vec::new();
    for start in 0..n {
        if !mask[start] || lab[start] >= 0 {
            continue;
        }
        let id = comps.len() as i32;
        let mut stack = vec![start];
        lab[start] = id;
        let mut pixels = Vec::new();
        let (mut sx, mut sy) = (0f64, 0f64);
        let (mut minx, mut miny, mut maxx, mut maxy) = (i32::MAX, i32::MAX, 0i32, 0i32);
        while let Some(p) = stack.pop() {
            pixels.push(p);
            let (x, y) = ((p % w) as i32, (p / w) as i32);
            sx += x as f64;
            sy += y as f64;
            minx = minx.min(x);
            miny = miny.min(y);
            maxx = maxx.max(x);
            maxy = maxy.max(y);
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                        continue;
                    }
                    let q = (ny as usize) * w + nx as usize;
                    if mask[q] && lab[q] < 0 {
                        lab[q] = id;
                        stack.push(q);
                    }
                }
            }
        }
        let area = pixels.len();
        let mut m = mnew(n);
        for p in pixels {
            m[p] = true;
        }
        comps.push(Comp {
            area,
            bbox: (minx, miny, maxx - minx + 1, maxy - miny + 1),
            cent: (sx / area as f64, sy / area as f64),
            mask: m,
        });
    }
    comps
}

/// OpenCV 8-bit RGB -> Lab (L scaled 0..255, a/b offset by 128).
pub fn rgb_to_lab_u8(r: u8, g: u8, b: u8) -> [f32; 3] {
    let f = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (rl, gl, bl) = (f(r), f(g), f(b));
    let x = (rl * 0.4124 + gl * 0.3576 + bl * 0.1805) / 0.95047;
    let y = rl * 0.2126 + gl * 0.7152 + bl * 0.0722;
    let z = (rl * 0.0193 + gl * 0.1192 + bl * 0.9505) / 1.08883;
    let g = |t: f32| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let (fx, fy, fz) = (g(x), g(y), g(z));
    let l = 116.0 * fy - 16.0;
    [
        (l * 255.0 / 100.0).round(),
        (500.0 * (fx - fy) + 128.0).round(),
        (200.0 * (fy - fz) + 128.0).round(),
    ]
}

pub fn lab_dist_field(lab: &[[f32; 3]], sample: [u8; 3]) -> Vec<f32> {
    let s = rgb_to_lab_u8(sample[0], sample[1], sample[2]);
    lab.iter()
        .map(|p| ((p[0] - s[0]).powi(2) + (p[1] - s[1]).powi(2) + (p[2] - s[2]).powi(2)).sqrt())
        .collect()
}

pub fn mask_bbox(mask: &Mask, w: usize, h: usize) -> Option<(i32, i32, i32, i32)> {
    let (mut minx, mut miny, mut maxx, mut maxy) = (i32::MAX, i32::MAX, 0i32, 0i32);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] {
                any = true;
                minx = minx.min(x as i32);
                miny = miny.min(y as i32);
                maxx = maxx.max(x as i32);
                maxy = maxy.max(y as i32);
            }
        }
    }
    if any {
        Some((minx, miny, maxx - minx + 1, maxy - miny + 1))
    } else {
        None
    }
}

pub fn dilate_bbox(mask: &Mask, pad: i32, w: usize, h: usize) -> Mask {
    let mut out = mnew(w * h);
    if let Some(bb) = mask_bbox(mask, w, h) {
        let x0 = (bb.0 - pad).max(0);
        let y0 = (bb.1 - pad).max(0);
        let x1 = (bb.0 + bb.2 + pad).min(w as i32);
        let y1 = (bb.1 + bb.3 + pad).min(h as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                out[(y as usize) * w + x as usize] = true;
            }
        }
    }
    out
}

fn quant_key(px: [u8; 3]) -> i64 {
    let q = [px[0] / 32, px[1] / 32, px[2] / 32];
    q[0] as i64 * 65536 + q[1] as i64 * 256 + q[2] as i64
}
pub fn dominant_sample(img: &Img, mask: &Mask) -> Option<[u8; 3]> {
    let mut groups: BTreeMap<i64, Vec<[u8; 3]>> = BTreeMap::new();
    for i in 0..mask.len() {
        if mask[i] {
            groups
                .entry(quant_key(img.rgb[i]))
                .or_default()
                .push(img.rgb[i]);
        }
    }
    let best = groups.values().max_by_key(|v| v.len())?;
    median_rgb_of(best)
}
fn median_rgb_of(pxs: &[[u8; 3]]) -> Option<[u8; 3]> {
    if pxs.is_empty() {
        return None;
    }
    let mut out = [0u8; 3];
    for c in 0..3 {
        let mut v: Vec<u8> = pxs.iter().map(|p| p[c]).collect();
        v.sort_unstable();
        out[c] = if v.len() % 2 == 1 {
            v[v.len() / 2]
        } else {
            ((v[v.len() / 2 - 1] as u16 + v[v.len() / 2] as u16) / 2) as u8
        };
    }
    Some(out)
}

/// Diffusion fill for completed-only pixels (Telea stand-in; RGB only).
pub fn diffusion_fill(rgb: &mut Vec<[u8; 3]>, fill: &Mask, w: usize, h: usize) {
    let idxs: Vec<usize> = (0..fill.len()).filter(|i| fill[*i]).collect();
    if idxs.is_empty() {
        return;
    }
    for _ in 0..256 {
        let mut next = rgb.clone();
        let mut changed = false;
        for &i in &idxs {
            let (x, y) = (i % w, i / w);
            let (mut sum, mut cnt) = ([0f32; 3], 0f32);
            for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                    continue;
                }
                let q = (ny as usize) * w + nx as usize;
                for c in 0..3 {
                    sum[c] += rgb[q][c] as f32;
                }
                cnt += 1.0;
            }
            if cnt > 0.0 {
                for c in 0..3 {
                    let v = (sum[c] / cnt).round() as u8;
                    if v != next[i][c] {
                        changed = true;
                    }
                    next[i][c] = v;
                }
            }
        }
        *rgb = next;
        if !changed {
            break;
        }
    }
}

pub fn gate_model(
    model_path: &Path,
    gate_cmd: &Option<String>,
) -> Result<(String, String), String> {
    let bytes = std::fs::read(model_path).map_err(|e| format!("cannot read model: {e}"))?;
    let digest = sha256_hex(&bytes);
    let verdict = if let Some(cmd) = gate_cmd {
        let parts: Vec<&str> = cmd.split_whitespace().collect();
        if parts.is_empty() {
            return Err("empty --model-gate-cmd".into());
        }
        let out = std::process::Command::new(parts[0])
            .args(&parts[1..])
            .arg(model_path)
            .output()
            .map_err(|e| format!("model gate command failed to run: {e}"))?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        text.split_whitespace()
            .next()
            .unwrap_or("UNKNOWN")
            .to_string()
    } else {
        std::env::var("LAYERSPLIT_MODEL_GATE_VERDICT").unwrap_or_else(|_| "UNRECORDED".into())
    };
    if verdict != "PASS" {
        let qdir = model_path
            .parent()
            .unwrap_or(Path::new("."))
            .join("quarantine");
        std::fs::create_dir_all(&qdir).map_err(|e| e.to_string())?;
        let dest = qdir.join(model_path.file_name().unwrap());
        std::fs::rename(model_path, &dest).map_err(|e| e.to_string())?;
        return Err(format!(
            "model gate verdict {verdict} for {} (sha256 {digest}); quarantined by move to {}; route stopped",
            model_path.display(),
            dest.display()
        ));
    }
    Ok((verdict, digest))
}

fn resize_bilinear_rgb(img: &Img, dw: usize, dh: usize) -> Vec<f32> {
    let mut out = vec![0f32; dw * dh * 3];
    let sx = img.w as f64 / dw as f64;
    let sy = img.h as f64 / dh as f64;
    for y in 0..dh {
        for x in 0..dw {
            let fx = ((x as f64 + 0.5) * sx - 0.5).clamp(0.0, (img.w - 1) as f64);
            let fy = ((y as f64 + 0.5) * sy - 0.5).clamp(0.0, (img.h - 1) as f64);
            let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
            let (ax, ay) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
            for c in 0..3 {
                let v = |xx: usize, yy: usize| img.rgb[yy * img.w + xx][c] as f32;
                out[(y * dw + x) * 3 + c] = v(x0, y0) * (1.0 - ax) * (1.0 - ay)
                    + v(x1, y0) * ax * (1.0 - ay)
                    + v(x0, y1) * (1.0 - ax) * ay
                    + v(x1, y1) * ax * ay;
            }
        }
    }
    out
}
fn resize_bilinear_f32(src: &[f32], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<f32> {
    let mut out = vec![0f32; dw * dh];
    let sx = sw as f64 / dw as f64;
    let sy = sh as f64 / dh as f64;
    for y in 0..dh {
        for x in 0..dw {
            let fx = ((x as f64 + 0.5) * sx - 0.5).clamp(0.0, (sw - 1) as f64);
            let fy = ((y as f64 + 0.5) * sy - 0.5).clamp(0.0, (sh - 1) as f64);
            let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(sw - 1), (y0 + 1).min(sh - 1));
            let (ax, ay) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
            out[y * dw + x] = src[y0 * sw + x0] * (1.0 - ax) * (1.0 - ay)
                + src[y0 * sw + x1] * ax * (1.0 - ay)
                + src[y1 * sw + x0] * (1.0 - ax) * ay
                + src[y1 * sw + x1] * ax * ay;
        }
    }
    out
}

pub fn isnet_silhouette(
    img: &Img,
    model_path: &Path,
    gate_cmd: &Option<String>,
) -> Result<(Mask, String, String), String> {
    let (verdict, digest) = gate_model(model_path, gate_cmd)?;
    let lib =
        std::env::var("ORT_LIB_LOCATION").unwrap_or_else(|_| "/usr/lib/libonnxruntime.so".into());
    let _committed = ort::init_from(&lib)
        .map_err(|e| format!("onnxruntime init from {lib}: {e}"))?
        .commit();
    let mut sess = ort::session::Session::builder()
        .map_err(|e| e.to_string())?
        .commit_from_file(model_path)
        .map_err(|e| format!("onnx session: {e}"))?;
    let small = resize_bilinear_rgb(img, ISNET_SIZE, ISNET_SIZE);
    let mut x = vec![0f32; 3 * ISNET_SIZE * ISNET_SIZE];
    for i in 0..ISNET_SIZE * ISNET_SIZE {
        for c in 0..3 {
            x[c * ISNET_SIZE * ISNET_SIZE + i] = small[i * 3 + c] / 255.0 - ISNET_MEAN[c];
        }
    }
    let tensor = ort::value::Tensor::from_array(([1usize, 3, ISNET_SIZE, ISNET_SIZE], x))
        .map_err(|e| e.to_string())?;
    let outs = sess
        .run(ort::inputs![tensor])
        .map_err(|e| format!("onnx run: {e}"))?;
    let arr = outs[0]
        .try_extract_array::<f32>()
        .map_err(|e| e.to_string())?;
    let flat: Vec<f32> = arr.iter().copied().collect();
    let n = ISNET_SIZE * ISNET_SIZE;
    if flat.len() < n {
        return Err(format!("isnet output too small: {} < {n}", flat.len()));
    }
    let m = &flat[flat.len() - n..];
    let (mut mn, mut mx) = (f32::INFINITY, f32::NEG_INFINITY);
    for v in m {
        mn = mn.min(*v);
        mx = mx.max(*v);
    }
    let norm: Vec<f32> = m.iter().map(|v| (v - mn) / (mx - mn + 1e-8)).collect();
    let big = resize_bilinear_f32(&norm, ISNET_SIZE, ISNET_SIZE, img.w, img.h);
    Ok((big.iter().map(|v| *v > 0.5).collect(), verdict, digest))
}
