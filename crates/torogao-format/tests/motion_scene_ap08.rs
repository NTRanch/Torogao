//! AP-08a / AP-08b battery for `torogao-motion-scene/1` and
//! `StatePlayer::swap_set`. Split: 11 validation tests, 17
//! adversarial (typed refusals, atomicity, negative controls).

use serde_json::{Value, json};
use torogao_format::FormatClipEngine;
use torogao_format::motion_scene::{
    SceneFrame, ScenePlayer, character_trace_line, freeze_scene_document, parse_scene,
    parse_scene_script, run_scene_script, scene_trace_digest, scene_trace_lines,
};
use torogao_format::motion_state::{
    StatePlayer, freeze_state_document, parse_script, parse_state_set, run_script, trace_lines,
};

const STATE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/motion-state-1");
const SCENE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/motion-scene-1");
const CLIPS: [&str; 5] = [
    "strobe-idle",
    "strobe-greet-a",
    "strobe-greet-b",
    "strobe-session",
    "strobe-face",
];

fn read(dir: &str, name: &str) -> Vec<u8> {
    std::fs::read(format!("{dir}/{name}")).expect("fixture present")
}

fn text(dir: &str, name: &str) -> String {
    String::from_utf8(read(dir, name)).expect("fixture is UTF-8")
}

fn json_of(dir: &str, name: &str) -> Value {
    serde_json::from_slice(&read(dir, name)).expect("fixture is JSON")
}

fn clip_bytes() -> Vec<Vec<u8>> {
    CLIPS
        .iter()
        .map(|c| read(STATE_DIR, &format!("{c}.clip.json")))
        .collect()
}

fn base_set() -> Vec<u8> {
    read(STATE_DIR, "strobe-consent-flow.state.json")
}

fn alt_set() -> Vec<u8> {
    read(SCENE_DIR, "strobe-consent-flow-alt.state.json")
}

fn duet_script() -> String {
    text(SCENE_DIR, "strobe-duet.script.txt")
}

/// The duet scene source, unfrozen (mutation tests edit it).
fn duet_source() -> Value {
    json_of(SCENE_DIR, "strobe-duet.source.json")
}

fn load(scene: &[u8], sets: &[Vec<u8>]) -> Result<ScenePlayer, String> {
    let scene = parse_scene(&FormatClipEngine, scene).map_err(|e| e.code().to_string())?;
    let set_refs: Vec<&[u8]> = sets.iter().map(Vec::as_slice).collect();
    let clips = clip_bytes();
    let clip_refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
    ScenePlayer::load(&FormatClipEngine, scene, &set_refs, &clip_refs)
        .map_err(|e| e.code().to_string())
}

fn run(scene: &[u8], sets: &[Vec<u8>], script: &str) -> Result<Vec<SceneFrame>, String> {
    let mut player = load(scene, sets)?;
    let parsed = parse_scene_script(script, player.scene()).map_err(|e| e.code().to_string())?;
    run_scene_script(&mut player, &parsed).map_err(|e| e.code().to_string())
}

fn bytes_of(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("serialises")
}

fn run_value(scene: &Value, script: &str) -> Result<Vec<SceneFrame>, String> {
    run(&bytes_of(scene), &[base_set(), alt_set()], script)
}

fn refusal_code(scene: &Value) -> String {
    match run_value(scene, &duet_script()) {
        Ok(_) => "ACCEPTED".to_string(),
        Err(code) => code,
    }
}

fn duet_frames() -> Vec<SceneFrame> {
    run(
        &read(SCENE_DIR, "strobe-duet.scene.json"),
        &[base_set(), alt_set()],
        &duet_script(),
    )
    .expect("duet runs")
}

fn changed_frames(a: &[SceneFrame], b: &[SceneFrame]) -> usize {
    let la = scene_trace_lines(a);
    let lb = scene_trace_lines(b);
    assert_eq!(la.len(), lb.len());
    la.iter().zip(&lb).filter(|(x, y)| x != y).count()
}

fn without_cues(names: &[&str]) -> Value {
    let mut scene = duet_source();
    let cues = scene["cues"].as_array_mut().expect("cues");
    cues.retain(|c| !names.contains(&c["name"].as_str().expect("name")));
    scene
}

// ------------------------------------------------------------------
// Validation.
// ------------------------------------------------------------------

