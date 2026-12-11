//! Parity battery and contract tests for the L-system engine.
//!
//! Parity criteria — stated before the battery ran (record:
//! RUN2-LSYSTEMS-PORT-RECORD-20261210.md):
//!
//! - **String level.** Expansion strings must equal, byte for
//!   byte, an independent implementation of the artefact's
//!   documented semantics (`rewriting_system.md`: parallel
//!   application), generated in the lane seat and frozen as
//!   `fixtures/oracle_strings.json`. The cleaned strings must
//!   match the same fixture's cleaned forms.
//! - **Geometry level.** For every oracle case, the unique
//!   segment set of the engine's polyline must equal the
//!   segment set of the artefact's own evaluated geometry
//!   (the artefact's modifier evaluated under the estate
//!   Blender full build, in the lane seat only, frozen as
//!   `fixtures/oracle_geometry.json` / `oracle_synth.json`).
//!   The comparison surface is the *set*: the artefact's
//!   wrap group welds the renderer's output with a Merge by
//!   Distance (0.101), which drops the duplicate edges a
//!   retracing path draws and shifts the vertices of
//!   near-coincident points. Unique-segment counts must be
//!   exactly equal, and every oracle segment must match a
//!   distinct engine segment: endpoints compared as
//!   unordered pairs, a match exact when both endpoints
//!   agree to 1e-3 (the artefact computes in f32 and the
//!   fixture was dumped at 5 decimal places), and in all
//!   cases within 0.11 — just above the weld distance, the
//!   most a welded vertex can move. At least 7/8 of every
//!   case's segments must match exactly. (Measured in the
//!   lane seat before this criterion was set: 19 of 21 cases
//!   are fully exact; 2D Plant i4 has 8 boundary segments
//!   matching within 1e-4; Bush i3 has 15 weld-shifted
//!   segments, worst deviation 0.0412. Drawn counts exceed
//!   unique counts exactly where a grammar retraces, e.g.
//!   Sierpinski i2 draws 25 for 24 unique, 2D Plant i4
//!   draws 360 for 250 unique.)
//! - **Determinism (D-1397).** Every battery case generated
//!   twice must produce byte-identical canonical
//!   serialisations (sha256 asserted in-test).

use super::*;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn fixture_json(path: &str) -> Value {
    let text = match path {
        "geometry" => include_str!("fixtures/oracle_geometry.json"),
        "synth" => include_str!("fixtures/oracle_synth.json"),
        "strings" => include_str!("fixtures/oracle_strings.json"),
        _ => unreachable!(),
    };
    serde_json::from_str(text).expect("fixture parses")
}

/// One segment as an unordered pair of raw endpoints.
type Segment = ([f64; 3], [f64; 3]);

/// A segment's canonical key: its endpoints quantised to
/// the 1e-3 grid and sorted.
type SegmentKey = ([i64; 3], [i64; 3]);

fn segment_key(segment: &Segment) -> ([i64; 3], [i64; 3]) {
    let key = |p: [f64; 3]| {
        [
            (p[0] * 1000.0).round() as i64,
            (p[1] * 1000.0).round() as i64,
            (p[2] * 1000.0).round() as i64,
        ]
    };
    let (a, b) = (key(segment.0), key(segment.1));
    if a <= b { (a, b) } else { (b, a) }
}

/// A polyline's unique segments, deduplicated on the 1e-3
/// key — the welded surface the artefact's wrap presents.
fn unique_segments(polyline: &Polyline) -> Vec<Segment> {
    let mut keyed: Vec<(SegmentKey, Segment)> = polyline
        .edges
        .iter()
        .map(|&[a, b]| {
            let pa = polyline.vertices[a as usize];
            let pb = polyline.vertices[b as usize];
            let segment = (
                [f64::from(pa[0]), f64::from(pa[1]), f64::from(pa[2])],
                [f64::from(pb[0]), f64::from(pb[1]), f64::from(pb[2])],
            );
            (segment_key(&segment), segment)
        })
        .collect();
    keyed.sort_by_key(|entry| entry.0);
    keyed.dedup_by(|next, prev| next.0 == prev.0);
    keyed.into_iter().map(|(_, segment)| segment).collect()
}

