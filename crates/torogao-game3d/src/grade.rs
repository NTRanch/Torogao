//! The screen-space grade chain (P5): a palette /
//! paper grade applied over the finish layer's output
//! in the game3d render path.
//!
//! The grade is authored data on the scene document
//! (the `grade` object, spec §2 addendum of this
//! crate): a scene that carries no grade renders
//! through the exact pre-grade path, bit-identical —
//! the bridge never touches the frame. A scene that
//! carries one gets, per pixel, in order:
//!
//! 1. **Palette mapping.** The pixel's RGB is replaced
//!    by the nearest palette entry (squared distance in
//!    byte space over the palette entries quantized to
//!    bytes by `round(v * 255)`; ties resolve to the
//!    lowest palette index). Alpha is never graded.
//! 2. **Paper grain** (only when `grain > 0`). The
//!    mapped byte channels are scaled by
//!    `1 + grain * (2h - 1)`, where `h` is the
//!    deterministic lattice hash of the pixel's grain
//!    cell (`cell` pixels square) — the same integer
//!    hash family the render3d surface shaders use
//!    (`surf_hash`), so the field is a pure function of
//!    the pixel position: same frame in, same frame
//!    out, on every run and machine. The scaled bytes
//!    round to nearest and clamp to 255.
//!
//! Both steps are pure functions of (frame, spec): no
//! clock, no randomness, no ambient state, so a graded
//! sequence twin-renders byte-identically like every
//! other path in this crate.
//!
//! This is a finish grade over finished frames, not a
//! game screen effect: `torogao-postfx` (blur / glitch
//! / scanline class) stays a separate crate with a
//! separate job, and render3d's dot-filter is a
//! pixel-art render mode over a G-buffer, not a grade
//! over the game3d path. The grade lives here, in the
//! render path it finishes.

use serde_json::Value;

use crate::error::{Game3dError, Result};

/// Grade palette bound: a grade palette is a finish
/// decision, not an image; 256 entries would be no
/// mapping at all.
pub const MAX_PALETTE_ENTRIES: usize = 64;
/// Paper-grain strength bound (the multiplier deviates
/// from 1.0 by at most this fraction).
pub const MAX_GRAIN: f64 = 0.5;
/// Grain cell bound, in pixels.
pub const MAX_GRAIN_CELL: u32 = 64;

/// A scene's grade binding, parsed fail-closed from
/// the scene document's `grade` object.
#[derive(Debug, Clone, PartialEq)]
pub struct GradeSpec {
    /// Palette entries as bytes (the document authors
    /// 0..=1 triples; they quantize by `round(v * 255)`
    /// at parse, so the mapping the document names is
    /// the mapping that runs).
    pub palette: Vec<[u8; 3]>,
    /// Paper-grain strength, 0..=0.5. 0 disables the
    /// grain step.
    pub grain: f64,
    /// Grain cell size in pixels, 1..=64.
    pub cell: u32,
}