#[test]
fn v1_duet_twin_run_matches_golden_trace() {
    let first = duet_frames();
    let second = duet_frames();
    assert_eq!(scene_trace_digest(&first), scene_trace_digest(&second));
    let golden: Vec<String> = text(SCENE_DIR, "strobe-duet.trace.txt")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(golden.len(), 168);
    assert_eq!(scene_trace_lines(&first), golden);
}

#[test]
fn v2_solo_scene_reproduces_state_layer_trace_exactly() {
    let solo = run(
        &read(SCENE_DIR, "strobe-solo.scene.json"),
        &[base_set()],
        &duet_script(),
    )
    .expect("solo runs");
    let set = parse_state_set(&FormatClipEngine, &base_set()).expect("set parses");
    let clips = clip_bytes();
    let clip_refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
    let state_script = parse_script(&text(STATE_DIR, "strobe-consent-flow.trace.txt"), &set)
        .expect("state script parses");
    let mut player = StatePlayer::load(&FormatClipEngine, set, &clip_refs).expect("player loads");
    let lone = trace_lines(&run_script(&mut player, &state_script).expect("lone run"));
    let scene: Vec<String> = solo
        .iter()
        .map(|f| character_trace_line(&f.characters[0]))
        .collect();
    assert_eq!(lone.len(), 168);
    let equal = lone.iter().zip(&scene).filter(|(a, b)| a == b).count();
    assert_eq!(equal, 168, "the scene layer must add zero drift");
}

#[test]
fn v3_cross_character_cues_change_the_scene() {
    let stripped = without_cues(&[
        "partner-greets-back",
        "partner-joins-session",
        "partner-leaves-session",
    ]);
    let without = run_value(&stripped, &duet_script()).expect("runs");
    let changed = changed_frames(&duet_frames(), &without);
    assert!(changed > 0, "removing the partner cues must change frames");
}

#[test]
fn v4_override_swap_changes_the_scene() {
    let stripped = without_cues(&["lead-override-on", "lead-override-off"]);
    let without = run_value(&stripped, &duet_script()).expect("runs");
    let changed = changed_frames(&duet_frames(), &without);
    assert!(changed > 0, "removing the override swap must change frames");
}

#[test]
fn v5_swap_round_trip_in_one_frame_equals_no_swap() {
    let mut scene = without_cues(&["lead-override-on", "lead-override-off"]);
    scene["cues"] = json!([]);
    let plain = run_value(&scene, &duet_script()).expect("runs");
    let script = duet_script()
        + "at 30 swap lead strobe-consent-flow-alt\nat 30 swap lead strobe-consent-flow\n";
    let round = run_value(&scene, &script).expect("runs");
    assert_eq!(scene_trace_digest(&plain), scene_trace_digest(&round));
}

#[test]
fn v6_swap_keeps_clock_and_reports_active_set() {
    let frames = duet_frames();
    for (index, frame) in frames.iter().enumerate() {
        assert_eq!(frame.frame, index as u64);
        assert_eq!(frame.characters[0].sample.frame, index as u64);
    }
    assert_eq!(frames[59].characters[0].state_set, "strobe-consent-flow");
    assert_eq!(
        frames[60].characters[0].state_set,
        "strobe-consent-flow-alt"
    );
    assert_eq!(
        frames[149].characters[0].state_set,
        "strobe-consent-flow-alt"
    );
    assert_eq!(frames[150].characters[0].state_set, "strobe-consent-flow");
    // The swap changes clips, never the state timeline.
    let lead_states = |f: &SceneFrame| f.characters[0].sample.layers.clone();
    let stripped = without_cues(&["lead-override-on", "lead-override-off"]);
    let without = run_value(&stripped, &duet_script()).expect("runs");
    for frame in 60..150 {
        assert_eq!(lead_states(&frames[frame]), lead_states(&without[frame]));
    }
}

#[test]
fn v7_cues_fire_once_per_rising_edge() {
    let frames = duet_frames();
    let count = |name: &str| {
        frames
            .iter()
            .filter(|f| f.cues_fired.iter().any(|c| c == name))
            .count()
    };
    assert_eq!(count("partner-joins-session"), 1);
    assert_eq!(count("partner-leaves-session"), 1);
    assert_eq!(count("lead-override-on"), 1);
}

#[test]
fn v8_in_state_reads_the_previous_frame() {
    let frames = duet_frames();
    let lead_greet = |f: &SceneFrame| {
        f.characters[0].sample.layers[0]
            .states
            .iter()
            .any(|(s, _)| s == "greet")
    };
    assert!(!lead_greet(&frames[9]));
    assert!(lead_greet(&frames[10]));
    assert!(frames[10].cues_fired.is_empty());
    assert_eq!(
        frames[11].cues_fired,
        vec!["partner-greets-back".to_string()]
    );
}

