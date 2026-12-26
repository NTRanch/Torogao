//! Proving battery for the cel frame census
//! (torogao-render3d::census): the global gate's
//! original semantics, and the Phase 1 adjudicated
//! segmented rule — per-segment top-8 at the same
//! 0.95 bar, the melt gate global and zero-tolerance,
//! and band presence floored at 1% of subject pixels.
//! All frames are synthetic; the renderer is not
//! involved.

use std::collections::BTreeMap;

use torogao_render3d::backend::RenderedFrame;
use torogao_render3d::census::{
    BAND_GATE_MIN_SHARE, TOP8_BAR, census_frame, census_frame_segmented,
};

const BG: [u8; 3] = [255, 255, 255];
const INK: [u8; 3] = [0, 0, 0];

/// Build a frame whose pixel 0 is the background
/// (the corner rule), followed by the given runs of
/// subject values in row-major order, padded with
/// background.
fn frame(width: u32, runs: &[([u8; 3], usize)]) -> RenderedFrame {
    let total: usize = runs.iter().map(|r| r.1).sum::<usize>() + 1;
    let height = (total as u32).div_ceil(width).max(1);
    let mut rgba: Vec<u8> = Vec::with_capacity((width * height * 4) as usize);
    rgba.extend_from_slice(&[BG[0], BG[1], BG[2], 255]);
    for (rgb, n) in runs {
        for _ in 0..*n {
            rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    while rgba.len() < (width * height * 4) as usize {
        rgba.extend_from_slice(&[BG[0], BG[1], BG[2], 255]);
    }
    RenderedFrame {
        width,
        height,
        rgba,
    }
}

/// A mask over pixel indices `[start, end)`.
fn mask(frame: &RenderedFrame, start: usize, end: usize) -> Vec<bool> {
    let n = (frame.width * frame.height) as usize;
    (0..n).map(|i| i >= start && i < end).collect()
}

fn expected(entries: &[([u8; 3], &str)]) -> BTreeMap<[u8; 3], String> {
    entries
        .iter()
        .map(|(rgb, label)| (*rgb, label.to_string()))
        .collect()
}

/// A value well clear of every other value in these
/// tests: 16 counts apart in the red channel, rolling
/// into the green channel past k = 15 (16 * k overflows
/// a u8 at k = 16; the two-channel form keeps every
/// value distinct and every k <= 15 value identical).
fn v(k: u8) -> [u8; 3] {
    let k = u16::from(k);
    [(16 * (k % 16)) as u8, (100 + 16 * (k / 16)) as u8, 100]
}

#[test]
fn global_gate_reproduces_the_original_census() {
    // The cel_still fixture's shape: 3 materials x 3
    // bands + ink = 10 lawful values.
    let counts = [400, 300, 200, 100, 90, 80, 70, 60, 30, 20];
    let mut runs: Vec<([u8; 3], usize)> = Vec::new();
    let mut entries: Vec<([u8; 3], String)> = Vec::new();
    for (i, count) in counts.iter().enumerate().take(9) {
        runs.push((v(i as u8 + 1), *count));
        entries.push((
            v(i as u8 + 1),
            format!("material {} (m{}) band {}", i / 3, i / 3, i % 3),
        ));
    }
    runs.push((INK, counts[9]));
    let expected: BTreeMap<[u8; 3], String> = entries
        .into_iter()
        .chain([(INK, "outline ink".to_string())])
        .collect();

    let frame = frame(64, &runs);
    let census = census_frame(&frame, &expected);
    assert_eq!(census.subject_pixels, 1350);
    assert_eq!(census.distinct_subject_values, 10);
    assert_eq!(census.top8_share, 1300.0 / 1350.0);
    assert!(census.top8_share >= TOP8_BAR);
    assert!(census.unexpected_values.is_empty());
    assert!(census.missing_expected.is_empty());

    // One whole-frame segment reproduces the original
    // gate exactly: same share, same verdict.
    let whole = mask(&frame, 0, (frame.width * frame.height) as usize);
    let segmented = census_frame_segmented(&frame, &expected, &[("frame", &whole)]);
    assert_eq!(segmented.global, census);
    assert_eq!(segmented.segments.len(), 1);
    assert_eq!(segmented.segments[0].top8_share, census.top8_share);
    assert!(segmented.segments[0].top8_pass);
    assert!(segmented.pass);
}

#[test]
fn lawful_two_subject_frame_fails_global_and_passes_per_segment() {
    // Two subjects, 9 lawful values each, evenly
    // spread: the single-subject-shaped global top-8
    // gate fails by construction (the Phase 0 cure-5
    // finding); per segment the same bar passes.
    let mut runs: Vec<([u8; 3], usize)> = Vec::new();
    let mut entries: Vec<([u8; 3], String)> = Vec::new();
    for k in 1..=8_u8 {
        runs.push((v(k), 125));
        entries.push((v(k), format!("material 0 (a) band {}", k - 1)));
    }
    runs.push((INK, 5));
    entries.push((INK, "outline ink".to_string()));
    runs.push((v(9), 10));
    entries.push((v(9), "material 0 (a) band 8".to_string()));
    for k in 10..=17_u8 {
        runs.push((v(k), 125));
        entries.push((v(k), format!("material 1 (b) band {}", k - 10)));
    }
    runs.push((v(18), 10));
    entries.push((v(18), "material 1 (b) band 8".to_string()));
    let expected: BTreeMap<[u8; 3], String> = entries.into_iter().collect();

    let frame = frame(64, &runs);
    let global = census_frame(&frame, &expected);
    assert_eq!(global.subject_pixels, 2025);
    assert!(
        global.top8_share < TOP8_BAR,
        "global gate must fail this lawful frame (got {})",
        global.top8_share
    );
    assert!(global.unexpected_values.is_empty());
    assert!(global.missing_expected.is_empty());

    // Subject A occupies pixels 1..1016, B 1016..2026.
    let seg_a = mask(&frame, 1, 1016);
    let seg_b = mask(&frame, 1016, 2026);
    let segmented = census_frame_segmented(&frame, &expected, &[("a", &seg_a), ("b", &seg_b)]);
    assert!(segmented.pass, "segments: {:?}", segmented.segments);
    assert!(segmented.segments.iter().all(|s| s.top8_pass));
    assert!(segmented.missing_failures.is_empty());
}

#[test]
fn a_melt_inside_a_segment_still_fails() {
    // One intermediate value inside segment B: the
    // melt gate is global and zero-tolerance, so the
    // segmented census fails however clean the
    // per-segment shares are.
    let mut runs: Vec<([u8; 3], usize)> = Vec::new();
    let mut entries: Vec<([u8; 3], String)> = Vec::new();
    for k in 1..=8_u8 {
        runs.push((v(k), 125));
        entries.push((v(k), format!("material 0 (a) band {}", k - 1)));
    }
    runs.push((v(9), 10));
    entries.push((v(9), "material 0 (a) band 8".to_string()));
    for k in 10..=17_u8 {
        runs.push((v(k), 125));
        entries.push((v(k), format!("material 1 (b) band {}", k - 10)));
    }
    runs.push(([250, 10, 250], 30)); // the melt
    runs.push((v(18), 10));
    entries.push((v(18), "material 1 (b) band 8".to_string()));
    let expected: BTreeMap<[u8; 3], String> = entries.into_iter().collect();

    let frame = frame(64, &runs);
    let whole = mask(&frame, 0, (frame.width * frame.height) as usize);
    let segmented = census_frame_segmented(&frame, &expected, &[("frame", &whole)]);
    assert_eq!(segmented.global.unexpected_values.len(), 1);
    assert!(!segmented.pass);
}

#[test]
fn band_presence_is_floored_at_one_percent_of_subject() {
    // Material 0 is ~99.9% of the subject: its missing
    // band is a failure. Material 1 is ~0.1%: its
    // missing band is a NOTE (the lumen eye case).
    let big0 = [50, 50, 50];
    let big1 = [90, 50, 50];
    let big2 = [130, 50, 50];
    let tiny0 = [200, 200, 50];
    let tiny1 = [200, 200, 90];
    let runs = [(big0, 2000), (big1, 2000), (tiny0, 5)];
    let expected = expected(&[
        (big0, "material 0 (big) band 0"),
        (big1, "material 0 (big) band 1"),
        (big2, "material 0 (big) band 2"),
        (tiny0, "material 1 (tiny) band 0"),
        (tiny1, "material 1 (tiny) band 1"),
    ]);
    let frame = frame(64, &runs);
    let whole = mask(&frame, 0, (frame.width * frame.height) as usize);
    let segmented = census_frame_segmented(&frame, &expected, &[("frame", &whole)]);
    assert_eq!(
        segmented.missing_failures,
        vec!["material 0 (big) band 2".to_string()]
    );
    assert_eq!(
        segmented.missing_notes,
        vec!["material 1 (tiny) band 1".to_string()]
    );
    assert!(!segmented.pass, "the above-floor failure must gate");
    // The floor itself: material 1's share is under it.
    let tiny_share = 5.0 / 4005.0;
    assert!(tiny_share < BAND_GATE_MIN_SHARE);
}

#[test]
fn assignment_tolerance_claims_at_four_and_refuses_at_five() {
    let e = [100, 100, 100];
    let expected = expected(&[(e, "material 0 (m) band 0")]);

    let near = frame(8, &[([104, 100, 100], 10)]);
    let census = census_frame(&near, &expected);
    assert!(census.unexpected_values.is_empty());
    assert!(census.missing_expected.is_empty());

    let far = frame(8, &[([105, 100, 100], 10)]);
    let census = census_frame(&far, &expected);
    assert_eq!(census.unexpected_values.len(), 1);
    assert_eq!(census.missing_expected, vec!["material 0 (m) band 0"]);
}

// ----------------------------------------------------------------
// The rim/spec census shape (the T-G3 follow-on): the
// expected set `cel_still` derives for a fixture whose
// subject authors a lit rim and a banded spec — three
// bands, one rim value per band, the spec value over
// the lit band, and the ink. The planted-defect arms
// are the point: a frame missing its lit rim (or its
// spec) must fail the leg, by name.

/// The rim/spec expected set, labels in the exact
/// shape `cel_still`'s expected-values derivation
/// writes (`material M (name) band B rim|spec`).
fn rim_spec_expected() -> BTreeMap<[u8; 3], String> {
    expected(&[
        (v(1), "material 0 (skin) band 0"),
        (v(2), "material 0 (skin) band 1"),
        (v(3), "material 0 (skin) band 2"),
        (v(4), "material 0 (skin) band 0 rim"),
        (v(5), "material 0 (skin) band 1 rim"),
        (v(6), "material 0 (skin) band 2 rim"),
        (v(7), "material 0 (skin) band 2 spec"),
        (INK, "outline ink"),
    ])
}

#[test]
fn rim_spec_frame_passes_the_full_census() {
    let expected = rim_spec_expected();
    let frame = frame(
        64,
        &[
            (v(1), 300),
            (v(2), 260),
            (v(3), 240),
            (v(4), 120),
            (v(5), 110),
            (v(6), 100),
            (v(7), 90),
            (INK, 80),
        ],
    );
    let census = census_frame(&frame, &expected);
    assert_eq!(census.distinct_subject_values, 8);
    assert_eq!(census.top8_share, 1.0, "eight lawful values fill the top 8");
    assert!(census.unexpected_values.is_empty());
    assert!(census.missing_expected.is_empty());

    let whole = mask(&frame, 0, (frame.width * frame.height) as usize);
    let segmented = census_frame_segmented(&frame, &expected, &[("frame", &whole)]);
    assert!(segmented.pass, "segmented verdict: {segmented:?}");
}

#[test]
fn frame_missing_its_lit_rim_fails_the_census() {
    // The planted defect: bands, spec, and ink all
    // delivered, the rim values absent — the render
    // the pre-follow-on fixture construction produced
    // (rim colour black, the band adding zero).
    let expected = rim_spec_expected();
    let frame = frame(
        64,
        &[(v(1), 300), (v(2), 260), (v(3), 240), (v(7), 90), (INK, 80)],
    );
    let census = census_frame(&frame, &expected);
    assert!(census.unexpected_values.is_empty());
    assert_eq!(
        census.missing_expected,
        vec![
            "material 0 (skin) band 0 rim".to_string(),
            "material 0 (skin) band 1 rim".to_string(),
            "material 0 (skin) band 2 rim".to_string(),
        ],
        "the three rim values are missing, by name"
    );

    // The adjudicated rule gates it too: the rim
    // labels belong to a material whose observed share
    // is far above the 1% floor, so they are failures,
    // never notes.
    let whole = mask(&frame, 0, (frame.width * frame.height) as usize);
    let segmented = census_frame_segmented(&frame, &expected, &[("frame", &whole)]);
    assert_eq!(segmented.missing_failures.len(), 3);
    assert!(segmented.missing_notes.is_empty());
    assert!(!segmented.pass, "a rimless frame must not pass");
}

#[test]
fn frame_missing_its_spec_fails_the_census() {
    // The second planted defect: rim delivered, the
    // banded spec absent (the mask-0 construction).
    let expected = rim_spec_expected();
    let frame = frame(
        64,
        &[
            (v(1), 300),
            (v(2), 260),
            (v(3), 240),
            (v(4), 120),
            (v(5), 110),
            (v(6), 100),
            (INK, 80),
        ],
    );
    let census = census_frame(&frame, &expected);
    assert!(census.unexpected_values.is_empty());
    assert_eq!(
        census.missing_expected,
        vec!["material 0 (skin) band 2 spec".to_string()]
    );
    let whole = mask(&frame, 0, (frame.width * frame.height) as usize);
    let segmented = census_frame_segmented(&frame, &expected, &[("frame", &whole)]);
    assert_eq!(
        segmented.missing_failures,
        vec!["material 0 (skin) band 2 spec".to_string()]
    );
    assert!(!segmented.pass, "a spec-less frame must not pass");
}