impl GradeSpec {
    /// Parse the scene document's `grade` object:
    /// closed field set `{palette, grain, cell}`;
    /// `palette` is required, `grain` defaults to 0
    /// (no grain step) and `cell` to 4.
    pub fn parse(v: &Value, doc: &str) -> Result<GradeSpec> {
        let o = v.as_object().ok_or_else(|| Game3dError::BadType {
            doc: doc.into(),
            field: "grade".into(),
            want: "an object".into(),
        })?;
        for key in o.keys() {
            if !["palette", "grain", "cell"].contains(&key.as_str()) {
                return Err(Game3dError::UnknownField {
                    doc: doc.into(),
                    field: format!("grade.{key}"),
                });
            }
        }
        let entries = o
            .get("palette")
            .and_then(Value::as_array)
            .ok_or_else(|| Game3dError::BadType {
                doc: doc.into(),
                field: "grade.palette".into(),
                want: "an array of [r, g, b] triples".into(),
            })?;
        if entries.is_empty() || entries.len() > MAX_PALETTE_ENTRIES {
            return Err(Game3dError::OverBound {
                doc: doc.into(),
                what: "grade palette entries".into(),
                limit: MAX_PALETTE_ENTRIES,
                found: entries.len(),
            });
        }
        let mut palette = Vec::with_capacity(entries.len());
        for entry in entries {
            let rgb = entry.as_array().ok_or_else(|| Game3dError::BadType {
                doc: doc.into(),
                field: "grade.palette".into(),
                want: "an array of [r, g, b] triples".into(),
            })?;
            if rgb.len() != 3 {
                return Err(Game3dError::BadType {
                    doc: doc.into(),
                    field: "grade.palette".into(),
                    want: "an array of [r, g, b] triples".into(),
                });
            }
            let mut px = [0u8; 3];
            for (i, c) in rgb.iter().enumerate() {
                let x = c.as_f64().ok_or_else(|| Game3dError::BadType {
                    doc: doc.into(),
                    field: "grade.palette".into(),
                    want: "numbers in [0, 1]".into(),
                })?;
                if !(0.0..=1.0).contains(&x) {
                    return Err(Game3dError::BadType {
                        doc: doc.into(),
                        field: "grade.palette".into(),
                        want: "numbers in [0, 1]".into(),
                    });
                }
                px[i] = (x * 255.0).round() as u8;
            }
            palette.push(px);
        }
        let grain = match o.get("grain") {
            None | Some(Value::Null) => 0.0,
            Some(x) => {
                let g = x.as_f64().ok_or_else(|| Game3dError::BadType {
                    doc: doc.into(),
                    field: "grade.grain".into(),
                    want: "a number in [0, 0.5]".into(),
                })?;
                if !(0.0..=MAX_GRAIN).contains(&g) {
                    return Err(Game3dError::BadType {
                        doc: doc.into(),
                        field: "grade.grain".into(),
                        want: "a number in [0, 0.5]".into(),
                    });
                }
                g
            }
        };
        let cell = match o.get("cell") {
            None | Some(Value::Null) => 4,
            Some(x) => {
                let c = x.as_u64().ok_or_else(|| Game3dError::BadType {
                    doc: doc.into(),
                    field: "grade.cell".into(),
                    want: "a positive integer".into(),
                })?;
                let c = u32::try_from(c).map_err(|_| Game3dError::BadType {
                    doc: doc.into(),
                    field: "grade.cell".into(),
                    want: "a positive integer".into(),
                })?;
                if c == 0 || c > MAX_GRAIN_CELL {
                    return Err(Game3dError::BadType {
                        doc: doc.into(),
                        field: "grade.cell".into(),
                        want: "an integer in 1..=64".into(),
                    });
                }
                c
            }
        };
        Ok(GradeSpec {
            palette,
            grain,
            cell,
        })
    }
}

/// The grain lattice hash: a pure integer function of
/// the cell coordinate (the `surf_hash` family from
/// render3d's surface shaders, in u32). Returns
/// 0..=1.
fn cell_hash(cx: u32, cy: u32) -> f64 {
    let mut n = cx.wrapping_mul(374761393) ^ cy.wrapping_mul(668265263);
    n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    n ^= n >> 16;
    f64::from(n) / f64::from(u32::MAX)
}

