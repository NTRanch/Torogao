//! Scanline hatching (Grill Build 5, p5.brush mechanism,
//! clean-room): rotate the polygon into scan space, build
//! one flat edge list across all contours, sweep scanlines
//! at a spacing (optionally growing by a gradient factor),
//! pair crossings by the fill rule, rotate the segments
//! back — and emit every segment as a brush-stroke path
//! piece, so hatching inherits the stroke model's
//! pressure, grain and scatter for free.

use crate::brush::PathPiece;
use crate::error::{PaintError, PaintResult};

/// How scanline crossings pair into interior segments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HatchFillRule {
    /// Pair crossings (0,1), (2,3), ... after sorting.
    EvenOdd,
    /// Pair where the winding count is non-zero.
    NonZero,
}

/// Hatching parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HatchParams {
    /// Hatch direction, radians in canvas space.
    pub angle_rad: f64,
    /// Scanline spacing in scan space, px, > 0.
    pub spacing: f64,
    /// Per-line spacing growth factor, >= 0: each line's
    /// spacing is the previous line's times (1 + gradient).
    pub gradient: f64,
    /// Crossing pairing rule.
    pub rule: HatchFillRule,
    /// Per-line random offset seed (0 = no offset); offsets
    /// derive from (seed, line index) through the stroke
    /// model's hashed PRNG.
    pub offset_seed: u64,
    /// Pressure envelope start for emitted pieces.
    pub pressure_start: f64,
    /// Pressure envelope end for emitted pieces.
    pub pressure_end: f64,
}

/// The smallest spacing the sweep accepts: a spacing that
/// cannot advance the sweep is refused by name.
pub const HATCH_SPACING_MIN: f64 = 1e-6;
/// Scanline ceiling: bounded work, refused past this.
pub const HATCH_LINES_MAX: usize = 100_000;

/// Hatch a polygon (a list of contours, each a list of
/// [x, y] canvas points) into stroke path pieces, one
/// `Line` piece per interior scanline segment, in sweep
/// order. Empty results are data (a polygon the sweep
/// misses yields no pieces), never an error.
pub fn hatch_pieces(
    contours: &[Vec<[f64; 2]>],
    params: &HatchParams,
) -> PaintResult<Vec<PathPiece>> {
    if !params.angle_rad.is_finite() || !params.spacing.is_finite() || !params.gradient.is_finite()
    {
        return Err(PaintError::invalid("hatch parameters are not finite"));
    }
    if params.spacing < HATCH_SPACING_MIN {
        return Err(PaintError::invalid(format!(
            "hatch spacing {} is too small to advance (minimum {HATCH_SPACING_MIN})",
            params.spacing
        )));
    }
    if params.gradient < 0.0 {
        return Err(PaintError::invalid(format!(
            "hatch gradient {} is negative",
            params.gradient
        )));
    }
    for contour in contours {
        for point in contour {
            if !point[0].is_finite() || !point[1].is_finite() {
                return Err(PaintError::invalid("hatch polygon point is not finite"));
            }
        }
    }
    // Rotate into scan space: scanlines are horizontal.
    let (ca, sa) = (params.angle_rad.cos(), params.angle_rad.sin());
    let rotate = |p: [f64; 2]| [p[0] * ca + p[1] * sa, -p[0] * sa + p[1] * ca];
    let unrotate = |p: [f64; 2]| [p[0] * ca - p[1] * sa, p[0] * sa + p[1] * ca];
    // One flat edge list across all contours, in scan
    // space: (x0, y0, x1, y1) with y0 <= y1.
    let mut edges: Vec<[f64; 4]> = Vec::new();
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for contour in contours {
        if contour.len() < 2 {
            continue;
        }
        for i in 0..contour.len() {
            let a = rotate(contour[i]);
            let b = rotate(contour[(i + 1) % contour.len()]);
            min_y = min_y.min(a[1]).min(b[1]);
            max_y = max_y.max(a[1]).max(b[1]);
            if (a[1] - b[1]).abs() < f64::EPSILON {
                continue; // horizontal edges never cross a scanline interior
            }
            let (lo, hi) = if a[1] < b[1] { (a, b) } else { (b, a) };
            edges.push([lo[0], lo[1], hi[0], hi[1]]);
        }
    }
    if edges.is_empty() || !min_y.is_finite() {
        return Ok(Vec::new());
    }
    let mut pieces: Vec<PathPiece> = Vec::new();
    let mut y = min_y + params.spacing * 0.5;
    let mut spacing = params.spacing;
    let mut line_index: u64 = 0;
    while y < max_y {
        if line_index as usize >= HATCH_LINES_MAX {
            return Err(PaintError::limit(
                "hatch scanlines",
                line_index + 1,
                HATCH_LINES_MAX as u64,
            ));
        }
        // Crossings at this scanline: (x, winding sign).
        let mut crossings: Vec<(f64, i32)> = Vec::new();
        for edge in &edges {
            let (x0, y0, x1, y1) = (edge[0], edge[1], edge[2], edge[3]);
            if y >= y0 && y < y1 {
                let t = (y - y0) / (y1 - y0);
                crossings.push((x0 + (x1 - x0) * t, 1));
            } else if y >= y1 && y < y0 {
                // Edges are stored y0 <= y1, so this arm is
                // unreachable; kept for symmetry with the
                // winding definition.
                crossings.push((x0, -1));
            }
        }
        // Winding sign needs the original direction: edges
        // were stored normalized, so recompute signs from
        // the contours for the non-zero rule.
        crossings.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let offset = if params.offset_seed != 0 {
            (crate::brush::step_u01(params.offset_seed, line_index, 0x4A70) - 0.5) * spacing
        } else {
            0.0
        };
        let segments: Vec<(f64, f64)> = match params.rule {
            HatchFillRule::EvenOdd => crossings
                .chunks_exact(2)
                .map(|pair| (pair[0].0, pair[1].0))
                .collect(),
            HatchFillRule::NonZero => {
                let signed = signed_crossings(contours, params.angle_rad, y);
                pair_nonzero(&signed)
            }
        };
        for (sx, ex) in segments {
            if ex - sx <= 0.0 {
                continue;
            }
            let from = unrotate([sx + offset, y]);
            let to = unrotate([ex + offset, y]);
            pieces.push(PathPiece::Line {
                from,
                to,
                pressure_start: params.pressure_start,
                pressure_end: params.pressure_end,
            });
        }
        let next_spacing = spacing * (1.0 + params.gradient);
        let next_y = y + next_spacing;
        if next_y <= y {
            return Err(PaintError::invalid(
                "hatch spacing too small to advance the sweep",
            ));
        }
        y = next_y;
        spacing = next_spacing;
        line_index += 1;
    }
    Ok(pieces)
}

