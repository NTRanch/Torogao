//! Differential for the `delaunay_2d` port against ground truth
//! captured from Blender 5.0.1's Fill Curve node (N-gons mode) through
//! the exact `cad.py` solid-chain face stage — Join Geometry of Curve
//! Primitive Line segments -> Curve to Mesh -> Merge by Distance
//! (WELD = 2e-4, All) -> Mesh to Curve -> Fill Curve — evaluated via
//! the depsgraph (see the GN evaluation programme account, stage
//! S2a). Capture script: `~/.local/share/pax/gn-eval-s2a-20261228/
//! capture2.py` on primo; captures: `tests/data/cdt_captures.json`.
//!
//! The gate is exact: vertex positions (bitwise through the chain's
//! `f32` stage), the edge array (pairs AND order) and the face rings
//! (start AND order) must all match Blender's output on every
//! captured polygon.

use serde::Deserialize;
use torogao_geofunc::delaunay_2d::fill_curve_ngons;

#[derive(Deserialize)]
struct Fill {
    verts: Vec<[f32; 3]>,
    edges: Vec<[u32; 2]>,
    polys: Vec<(u32, u32)>,
    loops: Vec<u32>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    points: Vec<[f64; 2]>,
    fill: Fill,
}

#[test]
fn delaunay_2d_matches_blender_captures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/cdt_captures.json");
    let text = std::fs::read_to_string(path).expect("captures file present");
    let cases: Vec<Case> = serde_json::from_str(&text).expect("captures parse");
    assert!(cases.len() >= 16, "capture corpus present: {}", cases.len());
    let mut failures = Vec::new();
    for case in &cases {
        let pts: Vec<[f32; 2]> = case
            .points
            .iter()
            .map(|p| [p[0] as f32, p[1] as f32])
            .collect();
        let got = fill_curve_ngons(&pts);
        let want = &case.fill;
        let mut why: Option<String> = None;
        if got.verts.len() != want.verts.len() {
            why = Some(format!(
                "vert count {} != {}",
                got.verts.len(),
                want.verts.len()
            ));
        } else if got.edges != want.edges {
            let first = got
                .edges
                .iter()
                .zip(want.edges.iter())
                .position(|(a, b)| a != b);
            why = Some(format!(
                "edge array diverges at {:?}: got {:?} want {:?} (lens {} vs {})",
                first,
                first.map(|i| got.edges[i]),
                first.map(|i| want.edges[i]),
                got.edges.len(),
                want.edges.len()
            ));
        } else {
            let want_faces: Vec<Vec<u32>> = want
                .polys
                .iter()
                .map(|&(start, total)| {
                    want.loops[start as usize..(start + total) as usize].to_vec()
                })
                .collect();
            if got.faces != want_faces {
                why = Some(format!(
                    "faces diverge: got {:?} want {:?}",
                    got.faces, want_faces
                ));
            } else {
                for (i, v) in got.verts.iter().enumerate() {
                    let w = want.verts[i];
                    if v[0] as f32 != w[0] || v[1] as f32 != w[1] || w[2] != 0.0 {
                        why = Some(format!("vert {i} {v:?} != {w:?}"));
                        break;
                    }
                }
            }
        }
        if let Some(why) = why {
            failures.push(format!("{}: {}", case.name, why));
        }
    }
    assert!(
        failures.is_empty(),
        "CDT differential failures ({}/{}):\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}
