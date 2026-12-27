//! World-scale restoration plant (gap item 9 follow-on,
//! the collapsed-chart cure): this tree's unwrap
//! comparator (flips, overlaps, density-normalised
//! distortion) is invariant under a uniform rescale of
//! a chart, and the LSCM candidate's scale is set by
//! its pin pair alone. If a chart can leave the unwrap
//! at a scale far from its world scale while a sibling
//! chart leaves at q = 1, the pack's common scale
//! prices the difference into the density legs. The
//! plant unwraps a cut tube (an LSCM-shaped chart)
//! beside a flat grid (a hinge-shaped chart) and
//! requires both to leave at world scale.

use torogao_phase3::doc::{MESH_FORMAT, MeshDoc, SkinWeight, face_area};
use torogao_phase3::uv;

fn doc(positions: Vec<[f32; 3]>, faces: Vec<Vec<u32>>) -> MeshDoc {
    let n = positions.len();
    MeshDoc {
        format: MESH_FORMAT.to_string(),
        name: "ws-plant".to_string(),
        level: 0,
        positions,
        faces,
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
        seams: Vec::new(),
        donors: Vec::new(),
    }
}

/// The cut tube (radius 0.04, length 0.01, 48 segments
/// around, one quad row along, triangulated) beside a
/// flat 3x3 grid offset +2 on x. Returns the doc and
/// the tube's seam edges.
fn tube_and_grid() -> (MeshDoc, Vec<[u32; 2]>) {
    let seg = 48u32;
    let (r, len) = (0.04f32, 0.01f32);
    let mut pos = Vec::new();
    for ring in 0..2u32 {
        let z = len * ring as f32;
        for i in 0..seg {
            let th = (i as f32 / seg as f32) * std::f32::consts::TAU;
            pos.push([r * th.cos(), r * th.sin(), z]);
        }
    }
    let v = |ring: u32, i: u32| ring * seg + (i % seg);
    let mut faces = Vec::new();
    for i in 0..seg {
        let (a, b) = (v(0, i), v(0, i + 1));
        let (c, d) = (v(1, i), v(1, i + 1));
        faces.push(vec![a, b, d]);
        faces.push(vec![a, d, c]);
    }
    let seams = vec![[v(0, 0), v(1, 0)]];
    let off = pos.len() as u32;
    for rr in 0..3u32 {
        for cc in 0..3u32 {
            pos.push([2.0 + cc as f32 * 0.1, rr as f32 * 0.1, 0.0]);
        }
    }
    for rr in 0..2u32 {
        for cc in 0..2u32 {
            let a = off + rr * 3 + cc;
            faces.push(vec![a, a + 1, a + 4]);
            faces.push(vec![a, a + 4, a + 3]);
        }
    }
    (doc(pos, faces), seams)
}

fn chart_q(d: &MeshDoc, comp: &[u32]) -> f32 {
    let (mut su, mut sw) = (0.0f32, 0.0f32);
    for &fi in comp {
        let f = &d.faces[fi as usize];
        sw += face_area(d, f);
        su += uv::face_uv_signed_area(d, f).abs();
    }
    (su / sw).sqrt()
}

#[test]
fn unwrap_leaves_every_chart_at_world_scale() {
    let (mut input, seams) = tube_and_grid();
    input.seams = uv::seam_mark(&input, &uv::SeamMark { edges: seams }).unwrap();
    let out = uv::unwrap(&input, &uv::Unwrap::default()).unwrap();
    let cs = uv::seam_charts(&out);
    assert_eq!(cs.len(), 2, "expected tube + grid charts, got {}", cs.len());
    for comp in &cs {
        let q = chart_q(&out, comp);
        assert!(q > 0.7 && q < 1.4, "chart left the unwrap at q = {q}");
    }
}
