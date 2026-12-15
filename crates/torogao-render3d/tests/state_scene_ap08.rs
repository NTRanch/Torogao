//! AP-08 production-consumption battery for `torogao-motion-state/1`:
//! one production-class scene (the MoonDeep greeting exchange —
//! Wrenna and Solenne, admitted tranche-1 clips of record on the
//! shared canonical rig) sequenced through the state layer in the
//! render runtime. Half validation, half adversarial, per estate
//! test discipline. The scene documents live in
//! `tests/state-scene-ap08/` and carry no keeper claim.

use std::path::PathBuf;

use serde_json::Value;
use sha2::{Digest, Sha256};
use torogao_format::FormatClipEngine;
use torogao_format::motion_state::{
    StatePlayer, freeze_state_document, parse_script, parse_state_set, run_script, trace_digest,
    trace_lines, validate_state_set,
};

/// Freeze hash of the Wrenna state set (of record in the lane
/// record; reproduced by validation below).
const FREEZE_WRENNA: &str = "5924f970258805d164f5fa94eecd8aaa648abae3a62374e7f6f04b19a7e5fe43";
/// Freeze hash of the Solenne state set.
const FREEZE_SOLENNE: &str = "f0107c78357f1ddf633f8f19efa40c78192836aa517ea3eebdf87d828eee2dad";
/// The canonical MoonDeep rig the admitted clips target.
const RIG: &str = "eac603ddfa583dbc49bfae1279cf103b42db0770f96dcc33ba51c04fc2c66bfb";
/// Scene length in frames (both scripts declare it).
const SCENE_FRAMES: usize = 288;

fn scene_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/state-scene-ap08")
}

fn read(rel: &str) -> Vec<u8> {
    std::fs::read(scene_dir().join(rel)).expect("scene file present")
}

fn character_clips(character: &str) -> Vec<Vec<u8>> {
    let clips: Vec<String> = match character {
        "wrenna" => vec![
            "moondeep_wrenna_idle_breath.json",
            "moondeep_wrenna_blink_look.json",
            "moondeep_wrenna_mouth_patterns.json",
            "moondeep_wrenna_greeting_wave.json",
        ],
        "solenne" => vec![
            "moondeep_solenne_idle_breath.json",
            "moondeep_solenne_blink_look.json",
            "moondeep_solenne_mouth_patterns.json",
            "moondeep_solenne_vow_of_the_guard.json",
        ],
        _ => panic!("unknown character {character}"),
    }
    .into_iter()
    .map(str::to_string)
    .collect();
    clips
        .iter()
        .map(|name| read(&format!("clips/{name}")))
        .collect()
}