/// The oracle fixture's unique segments, same construction.
fn oracle_unique_segments(case: &Value) -> Vec<Segment> {
    let verts: Vec<[f64; 3]> = case["verts"]
        .as_array()
        .expect("verts array")
        .iter()
        .map(|v| {
            let c: Vec<f64> = v
                .as_array()
                .expect("vertex array")
                .iter()
                .map(|n| n.as_f64().expect("coordinate"))
                .collect();
            [c[0], c[1], c[2]]
        })
        .collect();
    let mut keyed: Vec<(SegmentKey, Segment)> = case["edges"]
        .as_array()
        .expect("edges array")
        .iter()
        .map(|e| {
            let pair: Vec<usize> = e
                .as_array()
                .expect("edge array")
                .iter()
                .map(|n| n.as_u64().expect("vertex index") as usize)
                .collect();
            let segment = (verts[pair[0]], verts[pair[1]]);
            (segment_key(&segment), segment)
        })
        .collect();
    keyed.sort_by_key(|entry| entry.0);
    keyed.dedup_by(|next, prev| next.0 == prev.0);
    keyed.into_iter().map(|(_, segment)| segment).collect()
}

/// Worst endpoint deviation between two segments, over both
/// orientations.
fn segment_deviation(a: &Segment, b: &Segment) -> f64 {
    let dist = |p: [f64; 3], q: [f64; 3]| {
        ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
    };
    let forward = dist(a.0, b.0).max(dist(a.1, b.1));
    let reverse = dist(a.0, b.1).max(dist(a.1, b.0));
    forward.min(reverse)
}

fn assert_geometry_parity(case_name: &str, generated: &Generated, fixture: &Value) {
    let case = &fixture[case_name];
    assert!(
        !case.is_null(),
        "oracle case {case_name} present in fixture"
    );
    let mine = unique_segments(&generated.polyline);
    let oracle = oracle_unique_segments(case);
    assert!(
        generated.polyline.edges.len() >= oracle.len(),
        "{case_name}: drawn segments never fewer than the welded surface"
    );
    assert_eq!(
        mine.len(),
        oracle.len(),
        "{case_name}: unique segment count (mine vs oracle)"
    );
    // Greedy matching: each oracle segment takes the nearest
    // still-unmatched engine segment.
    let mut used = vec![false; mine.len()];
    let mut exact = 0usize;
    for oracle_segment in &oracle {
        let mut best: Option<(f64, usize)> = None;
        for (index, my_segment) in mine.iter().enumerate() {
            if used[index] {
                continue;
            }
            let deviation = segment_deviation(oracle_segment, my_segment);
            if best.is_none_or(|(d, _)| deviation < d) {
                best = Some((deviation, index));
            }
        }
        let (deviation, index) = best.expect("an unmatched engine segment exists");
        used[index] = true;
        assert!(
            deviation <= 0.11,
            "{case_name}: segment deviation {deviation} beyond the weld bound"
        );
        if deviation <= 0.002 {
            exact += 1;
        }
    }
    assert!(
        exact * 8 >= oracle.len() * 7,
        "{case_name}: only {exact} of {} segments match exactly",
        oracle.len()
    );
}

fn preset_case(fixture: &Value, case_name: &str, preset_name: &str, iterations: u32) {
    let (grammar, params) = preset(preset_name).expect("preset exists");
    let generated = generate(&grammar, iterations, ExpandLimits::uncapped(), params)
        .expect("generation succeeds");
    assert_geometry_parity(case_name, &generated, fixture);
}

#[test]
fn geometry_parity_presets() {
    let fixture = fixture_json("geometry");
    for iterations in 1..=5 {
        preset_case(
            &fixture,
            &format!("dragon_i{iterations}"),
            "Dragon Curve",
            iterations,
        );
    }
    for iterations in 1..=3 {
        preset_case(
            &fixture,
            &format!("sierpinski_i{iterations}"),
            "Sierpinski Gasket",
            iterations,
        );
        preset_case(&fixture, &format!("bush_i{iterations}"), "Bush", iterations);
    }
    for iterations in 1..=4 {
        preset_case(
            &fixture,
            &format!("plant2d_i{iterations}"),
            "2D Plant 01",
            iterations,
        );
    }
}

#[test]
fn geometry_parity_custom_doc_example() {
    // The rewriting_system.md example rule, as a Custom
    // grammar: axiom X, rule X=F++//F, Angle Add (0, 30, 0).
    let fixture = fixture_json("geometry");
    let grammar = Grammar::new("X", &[('X', "F++//F")]).expect("grammar");
    let mut params = TurtleParams::artefact_default();
    params.angle_add_deg = [0.0, 30.0, 0.0];
    for iterations in 1..=3 {
        let generated = generate(&grammar, iterations, ExpandLimits::uncapped(), params)
            .expect("generation succeeds");
        assert_geometry_parity(&format!("custom_doc_i{iterations}"), &generated, &fixture);
    }
}

