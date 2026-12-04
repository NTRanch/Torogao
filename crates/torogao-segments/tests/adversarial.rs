//! Adversarial-half gates: planted controls. Every refusal is
//! reached by name; the interruption control exercises the exit
//! mid-loop and lands on the authored exit segment.

use cinematic_segments::{freeze_document, play, validate, PlayInputs};
use serde_json::{json, Value};

fn golden() -> Value {
    let path = format!(
        "{}/fixtures/golden-manifest.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("parses")
}

fn code(doc: &Value) -> (String, String) {
    let e = validate(doc).expect_err("must refuse");
    (e.code.to_string(), e.message)
}

#[test]
fn planted_missing_segment_is_refused_by_name() {
    let mut doc = golden();
    doc["segments"][0]["on_complete"] = json!("no-such-segment");
    let (c, m) = code(&doc);
    assert_eq!(c, "SEG-MISSING-SEGMENT");
    assert!(
        m.contains("no-such-segment"),
        "refusal names the missing segment: {m}"
    );
    assert!(
        m.contains("opening"),
        "refusal names the referencing segment: {m}"
    );
}

#[test]
fn planted_missing_entry_is_refused_by_name() {
    let mut doc = golden();
    doc["entry"] = json!("ghost-entry");
    let (c, m) = code(&doc);
    assert_eq!(c, "SEG-MISSING-SEGMENT");
    assert!(m.contains("ghost-entry"));
}

#[test]
fn planted_inverted_loop_range_is_refused() {
    let mut doc = golden();
    doc["segments"][1]["loop"] = json!({"min": 4, "max": 2});
    let (c, m) = code(&doc);
    assert_eq!(c, "SEG-LOOP-RANGE");
    assert!(m.contains("main-loop"), "refusal names the segment: {m}");
}

#[test]
fn planted_zero_loop_min_is_refused() {
    let mut doc = golden();
    doc["segments"][1]["loop"] = json!({"min": 0, "max": 2});
    assert_eq!(code(&doc).0, "SEG-LOOP-RANGE");
}

#[test]
fn planted_interruption_mid_loop_lands_on_authored_exit() {
    // opening = 12 ticks (0..12); main-loop starts at tick 12,
    // duration 10: tick 25 is frame 3 of loop 2 — mid-loop.
    let mut inputs = PlayInputs::default();
    inputs.loops.insert("main-loop".into(), 4);
    inputs.interrupt_at_tick = Some(25);
    let trace = play(&golden(), &inputs).expect("plays");
    let entries = trace.document["entries"].as_array().unwrap();
    let exit = entries
        .iter()
        .find(|e| e["event"] == "exit" && e["path"] == "interrupt")
        .expect("interrupt exit event");
    assert_eq!(exit["segment"], json!("main-loop"));
    assert_eq!(
        exit["to"],
        json!("early-outro"),
        "lands on the authored interruption exit"
    );
    assert_eq!(exit["tick"], json!(25));
    let starts: Vec<&str> = entries
        .iter()
        .filter(|e| e["event"] == "segment_start")
        .map(|e| e["segment"].as_str().unwrap())
        .collect();
    assert_eq!(starts, ["opening", "main-loop", "early-outro"]);
    let last = entries.last().unwrap();
    assert_eq!(last["event"], json!("scene_end"));
    assert_eq!(last["reason"], json!("interrupt"));
    assert_eq!(
        entries.iter().filter(|e| e["event"] == "restore").count(),
        2
    );
    assert!(entries
        .iter()
        .filter(|e| e["event"] == "frame" && e["segment"] == "main-loop")
        .all(|e| e["tick"].as_u64().unwrap() < 25));
}

#[test]
fn planted_timeout_takes_the_interrupt_exit() {
    let mut inputs = PlayInputs::default();
    inputs.max_ticks = Some(15); // inside main-loop's first pass
    let trace = play(&golden(), &inputs).expect("plays");
    let entries = trace.document["entries"].as_array().unwrap();
    let exit = entries
        .iter()
        .find(|e| e["event"] == "exit" && e["path"] == "interrupt")
        .expect("timeout exit event");
    assert_eq!(exit["reason"], json!("timeout"));
    assert_eq!(exit["to"], json!("early-outro"));
    assert_eq!(entries.last().unwrap()["reason"], json!("timeout"));
}

#[test]
fn play_loop_choice_outside_authored_range_is_refused() {
    let mut inputs = PlayInputs::default();
    inputs.loops.insert("main-loop".into(), 99);
    let e = play(&golden(), &inputs).expect_err("must refuse");
    assert_eq!(e.code, "SEG-LOOP-RANGE");
    assert!(e.message.contains("main-loop"));
}

#[test]
fn play_loops_for_missing_segment_is_refused_by_name() {
    let mut inputs = PlayInputs::default();
    inputs.loops.insert("phantom".into(), 1);
    let e = play(&golden(), &inputs).expect_err("must refuse");
    assert_eq!(e.code, "SEG-MISSING-SEGMENT");
    assert!(e.message.contains("phantom"));
}

#[test]
fn unknown_kind_is_refused() {
    let mut doc = golden();
    doc["segments"][0]["kind"] = json!("warp");
    let (c, m) = code(&doc);
    assert_eq!(c, "SEG-KIND");
    assert!(m.contains("warp"));
}

#[test]
fn wrong_format_is_refused() {
    let mut doc = golden();
    doc["format"] = json!("segment-manifest/2");
    assert_eq!(code(&doc).0, "SEG-FORMAT");
}

#[test]
fn missing_interrupt_exit_key_is_refused() {
    let mut doc = golden();
    doc["segments"][0]
        .as_object_mut()
        .unwrap()
        .remove("on_interrupt");
    assert_eq!(code(&doc).0, "SEG-FORMAT");
}

#[test]
fn duplicate_segment_name_is_refused() {
    let mut doc = golden();
    let dup = doc["segments"][0].clone();
    doc["segments"].as_array_mut().unwrap().push(dup);
    assert_eq!(code(&doc).0, "SEG-DUPLICATE");
}

#[test]
fn transition_frame_outside_duration_is_refused() {
    let mut doc = golden();
    doc["segments"][1]["transition_frame"] = json!(10); // duration is 10
    assert_eq!(code(&doc).0, "SEG-TRANSITION");
}

#[test]
fn shake_duration_beyond_segment_is_refused() {
    let mut doc = golden();
    doc["segments"][1]["camera"]["shake_duration_frames"] = json!(11);
    assert_eq!(code(&doc).0, "SEG-CAMERA");
}

#[test]
fn negative_shake_intensity_is_refused() {
    let mut doc = golden();
    doc["segments"][1]["camera"]["shake_intensity"] = json!(-0.5);
    assert_eq!(code(&doc).0, "SEG-CAMERA");
}

#[test]
fn inverted_follow_clamp_is_refused() {
    let mut doc = golden();
    doc["camera"]["follow_clamp"]["min"] = json!([9.0, 0.5, 2.0]);
    assert_eq!(code(&doc).0, "SEG-CLAMP");
}

#[test]
fn base_position_outside_clamp_is_refused() {
    let mut doc = golden();
    doc["camera"]["base_position"] = json!([0.0, 1.5, 99.0]);
    assert_eq!(code(&doc).0, "SEG-CLAMP");
}

#[test]
fn clip_must_be_motion_clip_2() {
    let mut doc = golden();
    doc["segments"][0]["clip"]["format"] = json!("torogao-motion-clip/1");
    assert_eq!(code(&doc).0, "SEG-CLIP");
}

#[test]
fn tampered_frozen_document_is_refused() {
    let mut frozen = freeze_document(&golden()).expect("freezes");
    frozen["title"] = json!("tampered");
    assert_eq!(code(&frozen).0, "SEG-FREEZE-MISMATCH");
}

#[test]
fn zero_duration_is_refused() {
    let mut doc = golden();
    doc["segments"][0]["duration_frames"] = json!(0);
    assert_eq!(code(&doc).0, "SEG-DURATION");
}