/// Evaluates one character's scripted run; returns its trace lines.
fn evaluate_character(character: &str, strip_selects: bool) -> Vec<String> {
    let set_bytes = read(&format!("{character}.state.json"));
    let set = parse_state_set(&FormatClipEngine, &set_bytes).expect("state set parses");
    let mut script_text =
        String::from_utf8(read(&format!("{character}.script.txt"))).expect("script is UTF-8");
    if strip_selects {
        script_text = script_text
            .lines()
            .filter(|line| {
                !line
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .any(|tok| tok == "select")
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    let script = parse_script(&script_text, &set).expect("script parses");
    assert_eq!(script.frames as usize, SCENE_FRAMES);
    let clips = character_clips(character);
    let clip_refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
    let mut player = StatePlayer::load(&FormatClipEngine, set, &clip_refs).expect("player loads");
    let samples = run_script(&mut player, &script).expect("script runs");
    assert_eq!(samples.len(), SCENE_FRAMES);
    trace_lines(&samples)
}

/// The whole-scene digest over both characters' per-frame lines.
fn scene_digest(strip_selects: bool) -> (String, Vec<String>) {
    let wrenna = evaluate_character("wrenna", strip_selects);
    let solenne = evaluate_character("solenne", strip_selects);
    let mut lines = Vec::with_capacity(SCENE_FRAMES);
    for frame in 0..SCENE_FRAMES {
        lines.push(format!(
            "scene f={frame} | wrenna {} | solenne {}",
            wrenna[frame], solenne[frame]
        ));
    }
    let digest = Sha256::digest(lines.join("\n").as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    (hex, lines)
}

// ---------------------------------------------------------------------
// Validation half
// ---------------------------------------------------------------------

#[test]
fn scene_sets_validate_with_expected_census() {
    for (character, freeze) in [("wrenna", FREEZE_WRENNA), ("solenne", FREEZE_SOLENNE)] {
        let bytes = read(&format!("{character}.state.json"));
        let report = validate_state_set(&FormatClipEngine, &bytes).expect("state set validates");
        assert_eq!(report.layers, 5, "{character} layer census");
        assert_eq!(report.states, 8, "{character} state census");
        assert_eq!(report.transitions, 6, "{character} transition census");
        assert_eq!(report.parameters, 8, "{character} parameter census");
        assert_eq!(report.clips, 4, "{character} clip census");
        assert_eq!(
            report.freeze_sha256.as_deref(),
            Some(freeze),
            "{character} freeze hash reproduces"
        );
        let set = parse_state_set(&FormatClipEngine, &bytes).expect("state set parses");
        assert_eq!(set.rig, RIG, "{character} rig pin");
    }
}

#[test]
fn twin_evaluation_is_byte_identical() {
    let (digest_a, lines_a) = scene_digest(false);
    let (digest_b, lines_b) = scene_digest(false);
    assert_eq!(digest_a, digest_b, "scene digests must match across runs");
    assert_eq!(lines_a, lines_b, "per-frame scene lines must be identical");
}

#[test]
fn per_character_trace_digests_are_stable() {
    // Each character's own trace digest is a pure function of its
    // frozen documents: recomputing through a fresh player must
    // reproduce it exactly (the G-2 twin law, per character).
    for character in ["wrenna", "solenne"] {
        let set_bytes = read(&format!("{character}.state.json"));
        let set = parse_state_set(&FormatClipEngine, &set_bytes).expect("state set parses");
        let script_text =
            String::from_utf8(read(&format!("{character}.script.txt"))).expect("script is UTF-8");
        let script = parse_script(&script_text, &set).expect("script parses");
        let clips = character_clips(character);
        let clip_refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
        let mut player =
            StatePlayer::load(&FormatClipEngine, set, &clip_refs).expect("player loads");
        let samples = run_script(&mut player, &script).expect("script runs");
        let first = trace_digest(&samples);
        let set = parse_state_set(&FormatClipEngine, &set_bytes).expect("state set re-parses");
        let mut player =
            StatePlayer::load(&FormatClipEngine, set, &clip_refs).expect("player reloads");
        let samples = run_script(&mut player, &script).expect("script re-runs");
        assert_eq!(first, trace_digest(&samples), "{character} trace digest");
    }
}

// ---------------------------------------------------------------------
// Adversarial half (incl. the override-removal positive control)
// ---------------------------------------------------------------------

#[test]
fn override_removal_measurably_changes_the_scene() {
    // Positive control (brief): the override set — the scripts'
    // motion-set `select` directives — demonstrably does
    // something. With selects stripped, the scene digest and at
    // least one per-frame line must differ.
    let (with, with_lines) = scene_digest(false);
    let (without, without_lines) = scene_digest(true);
    assert_ne!(with, without, "override removal must change the digest");
    let differing = with_lines
        .iter()
        .zip(without_lines.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        differing > 0,
        "override removal must change at least one frame (got {differing})"
    );
}

#[test]
fn float_frame_state_set_refused_by_name() {
    let mut doc: Value =
        serde_json::from_slice(&read("solenne.state.json")).expect("state doc is JSON");
    doc["layers"][0]["transitions"][0]["crossfade_frames"] = serde_json::json!(6.5);
    let bytes = serde_json::to_vec(&doc).expect("doc serialises");
    let error = validate_state_set(&FormatClipEngine, &bytes).expect_err("float frame must refuse");
    assert_eq!(error.code(), "TG-STATE-FLOAT-FRAME");
}

#[test]
fn clip_hash_mismatch_refused_by_name() {
    let mut doc: Value =
        serde_json::from_slice(&read("wrenna.state.json")).expect("state doc is JSON");
    doc.as_object_mut()
        .expect("doc is an object")
        .remove("freeze");
    doc["clips"][0]["sha256"] =
        serde_json::json!("0000000000000000000000000000000000000000000000000000000000000000");
    let frozen = freeze_state_document(&FormatClipEngine, &doc, "ap08 test tamper", "tier2-1e-6")
        .expect("tampered doc re-freezes");
    let set = parse_state_set(
        &FormatClipEngine,
        &serde_json::to_vec(&frozen).expect("doc serialises"),
    )
    .expect("tampered set parses");
    let clips = character_clips("wrenna");
    let clip_refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
    let error = StatePlayer::load(&FormatClipEngine, set, &clip_refs)
        .expect_err("hash mismatch must refuse");
    assert_eq!(error.code(), "TG-STATE-CLIP-HASH");
}

#[test]
fn float_frame_clip_refused_by_name() {
    let set =
        parse_state_set(&FormatClipEngine, &read("wrenna.state.json")).expect("state set parses");
    let mut clips = character_clips("wrenna");
    let mut clip_doc: Value = serde_json::from_slice(&clips[0]).expect("clip doc is JSON");
    clip_doc["channels"][0]["keys"][0]["frame"] = serde_json::json!(0.5);
    clips[0] = serde_json::to_vec(&clip_doc).expect("clip serialises");
    let clip_refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
    let error = StatePlayer::load(&FormatClipEngine, set, &clip_refs)
        .expect_err("float-frame clip must refuse");
    assert_eq!(error.code(), "TG-CLIP-FLOAT-FRAME");
}
