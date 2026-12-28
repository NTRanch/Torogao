//! The deterministic pixel-measurement rigger for
//! estate-rig/1 (SPEC §2): role-named, full-canvas
//! transparent PNG layers in — measured geometry, then a
//! rig built from those measurements. Pixels only, no ML,
//! mirroring the iki editor auto-rigger's mechanism
//! (`generateIkiFromLayerSet` + `layer-measure.ts`, read
//! firsthand) in Rust, in torogao's idiom.
//!
//! Core role set only. Upstream's wider zoo — forearm
//! poses, eyeSets, customParts, extraParameters /
//! extraPhysics, rigPlan / patches — is OUT of this
//! build's scope and named as a residual in the lane
//! account. The barred leg stays out: no Gemini, no
//! hosted or paid image generation anywhere; drawn parts
//! route to wai txt2img / sumus C1 `layersplit/1`, whose
//! output shape is this module's input contract.

use crate::estate::{
    Binding, Canvas, Deformer, EstateModel, Expression, Generator, Keyform, Keyform2d, Mesh,
    MotionClip, Parameter, Part, PartTexture, Physics, PhysicsChain, PhysicsChainSegment,
    PhysicsInput, PhysicsOutput, Pivot, Texture, Transform, UvRect, Warp, Warp2d, WarpGrid, param,
    standard_animations,
};
use crate::estate_render::base64_encode;
use image::{Rgba, RgbaImage};
use std::collections::BTreeMap;

/// Alpha at or above this counts as coverage (the 0.5
/// convention, matching the format's occlusion edge).
pub const ALPHA_COVER: u8 = 128;
/// Half-height of the eye-row band the head span is taken
/// over, in px (upstream `HEAD_BAND`, fixed, not scaled).
pub const HEAD_BAND: i64 = 10;
/// Pixel cap for one layer set (64 MP class, upstream's
/// bounded-input spirit).
pub const MAX_LAYER_PIXELS: u64 = 64_000_000;
/// Layer count cap.
pub const MAX_LAYERS: usize = 64;

/// Required roles: face and both eyes.
pub const REQUIRED_ROLES: [&str; 3] = ["face", "eye_L", "eye_R"];
/// The lip set: all three, or none (and never with
/// `mouth`).
pub const LIP_ROLES: [&str; 3] = ["mouth_inner", "lip_lower", "lip_upper"];
/// Every role this build accepts, in back-to-front draw
/// order (upstream `ROLE_TABLE` order, estate subset).
pub const ROLE_ORDER: [&str; 21] = [
    "hair_back",
    "body",
    "arm_L",
    "arm_R",
    "face",
    "blush_L",
    "blush_R",
    "nose",
    "mouth",
    "mouth_inner",
    "lip_lower",
    "lip_upper",
    "eye_L",
    "eye_R",
    "iris_L",
    "iris_R",
    "lash_L",
    "lash_R",
    "brow_L",
    "brow_R",
    "hair_front",
];

/// Optional roles beyond the core set, also accepted.
pub const EXTRA_ROLES: [&str; 2] = ["hair_side_L", "hair_side_R"];

/// One decoded layer: a role name and its full-canvas
/// RGBA image.
#[derive(Clone, Debug)]
pub struct LayerImage {
    /// Role name (e.g. `eye_L`).
    pub role: String,
    /// Full-canvas transparent PNG, decoded.
    pub image: RgbaImage,
}

/// An alpha bounding box in image space (top-left
/// origin), tight at the coverage threshold, grown 1px
/// per side and clamped (upstream `detectAlphaBbox`
/// shape).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BBox {
    /// Left.
    pub x: u32,
    /// Top.
    pub y: u32,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
}

impl BBox {
    /// Centre in image space.
    pub fn centre(&self) -> (f64, f64) {
        (
            self.x as f64 + self.w as f64 / 2.0,
            self.y as f64 + self.h as f64 / 2.0,
        )
    }
    /// Right edge (exclusive).
    pub fn right(&self) -> u32 {
        self.x + self.w
    }
    /// Bottom edge (exclusive).
    pub fn bottom(&self) -> u32 {
        self.y + self.h
    }
}

/// One layer's measurements.
#[derive(Clone, Debug)]
pub struct LayerMeasure {
    /// Role name.
    pub role: String,
    /// Alpha bounding box (coverage threshold, grown 1).
    pub bbox: BBox,
    /// The tight (ungrown) box, for edge-touch tests.
    pub tight: BBox,
    /// Alpha-weighted centroid, image space.
    pub centroid: (f64, f64),
    /// Pixels at or above the coverage threshold.
    pub coverage: u64,
    /// True when the tight box touches the canvas edge
    /// (the art may be cropped).
    pub touches_edge: bool,
}

/// The mouth's dark-interior measurement: dark pixels
/// (alpha-covered, luminance low) inside the mouth box.
#[derive(Clone, Debug)]
pub struct MouthMeasure {
    /// Dark-pixel box inside the mouth region, if any.
    pub dark_box: Option<BBox>,
    /// Dark interior height as a fraction of the mouth
    /// box height (the open measure).
    pub open_fraction: f64,
    /// Dark interior width as a fraction of the mouth box
    /// width.
    pub width_fraction: f64,
}

