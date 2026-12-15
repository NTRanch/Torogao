//! Occlusion completion: what a parent part shows in the
//! hole a child leaves when the child moves away.
//!
//! The named completion set, under the estate completion
//! discipline (the inochi2d authoring skill's section 1.2:
//! parts are drawn complete under overlaps; hidden surfaces
//! are completed, never left to chance). Four `under`
//! modes, all deterministic interpolations of the paint
//! surrounding the hole — no generative step anywhere:
//!
//! - `Extend(n)` — the surrounding paint extends n pixels
//!   into the hole (nearest-source-colour flood, breadth
//!   first). Deeper pixels stay transparent: the band is
//!   sized from the travel the child is expected to make.
//! - `InterpX` — each hole pixel interpolates between the
//!   nearest paint to its left and right on its row.
//! - `InterpY` — the same down its column.
//! - `Skin` — a two-dimensional interpolation with outlier
//!   suppression (per-channel median of the known
//!   neighbourhood, filled in distance order), for small
//!   holes surrounded by near-uniform paint: a stray dark
//!   blotch in the neighbourhood is a minority and the
//!   median discards it.
//!
//! Plus the two corrections that ride along:
//!
//! - **Inlays** paint a named flat colour over a region of
//!   the completed part, for the residual artefacts an
//!   interpolation cannot remove.
//! - **Retain** restores colours a split distorted: where
//!   one layer contributes at least half of a pixel, that
//!   layer's colour is set back to the parent's, because
//!   the majority contributor is the pixel's owner.

use crate::common::{AssemblyError, Result};
use crate::raster::{Mask, Pixel, Raster, premultiply};

/// Largest `under` extension, in pixels (the format's
/// 0..=100 bound).
pub const UNDER_EXTEND_MAX_PX: u32 = 100;

/// Default `under` when a cut declares none: a 3 px paint
/// extension, the study format's own default.
pub const UNDER_EXTEND_DEFAULT_PX: u32 = 3;

/// Alpha at or above which a pixel counts as inside for
/// the retain `--inside` bound (the format's "half opacity
/// or better").
pub const RETAIN_INSIDE_ALPHA_MIN: u8 = 128;

/// The under-mode a cut declares for the hole it leaves in
/// its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnderMode {
    /// Extend surrounding paint this many pixels (0..=100).
    Extend(u32),
    /// Interpolate left-right across the hole.
    InterpX,
    /// Interpolate top-bottom across the hole.
    InterpY,
    /// Two-dimensional outlier-suppressed interpolation.
    Skin,
}

impl UnderMode {
    /// The mode's name in documents and reports.
    pub fn name(&self) -> String {
        match self {
            UnderMode::Extend(px) => format!("extend-{px}"),
            UnderMode::InterpX => "x".to_string(),
            UnderMode::InterpY => "y".to_string(),
            UnderMode::Skin => "skin".to_string(),
        }
    }
}

fn unpremultiply(quad: [f64; 4]) -> Pixel {
    if quad[3] <= 0.0 {
        return [0, 0, 0, 0];
    }
    let mut out = [0u8; 4];
    for channel in 0..3 {
        let value = (quad[channel] / quad[3]) * 255.0;
        out[channel] = value.round().clamp(0.0, 255.0) as u8;
    }
    out[3] = (quad[3] * 255.0).round().clamp(0.0, 255.0) as u8;
    out
}

