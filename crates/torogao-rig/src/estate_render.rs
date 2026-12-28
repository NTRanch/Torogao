//! The deterministic CPU driven render for estate-rig/1
//! (SPEC §3): parameter store (defaults, clamped) ->
//! bindings -> deformer hierarchy (matrix composition;
//! warp grids sampled bilinearly) -> part warps (1D
//! clamp+lerp, 2D bilinear) -> triangle rasterisation
//! sampling the atlas, parts composited back-to-front by
//! order, clipping honoured (mask alpha), occlusion
//! honoured (coverage x amount).
//!
//! Physics stepping is NOT part of pose evaluation (poses
//! are static parameter sets) — a named residual. This
//! render exists to serve the gates and the MCP surface;
//! it is not a replacement for torogao's production
//! renderers.

use crate::estate::{
    Binding, Deformer, EstateModel, Part, eval_warp, eval_warp2d, normalized, pose_values,
};
use image::{Rgba, RgbaImage};
use std::collections::BTreeMap;

/// Largest canvas edge the driven render will rasterise.
pub const MAX_RENDER_EDGE: u32 = 2048;

/// One decoded atlas page.
struct Page {
    image: RgbaImage,
}

/// Decodes a `data:image/png;base64,...` texture source.
/// Base64 is decoded locally (no new dependency); PNG
/// decoding is the `image` crate the rig crate already
/// carries.
fn decode_texture(source: &str, index: usize) -> Result<Page, String> {
    let Some(rest) = source.strip_prefix("data:image/") else {
        return Err(format!("textures[{index}].source: not a data:image/ URI"));
    };
    let Some((meta, data)) = rest.split_once(',') else {
        return Err(format!("textures[{index}].source: malformed data URI"));
    };
    if !meta.ends_with(";base64") {
        return Err(format!(
            "textures[{index}].source: only base64 data URIs are supported"
        ));
    }
    let bytes =
        base64_decode(data).map_err(|e| format!("textures[{index}].source: base64: {e}"))?;
    let image = image::load_from_memory(&bytes)
        .map_err(|e| format!("textures[{index}].source: image decode: {e}"))?
        .to_rgba8();
    Ok(Page { image })
}

/// Smallest-form base64 decoder (standard alphabet,
/// optional padding). Errors are named, never panics.
pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a') as u32 + 26),
            b'0'..=b'9' => Some((c - b'0') as u32 + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if bytes.len() % 4 == 1 {
        return Err("invalid length".to_string());
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3 + 3);
    for chunk in bytes.chunks(4) {
        let mut acc: u32 = 0;
        let mut n = 0usize;
        let mut pad = 0usize;
        for &c in chunk {
            if c == b'=' {
                pad += 1;
                acc <<= 6;
            } else {
                let Some(v) = val(c) else {
                    return Err(format!("invalid character '{}'", c as char));
                };
                acc = (acc << 6) | v;
            }
            n += 1;
        }
        acc <<= 6 * (4 - n);
        let total = n - pad;
        if total >= 2 {
            out.push((acc >> 16) as u8);
        }
        if total >= 3 {
            out.push((acc >> 8) as u8);
        }
        if total >= 4 {
            out.push(acc as u8);
        }
    }
    Ok(out)
}

