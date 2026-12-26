//! The rasterised viewport (Phase 3 Step 4): a
//! software rasteriser over the live document and the
//! pointer path that turns viewport pixels back into
//! stroke samples. Both halves are pure functions of
//! the document — same document, same size, same
//! bytes, on every face and in every process (the
//! gate (d) legs pin exactly that).
//!
//! The view: orthographic, looking down −Z at the
//! document's XY bounds (the front view). The frame
//! is derived from the bounds alone: centre = the
//! bounds centre, radius = max(x half-extent, y
//! half-extent). A world point (x, y) maps to
//! normalised device coordinates
//! ndc = ((x − cx)/r, (y − cy)/r), and to pixels by
//! px = (ndc.x·0.5 + 0.5)·w − 0.5,
//! py = (0.5 − ndc.y·0.5)·h − 0.5 (pixel centres).
//!
//! The rasteriser: faces fan-triangulated in recorded
//! order, pixel-centre coverage by barycentric test,
//! a z-buffer in which a strictly greater interpolated
//! world z replaces (ties keep the earlier face —
//! index order decides), flat shading per fan
//! triangle: grey = 40 + 200·max(0, n̂.z) for the
//! triangle's unit normal n̂, background grey 16. The
//! frame is encoded as a 24-bit BMP by hand (bottom-up
//! rows, 4-byte row padding) — no image crate, no
//! external state, byte-determined by the document.
//!
//! The pointer path: a pixel (px, py) unprojects to
//! ndc by the inverse map, then onto the VIEW SPHERE
//! — centre (cx, cy, cz), radius r — taking the front
//! hemisphere z = cz + r·sqrt(1 − ndc.x² − ndc.y²)
//! inside the unit disc, and onto the view plane
//! z = cz outside it (continuous at the rim, where
//! the sphere term is 0). Refusals are by name and
//! leave the document and the op-log untouched (the
//! capture mutates nothing at all): a non-finite
//! pixel coordinate refuses `PointerNonFiniteCoordinate`,
//! a zero viewport dimension refuses
//! `PointerNonFiniteParameter`, a pixel outside the
//! viewport refuses `PointerOutOfViewport`, and an
//! empty pixel list refuses `PointerEmptyStroke`.

use crate::doc::{MeshDoc, MeshRefusal};

/// The default square render size for the script
/// faces' `render` verb and the GUI's `--render`.
pub const DEFAULT_RENDER_SIZE: u32 = 256;

/// The largest render size the rasteriser accepts
/// (a bound, named in the refusal).
pub const MAX_RENDER_SIZE: u32 = 4096;

const BACKGROUND: u8 = 16;

/// The view frame derived from a document's bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewFrame {
    pub centre: [f32; 3],
    pub radius: f32,
}

/// Derive the frame: bounds centre; radius the
/// larger of the x/y half-extents (1.0 for a
/// degenerate point document, so the map stays
/// finite).
pub fn view_frame(doc: &MeshDoc) -> ViewFrame {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in &doc.positions {
        for i in 0..3 {
            min[i] = min[i].min(p[i]);
            max[i] = max[i].max(p[i]);
        }
    }
    if doc.positions.is_empty() {
        return ViewFrame {
            centre: [0.0; 3],
            radius: 1.0,
        };
    }
    let centre = [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
    ];
    let radius = ((max[0] - min[0]) * 0.5).max((max[1] - min[1]) * 0.5);
    ViewFrame {
        centre,
        radius: if radius > 0.0 { radius } else { 1.0 },
    }
}

fn world_to_pixel(frame: &ViewFrame, size: u32, p: [f32; 3]) -> [f32; 2] {
    let ndc_x = (p[0] - frame.centre[0]) / frame.radius;
    let ndc_y = (p[1] - frame.centre[1]) / frame.radius;
    [
        (ndc_x * 0.5 + 0.5) * size as f32 - 0.5,
        (0.5 - ndc_y * 0.5) * size as f32 - 0.5,
    ]
}

/// Render the document's front view at `size`×`size`
/// and return the BMP bytes.
pub fn render_bmp(doc: &MeshDoc, size: u32) -> Result<Vec<u8>, MeshRefusal> {
    if size == 0 || size > MAX_RENDER_SIZE {
        return Err(MeshRefusal::new(
            "RenderSizeOutOfBounds",
            format!("render size {size} is outside 1..={MAX_RENDER_SIZE}"),
        ));
    }
    let frame = view_frame(doc);
    let n = size as usize;
    let mut grey = vec![BACKGROUND; n * n];
    let mut depth = vec![f32::NEG_INFINITY; n * n];
    for face in &doc.faces {
        if face.len() < 3 {
            continue;
        }
        let p0 = doc.positions[face[0] as usize];
        for k in 1..face.len() - 1 {
            let pa = doc.positions[face[k] as usize];
            let pb = doc.positions[face[k + 1] as usize];
            raster_triangle(&frame, size, p0, pa, pb, &mut grey, &mut depth);
        }
    }
    Ok(encode_bmp(&grey, size))
}

