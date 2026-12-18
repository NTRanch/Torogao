//! G-2 battery for `torogao-motion-state/1`: half validation
//! (the worked example and the evaluator's semantics), half
//! adversarial (every refusal fires by name). Fixture clips are
//! authored and frozen in-test through the motion-clip API;
//! the golden worked example lives in
//! `tests/golden/motion-state-1/`.

use serde_json::{json, Value};

use torogao_format::FormatClipEngine;
use torogao_format::jsonfmt::to_d_json;
use torogao_format::motion_clip::freeze_document;
use torogao_format::motion_state::{
    parse_script, parse_state_set, run_script, trace_digest, trace_lines, validate_state_set,
    FrameSample, StatePlayer,
};

const RIG: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const OTHER_RIG: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

fn key(frame: i64, value: Value) -> Value {
    json!({"frame": frame, "interp": "linear", "key_type": "keyframe", "value": value})
}

fn chan(kind: &str, name: &str, prop: &str, keys: Vec<Value>) -> Value {
    json!({"target": {"kind": kind, "name": name, "property": prop}, "keys": keys})
}

fn clip(name: &str, rig: &str, end: i64, looping: bool, channels: Vec<Value>) -> Value {
    // Format law: a channel's final key opens no segment and
    // must carry `step` interp.
    let mut channels = channels;
    for channel in &mut channels {
        let keys = channel["keys"].as_array_mut().expect("keys");
        if let Some(last) = keys.last_mut() {
            last["interp"] = json!("step");
        }
    }
    let mut doc = json!({
        "format": "torogao-motion-clip/2",
        "name": name,
        "rig": rig,
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": end},
        "channels": channels,
        "op_log": [{"actor": "agent", "op": "author g2 test fixture clip", "seq": 0, "session": "g2-test"}],
    });
    if looping {
        doc["loop"] = json!({"start": 0, "end": end});
    }
    freeze_document(&doc, "g2-test", "test-band").expect("fixture clip freezes")
}

fn idle_clip(rig: &str) -> Value {
    clip(
        "idle",
        rig,
        24,
        true,
        vec![
            chan(
                "joint",
                "Spine",
                "rotation",
                vec![
                    key(0, json!([0.0, 0.0, 0.0, 1.0])),
                    key(12, json!([0.0, 0.06, 0.0, 0.9982])),
                    key(24, json!([0.0, 0.0, 0.0, 1.0])),
                ],
            ),
            chan(
                "joint",
                "Hips",
                "translation",
                vec![key(0, json!([0.0, 1.0, 0.0])), key(24, json!([0.0, 1.0125, 0.0]))],
            ),
        ],
    )
}

fn greet_clip(name: &str, rig: &str, nod: f64) -> Value {
    clip(
        name,
        rig,
        24,
        false,
        vec![chan(
            "joint",
            "Head",
            "rotation",
            vec![
                key(0, json!([0.0, 0.0, 0.0, 1.0])),
                key(8, json!([nod, 0.0, 0.0, 0.984])),
                key(16, json!([nod, 0.0, 0.0, 0.984])),
                key(24, json!([0.0, 0.0, 0.0, 1.0])),
            ],
        )],
    )
}

fn face_clip(rig: &str) -> Value {
    clip(
        "face",
        rig,
        48,
        true,
        vec![
            chan(
                "morph",
                "Fac_Look",
                "weight",
                vec![key(0, json!(0.0)), key(24, json!(1.0)), key(48, json!(0.0))],
            ),
            chan(
                "morph",
                "Fac_Blink",
                "weight",
                vec![
                    key(0, json!(0.0)),
                    key(20, json!(0.0)),
                    key(22, json!(1.0)),
                    key(24, json!(0.0)),
                    key(48, json!(0.0)),
                ],
            ),
        ],
    )
}

fn hash_of(doc: &Value) -> String {
    doc["freeze"]["sha256"].as_str().expect("frozen").to_string()
}

fn bytes(doc: &Value) -> Vec<u8> {
    to_d_json(doc).into_bytes()
}