/// Apply the grade to one RGBA frame in place. The
/// frame length must be `width * height * 4` (the
/// render bridge's readback shape); alpha bytes are
/// never touched.
pub fn apply_grade(rgba: &mut [u8], width: u32, height: u32, spec: &GradeSpec) {
    assert_eq!(
        rgba.len(),
        (width as usize) * (height as usize) * 4,
        "grade frame shape"
    );
    let w = width as usize;
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        // Step 1: nearest palette entry (squared byte
        // distance, lowest index wins ties).
        let mut best = 0usize;
        let mut best_d = u32::MAX;
        for (j, entry) in spec.palette.iter().enumerate() {
            let d = (0..3)
                .map(|c| {
                    let diff = i32::from(px[c]) - i32::from(entry[c]);
                    (diff * diff) as u32
                })
                .sum::<u32>();
            if d < best_d {
                best_d = d;
                best = j;
            }
        }
        let mapped = spec.palette[best];
        // Step 2: paper grain over the mapped bytes.
        if spec.grain > 0.0 {
            let x = (i % w) as u32;
            let y = (i / w) as u32;
            let h = cell_hash(x / spec.cell, y / spec.cell);
            let mult = 1.0 + spec.grain * (2.0 * h - 1.0);
            for c in 0..3 {
                px[c] = (f64::from(mapped[c]) * mult).round().clamp(0.0, 255.0) as u8;
            }
        } else {
            px[..3].copy_from_slice(&mapped);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(json: serde_json::Value) -> GradeSpec {
        GradeSpec::parse(&json, "scene").expect("grade parses")
    }

    #[test]
    fn palette_maps_to_nearest_entry_and_keeps_alpha() {
        let g = spec(serde_json::json!({"palette": [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]]}));
        let mut frame = vec![200u8, 210, 190, 77, 10, 20, 30, 99];
        apply_grade(&mut frame, 2, 1, &g);
        assert_eq!(frame, vec![255, 255, 255, 77, 0, 0, 0, 99]);
    }

    #[test]
    fn palette_ties_resolve_to_the_lowest_index() {
        // 127 is equidistant from 0 and 254 in the red
        // channel (127^2 both ways); the first entry wins.
        let g = spec(serde_json::json!({"palette": [[0.0, 0.0, 0.0], [254.0 / 255.0, 0.0, 0.0]]}));
        let mut frame = vec![127u8, 0, 0, 255];
        apply_grade(&mut frame, 1, 1, &g);
        assert_eq!(frame[..3], [0, 0, 0]);
    }

    #[test]
    fn grain_is_deterministic_and_cell_bound() {
        let g = spec(serde_json::json!({
            "palette": [[0.5, 0.5, 0.5]], "grain": 0.5, "cell": 2
        }));
        let mut a = vec![90u8; 4 * 4 * 4];
        let mut b = a.clone();
        apply_grade(&mut a, 4, 4, &g);
        apply_grade(&mut b, 4, 4, &g);
        assert_eq!(a, b, "twin application is byte-identical");
        // Every pixel in one cell shares the cell's
        // multiplier: the 2x2 top-left block is uniform.
        assert_eq!(a[0..4], a[4..8]);
        assert_eq!(a[0..4], a[16..20]);
        // The mapped byte before grain is 128; the grain
        // multiplier is in [0.5, 1.5], so graded bytes
        // stay in [64, 192].
        for px in a.chunks_exact(4) {
            assert!((64..=192).contains(&px[0]), "byte {}", px[0]);
            assert_eq!(px[3], 90, "alpha untouched");
        }
    }

    #[test]
    fn grade_parse_refuses_out_of_contract_documents() {
        // Empty palette and oversized palette.
        assert!(GradeSpec::parse(&serde_json::json!({"palette": []}), "scene").is_err());
        let big: Vec<[f64; 3]> = vec![[0.0; 3]; MAX_PALETTE_ENTRIES + 1];
        assert!(
            GradeSpec::parse(&serde_json::json!({"palette": big}), "scene").is_err()
        );
        // Channel outside [0, 1].
        assert!(
            GradeSpec::parse(&serde_json::json!({"palette": [[1.2, 0.0, 0.0]]}), "scene")
                .is_err()
        );
        // Grain and cell outside their bounds.
        assert!(GradeSpec::parse(
            &serde_json::json!({"palette": [[0.0, 0.0, 0.0]], "grain": 0.6}),
            "scene"
        )
        .is_err());
        assert!(GradeSpec::parse(
            &serde_json::json!({"palette": [[0.0, 0.0, 0.0]], "cell": 0}),
            "scene"
        )
        .is_err());
        // Unknown field in the closed set.
        assert!(GradeSpec::parse(
            &serde_json::json!({"palette": [[0.0, 0.0, 0.0]], "vignette": 0.2}),
            "scene"
        )
        .is_err());
    }
}