#[test]
fn geometry_parity_synthetic_turtle_cases() {
    let fixture = fixture_json("synth");
    // ^ and \ (the pitch/roll counterparts no preset uses),
    // plus & and /, all four axes classes in one string.
    let mut params = TurtleParams::artefact_default();
    params.angle_add_deg = [20.0, 30.0, 40.0];
    let polyline = interpret("F^F\\F&F/F", &params).expect("interpret");
    let generated = Generated {
        expansion: expand(&Grammar::new("", &[]).unwrap(), 0, ExpandLimits::uncapped()).unwrap(),
        cleaned: String::new(),
        polyline,
    };
    assert_geometry_parity("synth_axes", &generated, &fixture);

    // " doubles the step length, _ divides it back, under a
    // Step Size Scale of 2.
    let mut params = TurtleParams::artefact_default();
    params.step_size_scale = 2.0;
    let polyline = interpret("F\"F_F", &params).expect("interpret");
    let generated = Generated {
        expansion: expand(&Grammar::new("", &[]).unwrap(), 0, ExpandLimits::uncapped()).unwrap(),
        cleaned: String::new(),
        polyline,
    };
    assert_geometry_parity("synth_scale", &generated, &fixture);

    // Bracket push/pop restoring position and heading.
    let mut params = TurtleParams::artefact_default();
    params.angle_add_deg = [0.0, 25.0, 0.0];
    let polyline = interpret("F[+F][-F]F", &params).expect("interpret");
    let generated = Generated {
        expansion: expand(&Grammar::new("", &[]).unwrap(), 0, ExpandLimits::uncapped()).unwrap(),
        cleaned: String::new(),
        polyline,
    };
    assert_geometry_parity("synth_stack", &generated, &fixture);
}

#[test]
fn string_parity_against_independent_rewriter() {
    let fixture = fixture_json("strings");
    let cases: [(&str, &str); 5] = [
        ("dragon", "Dragon Curve"),
        ("sierpinski", "Sierpinski Gasket"),
        ("plant2d", "2D Plant 01"),
        ("bush", "Bush"),
        ("custom_doc", ""),
    ];
    for (case_name, preset_name) in cases {
        let (grammar, _params) = if preset_name.is_empty() {
            (
                Grammar::new("X", &[('X', "F++//F")]).expect("grammar"),
                TurtleParams::artefact_default(),
            )
        } else {
            preset(preset_name).expect("preset exists")
        };
        let expected_steps: Vec<String> = fixture[case_name]["steps"]
            .as_array()
            .expect("steps array")
            .iter()
            .map(|s| s.as_str().expect("step string").to_owned())
            .collect();
        let iterations = u32::try_from(expected_steps.len() - 1).expect("step count");
        let expansion =
            expand(&grammar, iterations, ExpandLimits::uncapped()).expect("expansion succeeds");
        assert_eq!(
            expansion.steps, expected_steps,
            "{case_name}: expansion steps"
        );
        let expected_cleaned: Vec<String> = fixture[case_name]["cleaned"]
            .as_array()
            .expect("cleaned array")
            .iter()
            .map(|s| s.as_str().expect("cleaned string").to_owned())
            .collect();
        let cleaned: Vec<String> = expansion.steps.iter().map(|s| clean(s)).collect();
        assert_eq!(cleaned, expected_cleaned, "{case_name}: cleaned steps");
    }
}