/// The worked-example state document (unfrozen), built over
/// the in-test clips.
fn state_doc(clips: &[Value]) -> Value {
    let registry: Vec<Value> = clips
        .iter()
        .map(|c| json!({"name": c["name"], "sha256": hash_of(c)}))
        .collect();
    json!({
        "format": "torogao-motion-state/1",
        "name": "test-flow",
        "rig": RIG,
        "rate": {"num": 24, "den": 1},
        "parameters": [
            {"name": "look_weight", "type": "float", "default": 0.0},
            {"name": "speaking", "type": "bool", "default": false},
            {"name": "wave", "type": "trigger"},
            {"name": "begin", "type": "trigger"},
        ],
        "clips": registry,
        "motion_sets": [
            {"name": "greetings", "clips": ["greet-a", "greet-b"]},
        ],
        "layers": [
            {
                "name": "base", "kind": "override", "initial": "idle",
                "states": [
                    {"name": "idle", "clip": "idle", "loop": true},
                    {"name": "greet", "motion_set": "greetings", "default": "greet-a", "loop": false},
                    {"name": "session", "clip": "idle", "loop": true},
                ],
                "transitions": [
                    {"from": "idle", "to": "greet", "crossfade_frames": 6, "when": {"trigger": "wave"}},
                    {"from": "greet", "to": "idle", "crossfade_frames": 6, "when": {"finished": true}},
                    {"from": "idle", "to": "session", "crossfade_frames": 4, "when": {"trigger": "begin"}},
                ],
            },
            {
                "name": "face", "kind": "additive", "weight": "look_weight", "initial": "face_calm",
                "states": [
                    {"name": "face_calm", "clip": "face", "loop": true},
                    {"name": "face_bright", "clip": "face", "loop": true},
                ],
                "transitions": [
                    {"from": "face_calm", "to": "face_bright", "crossfade_frames": 8,
                     "when": {"float": "look_weight", "op": ">=", "value": 0.5}},
                    {"from": "face_bright", "to": "face_calm", "crossfade_frames": 8,
                     "when": {"float": "look_weight", "op": "<", "value": 0.5}},
                ],
            },
        ],
    })
}

fn test_clips() -> Vec<Value> {
    vec![
        idle_clip(RIG),
        greet_clip("greet-a", RIG, 0.179),
        greet_clip("greet-b", RIG, 0.2955),
        face_clip(RIG),
    ]
}

fn load_player(doc: &Value, clips: &[Value]) -> StatePlayer {
    let set = parse_state_set(&FormatClipEngine, &bytes(doc)).expect("state doc parses");
    let clip_bytes: Vec<Vec<u8>> = clips.iter().map(bytes).collect();
    let refs: Vec<&[u8]> = clip_bytes.iter().map(Vec::as_slice).collect();
    StatePlayer::load(&FormatClipEngine, set, &refs).expect("player loads")
}

fn run(doc: &Value, clips: &[Value], script_text: &str) -> Vec<FrameSample> {
    let mut player = load_player(doc, clips);
    let script = parse_script(script_text, player.set()).expect("script parses");
    run_script(&mut player, &script).expect("script runs")
}

fn base_states(sample: &FrameSample) -> Vec<(String, f64)> {
    sample.layers[0].states.clone()
}

fn channel(sample: &FrameSample, kind: &str, name: &str, prop: &str) -> Option<Vec<f64>> {
    sample
        .channels
        .iter()
        .find(|((k, n, p), _)| k == kind && n == name && p == prop)
        .map(|(_, v)| v.clone())
}

// -----------------------------------------------------------------
// Validation half.
// -----------------------------------------------------------------

#[test]
fn golden_worked_example_freezes_and_reproduces() {
    let dir = format!(
        "{}/tests/golden/motion-state-1",
        env!("CARGO_MANIFEST_DIR")
    );
    let source: Value = serde_json::from_slice(
        &std::fs::read(format!("{dir}/strobe-consent-flow.source.json")).expect("source reads"),
    )
    .expect("source parses");
    let frozen_bytes =
        std::fs::read(format!("{dir}/strobe-consent-flow.state.json")).expect("frozen reads");
    let report = validate_state_set(&FormatClipEngine, &frozen_bytes).expect("frozen validates");
    assert_eq!(report.name, "strobe-consent-flow");
    assert_eq!(report.layers, 2);
    assert_eq!(report.states, 5);
    assert_eq!(report.transitions, 6);
    let frozen = torogao_format::motion_state::freeze_state_document(
&FormatClipEngine,
        &source,
        "torogao-format motion_state g2 (2026-12-11)",
        "tier2-1e-6",
    )
    .expect("source freezes");
    assert_eq!(
        frozen["freeze"]["sha256"],
        report.freeze_sha256.expect("frozen carries a hash").as_str()
    );
    assert_eq!(to_d_json(&frozen).into_bytes(), frozen_bytes);
}

