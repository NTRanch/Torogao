//! Differential for `merge_by_distance` against ground truth captured
//! from Blender 5.0.1's GeometryNodeMergeByDistance (mode All) through
//! the deployed executor's Blender build (see the GN evaluation
//! programme account, stage S3). Capture script:
//! `~/.local/share/pax/gn-eval-s3-20261228/capture.py` on primo;
//! captures: `tests/data/mbd_captures.json` (54 pairs).
//!
//! The gate is combinatorially exact: kept-vertex set AND order,
//! loop/poly remapping, and merged positions (bitwise `f32`) must all
//! match Blender's output on every captured pair.

use serde::Deserialize;
use torogao_geofunc::merge_by_distance::merge_by_distance;

#[derive(Deserialize)]
struct Mesh {
    verts: Vec<[f32; 3]>,
    polys: Vec<(u32, u32)>,
    loops: Vec<u32>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    dist: f32,
    pre: Mesh,
    post: Mesh,
}

#[test]
fn merge_by_distance_matches_blender_captures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/mbd_captures.json");
    let text = std::fs::read_to_string(path).expect("captures file present");
    let cases: Vec<Case> = serde_json::from_str(&text).expect("captures parse");
    assert!(cases.len() >= 40, "capture corpus present: {}", cases.len());
    let mut failures = Vec::new();
    for case in &cases {
        let got = merge_by_distance(&case.pre.verts, &case.pre.polys, &case.pre.loops, case.dist);
        let want = &case.post;
        if got.verts.len() != want.verts.len()
            || got.polys != want.polys
            || got.loops != want.loops
            || got
                .verts
                .iter()
                .zip(&want.verts)
                .any(|(a, b)| a.iter().zip(b).any(|(x, y)| x.to_bits() != y.to_bits()))
        {
            failures.push(format!(
                "{}: got {}v/{}p/{}l want {}v/{}p/{}l",
                case.name,
                got.verts.len(),
                got.polys.len(),
                got.loops.len(),
                want.verts.len(),
                want.polys.len(),
                want.loops.len()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{}/{} cases FAILED:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}