/// Canonical serialisation for the D-1397 twin-run check:
/// every expansion step, then every vertex as f32 bits,
/// then every edge.
fn canonical_bytes(generated: &Generated) -> Vec<u8> {
    let mut bytes = Vec::new();
    for step in &generated.expansion.steps {
        bytes.extend_from_slice(step.as_bytes());
        bytes.push(0);
    }
    bytes.extend_from_slice(generated.cleaned.as_bytes());
    bytes.push(0);
    for vertex in &generated.polyline.vertices {
        for component in vertex {
            bytes.extend_from_slice(&component.to_bits().to_le_bytes());
        }
    }
    for edge in &generated.polyline.edges {
        for index in edge {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
    }
    bytes
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn determinism_twin_run() {
    for (preset_name, iterations) in [
        ("Dragon Curve", 5),
        ("Sierpinski Gasket", 3),
        ("2D Plant 01", 4),
        ("Bush", 3),
    ] {
        let (grammar, params) = preset(preset_name).expect("preset exists");
        let first =
            generate(&grammar, iterations, ExpandLimits::uncapped(), params).expect("first run");
        let second =
            generate(&grammar, iterations, ExpandLimits::uncapped(), params).expect("second run");
        assert_eq!(
            sha256_hex(&canonical_bytes(&first)),
            sha256_hex(&canonical_bytes(&second)),
            "{preset_name}: twin-run hash"
        );
    }
    // The stochastic operator is deterministic under its
    // seed contract, and the seed actually matters.
    let mut params = TurtleParams::artefact_default();
    params.seed = 7;
    let first = interpret("F~F~F~F", &params).expect("first");
    let second = interpret("F~F~F~F", &params).expect("second");
    assert_eq!(first, second, "same seed, same geometry");
    params.seed = 8;
    let third = interpret("F~F~F~F", &params).expect("third");
    assert_ne!(first, third, "different seed, different geometry");
    for vertex in &first.vertices {
        for component in vertex {
            assert!(component.is_finite(), "finite coordinates");
        }
    }
}

#[test]
fn length_guard_skips_remaining_iterations() {
    // Dragon Curve string lengths: 2, 6, 14, 30, 62, 126.
    // Under the artefact default cap (100), the sixth
    // iteration starts from a 126-character string and is
    // skipped.
    let (grammar, _params) = preset("Dragon Curve").expect("preset exists");
    let expansion =
        expand(&grammar, 6, ExpandLimits::artefact_default()).expect("expansion succeeds");
    assert_eq!(expansion.iterations_applied(), 5);
    assert_eq!(expansion.iterations_skipped, 1);
    assert_eq!(expansion.final_string().chars().count(), 126);
}

#[test]
fn grammar_contract_refusals() {
    assert!(matches!(
        Grammar::new("X", &[('X', "F"), ('X', "G")]),
        Err(LSystemError::DuplicateRule { predecessor: 'X' })
    ));
    assert!(matches!(
        Grammar::parse_rule_strings(&["X"]),
        Err(LSystemError::RuleMissingEquals { index: 0 })
    ));
    assert!(matches!(
        Grammar::parse_rule_strings(&["XY=F"]),
        Err(LSystemError::RulePredecessorNotSingleChar { index: 0 })
    ));
    let parsed =
        Grammar::parse_rule_strings(&["", "X=F++//F", "Y=-FX-Y", "Z="]).expect("rules parse");
    assert_eq!(
        parsed,
        vec![
            ('X', "F++//F".to_owned()),
            ('Y', "-FX-Y".to_owned()),
            ('Z', String::new()),
        ]
    );
    assert!(matches!(
        expand(
            &Grammar::new("X", &[]).expect("grammar"),
            MAX_ITERATIONS + 1,
            ExpandLimits::uncapped()
        ),
        Err(LSystemError::TooManyIterations { .. })
    ));
}

#[test]
fn turtle_contract_refusals() {
    let params = TurtleParams::artefact_default();
    assert!(matches!(
        interpret("]", &params),
        Err(LSystemError::UnbalancedPop)
    ));
    assert!(matches!(
        interpret("F]F", &params),
        Err(LSystemError::UnbalancedPop)
    ));
    let deep = "[".repeat(turtle::MAX_STACK_DEPTH + 1);
    assert!(matches!(
        interpret(&deep, &params),
        Err(LSystemError::StackTooDeep { .. })
    ));
    // Unclosed brackets are tolerated: the pushed state is
    // simply never restored.
    let polyline = interpret("F[F", &params).expect("unclosed bracket tolerated");
    assert_eq!(polyline.edges.len(), 2);
}

#[test]
fn segment_bound_is_enforced() {
    let params = TurtleParams::artefact_default();
    let long = "F".repeat(turtle::MAX_SEGMENTS + 1);
    assert!(matches!(
        interpret(&long, &params),
        Err(LSystemError::TooManySegments { .. })
    ));
}

#[test]
fn welded_surface_semantics_are_pinned() {
    // The renderer draws every F; the artefact's wrap weld
    // drops retraced duplicates. Both numbers are asserted
    // for the two most-retracing battery cases so the
    // distinction stays visible rather than absorbed by the
    // set comparison.
    let (grammar, params) = preset("Sierpinski Gasket").expect("preset exists");
    let generated =
        generate(&grammar, 2, ExpandLimits::uncapped(), params).expect("generation succeeds");
    assert_eq!(generated.polyline.edges.len(), 25, "sierpinski i2 drawn");
    assert_eq!(
        unique_segments(&generated.polyline).len(),
        24,
        "sierpinski i2 unique"
    );

    let (grammar, params) = preset("2D Plant 01").expect("preset exists");
    let generated =
        generate(&grammar, 4, ExpandLimits::uncapped(), params).expect("generation succeeds");
    assert_eq!(generated.polyline.edges.len(), 360, "plant2d i4 drawn");
    assert_eq!(
        unique_segments(&generated.polyline).len(),
        250,
        "plant2d i4 unique"
    );
}
