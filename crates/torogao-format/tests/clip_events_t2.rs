//! T2 trials and planted controls for the motion-clip/2
//! named event track (GAP-02, adopted from the lane B5
//! proposal) and its companion shapes (GAP-03..06).
//!
//! Trial data is synthetic, derived from the standards
//! study's published shapes only (MOTION S-M1/M3: a
//! five-segment chain — Intro/Loop/Transition/Finisher/Outro —
//! synchronised by named clip events; the estate pin trial's
//! measured 0.0175 mm drift against a 2 mm gate, MOTION
//! S-M4). Event names are the adopted lane's closed
//! vocabulary. No corpus content ships in these fixtures.
//!
//! Half the tests are validation (the trial shapes pass,
//! round-trips are byte-identical), half are adversarial
//! planted controls (each refusal is a named, typed code).

use serde_json::{Value, json};
use torogao_format::clip_companions::{
    LIPSYNC_BINDING_FORMAT, PIN_DECLARATION_FORMAT, SECONDARY_MOTION_FORMAT,
    SEGMENT_MANIFEST_FORMAT, canonical_bytes as companion_canonical_bytes,
    check_manifest_against_clip, resolve_lipsync_lines, validate_lipsync_binding_document,
    validate_pin_declaration_document, validate_secondary_sidecar_document,
    validate_segment_manifest_document,
};
use torogao_format::motion_clip::{
    MOTION_CLIP_FORMAT, canonical_bytes, freeze_document, validate_document,
};

const COMPILER: &str = "torogao-format t2 trials (2026-12-07)";
const BAND: &str = "tier2-1e-6";

/// The trial clip: one 60-frame (1.0 s at 60 fps, the legacy
/// segment population's shape) clip carrying the sync events
/// the trial segment chain synchronises on.
fn trial_clip() -> Value {
    json!({
        "format": MOTION_CLIP_FORMAT,
        "name": "trial-segment-chain",
        "rig": "a".repeat(64),
        "rate": {"num": 60, "den": 1},
        "range": {"start": 0, "end": 60},
        "loop": null,
        "channels": [{
            "target": {"kind": "joint", "name": "Hips", "property": "translation"},
            "keys": [
                {"frame": 0, "value": [0.0, 1.0, 0.0], "interp": "step"},
                {"frame": 60, "value": [0.0, 1.0, 0.0], "interp": "step"}
            ]
        }],
        "events": [
            {"frame": 0, "name": "hit_detect_on"},
            {"frame": 12, "name": "hitbox_preset_swap", "payload": "trial_wide"},
            {"frame": 12, "name": "flash"},
            {"frame": 30, "name": "projectile_fire", "payload": "trial_bolt"},
            {"frame": 45, "name": "interrupt_check"},
            {"frame": 54, "name": "invincibility_on"},
            {"frame": 60, "name": "invincibility_off"}
        ],
        "op_log": [{"seq": 0, "actor": "agent", "session": "t2-trials", "op": "author"}]
    })
}

/// The trial segment manifest over the chain, with one JumpTo
/// (Loop skips ahead to Finisher) and one state carrier.
fn trial_manifest() -> Value {
    json!({
        "format": SEGMENT_MANIFEST_FORMAT,
        "name": "trial-chain-manifest",
        "clip": "trial-segment-chain",
        "entry": "Intro",
        "segments": [
            {"name": "Intro", "clip": "trial-segment-chain", "loop_mode": "once",
             "sync_events": ["hit_detect_on"]},
            {"name": "Loop", "clip": "trial-segment-chain", "loop_mode": "loop",
             "sync_events": ["hitbox_preset_swap", "flash"], "jump_to": "Finisher"},
            {"name": "Transition", "clip": "trial-segment-chain", "loop_mode": "once"},
            {"name": "Finisher", "clip": "trial-segment-chain", "loop_mode": "once",
             "sync_events": ["interrupt_check"]},
            {"name": "Outro", "clip": "trial-segment-chain", "loop_mode": "once",
             "sync_events": ["invincibility_off"]},
            {"name": "PoseState", "clip": "trial-segment-chain", "loop_mode": "once",
             "state_carrier": true}
        ]
    })
}

fn trial_pin_record() -> Value {
    json!({
        "format": PIN_DECLARATION_FORMAT,
        "name": "trial-pins",
        "drift_gate_mm": 2.0,
        "anchors": [{
            "name": "hand-pin", "chain": "arm_r", "host_bone": "Spine2",
            "bind_error_mm": 0.0, "drift_mm": 0.0175
        }]
    })
}

fn trial_sidecar() -> Value {
    json!({
        "format": SECONDARY_MOTION_FORMAT,
        "name": "trial-secondary",
        "solver": "spring_bone",
        "sim_claimed": true,
        "components": [{
            "name": "hair-chain", "kind": "spring", "root_bone": "Head",
            "bone_chain": ["HairA", "HairB", "HairC"],
            "attribute_classes": ["move", "fixed"],
            "connection_distances_mm": [42.0, 39.5]
        }],
        "colliders": [
            {"name": "head-sphere", "shape": "sphere", "bone": "Head", "radius_mm": 95.0},
            {"name": "neck-capsule", "shape": "capsule", "bone": "Neck", "radius_mm": 40.0}
        ]
    })
}