/// The full measurement report (the `measure_layers`
/// surface; also the rigger's input).
#[derive(Clone, Debug)]
pub struct MeasureReport {
    /// Canvas width in px.
    pub width: u32,
    /// Canvas height in px.
    pub height: u32,
    /// Per-layer measurements, in role order.
    pub layers: Vec<LayerMeasure>,
    /// Head half-width at the eye row, px.
    pub head_half_width: f64,
    /// Fitted feature shift at full turn, px (after the
    /// art-room clamp).
    pub turn_shift_px: f64,
    /// The unclamped fitted shift, px.
    pub turn_shift_fit_px: f64,
    /// True when the clamp bound the fit.
    pub turn_clamped: bool,
    /// Foreshortening fraction at full turn.
    pub foreshorten: f64,
    /// Mouth dark-interior measure, when a mouth or lip
    /// set is present.
    pub mouth: Option<MouthMeasure>,
    /// Human-readable flags (iris fit, cropped edges).
    pub flags: Vec<String>,
}

impl MeasureReport {
    /// One layer's measure by role.
    pub fn get(&self, role: &str) -> Option<&LayerMeasure> {
        self.layers.iter().find(|l| l.role == role)
    }
}

/// Decodes PNG bytes into a layer. Corrupt bytes are a
/// named refusal, never a panic.
pub fn decode_layer(role: &str, bytes: &[u8]) -> Result<LayerImage, String> {
    let image = image::load_from_memory(bytes)
        .map_err(|e| format!("layer '{role}': corrupt or unsupported PNG: {e}"))?
        .to_rgba8();
    Ok(LayerImage {
        role: role.to_string(),
        image,
    })
}

/// Loads a layer set from a directory of `<role>.png`
/// files — the MCP surface's input shape.
pub fn layers_from_dir(dir: &std::path::Path) -> Result<Vec<LayerImage>, String> {
    let mut names: Vec<std::path::PathBuf> = Vec::new();
    let entries =
        std::fs::read_dir(dir).map_err(|e| format!("layers dir '{}': {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("layers dir: {e}"))?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("png") {
            names.push(path);
        }
    }
    names.sort();
    if names.is_empty() {
        return Err(format!(
            "layers dir '{}': no .png layers found",
            dir.display()
        ));
    }
    let mut out = Vec::new();
    for path in names {
        let role = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let bytes = std::fs::read(&path).map_err(|e| format!("layer '{role}': read: {e}"))?;
        out.push(decode_layer(&role, &bytes)?);
    }
    Ok(out)
}

/// Validates a layer set's shape: roles known, required
/// roles present, the lip-set rule, one canvas size, no
/// empty layer. Every failure is a named refusal.
pub fn check_layer_set(layers: &[LayerImage]) -> Result<(u32, u32), String> {
    if layers.is_empty() {
        return Err("layers: empty layer set".to_string());
    }
    if layers.len() > MAX_LAYERS {
        return Err(format!(
            "layers: {} layers exceeds the cap of {MAX_LAYERS}",
            layers.len()
        ));
    }
    let (w, h) = layers[0].image.dimensions();
    if w as u64 * h as u64 > MAX_LAYER_PIXELS {
        return Err(format!(
            "layers: canvas {w}x{h} exceeds the {MAX_LAYER_PIXELS}-pixel cap"
        ));
    }
    let mut seen: Vec<&str> = Vec::new();
    for (i, layer) in layers.iter().enumerate() {
        let role = layer.role.as_str();
        if !ROLE_ORDER.contains(&role) && !EXTRA_ROLES.contains(&role) {
            return Err(format!("layers[{i}]: unknown role '{role}'"));
        }
        if seen.contains(&role) {
            return Err(format!("layers[{i}]: duplicate role '{role}'"));
        }
        seen.push(role);
        if layer.image.dimensions() != (w, h) {
            let (lw, lh) = layer.image.dimensions();
            return Err(format!(
                "layer '{role}': size {lw}x{lh} does not match the first layer's {w}x{h} (size mismatch)"
            ));
        }
        if measure_one(layer).is_none() {
            return Err(format!(
                "layer '{role}': empty layer (no pixel at alpha >= {ALPHA_COVER})"
            ));
        }
    }
    for role in REQUIRED_ROLES {
        if !seen.contains(&role) {
            return Err(format!("layers: missing required role '{role}'"));
        }
    }
    let lips: Vec<&str> = LIP_ROLES
        .iter()
        .copied()
        .filter(|r| seen.contains(r))
        .collect();
    if !lips.is_empty() {
        if seen.contains(&"mouth") {
            return Err(
                "layers: the lip set (mouth_inner/lip_lower/lip_upper) must not be mixed with 'mouth'"
                    .to_string(),
            );
        }
        if lips.len() != LIP_ROLES.len() {
            return Err(format!(
                "layers: partial lip set (found {}); the lip set is all of mouth_inner, lip_lower, lip_upper or none",
                lips.join(", ")
            ));
        }
    }
    Ok((w, h))
}

