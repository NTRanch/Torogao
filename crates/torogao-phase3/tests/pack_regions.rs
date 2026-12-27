//! Per-region packing (Owner ruling 2026-12-26, gate
//! (c)): this tree's own implementation — charts homed
//! to their majority region's own atlas, the atlas
//! index carried per vertex, overlaps counted only
//! inside an atlas. Half validation, half adversarial:
//! the planted control folds the atlases back into one
//! and requires the overlap count to return.

use torogao_phase3::bench::{sphere_doc, sphere_uv_seams};
use torogao_phase3::doc::MeshDoc;
use torogao_phase3::uv;

/// Two bench spheres side by side (the second offset
/// +3 on x), each with its own UV seams marked and the
/// pair unwrapped once. Returns the unwrapped document
/// and the per-face regions (first sphere 0, second 1).
fn two_spheres() -> (MeshDoc, Vec<usize>) {
    let a = sphere_doc(2000, "pr-a");
    let b = sphere_doc(2000, "pr-b");
    let (na, fa) = (a.positions.len(), a.faces.len());
    let mut positions = a.positions.clone();
    positions.extend(b.positions.iter().map(|p| [p[0] + 3.0, p[1], p[2]]));
    let mut faces = a.faces.clone();
    faces.extend(
        b.faces
            .iter()
            .map(|f| f.iter().map(|&v| v + na as u32).collect::<Vec<u32>>()),
    );
    let mut uv = a.uv.clone();
    uv.extend(b.uv.iter().copied());
    let mut mask = a.mask.clone();
    mask.extend(b.mask.iter().copied());
    let mut weights = a.weights.clone();
    weights.extend(b.weights.iter().cloned());
    let mut seams = sphere_uv_seams(&a);
    seams.extend(
        sphere_uv_seams(&b)
            .iter()
            .map(|e| [e[0] + na as u32, e[1] + na as u32]),
    );
    let mut doc = MeshDoc {
        format: a.format.clone(),
        name: "pr-two".to_string(),
        level: 0,
        positions,
        faces,
        uv,
        donors: Vec::new(),
        uv_atlas: Vec::new(),
        mask,
        weights,
        seams: Vec::new(),
    };
    doc.seams = uv::seam_mark(&doc, &uv::SeamMark { edges: seams }).unwrap();
    let face_regions = (0..doc.faces.len())
        .map(|fi| if fi < fa { 0 } else { 1 })
        .collect();
    let out = uv::unwrap(&doc, &uv::Unwrap::default()).unwrap();
    (out, face_regions)
}

#[test]
fn pack_regions_homes_each_region_to_its_own_atlas() {
    let (doc, face_regions) = two_spheres();
    let out = uv::pack_regions(
        &doc,
        &uv::PackRegions { margin: 0.01, resolution: 2048, face_regions: face_regions.clone() },
    )
    .unwrap();
    assert_eq!(out.uv_atlas.len(), out.positions.len());
    let mut seen = std::collections::BTreeSet::new();
    for (fi, f) in out.faces.iter().enumerate() {
        let want = face_regions[fi] as u32;
        for &v in f {
            assert_eq!(out.uv_atlas[v as usize], want, "face {fi} vertex in the wrong atlas");
        }
        seen.insert(want);
    }
    assert_eq!(seen.len(), 2);
    for u in &out.uv {
        assert!((0.01 - 1e-6..=0.99 + 1e-6).contains(&u[0]) && (0.01 - 1e-6..=0.99 + 1e-6).contains(&u[1]),
            "uv {u:?} outside the margin square");
    }
    // Each sphere packs clean in its own atlas: no
    // flipped faces, no overlaps inside an atlas.
    let (flipped, overlaps, oor) = uv::defect_census(&out, &[]);
    assert!(flipped.is_empty(), "flipped: {flipped:?}");
    assert!(overlaps.is_empty(), "overlaps: {overlaps:?}");
    assert!(oor.is_empty(), "out of range: {oor:?}");
}