fn trial_binding() -> Value {
    json!({
        "format": LIPSYNC_BINDING_FORMAT,
        "name": "trial-lipsync",
        "lines": [
            {"line_id": "line_001", "asset_class": "baked_per_line",
             "asset_id": "trial-line-001.facestate-lipsync", "sync_event": "flash"},
            {"line_id": "line_002", "asset_class": "baked_per_line",
             "asset_id": "trial-line-002.facestate-lipsync", "sync_event": "projectile_fire"},
            {"line_id": "line_003", "asset_class": "baked_per_line",
             "asset_id": "trial-line-003.facestate-lipsync", "sync_event": "interrupt_check"}
        ]
    })
}

// ------------------------------------------------------------
// Validation half.

#[test]
fn trial_a_event_track_validates_and_freezes() {
    let report = validate_document(&trial_clip()).expect("trial clip validates");
    assert_eq!(report.events, 7);
    let frozen = freeze_document(&trial_clip(), COMPILER, BAND).expect("trial clip freezes");
    let report = validate_document(&frozen).expect("frozen trial clip validates");
    assert_eq!(report.events, 7);
    assert!(report.freeze_sha256.is_some());
}

#[test]
fn trial_a_freeze_parse_round_trip_is_byte_identical() {
    let frozen = freeze_document(&trial_clip(), COMPILER, BAND).expect("freezes");
    let text = canonical_bytes(&frozen);
    let reparsed: Value = serde_json::from_str(&text).expect("canonical text parses");
    // Twin-run: freeze twice, parse once, every byte equal.
    let frozen_again = freeze_document(&trial_clip(), COMPILER, BAND).expect("freezes again");
    assert_eq!(canonical_bytes(&frozen_again), text);
    assert_eq!(canonical_bytes(&reparsed), text);
}

#[test]
fn trial_a_clip_without_events_is_the_pre_event_form() {
    // Non-regression: removing the optional section yields a
    // document whose canonical form carries no trace of it.
    let mut bare = trial_clip();
    bare.as_object_mut().expect("object").remove("events");
    let report = validate_document(&bare).expect("bare clip validates");
    assert_eq!(report.events, 0);
    assert!(!canonical_bytes(&bare).contains("events"));
    let frozen = freeze_document(&bare, COMPILER, BAND).expect("bare clip freezes");
    validate_document(&frozen).expect("frozen bare clip validates");
}

#[test]
fn trial_b_segment_manifest_validates_the_chain() {
    let report = validate_segment_manifest_document(&trial_manifest()).expect("manifest validates");
    assert_eq!(
        report.segments,
        vec![
            "Intro",
            "Loop",
            "Transition",
            "Finisher",
            "Outro",
            "PoseState"
        ]
    );
    assert_eq!(report.jumps, 1);
    assert_eq!(report.state_carriers, 1);
    // The manifest's sync events resolve against the clip.
    check_manifest_against_clip(&trial_manifest(), &trial_clip()).expect("manifest links to clip");
    // Canonical round-trip is byte-identical.
    let text = companion_canonical_bytes(&trial_manifest());
    let reparsed: Value = serde_json::from_str(&text).expect("parses");
    assert_eq!(companion_canonical_bytes(&reparsed), text);
}

#[test]
fn trial_pin_record_validates_at_the_measured_drift() {
    let report = validate_pin_declaration_document(&trial_pin_record()).expect("pins validate");
    assert_eq!(report.anchors, vec!["hand-pin"]);
    assert_eq!(report.max_drift_mm, 0.0175);
    assert_eq!(report.waived, 0);
}

#[test]
fn trial_pin_record_over_gate_with_a_named_waiver_validates() {
    let mut doc = trial_pin_record();
    doc["anchors"][0]["drift_mm"] = json!(612.94);
    doc["anchors"][0]["waiver"] = json!("planted-control-waiver: accepted for the trial only");
    let report = validate_pin_declaration_document(&doc).expect("waived record validates");
    assert_eq!(report.waived, 1);
}

#[test]
fn trial_sidecar_validates_its_census() {
    let report = validate_secondary_sidecar_document(&trial_sidecar()).expect("sidecar validates");
    assert_eq!(report.components, 1);
    assert_eq!(report.colliders, 2);
    assert_eq!(report.bones, 3);
}

#[test]
fn trial_c_lipsync_binding_indexes_three_lines_by_id() {
    let report = validate_lipsync_binding_document(&trial_binding()).expect("binding validates");
    assert_eq!(report.lines, vec!["line_001", "line_002", "line_003"]);
    let resolved = resolve_lipsync_lines(&trial_binding(), &trial_clip()).expect("lines resolve");
    assert_eq!(
        resolved,
        vec![
            ("line_001".to_string(), "flash".to_string()),
            ("line_002".to_string(), "projectile_fire".to_string()),
            ("line_003".to_string(), "interrupt_check".to_string()),
        ]
    );
}