const NEIGHBOURS_8: [(i64, i64); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

fn inside(x: i64, y: i64, width: u32, height: u32) -> Option<(u32, u32)> {
    if x >= 0 && y >= 0 && x < width as i64 && y < height as i64 {
        Some((x as u32, y as u32))
    } else {
        None
    }
}

/// Fill `hole` pixels of `image` with paint derived from
/// `source` (the original art) under `mode`; returns the
/// number of pixels painted. Pixels a mode cannot reach
/// keep whatever `image` already holds (transparent, for a
/// freshly cut parent).
pub fn fill_hole(image: &mut Raster, source: &Raster, hole: &Mask, mode: UnderMode) -> u64 {
    match mode {
        UnderMode::Extend(px) => fill_extend(image, source, hole, px),
        UnderMode::InterpX => fill_interp_axis(image, source, hole, true),
        UnderMode::InterpY => fill_interp_axis(image, source, hole, false),
        UnderMode::Skin => fill_skin(image, source, hole),
    }
}

fn fill_extend(image: &mut Raster, source: &Raster, hole: &Mask, max_depth: u32) -> u64 {
    if max_depth == 0 {
        return 0;
    }
    let (width, height) = (hole.width(), hole.height());
    // Breadth-first over hole pixels, seeded by the source
    // pixel each frontier pixel touches. Queue order is
    // scan order; the first visitor wins — deterministic.
    let mut depth: Vec<u32> = vec![0; hole.bits().len()];
    let mut queue: std::collections::VecDeque<(u32, u32, Pixel)> =
        std::collections::VecDeque::new();
    for y in 0..height {
        for x in 0..width {
            if !hole.get(x, y) {
                continue;
            }
            if let Some(seed) = first_source_neighbour(source, hole, x, y) {
                depth[(y as usize) * (width as usize) + (x as usize)] = 1;
                queue.push_back((x, y, seed));
            }
        }
    }
    let mut painted = 0u64;
    while let Some((x, y, colour)) = queue.pop_front() {
        let d = depth[(y as usize) * (width as usize) + (x as usize)];
        if d > max_depth {
            continue;
        }
        image.set(x, y, colour);
        painted += 1;
        if d == max_depth {
            continue;
        }
        for (dx, dy) in NEIGHBOURS_8 {
            if let Some((nx, ny)) = inside(x as i64 + dx, y as i64 + dy, width, height) {
                let index = (ny as usize) * (width as usize) + (nx as usize);
                if hole.get(nx, ny) && depth[index] == 0 {
                    depth[index] = d + 1;
                    queue.push_back((nx, ny, colour));
                }
            }
        }
    }
    painted
}

fn first_source_neighbour(source: &Raster, hole: &Mask, x: u32, y: u32) -> Option<Pixel> {
    for (dx, dy) in NEIGHBOURS_8 {
        if let Some((nx, ny)) = inside(x as i64 + dx, y as i64 + dy, hole.width(), hole.height()) {
            if !hole.get(nx, ny) {
                return Some(source.get(nx, ny));
            }
        }
    }
    None
}

fn fill_interp_axis(image: &mut Raster, source: &Raster, hole: &Mask, horizontal: bool) -> u64 {
    let (width, height) = (hole.width(), hole.height());
    let (outer, inner) = if horizontal {
        (height, width)
    } else {
        (width, height)
    };
    let at = |o: u32, i: u32| -> (u32, u32) { if horizontal { (i, o) } else { (o, i) } };
    let mut painted = 0u64;
    for o in 0..outer {
        let mut i = 0u32;
        while i < inner {
            let (x, y) = at(o, i);
            if !hole.get(x, y) {
                i += 1;
                continue;
            }
            // One maximal run of hole pixels on this line.
            let run_start = i;
            while i < inner {
                let (hx, hy) = at(o, i);
                if !hole.get(hx, hy) {
                    break;
                }
                i += 1;
            }
            let run_end = i; // exclusive
            let left = if run_start > 0 {
                let (lx, ly) = at(o, run_start - 1);
                Some((run_start - 1, source.get(lx, ly)))
            } else {
                None
            };
            let right = if run_end < inner {
                let (rx, ry) = at(o, run_end);
                Some((run_end, source.get(rx, ry)))
            } else {
                None
            };
            for j in run_start..run_end {
                let (px, py) = at(o, j);
                let value = match (left, right) {
                    (Some((lx, lp)), Some((rx, rp))) => {
                        let dl = (j - lx) as f64;
                        let dr = (rx - j) as f64;
                        let lpq = premultiply(lp);
                        let rpq = premultiply(rp);
                        let mut quad = [0.0f64; 4];
                        for channel in 0..4 {
                            quad[channel] = (lpq[channel] * dr + rpq[channel] * dl) / (dl + dr);
                        }
                        unpremultiply(quad)
                    }
                    (Some((_, lp)), None) => lp,
                    (None, Some((_, rp))) => rp,
                    (None, None) => continue,
                };
                image.set(px, py, value);
                painted += 1;
            }
        }
    }
    painted
}

fn fill_skin(image: &mut Raster, source: &Raster, hole: &Mask) -> u64 {
    let (width, height) = (hole.width(), hole.height());
    // Distance layers first (breadth-first over the hole),
    // then fill layer by layer: a pixel's known neighbours
    // are source pixels and earlier layers — the fill is a
    // deterministic function of the hole and the source.
    let mut layer: Vec<u32> = vec![0; hole.bits().len()];
    let mut queue: std::collections::VecDeque<(u32, u32)> = std::collections::VecDeque::new();
    let mut max_layer = 0u32;
    for y in 0..height {
        for x in 0..width {
            if hole.get(x, y) && first_source_neighbour(source, hole, x, y).is_some() {
                layer[(y as usize) * (width as usize) + (x as usize)] = 1;
                queue.push_back((x, y));
                max_layer = 1;
            }
        }
    }
    while let Some((x, y)) = queue.pop_front() {
        let d = layer[(y as usize) * (width as usize) + (x as usize)];
        for (dx, dy) in NEIGHBOURS_8 {
            if let Some((nx, ny)) = inside(x as i64 + dx, y as i64 + dy, width, height) {
                let index = (ny as usize) * (width as usize) + (nx as usize);
                if hole.get(nx, ny) && layer[index] == 0 {
                    layer[index] = d + 1;
                    max_layer = max_layer.max(d + 1);
                    queue.push_back((nx, ny));
                }
            }
        }
    }
    let mut painted = 0u64;
    let mut filled: Vec<bool> = vec![false; hole.bits().len()];
    for d in 1..=max_layer {
        for y in 0..height {
            for x in 0..width {
                let index = (y as usize) * (width as usize) + (x as usize);
                if !hole.get(x, y) || layer[index] != d {
                    continue;
                }
                let mut samples: Vec<Pixel> = Vec::with_capacity(8);
                for (dx, dy) in NEIGHBOURS_8 {
                    if let Some((nx, ny)) = inside(x as i64 + dx, y as i64 + dy, width, height) {
                        let nindex = (ny as usize) * (width as usize) + (nx as usize);
                        if !hole.get(nx, ny) {
                            samples.push(source.get(nx, ny));
                        } else if filled[nindex] {
                            samples.push(image.get(nx, ny));
                        }
                    }
                }
                if samples.is_empty() {
                    continue;
                }
                image.set(x, y, median_pixel(&samples));
                filled[index] = true;
                painted += 1;
            }
        }
    }
    painted
}

/// Per-channel lower median of a sample set: the
/// outlier-suppressed centre — a minority colour in the
/// neighbourhood cannot move it.
fn median_pixel(samples: &[Pixel]) -> Pixel {
    let mut out = [0u8; 4];
    for channel in 0..4 {
        let mut values: Vec<u8> = samples.iter().map(|px| px[channel]).collect();
        values.sort_unstable();
        out[channel] = values[(values.len() - 1) / 2];
    }
    out
}

/// Paint a flat colour over `image` wherever `region`
/// claims, source-over. Returns the painted pixel count.
pub fn apply_inlay(image: &mut Raster, region: &Mask, colour: Pixel) -> u64 {
    let colour_quad = premultiply(colour);
    let mut painted = 0u64;
    for y in 0..region.height() {
        for x in 0..region.width() {
            if region.get(x, y) {
                let base = premultiply(image.get(x, y));
                let keep = 1.0 - colour_quad[3];
                let quad = [
                    colour_quad[0] + base[0] * keep,
                    colour_quad[1] + base[1] * keep,
                    colour_quad[2] + base[2] * keep,
                    colour_quad[3] + base[3] * keep,
                ];
                image.set(x, y, unpremultiply(quad));
                painted += 1;
            }
        }
    }
    painted
}

/// Restore majority-contributor colours: for every pixel
/// where exactly one front-most layer contributes at least
/// half of the composited pixel, set that layer's colour
/// back to the parent's colour (its alpha is untouched —
/// the split owns the shape, the parent owns the colour).
/// `layers` are back-to-front. When `inside` is given,
/// only pixels where its alpha reaches
/// [`RETAIN_INSIDE_ALPHA_MIN`] are eligible. Returns the
/// number of corrected pixels.
pub fn retain(parent: &Raster, layers: &mut [&mut Raster], inside: Option<&Raster>) -> Result<u64> {
    for layer in layers.iter() {
        if layer.width() != parent.width() || layer.height() != parent.height() {
            return Err(AssemblyError::new(
                "CANVAS_MISMATCH",
                format!(
                    "retain layer canvas {}x{} does not match parent {}x{}",
                    layer.width(),
                    layer.height(),
                    parent.width(),
                    parent.height()
                ),
            ));
        }
    }
    if let Some(bound) = inside {
        if bound.width() != parent.width() || bound.height() != parent.height() {
            return Err(AssemblyError::new(
                "CANVAS_MISMATCH",
                "retain inside canvas does not match parent canvas".to_string(),
            ));
        }
    }
    let mut corrected = 0u64;
    let mut weights = vec![0.0f64; layers.len()];
    for index in 0..parent.len() {
        if let Some(bound) = inside {
            if bound.pixels()[index][3] < RETAIN_INSIDE_ALPHA_MIN {
                continue;
            }
        }
        let parent_pixel = parent.pixels()[index];
        if parent_pixel[3] == 0 {
            continue;
        }
        // Visibility weights: w_i = a_i * prod_{j>i}(1-a_j).
        let count = layers.len();
        let mut occluded = 1.0f64;
        let mut total = 0.0f64;
        for i in (0..count).rev() {
            let alpha = layers[i].pixels()[index][3] as f64 / 255.0;
            weights[i] = alpha * occluded;
            total += weights[i];
            occluded *= 1.0 - alpha;
        }
        if total <= 0.0 {
            continue;
        }
        // The frontmost layer at or over half the pixel is
        // its owner; correct that one.
        let mut owner: Option<usize> = None;
        for i in (0..count).rev() {
            if weights[i] >= total / 2.0 && weights[i] > 0.0 {
                owner = Some(i);
                break;
            }
        }
        if let Some(i) = owner {
            let pixel = &mut layers[i].pixels_mut()[index];
            if pixel[0] != parent_pixel[0]
                || pixel[1] != parent_pixel[1]
                || pixel[2] != parent_pixel[2]
            {
                pixel[0] = parent_pixel[0];
                pixel[1] = parent_pixel[1];
                pixel[2] = parent_pixel[2];
                corrected += 1;
            }
        }
    }
    Ok(corrected)
}