#[test]
fn golden_sequence_plays_end_to_end_and_twin_runs_identical() {
    let dir = format!(
        "{}/tests/golden/motion-state-1",
        env!("CARGO_MANIFEST_DIR")
    );
    let state_bytes =
        std::fs::read(format!("{dir}/strobe-consent-flow.state.json")).expect("state reads");
    let mut clip_bytes = Vec::new();
    for name in [
        "strobe-idle",
        "strobe-greet-a",
        "strobe-greet-b",
        "strobe-session",
        "strobe-face",
    ] {
        clip_bytes.push(
            std::fs::read(format!("{dir}/{name}.clip.json")).expect("clip reads"),
        );
    }
    let script_text =
        std::fs::read_to_string(format!("{dir}/strobe-consent-flow.trace.txt")).expect("script");
    let run_once = || {
        let set = parse_state_set(&FormatClipEngine, &state_bytes).expect("set parses");
        let script = parse_script(&script_text, &set).expect("script parses");
        let refs: Vec<&[u8]> = clip_bytes.iter().map(Vec::as_slice).collect();
        let mut player = StatePlayer::load(&FormatClipEngine, set, &refs).expect("player loads");
        run_script(&mut player, &script).expect("script runs")
    };
    let a = run_once();
    let b = run_once();
    assert_eq!(trace_lines(&a), trace_lines(&b), "twin-run traces differ");
    assert_eq!(trace_digest(&a), trace_digest(&b));
    assert_eq!(a.len(), 168);
    // Frame 10: the wave trigger starts the idle->greet fade.
    let f10 = base_states(&a[10]);
    assert_eq!(f10.len(), 2, "frame 10 is mid-crossfade: {f10:?}");
    assert_eq!(f10[0].0, "idle");
    assert_eq!(f10[1].0, "greet");
    // Frame 16: greet fully entered.
    assert_eq!(base_states(&a[16]), vec![("greet".to_string(), 1.0)]);
    // Frame 35: greet (25 frames from entry at 10) is finished;
    // the fade back to idle runs 35..=40, idle alone at 41.
    assert_eq!(base_states(&a[41]), vec![("idle".to_string(), 1.0)]);
    // Frame 92: session fully entered (fade 80..=91).
    assert_eq!(base_states(&a[92]), vec![("session".to_string(), 1.0)]);
    // Frame 152: back to idle (fade 140..=151).
    assert_eq!(base_states(&a[152]), vec![("idle".to_string(), 1.0)]);
    // Face layer: look_weight 0.8 at frame 60 starts the fade;
    // face_bright alone at 68, and its weight reads 0.8.
    let face68 = &a[68].layers[1];
    assert_eq!(face68.states, vec![("face_bright".to_string(), 1.0)]);
    assert!((face68.weight - 0.8).abs() < 1e-12);
}

#[test]
fn crossfade_midpoint_weights_are_exact() {
    let clips = test_clips();
    let doc = state_doc(&clips);
    let samples = run(&doc, &clips, "frames 8\nat 0 trigger wave\n");
    // Fade length 6: at frame 2 the incoming weight is 3/6.
    assert_eq!(
        base_states(&samples[2]),
        vec![("idle".to_string(), 0.5), ("greet".to_string(), 0.5)]
    );
    // Boundary law: at frame 6 the source contributes zero.
    assert_eq!(base_states(&samples[6]), vec![("greet".to_string(), 1.0)]);
}

#[test]
fn trigger_is_consumed_by_the_first_matching_transition() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    // A second transition reading the same trigger, later in
    // document order: it must never fire from the same pulse.
    doc["layers"][0]["transitions"].as_array_mut().expect("array").push(json!({
        "from": "idle", "to": "session", "crossfade_frames": 0, "when": {"trigger": "wave"}
    }));
    let samples = run(&doc, &clips, "frames 12\nat 0 trigger wave\n");
    for sample in &samples {
        for (name, _) in base_states(sample) {
            assert_ne!(name, "session", "second reader fired: {sample:?}");
        }
    }
    assert_eq!(base_states(&samples[6]), vec![("greet".to_string(), 1.0)]);
}