// ------------------------------------------------------------
// Adversarial half: planted controls.

#[test]
fn control_event_at_a_negative_frame_is_refused() {
    let mut doc = trial_clip();
    doc["events"][0]["frame"] = json!(-1);
    let error = validate_document(&doc).expect_err("negative frame must refuse");
    assert_eq!(error.code(), "TG-CLIP-EVENT-RANGE");
}

#[test]
fn control_duplicate_frame_name_pair_is_refused() {
    let mut doc = trial_clip();
    // A second `flash` at frame 12: the adopted lane's stated
    // duplicate rule refuses the pair.
    doc["events"][3] = json!({"frame": 12, "name": "flash"});
    let error = validate_document(&doc).expect_err("duplicate pair must refuse");
    assert_eq!(error.code(), "TG-CLIP-EVENT-DUPLICATE");
}

#[test]
fn control_manifest_jump_to_a_missing_segment_is_refused_by_name() {
    let mut doc = trial_manifest();
    doc["segments"][1]["jump_to"] = json!("Epilogue");
    let error = validate_segment_manifest_document(&doc).expect_err("jump must refuse");
    assert_eq!(error.code(), "TG-SEGMAN-JUMP-TARGET");
    assert!(
        error.message().contains("Epilogue"),
        "refusal names the target: {error}"
    );
}

#[test]
fn control_manifest_loop_mode_outside_the_vocabulary_is_refused() {
    let mut doc = trial_manifest();
    doc["segments"][1]["loop_mode"] = json!("bounce_forever");
    let error = validate_segment_manifest_document(&doc).expect_err("loop mode must refuse");
    assert_eq!(error.code(), "TG-SEGMAN-LOOP-MODE");
}

#[test]
fn control_manifest_sync_event_the_clip_lacks_is_refused_by_name() {
    let mut doc = trial_manifest();
    doc["segments"][0]["sync_events"] = json!(["hit_detect_off"]);
    let error = check_manifest_against_clip(&doc, &trial_clip()).expect_err("sync must refuse");
    assert_eq!(error.code(), "TG-SEGMAN-SYNC-EVENT");
    assert!(error.message().contains("hit_detect_off"));
}

#[test]
fn control_pin_drift_over_gate_without_a_waiver_is_refused() {
    let mut doc = trial_pin_record();
    doc["anchors"][0]["drift_mm"] = json!(612.94);
    let error = validate_pin_declaration_document(&doc).expect_err("drift must refuse");
    assert_eq!(error.code(), "TG-PIN-DRIFT-GATE");
    assert!(
        error.message().contains("hand-pin"),
        "refusal names the anchor: {error}"
    );
}

#[test]
fn control_sidecar_sim_claim_with_zero_components_is_refused_by_name() {
    let mut doc = trial_sidecar();
    doc["components"] = json!([]);
    let error = validate_secondary_sidecar_document(&doc).expect_err("sim claim must refuse");
    assert_eq!(error.code(), "TG-SECONDARY-EMPTY-SIM");
    assert!(error.message().contains("trial-secondary"));
}

#[test]
fn control_sidecar_sim_claim_with_zero_colliders_is_refused_by_name() {
    let mut doc = trial_sidecar();
    doc["colliders"] = json!([]);
    let error = validate_secondary_sidecar_document(&doc).expect_err("sim claim must refuse");
    assert_eq!(error.code(), "TG-SECONDARY-EMPTY-SIM");
    assert!(error.message().contains("trial-secondary"));
}

#[test]
fn control_sidecar_connection_count_mismatch_is_refused() {
    let mut doc = trial_sidecar();
    doc["components"][0]["connection_distances_mm"] = json!([42.0]);
    let error = validate_secondary_sidecar_document(&doc).expect_err("count must refuse");
    assert_eq!(error.code(), "TG-SECONDARY-CONNECTION-COUNT");
}

#[test]
fn control_lipsync_line_syncing_on_a_missing_event_is_refused_by_name() {
    let mut doc = trial_binding();
    // hit_detect_off is a legal event name the trial clip's
    // track does not declare.
    doc["lines"][1]["sync_event"] = json!("hit_detect_off");
    let error = resolve_lipsync_lines(&doc, &trial_clip()).expect_err("sync must refuse");
    assert_eq!(error.code(), "TG-LIPSYNC-SYNC-EVENT");
    assert!(
        error.message().contains("line_002"),
        "refusal names the line: {error}"
    );
    assert!(error.message().contains("hit_detect_off"));
}

#[test]
fn control_lipsync_duplicate_line_id_is_refused() {
    let mut doc = trial_binding();
    doc["lines"][2]["line_id"] = json!("line_001");
    let error = validate_lipsync_binding_document(&doc).expect_err("duplicate id must refuse");
    assert_eq!(error.code(), "TG-LIPSYNC-DUP-LINE");
}
