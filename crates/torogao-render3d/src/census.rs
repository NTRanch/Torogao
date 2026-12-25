//! The cel frame census (SK-0702 §9): the mechanical
//! gate over delivered pixels. This module is the
//! library form of the census `cel_still` was born
//! with — the same counting and assignment algorithm,
//! lifted so the gate is shared, tested, and extended
//! by the adjudicated scene-scale rule.
//!
//! The global census, unchanged from its origin: every
//! observed subject value must claim exactly one
//! expected value under the assignment rule (a
//! bijection within [`ASSIGN_TOLERANCE`]); an
//! unassignable value is an intermediate — a melt —
//! counted by name; the top-8 share of subject pixels
//! must reach [`TOP8_BAR`]; every expected value must
//! be present.
//!
//! The segmented census is the Phase 1 adjudication
//! of the Phase 0 cure-5 finding (the global gate was
//! single-subject-shaped and failed lawful
//! multi-subject frames by construction): the top-8
//! bar is scoped PER SEGMENT at the same 0.95 (a
//! single whole-frame segment reproduces the original
//! gate exactly); the melt gate stays global and
//! zero-tolerance; and a missing expected band is a
//! failure only when its material accounts for at
//! least [`BAND_GATE_MIN_SHARE`] of subject pixels —
//! below that floor it is recorded as a NOTE, not a
//! failure and not a silence.

use std::collections::{BTreeMap, BTreeSet};

use crate::backend::RenderedFrame;

/// The top-8 share bar, global or per segment.
pub const TOP8_BAR: f64 = 0.95;

/// A missing band gates only at or above this share
/// of subject pixels (its material's observed share);
/// below it, the absence is a NOTE.
pub const BAND_GATE_MIN_SHARE: f64 = 0.01;

/// The assignment tolerance, in display counts per
/// channel: the measured divergence between the Rust
/// display-transform mirror and the GPU transform.
pub const ASSIGN_TOLERANCE: i32 = 4;

/// One observed subject value and its assignment.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueCount {
    pub rgb: [u8; 3],
    pub count: u64,
    /// The expected value's label when this observed
    /// value claimed one; `None` for an intermediate.
    pub label: Option<String>,
}

/// The global census of one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameCensus {
    pub background_rgb: [u8; 3],
    pub subject_pixels: u64,
    pub distinct_subject_values: usize,
    pub top8_share: f64,
    /// Intermediates: observed values that claimed no
    /// expected value. The melt count.
    pub unexpected_values: Vec<ValueCount>,
    /// Expected values no observed value claimed.
    pub missing_expected: Vec<String>,
    /// Every observed subject value, ranked by count
    /// (ties broken by value, ascending).
    pub values: Vec<ValueCount>,
}

fn pixel(frame: &RenderedFrame, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * frame.width + x) * 4) as usize;
    [frame.rgba[i], frame.rgba[i + 1], frame.rgba[i + 2]]
}