/// Measures one layer; None when it has no covered pixel.
fn measure_one(layer: &LayerImage) -> Option<LayerMeasure> {
    let (w, h) = layer.image.dimensions();
    let (mut min_x, mut min_y) = (w, h);
    let (mut max_x, mut max_y) = (0u32, 0u32);
    let (mut sx, mut sy, mut sw) = (0.0f64, 0.0f64, 0.0f64);
    let mut coverage: u64 = 0;
    for y in 0..h {
        for x in 0..w {
            let a = layer.image.get_pixel(x, y).0[3];
            if a >= ALPHA_COVER {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                let weight = a as f64 / 255.0;
                sx += x as f64 * weight;
                sy += y as f64 * weight;
                sw += weight;
                coverage += 1;
            }
        }
    }
    if coverage == 0 {
        return None;
    }
    let tight = BBox {
        x: min_x,
        y: min_y,
        w: max_x - min_x + 1,
        h: max_y - min_y + 1,
    };
    let bbox = BBox {
        x: min_x.saturating_sub(1),
        y: min_y.saturating_sub(1),
        w: (max_x + 1).min(w - 1) - min_x.saturating_sub(1) + 1,
        h: (max_y + 1).min(h - 1) - min_y.saturating_sub(1) + 1,
    };
    Some(LayerMeasure {
        role: layer.role.clone(),
        bbox,
        tight,
        centroid: (sx / sw, sy / sw),
        coverage,
        touches_edge: min_x == 0 || min_y == 0 || max_x == w - 1 || max_y == h - 1,
    })
}

