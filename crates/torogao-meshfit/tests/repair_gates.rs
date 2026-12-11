//! FillMesh parity battery: the `repair` module against ground
//! truth produced by running the original Blender add-on over
//! the same fixtures (`fillmesh_oracle.py`; fixtures and oracle
//! JSON live in `tests/fixtures/fillmesh/` with provenance in
//! the build record `T3-FILLMESH-PORT-RECORD-20261210.md`).
//!
//! Two oracle files are read: `oracle_expected.json` (the first
//! run) and `oracle2_expected.json` (a second run whose
//! selection delivery was repaired — the first driver's vertex
//! selection never reached the operators, voiding its
//! select-variant and snap runs; the second file's entries
//! supersede the first's key for key).
//!
//! Criteria (stated in the record before the oracle ran):
//! loop partitions equal as sets of undirected-edge sets in
//! module order; selected edge sets exactly equal; fills leave
//! the final boundary set equal, add the oracle's face count,
//! and match added area within 1e-6 relative and signed volume
//! within 1e-5 relative; post-smooth positions within 1e-4
//! absolute; quad-created faces equal as vertex sets with
//! created vertices within 1e-6 absolute; snap results equal
//! with final positions within 1e-6 absolute. Positions the
//! oracle read back are f32, so unmoved positions carry a 1e-6
//! absolute allowance everywhere.

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;
use torogao_meshfit::repair::fill::{fill_mesh, fill_mesh_select, fill_shape, fill_shape_select};
use torogao_meshfit::repair::quad::{MAX_PASSES_DEFAULT, repair_notches, simple_quad_fill};
use torogao_meshfit::repair::{
    DetectRequest, HoleTarget, PolyMesh, RepairError, boundary_loops, detect_hole, snap_vertex,
};

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fillmesh")
}

fn load_fixture(stem: &str) -> PolyMesh {
    let name = format!("{stem}.fm");
    let text = std::fs::read_to_string(fixture_dir().join(&name))
        .unwrap_or_else(|e| panic!("read fixture {name}: {e}"));
    let mut verts: Vec<[f64; 3]> = Vec::new();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        match parts[0] {
            "v" => verts.push([
                parts[1].parse().expect("vert x"),
                parts[2].parse().expect("vert y"),
                parts[3].parse().expect("vert z"),
            ]),
            "f" => faces.push(
                parts[1..]
                    .iter()
                    .map(|t| t.parse().expect("face index"))
                    .collect(),
            ),
            other => panic!("fixture {name}: unknown line tag {other}"),
        }
    }
    PolyMesh::new(verts, faces).expect("fixture builds")
}

/// The merged oracle view: oracle2 entries supersede oracle1's.
fn load_oracle() -> Value {
    let mut merged = serde_json::Map::new();
    for file in ["oracle_expected.json", "oracle2_expected.json"] {
        let path = fixture_dir().join(file);
        if !path.exists() {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {file}: {e}"));
        let data: Value =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {file}: {e}"));
        for (fixture, runs) in data.as_object().expect("oracle top object") {
            let entry = merged
                .entry(fixture.clone())
                .or_insert_with(|| Value::Object(serde_json::Map::new()));
            for (run, state) in runs.as_object().expect("runs object") {
                entry
                    .as_object_mut()
                    .expect("fixture object")
                    .insert(run.clone(), state.clone());
            }
        }
    }
    Value::Object(merged)
}

// ---------------------------------------------------------------------------
// State comparison helpers (mirror the oracle driver's dump_state).
// ---------------------------------------------------------------------------

fn sorted_face_tuples(faces: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let mut out: Vec<Vec<u32>> = faces
        .iter()
        .map(|f| {
            let mut s = f.clone();
            s.sort_unstable();
            s
        })
        .collect();
    out.sort();
    out
}

fn json_faces(state: &Value, key: &str) -> Vec<Vec<u32>> {
    state[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            f.as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_u64().unwrap() as u32)
                .collect()
        })
        .collect()
}