/// Census one delivered frame against the expected
/// set. Background is the frame's corner colour (the
/// clear colour; fixture subjects never reach a
/// corner). This is the original `cel_still` census,
/// algorithm for algorithm.
pub fn census_frame(frame: &RenderedFrame, expected: &BTreeMap<[u8; 3], String>) -> FrameCensus {
    let background = pixel(frame, 0, 0);
    let mut counts: BTreeMap<[u8; 3], u64> = BTreeMap::new();
    let mut subject = 0_u64;
    for y in 0..frame.height {
        for x in 0..frame.width {
            let v = pixel(frame, x, y);
            if v != background {
                *counts.entry(v).or_insert(0) += 1;
                subject += 1;
            }
        }
    }
    let mut ranked: Vec<([u8; 3], u64)> = counts.iter().map(|(k, v)| (*k, *v)).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let top8: u64 = ranked.iter().take(8).map(|r| r.1).sum();
    let top8_share = if subject > 0 {
        top8 as f64 / subject as f64
    } else {
        0.0
    };
    // Assignment: each observed value claims exactly
    // one expected value within the display tolerance,
    // and each expected value at most one observed one
    // (a bijection). A value that cannot be assigned
    // is an intermediate (a melt), by name and count.
    let mut assigned: Vec<([u8; 3], String)> = Vec::new();
    let mut claimed: BTreeSet<[u8; 3]> = BTreeSet::new();
    let mut unexpected: Vec<ValueCount> = Vec::new();
    for (v, c) in &ranked {
        let mut best: Option<([u8; 3], &String, i32)> = None;
        for (e, label) in expected.iter() {
            if claimed.contains(e) {
                continue;
            }
            let delta = (0..3)
                .map(|i| (i32::from(v[i]) - i32::from(e[i])).abs())
                .max()
                .unwrap_or(0);
            if delta <= ASSIGN_TOLERANCE && best.as_ref().is_none_or(|(_, _, d)| delta < *d) {
                best = Some((*e, label, delta));
            }
        }
        match best {
            Some((e, label, _)) => {
                claimed.insert(e);
                assigned.push((*v, label.clone()));
            }
            None => unexpected.push(ValueCount {
                rgb: *v,
                count: *c,
                label: None,
            }),
        }
    }
    let missing: Vec<String> = expected
        .iter()
        .filter(|(v, _)| !claimed.contains(*v))
        .map(|(_, label)| label.clone())
        .collect();
    let label_of: BTreeMap<[u8; 3], String> = assigned.into_iter().collect();
    let values: Vec<ValueCount> = ranked
        .iter()
        .map(|(v, c)| ValueCount {
            rgb: *v,
            count: *c,
            label: label_of.get(v).cloned(),
        })
        .collect();
    FrameCensus {
        background_rgb: background,
        subject_pixels: subject,
        distinct_subject_values: counts.len(),
        top8_share,
        unexpected_values: unexpected,
        missing_expected: missing,
        values,
    }
}

/// One segment's census under the adjudicated rule.
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentCensus {
    pub name: String,
    pub subject_pixels: u64,
    pub distinct_values: usize,
    pub top8_share: f64,
    pub top8_pass: bool,
}

/// The segmented census of one frame: the global
/// census (whose melt gate governs), the per-segment
/// top-8 verdicts, and the band-presence adjudication.
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentedCensus {
    pub global: FrameCensus,
    pub segments: Vec<SegmentCensus>,
    /// Missing expected values at or above the band
    /// floor: gate failures.
    pub missing_failures: Vec<String>,
    /// Missing expected values below the band floor:
    /// recorded notes, not failures.
    pub missing_notes: Vec<String>,
    pub pass: bool,
}

/// The material a census label belongs to: the label
/// up to its ` band ` suffix (`material 0 (skin) band
/// 1` -> `material 0 (skin)`); `None` for labels that
/// are not material bands (the outline ink).
fn material_key(label: &str) -> Option<&str> {
    if !label.starts_with("material ") {
        return None;
    }
    Some(match label.rfind(" band ") {
        Some(idx) => &label[..idx],
        None => label,
    })
}

/// Census one frame under the adjudicated rule.
/// `segments` partitions the frame by name: a mask per
/// segment, one bool per pixel in row-major order.
/// Segments may overlap and need not cover the frame;
/// background pixels (the corner colour) never count
/// as subject in any segment.
pub fn census_frame_segmented(
    frame: &RenderedFrame,
    expected: &BTreeMap<[u8; 3], String>,
    segments: &[(&str, &[bool])],
) -> SegmentedCensus {
    let global = census_frame(frame, expected);
    let background = global.background_rgb;

    let mut segment_results: Vec<SegmentCensus> = Vec::new();
    for (name, mask) in segments {
        let mut counts: BTreeMap<[u8; 3], u64> = BTreeMap::new();
        let mut subject = 0_u64;
        for y in 0..frame.height {
            for x in 0..frame.width {
                let idx = (y * frame.width + x) as usize;
                if !mask.get(idx).copied().unwrap_or(false) {
                    continue;
                }
                let v = pixel(frame, x, y);
                if v != background {
                    *counts.entry(v).or_insert(0) += 1;
                    subject += 1;
                }
            }
        }
        let mut ranked: Vec<u64> = counts.values().copied().collect();
        ranked.sort_unstable_by(|a, b| b.cmp(a));
        let top8: u64 = ranked.iter().take(8).sum();
        let top8_share = if subject > 0 {
            top8 as f64 / subject as f64
        } else {
            0.0
        };
        segment_results.push(SegmentCensus {
            name: (*name).to_string(),
            subject_pixels: subject,
            distinct_values: counts.len(),
            top8_share,
            top8_pass: top8_share >= TOP8_BAR,
        });
    }

    // Band presence, adjudicated: a missing material
    // band fails only when its material's observed
    // share of subject pixels reaches the floor; below
    // it, the absence is a note. Non-material expected
    // values (the outline ink) always gate.
    let mut material_share: BTreeMap<String, u64> = BTreeMap::new();
    for value in &global.values {
        if let Some(label) = &value.label {
            if let Some(key) = material_key(label) {
                *material_share.entry(key.to_string()).or_insert(0) += value.count;
            }
        }
    }
    let mut missing_failures: Vec<String> = Vec::new();
    let mut missing_notes: Vec<String> = Vec::new();
    for label in &global.missing_expected {
        match material_key(label) {
            Some(key) => {
                let share = if global.subject_pixels > 0 {
                    material_share.get(key).copied().unwrap_or(0) as f64
                        / global.subject_pixels as f64
                } else {
                    0.0
                };
                if share >= BAND_GATE_MIN_SHARE {
                    missing_failures.push(label.clone());
                } else {
                    missing_notes.push(label.clone());
                }
            }
            None => missing_failures.push(label.clone()),
        }
    }

    let pass = segment_results.iter().all(|s| s.top8_pass)
        && global.unexpected_values.is_empty()
        && missing_failures.is_empty();
    SegmentedCensus {
        global,
        segments: segment_results,
        missing_failures,
        missing_notes,
        pass,
    }
}

