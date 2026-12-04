//! Validation-half gates: golden round-trip, freeze, determinism,
//! completion path, counters, surrender/restore, parking, embargo,
//! camera clamp and shake-as-data.

use cinematic_segments::{
    canonical_hash, freeze_document, play, serialize_canonical, validate, PlayInputs,
};
use serde_json::{json, Value};

fn golden() -> Value {
    let path = format!(
        "{}/fixtures/golden-manifest.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("parses")
}

#[test]
fn golden_manifest_validates() {
    validate(&golden()).expect("golden validates");
}

#[test]
fn golden_round_trip_is_byte_identical() {
    let frozen = freeze_document(&golden()).expect("freezes");
    let text = serialize_canonical(&frozen);
    let reparsed: Value = serde_json::from_str(&text).expect("reparses");
    validate(&reparsed).expect("reparsed frozen validates");
    let refrozen = freeze_document(&reparsed).expect("refreezes");
    assert_eq!(serialize_canonical(&refrozen), text);
    let gpath = format!("{}/fixtures/golden-frozen.json", env!("CARGO_MANIFEST_DIR"));
    let stored = std::fs::read_to_string(gpath).expect("golden frozen stored");
    assert_eq!(stored.trim_end(), text, "golden frozen bytes drifted");
}

#[test]
fn frozen_hash_recomputes() {
    let frozen = freeze_document(&golden()).expect("freezes");
    assert_eq!(
        frozen["freeze"]["hash"].as_str().unwrap(),
        canonical_hash(&frozen)
    );
}

#[test]
fn twin_run_trace_is_byte_identical() {
    let doc = golden();
    let mut inputs = PlayInputs::default();
    inputs.loops.insert("main-loop".into(), 3);
    let a = play(&doc, &inputs).expect("plays");
    let b = play(&doc, &inputs).expect("plays");
    assert_eq!(a.to_canonical_string(), b.to_canonical_string());
    assert_eq!(a.hash(), b.hash());
    // Positive control: a different loop choice MUST change the trace.
    let mut other = PlayInputs::default();
    other.loops.insert("main-loop".into(), 2);
    let c = play(&doc, &other).expect("plays");
    assert_ne!(
        a.hash(),
        c.hash(),
        "control: differing inputs must change the trace"
    );
}

#[test]
fn completion_path_visits_all_segments_in_order() {
    let trace = play(&golden(), &PlayInputs::default()).expect("plays");
    let starts: Vec<&str> = trace.document["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "segment_start")
        .map(|e| e["segment"].as_str().unwrap())
        .collect();
    assert_eq!(
        starts,
        [
            "opening",
            "main-loop",
            "bridge",
            "finale-start",
            "finale-loop",
            "closing",
            "closing-loop"
        ]
    );
    assert_eq!(
        trace.document["entries"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["reason"],
        json!("completed")
    );
}

#[test]
fn surrender_retains_prior_and_restore_returns_it() {
    let trace = play(&golden(), &PlayInputs::default()).expect("plays");
    let entries = trace.document["entries"].as_array().unwrap();
    let surr: Vec<&Value> = entries
        .iter()
        .filter(|e| e["event"] == "surrender")
        .collect();
    assert_eq!(surr.len(), 2);
    assert!(surr.iter().any(|e| e["actor"] == "actor-a"
        && e["from_state"] == "Idle"
        && e["to_state"] == "SlavedToDirector"));
    let rest: Vec<&Value> = entries.iter().filter(|e| e["event"] == "restore").collect();
    assert_eq!(rest.len(), 2);
    assert!(rest
        .iter()
        .any(|e| e["actor"] == "actor-b" && e["to_state"] == "Patrol"));
}

#[test]
fn spectators_are_parked_at_authored_positions() {
    let trace = play(&golden(), &PlayInputs::default()).expect("plays");
    let park = trace.document["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["event"] == "park")
        .expect("park event");
    assert_eq!(park["actor"], json!("watcher-a"));
    assert_eq!(park["parking"], json!([4.0, 0.0, 2.0]));
}

#[test]
fn loop_and_part_counters_advance() {
    let mut inputs = PlayInputs::default();
    inputs.loops.insert("main-loop".into(), 3);
    let trace = play(&golden(), &inputs).expect("plays");
    let entries = trace.document["entries"].as_array().unwrap();
    let loop_starts: Vec<u64> = entries
        .iter()
        .filter(|e| e["event"] == "loop_start" && e["segment"] == "main-loop")
        .map(|e| e["loop_index"].as_u64().unwrap())
        .collect();
    assert_eq!(loop_starts, [1, 2, 3]);
    let parts: Vec<u64> = entries
        .iter()
        .filter(|e| e["event"] == "segment_start")
        .map(|e| e["part_index"].as_u64().unwrap())
        .collect();
    assert_eq!(parts, [1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn transition_point_fires_at_authored_frame() {
    let trace = play(&golden(), &PlayInputs::default()).expect("plays");
    let tp: Vec<&Value> = trace.document["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "transition_point")
        .collect();
    assert_eq!(tp.len(), 2, "one per main-loop iteration (min loops = 2)");
    assert!(tp
        .iter()
        .all(|e| e["segment"] == "main-loop" && e["segment_frame"] == 6));
}

#[test]
fn embargo_blocks_retrigger_until_its_tick() {
    let trace = play(&golden(), &PlayInputs::default()).expect("plays");
    let total = trace.document["total_ticks"].as_u64().unwrap();
    assert_eq!(trace.embargo_until(), total + 45);
    assert!(!trace.can_retrigger(total + 44));
    assert!(trace.can_retrigger(total + 45));
}

#[test]
fn camera_stays_inside_follow_clamp_and_shake_is_bounded() {
    let trace = play(&golden(), &PlayInputs::default()).expect("plays");
    let mut saw_shake = false;
    for e in trace.document["entries"].as_array().unwrap() {
        if e["event"] != "frame" {
            continue;
        }
        let cam = e["camera_position"].as_array().unwrap();
        assert!(cam[0].as_f64().unwrap() >= -8.0 && cam[0].as_f64().unwrap() <= 8.0);
        assert!(cam[1].as_f64().unwrap() >= 0.5 && cam[1].as_f64().unwrap() <= 3.0);
        assert!(cam[2].as_f64().unwrap() >= 2.0 && cam[2].as_f64().unwrap() <= 9.0);
        let off = e["shake_offset"].as_array().unwrap();
        for c in off.iter() {
            assert!(
                c.as_f64().unwrap().abs() <= 0.5,
                "shake bounded by largest authored intensity"
            );
        }
        if off.iter().any(|c| c.as_f64().unwrap() != 0.0) {
            saw_shake = true;
        }
    }
    assert!(
        saw_shake,
        "positive control: shake data must produce nonzero offsets somewhere"
    );
}

#[test]
fn default_loops_use_authored_minimum() {
    let trace = play(&golden(), &PlayInputs::default()).expect("plays");
    assert_eq!(trace.document["inputs"]["loops"]["main-loop"], json!(2));
    assert_eq!(trace.document["inputs"]["loops"]["finale-loop"], json!(1));
}