fn json_pairs(value: &Value) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p[0].as_u64().unwrap() as u32, p[1].as_u64().unwrap() as u32))
        .collect();
    out.sort_unstable();
    out
}

fn json_usizes(value: &Value) -> Vec<u32> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .collect()
}

fn boundary_pairs(mesh: &PolyMesh) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = mesh
        .boundary_edges()
        .iter()
        .map(|&e| {
            let [a, b] = mesh.edge_ends(e);
            (a.min(b), a.max(b))
        })
        .collect();
    out.sort_unstable();
    out
}

/// Multiset difference of face lists, compared as sorted vertex
/// tuples.
fn added_diff(before: &[Vec<u32>], after: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let mut counts: Vec<(Vec<u32>, i64)> = Vec::new();
    for t in sorted_face_tuples(before) {
        match counts.iter_mut().find(|(k, _)| *k == t) {
            Some(entry) => entry.1 -= 1,
            None => counts.push((t, -1)),
        }
    }
    for t in sorted_face_tuples(after) {
        match counts.iter_mut().find(|(k, _)| *k == t) {
            Some(entry) => entry.1 += 1,
            None => counts.push((t, 1)),
        }
    }
    let mut out: Vec<Vec<u32>> = Vec::new();
    for (tuple, delta) in counts {
        for _ in 0..delta {
            out.push(tuple.clone());
        }
    }
    out.sort();
    out
}