fn raster_triangle(
    frame: &ViewFrame,
    size: u32,
    p0: [f32; 3],
    pa: [f32; 3],
    pb: [f32; 3],
    grey: &mut [u8],
    depth: &mut [f32],
) {
    let s0 = world_to_pixel(frame, size, p0);
    let s1 = world_to_pixel(frame, size, pa);
    let s2 = world_to_pixel(frame, size, pb);
    // Flat shading from the world-space fan normal.
    let u = [pa[0] - p0[0], pa[1] - p0[1], pa[2] - p0[2]];
    let v = [pb[0] - p0[0], pb[1] - p0[1], pb[2] - p0[2]];
    let cr = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let len = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
    let facing = if len > 0.0 {
        (cr[2] / len).max(0.0)
    } else {
        0.0
    };
    let shade = (40.0 + 200.0 * facing).round().clamp(0.0, 255.0) as u8;

    let area2 = (s1[0] - s0[0]) * (s2[1] - s0[1]) - (s2[0] - s0[0]) * (s1[1] - s0[1]);
    if area2 == 0.0 {
        return;
    }
    let n = size as i64;
    let min_x = (s0[0].min(s1[0]).min(s2[0]).floor() as i64).max(0);
    let max_x = (s0[0].max(s1[0]).max(s2[0]).ceil() as i64).min(n - 1);
    let min_y = (s0[1].min(s1[1]).min(s2[1]).floor() as i64).max(0);
    let max_y = (s0[1].max(s1[1]).max(s2[1]).ceil() as i64).min(n - 1);
    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let x = px as f32;
            let y = py as f32;
            let w0 = ((s1[0] - x) * (s2[1] - y) - (s2[0] - x) * (s1[1] - y)) / area2;
            let w1 = ((s2[0] - x) * (s0[1] - y) - (s0[0] - x) * (s2[1] - y)) / area2;
            let w2 = 1.0 - w0 - w1;
            if w0 < -1e-6 || w1 < -1e-6 || w2 < -1e-6 {
                continue;
            }
            let z = w0 * p0[2] + w1 * pa[2] + w2 * pb[2];
            let idx = py as usize * size as usize + px as usize;
            if z > depth[idx] {
                depth[idx] = z;
                grey[idx] = shade;
            }
        }
    }
}

/// Encode a square greyscale image as a 24-bit BMP:
/// BITMAPFILEHEADER (14) + BITMAPINFOHEADER (40),
/// rows bottom-up, each row zero-padded to 4 bytes.
fn encode_bmp(grey: &[u8], size: u32) -> Vec<u8> {
    let n = size as usize;
    let row_bytes = n * 3;
    let padded_row = (row_bytes + 3) & !3;
    let image_bytes = padded_row * n;
    let file_bytes = 54 + image_bytes;
    let mut out = Vec::with_capacity(file_bytes);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_bytes as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]); // reserved
    out.extend_from_slice(&54u32.to_le_bytes()); // data offset
    out.extend_from_slice(&40u32.to_le_bytes()); // DIB size
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes()); // positive: bottom-up
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&24u16.to_le_bytes()); // bpp
    out.extend_from_slice(&0u32.to_le_bytes()); // no compression
    out.extend_from_slice(&(image_bytes as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]); // ppm + palette counts
    for row in (0..n).rev() {
        for col in 0..n {
            let g = grey[row * n + col];
            out.extend_from_slice(&[g, g, g]); // B, G, R
        }
        for _ in row_bytes..padded_row {
            out.push(0);
        }
    }
    out
}

/// Unproject viewport pixels to stroke sample
/// positions on the view sphere / view plane (see
/// the module doc for the exact map and the refusal
/// names).
pub fn capture_pointer_stroke(
    doc: &MeshDoc,
    size: (u32, u32),
    pixels: &[[f32; 2]],
) -> Result<Vec<[f32; 3]>, MeshRefusal> {
    if size.0 == 0 || size.1 == 0 {
        return Err(MeshRefusal::new(
            "PointerNonFiniteParameter",
            format!(
                "viewport size {}x{} has a zero dimension",
                size.0, size.1
            ),
        ));
    }
    if pixels.is_empty() {
        return Err(MeshRefusal::new(
            "PointerEmptyStroke",
            "a pointer stroke records at least one pixel".to_string(),
        ));
    }
    let frame = view_frame(doc);
    let mut out = Vec::with_capacity(pixels.len());
    for &[px, py] in pixels {
        if !px.is_finite() || !py.is_finite() {
            return Err(MeshRefusal::new(
                "PointerNonFiniteCoordinate",
                format!("pointer coordinate ({px}, {py}) is not finite"),
            ));
        }
        if px < 0.0 || py < 0.0 || px >= size.0 as f32 || py >= size.1 as f32 {
            return Err(MeshRefusal::new(
                "PointerOutOfViewport",
                format!(
                    "pointer coordinate ({px}, {py}) is outside the {}x{} viewport",
                    size.0, size.1
                ),
            ));
        }
        let ndc_x = ((px + 0.5) / size.0 as f32) * 2.0 - 1.0;
        // The exact inverse of the render map
        // (py = (0.5 - ndc_y/2) * h - 0.5): ndc_y is
        // +1 at the top row, -1 at the bottom. (The
        // first form, 1 - (2(py+.5)/h - 1), was off by
        // one — it put the centre pixel at ndc_y = 1;
        // caught by the Step 4 centre-pixel leg.)
        let ndc_y = 1.0 - 2.0 * ((py + 0.5) / size.1 as f32);
        let d2 = ndc_x * ndc_x + ndc_y * ndc_y;
        let z = if d2 <= 1.0 {
            frame.centre[2] + frame.radius * (1.0 - d2).sqrt()
        } else {
            frame.centre[2]
        };
        out.push([
            frame.centre[0] + ndc_x * frame.radius,
            frame.centre[1] + ndc_y * frame.radius,
            z,
        ]);
    }
    Ok(out)
}
