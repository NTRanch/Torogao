//! Mechanism (a): blendshape thumbnail masks.
//!
//! For one blendshape, each vertex's delta magnitude becomes a weight
//! (`clamp01(|Δ| / (0.2 · max|Δ|))`, zeroed below a raw 0.01), the
//! weighted mesh is rasterized in projected space with barycentric
//! edge functions, and the resulting mask shades a captured thumbnail
//! by `lerp(0.25, 1, smoothstep(mask))`. The capture itself is the
//! host's; this module is the deterministic mask mechanism under it,
//! plus the affected-viewport rect and the disk-cache key.
//!
//! Behavioural spec: the decompile census of record
//! (RUN2-DAYZUKE-DECOMPILE-CENSUS-20261210.md). All constants below
//! are the spec's, named once here.

use sha2::{Digest, Sha256};

use crate::error::{ExpressionError, Result};

/// The thumbnail-cache format tag; part of every cache key's context.
pub const THUMBNAIL_FORMAT: &str = "torogao-expression-thumb/1";

/// A weight is the delta magnitude over this fraction of the maximum.
pub const WEIGHT_SCALE_OF_MAX: f64 = 0.2;
/// Deltas whose raw magnitude is below this contribute weight zero.
pub const RAW_WEIGHT_CUTOFF: f64 = 0.01;
/// A pixel centre is inside a triangle when every barycentric
/// coordinate is at least this (a small negative tolerance).
pub const INSIDE_TOLERANCE: f64 = -0.001;
/// Triangles whose projected signed area is at most this are skipped.
pub const MIN_SIGNED_AREA: f64 = 1e-5;
/// The affected rect covers vertices at or above this fraction of
/// the maximum delta magnitude.
pub const RECT_FRACTION_OF_MAX: f64 = 0.01;
/// Shading factor at mask value zero.
pub const SHADE_AT_ZERO: f64 = 0.25;
/// Shading factor at mask value one.
pub const SHADE_AT_ONE: f64 = 1.0;
/// Largest rasterization, in pixels, one call may produce.
pub const THUMBNAIL_PIXELS_MAX: usize = 1 << 24;

/// One vertex after projection: `x` / `y` in pixel space, `z` the
/// view depth (a triangle with any corner at `z <= 0` is skipped).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectedVertex {
    /// Pixel-space x.
    pub x: f64,
    /// Pixel-space y.
    pub y: f64,
    /// View depth; non-positive means behind the camera.
    pub z: f64,
}