fn face_fan_area(positions: &[[f64; 3]], face: &[u32]) -> f64 {
    let mut area = 0.0;
    for i in 1..face.len() - 1 {
        let a = positions[face[0] as usize];
        let b = positions[face[i] as usize];
        let c = positions[face[i + 1] as usize];
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cr = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        area += 0.5 * (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
    }
    area
}

fn signed_volume(positions: &[[f64; 3]], faces: &[Vec<u32>]) -> f64 {
    let mut vol = 0.0;
    for face in faces {
        for i in 1..face.len() - 1 {
            let a = positions[face[0] as usize];
            let b = positions[face[i] as usize];
            let c = positions[face[i + 1] as usize];
            vol += (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0;
        }
    }
    vol
}

fn assert_rel(got: f64, want: f64, tol: f64, ctx: &str, what: &str) {
    let diff = (got - want).abs();
    let rel = diff / want.abs().max(1e-12);
    assert!(
        rel <= tol || diff <= 1e-12,
        "{ctx} {what}: got {got}, oracle {want} (rel {rel:e}, tol {tol:e})"
    );
}

fn assert_positions(mesh: &PolyMesh, state: &Value, pos_tol: f64, ctx: &str) {
    let oracle_positions = state["positions"].as_array().unwrap();
    assert_eq!(
        oracle_positions.len(),
        mesh.vertex_count(),
        "{ctx} positions len"
    );
    for (i, ov) in oracle_positions.iter().enumerate() {
        for c in 0..3 {
            let want = ov[c].as_f64().unwrap();
            let got = mesh.positions()[i][c];
            assert!(
                (got - want).abs() <= pos_tol,
                "{ctx} position vert {i} comp {c}: got {got}, oracle {want}, tol {pos_tol}"
            );
        }
    }
}

/// Compare a finished fill run against the oracle's state dump,
/// per the record's fill criteria: counts equal, original faces
/// preserved, added-face count equal with added vertices inside
/// the loops' vertex union, added area within 1e-6 relative,
/// signed volume within 1e-5 relative, final boundary equal,
/// positions within `pos_tol`. (The fill criteria deliberately
/// do not pin triangulation diagonals: on near-regular polygons
/// the original's diagonal ties break on float dust, while
/// every quantity above is diagonal-invariant.)
fn assert_fill_matches(mesh: &PolyMesh, base: &PolyMesh, state: &Value, pos_tol: f64, ctx: &str) {
    assert_eq!(
        mesh.vertex_count(),
        state["vert_count"].as_u64().unwrap() as usize,
        "{ctx} vert_count"
    );
    assert_eq!(
        mesh.face_count(),
        state["face_count"].as_u64().unwrap() as usize,
        "{ctx} face_count"
    );
    assert_positions(mesh, state, pos_tol, ctx);
    // Original faces preserved (multiset inclusion).
    let after = sorted_face_tuples(mesh.faces());
    for f in sorted_face_tuples(base.faces()) {
        assert!(
            after.contains(&f),
            "{ctx} original face {f:?} not preserved"
        );
    }
    // Added faces: count equal, vertices inside the loop union.
    let added = added_diff(base.faces(), mesh.faces());
    let oracle_added = json_faces(state, "added_faces");
    assert_eq!(added.len(), oracle_added.len(), "{ctx} added-face count");
    let mut loop_verts: Vec<u32> = Vec::new();
    for lp in boundary_loops(base) {
        loop_verts.extend(lp.vertices(base));
    }
    for f in &added {
        for &v in f {
            assert!(
                loop_verts.contains(&v),
                "{ctx} added face {f:?} uses non-loop vertex {v}"
            );
        }
    }
    assert_eq!(
        boundary_pairs(mesh),
        json_pairs(&state["boundary_edges"]),
        "{ctx} final boundary edges"
    );
    let my_area: f64 = added
        .iter()
        .map(|f| face_fan_area(mesh.positions(), f))
        .sum();
    assert_rel(
        my_area,
        state["added_area"].as_f64().unwrap(),
        1e-6,
        ctx,
        "added area",
    );
    let my_vol = signed_volume(mesh.positions(), mesh.faces());
    assert_rel(
        my_vol,
        state["volume"].as_f64().unwrap(),
        1e-5,
        ctx,
        "volume",
    );
}

/// Compare a finished run against the oracle's state dump.
fn assert_state_matches(mesh: &PolyMesh, base: &PolyMesh, state: &Value, pos_tol: f64, ctx: &str) {
    assert_eq!(
        mesh.vertex_count(),
        state["vert_count"].as_u64().unwrap() as usize,
        "{ctx} vert_count"
    );
    assert_eq!(
        mesh.face_count(),
        state["face_count"].as_u64().unwrap() as usize,
        "{ctx} face_count"
    );
    assert_positions(mesh, state, pos_tol, ctx);
    assert_eq!(
        sorted_face_tuples(mesh.faces()),
        sorted_face_tuples(&json_faces(state, "faces")),
        "{ctx} faces (as vertex sets)"
    );
    assert_eq!(
        boundary_pairs(mesh),
        json_pairs(&state["boundary_edges"]),
        "{ctx} final boundary edges"
    );
    assert_eq!(
        added_diff(base.faces(), mesh.faces()),
        sorted_face_tuples(&json_faces(state, "added_faces")),
        "{ctx} added faces (as vertex sets)"
    );
    let added = added_diff(base.faces(), mesh.faces());
    let my_area: f64 = added
        .iter()
        .map(|f| face_fan_area(mesh.positions(), f))
        .sum();
    assert_rel(
        my_area,
        state["added_area"].as_f64().unwrap(),
        1e-6,
        ctx,
        "added area",
    );
    let my_vol = signed_volume(mesh.positions(), mesh.faces());
    assert_rel(
        my_vol,
        state["volume"].as_f64().unwrap(),
        1e-5,
        ctx,
        "volume",
    );
}

/// Loop lists as sequences of undirected-edge sets.
fn loops_as_sets(loops: &[Vec<(u32, u32)>]) -> Vec<BTreeSet<(u32, u32)>> {
    loops
        .iter()
        .map(|lp| lp.iter().copied().collect())
        .collect()
}

fn json_loops_as_sets(value: &Value) -> Vec<BTreeSet<(u32, u32)>> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|lp| {
            lp.as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_u64().unwrap() as u32, p[1].as_u64().unwrap() as u32))
                .collect()
        })
        .collect()
}

// ---------------------------------------------------------------------------
// The battery.
// ---------------------------------------------------------------------------