#[test]
fn trigger_does_not_latch_across_frames() {
    let clips = test_clips();
    let doc = state_doc(&clips);
    // Wave fired at frame 2 (starts greet) and again at frame
    // 4, mid-fade, when no transition can read it. The pulse
    // clears at the frame boundary: after greet finishes and
    // the layer returns to idle, no second greet may start.
    let samples = run(
        &doc,
        &clips,
        "frames 70\nat 2 trigger wave\nat 4 trigger wave\n",
    );
    let greet_entries = samples
        .iter()
        .filter(|s| base_states(s) == vec![("greet".to_string(), 1.0)])
        .count();
    assert!(greet_entries > 0, "greet played");
    // greet alone at weight 1.0 spans frames 8..=26 (entry
    // fade 2..=7, finished at age 25 on frame 27, fade back
    // 27..=32): exactly 19 frames. A latched second pulse
    // would start a second greet after frame 33.
    assert_eq!(greet_entries, 19);
    assert_eq!(base_states(&samples[69]), vec![("idle".to_string(), 1.0)]);
}

#[test]
fn additive_layer_scales_with_its_weight_parameter() {
    let clips = test_clips();
    let doc = state_doc(&clips);
    // look_weight stays 0: the additive face layer contributes
    // exactly nothing even though its clip plays.
    let samples = run(&doc, &clips, "frames 30\n");
    for sample in &samples {
        assert_eq!(
            channel(sample, "morph", "Fac_Look", "weight"),
            Some(vec![0.0]),
            "frame {}",
            sample.frame
        );
    }
    // look_weight 0.8 from frame 0: at frame 24 the face clip
    // samples Fac_Look = 1.0, composed = 0.8 * 1.0.
    let samples = run(&doc, &clips, "frames 30\nat 0 set look_weight 0.8\n");
    let v = channel(&samples[24], "morph", "Fac_Look", "weight").expect("channel present");
    assert!((v[0] - 0.8).abs() < 1e-9, "composed Fac_Look {v:?}");
}

#[test]
fn looping_state_wraps_its_clip() {
    let clips = test_clips();
    let doc = state_doc(&clips);
    let samples = run(&doc, &clips, "frames 60\n");
    let a = channel(&samples[5], "joint", "Spine", "rotation").expect("spine at 5");
    let b = channel(&samples[29], "joint", "Spine", "rotation").expect("spine at 29");
    assert_eq!(a, b, "idle clip must wrap with its 24-frame loop");
}

#[test]
fn motion_set_selection_changes_the_played_clip() {
    let clips = test_clips();
    let doc = state_doc(&clips);
    let default_run = run(&doc, &clips, "frames 20\nat 0 trigger wave\n");
    let selected_run = run(
        &doc,
        &clips,
        "frames 20\nat 0 select base greet greet-b\nat 0 trigger wave\n",
    );
    // Greet age 12 at frame 12 (entered at 0, fade 0..=5,
    // age counts from entry): the Head nod holds its peak,
    // deeper in greet-b than in greet-a.
    let a = channel(&default_run[12], "joint", "Head", "rotation").expect("head a");
    let b = channel(&selected_run[12], "joint", "Head", "rotation").expect("head b");
    assert!(b[0] > a[0] + 0.05, "greet-b nods deeper: a={a:?} b={b:?}");
}

// -----------------------------------------------------------------
// Adversarial half: every refusal fires by name.
// -----------------------------------------------------------------

fn expect_code(doc: &Value, code: &str) {
    let err = parse_state_set(&FormatClipEngine, &bytes(doc)).expect_err("document must refuse");
    assert_eq!(err.code(), code, "wrong refusal: {err}");
}

#[test]
fn adversarial_float_frame_refuses() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    doc["layers"][0]["transitions"][0]["crossfade_frames"] = json!(6.5);
    expect_code(&doc, "TG-STATE-FLOAT-FRAME");
    let mut doc = state_doc(&clips);
    doc["layers"][0]["transitions"][0]["crossfade_frames"] = json!(6.0);
    expect_code(&doc, "TG-STATE-FLOAT-FRAME");
}

#[test]
fn adversarial_negative_crossfade_refuses() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    doc["layers"][0]["transitions"][0]["crossfade_frames"] = json!(-1);
    expect_code(&doc, "TG-STATE-NEGATIVE-FRAME");
}

#[test]
fn adversarial_unknown_state_refuses() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    doc["layers"][0]["transitions"][0]["to"] = json!("dance");
    expect_code(&doc, "TG-STATE-UNKNOWN-STATE");
}

