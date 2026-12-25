//! The blending battery (DESIGN §6 Phase 1): the
//! compiler is a pure function to frozen hashed output
//! (D-1397), boundary continuity is measured and
//! bounded by the named threshold, and the IK solvers
//! are verified against known geometry.

use torogao_phase1::blend::{BlendSpec, CONTINUITY_MAX_STEP_MILLI, IkConstraint};
use torogao_phase1::ik::{dist, solve_chain, solve_two_bone};

const BLEND: &str = include_str!("fixtures/blend-multi.json");

fn fixture() -> BlendSpec {
    BlendSpec::parse(BLEND).expect("blend fixture parses")
}

#[test]
fn double_compile_is_byte_identical() {
    let spec = fixture();
    let a = spec.compile().expect("compiles");
    let b = spec.compile().expect("compiles again");
    assert_eq!(a.canonical_bytes(), b.canonical_bytes());
    assert_eq!(a.hash(), b.hash());
    // A fresh parse of the same document compiles to
    // the same frozen bytes.
    let c = fixture().compile().expect("compiles from a fresh parse");
    assert_eq!(a.canonical_bytes(), c.canonical_bytes());
}

#[test]
fn boundary_continuity_is_measured_and_bounded() {
    let frozen = fixture().compile().expect("compiles");
    assert!(
        frozen.boundary_max_step_milli > 0,
        "the fixture must actually move (non-vacuous metric)"
    );
    assert!(
        frozen.boundary_max_step_milli <= CONTINUITY_MAX_STEP_MILLI,
        "boundary step {} exceeds the named bound {CONTINUITY_MAX_STEP_MILLI}",
        frozen.boundary_max_step_milli
    );
    // Both declared IK constraints are frozen into the
    // output by the compiler.
    assert_eq!(frozen.ik.len(), 2);
}

#[test]
fn two_bone_reaches_its_target_with_exact_segments() {
    let spec = fixture();
    let constraint = match &spec.ik[0] {
        IkConstraint::TwoBone { constraint, .. } => *constraint,
        other => panic!("fixture ik[0] must be two-bone, got {other:?}"),
    };
    let sol = solve_two_bone(&constraint);
    assert!(dist(sol.end, constraint.target) < 1e-9);
    assert!(sol.residual < 1e-9);
    assert!((dist(sol.elbow, constraint.root) - constraint.len_a).abs() < 1e-9);
    assert!((dist(sol.end, sol.elbow) - constraint.len_b).abs() < 1e-9);

    // An unreachable target reports its shortfall
    // honestly: residual is the gap, not a clamp to 0.
    let far = torogao_phase1::ik::TwoBoneConstraint {
        target: [3.0, 0.0, 0.0],
        ..constraint
    };
    let sol = solve_two_bone(&far);
    assert!((sol.residual - 1.0).abs() < 1e-9);
    assert!((dist(sol.end, far.root) - 2.0).abs() < 1e-9);
}

#[test]
fn chain_solve_is_deterministic_with_lengths_preserved() {
    let spec = fixture();
    let constraint = match &spec.ik[1] {
        IkConstraint::Chain { constraint, .. } => constraint.clone(),
        other => panic!("fixture ik[1] must be chain, got {other:?}"),
    };
    let a = solve_chain(&constraint);
    let b = solve_chain(&constraint);
    assert_eq!(a, b, "fixed-iteration CCD must be bit-reproducible");
    assert_eq!(a[0], constraint.base, "the base never moves");
    for (i, len) in constraint.lengths.iter().enumerate() {
        assert!(
            (dist(a[i], a[i + 1]) - len).abs() < 1e-9,
            "segment {i} length drifted"
        );
    }
    let end = a[a.len() - 1];
    assert!(
        dist(end, constraint.target) < 0.05,
        "chain end must land within 0.05 of the target"
    );
}

#[test]
fn blend_refusals_are_by_name() {
    // A track naming an undeclared clip.
    let mut value: serde_json::Value = serde_json::from_str(BLEND).expect("json");
    value["tracks"][0]["clip"] = serde_json::json!("ghost");
    let spec =
        BlendSpec::parse(&serde_json::to_string(&value).expect("serialises")).expect("parses");
    let refusal = spec.compile().expect_err("must refuse");
    assert_eq!(refusal.kind, "UnknownClip");

    // A weight curve whose keys run backwards.
    let mut value: serde_json::Value = serde_json::from_str(BLEND).expect("json");
    value["tracks"][0]["weight"] = serde_json::json!([
        {"t_us": 50000, "v_milli": 1000},
        {"t_us": 0, "v_milli": 500}
    ]);
    let spec =
        BlendSpec::parse(&serde_json::to_string(&value).expect("serialises")).expect("parses");
    let refusal = spec.compile().expect_err("must refuse");
    assert_eq!(refusal.kind, "NonMonotonicKeys");

    // An empty channel curve.
    let mut value: serde_json::Value = serde_json::from_str(BLEND).expect("json");
    value["clips"][0]["channels"]["arm.l"] = serde_json::json!([]);
    let spec =
        BlendSpec::parse(&serde_json::to_string(&value).expect("serialises")).expect("parses");
    let refusal = spec.compile().expect_err("must refuse");
    assert_eq!(refusal.kind, "EmptyCurve");
}
