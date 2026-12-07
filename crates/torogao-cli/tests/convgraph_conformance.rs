//! Conformance gate for torogao's bundled
//! conversation-graph/1.0 spec implementation (Lane F):
//! mirrors the spec reference's `run_gates.py` over the
//! spec's own synthetic fixtures, vendored under
//! `tests/fixtures/convgraph/`. Expected traces were produced
//! fresh by the Python reference (`cg.py`) in the lane
//! session and are compared byte for byte.

use std::path::PathBuf;

use serde_json::{Value, json};
use torogao_cli::convgraph1;
use torogao_cli::registry;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/convgraph")
}

fn load(name: &str) -> Value {
    let text = std::fs::read_to_string(fixture_dir().join(name)).expect("fixture readable");
    serde_json::from_str(&text).expect("fixture parses")
}

fn load_text(name: &str) -> String {
    std::fs::read_to_string(fixture_dir().join(name)).expect("fixture readable")
}

fn walk_trace(graph: &str, script: &str) -> String {
    let g = load(graph);
    let s = load(script);
    let steps: Vec<Value> = s
        .get("steps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let language = s.get("language").and_then(Value::as_str).unwrap_or("en");
    let trace = convgraph1::walk(&g, &steps, language, convgraph1::DEFAULT_MAX_STEPS)
        .unwrap_or_else(|r| panic!("walk refused {}: {}", r.code, r.detail));
    convgraph1::canonical_dumps(&Value::Array(trace))
}

#[test]
fn g1_roundtrip_both_fixtures_byte_identical() {
    for name in ["fixture-graph.json", "fixture-texting.json"] {
        let raw = std::fs::read(fixture_dir().join(name)).unwrap();
        let g: Value = serde_json::from_slice(&raw).unwrap();
        let errs = convgraph1::validate(&g);
        assert!(errs.is_empty(), "{name} refused: {errs:?}");
        assert_eq!(
            convgraph1::canonical_dumps(&g).into_bytes(),
            raw,
            "{name} round-trip differs"
        );
    }
}

#[test]
fn g2_walker_traces_match_the_reference_walker_byte_for_byte() {
    for (graph, script, expected) in [
        (
            "fixture-graph.json",
            "walk-main.json",
            "expected/walk-main.json",
        ),
        (
            "fixture-graph.json",
            "walk-event.json",
            "expected/walk-event.json",
        ),
        (
            "fixture-texting.json",
            "walk-texting.json",
            "expected/walk-texting.json",
        ),
    ] {
        let got = walk_trace(graph, script);
        let want = load_text(expected);
        assert_eq!(got, want, "trace for {script} differs from cg.py");
    }
}

#[test]
fn g2_walker_twin_run_determinism() {
    for (graph, script) in [
        ("fixture-graph.json", "walk-main.json"),
        ("fixture-graph.json", "walk-event.json"),
        ("fixture-texting.json", "walk-texting.json"),
    ] {
        assert_eq!(walk_trace(graph, script), walk_trace(graph, script));
    }
}

fn control_codes(name: &str) -> Vec<String> {
    let g = load(&format!("controls/{name}"));
    convgraph1::validate(&g)
        .into_iter()
        .map(|(code, _)| code)
        .collect()
}

#[test]
fn g3a_control_dangling_target() {
    assert!(control_codes("control-a-dangling.json").contains(&"CG-DANGLING-TARGET".to_string()));
}

#[test]
fn g3b_control_undeclared_predicate() {
    assert!(
        control_codes("control-b-predicate.json").contains(&"CG-PREDICATE-UNDECLARED".to_string())
    );
}

#[test]
fn g3c_control_undeclared_payload_type() {
    assert!(
        control_codes("control-c-payload-type.json")
            .contains(&"CG-PAYLOAD-TYPE-UNDECLARED".to_string())
    );
}

#[test]
fn g3d_control_one_shot_event_fired_twice() {
    let g = load("fixture-graph.json");
    let s = load("controls/control-d-event-twice.json");
    let steps: Vec<Value> = s
        .get("steps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let trace =
        convgraph1::walk(&g, &steps, "en", convgraph1::DEFAULT_MAX_STEPS).expect("walk runs");
    let fired = trace
        .iter()
        .filter(|r| r["type"] == json!("event_fired"))
        .count();
    assert_eq!(fired, 1, "one-shot event must fire exactly once");
    let last = trace.last().expect("trace non-empty");
    assert_eq!(last["type"], json!("refusal"));
    assert_eq!(last["code"], json!("CG-EVENT-CONSUMED"));
    assert_eq!(
        convgraph1::canonical_dumps(&Value::Array(trace)),
        load_text("expected/walk-control-d.json"),
        "control-d trace differs from cg.py byte for byte"
    );
}

#[test]
fn faces_dispatch_through_the_registry() {
    let ok = registry::call_tool(
        "conversation_graph_validate",
        &json!({"document": load_text("fixture-graph.json")}),
    );
    assert!(!ok.is_error, "validate face refused: {}", ok.error_message);
    assert_eq!(ok.payload["valid"], json!(true));
    assert_eq!(ok.payload["refusals"], json!([]));

    let bad = registry::call_tool(
        "conversation_graph_validate",
        &json!({"document": load_text("controls/control-a-dangling.json")}),
    );
    assert!(!bad.is_error);
    assert_eq!(bad.payload["valid"], json!(false));
    assert_eq!(
        bad.payload["refusals"][0]["code"],
        json!("CG-DANGLING-TARGET")
    );

    let walked = registry::call_tool(
        "conversation_graph_walk",
        &json!({
            "document": load_text("fixture-graph.json"),
            "script": load_text("walk-main.json"),
        }),
    );
    assert!(
        !walked.is_error,
        "walk face refused: {}",
        walked.error_message
    );
    assert_eq!(
        walked.payload["trace"].as_str().unwrap(),
        load_text("expected/walk-main.json"),
        "walk face trace differs from cg.py"
    );
    // Twin-run through the face: byte-identical.
    let walked2 = registry::call_tool(
        "conversation_graph_walk",
        &json!({
            "document": load_text("fixture-graph.json"),
            "script": load_text("walk-main.json"),
        }),
    );
    assert_eq!(walked.payload, walked2.payload);
}
