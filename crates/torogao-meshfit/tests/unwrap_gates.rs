//! Gates for the OptCuts unwrap stage (verifier clause).
//!
//! The always-on controls are the study stage's planted inputs —
//! degenerate faces and a non-manifold edge must refuse by name,
//! before any binary runs — plus the `%.9g` formatter's known
//! values (the stage's byte format). When the vendored binary is
//! built (`tools/optcuts/build.sh`), the end-to-end gates run: a
//! cube unwraps with full coverage, a two-component input reports
//! two components, and the twin run is byte-identical (the M5
//! determinism shape, applied to this stage).

use std::path::PathBuf;

use torogao_meshfit::error::MeshfitError;
use torogao_meshfit::unwrap::{fmt_g9, resolve_binary, unwrap};

fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "meshfit-unwrap-gates-{}-{name}",
        std::process::id()
    ))
}

fn write_obj(name: &str, text: &str) -> PathBuf {
    let path = temp_path(name);
    std::fs::write(&path, text).expect("write fixture");
    path
}

const CUBE: &str = "\
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 0 0 1
v 1 0 1
v 1 1 1
v 0 1 1
f 1 3 2
f 1 4 3
f 5 6 7
f 5 7 8
f 1 2 6
f 1 6 5
f 4 8 7
f 4 7 3
f 1 5 8
f 1 8 4
f 2 3 7
f 2 7 6
";

#[test]
fn g9_formatting_matches_c_printf() {
    assert_eq!(fmt_g9(0.0), "0");
    assert_eq!(fmt_g9(1.0), "1");
    assert_eq!(fmt_g9(0.5), "0.5");
    assert_eq!(fmt_g9(-2.5), "-2.5");
    assert_eq!(fmt_g9(100.0), "100");
    assert_eq!(fmt_g9(4.698307030639219), "4.69830703");
    assert_eq!(fmt_g9(0.0001), "0.0001");
    assert_eq!(fmt_g9(0.0000123456789), "1.23456789e-05");
    assert_eq!(fmt_g9(1234567891.0), "1.23456789e+09");
}

#[test]
fn degenerate_faces_refuse_before_any_binary_runs() {
    // One good triangle and one collinear (zero-area) triangle.
    let input = write_obj(
        "degenerate.obj",
        "v 0 0 0\nv 1 0 0\nv 2 0 0\nv 0 1 0\nf 1 2 4\nf 1 2 3\n",
    );
    let out = temp_path("degenerate-out.obj");
    let err = unwrap(
        PathBuf::from("/nonexistent/OptCuts_bin").as_path(),
        &input,
        &out,
        None,
    )
    .err();
    assert!(
        matches!(err, Some(MeshfitError::UnwrapDegenerate { count: 1 })),
        "degenerate input must refuse by name, got {err:?}"
    );
}

#[test]
fn non_manifold_input_refuses_before_any_binary_runs() {
    // Three triangles sharing edge (1,2).
    let input = write_obj(
        "nonmanifold.obj",
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nv 1 1 1\n\
         f 1 2 3\nf 2 1 4\nf 1 2 5\n",
    );
    let out = temp_path("nonmanifold-out.obj");
    let err = unwrap(
        PathBuf::from("/nonexistent/OptCuts_bin").as_path(),
        &input,
        &out,
        None,
    )
    .err();
    assert!(
        matches!(err, Some(MeshfitError::UnwrapNonManifold { edges: 1 })),
        "non-manifold input must refuse by name, got {err:?}"
    );
}

#[test]
fn missing_binary_is_a_named_unavailability() {
    let input = write_obj("cube-missing.obj", CUBE);
    let out = temp_path("cube-missing-out.obj");
    let err = unwrap(
        PathBuf::from("/nonexistent/OptCuts_bin").as_path(),
        &input,
        &out,
        None,
    )
    .err();
    assert!(
        matches!(err, Some(MeshfitError::UnwrapUnavailable { .. })),
        "a missing stage binary must refuse by name, got {err:?}"
    );
}

#[test]
fn end_to_end_cube_unwraps_and_twin_run_is_byte_identical() {
    let Some(binary) = resolve_binary(None) else {
        eprintln!("unwrap end-to-end gate NOT RUN: stage binary not built");
        return;
    };
    let input = write_obj("cube.obj", CUBE);
    let out1 = temp_path("cube-out1.obj");
    let out2 = temp_path("cube-out2.obj");
    let report = unwrap(&binary, &input, &out1, None).expect("cube unwraps");
    assert_eq!(report.components, 1);
    assert!(
        report.coverage_complete(),
        "cube coverage {}/{}",
        report.covered_faces,
        report.total_faces
    );
    let text = std::fs::read_to_string(&out1).expect("read output");
    assert!(text.contains("vt "), "output carries UVs");
    unwrap(&binary, &input, &out2, None).expect("twin unwraps");
    assert_eq!(
        std::fs::read(&out1).expect("read 1"),
        std::fs::read(&out2).expect("read 2"),
        "twin-run outputs must be byte-identical"
    );
}

#[test]
fn two_components_report_and_cover() {
    let Some(binary) = resolve_binary(None) else {
        eprintln!("unwrap two-component gate NOT RUN: stage binary not built");
        return;
    };
    // The cube plus a copy translated by (3,0,0), indices offset.
    let mut text = String::from(CUBE);
    for line in CUBE.lines() {
        if let Some(rest) = line.strip_prefix("v ") {
            let coords: Vec<f64> = rest
                .split_whitespace()
                .map(|t| t.parse().expect("coord"))
                .collect();
            text.push_str(&format!(
                "v {} {} {}\n",
                coords[0] + 3.0,
                coords[1],
                coords[2]
            ));
        }
    }
    for line in CUBE.lines() {
        if let Some(rest) = line.strip_prefix("f ") {
            let idx: Vec<usize> = rest
                .split_whitespace()
                .map(|t| t.parse::<usize>().expect("index") + 8)
                .collect();
            text.push_str(&format!("f {} {} {}\n", idx[0], idx[1], idx[2]));
        }
    }
    let input = write_obj("two-cubes.obj", &text);
    let out = temp_path("two-cubes-out.obj");
    let report = unwrap(&binary, &input, &out, None).expect("two cubes unwrap");
    assert_eq!(report.components, 2);
    assert!(report.coverage_complete());
}