fn magnitude(delta: &[f64; 3]) -> f64 {
    (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt()
}

fn max_magnitude(deltas: &[[f64; 3]]) -> f64 {
    deltas.iter().map(magnitude).fold(0.0, f64::max)
}

/// Per-vertex thumbnail weights for one blendshape, from its per-vertex
/// delta vectors. A shape whose largest delta is zero (or which has no
/// vertices) yields all-zero weights.
pub fn shape_weights(deltas: &[[f64; 3]]) -> Vec<f64> {
    let max = max_magnitude(deltas);
    if max <= 0.0 {
        return vec![0.0; deltas.len()];
    }
    let scale = WEIGHT_SCALE_OF_MAX * max;
    deltas
        .iter()
        .map(|delta| {
            let raw = magnitude(delta);
            if raw < RAW_WEIGHT_CUTOFF {
                0.0
            } else {
                (raw / scale).clamp(0.0, 1.0)
            }
        })
        .collect()
}

fn cross2(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    ax * by - ay * bx
}

/// Rasterize one blendshape's mask: a `width * height` row-major
/// buffer of mask values in `[0, 1]`, composed across triangles by
/// maximum. Pixel centres are the sample points. Triangles are
/// skipped — per the spec — when an index is out of range, when all
/// three corner weights are zero, when any projected corner has
/// `z <= 0`, or when the projected signed area is at most
/// [`MIN_SIGNED_AREA`] in magnitude.
///
/// # Errors
/// [`ExpressionError::InvalidInput`] when `weights` and `projected`
/// disagree in length; [`ExpressionError::LimitExceeded`] when the
/// requested raster exceeds [`THUMBNAIL_PIXELS_MAX`] pixels.
pub fn rasterize_mask(
    width: usize,
    height: usize,
    projected: &[ProjectedVertex],
    weights: &[f64],
    triangles: &[[u32; 3]],
) -> Result<Vec<f64>> {
    if weights.len() != projected.len() {
        return Err(ExpressionError::InvalidInput {
            what: "thumbnail weights",
            detail: format!(
                "{} weights for {} projected vertices",
                weights.len(),
                projected.len()
            ),
        });
    }
    let pixels = width
        .checked_mul(height)
        .ok_or(ExpressionError::LimitExceeded {
            what: "thumbnail raster",
            limit: THUMBNAIL_PIXELS_MAX,
        })?;
    if pixels > THUMBNAIL_PIXELS_MAX {
        return Err(ExpressionError::LimitExceeded {
            what: "thumbnail raster",
            limit: THUMBNAIL_PIXELS_MAX,
        });
    }
    let mut mask = vec![0.0; pixels];
    for triangle in triangles {
        rasterize_triangle(width, height, projected, weights, triangle, &mut mask);
    }
    Ok(mask)
}

fn rasterize_triangle(
    width: usize,
    height: usize,
    projected: &[ProjectedVertex],
    weights: &[f64],
    triangle: &[u32; 3],
    mask: &mut [f64],
) {
    let mut corners = [ProjectedVertex {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    }; 3];
    let mut corner_weights = [0.0; 3];
    for (slot, &index) in triangle.iter().enumerate() {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let (Some(vertex), Some(&weight)) = (projected.get(index), weights.get(index)) else {
            return; // out-of-range index: the spec skips the triangle
        };
        corners[slot] = *vertex;
        corner_weights[slot] = weight;
    }
    if corner_weights.iter().all(|&w| w == 0.0) {
        return;
    }
    if corners.iter().any(|v| v.z <= 0.0) {
        return;
    }
    let denom = cross2(
        corners[1].x - corners[0].x,
        corners[1].y - corners[0].y,
        corners[2].x - corners[0].x,
        corners[2].y - corners[0].y,
    );
    if (denom / 2.0).abs() <= MIN_SIGNED_AREA {
        return;
    }
    // Pixel range the triangle can touch, clamped to the raster.
    let min_x = corners.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
    let max_x = corners
        .iter()
        .map(|v| v.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_y = corners.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
    let max_y = corners
        .iter()
        .map(|v| v.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let x_begin = (min_x.floor() as i64).max(0);
    let y_begin = (min_y.floor() as i64).max(0);
    let x_end = (max_x.ceil() as i64).min(width as i64);
    let y_end = (max_y.ceil() as i64).min(height as i64);
    for py in y_begin..y_end {
        for px in x_begin..x_end {
            let sample_x = px as f64 + 0.5;
            let sample_y = py as f64 + 0.5;
            let lambda = barycentric(&corners, denom, sample_x, sample_y);
            if lambda.iter().any(|&l| l < INSIDE_TOLERANCE) {
                continue;
            }
            let value = lambda[0] * corner_weights[0]
                + lambda[1] * corner_weights[1]
                + lambda[2] * corner_weights[2];
            let cell = &mut mask[py as usize * width + px as usize];
            if value > *cell {
                *cell = value;
            }
        }
    }
}

/// Barycentric coordinates of a sample point via edge functions;
/// `denom` is twice the triangle's signed area.
fn barycentric(corners: &[ProjectedVertex; 3], denom: f64, x: f64, y: f64) -> [f64; 3] {
    let (p0, p1, p2) = (corners[0], corners[1], corners[2]);
    [
        cross2(p1.x - x, p1.y - y, p2.x - x, p2.y - y) / denom,
        cross2(p2.x - x, p2.y - y, p0.x - x, p0.y - y) / denom,
        cross2(p0.x - x, p0.y - y, p1.x - x, p1.y - y) / denom,
    ]
}

/// The shading factor for one mask value:
/// `lerp(0.25, 1, smoothstep(mask))`, mask clamped to `[0, 1]`.
pub fn shade_factor(mask_value: f64) -> f64 {
    let t = mask_value.clamp(0.0, 1.0);
    let smooth = t * t * (3.0 - 2.0 * t);
    SHADE_AT_ZERO + (SHADE_AT_ONE - SHADE_AT_ZERO) * smooth
}

/// The affected viewport rect for one blendshape: the bounding box,
/// in projected pixel space, of the vertices whose delta magnitude is
/// at least [`RECT_FRACTION_OF_MAX`] of the maximum. `None` when no
/// vertex qualifies (including a zero-delta shape). Returns
/// `(min, max)` as `[x, y]` pairs.
pub fn affected_rect(
    projected: &[ProjectedVertex],
    deltas: &[[f64; 3]],
) -> Option<([f64; 2], [f64; 2])> {
    let max = max_magnitude(deltas);
    if max <= 0.0 {
        return None;
    }
    let threshold = RECT_FRACTION_OF_MAX * max;
    let mut min = [f64::INFINITY; 2];
    let mut max_seen = [f64::NEG_INFINITY; 2];
    let mut any = false;
    for (vertex, delta) in projected.iter().zip(deltas) {
        if magnitude(delta) >= threshold {
            any = true;
            min[0] = min[0].min(vertex.x);
            min[1] = min[1].min(vertex.y);
            max_seen[0] = max_seen[0].max(vertex.x);
            max_seen[1] = max_seen[1].max(vertex.y);
        }
    }
    any.then_some((min, max_seen))
}

/// The disk-cache key for one thumbnail artefact: the SHA-256 hex of
/// a versioned context string naming the artefact kind, the raster
/// resolution, the mesh identity, and the shape's index and name.
/// Equal contexts give equal keys; any change gives a different key.
pub fn thumbnail_cache_key(
    kind: &str,
    width: usize,
    height: usize,
    mesh_id: &str,
    shape_index: u32,
    shape_name: &str,
) -> String {
    let context = format!(
        "{THUMBNAIL_FORMAT}|kind={kind}|res={width}x{height}|mesh={mesh_id}|shape={shape_index}:{shape_name}"
    );
    let digest = Sha256::digest(context.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
