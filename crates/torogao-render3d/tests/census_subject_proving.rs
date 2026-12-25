//! Proving battery for the subject-primary cel census
//! segmentation (programme Phase 2, grill finding G-2):
//! torogao's segmented census previously segmented by
//! MATERIAL while lumen's segments by SUBJECT. The
//! adjudicated definition is subject-primary:
//! `census_frame_by_subject` segments by subject, with
//! the adjudicated rule parameters unchanged
//! (per-segment top-8 @ 0.95, melt global zero-tolerance,
//! band floor 0.01 of subject pixels).
//!
//! This battery runs BOTH segmentations over the same
//! frames and pins both sets of numbers, so the
//! divergence is measured, not asserted: on the lawful
//! two-subject frame both pass with identical shares
//! (subject and material coincide there); on the
//! split-material frame they DISAGREE — per-material
//! segments pass while the one subject carrying both
//! materials fails — which is the G-2 finding in
//! numbers, and why subject-primary is the stricter,
//! adjudicated reading.

use std::collections::BTreeMap;

use torogao_render3d::backend::RenderedFrame;
use torogao_render3d::census::{census_frame_by_subject, census_frame_segmented};

const BG: [u8; 3] = [255, 255, 255];
const INK: [u8; 3] = [0, 0, 0];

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

fn mask(frame: &RenderedFrame, start: usize, end: usize) -> Vec<bool> {
    let n = (frame.width * frame.height) as usize;
    (0..n).map(|i| i >= start && i < end).collect()
}

fn v(k: u8) -> [u8; 3] {
    // Distinct for k in 1..=18 and more than the
    // assignment tolerance (4) apart in the red channel.
    [8 * k, 100 + 4 * k, 100]
}

#[test]
fn two_subject_frame_both_segmentations_measured() {
    // Two subjects, 9 lawful values each (the Phase 1
    // proving shape): subject A = pixels 1..1016
    // (8 values x 125 + ink 5 + 1 x 10 = 1015 px),
    // subject B = pixels 1016..2026 (8 x 125 + 1 x 10
    // = 1010 px).
    let mut runs: Vec<([u8; 3], usize)> = Vec::new();
    let mut subject_entries: Vec<([u8; 3], String)> = Vec::new();
    let mut material_entries: Vec<([u8; 3], String)> = Vec::new();
    for k in 1..=8_u8 {
        runs.push((v(k), 125));
        subject_entries.push((v(k), format!("subject A band {}", k - 1)));
        material_entries.push((v(k), format!("material 0 (a) band {}", k - 1)));
    }
    runs.push((INK, 5));
    subject_entries.push((INK, "outline ink".to_string()));
    material_entries.push((INK, "outline ink".to_string()));
    runs.push((v(9), 10));
    subject_entries.push((v(9), "subject A band 8".to_string()));
    material_entries.push((v(9), "material 0 (a) band 8".to_string()));
    for k in 10..=17_u8 {
        runs.push((v(k), 125));
        subject_entries.push((v(k), format!("subject B band {}", k - 10)));
        material_entries.push((v(k), format!("material 1 (b) band {}", k - 10)));
    }
    runs.push((v(18), 10));
    subject_entries.push((v(18), "subject B band 8".to_string()));
    material_entries.push((v(18), "material 1 (b) band 8".to_string()));

    let frame = frame(64, &runs);
    let seg_a = mask(&frame, 1, 1016);
    let seg_b = mask(&frame, 1016, 2026);

    // Subject-primary segmentation (the adjudicated
    // definition, this phase's reconciliation).
    let subject_expected: BTreeMap<[u8; 3], String> = subject_entries.into_iter().collect();
    let by_subject = census_frame_by_subject(
        &frame,
        &subject_expected,
        &[("subject A", &seg_a), ("subject B", &seg_b)],
    );
    assert!(by_subject.pass, "segments: {:?}", by_subject.segments);
    assert_eq!(by_subject.segments.len(), 2);
    assert_eq!(by_subject.segments[0].subject_pixels, 1015);
    assert_eq!(by_subject.segments[0].top8_share, 1000.0 / 1015.0);
    assert_eq!(by_subject.segments[1].subject_pixels, 1010);
    assert_eq!(by_subject.segments[1].top8_share, 1000.0 / 1010.0);
    assert!(by_subject.missing_failures.is_empty());

    // Material segmentation over the same frame (the
    // pre-reconciliation instrument): identical shares,
    // because in this fixture subject and material
    // coincide. The divergence is the next test.
    let material_expected: BTreeMap<[u8; 3], String> = material_entries.into_iter().collect();
    let by_material = census_frame_segmented(
        &frame,
        &material_expected,
        &[("material 0", &seg_a), ("material 1", &seg_b)],
    );
    assert!(by_material.pass);
    assert_eq!(
        by_material.segments[0].top8_share,
        by_subject.segments[0].top8_share
    );
    assert_eq!(
        by_material.segments[1].top8_share,
        by_subject.segments[1].top8_share
    );

    eprintln!(
        "G-2 two-subject: subject-primary A={:.6} B={:.6}; material A={:.6} B={:.6}",
        by_subject.segments[0].top8_share,
        by_subject.segments[1].top8_share,
        by_material.segments[0].top8_share,
        by_material.segments[1].top8_share,
    );
}