/// Dark-interior runs inside the mouth box: rows and
/// columns holding dark pixels (covered, luminance at
/// most 90) — the upstream rigger's pixel approach to
/// mouth open/width, in smallest form.
fn measure_mouth(image: &RgbaImage, bbox: &BBox) -> MouthMeasure {
    let (mut min_x, mut min_y) = (u32::MAX, u32::MAX);
    let (mut max_x, mut max_y) = (0u32, 0u32);
    let mut any = false;
    for y in bbox.y..bbox.bottom().min(image.height()) {
        for x in bbox.x..bbox.right().min(image.width()) {
            let p = image.get_pixel(x, y).0;
            if p[3] < ALPHA_COVER {
                continue;
            }
            let lum = 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64;
            if lum <= 90.0 {
                any = true;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if !any {
        return MouthMeasure {
            dark_box: None,
            open_fraction: 0.0,
            width_fraction: 0.0,
        };
    }
    let dark = BBox {
        x: min_x,
        y: min_y,
        w: max_x - min_x + 1,
        h: max_y - min_y + 1,
    };
    MouthMeasure {
        open_fraction: dark.h as f64 / bbox.h.max(1) as f64,
        width_fraction: dark.w as f64 / bbox.w.max(1) as f64,
        dark_box: Some(dark),
    }
}

/// Measures a validated layer set. Deterministic: same
/// layers, same report.
pub fn measure_layers(layers: &[LayerImage]) -> Result<MeasureReport, String> {
    let (w, h) = check_layer_set(layers)?;
    let mut measures: Vec<LayerMeasure> = Vec::new();
    for role in ROLE_ORDER.iter().chain(EXTRA_ROLES.iter()) {
        if let Some(layer) = layers.iter().find(|l| &l.role == role) {
            measures.push(measure_one(layer).expect("checked non-empty"));
        }
    }
    let face = measures
        .iter()
        .find(|m| m.role == "face")
        .expect("required")
        .clone();
    let face_img = &layers
        .iter()
        .find(|l| l.role == "face")
        .expect("required")
        .image;
    // Head half-width at the eye row: the face layer's
    // alpha span across the band of the eye boxes'
    // centres.
    let eye_cy = {
        let l = measures
            .iter()
            .find(|m| m.role == "eye_L")
            .expect("required");
        let r = measures
            .iter()
            .find(|m| m.role == "eye_R")
            .expect("required");
        (l.bbox.centre().1 + r.bbox.centre().1) / 2.0
    };
    let (row_lo, row_hi) = (
        (eye_cy as i64 - HEAD_BAND).max(0) as u32,
        (eye_cy as i64 + HEAD_BAND).min(h as i64 - 1) as u32,
    );
    let (mut left, mut right) = (w, 0u32);
    for y in row_lo..=row_hi {
        for x in 0..w {
            if face_img.get_pixel(x, y).0[3] >= ALPHA_COVER {
                left = left.min(x);
                right = right.max(x);
            }
        }
    }
    let head_half_width = if right >= left {
        (right - left + 1) as f64 / 2.0
    } else {
        face.bbox.w as f64 / 2.0
    };
    let face_cx = face.bbox.centre().0;
    // Turn fit: feature shift at full turn as a fraction
    // of head half-width, clamped to the room the art
    // leaves (the farthest feature extent from centre).
    let mut farthest = 0.0f64;
    for role in [
        "eye_L",
        "eye_R",
        "iris_L",
        "iris_R",
        "nose",
        "mouth",
        "mouth_inner",
    ] {
        if let Some(m) = measures.iter().find(|m| m.role == role) {
            farthest = farthest
                .max((m.bbox.x as f64 - face_cx).abs())
                .max((m.bbox.right() as f64 - face_cx).abs());
        }
    }
    let fit = 0.35 * head_half_width;
    // Room the art leaves: the gap between the farthest
    // feature extent and the face plate's nearer edge.
    let room = ((face.bbox.right() as f64 - face_cx) - farthest)
        .min(farthest - (face_cx - face.bbox.x as f64))
        .max(0.0);
    let turn_shift_px = fit.min(room.max(1.0));
    let turn_clamped = turn_shift_px < fit;
    let foreshorten = 0.18;
    let mouth = if let Some(m) = measures
        .iter()
        .find(|m| m.role == "mouth" || m.role == "mouth_inner")
    {
        let img = &layers
            .iter()
            .find(|l| l.role == m.role)
            .expect("present")
            .image;
        Some(measure_mouth(img, &m.bbox))
    } else {
        None
    };
    let mut flags: Vec<String> = Vec::new();
    for m in &measures {
        if m.touches_edge {
            flags.push(format!(
                "layer '{}' touches the canvas edge (art may be cropped)",
                m.role
            ));
        }
    }
    for side in ["L", "R"] {
        if let (Some(iris), Some(eye)) = (
            measures.iter().find(|m| m.role == format!("iris_{side}")),
            measures.iter().find(|m| m.role == format!("eye_{side}")),
        ) {
            let inside = iris.bbox.x >= eye.bbox.x
                && iris.bbox.y >= eye.bbox.y
                && iris.bbox.right() <= eye.bbox.right()
                && iris.bbox.bottom() <= eye.bbox.bottom();
            if !inside {
                flags.push(format!(
                    "iris_{side} box {:?} is not inside eye_{side} box {:?} (iris the wrong size for its eye)",
                    (iris.bbox.x, iris.bbox.y, iris.bbox.w, iris.bbox.h),
                    (eye.bbox.x, eye.bbox.y, eye.bbox.w, eye.bbox.h)
                ));
            }
        }
    }
    Ok(MeasureReport {
        width: w,
        height: h,
        layers: measures,
        head_half_width,
        turn_shift_px,
        turn_shift_fit_px: fit,
        turn_clamped,
        foreshorten,
        mouth,
        flags,
    })
}

/// Draw order index for a role (lower = further back).
fn role_order(role: &str) -> i64 {
    let all: Vec<&str> = ROLE_ORDER
        .iter()
        .copied()
        .chain(EXTRA_ROLES.iter().copied())
        .collect();
    // hair_side sits between lash and hair_front upstream;
    // place it just before hair_front here.
    let mut order: Vec<&str> = Vec::new();
    for r in all {
        if r == "hair_front" {
            order.push("hair_side_L");
            order.push("hair_side_R");
        }
        if r != "hair_side_L" && r != "hair_side_R" {
            order.push(r);
        }
    }
    order.iter().position(|r| *r == role).unwrap_or(usize::MAX) as i64
}

/// A grid mesh over a part box: 2x2 cells (3x3 vertices)
/// in local ±0.5 space with per-vertex UVs into the
/// atlas rect.
fn grid_mesh(uv: &UvRect) -> Mesh {
    let mut vertices = Vec::new();
    let mut uvs = Vec::new();
    for r in 0..3 {
        for c in 0..3 {
            let lx = -0.5 + c as f64 * 0.5;
            let ly = 0.5 - r as f64 * 0.5;
            vertices.push(lx);
            vertices.push(ly);
            uvs.push(uv.x + (lx + 0.5) * uv.width);
            uvs.push(uv.y + (0.5 - ly) * uv.height);
        }
    }
    let mut indices = Vec::new();
    for r in 0..2u32 {
        for c in 0..2u32 {
            let a = r * 3 + c;
            indices.extend([a, a + 1, a + 4, a, a + 4, a + 3]);
        }
    }
    Mesh {
        vertices,
        uvs,
        indices,
    }
}

/// Warp offsets for a 3x3 grid mesh from a per-vertex
/// function of (lx, ly).
fn offsets_for(f: impl Fn(f64, f64) -> (f64, f64)) -> Vec<f64> {
    let mut out = Vec::new();
    for r in 0..3 {
        for c in 0..3 {
            let (dx, dy) = f(-0.5 + c as f64 * 0.5, 0.5 - r as f64 * 0.5);
            out.push(dx);
            out.push(dy);
        }
    }
    out
}

fn zeros() -> Vec<f64> {
    vec![0.0; 18]
}

/// Image-space point -> model space (origin at canvas
/// centre, +y up).
fn to_model(px: f64, py: f64, w: u32, h: u32) -> (f64, f64) {
    (px - w as f64 / 2.0, h as f64 / 2.0 - py)
}

/// Builds the rig from a layer set: measured, validated
/// by the estate validator before it is handed back.
/// Deterministic — the same layer set produces a
/// byte-identical model JSON on re-run.
pub fn auto_rig(layers: &[LayerImage], name: &str) -> Result<EstateModel, String> {
    let report = measure_layers(layers)?;
    let (w, h) = (report.width, report.height);
    // Atlas: shelf-pack the cropped layers in role order
    // into one page, rows wrapping at the page width.
    let page_w: u32 = report
        .layers
        .iter()
        .map(|m| m.bbox.w)
        .max()
        .unwrap_or(2048)
        .max(2048);
    let mut placements: BTreeMap<String, (u32, u32, BBox)> = BTreeMap::new();
    let (mut cx, mut cy, mut row_h) = (0u32, 0u32, 0u32);
    for m in &report.layers {
        if cx + m.bbox.w > page_w && cx > 0 {
            cy += row_h;
            cx = 0;
            row_h = 0;
        }
        placements.insert(m.role.clone(), (cx, cy, m.bbox));
        cx += m.bbox.w;
        row_h = row_h.max(m.bbox.h);
    }
    let page_h = cy + row_h;
    let mut atlas = RgbaImage::new(page_w.max(1), page_h.max(1));
    for m in &report.layers {
        let (ax, ay, bbox) = placements[&m.role];
        let src = &layers
            .iter()
            .find(|l| l.role == m.role)
            .expect("present")
            .image;
        for dy in 0..bbox.h {
            for dx in 0..bbox.w {
                atlas.put_pixel(ax + dx, ay + dy, *src.get_pixel(bbox.x + dx, bbox.y + dy));
            }
        }
    }
    let mut png = std::io::Cursor::new(Vec::new());
    atlas
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| format!("atlas: PNG encode: {e}"))?;
    let texture_uri = format!("data:image/png;base64,{}", base64_encode(&png.into_inner()));
    let uv_of = |role: &str| -> UvRect {
        let (ax, ay, bbox) = placements[role];
        UvRect {
            x: ax as f64 / page_w as f64,
            y: ay as f64 / page_h.max(1) as f64,
            width: bbox.w as f64 / page_w as f64,
            height: bbox.h as f64 / page_h.max(1) as f64,
        }
    };
    // Parameters: the standard set this rig uses.
    let mut parameters: Vec<Parameter> = vec![
        Parameter {
            id: param::ANGLE_X.into(),
            name: Some("Head angle X".into()),
            min: -30.0,
            max: 30.0,
            default: 0.0,
        },
        Parameter {
            id: param::ANGLE_Y.into(),
            name: Some("Head angle Y".into()),
            min: -30.0,
            max: 30.0,
            default: 0.0,
        },
        Parameter {
            id: param::ANGLE_Z.into(),
            name: Some("Head angle Z".into()),
            min: -30.0,
            max: 30.0,
            default: 0.0,
        },
        Parameter {
            id: param::EYE_L_OPEN.into(),
            name: Some("Left eye open".into()),
            min: 0.0,
            max: 1.0,
            default: 1.0,
        },
        Parameter {
            id: param::EYE_R_OPEN.into(),
            name: Some("Right eye open".into()),
            min: 0.0,
            max: 1.0,
            default: 1.0,
        },
        Parameter {
            id: param::EYEBALL_X.into(),
            name: Some("Eyeball X".into()),
            min: -1.0,
            max: 1.0,
            default: 0.0,
        },
        Parameter {
            id: param::EYEBALL_Y.into(),
            name: Some("Eyeball Y".into()),
            min: -1.0,
            max: 1.0,
            default: 0.0,
        },
        Parameter {
            id: param::MOUTH_OPEN_Y.into(),
            name: Some("Mouth open".into()),
            min: 0.0,
            max: 1.0,
            default: 0.0,
        },
        Parameter {
            id: param::MOUTH_FORM.into(),
            name: Some("Mouth form".into()),
            min: -1.0,
            max: 1.0,
            default: 0.0,
        },
        Parameter {
            id: param::CHEEK.into(),
            name: Some("Cheek".into()),
            min: 0.0,
            max: 1.0,
            default: 0.0,
        },
        Parameter {
            id: param::BREATH.into(),
            name: Some("Breath".into()),
            min: 0.0,
            max: 1.0,
            default: 0.0,
        },
        Parameter {
            id: param::BROW_L_Y.into(),
            name: Some("Left brow Y".into()),
            min: -1.0,
            max: 1.0,
            default: 0.0,
        },
        Parameter {
            id: param::BROW_R_Y.into(),
            name: Some("Right brow Y".into()),
            min: -1.0,
            max: 1.0,
            default: 0.0,
        },
        Parameter {
            id: param::HAIR_SWAY_X.into(),
            name: Some("Hair sway X".into()),
            min: -1.0,
            max: 1.0,
            default: 0.0,
        },
        Parameter {
            id: param::HAIR_SIDE_WAVE.into(),
            name: Some("Hair side wave".into()),
            min: -1.0,
            max: 1.0,
            default: 0.0,
        },
    ];
    if report.get("body").is_some() {
        parameters.push(Parameter {
            id: param::BODY_ANGLE_X.into(),
            name: Some("Body angle X".into()),
            min: -10.0,
            max: 10.0,
            default: 0.0,
        });
        parameters.push(Parameter {
            id: param::BODY_ANGLE_Y.into(),
            name: Some("Body angle Y".into()),
            min: -10.0,
            max: 10.0,
            default: 0.0,
        });
        parameters.push(Parameter {
            id: param::BODY_ANGLE_Z.into(),
            name: Some("Body angle Z".into()),
            min: -10.0,
            max: 10.0,
            default: 0.0,
        });
    }
    if report.get("arm_L").is_some() {
        parameters.push(Parameter {
            id: param::ARM_L.into(),
            name: Some("Left arm".into()),
            min: -60.0,
            max: 60.0,
            default: 0.0,
        });
    }
    if report.get("arm_R").is_some() {
        parameters.push(Parameter {
            id: param::ARM_R.into(),
            name: Some("Right arm".into()),
            min: -60.0,
            max: 60.0,
            default: 0.0,
        });
    }
    // Deformers: headDeformer (matrix) -> headWarp (warp
    // over the face plate) with a 2D turn/nod keyform grid.
    let face = report.get("face").expect("required");
    let (fcx, fcy) = to_model(face.bbox.centre().0, face.bbox.centre().1, w, h);
    let grid_cols = 2u32;
    let grid_rows = 2u32;
    // The warp grid spans the union of the head-rider
    // boxes, not just the face plate: a rider that pokes
    // past the grid (hair_front above the plate) would
    // have its out-of-grid vertices clamped onto the
    // grid edge and its triangles folded flat — the
    // probe gate caught exactly that on the first smoke.
    let rider_roles: [&str; 19] = [
        "face",
        "blush_L",
        "blush_R",
        "nose",
        "mouth",
        "mouth_inner",
        "lip_lower",
        "lip_upper",
        "eye_L",
        "eye_R",
        "iris_L",
        "iris_R",
        "lash_L",
        "lash_R",
        "hair_front",
        "hair_side_L",
        "hair_side_R",
        "brow_L",
        "brow_R",
    ];
    let (mut ux0, mut uy0) = (f64::MAX, f64::MAX);
    let (mut ux1, mut uy1) = (f64::MIN, f64::MIN);
    for role in rider_roles {
        if let Some(m) = report.get(role) {
            ux0 = ux0.min(m.bbox.x as f64);
            uy0 = uy0.min(m.bbox.y as f64);
            ux1 = ux1.max(m.bbox.right() as f64);
            uy1 = uy1.max(m.bbox.bottom() as f64);
        }
    }
    let (gx0, gy1) = to_model(ux0, uy0, w, h);
    let (gx1, gy0) = to_model(ux1, uy1, w, h);
    let mut grid_points: Vec<f64> = Vec::new();
    for r in 0..=grid_rows {
        for c in 0..=grid_cols {
            grid_points.push(gx0 + (gx1 - gx0) * c as f64 / grid_cols as f64);
            grid_points.push(gy1 - (gy1 - gy0) * r as f64 / grid_rows as f64);
        }
    }
    let shift = report.turn_shift_px;
    let fs = report.foreshorten;
    let nod = 0.12 * face.bbox.h as f64;
    let cell_offsets = |vx: f64, vy: f64| -> Vec<f64> {
        let mut out = Vec::new();
        for n in 0..grid_points.len() / 2 {
            let (px, py) = (grid_points[2 * n], grid_points[2 * n + 1]);
            let dx = (vx / 30.0) * shift - (vx.abs() / 30.0) * fs * (px - fcx);
            let dy = (vy / 30.0) * nod - (vy.abs() / 30.0) * fs * (py - fcy) * 0.5;
            out.push(dx);
            out.push(dy);
        }
        out
    };
    let mut keyforms2d: Vec<Keyform2d> = Vec::new();
    for vy in [-30.0, 0.0, 30.0] {
        for vx in [-30.0, 0.0, 30.0] {
            keyforms2d.push(Keyform2d {
                offsets: cell_offsets(vx, vy),
            });
        }
    }
    let deformers = vec![
        Deformer {
            kind: None,
            id: "headDeformer".into(),
            parent: None,
            pivot: Some(Pivot { x: fcx, y: fcy }),
            transform: None,
            bindings: vec![Binding {
                parameter: param::ANGLE_Z.into(),
                channel: "rotate".into(),
                from: -30.0,
                to: 30.0,
            }],
            grid: None,
            warps: vec![],
            warp2d: None,
        },
        Deformer {
            kind: Some("warp".into()),
            id: "headWarp".into(),
            parent: Some("headDeformer".into()),
            pivot: None,
            transform: None,
            bindings: vec![],
            grid: Some(WarpGrid {
                cols: grid_cols,
                rows: grid_rows,
                points: grid_points,
            }),
            warps: vec![],
            warp2d: Some(Warp2d {
                parameter: param::ANGLE_X.into(),
                parameter_y: param::ANGLE_Y.into(),
                values_x: vec![-30.0, 0.0, 30.0],
                values_y: vec![-30.0, 0.0, 30.0],
                keyforms2d,
            }),
        },
    ];
    // Parts.
    let head_riders: [&str; 15] = [
        "face",
        "blush_L",
        "blush_R",
        "nose",
        "mouth",
        "mouth_inner",
        "lip_lower",
        "lip_upper",
        "eye_L",
        "eye_R",
        "iris_L",
        "iris_R",
        "lash_L",
        "lash_R",
        "hair_front",
    ];
    let mut parts: Vec<Part> = Vec::new();
    for m in &report.layers {
        let role = m.role.as_str();
        let uv = uv_of(role);
        let (cx, cy) = to_model(m.bbox.centre().0, m.bbox.centre().1, w, h);
        let mut part = Part {
            id: role.to_string(),
            color: [1.0, 1.0, 1.0, 1.0],
            width: m.bbox.w as f64,
            height: m.bbox.h as f64,
            transform: Transform {
                x: cx,
                y: cy,
                rotation: None,
                scale_x: None,
                scale_y: None,
                opacity: None,
            },
            order: role_order(role),
            bindings: vec![],
            texture: Some(PartTexture {
                index: 0,
                uv: uv.clone(),
            }),
            deformer: None,
            mesh: Some(grid_mesh(&uv)),
            warps: vec![],
            warp2d: None,
            warps2d: vec![],
            clip: None,
            occlusion: None,
        };
        if head_riders.contains(&role) || role.starts_with("hair_side") || role.starts_with("brow")
        {
            part.deformer = Some("headWarp".into());
        } else if role == "hair_back" {
            part.deformer = Some("headDeformer".into());
        }
        match role {
            "eye_L" | "eye_R" => {
                let p = if role == "eye_L" {
                    param::EYE_L_OPEN
                } else {
                    param::EYE_R_OPEN
                };
                // Eyelid fold: at open=0 the top row folds
                // down over the eye (measured eye height
                // is the travel, in local units 0.9 of the
                // part height).
                part.warps.push(Warp {
                    parameter: p.into(),
                    keyforms: vec![
                        Keyform {
                            value: 0.0,
                            offsets: offsets_for(|_, ly| (0.0, -(ly + 0.5) * 0.9)),
                        },
                        Keyform {
                            value: 1.0,
                            offsets: zeros(),
                        },
                    ],
                });
            }
            "iris_L" | "iris_R" => {
                let side = if role == "iris_L" { "L" } else { "R" };
                let eye = report.get(&format!("eye_{side}")).expect("required");
                let room_x = ((eye.bbox.w as f64 - m.bbox.w as f64) / 2.0).max(0.0);
                let room_y = ((eye.bbox.h as f64 - m.bbox.h as f64) / 2.0).max(0.0);
                part.bindings.push(Binding {
                    parameter: param::EYEBALL_X.into(),
                    channel: "translateX".into(),
                    from: -room_x,
                    to: room_x,
                });
                part.bindings.push(Binding {
                    parameter: param::EYEBALL_Y.into(),
                    channel: "translateY".into(),
                    from: -room_y,
                    to: room_y,
                });
                part.clip = Some(crate::estate::Clip {
                    masks: vec![format!("eye_{side}")],
                });
            }
            "mouth" => {
                let open = report
                    .mouth
                    .as_ref()
                    .map(|mm| mm.open_fraction)
                    .unwrap_or(0.3)
                    .clamp(0.05, 0.8);
                part.warps.push(Warp {
                    parameter: param::MOUTH_OPEN_Y.into(),
                    keyforms: vec![
                        Keyform {
                            value: 0.0,
                            offsets: zeros(),
                        },
                        Keyform {
                            value: 1.0,
                            offsets: offsets_for(|_, ly| {
                                (0.0, if ly < 0.0 { (ly - 0.5) * open } else { 0.0 })
                            }),
                        },
                    ],
                });
                part.warps.push(Warp {
                    parameter: param::MOUTH_FORM.into(),
                    keyforms: vec![
                        Keyform {
                            value: -1.0,
                            offsets: offsets_for(|lx, ly| {
                                (
                                    0.0,
                                    if ly < 0.0 {
                                        -0.08 * (lx.abs() / 0.5)
                                    } else {
                                        0.0
                                    },
                                )
                            }),
                        },
                        Keyform {
                            value: 0.0,
                            offsets: zeros(),
                        },
                        Keyform {
                            value: 1.0,
                            offsets: offsets_for(|lx, ly| {
                                (
                                    0.0,
                                    if ly < 0.0 {
                                        0.12 * (lx.abs() / 0.5)
                                    } else {
                                        0.0
                                    },
                                )
                            }),
                        },
                    ],
                });
            }
            "lip_lower" => {
                let open = report
                    .mouth
                    .as_ref()
                    .map(|mm| mm.open_fraction)
                    .unwrap_or(0.3)
                    .clamp(0.05, 0.8);
                part.warps.push(Warp {
                    parameter: param::MOUTH_OPEN_Y.into(),
                    keyforms: vec![
                        Keyform {
                            value: 0.0,
                            offsets: zeros(),
                        },
                        Keyform {
                            value: 1.0,
                            offsets: offsets_for(|_, ly| (0.0, (ly - 0.5) * open)),
                        },
                    ],
                });
            }
            "lip_upper" => {
                part.warps.push(Warp {
                    parameter: param::MOUTH_FORM.into(),
                    keyforms: vec![
                        Keyform {
                            value: -1.0,
                            offsets: offsets_for(|lx, _| (0.0, -0.06 * (lx.abs() / 0.5))),
                        },
                        Keyform {
                            value: 0.0,
                            offsets: zeros(),
                        },
                        Keyform {
                            value: 1.0,
                            offsets: offsets_for(|lx, _| (0.0, 0.08 * (lx.abs() / 0.5))),
                        },
                    ],
                });
            }
            "mouth_inner" => {
                let open = report
                    .mouth
                    .as_ref()
                    .map(|mm| mm.open_fraction)
                    .unwrap_or(0.3)
                    .clamp(0.05, 0.8);
                part.warps.push(Warp {
                    parameter: param::MOUTH_OPEN_Y.into(),
                    keyforms: vec![
                        Keyform {
                            value: 0.0,
                            offsets: offsets_for(|_, ly| (0.0, -(ly + 0.5) * 0.9)),
                        },
                        Keyform {
                            value: 1.0,
                            offsets: offsets_for(|_, ly| {
                                (0.0, if ly < 0.0 { (ly - 0.5) * open } else { 0.0 })
                            }),
                        },
                    ],
                });
            }
            "brow_L" | "brow_R" => {
                let p = if role == "brow_L" {
                    param::BROW_L_Y
                } else {
                    param::BROW_R_Y
                };
                let travel =
                    (report.get("eye_L").map(|e| e.bbox.h as f64).unwrap_or(8.0) * 0.4).max(1.0);
                part.bindings.push(Binding {
                    parameter: p.into(),
                    channel: "translateY".into(),
                    from: -travel,
                    to: travel,
                });
            }
            "blush_L" | "blush_R" => {
                // Faint at rest, as-drawn at Cheek=1: the
                // opacity binding multiplies the base.
                part.bindings.push(Binding {
                    parameter: param::CHEEK.into(),
                    channel: "opacity".into(),
                    from: 0.25,
                    to: 1.0,
                });
            }
            "hair_front" => {
                part.bindings.push(Binding {
                    parameter: param::HAIR_SWAY_X.into(),
                    channel: "rotate".into(),
                    from: -6.0,
                    to: 6.0,
                });
            }
            "hair_side_L" | "hair_side_R" => {
                part.bindings.push(Binding {
                    parameter: param::HAIR_SIDE_WAVE.into(),
                    channel: "rotate".into(),
                    from: -8.0,
                    to: 8.0,
                });
            }
            "arm_L" => {
                part.bindings.push(Binding {
                    parameter: param::ARM_L.into(),
                    channel: "rotate".into(),
                    from: -60.0,
                    to: 60.0,
                });
            }
            "arm_R" => {
                part.bindings.push(Binding {
                    parameter: param::ARM_R.into(),
                    channel: "rotate".into(),
                    from: -60.0,
                    to: 60.0,
                });
            }
            _ => {}
        }
        parts.push(part);
    }
    parts.sort_by_key(|p| p.order);
    // Hair physics: a lag spring on the front hair, and a
    // one-segment chain on the side locks when present.
    let mut physics = Vec::new();
    if report.get("hair_front").is_some() {
        physics.push(Physics {
            id: "hairFrontSway".into(),
            input: Some(PhysicsInput {
                parameter: param::ANGLE_X.into(),
                weight: 1.0,
                mode: Some("lag".into()),
            }),
            inputs: None,
            output: PhysicsOutput {
                parameter: param::HAIR_SWAY_X.into(),
                scale: 0.6,
            },
            mass: 1.0,
            stiffness: 8.0,
            damping: 1.2,
        });
    }
    let mut physics_chains = Vec::new();
    if report.get("hair_side_L").is_some() || report.get("hair_side_R").is_some() {
        physics_chains.push(PhysicsChain {
            id: "hairSideChain".into(),
            anchor_deformer: "headDeformer".into(),
            gravity: crate::estate::Gravity {
                angle: -90.0,
                strength: 1.0,
            },
            segments: vec![PhysicsChainSegment {
                output: PhysicsOutput {
                    parameter: param::HAIR_SIDE_WAVE.into(),
                    scale: 1.0,
                },
                rest_angle: None,
                mass: 1.0,
                stiffness: 4.0,
                damping: 0.8,
            }],
        });
    }
    let (mut expressions, motions, loops) = standard_animations();
    // Expressions may only drive declared parameters:
    // drop entries naming an undeclared one (body/arm
    // parameters are conditional).
    let declared: Vec<String> = parameters.iter().map(|p| p.id.clone()).collect();
    for e in expressions.iter_mut() {
        e.parameters.retain(|ep| declared.contains(&ep.parameter));
    }
    expressions.retain(|e: &Expression| !e.parameters.is_empty());
    let mut motions: BTreeMap<String, Vec<MotionClip>> = motions;
    motions.retain(|_, clips| {
        clips
            .iter()
            .all(|c| c.curves.iter().all(|cv| declared.contains(&cv.parameter)))
    });
    let version = env!("CARGO_PKG_VERSION");
    let model = EstateModel {
        format: crate::estate::FORMAT_MARKER.into(),
        version: crate::estate::FORMAT_VERSION,
        name: name.to_string(),
        generator: Some(Generator {
            tool: format!("torogao-rig@{version}"),
            rigger: Some(format!("torogao-rig@{version}")),
            plugin: None,
        }),
        canvas: Canvas {
            width: w as f64,
            height: h as f64,
        },
        parameters,
        textures: vec![Texture {
            source: texture_uri,
        }],
        parts,
        deformers,
        physics,
        physics_chains,
        expressions,
        motions,
        loops,
    };
    crate::estate::validate(&model)?;
    Ok(model)
}

/// A solid-colour layer helper for fixtures and tests:
/// a transparent canvas with one filled rectangle.
pub fn rect_layer(
    role: &str,
    w: u32,
    h: u32,
    rect: (u32, u32, u32, u32),
    colour: Rgba<u8>,
) -> LayerImage {
    let mut image = RgbaImage::new(w, h);
    let (x, y, rw, rh) = rect;
    for yy in y..(y + rh).min(h) {
        for xx in x..(x + rw).min(w) {
            image.put_pixel(xx, yy, colour);
        }
    }
    LayerImage {
        role: role.to_string(),
        image,
    }
}
