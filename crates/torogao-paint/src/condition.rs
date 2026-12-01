//! Conditioning profiles (OpenToonz walk Item 3,
//! 2026-12-01): the transferable kernel of the Toonz
//! cleanup pipeline, mechanized for an estate with no
//! paper and no scanners. A profile is named, saved,
//! versioned data — an ordered chain of conditioning
//! steps (register → normalize → threshold → split)
//! with every parameter exposed. Applying a profile at
//! document intake measures the raster against each
//! step's stated rule and records the result as named
//! `Condition*` ops in the op log, so the conditioned
//! document replays bit-identically from the raw base +
//! log like every other document in this crate.
//!
//! Dual surface (Owner doctrine, 2026-12-01): the same
//! profile data is the code surface (exact parameters,
//! deterministic, inspectable, reproducible — this
//! module) and the hand surface (a paint editor edits
//! the same named steps and parameters; there is no
//! second, lesser representation).
//!
//! All measurement is integer arithmetic over the
//! effective base, sharing `color::luminance` with the
//! ops that consume the measurements, so a measurement
//! and its op can never disagree. A step that cannot be
//! satisfied (no anchor pixels, a shift past the stated
//! maximum, a gain outside the op's domain) refuses the
//! whole application with a typed error naming the
//! measured values — it never silently passes.

use serde::{Deserialize, Serialize};

use crate::color::{Rgba, luminance};
use crate::document::{BaseRaster, CONDITION_GAIN_FIXED_MAX, Document};
use crate::error::{PaintError, PaintResult};
use crate::layer::LayerId;
use crate::ops::{Op, SplitPart};

/// The profile format version this build reads/writes.
pub const PROFILE_VERSION: u32 = 1;

/// The registration tolerance, in px per axis: a
/// registration is *aligned* when the re-measured anchor
/// centroid sits within this distance of the profile's
/// target on both axes. The planted-control tests assert
/// exact alignment (0 px) for their fixtures; this
/// constant is the stated bound the intake report is
/// judged against on real material, where anchor shapes
/// are not rectangles.
pub const REGISTER_TOLERANCE_PX: i32 = 1;

/// One colour class of a profile's split step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSplit {
    /// The layer name the class moves into.
    pub name: String,
    /// The colour class (RGB matched; alpha ignored).
    pub color: Rgba,
    /// Per-channel match tolerance, 0-255.
    pub tolerance: u8,
}

/// One step of a conditioning profile, in chain order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", deny_unknown_fields)]
pub enum ProfileStep {
    /// Registration: measure the centroid of the anchor
    /// pixels (opaque, luminance at or below
    /// `anchor_lum_max`) and shift the raster so the
    /// centroid lands on (`target_x`, `target_y`).
    /// Refuses when there are no anchor pixels, or when
    /// the required shift exceeds `max_shift` on an axis.
    Register {
        /// Anchor luminance ceiling, 0-255.
        anchor_lum_max: u8,
        /// Target centroid x, canvas px.
        target_x: i32,
        /// Target centroid y, canvas px.
        target_y: i32,
        /// Largest shift, in px per axis, the step may
        /// apply; a larger measured offset is a refusal,
        /// not a clamp.
        max_shift: i32,
    },
    /// Normalization: scale colour channels by the gain
    /// that takes the mean luminance of the opaque
    /// pixels to `target_mean` (fixed-point, measured
    /// and recorded in the op).
    Normalize {
        /// Target mean luminance, 0-255.
        target_mean: u8,
    },
    /// Threshold: line extraction — pixels at or below
    /// `level` luminance become `ink`, the rest become
    /// transparent.
    Threshold {
        /// Luminance level, 0-255.
        level: u8,
        /// The extracted line colour (opaque).
        ink: Rgba,
    },
    /// Split: separate the raster into layers by colour
    /// class (see `ops::SplitPart` for the match rule).
    Split {
        /// The colour classes, in order.
        parts: Vec<ProfileSplit>,
    },
}