#[test]
fn v9_freeze_round_trips_and_validates() {
    let frozen = freeze_scene_document(&FormatClipEngine, &duet_source(), "test", "tier2-1e-6")
        .expect("freezes");
    let scene = parse_scene(&FormatClipEngine, &bytes_of(&frozen)).expect("frozen parses");
    let committed = parse_scene(
        &FormatClipEngine,
        &read(SCENE_DIR, "strobe-duet.scene.json"),
    )
    .expect("parses");
    assert_eq!(scene.freeze_sha256, committed.freeze_sha256);
    assert_eq!(scene.characters.len(), 2);
    assert_eq!(scene.cues.len(), 5);
}

#[test]
fn v10_bindings_share_one_parameter_space() {
    let frames = duet_frames();
    for frame in [0usize, 59, 60, 100, 149, 150, 167] {
        let lead = frames[frame].characters[0].sample.layers[1].weight;
        let partner = frames[frame].characters[1].sample.layers[1].weight;
        assert_eq!(lead, partner, "frame {frame}");
    }
    assert_eq!(frames[60].characters[1].sample.layers[1].weight, 0.8);
}

#[test]
fn v11_all_condition_needs_every_term() {
    let frames = duet_frames();
    let fired: Vec<u64> = frames
        .iter()
        .filter(|f| f.cues_fired.iter().any(|c| c == "partner-leaves-session"))
        .map(|f| f.frame)
        .collect();
    assert_eq!(fired, vec![141]);
    // Lead was idle long before; the partner's session gates it.
    let lead_idle_earlier = frames[50].characters[0].sample.layers[0]
        .states
        .iter()
        .any(|(s, _)| s == "idle");
    assert!(lead_idle_earlier);
}

// ------------------------------------------------------------------
// Adversarial.
// ------------------------------------------------------------------

#[test]
fn a1_wrong_format_stamp_refuses() {
    let mut scene = duet_source();
    scene["format"] = json!("torogao-motion-state/1");
    assert_eq!(refusal_code(&scene), "TG-SCENE-FORMAT");
}

#[test]
fn a2_unknown_key_refuses() {
    let mut scene = duet_source();
    scene["clock"] = json!(1);
    assert_eq!(refusal_code(&scene), "TG-SCENE-UNKNOWN-KEY");
}

#[test]
fn a3_duplicate_character_refuses() {
    let mut scene = duet_source();
    let first = scene["characters"][0].clone();
    scene["characters"]
        .as_array_mut()
        .expect("array")
        .push(first);
    assert_eq!(refusal_code(&scene), "TG-SCENE-DUPLICATE");
}

#[test]
fn a4_cue_naming_unknown_character_refuses() {
    let mut scene = duet_source();
    scene["cues"][0]["do"][0]["trigger"]["character"] = json!("ghost");
    assert_eq!(refusal_code(&scene), "TG-SCENE-UNKNOWN-CHARACTER");
}

#[test]
fn a5_swap_to_unlisted_set_refuses() {
    let mut scene = duet_source();
    scene["cues"][3]["do"][0]["swap"]["character"] = json!("partner");
    assert_eq!(refusal_code(&scene), "TG-SCENE-SWAP-TARGET");
}

#[test]
fn a6_tampered_freeze_hash_refuses() {
    let mut frozen = json_of(SCENE_DIR, "strobe-duet.scene.json");
    frozen["name"] = json!("strobe-duet-edited");
    assert_eq!(refusal_code(&frozen), "TG-SCENE-FREEZE-HASH");
}

#[test]
fn a7_binding_type_mismatch_refuses_at_load() {
    let mut scene = duet_source();
    scene["characters"][1]["bind"][0]["param"] = json!("wave");
    assert_eq!(refusal_code(&scene), "TG-SCENE-BIND-TYPE");
}

#[test]
fn a8_cue_setting_a_bound_parameter_refuses() {
    let mut scene = duet_source();
    scene["cues"][0]["do"] =
        json!([{"set": {"character": "partner", "param": "look_weight", "value": 1.0}}]);
    assert_eq!(refusal_code(&scene), "TG-SCENE-BOUND-PARAM");
}