/// Crossings with winding signs, from the contours'
/// original direction at scanline `y` (scan space).
fn signed_crossings(contours: &[Vec<[f64; 2]>], angle_rad: f64, y: f64) -> Vec<(f64, i32)> {
    let (ca, sa) = (angle_rad.cos(), angle_rad.sin());
    let rotate = |p: [f64; 2]| [p[0] * ca + p[1] * sa, -p[0] * sa + p[1] * ca];
    let mut out: Vec<(f64, i32)> = Vec::new();
    for contour in contours {
        if contour.len() < 2 {
            continue;
        }
        for i in 0..contour.len() {
            let a = rotate(contour[i]);
            let b = rotate(contour[(i + 1) % contour.len()]);
            if a[1] <= y && b[1] > y {
                let t = (y - a[1]) / (b[1] - a[1]);
                out.push((a[0] + (b[0] - a[0]) * t, 1));
            } else if b[1] <= y && a[1] > y {
                let t = (y - a[1]) / (b[1] - a[1]);
                out.push((a[0] + (b[0] - a[0]) * t, -1));
            }
        }
    }
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Pair sorted signed crossings where winding != 0.
fn pair_nonzero(signed: &[(f64, i32)]) -> Vec<(f64, f64)> {
    let mut segments = Vec::new();
    let mut winding = 0i32;
    let mut start: Option<f64> = None;
    for (x, sign) in signed {
        let before = winding;
        winding += sign;
        if before == 0 && winding != 0 {
            start = Some(*x);
        } else if before != 0 && winding == 0 {
            if let Some(sx) = start.take() {
                segments.push((sx, *x));
            }
        }
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Vec<Vec<[f64; 2]>> {
        vec![vec![[0.0, 0.0], [40.0, 0.0], [40.0, 40.0], [0.0, 40.0]]]
    }

    fn params() -> HatchParams {
        HatchParams {
            angle_rad: 0.0,
            spacing: 10.0,
            gradient: 0.0,
            rule: HatchFillRule::EvenOdd,
            offset_seed: 0,
            pressure_start: 1.0,
            pressure_end: 1.0,
        }
    }

    #[test]
    fn square_hatches_to_full_width_segments() {
        let pieces = hatch_pieces(&square(), &params()).expect("hatch");
        assert_eq!(pieces.len(), 4);
        for piece in &pieces {
            assert!((piece.length() - 40.0).abs() < 1e-9);
        }
    }

    #[test]
    fn rotated_square_hatches_diagonally() {
        let mut p = params();
        p.angle_rad = std::f64::consts::FRAC_PI_4;
        let pieces = hatch_pieces(&square(), &p).expect("hatch");
        assert!(!pieces.is_empty());
        // Every segment lies inside the square's bounds.
        for piece in &pieces {
            let PathPiece::Line { from, to, .. } = piece else {
                panic!("hatch emits lines");
            };
            for point in [from, to] {
                assert!(point[0] >= -1e-6 && point[0] <= 40.0 + 1e-6);
                assert!(point[1] >= -1e-6 && point[1] <= 40.0 + 1e-6);
            }
        }
    }

    #[test]
    fn gradient_grows_spacing_and_reduces_line_count() {
        let flat = hatch_pieces(&square(), &params()).expect("hatch");
        let mut p = params();
        p.gradient = 0.5;
        let grown = hatch_pieces(&square(), &p).expect("hatch");
        assert!(grown.len() < flat.len());
        assert!(!grown.is_empty());
    }

    #[test]
    fn nonzero_rule_matches_evenodd_on_a_simple_square() {
        let mut p = params();
        p.rule = HatchFillRule::NonZero;
        let pieces = hatch_pieces(&square(), &p).expect("hatch");
        assert_eq!(pieces.len(), 4);
    }

    #[test]
    fn adversarial_spacing_and_inputs_refuse_by_name() {
        let mut p = params();
        p.spacing = 0.0;
        let err = hatch_pieces(&square(), &p).expect_err("refused");
        assert!(err.to_string().contains("too small to advance"), "{err}");
        let mut p = params();
        p.spacing = f64::NAN;
        assert!(hatch_pieces(&square(), &p).is_err());
        let bad = vec![vec![[0.0, 0.0], [f64::INFINITY, 1.0], [2.0, 2.0]]];
        assert!(hatch_pieces(&bad, &params()).is_err());
    }
}