#[test]
fn split_material_subject_divergence_is_measured() {
    // ONE subject wearing TWO materials in two spatial
    // regions, each region carrying 9 lawful values
    // (8 x 125 + 1 x 10 = 1010 px, top-8 = 1000/1010,
    // PASS per material). The subject as a whole
    // carries 18 values over 2020 px: top-8 = 1000/2020
    // = 0.495, FAIL. The two segmentations disagree on
    // this frame — subject-primary is stricter here.
    let mut runs: Vec<([u8; 3], usize)> = Vec::new();
    let mut subject_entries: Vec<([u8; 3], String)> = Vec::new();
    let mut material_entries: Vec<([u8; 3], String)> = Vec::new();
    for k in 1..=8_u8 {
        runs.push((v(k), 125));
        subject_entries.push((v(k), format!("subject A band {}", k - 1)));
        material_entries.push((v(k), format!("material 0 (a) band {}", k - 1)));
    }
    runs.push((v(9), 10));
    subject_entries.push((v(9), "subject A band 8".to_string()));
    material_entries.push((v(9), "material 0 (a) band 8".to_string()));
    for k in 10..=17_u8 {
        runs.push((v(k), 125));
        subject_entries.push((v(k), format!("subject A band {}", k - 1)));
        material_entries.push((v(k), format!("material 1 (b) band {}", k - 10)));
    }
    runs.push((v(18), 10));
    subject_entries.push((v(18), "subject A band 16".to_string()));
    material_entries.push((v(18), "material 1 (b) band 8".to_string()));

    let frame = frame(64, &runs);
    // Material 0 region: pixels 1..1011; material 1:
    // 1011..2021; the subject is the union 1..2021.
    let mat0 = mask(&frame, 1, 1011);
    let mat1 = mask(&frame, 1011, 2021);
    let whole_subject = mask(&frame, 1, 2021);

    let material_expected: BTreeMap<[u8; 3], String> = material_entries.into_iter().collect();
    let by_material = census_frame_segmented(
        &frame,
        &material_expected,
        &[("material 0", &mat0), ("material 1", &mat1)],
    );
    assert!(by_material.pass, "segments: {:?}", by_material.segments);
    assert_eq!(by_material.segments[0].top8_share, 1000.0 / 1010.0);
    assert_eq!(by_material.segments[1].top8_share, 1000.0 / 1010.0);

    let subject_expected: BTreeMap<[u8; 3], String> = subject_entries.into_iter().collect();
    let by_subject =
        census_frame_by_subject(&frame, &subject_expected, &[("subject A", &whole_subject)]);
    assert_eq!(by_subject.segments[0].subject_pixels, 2020);
    assert_eq!(by_subject.segments[0].top8_share, 1000.0 / 2020.0);
    assert!(!by_subject.segments[0].top8_pass);
    assert!(!by_subject.pass);

    eprintln!(
        "G-2 split-material: material segments {:.6}/{:.6} (pass={}), subject {:.6} (pass={})",
        by_material.segments[0].top8_share,
        by_material.segments[1].top8_share,
        by_material.pass,
        by_subject.segments[0].top8_share,
        by_subject.pass,
    );
}