#[test]
fn atlas_aware_census_planted_control() {
    // Planted control: fold both atlases back into one
    // (same UVs, atlas key dropped). The two spheres
    // occupy the same square, so the overlap count must
    // come back — and vanish again on the per-region
    // document, so the zero is believed.
    let (doc, face_regions) = two_spheres();
    let out = uv::pack_regions(
        &doc,
        &uv::PackRegions { margin: 0.01, resolution: 2048, face_regions },
    )
    .unwrap();
    let (_, overlaps, _) = uv::defect_census(&out, &[]);
    assert!(overlaps.is_empty());
    let mut folded = out.clone();
    folded.uv_atlas = vec![0; folded.positions.len()];
    let (_, overlaps, _) = uv::defect_census(&folded, &[]);
    assert!(!overlaps.is_empty(), "folded atlases must overlap");
    let (_, overlaps, _) = uv::defect_census(&out, &[]);
    assert!(overlaps.is_empty());
}

#[test]
fn pack_regions_with_one_region_is_the_single_atlas_pack() {
    let (doc, _) = two_spheres();
    let n = doc.faces.len();
    let a = uv::pack(&doc, &uv::Pack { margin: 0.01, resolution: 2048 }).unwrap();
    let b = uv::pack_regions(
        &doc,
        &uv::PackRegions { margin: 0.01, resolution: 2048, face_regions: vec![0; n] },
    )
    .unwrap();
    assert_eq!(a.uv, b.uv);
    assert!(b.uv_atlas.is_empty(), "single-region pack writes no atlas key");
    assert_eq!(a.hash(), b.hash());
}

#[test]
fn pack_regions_refuses_a_short_region_list_by_name() {
    let (doc, _) = two_spheres();
    let err = uv::pack_regions(
        &doc,
        &uv::PackRegions { margin: 0.01, resolution: 2048, face_regions: vec![0; 3] },
    )
    .unwrap_err();
    assert_eq!(err.code, "InvalidFaceRegions");
}

#[test]
fn seam_feedback_regions_single_region_matches_the_plain_loop() {
    let base = sphere_doc(2000, "pr-fb");
    let marked = uv::seam_mark(&base, &uv::SeamMark { edges: sphere_uv_seams(&base) }).unwrap();
    let mut input = base.clone();
    input.seams = marked;
    let (plain, _) =
        uv::unwrap_seam_feedback(&input, &uv::Unwrap::default(), uv::SEAM_FEEDBACK_MAX_ROUNDS)
            .unwrap();
    let regions = vec![0usize; input.faces.len()];
    let (regional, report) = uv::unwrap_seam_feedback_regions(
        &input,
        &uv::Unwrap::default(),
        uv::SEAM_FEEDBACK_MAX_ROUNDS,
        &regions,
    )
    .unwrap();
    assert_eq!(regional.hash(), plain.hash());
    assert_eq!(report.occupancy_by_region.len(), 1);
    assert_eq!(report.occupancy_by_region[0].0, 0);
}

// ---------- multi-atlas per region (Owner ruling 2026-12-27) ----------
//
// Gate (c) follow-on, this tree's own form: a region
// spans as many atlases as its surface requires at
// the budget density; layouts are dealt to atlases
// and the region is written at one common scale
// (the minimum of its atlases' placement scales).

/// Four disjoint unit quads (world area 1 each, UV
/// identical to position, stretch 1) in one region.
fn four_quad_doc() -> MeshDoc {
    let proto = sphere_doc(8, "fmt");
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for k in 0..4u32 {
        let x = 2.0 * k as f32;
        let base = positions.len() as u32;
        positions.extend([[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x + 1.0, 1.0, 0.0], [x, 1.0, 0.0]]);
        faces.push(vec![base, base + 1, base + 2, base + 3]);
    }
    let n = positions.len();
    let uv: Vec<[f32; 2]> = positions.iter().map(|p| [p[0], p[1]]).collect();
    MeshDoc {
        format: proto.format.clone(),
        name: "multi-quads".to_string(),
        level: 0,
        positions,
        faces,
        uv,
        donors: Vec::new(),
        uv_atlas: Vec::new(),
        mask: vec![0.0; n],
        weights: (0..n).map(|_| Vec::new()).collect(),
        seams: Vec::new(),
    }
}