/// A conditioning profile: named, versioned, saved data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionProfile {
    /// The profile's name (provenance-readable).
    pub name: String,
    /// Profile format version; this build writes
    /// `PROFILE_VERSION` and refuses any other.
    pub version: u32,
    /// The steps, applied in order.
    pub steps: Vec<ProfileStep>,
}

/// What one applied step measured, as named integer
/// values (the intake report's mechanical content).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepReport {
    /// The step kind: "register" / "normalize" /
    /// "threshold" / "split".
    pub kind: &'static str,
    /// Whether a `Condition*` op was recorded for this
    /// step (a register/normalize step already at its
    /// target records none — the log never carries
    /// no-ops — and says so here).
    pub op_recorded: bool,
    /// The measured values, in measurement order.
    pub measured: Vec<(&'static str, i64)>,
}

impl StepReport {
    /// One measured value by name.
    pub fn get(&self, name: &str) -> Option<i64> {
        self.measured
            .iter()
            .find(|(held, _)| *held == name)
            .map(|(_, value)| *value)
    }
}

/// The outcome of applying a profile: one report per
/// step, in chain order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionReport {
    /// The profile applied.
    pub profile_name: String,
    /// Per-step reports.
    pub steps: Vec<StepReport>,
}

/// Serialize a profile to deterministic RON text.
pub fn profile_to_ron(profile: &ConditionProfile) -> PaintResult<String> {
    ron::ser::to_string_pretty(profile, ron::ser::PrettyConfig::new())
        .map_err(|err| PaintError::format(format!("profile serialize failed: {err}")))
}

/// Parse a profile from RON text, refusing any version
/// but `PROFILE_VERSION` and any unknown field.
pub fn profile_from_ron(text: &str) -> PaintResult<ConditionProfile> {
    let profile: ConditionProfile = ron::from_str(text)
        .map_err(|err| PaintError::format(format!("profile parse failed: {err}")))?;
    check_profile(&profile)?;
    Ok(profile)
}

/// The profile-level refusals shared by parsing and
/// application.
fn check_profile(profile: &ConditionProfile) -> PaintResult<()> {
    if profile.version != PROFILE_VERSION {
        return Err(PaintError::format(format!(
            "profile version {} is not {PROFILE_VERSION}",
            profile.version
        )));
    }
    if profile.name.is_empty() {
        return Err(PaintError::invalid("profile name is empty"));
    }
    if profile.steps.is_empty() {
        return Err(PaintError::invalid("profile carries no steps"));
    }
    Ok(())
}

/// The effective base's pixels, or the refusal every
/// conditioning path shares: there is nothing to
/// condition without a raster base.
fn effective_pixels(doc: &Document) -> PaintResult<(u32, u32, Vec<u8>)> {
    match doc.effective_base() {
        BaseRaster::Raster { pixels, .. } => Ok((doc.width(), doc.height(), pixels.clone())),
        BaseRaster::Empty => Err(PaintError::invalid(
            "conditioning requires a raster base (the document base is empty)",
        )),
    }
}

/// The anchor centroid: the mean position (round-half-up
/// per axis) of the pixels that are opaque and at or
/// below `lum_max` luminance, plus their count.
fn anchor_centroid(pixels: &[u8], width: u32, height: u32, lum_max: u8) -> Option<(i32, i32, u64)> {
    let (mut sum_x, mut sum_y, mut count) = (0u64, 0u64, 0u64);
    for y in 0..height {
        for x in 0..width {
            let at = ((y * width + x) * 4) as usize;
            let pixel = [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]];
            if pixel[3] > 0 && luminance(pixel) <= u32::from(lum_max) {
                sum_x += u64::from(x);
                sum_y += u64::from(y);
                count += 1;
            }
        }
    }
    if count == 0 {
        return None;
    }
    let cx = ((sum_x * 2 + count) / (count * 2)) as i32;
    let cy = ((sum_y * 2 + count) / (count * 2)) as i32;
    Some((cx, cy, count))
}