/// An override set that flips the idle state's looping flag.
fn incompatible_alt() -> (Vec<u8>, String) {
    let mut source = json_of(SCENE_DIR, "strobe-consent-flow-alt.source.json");
    source["layers"][0]["states"][0]["loop"] = json!(false);
    let frozen =
        freeze_state_document(&FormatClipEngine, &source, "test", "tier2-1e-6").expect("freezes");
    let hash = frozen["freeze"]["sha256"]
        .as_str()
        .expect("hash")
        .to_string();
    (bytes_of(&frozen), hash)
}

#[test]
fn a9_incompatible_override_set_refuses_at_load() {
    let (bytes, hash) = incompatible_alt();
    let mut scene = duet_source();
    scene["characters"][0]["state_sets"][1]["sha256"] = json!(hash);
    let result = run(&bytes_of(&scene), &[base_set(), bytes], &duet_script());
    assert_eq!(result.err().as_deref(), Some("TG-STATE-SWAP-TOPOLOGY"));
}

#[test]
fn a10_refused_swap_leaves_player_unchanged() {
    let clips = clip_bytes();
    let clip_refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
    let set = parse_state_set(&FormatClipEngine, &base_set()).expect("parses");
    let mut player = StatePlayer::load(&FormatClipEngine, set, &clip_refs).expect("loads");
    for _ in 0..20 {
        player.step();
    }
    let (bytes, _) = incompatible_alt();
    let bad = StatePlayer::load(
        &FormatClipEngine,
        parse_state_set(&FormatClipEngine, &bytes).expect("parses"),
        &clip_refs,
    )
    .expect("bad set loads alone");
    let mut control = player.clone();
    let error = player.swap_set(bad).expect_err("swap refuses");
    assert_eq!(error.code(), "TG-STATE-SWAP-TOPOLOGY");
    for _ in 0..30 {
        assert_eq!(player.step(), control.step());
    }
}

#[test]
fn a11_state_set_hash_mismatch_refuses() {
    let mut scene = duet_source();
    scene["characters"][1]["state_sets"][0]["sha256"] = json!("0".repeat(64));
    assert_eq!(refusal_code(&scene), "TG-SCENE-SET-HASH");
}

#[test]
fn a12_missing_state_set_refuses() {
    let result = run(
        &read(SCENE_DIR, "strobe-duet.scene.json"),
        &[base_set()],
        &duet_script(),
    );
    assert_eq!(result.err().as_deref(), Some("TG-SCENE-SET-MISSING"));
}

#[test]
fn a13_rate_mismatch_refuses() {
    let mut scene = duet_source();
    scene["rate"] = json!({"num": 30, "den": 1});
    assert_eq!(refusal_code(&scene), "TG-SCENE-RATE-MISMATCH");
}

#[test]
fn a14_unknown_in_state_refuses() {
    let mut scene = duet_source();
    scene["cues"][0]["when"]["in_state"]["state"] = json!("dance");
    assert_eq!(refusal_code(&scene), "TG-SCENE-UNKNOWN-STATE");
}

#[test]
fn a15_bad_scripts_refuse() {
    let scene = duet_source();
    let late = duet_script() + "at 168 trigger wave\n";
    let set_on_trigger = duet_script().replace("trigger begin", "set begin 1");
    let swap_unlisted = duet_script() + "at 5 swap partner strobe-consent-flow-alt\n";
    for script in [late, set_on_trigger, swap_unlisted] {
        assert_eq!(
            run_value(&scene, &script).err().as_deref(),
            Some("TG-SCENE-SCRIPT")
        );
    }
}

#[test]
fn a16_bounds_refuse() {
    let mut scene = duet_source();
    let term = json!({"float": "look", "op": ">", "value": 0.1});
    scene["cues"][0]["when"] = json!({"all": vec![term; 9]});
    assert_eq!(refusal_code(&scene), "TG-SCENE-COUNT");
    let mut scene = duet_source();
    scene["parameters"][0]["default"] = json!("NaN");
    assert_eq!(refusal_code(&scene), "TG-SCENE-VALUE");
    let mut scene = duet_source();
    scene["characters"] = json!([]);
    assert_eq!(refusal_code(&scene), "TG-SCENE-COUNT");
}

#[test]
fn a17_select_that_cannot_hold_in_every_set_refuses() {
    let mut scene = duet_source();
    scene["cues"][0]["do"] = json!([{"select": {
        "character": "lead", "layer": "base", "state": "greet", "clip": "strobe-idle"}}]);
    assert_eq!(refusal_code(&scene), "TG-SCENE-SELECT");
}