#[test]
fn pack_regions_multi_spans_a_region_across_atlases() {
    let doc = four_quad_doc();
    let face_regions = vec![0; 4];
    let mut counts = std::collections::BTreeMap::new();
    counts.insert(0usize, 4u32);
    let out = uv::pack_regions_multi(
        &doc,
        &uv::PackRegions { margin: 0.01, resolution: 2048, face_regions },
        &counts,
    )
    .unwrap();
    // Each chart carries its own atlas stamp.
    let mut stamps: Vec<u32> = out.uv_atlas.clone();
    stamps.sort_unstable();
    stamps.dedup();
    assert_eq!(stamps, vec![0, 1, 2, 3]);
    for u in &out.uv {
        assert!((0.0..=1.0).contains(&u[0]) && (0.0..=1.0).contains(&u[1]), "uv {u:?} outside its atlas");
    }
    // One common scale: every chart's packed area is
    // the same (identical charts, one scale).
    let areas: Vec<f32> = uv::vertex_charts(&out)
        .iter()
        .map(|ch| ch.iter().map(|&fi| uv::face_uv_signed_area(&out, &out.faces[fi as usize]).abs()).sum())
        .collect();
    assert!(areas.iter().all(|a| (a - areas[0]).abs() < 1e-6), "chart areas {areas:?}");
    let (_, overlaps, _) = uv::defect_census(&out, &[]);
    assert!(overlaps.is_empty(), "overlaps {overlaps:?}");
}

#[test]
fn pack_regions_multi_with_single_counts_is_pack_regions() {
    let (doc, face_regions) = two_spheres();
    let mut counts = std::collections::BTreeMap::new();
    counts.insert(0usize, 1u32);
    counts.insert(1usize, 1u32);
    let multi = uv::pack_regions_multi(
        &doc,
        &uv::PackRegions { margin: 0.01, resolution: 2048, face_regions: face_regions.clone() },
        &counts,
    )
    .unwrap();
    let single = uv::pack_regions(
        &doc,
        &uv::PackRegions { margin: 0.01, resolution: 2048, face_regions },
    )
    .unwrap();
    assert_eq!(multi.uv, single.uv);
    assert_eq!(multi.uv_atlas, single.uv_atlas);
    assert_eq!(multi.hash(), single.hash());
}

#[test]
fn region_density_multi_scales_by_root_atlases() {
    // The derivation test's chart (uv 0.01 of a
    // region totalling 0.04, 20,736 mm^2 world):
    // one atlas reads 7.1111 px/mm; four allocated
    // atlases read exactly twice that; one atlas is
    // region_density itself; zero reads zero.
    let one = torogao_phase3::bench::region_density_multi(0.01, 20_736.0, 0.04, 1);
    assert!((one - 7.1111).abs() < 0.01, "one-atlas {one}");
    let four = torogao_phase3::bench::region_density_multi(0.01, 20_736.0, 0.04, 4);
    assert!((four - 14.2222).abs() < 0.01, "four-atlas {four}");
    assert_eq!(torogao_phase3::bench::region_density_multi(0.01, 20_736.0, 0.04, 0), 0.0);
    // The allocation rule on the four-quad subject:
    // its level is 2048 * sqrt(1/14400) / sqrt(4) =
    // 8.5333 px/mm, so the 17 px/mm target allocates
    // ceil((17/8.5333)^2) = 4 and the 8 target 1.
    let doc = four_quad_doc();
    assert_eq!(torogao_phase3::bench::region_atlas_count(&doc, 17.0), 4);
    assert_eq!(torogao_phase3::bench::region_atlas_count(&doc, 8.0), 1);
}