/// The mean luminance (round-half-up) of the opaque
/// pixels, plus their count.
fn mean_luminance(pixels: &[u8]) -> Option<(u32, u64)> {
    let (mut sum, mut count) = (0u64, 0u64);
    for pixel in pixels.chunks_exact(4) {
        if pixel[3] > 0 {
            sum += u64::from(luminance([pixel[0], pixel[1], pixel[2], pixel[3]]));
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    Some((((sum * 2 + count) / (count * 2)) as u32, count))
}

/// Apply a profile to a document's intake raster, step
/// by step: each step measures the current effective
/// base and records its `Condition*` op. On any refusal
/// the steps already applied stand (they are ordinary
/// log entries) and the error names the measured values
/// that refused — an intake that fails partway is a
/// document with a shorter chain, never a silent pass.
pub fn apply_profile(
    doc: &mut Document,
    profile: &ConditionProfile,
) -> PaintResult<ConditionReport> {
    check_profile(profile)?;
    let mut report = ConditionReport {
        profile_name: profile.name.clone(),
        steps: Vec::new(),
    };
    for step in &profile.steps {
        let step_report = match step {
            ProfileStep::Register {
                anchor_lum_max,
                target_x,
                target_y,
                max_shift,
            } => apply_register(doc, *anchor_lum_max, *target_x, *target_y, *max_shift)?,
            ProfileStep::Normalize { target_mean } => apply_normalize(doc, *target_mean)?,
            ProfileStep::Threshold { level, ink } => apply_threshold(doc, *level, *ink)?,
            ProfileStep::Split { parts } => apply_split(doc, parts)?,
        };
        report.steps.push(step_report);
    }
    Ok(report)
}

fn apply_register(
    doc: &mut Document,
    anchor_lum_max: u8,
    target_x: i32,
    target_y: i32,
    max_shift: i32,
) -> PaintResult<StepReport> {
    let (width, height, pixels) = effective_pixels(doc)?;
    let (cx, cy, count) =
        anchor_centroid(&pixels, width, height, anchor_lum_max).ok_or_else(|| {
            PaintError::invalid(format!(
                "register: no anchor pixels at or below luminance {anchor_lum_max}"
            ))
        })?;
    let (shift_x, shift_y) = (target_x - cx, target_y - cy);
    if shift_x.abs() > max_shift || shift_y.abs() > max_shift {
        return Err(PaintError::invalid(format!(
            "register: measured offset ({shift_x}, {shift_y}) from centroid ({cx}, {cy}) \
             exceeds the profile's max shift {max_shift}"
        )));
    }
    let mut measured = vec![
        ("anchor_pixels", count as i64),
        ("centroid_x", i64::from(cx)),
        ("centroid_y", i64::from(cy)),
        ("shift_x", i64::from(shift_x)),
        ("shift_y", i64::from(shift_y)),
    ];
    let mut op_recorded = false;
    if shift_x != 0 || shift_y != 0 {
        doc.apply_op(Op::ConditionRegister { shift_x, shift_y })?;
        op_recorded = true;
        let (_, _, after) = effective_pixels(doc)?;
        let (ax, ay, _) = anchor_centroid(&after, width, height, anchor_lum_max)
            .expect("the anchor pixels moved; they did not vanish");
        measured.push(("centroid_after_x", i64::from(ax)));
        measured.push(("centroid_after_y", i64::from(ay)));
        measured.push((
            "centroid_error_after",
            i64::from((ax - target_x).abs().max((ay - target_y).abs())),
        ));
    }
    Ok(StepReport {
        kind: "register",
        op_recorded,
        measured,
    })
}

fn apply_normalize(doc: &mut Document, target_mean: u8) -> PaintResult<StepReport> {
    let (_, _, pixels) = effective_pixels(doc)?;
    let (mean, count) = mean_luminance(&pixels)
        .ok_or_else(|| PaintError::invalid("normalize: no opaque pixels to measure".to_string()))?;
    let mut measured = vec![
        ("opaque_pixels", count as i64),
        ("mean_before", i64::from(mean)),
        ("target_mean", i64::from(target_mean)),
    ];
    let mut op_recorded = false;
    if mean != u32::from(target_mean) {
        if mean == 0 {
            return Err(PaintError::invalid(
                "normalize: mean luminance is zero; no gain reaches a target",
            ));
        }
        let gain_fixed = (u64::from(target_mean) * 256 + u64::from(mean) / 2) / u64::from(mean);
        if gain_fixed == 0 || gain_fixed > u64::from(CONDITION_GAIN_FIXED_MAX) {
            return Err(PaintError::invalid(format!(
                "normalize: gain {gain_fixed}/256 for mean {mean} -> {target_mean} \
                 is outside the op's domain 1..={CONDITION_GAIN_FIXED_MAX}"
            )));
        }
        measured.push(("gain_fixed", gain_fixed as i64));
        doc.apply_op(Op::ConditionNormalize {
            gain_fixed: gain_fixed as u32,
        })?;
        op_recorded = true;
        let (_, _, after) = effective_pixels(doc)?;
        let (mean_after, _) = mean_luminance(&after).expect("opaque pixels persist");
        measured.push(("mean_after", i64::from(mean_after)));
    }
    Ok(StepReport {
        kind: "normalize",
        op_recorded,
        measured,
    })
}

fn apply_threshold(doc: &mut Document, level: u8, ink: Rgba) -> PaintResult<StepReport> {
    doc.apply_op(Op::ConditionThreshold { level, ink })?;
    let (_, _, after) = effective_pixels(doc)?;
    let ink_pixels = after.chunks_exact(4).filter(|pixel| pixel[3] > 0).count();
    Ok(StepReport {
        kind: "threshold",
        op_recorded: true,
        measured: vec![
            ("level", i64::from(level)),
            ("ink_pixels_after", ink_pixels as i64),
            (
                "transparent_pixels_after",
                (after.len() / 4 - ink_pixels) as i64,
            ),
        ],
    })
}

fn apply_split(doc: &mut Document, parts: &[ProfileSplit]) -> PaintResult<StepReport> {
    let (width, height, pixels) = effective_pixels(doc)?;
    // Per-part counts under the first-match rule, measured
    // before the op records them (application recounts
    // nothing; the op is the record).
    let mut claimed = vec![false; (width * height) as usize];
    let mut counts: Vec<i64> = Vec::with_capacity(parts.len());
    for part in parts {
        let probe = SplitPart {
            layer: LayerId(0),
            name: part.name.clone(),
            color: part.color,
            tolerance: part.tolerance,
        };
        let mut count = 0i64;
        for y in 0..height {
            for x in 0..width {
                let at = (y * width + x) as usize;
                if claimed[at] {
                    continue;
                }
                let base = at * 4;
                let pixel = [
                    pixels[base],
                    pixels[base + 1],
                    pixels[base + 2],
                    pixels[base + 3],
                ];
                if pixel[3] > 0 && crate::document::split_matches(&probe, pixel) {
                    claimed[at] = true;
                    count += 1;
                }
            }
        }
        counts.push(count);
    }
    let first_id = doc.next_layer_id().0;
    let op_parts: Vec<SplitPart> = parts
        .iter()
        .enumerate()
        .map(|(index, part)| SplitPart {
            layer: LayerId(first_id + index as u32),
            name: part.name.clone(),
            color: part.color,
            tolerance: part.tolerance,
        })
        .collect();
    doc.apply_op(Op::ConditionSplit { parts: op_parts })?;
    let mut measured: Vec<(&'static str, i64)> = Vec::new();
    // Per-part counts ride under indexed names; the layer
    // names themselves are in the op the report describes.
    for (index, count) in counts.iter().enumerate() {
        let label: &'static str = match index {
            0 => "part_0_pixels",
            1 => "part_1_pixels",
            2 => "part_2_pixels",
            3 => "part_3_pixels",
            _ => "part_n_pixels",
        };
        measured.push((label, *count));
    }
    let (_, _, after) = effective_pixels(doc)?;
    let remaining = after.chunks_exact(4).filter(|pixel| pixel[3] > 0).count();
    measured.push(("base_opaque_after", remaining as i64));
    Ok(StepReport {
        kind: "split",
        op_recorded: true,
        measured,
    })
}

/// Document intake with a conditioning profile: decode
/// the PNG, then apply the profile as the document's
/// first ops. The PNG's file bytes are recorded as a
/// provenance source, as in `Document::from_png_bytes`.
pub fn from_png_bytes_conditioned(
    png_bytes: &[u8],
    source_path: &str,
    profile: &ConditionProfile,
) -> PaintResult<(Document, ConditionReport)> {
    let mut doc = Document::from_png_bytes(png_bytes, source_path)?;
    let report = apply_profile(&mut doc, profile)?;
    Ok((doc, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::BaseRaster;

    const PAPER: Rgba = [200, 200, 200, 255];
    const INK: Rgba = [10, 10, 10, 255];
    const RED: Rgba = [200, 30, 30, 255];

    pub fn fixture_png_pub() -> Vec<u8> {
        fixture_png(4, 4)
    }

    /// The known fixture: 16x16 paper, a 5x5 ink block
    /// with its top-left at (`ink_x`, `ink_y`), and a 2x2
    /// red mark at (12, 12).
    fn fixture_png(ink_x: u32, ink_y: u32) -> Vec<u8> {
        let (w, h) = (16u32, 16u32);
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let at = ((y * w + x) * 4) as usize;
                pixels[at..at + 4].copy_from_slice(&PAPER);
            }
        }
        for y in ink_y..ink_y + 5 {
            for x in ink_x..ink_x + 5 {
                let at = ((y * w + x) * 4) as usize;
                pixels[at..at + 4].copy_from_slice(&INK);
            }
        }
        for y in 12..14 {
            for x in 12..14 {
                let at = ((y * w + x) * 4) as usize;
                pixels[at..at + 4].copy_from_slice(&RED);
            }
        }
        crate::png_io::encode_png_rgba(w, h, &pixels).expect("png")
    }

    /// The full chain: register the ink block's centroid
    /// from (6, 6) to (8, 8), split ink and red into
    /// layers, normalize the remaining paper to mean 180,
    /// threshold the paper away at level 100.
    fn full_profile() -> ConditionProfile {
        ConditionProfile {
            name: "test-line-full".to_string(),
            version: PROFILE_VERSION,
            steps: vec![
                ProfileStep::Register {
                    anchor_lum_max: 60,
                    target_x: 8,
                    target_y: 8,
                    max_shift: 8,
                },
                ProfileStep::Split {
                    parts: vec![
                        ProfileSplit {
                            name: "ink".to_string(),
                            color: INK,
                            tolerance: 16,
                        },
                        ProfileSplit {
                            name: "red-mark".to_string(),
                            color: RED,
                            tolerance: 24,
                        },
                    ],
                },
                ProfileStep::Normalize { target_mean: 180 },
                ProfileStep::Threshold {
                    level: 100,
                    ink: [0, 0, 0, 255],
                },
            ],
        }
    }

    fn layer_pixel_count(doc: &Document, name: &str) -> usize {
        let layer = doc
            .layers()
            .iter()
            .find(|held| held.name == name)
            .expect("layer exists");
        let mut count = 0;
        for y in 0..doc.height() {
            for x in 0..doc.width() {
                if layer.pixel(x, y)[3] > 0 {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn full_chain_produces_the_expected_conditioned_document() {
        let png = fixture_png(4, 4);
        let profile = full_profile();
        let (doc, report) =
            from_png_bytes_conditioned(&png, "fixture.png", &profile).expect("conditioned");
        // The report's mechanical content.
        assert_eq!(report.steps.len(), 4);
        let register = &report.steps[0];
        assert_eq!(register.get("anchor_pixels"), Some(25));
        assert_eq!(register.get("centroid_x"), Some(6));
        assert_eq!(register.get("centroid_y"), Some(6));
        assert_eq!(register.get("shift_x"), Some(2));
        assert_eq!(register.get("shift_y"), Some(2));
        assert_eq!(register.get("centroid_error_after"), Some(0));
        let split = &report.steps[1];
        assert_eq!(split.get("part_0_pixels"), Some(25));
        assert_eq!(split.get("part_1_pixels"), Some(4));
        // The op log carries the chain as named ops, in order.
        let kinds: Vec<&str> = doc
            .ops()
            .iter()
            .map(|op| match op {
                Op::ConditionRegister { .. } => "register",
                Op::ConditionSplit { .. } => "split",
                Op::ConditionNormalize { .. } => "normalize",
                Op::ConditionThreshold { .. } => "threshold",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["register", "split", "normalize", "threshold"]);
        // Exact conditioned output: ink layer 25 px, red
        // layer 4 px, base fully transparent after the
        // threshold (paper normalized, then extracted away).
        assert_eq!(layer_pixel_count(&doc, "ink"), 25);
        assert_eq!(layer_pixel_count(&doc, "red-mark"), 4);
        let BaseRaster::Raster { pixels, .. } = doc.effective_base() else {
            panic!("raster base");
        };
        assert!(pixels.chunks_exact(4).all(|pixel| pixel[3] == 0));
        // The ink block moved: its layer pixels sit at the
        // registered position (centroid 8, 8).
        let ink_layer = doc
            .layers()
            .iter()
            .find(|held| held.name == "ink")
            .expect("ink layer");
        assert_eq!(ink_layer.pixel(8, 8), INK);
        assert_eq!(ink_layer.pixel(4, 4), crate::color::TRANSPARENT);
    }

    #[test]
    fn twin_application_is_byte_identical() {
        let png = fixture_png(4, 4);
        let profile = full_profile();
        let (a, _) = from_png_bytes_conditioned(&png, "fixture.png", &profile).expect("a");
        let (b, _) = from_png_bytes_conditioned(&png, "fixture.png", &profile).expect("b");
        assert_eq!(a.ops(), b.ops());
        assert_eq!(a.composite_hash(), b.composite_hash());
        assert_eq!(a.composite(), b.composite());
    }

    #[test]
    fn replay_reproduces_the_conditioned_document_byte_for_byte() {
        let dir =
            std::env::temp_dir().join(format!("torogao-paint-condition-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let png = fixture_png(4, 4);
        let profile = full_profile();
        let (mut doc, _) =
            from_png_bytes_conditioned(&png, "fixture.png", &profile).expect("conditioned");
        let hash_before = doc.composite_hash();
        let ops_before = doc.ops().to_vec();
        crate::save_document(&mut doc, &dir).expect("save");
        let loaded = crate::load_document(&dir).expect("load");
        assert_eq!(loaded.composite_hash(), hash_before);
        assert_eq!(loaded.ops(), ops_before.as_slice());
        assert_eq!(loaded.composite(), doc.composite());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The planted control: the fixture shifted by a
    /// known offset (+3, +2). With room to correct, the
    /// register step corrects it to exact alignment;
    /// with a max shift below the offset, it refuses and
    /// records nothing — never a silent pass.
    #[test]
    fn misregistration_control_corrects_or_refuses() {
        let png = fixture_png(7, 6); // centroid (9, 8); target (6, 6): offset (-3, -2)
        let correcting = ConditionProfile {
            name: "control-correct".to_string(),
            version: PROFILE_VERSION,
            steps: vec![ProfileStep::Register {
                anchor_lum_max: 60,
                target_x: 6,
                target_y: 6,
                max_shift: 8,
            }],
        };
        let (doc, report) =
            from_png_bytes_conditioned(&png, "shifted.png", &correcting).expect("corrects");
        let register = &report.steps[0];
        assert_eq!(register.get("shift_x"), Some(-3));
        assert_eq!(register.get("shift_y"), Some(-2));
        assert_eq!(register.get("centroid_after_x"), Some(6));
        assert_eq!(register.get("centroid_after_y"), Some(6));
        assert_eq!(register.get("centroid_error_after"), Some(0));
        assert!(doc.ops().len() == 1);

        let refusing = ConditionProfile {
            name: "control-refuse".to_string(),
            version: PROFILE_VERSION,
            steps: vec![ProfileStep::Register {
                anchor_lum_max: 60,
                target_x: 6,
                target_y: 6,
                max_shift: 2,
            }],
        };
        let mut doc = Document::from_png_bytes(&png, "shifted.png").expect("doc");
        let refused = apply_profile(&mut doc, &refusing);
        assert!(matches!(refused, Err(PaintError::Invalid { .. })));
        assert_eq!(doc.ops().len(), 0, "a refused step records no op");
    }

    #[test]
    fn undo_unconditions_exactly() {
        let png = fixture_png(4, 4);
        let profile = full_profile();
        let (mut doc, _) =
            from_png_bytes_conditioned(&png, "fixture.png", &profile).expect("conditioned");
        let raw = Document::from_png_bytes(&png, "fixture.png").expect("raw");
        for _ in 0..4 {
            assert!(doc.undo());
        }
        assert_eq!(doc.composite_hash(), raw.composite_hash());
        assert_eq!(doc.layers().len(), 0);
    }

    #[test]
    fn profile_ron_round_trips_and_versions_refuse() {
        let profile = full_profile();
        let text = profile_to_ron(&profile).expect("ron");
        let parsed = profile_from_ron(&text).expect("parse");
        assert_eq!(parsed, profile);
        let mut wrong = profile.clone();
        wrong.version = 99;
        let text = profile_to_ron(&wrong).expect("ron");
        assert!(profile_from_ron(&text).is_err());
    }

    #[test]
    fn adversarial_profiles_and_bases_refuse() {
        let png = fixture_png(4, 4);
        // No anchor pixels: an all-paper image under a
        // register step whose anchor is darker than paper.
        let blank_png = crate::png_io::encode_png_rgba(4, 4, &[200u8; 64]).expect("png");
        let register_only = ConditionProfile {
            name: "reg".to_string(),
            version: PROFILE_VERSION,
            steps: vec![ProfileStep::Register {
                anchor_lum_max: 60,
                target_x: 1,
                target_y: 1,
                max_shift: 4,
            }],
        };
        assert!(from_png_bytes_conditioned(&blank_png, "blank.png", &register_only).is_err());
        // Empty parts split refuses at the op.
        let empty_split = ConditionProfile {
            name: "split".to_string(),
            version: PROFILE_VERSION,
            steps: vec![ProfileStep::Split { parts: Vec::new() }],
        };
        assert!(from_png_bytes_conditioned(&png, "fixture.png", &empty_split).is_err());
        // Conditioning an empty-base document refuses.
        let mut empty = Document::new_empty(8, 8).expect("doc");
        assert!(apply_profile(&mut empty, &full_profile()).is_err());
        // A zero-shift register op can never enter the log
        // by hand either.
        let mut doc = Document::from_png_bytes(&png, "fixture.png").expect("doc");
        assert!(
            doc.apply_op(Op::ConditionRegister {
                shift_x: 0,
                shift_y: 0
            })
            .is_err()
        );
        // Conditioning ops over an empty base refuse.
        assert!(
            empty
                .apply_op(Op::ConditionThreshold {
                    level: 10,
                    ink: [0, 0, 0, 255]
                })
                .is_err()
        );
    }
}

#[cfg(test)]
mod adversarial_tests {
    use super::*;

    #[test]
    fn adversarial_split_id_sequence_is_enforced() {
        let png = super::tests::fixture_png_pub();
        let mut doc = Document::from_png_bytes(&png, "fixture.png").expect("doc");
        // Layer id 7 is not the next id (1): refused.
        let op = Op::ConditionSplit {
            parts: vec![SplitPart {
                layer: LayerId(7),
                name: "ink".to_string(),
                color: [10, 10, 10, 255],
                tolerance: 16,
            }],
        };
        assert!(doc.apply_op(op).is_err());
        assert_eq!(doc.ops().len(), 0);
    }

    #[test]
    fn adversarial_threshold_ink_must_be_opaque() {
        let png = super::tests::fixture_png_pub();
        let mut doc = Document::from_png_bytes(&png, "fixture.png").expect("doc");
        let op = Op::ConditionThreshold {
            level: 10,
            ink: [0, 0, 0, 128],
        };
        assert!(doc.apply_op(op).is_err());
    }
}
