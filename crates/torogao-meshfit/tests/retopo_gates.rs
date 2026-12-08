//! Gate battery for the guided-retopo stage (`retopo` module),
//! ported from the study prototype's `run_gates.py`
//! (Blender-plugins study lane 4, 2026-12-05). The oracle is
//! the Python prototype: fixtures under `tests/fixtures/retopo/`
//! are its gate fixtures verbatim, and `expected-single.obj` /
//! `expected-two.obj` are its own output files — the Rust fill
//! must reproduce them byte-for-byte.
//!
//! - G1 single-patch grid nu=4 nv=3: independent census
//!   V=20, F=12, E=31, vt=20, non-quad=0 (hand-computed ground
//!   truth, counted here by a fresh OBJ parser, not the fill).
//! - G2 two-patch welding: welded census V=20, F=12, E=31;
//!   UVs 24 (the shared boundary carries two UVs per vertex:
//!   the seam is preserved).
//! - G3 planted degenerate (5-corner grid patch): refusal
//!   `E_CORNER_COUNT`, non-zero exit, NO output file — checked
//!   at the CLI seam, where the contract lives.
//! - G4 determinism: twin runs byte-identical, and byte-
//!   identical to the prototype's output on the same fixtures.
//! - Surface conformance (supporting): every output vertex's
//!   exact closest-point distance to the source surface,
//!   bounded by the prototype's sampled 0.0041 class.
//!
//! Positive controls beyond the prototype's set: `triangle`
//! must refuse `E_PATTERN_UNIMPLEMENTED`, an unknown pattern
//! `E_UNKNOWN_PATTERN`, an open side loop `E_OPEN_BOUNDARY`,
//! and a wrong corner mark `E_CORNER_MISMATCH`.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

use torogao_meshfit::retopo::{self, Refusal};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/retopo")
        .join(name)
}

fn read_fixture(name: &str) -> String {
    std::fs::read_to_string(fixture(name)).unwrap_or_else(|err| panic!("read {name}: {err}"))
}

fn fill_fixture(doc_name: &str) -> Result<retopo::FillOutput, Refusal> {
    let mesh = retopo::parse_obj(&read_fixture("dome.obj"), "dome.obj").expect("dome parses");
    let doc = retopo::load_document(&read_fixture(doc_name)).expect("document loads");
    retopo::fill(&mesh, &doc)
}

/// Independent census: parse OBJ text fresh and count
/// vertices/UVs/quads/edges/non-quad faces — the gate
/// runner's parser, not the fill's own tally.
struct ObjCensus {
    vertices: usize,
    uvs: usize,
    quads: usize,
    edges: usize,
    nonquad_faces: usize,
}

fn census_obj(text: &str) -> ObjCensus {
    let mut vertices = 0usize;
    let mut uvs = 0usize;
    let mut quads: Vec<Vec<usize>> = Vec::new();
    let mut nonquad_faces = 0usize;
    for line in text.lines() {
        if line.starts_with("v ") {
            vertices += 1;
        } else if line.starts_with("vt ") {
            uvs += 1;
        } else if line.starts_with("f ") {
            let corners: Vec<usize> = line
                .split_whitespace()
                .skip(1)
                .map(|token| {
                    token
                        .split('/')
                        .next()
                        .unwrap()
                        .parse::<usize>()
                        .expect("face index parses")
                })
                .collect();
            if corners.len() != 4 {
                nonquad_faces += 1;
            }
            quads.push(corners);
        }
    }
    let mut edges: HashSet<(usize, usize)> = HashSet::new();
    for quad in &quads {
        for k in 0..quad.len() {
            let (a, b) = (quad[k], quad[(k + 1) % quad.len()]);
            edges.insert(if a < b { (a, b) } else { (b, a) });
        }
    }
    ObjCensus {
        vertices,
        uvs,
        quads: quads.len(),
        edges: edges.len(),
        nonquad_faces,
    }
}

#[test]
fn g1_single_patch_grid_census() {
    let output = fill_fixture("strokes-single.json").expect("single patch fills");
    let census = census_obj(&output.to_obj());
    assert_eq!(census.vertices, 20, "G1 vertices");
    assert_eq!(census.uvs, 20, "G1 uvs");
    assert_eq!(census.quads, 12, "G1 quads");
    assert_eq!(census.edges, 31, "G1 edges");
    assert_eq!(census.nonquad_faces, 0, "G1 non-quad faces");
    // The fill's own census agrees with the independent count.
    let own = output.census();
    assert_eq!(own.vertices, 20);
    assert_eq!(own.uvs, 20);
    assert_eq!(own.quads, 12);
    assert_eq!(own.edges, 31);
}

#[test]
fn g2_two_patch_welding_and_uv_seam() {
    let output = fill_fixture("strokes-two.json").expect("two patches fill");
    let census = census_obj(&output.to_obj());
    // Welded: the same census as one 4x3 grid (unwelded V=24).
    assert_eq!(census.vertices, 20, "G2 welded vertices");
    assert_eq!(census.uvs, 24, "G2 per-patch UVs (seam preserved)");
    assert_eq!(census.quads, 12, "G2 quads");
    assert_eq!(census.edges, 31, "G2 edges");
    assert_eq!(census.nonquad_faces, 0, "G2 non-quad faces");
}