/// The subject a census label belongs to: the label up
/// to its ` band ` suffix (`subject A band 1` ->
/// `subject A`); `None` for labels that are not subject
/// bands (the outline ink, material labels).
fn subject_key(label: &str) -> Option<String> {
    if !label.starts_with("subject ") {
        return None;
    }
    Some(match label.rfind(" band ") {
        Some(idx) => label[..idx].to_string(),
        None => label.to_string(),
    })
}

/// Census one frame under the SUBJECT-PRIMARY
/// segmentation (programme Phase 2, grill finding G-2
/// reconciliation): segments are subjects, not
/// materials. The adjudicated rule parameters are
/// unchanged — per-segment top-8 at [`TOP8_BAR`], the
/// melt gate global and zero-tolerance, the band floor
/// [`BAND_GATE_MIN_SHARE`] — but the band-presence
/// adjudication groups missing bands by SUBJECT (the
/// subject's observed share of subject pixels), where
/// [`census_frame_segmented`] groups by material.
/// Expected labels for subject bands are
/// `subject <name> band <n>`; any other label (the
/// outline ink) always gates, as before.
pub fn census_frame_by_subject(
    frame: &RenderedFrame,
    expected: &BTreeMap<[u8; 3], String>,
    subjects: &[(&str, &[bool])],
) -> SegmentedCensus {
    let mut segmented = census_frame_segmented(frame, expected, subjects);

    // Re-adjudicate band presence by subject: a missing
    // subject band fails only when its subject's
    // observed share of subject pixels reaches the
    // floor; below it, the absence is a note.
    let mut subject_share: BTreeMap<String, u64> = BTreeMap::new();
    for value in &segmented.global.values {
        if let Some(label) = &value.label {
            if let Some(key) = subject_key(label) {
                *subject_share.entry(key).or_insert(0) += value.count;
            }
        }
    }
    let mut missing_failures: Vec<String> = Vec::new();
    let mut missing_notes: Vec<String> = Vec::new();
    for label in &segmented.global.missing_expected {
        match subject_key(label) {
            Some(key) => {
                let share = if segmented.global.subject_pixels > 0 {
                    subject_share.get(&key).copied().unwrap_or(0) as f64
                        / segmented.global.subject_pixels as f64
                } else {
                    0.0
                };
                if share >= BAND_GATE_MIN_SHARE {
                    missing_failures.push(label.clone());
                } else {
                    missing_notes.push(label.clone());
                }
            }
            None => missing_failures.push(label.clone()),
        }
    }
    segmented.pass = segmented.segments.iter().all(|s| s.top8_pass)
        && segmented.global.unexpected_values.is_empty()
        && missing_failures.is_empty();
    segmented.missing_failures = missing_failures;
    segmented.missing_notes = missing_notes;
    segmented
}
