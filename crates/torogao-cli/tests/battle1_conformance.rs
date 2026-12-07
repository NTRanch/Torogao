//! Conformance gate for torogao's bundled battle/1 spec
//! implementation (Lane F): mirrors the spec reference's
//! `run_gates.py` gate for gate over the spec's own synthetic
//! fixtures, vendored under `tests/fixtures/battle1/`.
//! Expected evaluator outputs were produced fresh by the
//! Python reference (`run_gates.evaluate_all()`) in the
//! lane session and are compared byte for byte.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};
use torogao_cli::battle1;
use torogao_cli::registry;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/battle1")
}

fn load(name: &str) -> (Vec<u8>, Value) {
    let raw = std::fs::read(fixture_dir().join(name)).expect("fixture readable");
    let obj = battle1::parse(&raw).expect("fixture parses canonical");
    (raw, obj)
}

fn fixture_tables() -> BTreeMap<String, Value> {
    let mut tables = BTreeMap::new();
    for stem in [
        "difficulty",
        "skills",
        "combos",
        "buffs",
        "elite_effects",
        "frame_rows",
        "frame_sim_cases",
        "judge_cases",
        "phases",
        "recovery_cases",
        "statblock_cases",
        "subsystem",
    ] {
        let (_, obj) = load(&format!("{stem}.json"));
        tables.insert(stem.to_string(), obj);
    }
    tables
}

#[test]
fn g1_roundtrip_every_fixture_byte_identical() {
    for name in [
        "difficulty.json",
        "skills.json",
        "combos.json",
        "buffs.json",
        "elite_effects.json",
        "frame_rows.json",
        "frame_sim_cases.json",
        "judge_cases.json",
        "phases.json",
        "recovery_cases.json",
        "statblock_cases.json",
        "subsystem.json",
    ] {
        let (raw, obj) = load(name);
        if let Some(kind) = obj.get("kind").and_then(Value::as_str) {
            if [
                "difficulty",
                "skill",
                "phase_fsm",
                "subsystem",
                "frame_row",
                "buff",
            ]
            .contains(&kind)
            {
                battle1::validate_table(&obj)
                    .unwrap_or_else(|r| panic!("{name} refused {}: {}", r.code, r.detail));
            }
        }
        assert_eq!(
            battle1::canonical_bytes(&obj).expect("serialises"),
            raw,
            "{name} re-serialisation differs"
        );
    }
}

#[test]
fn g1_cross_table_and_case_expectations_reproduce() {
    // evaluate_all runs the cross-table validators and asserts
    // every case expectation internally; succeeding at all is
    // the gate (the reference asserts identically).
    let tables = fixture_tables();
    battle1::evaluate_all(&tables).expect("all case expectations reproduce");
}

#[test]
fn g2_trace_matches_python_reference_byte_identically() {
    let tables = fixture_tables();
    let got = battle1::evaluate_all(&tables).expect("evaluates");
    let expected =
        std::fs::read(fixture_dir().join("expected_trace.json")).expect("expected trace readable");
    assert_eq!(got, expected, "evaluator trace differs from battle.py");
}

#[test]
fn g2_twin_run_determinism_byte_identical() {
    let tables = fixture_tables();
    let a = battle1::evaluate_all(&tables).expect("run a");
    let b = battle1::evaluate_all(&tables).expect("run b");
    assert_eq!(a, b);
}

fn control_code(name: &str) -> String {
    let raw = std::fs::read(fixture_dir().join("controls").join(name)).expect("control readable");
    let obj = battle1::parse(&raw).expect("control parses canonical");
    let kind = obj.get("kind").and_then(Value::as_str).unwrap_or("");
    let result = if kind == "buff_application" {
        let buff = obj.get("buff").cloned().unwrap_or(Value::Null);
        let stack = obj.get("stack").and_then(Value::as_i64).unwrap_or(0) as i128;
        battle1::buff_sum(&buff, stack).map(|_| ())
    } else if kind == "statblock_cases" {
        (|| {
            for c in obj.get("rows").and_then(Value::as_array).unwrap() {
                battle1::check_transition(c)?;
            }
            Ok(())
        })()
    } else {
        battle1::validate_table(&obj)
    };
    result
        .expect_err("control must be refused")
        .code
        .to_string()
}

#[test]
fn g3a_control_difficulty_product_mismatch() {
    assert_eq!(
        control_code("difficulty_bad.json"),
        "E_FIX_PRODUCT_MISMATCH"
    );
}

#[test]
fn g3b_control_buff_stack_exceeds_series_max() {
    assert_eq!(
        control_code("buff_stack_bad.json"),
        "E_BUFF_STACK_EXCEEDS_SERIES_MAX"
    );
}

#[test]
fn g3c_control_rescale_discipline_scaled() {
    assert_eq!(
        control_code("statblock_bad.json"),
        "E_RESCALE_DISCIPLINE_SCALED"
    );
}

#[test]
fn g3d_control_negative_frames() {
    assert_eq!(control_code("frame_row_bad.json"), "E_NEGATIVE_FRAMES");
}

#[test]
fn faces_dispatch_through_the_registry() {
    let (diff_raw, _) = load("difficulty.json");
    let ok = registry::call_tool(
        "battle_table_validate",
        &json!({"document": String::from_utf8(diff_raw).unwrap()}),
    );
    assert!(!ok.is_error, "validate face refused: {}", ok.error_message);
    assert_eq!(ok.payload["valid"], json!(true));
    assert_eq!(ok.payload["kind"], json!("difficulty"));

    let (bad_raw, _) = (|| {
        let raw = std::fs::read(fixture_dir().join("controls/difficulty_bad.json")).unwrap();
        (raw, Value::Null)
    })();
    let refused = registry::call_tool(
        "battle_table_validate",
        &json!({"document": String::from_utf8(bad_raw).unwrap()}),
    );
    assert!(refused.is_error);
    assert_eq!(refused.error_code, "E_FIX_PRODUCT_MISMATCH");

    let (cases_raw, _) = load("frame_sim_cases.json");
    let (rows_raw, _) = load("frame_rows.json");
    let evaluated = registry::call_tool(
        "battle_evaluate",
        &json!({
            "document": String::from_utf8(cases_raw).unwrap(),
            "frame_rows": String::from_utf8(rows_raw).unwrap(),
        }),
    );
    assert!(
        !evaluated.is_error,
        "evaluate face refused: {}",
        evaluated.error_message
    );
    let tables = fixture_tables();
    let trace = battle1::evaluate_all(&tables).expect("evaluates");
    let trace_obj: Value = serde_json::from_slice(&trace).unwrap();
    let expected_sim = battle1::canonical_bytes(&trace_obj["frame_sim"]).unwrap();
    assert_eq!(
        evaluated.payload["evaluated"].as_str().unwrap().as_bytes(),
        expected_sim.as_slice(),
        "evaluate face frame-sim output differs from the reference algebra"
    );
}