#[test]
fn g3_degenerate_patch_refused_at_the_cli_seam() {
    let scratch = std::env::temp_dir().join(format!("meshfit-retopo-g3-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("scratch dir");
    let out_path = scratch.join("out-degenerate.obj");
    let proc = Command::new(env!("CARGO_BIN_EXE_meshfit"))
        .args([
            "retopo",
            fixture("dome.obj").to_str().unwrap(),
            fixture("strokes-degenerate.json").to_str().unwrap(),
            out_path.to_str().unwrap(),
        ])
        .output()
        .expect("meshfit binary runs");
    assert_eq!(proc.status.code(), Some(2), "G3 non-zero exit (2)");
    let stderr = String::from_utf8(proc.stderr).expect("stderr is UTF-8");
    assert!(
        stderr.contains(
            "REFUSE E_CORNER_COUNT: patch 'p-bad': pattern 'grid' requires exactly 4 corners, got 5"
        ),
        "G3 refusal names E_CORNER_COUNT, got: {stderr}"
    );
    assert!(!out_path.exists(), "G3 writes NO output file");
    std::fs::remove_dir_all(&scratch).ok();
}

#[test]
fn g3_degenerate_patch_refused_in_the_library() {
    let refusal = refusal_of(fill_fixture("strokes-degenerate.json"));
    assert_eq!(refusal.code, "E_CORNER_COUNT");
    assert_eq!(
        refusal.detail,
        "patch 'p-bad': pattern 'grid' requires exactly 4 corners, got 5"
    );
}

#[test]
fn g4_determinism_and_prototype_byte_identity() {
    // Twin runs byte-identical.
    let first = fill_fixture("strokes-two.json").expect("run 1 fills");
    let second = fill_fixture("strokes-two.json").expect("run 2 fills");
    assert_eq!(first.to_obj(), second.to_obj(), "G4 twin runs differ");
    // Byte-identical to the Python prototype's own outputs.
    assert_eq!(
        first.to_obj(),
        read_fixture("expected-two.obj"),
        "G4 two-patch output must equal the prototype's bytes"
    );
    let single = fill_fixture("strokes-single.json").expect("single fills");
    assert_eq!(
        single.to_obj(),
        read_fixture("expected-single.obj"),
        "G4 single-patch output must equal the prototype's bytes"
    );
}

#[test]
fn surface_conformance_within_prototype_class() {
    let mesh = retopo::parse_obj(&read_fixture("dome.obj"), "dome.obj").expect("dome parses");
    let output = fill_fixture("strokes-two.json").expect("two patches fill");
    let mut max_distance = 0.0f64;
    for vertex in &output.vertices {
        let q = retopo::project_to_mesh(*vertex, &mesh);
        let d = [vertex[0] - q[0], vertex[1] - q[1], vertex[2] - q[2]];
        let distance = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        max_distance = max_distance.max(distance);
    }
    // The prototype's independent sampled check reported max
    // 0.0041 (its own sampling resolution ~0.009); the exact
    // closest-point distance is far tighter. The bound kept
    // here is the prototype's.
    assert!(
        max_distance <= 0.0041,
        "max surface distance {max_distance} exceeds the prototype's 0.0041 class"
    );
}

/// Extract the refusal from a fill that must refuse.
fn refusal_of(result: Result<retopo::FillOutput, Refusal>) -> Refusal {
    match result {
        Ok(_) => panic!("the document must refuse, but it filled"),
        Err(refusal) => refusal,
    }
}

fn mutated_single_doc(
    mutate: impl Fn(&mut serde_json::Value),
) -> Result<retopo::FillOutput, Refusal> {
    let mesh = retopo::parse_obj(&read_fixture("dome.obj"), "dome.obj").expect("dome parses");
    let mut doc: serde_json::Value =
        serde_json::from_str(&read_fixture("strokes-single.json")).expect("fixture is JSON");
    mutate(&mut doc);
    retopo::fill(&mesh, &doc)
}

#[test]
fn control_triangle_pattern_refuses_unimplemented() {
    let refusal = refusal_of(mutated_single_doc(|doc| {
        doc["patches"][0]["pattern"] = serde_json::json!({"type": "triangle", "n": 4});
    }));
    assert_eq!(refusal.code, "E_PATTERN_UNIMPLEMENTED");
}

#[test]
fn control_unknown_pattern_refuses() {
    let refusal = refusal_of(mutated_single_doc(|doc| {
        doc["patches"][0]["pattern"] = serde_json::json!({"type": "hexagrid", "nu": 4, "nv": 3});
    }));
    assert_eq!(refusal.code, "E_UNKNOWN_PATTERN");
}

#[test]
fn control_open_boundary_refuses() {
    // Reorder the sides so chain junctions no longer meet.
    let refusal = refusal_of(mutated_single_doc(|doc| {
        doc["patches"][0]["sides"] =
            serde_json::json!([["s-bottom"], ["s-top"], ["s-right"], ["s-left"]]);
    }));
    assert_eq!(refusal.code, "E_OPEN_BOUNDARY");
}

#[test]
fn control_corner_mismatch_refuses() {
    // Move one corner mark off its chain junction.
    let refusal = refusal_of(mutated_single_doc(|doc| {
        doc["patches"][0]["corners"][0] = serde_json::json!({"v": 1});
    }));
    assert_eq!(refusal.code, "E_CORNER_MISMATCH");
}
