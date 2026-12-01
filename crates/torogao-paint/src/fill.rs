//! Flood fill against a layer's existing paint, with the
//! gap census (OpenToonz adaptation inventory §2.4,
//! Item 4).
//!
//! The contract, shared with the ardor `paint_fill` tool:
//! a fill either succeeds into an enclosed region or
//! reports exactly where the region is unclosed — never a
//! silent leak. On a paint layer the "line art" is the
//! layer's own pixels: the region is the 4-connected set
//! of pixels equal to the seed pixel, and the region is
//! unclosed when it reaches the canvas edge.
//!
//! Everything here is a pure function of the layer's
//! current pixels, so the survey an op is validated
//! against is the survey replay recomputes — the two can
//! never drift.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::color::{Rgba, composite_over, lerp_rgba};
use crate::layer::Layer;
use crate::ops::Rect;

/// The census of a closed fill region: how many pixels
/// it covers and the bounding box it spans. Recorded in
/// the `Op::FillRegion` log entry at authoring time and
/// re-verified on every replay (validate, then apply).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FillCensus {
    /// Pixels in the region.
    pub filled: u64,
    /// The region's bounding box, canvas coordinates.
    pub bbox: Rect,
}

/// The census of an unclosed fill region: the fill is
/// refused, and this says exactly where the region
/// escapes — every canvas-edge point the region reaches,
/// sorted by (y, x) so the census is canonical.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GapCensus {
    /// Seed x, canvas px.
    pub seed_x: u32,
    /// Seed y, canvas px.
    pub seed_y: u32,
    /// Pixels the region would have covered (the leak's
    /// size, had it been painted).
    pub filled: u64,
    /// The region's bounding box, canvas coordinates.
    pub bbox: Rect,
    /// Every canvas-edge point the region reaches,
    /// sorted by (y, x).
    pub escape_points: Vec<(u32, u32)>,
}

/// The outcome of surveying one seed's region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegionSurvey {
    /// The region is enclosed; painting it cannot leak.
    Closed {
        /// The region's census.
        census: FillCensus,
        /// The region's pixels, in survey order.
        pixels: Vec<(u32, u32)>,
    },
    /// The region reaches the canvas edge; painting it
    /// would leak, so the fill is refused with this
    /// census instead.
    Unclosed {
        /// The gap census.
        census: GapCensus,
        /// The region's pixels, in survey order.
        pixels: Vec<(u32, u32)>,
    },
}

/// Survey the region a fill from (`seed_x`, `seed_y`)
/// would cover on `layer`: the 4-connected set of pixels
/// equal to the seed pixel. The caller guarantees the
/// seed is inside the `width` x `height` canvas.
pub fn survey_region(
    layer: &Layer,
    width: u32,
    height: u32,
    seed_x: u32,
    seed_y: u32,
) -> RegionSurvey {
    let target = layer.pixel(seed_x, seed_y);
    let mut visited: HashSet<(u32, u32)> = HashSet::new();
    let mut stack: Vec<(u32, u32)> = vec![(seed_x, seed_y)];
    visited.insert((seed_x, seed_y));
    let mut pixels: Vec<(u32, u32)> = Vec::new();
    let mut escape_points: Vec<(u32, u32)> = Vec::new();
    let (mut min_x, mut min_y) = (seed_x, seed_y);
    let (mut max_x, mut max_y) = (seed_x, seed_y);
    while let Some((x, y)) = stack.pop() {
        pixels.push((x, y));
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
        if x == 0 || y == 0 || x + 1 == width || y + 1 == height {
            escape_points.push((x, y));
        }
        let neighbours = [
            (x.wrapping_sub(1), y, x > 0),
            (x + 1, y, x + 1 < width),
            (x, y.wrapping_sub(1), y > 0),
            (x, y + 1, y + 1 < height),
        ];
        for (nx, ny, in_canvas) in neighbours {
            if in_canvas && visited.insert((nx, ny)) && layer.pixel(nx, ny) == target {
                stack.push((nx, ny));
            }
        }
    }
    let bbox = Rect {
        x: min_x as i32,
        y: min_y as i32,
        width: max_x - min_x + 1,
        height: max_y - min_y + 1,
    };
    let filled = pixels.len() as u64;
    if escape_points.is_empty() {
        RegionSurvey::Closed {
            census: FillCensus { filled, bbox },
            pixels,
        }
    } else {
        escape_points.sort_by_key(|&(x, y)| (y, x));
        RegionSurvey::Unclosed {
            census: GapCensus {
                seed_x,
                seed_y,
                filled,
                bbox,
                escape_points,
            },
            pixels,
        }
    }
}

/// Deposit `color` over a surveyed region's pixels, with
/// `FillRect`'s semantics: source-over, or alpha-preserving
/// under lock-alpha (where fully transparent pixels stay
/// transparent, so a lock-alpha fill of an empty region
/// paints nothing — inherited, and stated here so it is
/// never a surprise).
pub fn deposit_region(layer: &mut Layer, pixels: &[(u32, u32)], color: Rgba) {
    for &(gx, gy) in pixels {
        let dest = layer.pixel(gx, gy);
        let out = if layer.lock_alpha {
            if dest[3] == 0 {
                continue;
            }
            let mut mixed = lerp_rgba(color, dest, color[3]);
            mixed[3] = dest[3];
            mixed
        } else {
            composite_over(color, dest)
        };
        if out != dest {
            layer.set_pixel(gx, gy, out);
        }
    }
}