#[test]
fn adversarial_unknown_clip_refuses() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    doc["layers"][0]["states"][0]["clip"] = json!("missing-clip");
    expect_code(&doc, "TG-STATE-UNKNOWN-CLIP");
}

#[test]
fn adversarial_duplicate_parameter_refuses() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    doc["parameters"]
        .as_array_mut()
        .expect("array")
        .push(json!({"name": "wave", "type": "trigger"}));
    expect_code(&doc, "TG-STATE-DUPLICATE-PARAMETER");
}

#[test]
fn adversarial_duplicate_state_refuses() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    doc["layers"][0]["states"]
        .as_array_mut()
        .expect("array")
        .push(json!({"name": "idle", "clip": "idle", "loop": true}));
    expect_code(&doc, "TG-STATE-DUPLICATE-STATE");
}

#[test]
fn adversarial_undeclared_parameter_in_condition_refuses() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    doc["layers"][0]["transitions"][0]["when"] = json!({"trigger": "cheer"});
    expect_code(&doc, "TG-STATE-UNKNOWN-PARAMETER");
}

#[test]
fn adversarial_condition_type_mismatch_refuses() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    doc["layers"][0]["transitions"][0]["when"] = json!({"bool": "look_weight", "is": true});
    expect_code(&doc, "TG-STATE-PARAM-TYPE");
}

#[test]
fn adversarial_nonfinite_default_refuses() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    // 1e999 is not representable: serde_json hands us null,
    // which is not a finite number either way.
    doc["parameters"][0]["default"] = serde_json::from_str("1e999").unwrap_or(Value::Null);
    expect_code(&doc, "TG-STATE-PARAM-VALUE");
}

#[test]
fn adversarial_clip_hash_mismatch_refuses_at_load() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    doc["clips"][0]["sha256"] = json!(OTHER_RIG);
    let set = parse_state_set(&FormatClipEngine, &bytes(&doc)).expect("doc itself is well-formed");
    let clip_bytes: Vec<Vec<u8>> = clips.iter().map(bytes).collect();
    let refs: Vec<&[u8]> = clip_bytes.iter().map(Vec::as_slice).collect();
    let err = StatePlayer::load(&FormatClipEngine, set, &refs).expect_err("load must refuse");
    assert_eq!(err.code(), "TG-STATE-CLIP-HASH");
}

#[test]
fn adversarial_rig_mismatch_refuses_at_load() {
    let mut clips = test_clips();
    clips[0] = idle_clip(OTHER_RIG);
    // The registry names the other-rig clip's hash, so the
    // hash check passes and the rig check is what fires.
    let doc = state_doc(&clips);
    let set = parse_state_set(&FormatClipEngine, &bytes(&doc)).expect("doc parses");
    let clip_bytes: Vec<Vec<u8>> = clips.iter().map(bytes).collect();
    let refs: Vec<&[u8]> = clip_bytes.iter().map(Vec::as_slice).collect();
    let err = StatePlayer::load(&FormatClipEngine, set, &refs).expect_err("load must refuse");
    assert_eq!(err.code(), "TG-STATE-RIG-MISMATCH");
}

#[test]
fn adversarial_crossfade_longer_than_target_refuses_at_load() {
    let clips = test_clips();
    let mut doc = state_doc(&clips);
    doc["layers"][0]["transitions"][0]["crossfade_frames"] = json!(30);
    let set = parse_state_set(&FormatClipEngine, &bytes(&doc)).expect("doc parses");
    let clip_bytes: Vec<Vec<u8>> = clips.iter().map(bytes).collect();
    let refs: Vec<&[u8]> = clip_bytes.iter().map(Vec::as_slice).collect();
    let err = StatePlayer::load(&FormatClipEngine, set, &refs).expect_err("load must refuse");
    assert_eq!(err.code(), "TG-STATE-CROSSFADE-TOO-LONG");
}

#[test]
fn adversarial_tampered_freeze_hash_refuses() {
    let clips = test_clips();
    let doc = state_doc(&clips);
    let frozen = torogao_format::motion_state::freeze_state_document(&FormatClipEngine, &doc, "g2-test", "test-band")
        .expect("doc freezes");
    let mut tampered = frozen.clone();
    tampered["name"] = json!("test-flow-tampered");
    expect_code(&tampered, "TG-STATE-FREEZE-HASH");
    // The untampered frozen document validates.
    assert!(parse_state_set(&FormatClipEngine, &bytes(&frozen)).is_ok());
}