/// Encodes bytes as base64 (standard alphabet, padded) —
/// the rigger's atlas writer shares this one encoder.
pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let acc = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(TABLE[(acc >> 18) as usize & 63] as char);
        out.push(TABLE[(acc >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(acc >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[acc as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// A 2D affine matrix `[a b c; d e f]` mapping
/// (x,y) -> (a*x + b*y + c, d*x + e*y + f).
#[derive(Clone, Copy, Debug)]
struct Mat {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Mat {
    fn identity() -> Mat {
        Mat {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 0.0,
            e: 1.0,
            f: 0.0,
        }
    }
    fn mul(self, o: Mat) -> Mat {
        Mat {
            a: self.a * o.a + self.b * o.d,
            b: self.a * o.b + self.b * o.e,
            c: self.a * o.c + self.b * o.f + self.c,
            d: self.d * o.a + self.e * o.d,
            e: self.d * o.b + self.e * o.e,
            f: self.d * o.c + self.e * o.f + self.f,
        }
    }
    fn apply(self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.b * y + self.c,
            self.d * x + self.e * y + self.f,
        )
    }
}

/// Effective transform channels for a part or deformer
/// after bindings: (tx, ty, rotation_deg, sx, sy, opacity).
fn effective(
    model: &EstateModel,
    values: &BTreeMap<String, f64>,
    base: &crate::estate::Transform,
    bindings: &[Binding],
    is_part: bool,
) -> (f64, f64, f64, f64, f64, f64) {
    let mut tx = base.x;
    let mut ty = base.y;
    let mut rot = base.rotation.unwrap_or(0.0);
    let mut sx = base.scale_x.unwrap_or(1.0);
    let mut sy = base.scale_y.unwrap_or(1.0);
    let mut opacity = if is_part {
        base.opacity.unwrap_or(1.0)
    } else {
        1.0
    };
    for b in bindings {
        let p = model.parameter(&b.parameter).expect("validated");
        let mapped = b.from + (b.to - b.from) * normalized(p, values[&b.parameter]);
        match b.channel.as_str() {
            "translateX" => tx += mapped,
            "translateY" => ty += mapped,
            "rotate" => rot += mapped,
            "scaleX" => sx += mapped,
            "scaleY" => sy += mapped,
            "opacity" => opacity *= mapped,
            _ => {}
        }
    }
    (tx, ty, rot, sx, sy, opacity)
}

fn local_matrix(tx: f64, ty: f64, rot_deg: f64, sx: f64, sy: f64) -> Mat {
    let r = rot_deg.to_radians();
    let (s, c) = (r.sin(), r.cos());
    Mat {
        a: c * sx,
        b: -s * sy,
        c: tx,
        d: s * sx,
        e: c * sy,
        f: ty,
    }
}

/// A resolved deformer: either a world matrix, or a warp
/// (rest grid + deformed grid + the parent's matrix).
enum Resolved {
    Matrix(Mat),
    Warp {
        parent: Mat,
        rest: Vec<f64>,
        deformed: Vec<f64>,
        cols: usize,
        rows: usize,
    },
}

fn resolve_deformer(
    model: &EstateModel,
    values: &BTreeMap<String, f64>,
    d: &Deformer,
    depth: usize,
) -> Result<Resolved, String> {
    if depth > model.deformers.len() + 1 {
        return Err(format!("deformers.{}: parent chain too deep", d.id));
    }
    let parent_mat = match &d.parent {
        None => Mat::identity(),
        Some(pid) => {
            let pd = model.deformer(pid).expect("validated");
            if pd.kind.as_deref() == Some("warp") {
                // A matrix deformer under a warp: the warp
                // itself is applied by the caller when it
                // reaches the warp in the chain (the grid
                // map includes the warp's own parent), so
                // the matrix side resolves against identity
                // here. A warp under a warp is refused by
                // the validator.
                if d.kind.as_deref() == Some("warp") {
                    return Err(format!("deformers.{}: warp under a warp is refused", d.id));
                }
                Mat::identity()
            } else {
                match resolve_deformer(model, values, pd, depth + 1)? {
                    Resolved::Matrix(m) => m,
                    Resolved::Warp { .. } => {
                        return Err(format!(
                            "deformers.{}: internal: parent resolved as warp",
                            d.id
                        ));
                    }
                }
            }
        }
    };
    if d.kind.as_deref() == Some("warp") {
        let grid = d.grid.as_ref().expect("validated");
        let mut deformed = grid.points.clone();
        for w in &d.warps {
            let offs = eval_warp(w, values[&w.parameter], grid.points.len());
            for (i, o) in offs.iter().enumerate() {
                deformed[i] += o;
            }
        }
        if let Some(w) = &d.warp2d {
            let offs = eval_warp2d(
                w,
                values[&w.parameter],
                values[&w.parameter_y],
                grid.points.len(),
            );
            for (i, o) in offs.iter().enumerate() {
                deformed[i] += o;
            }
        }
        Ok(Resolved::Warp {
            parent: parent_mat,
            rest: grid.points.clone(),
            deformed,
            cols: grid.cols as usize,
            rows: grid.rows as usize,
        })
    } else {
        let pivot = d.pivot.as_ref().expect("validated");
        let base = crate::estate::Transform {
            x: 0.0,
            y: 0.0,
            rotation: None,
            scale_x: None,
            scale_y: None,
            opacity: None,
        };
        let t = d.transform.as_ref().unwrap_or(&base);
        let (tx, ty, rot, sx, sy, _) = effective(model, values, t, &d.bindings, false);
        // Local: T(pivot + t) * R * S * T(-pivot)
        let m = Mat::identity()
            .mul(Mat {
                a: 1.0,
                b: 0.0,
                c: pivot.x + tx,
                d: 0.0,
                e: 1.0,
                f: pivot.y + ty,
            })
            .mul(local_matrix(0.0, 0.0, rot, sx, sy))
            .mul(Mat {
                a: 1.0,
                b: 0.0,
                c: -pivot.x,
                d: 0.0,
                e: 1.0,
                f: -pivot.y,
            });
        Ok(Resolved::Matrix(parent_mat.mul(m)))
    }
}

/// Maps a model-space point through a warp grid:
/// locate the rest cell, bilinearly interpolate the
/// deformed control points.
fn warp_map(
    rest: &[f64],
    deformed: &[f64],
    cols: usize,
    rows: usize,
    x: f64,
    y: f64,
) -> (f64, f64) {
    let stride = cols + 1;
    let xs: Vec<f64> = (0..=cols).map(|c| rest[2 * c]).collect();
    let ys: Vec<f64> = (0..=rows).map(|r| rest[2 * (r * stride) + 1]).collect();
    let (mut ci, mut fx) = (cols - 1, 1.0f64);
    if x <= xs[0] {
        ci = 0;
        fx = 0.0;
    } else if x < xs[cols] {
        for c in 0..cols {
            if x >= xs[c] && x <= xs[c + 1] {
                ci = c;
                fx = if xs[c + 1] > xs[c] {
                    (x - xs[c]) / (xs[c + 1] - xs[c])
                } else {
                    0.0
                };
                break;
            }
        }
    }
    let (mut ri, mut fy) = (rows - 1, 1.0f64);
    if y >= ys[0] {
        ri = 0;
        fy = 0.0;
    } else if y > ys[rows] {
        for r in 0..rows {
            if y <= ys[r] && y >= ys[r + 1] {
                ri = r;
                fy = if ys[r] > ys[r + 1] {
                    (ys[r] - y) / (ys[r] - ys[r + 1])
                } else {
                    0.0
                };
                break;
            }
        }
    }
    let pt = |c: usize, r: usize| {
        let i = 2 * (r * stride + c);
        (deformed[i], deformed[i + 1])
    };
    let (ax, ay) = pt(ci, ri);
    let (bx, by) = pt(ci + 1, ri);
    let (cx, cy) = pt(ci, ri + 1);
    let (dx, dy) = pt(ci + 1, ri + 1);
    (
        (ax + (bx - ax) * fx) * (1.0 - fy) + (cx + (dx - cx) * fx) * fy,
        (ay + (by - ay) * fx) * (1.0 - fy) + (cy + (dy - cy) * fx) * fy,
    )
}

/// A part's posed geometry: world-space vertices, UVs,
/// indices, effective opacity.
pub struct PosedPart {
    /// Part id.
    pub id: String,
    /// World-space (model space) vertex positions, flat.
    pub vertices: Vec<f64>,
    /// Per-vertex UVs, flat.
    pub uvs: Vec<f64>,
    /// Triangle indices.
    pub indices: Vec<u32>,
    /// Effective opacity after bindings (0..1).
    pub opacity: f64,
}

/// Computes every part's posed geometry for a pose —
/// the shared front half of the render and the probe.
pub fn pose_geometry(
    model: &EstateModel,
    values: &BTreeMap<String, f64>,
) -> Result<Vec<PosedPart>, String> {
    let mut out = Vec::new();
    for part in &model.parts {
        out.push(pose_part(model, values, part)?);
    }
    Ok(out)
}

fn pose_part(
    model: &EstateModel,
    values: &BTreeMap<String, f64>,
    part: &Part,
) -> Result<PosedPart, String> {
    // Local vertices + UVs (mesh, or the implicit quad).
    let (mut verts, uvs, indices) = match &part.mesh {
        Some(mesh) => (
            mesh.vertices.clone(),
            mesh.uvs.clone(),
            mesh.indices.clone(),
        ),
        None => {
            let uv = part
                .texture
                .as_ref()
                .map(|t| t.uv.clone())
                .unwrap_or(crate::estate::UvRect {
                    x: 0.0,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0,
                });
            let verts = vec![-0.5, -0.5, 0.5, -0.5, 0.5, 0.5, -0.5, 0.5];
            let uvs = vec![
                uv.x,
                uv.y + uv.height,
                uv.x + uv.width,
                uv.y + uv.height,
                uv.x + uv.width,
                uv.y,
                uv.x,
                uv.y,
            ];
            (verts, uvs, vec![0, 1, 2, 0, 2, 3])
        }
    };
    // Part warps, in local space.
    if part.mesh.is_some() {
        let n = verts.len();
        for w in &part.warps {
            let offs = eval_warp(w, values[&w.parameter], n);
            for i in 0..n {
                verts[i] += offs[i];
            }
        }
        let mut all2d: Vec<&crate::estate::Warp2d> = Vec::new();
        if let Some(w) = &part.warp2d {
            all2d.push(w);
        }
        all2d.extend(part.warps2d.iter());
        for w in all2d {
            let offs = eval_warp2d(w, values[&w.parameter], values[&w.parameter_y], n);
            for i in 0..n {
                verts[i] += offs[i];
            }
        }
    }
    // Local -> model space through the part transform.
    let (tx, ty, rot, sx, sy, opacity) =
        effective(model, values, &part.transform, &part.bindings, true);
    let m = local_matrix(tx, ty, rot, sx, sy);
    let mut world: Vec<f64> = Vec::with_capacity(verts.len());
    for i in 0..verts.len() / 2 {
        let (x, y) = m.apply(verts[2 * i] * part.width, verts[2 * i + 1] * part.height);
        world.push(x);
        world.push(y);
    }
    // Deformer chain, innermost first.
    let mut chain: Vec<&Deformer> = Vec::new();
    let mut cur = part.deformer.as_deref();
    while let Some(id) = cur {
        let d = model.deformer(id).expect("validated");
        chain.push(d);
        cur = d.parent.as_deref();
    }
    for d in chain {
        match resolve_deformer(model, values, d, 0)? {
            Resolved::Matrix(mm) => {
                for i in 0..world.len() / 2 {
                    let (x, y) = mm.apply(world[2 * i], world[2 * i + 1]);
                    world[2 * i] = x;
                    world[2 * i + 1] = y;
                }
            }
            Resolved::Warp {
                parent,
                rest,
                deformed,
                cols,
                rows,
            } => {
                for i in 0..world.len() / 2 {
                    let (x, y) =
                        warp_map(&rest, &deformed, cols, rows, world[2 * i], world[2 * i + 1]);
                    let (x, y) = parent.apply(x, y);
                    world[2 * i] = x;
                    world[2 * i + 1] = y;
                }
            }
        }
    }
    Ok(PosedPart {
        id: part.id.clone(),
        vertices: world,
        uvs,
        indices,
        opacity,
    })
}

/// Rasterises one triangle-sampled part into a coverage
/// and colour buffer at canvas resolution. Returns the
/// premultiplied RGBA f32 buffer plus the alpha-coverage
/// mask at the >= 0.5 convention.
fn raster_part(
    posed: &PosedPart,
    part: &Part,
    page: Option<&Page>,
    w: usize,
    h: usize,
    cw: f64,
    ch: f64,
) -> (Vec<f32>, Vec<bool>) {
    let mut buf = vec![0.0f32; w * h * 4];
    let mut cover = vec![false; w * h];
    let to_px = |x: f64, y: f64| ((x + cw / 2.0), (ch / 2.0 - y));
    for tri in posed.indices.chunks_exact(3) {
        let idx = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let p: Vec<(f64, f64)> = idx
            .iter()
            .map(|&i| to_px(posed.vertices[2 * i], posed.vertices[2 * i + 1]))
            .collect();
        let uv: Vec<(f64, f64)> = idx
            .iter()
            .map(|&i| (posed.uvs[2 * i], posed.uvs[2 * i + 1]))
            .collect();
        let (min_x, max_x) = (
            p.iter()
                .map(|q| q.0)
                .fold(f64::INFINITY, f64::min)
                .floor()
                .max(0.0) as i64,
            p.iter()
                .map(|q| q.0)
                .fold(f64::NEG_INFINITY, f64::max)
                .ceil()
                .min(w as f64 - 1.0) as i64,
        );
        let (min_y, max_y) = (
            p.iter()
                .map(|q| q.1)
                .fold(f64::INFINITY, f64::min)
                .floor()
                .max(0.0) as i64,
            p.iter()
                .map(|q| q.1)
                .fold(f64::NEG_INFINITY, f64::max)
                .ceil()
                .min(h as f64 - 1.0) as i64,
        );
        if max_x < min_x || max_y < min_y {
            continue;
        }
        let denom = (p[1].1 - p[2].1) * (p[0].0 - p[2].0) + (p[2].0 - p[1].0) * (p[0].1 - p[2].1);
        if denom == 0.0 {
            continue;
        }
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let (fx, fy) = (px as f64 + 0.5, py as f64 + 0.5);
                let w0 =
                    ((p[1].1 - p[2].1) * (fx - p[2].0) + (p[2].0 - p[1].0) * (fy - p[2].1)) / denom;
                let w1 =
                    ((p[2].1 - p[0].1) * (fx - p[2].0) + (p[0].0 - p[2].0) * (fy - p[2].1)) / denom;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                    continue;
                }
                let u = w0 * uv[0].0 + w1 * uv[1].0 + w2 * uv[2].0;
                let v = w0 * uv[0].1 + w1 * uv[1].1 + w2 * uv[2].1;
                let (mut r, mut g, mut b, mut a) =
                    (part.color[0], part.color[1], part.color[2], part.color[3]);
                if let Some(page) = page {
                    let (iw, ih) = page.image.dimensions();
                    let sx = ((u.clamp(0.0, 1.0) * iw as f64) as u32).min(iw - 1);
                    let sy = ((v.clamp(0.0, 1.0) * ih as f64) as u32).min(ih - 1);
                    let texel = page.image.get_pixel(sx, sy).0;
                    r *= texel[0] as f64 / 255.0;
                    g *= texel[1] as f64 / 255.0;
                    b *= texel[2] as f64 / 255.0;
                    a *= texel[3] as f64 / 255.0;
                }
                a *= posed.opacity;
                if a <= 0.0 {
                    continue;
                }
                let o = (py as usize * w + px as usize) * 4;
                // One sample per pixel per part: keep the
                // strongest sample (deterministic; parts
                // are drawn whole, in order).
                if a as f32 >= buf[o + 3] {
                    buf[o] = (r * a) as f32;
                    buf[o + 1] = (g * a) as f32;
                    buf[o + 2] = (b * a) as f32;
                    buf[o + 3] = a as f32;
                }
                if a >= 0.5 {
                    cover[py as usize * w + px as usize] = true;
                }
            }
        }
    }
    (buf, cover)
}

/// Renders one pose to an RGBA frame. Deterministic:
/// the same model + pose always produces the same bytes.
pub fn render_pose(model: &EstateModel, pose: &BTreeMap<String, f64>) -> Result<RgbaImage, String> {
    crate::estate::validate(model)?;
    let values = pose_values(model, pose)?;
    let (cw, ch) = (model.canvas.width, model.canvas.height);
    if cw > MAX_RENDER_EDGE as f64 || ch > MAX_RENDER_EDGE as f64 {
        return Err(format!(
            "canvas: driven render is capped at {MAX_RENDER_EDGE}px per edge, got {cw}x{ch}"
        ));
    }
    let (w, h) = (cw as usize, ch as usize);
    let mut pages: Vec<Page> = Vec::new();
    for (i, t) in model.textures.iter().enumerate() {
        pages.push(decode_texture(&t.source, i)?);
    }
    let posed = pose_geometry(model, &values)?;
    // Coverage of every part, for clip + occlusion.
    let mut order: Vec<usize> = (0..model.parts.len()).collect();
    order.sort_by_key(|&i| model.parts[i].order);
    let mut covers: BTreeMap<String, Vec<bool>> = BTreeMap::new();
    let mut buffers: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    for &i in &order {
        let part = &model.parts[i];
        let page = part.texture.as_ref().and_then(|t| pages.get(t.index));
        let (buf, cover) = raster_part(&posed[i], part, page, w, h, cw, ch);
        covers.insert(part.id.clone(), cover);
        buffers.insert(part.id.clone(), buf);
    }
    let mut frame = vec![0.0f32; w * h * 4];
    for &i in &order {
        let part = &model.parts[i];
        let buf = &buffers[&part.id];
        // Occlusion amount at this pose.
        let occ_amount = part.occlusion.as_ref().map(|occ| {
            let v = values[&occ.parameter];
            let stops = &occ.stops;
            if v <= stops[0].value {
                stops[0].amount
            } else if v >= stops[stops.len() - 1].value {
                stops[stops.len() - 1].amount
            } else {
                let mut amt = stops[stops.len() - 1].amount;
                for pair in stops.windows(2) {
                    if v >= pair[0].value && v <= pair[1].value {
                        let t = if pair[1].value > pair[0].value {
                            (v - pair[0].value) / (pair[1].value - pair[0].value)
                        } else {
                            0.0
                        };
                        amt = pair[0].amount + (pair[1].amount - pair[0].amount) * t;
                    }
                }
                amt
            }
        });
        let occ_cover: Option<Vec<bool>> = part.occlusion.as_ref().map(|occ| {
            let mut union = vec![false; w * h];
            for by in &occ.by {
                for (n, c) in covers[by].iter().enumerate() {
                    union[n] |= *c;
                }
            }
            union
        });
        for px in 0..w * h {
            let mut a = buf[px * 4 + 3];
            if a <= 0.0 {
                continue;
            }
            if let Some(clip) = &part.clip {
                let inside = clip.masks.iter().any(|m| covers[m][px]);
                if !inside {
                    continue;
                }
            }
            if let (Some(amount), Some(cover)) = (occ_amount, &occ_cover) {
                if cover[px] {
                    a *= 1.0 - amount as f32;
                    if a <= 0.0 {
                        continue;
                    }
                }
            }
            let scale = a / buf[px * 4 + 3];
            let (sr, sg, sb) = (
                buf[px * 4] * scale,
                buf[px * 4 + 1] * scale,
                buf[px * 4 + 2] * scale,
            );
            let da = frame[px * 4 + 3];
            let out_a = a + da * (1.0 - a);
            frame[px * 4] = sr + frame[px * 4] * (1.0 - a);
            frame[px * 4 + 1] = sg + frame[px * 4 + 1] * (1.0 - a);
            frame[px * 4 + 2] = sb + frame[px * 4 + 2] * (1.0 - a);
            frame[px * 4 + 3] = out_a;
        }
    }
    let mut img = RgbaImage::new(w as u32, h as u32);
    for px in 0..w * h {
        let a = frame[px * 4 + 3].clamp(0.0, 1.0);
        let un = |v: f32| {
            if a > 0.0 {
                ((v / a).clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                0
            }
        };
        img.put_pixel(
            (px % w) as u32,
            (px / w) as u32,
            Rgba([
                un(frame[px * 4]),
                un(frame[px * 4 + 1]),
                un(frame[px * 4 + 2]),
                (a * 255.0).round() as u8,
            ]),
        );
    }
    Ok(img)
}

/// Encodes a frame as PNG bytes (deterministic for the
/// same frame).
pub fn render_pose_png(
    model: &EstateModel,
    pose: &BTreeMap<String, f64>,
) -> Result<Vec<u8>, String> {
    let img = render_pose(model, pose)?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("render: PNG encode: {e}"))?;
    Ok(out.into_inner())
}

/// A tiny deterministic FNV-1a hash of bytes, hex —
/// frame identity for probe/render reports.
pub fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}