fn run_one(stem: &str, run: &str, state: &Value) {
    let ctx = format!("{stem}/{run}");
    let base = load_fixture(stem);
    let mut mesh = load_fixture(stem);
    match run {
        "loops" => {
            let mine: Vec<Vec<(u32, u32)>> = boundary_loops(&mesh)
                .iter()
                .map(|lp| lp.edge_pairs(&mesh))
                .collect();
            assert_eq!(
                loops_as_sets(&mine),
                json_loops_as_sets(state),
                "{ctx} loop partition (module order)"
            );
        }
        "sel_all_default" => check_selected(&mesh, DetectRequest::default(), state, &ctx),
        "sel_all_r1" => check_selected(
            &mesh,
            DetectRequest {
                radius: 1,
                ..DetectRequest::default()
            },
            state,
            &ctx,
        ),
        "sel_all_r100" => check_selected(
            &mesh,
            DetectRequest {
                radius: 100,
                ..DetectRequest::default()
            },
            state,
            &ctx,
        ),
        "sel_single_r2" => check_selected(
            &mesh,
            DetectRequest {
                radius: 2,
                single_hole_mode: true,
                ..DetectRequest::default()
            },
            state,
            &ctx,
        ),
        "sel_index0" => check_selected(
            &mesh,
            DetectRequest {
                target: HoleTarget::Index(0),
                ..DetectRequest::default()
            },
            state,
            &ctx,
        ),
        "sel_index1" => check_selected(
            &mesh,
            DetectRequest {
                target: HoleTarget::Index(1),
                ..DetectRequest::default()
            },
            state,
            &ctx,
        ),
        "fill_mesh" => {
            fill_mesh(&mut mesh);
            assert_fill_matches(&mesh, &base, state, 1e-6, &ctx);
        }
        "fill_shape" => {
            fill_shape(&mut mesh);
            assert_fill_matches(&mesh, &base, state, 1e-4, &ctx);
        }
        "fill_mesh_select" => {
            if state.get("select_verts").is_none() {
                // First-oracle entry: its selection delivery was
                // void (see the module docs); the second oracle
                // file's entry supersedes it when present.
                return;
            }
            let verts = json_usizes(&state["select_verts"]);
            fill_mesh_select(&mut mesh, &verts).expect("fill_mesh_select runs");
            assert_fill_matches(&mesh, &base, state, 1e-6, &ctx);
        }
        "fill_mesh_select_partial" => {
            let verts = json_usizes(&state["select_verts"]);
            fill_mesh_select(&mut mesh, &verts).expect("fill_mesh_select partial runs");
            assert_fill_matches(&mesh, &base, state, 1e-6, &ctx);
        }
        "fill_shape_select" => {
            if state.get("select_verts").is_none() {
                return;
            }
            let verts = json_usizes(&state["select_verts"]);
            fill_shape_select(&mut mesh, &verts).expect("fill_shape_select runs");
            assert_fill_matches(&mesh, &base, state, 1e-4, &ctx);
        }
        "quad_repeat1" => {
            simple_quad_fill(&mut mesh, &[(5, 6)], 1).expect("quad_repeat1 runs");
            assert_state_matches(&mesh, &base, state, 1e-6, &ctx);
        }
        "quad_repeat3" => {
            simple_quad_fill(&mut mesh, &[(9, 10)], 3).expect("quad_repeat3 runs");
            assert_state_matches(&mesh, &base, state, 1e-6, &ctx);
        }
        "repair_notches" => {
            repair_notches(&mut mesh, &[], MAX_PASSES_DEFAULT).expect("repair_notches runs");
            assert_state_matches(&mesh, &base, state, 1e-6, &ctx);
        }
        "snap" => {
            if state.get("select_verts").is_none() {
                return;
            }
            let verts = json_usizes(&state["select_verts"]);
            let threshold = state["threshold"].as_f64().unwrap();
            let report = snap_vertex(&mut mesh, &verts, threshold).expect("snap runs");
            assert_positions(&mesh, state, 1e-6, &ctx);
            assert_eq!(
                report.adjusted,
                json_usizes(&state["adjusted"]),
                "{ctx} adjusted set"
            );
        }
        "fill_mesh_select_loop_verts" => {
            // Data entry for the F3 select run in the first
            // oracle file; not a run itself. The second oracle
            // file's fill_mesh_select carries its own
            // select_verts, so nothing to check here.
        }
        other => panic!("unknown oracle run {other} in {ctx}"),
    }
}

