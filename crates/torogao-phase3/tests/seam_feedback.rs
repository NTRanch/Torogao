//! Seam feedback (gap item 9 follow-on, the Owner-ruled
//! cure of 2026-12-26): this tree's unwrap -> seam
//! feedback loop — no-op identity on a clean chart, and
//! the loop's return invariants on the bench sphere.

use torogao_phase3::bench::{sphere_doc, sphere_uv_seams};
use torogao_phase3::doc::{MESH_FORMAT, MeshDoc, SkinWeight};
use torogao_phase3::uv;

fn doc(name: &str, positions: Vec<[f32; 3]>, faces: Vec<Vec<u32>>) -> MeshDoc {
    let n = positions.len();
    MeshDoc {
        format: MESH_FORMAT.to_string(),
        name: name.to_string(),
        level: 0,
        uv: vec![[0.0, 0.0]; n],
        uv_atlas: Vec::new(),
        mask: vec![0.0; n],
        weights: (0..n)
            .map(|_| {
                vec![SkinWeight {
                    bone: 0,
                    weight: 1.0,
                }]
            })
            .collect(),
        positions,
        faces,
        seams: Vec::new(),
        donors: Vec::new(),
    }
}

/// Open 3x3 planar grid, 9 verts, 8 tris.
fn open_grid() -> MeshDoc {
    let mut pos = Vec::new();
    for r in 0..3 {
        for c in 0..3 {
            pos.push([c as f32 * 0.1, r as f32 * 0.1, 0.0]);
        }
    }
    let mut faces = Vec::new();
    for r in 0..2u32 {
        for c in 0..2u32 {
            let a = r * 3 + c;
            faces.push(vec![a, a + 1, a + 4]);
            faces.push(vec![a, a + 4, a + 3]);
        }
    }
    doc("grid", pos, faces)
}

#[test]
fn seam_feedback_is_a_no_op_on_a_clean_chart() {
    // The planar grid unwraps clean in one pass: the
    // loop must not split anything, must stop after the
    // first round, and must return the plain unwrap
    // byte-for-byte.
    let plain = uv::unwrap(&open_grid(), &uv::Unwrap::default()).unwrap();
    let (out, report) =
        uv::unwrap_seam_feedback(&open_grid(), &uv::Unwrap::default(), uv::SEAM_FEEDBACK_MAX_ROUNDS)
            .unwrap();
    assert_eq!(report.splits, 0);
    assert_eq!(report.rounds, 1);
    assert_eq!(report.returned_round, 1);
    assert!(report.legs_pass);
    assert_eq!(out.hash(), plain.hash());
}

#[test]
fn seam_feedback_returns_a_fold_free_pack_on_the_sphere() {
    let base = sphere_doc(2000, "fb-sphere");
    let marked = uv::seam_mark(
        &base,
        &uv::SeamMark {
            edges: sphere_uv_seams(&base),
        },
    )
    .unwrap();
    let mut input = base.clone();
    input.seams = marked;
    let (out, report) =
        uv::unwrap_seam_feedback(&input, &uv::Unwrap::default(), uv::SEAM_FEEDBACK_MAX_ROUNDS)
            .unwrap();
    assert!(report.rounds >= 1);
    assert!(report.rounds <= uv::SEAM_FEEDBACK_MAX_ROUNDS + 1);
    // The returned state packs fold-free: the loop only
    // ever returns a legs-passing round or its best
    // fold-free measured state.
    let packed = uv::pack(
        &out,
        &uv::Pack {
            margin: 0.01,
            resolution: 2048,
        },
    )
    .unwrap();
    let (flipped, overlaps, _oor) = uv::defect_census(&packed, &[]);
    assert!(flipped.is_empty(), "flipped faces remain: {flipped:?}");
    assert!(overlaps.is_empty(), "overlapping pairs remain: {overlaps:?}");
    // The report's occupancy is the returned round's
    // own packed reading.
    assert_eq!(
        report.occupancy,
        report.rounds_detail[report.returned_round - 1].occupancy
    );
    // Determinism: a second run lands on the same
    // document and the same report.
    let (out2, report2) =
        uv::unwrap_seam_feedback(&input, &uv::Unwrap::default(), uv::SEAM_FEEDBACK_MAX_ROUNDS)
            .unwrap();
    assert_eq!(report, report2);
    assert_eq!(out.hash(), out2.hash());
}