fn check_selected(mesh: &PolyMesh, request: DetectRequest, state: &Value, ctx: &str) {
    let report = detect_hole(mesh, &request).expect("detect runs");
    assert_eq!(
        report.selected,
        json_pairs(state),
        "{ctx} selected edge set"
    );
}

#[test]
fn fillmesh_parity_battery() {
    let oracle = load_oracle();
    let fixtures = oracle.as_object().expect("oracle object");
    assert!(!fixtures.is_empty(), "no oracle ground truth loaded");
    let mut runs_seen = 0usize;
    for (stem, runs) in fixtures {
        for (run, state) in runs.as_object().expect("runs object") {
            run_one(stem, run, state);
            runs_seen += 1;
        }
    }
    assert!(runs_seen >= 25, "battery saw only {runs_seen} oracle runs");
}

// ---------------------------------------------------------------------------
// Determinism (D-1397): identical inputs, byte-identical dumps.
// ---------------------------------------------------------------------------

fn canonical_dump(mesh: &PolyMesh) -> String {
    let mut out = String::new();
    for p in mesh.positions() {
        out.push_str(&format!("v {:?} {:?} {:?}\n", p[0], p[1], p[2]));
    }
    for f in mesh.faces() {
        out.push_str(&format!("f {:?}\n", f));
    }
    for (a, b) in boundary_pairs(mesh) {
        out.push_str(&format!("b {a} {b}\n"));
    }
    out
}

#[test]
fn fillmesh_twin_run_byte_identical() {
    for fixture in ["F1", "F4b"] {
        let mut a = load_fixture(fixture);
        let mut b = load_fixture(fixture);
        fill_shape(&mut a);
        fill_shape(&mut b);
        repair_notches(&mut a, &[], MAX_PASSES_DEFAULT).unwrap();
        repair_notches(&mut b, &[], MAX_PASSES_DEFAULT).unwrap();
        assert_eq!(
            canonical_dump(&a),
            canonical_dump(&b),
            "{fixture} twin-run dump differs"
        );
    }
}

// ---------------------------------------------------------------------------
// Refusals and constructor validation.
// ---------------------------------------------------------------------------

#[test]
fn repair_refusals_are_typed() {
    let mesh = load_fixture("F6");
    let got = detect_hole(
        &mesh,
        &DetectRequest {
            target: HoleTarget::Index(7),
            ..DetectRequest::default()
        },
    );
    assert!(matches!(
        got,
        Err(RepairError::HoleIndexOutOfRange {
            index: 7,
            loop_count: 1
        })
    ));

    let mut mesh2 = load_fixture("F5");
    let got = snap_vertex(&mut mesh2, &[0, 99], 0.05);
    assert!(matches!(
        got,
        Err(RepairError::UnknownVertex { vertex: 99 })
    ));

    let mut mesh3 = load_fixture("F4a");
    let got = simple_quad_fill(&mut mesh3, &[(5, 6)], 0);
    assert!(matches!(
        got,
        Err(RepairError::RepeatOutOfRange { repeat: 0 })
    ));
    let got = simple_quad_fill(&mut mesh3, &[(5, 42)], 1);
    assert!(matches!(got, Err(RepairError::UnknownEdge { a: 5, b: 42 })));

    let bad = PolyMesh::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        vec![vec![0, 1, 1]],
    );
    assert!(matches!(bad, Err(RepairError::DegenerateFace { face: 0 })));
    let bad = PolyMesh::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        vec![vec![0, 1, 9]],
    );
    assert!(matches!(
        bad,
        Err(RepairError::VertexOutOfRange {
            face: 0,
            vertex: 9,
            vertex_count: 3
        })
    ));
}
