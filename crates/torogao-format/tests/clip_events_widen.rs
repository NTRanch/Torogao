//! Widening trials and planted controls for the
//! motion-clip/2 event vocabulary (Owner ruling, Matt,
//! 2026-12-07, decision walk item 13): the closed 8-name
//! combat-fixture vocabulary opened to the corpus free-name
//! roster (character-standards study, MOTION S-M3 — 4,654
//! events over 1,561 clips, names like `PlaySFX`,
//! `PlayActorFX`, `CombatCollisionDetection`).
//!
//! Validation half: a staged-scene clip carrying free names
//! from the roster validates, freezes twin-run
//! byte-identically, and plays — the evaluator resolves the
//! free names at their frames, and the census surface
//! (`free_event_names`) reports exactly the free names it
//! carries. The closed set's validation is unchanged.
//! Adversarial half: malformed names (empty, over-length,
//! illegal characters) refuse by name, and the well-known
//! subset's payload law still refuses its violations.
//!
//! Trial data is synthetic, shaped from the standards
//! study's published roster only. No corpus content ships.

use serde_json::{Value, json};
use torogao_format::free_event_names;
use torogao_format::motion_clip::{
    MOTION_CLIP_FORMAT, canonical_bytes, freeze_document, validate_document,
};
use torogao_format::motion_clip_eval::parse_clip2;

const COMPILER: &str = "torogao-format widen trials (2026-12-07)";
const BAND: &str = "tier2-1e-6";

/// The staged-scene trial clip: one 60-frame (1.0 s at
/// 60 fps, the legacy segment population's shape) clip whose
/// event lane is named freely from the corpus roster, with
/// one well-known name (`flash`) among them.
fn staged_scene_clip() -> Value {
    json!({
        "format": MOTION_CLIP_FORMAT,
        "name": "trial-staged-scene",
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
            {"frame": 0, "name": "PlaySFX", "payload": "stage_bell"},
            {"frame": 12, "name": "CombatCollisionDetection"},
            {"frame": 12, "name": "flash"},
            {"frame": 30, "name": "PlayActorFX", "payload": "spark_burst"},
            {"frame": 45, "name": "SetCrossfadeMode"},
            {"frame": 54, "name": "LoopedSFX"},
            {"frame": 60, "name": "PlaySound"}
        ],
        "op_log": [{"seq": 0, "actor": "agent", "session": "widen-trials", "op": "author"}]
    })
}

/// A clip carrying exactly one event of the given name, for
/// the name-discipline plantings.
fn clip_with_event_name(name: &str) -> Value {
    json!({
        "format": MOTION_CLIP_FORMAT,
        "name": "trial-one-event",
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
        "events": [{"frame": 12, "name": name}],
        "op_log": [{"seq": 0, "actor": "agent", "session": "widen-trials", "op": "author"}]
    })
}

// ------------------------------------------------------------
// Validation half.

#[test]
fn free_named_clip_validates_and_freezes() {
    let report = validate_document(&staged_scene_clip()).expect("staged-scene clip validates");
    assert_eq!(report.events, 7);
    let frozen = freeze_document(&staged_scene_clip(), COMPILER, BAND).expect("clip freezes");
    let report = validate_document(&frozen).expect("frozen clip validates");
    assert_eq!(report.events, 7);
    assert!(report.freeze_sha256.is_some());
}

#[test]
fn free_named_clip_twin_freeze_is_byte_identical() {
    let frozen = freeze_document(&staged_scene_clip(), COMPILER, BAND).expect("freezes");
    let text = canonical_bytes(&frozen);
    let reparsed: Value = serde_json::from_str(&text).expect("canonical text parses");
    // Twin-run: freeze twice, parse once, every byte equal —
    // free names ride the canonical form like any other data.
    let frozen_again =
        freeze_document(&staged_scene_clip(), COMPILER, BAND).expect("freezes again");
    assert_eq!(canonical_bytes(&frozen_again), text);
    assert_eq!(canonical_bytes(&reparsed), text);
}

#[test]
fn free_named_clip_plays_its_events_by_name() {
    let frozen = freeze_document(&staged_scene_clip(), COMPILER, BAND).expect("freezes");
    let text = canonical_bytes(&frozen);
    let clip = parse_clip2(text.as_bytes()).expect("frozen clip parses for play");
    assert_eq!(clip.events.len(), 7);
    // The evaluator resolves free names at their frames, in
    // document order, payloads intact: names are opaque to
    // the player, which is the widening's premise.
    let at_zero = clip.events_at(0.0);
    assert_eq!(at_zero.len(), 1);
    assert_eq!(at_zero[0].name, "PlaySFX");
    assert_eq!(at_zero[0].payload.as_deref(), Some("stage_bell"));
    let at_twelve: Vec<&str> = clip
        .events_at(12.0)
        .iter()
        .map(|event| event.name.as_str())
        .collect();
    assert_eq!(at_twelve, vec!["CombatCollisionDetection", "flash"]);
    assert!(clip.events_at(13.0).is_empty());
    // The census surface: exactly the free names, in
    // first-appearance order; `flash` is well-known and
    // does not appear.
    assert_eq!(
        free_event_names(&clip.events),
        vec![
            "PlaySFX",
            "CombatCollisionDetection",
            "PlayActorFX",
            "SetCrossfadeMode",
            "LoopedSFX",
            "PlaySound"
        ]
    );
}

#[test]
fn closed_set_validation_is_unchanged() {
    // The T2 trial shape: the well-known subset alone,
    // validating exactly as it did before the widening.
    let mut doc = staged_scene_clip();
    doc["name"] = json!("trial-closed-set");
    doc["events"] = json!([
        {"frame": 0, "name": "hit_detect_on"},
        {"frame": 12, "name": "hitbox_preset_swap", "payload": "trial_wide"},
        {"frame": 12, "name": "flash"},
        {"frame": 30, "name": "projectile_fire", "payload": "trial_bolt"},
        {"frame": 45, "name": "interrupt_check"},
        {"frame": 54, "name": "invincibility_on"},
        {"frame": 60, "name": "invincibility_off"}
    ]);
    let report = validate_document(&doc).expect("closed-set clip validates as before");
    assert_eq!(report.events, 7);
}

// ------------------------------------------------------------
// Adversarial half.

#[test]
fn malformed_names_refuse_by_name() {
    let over_long = "a".repeat(129);
    for name in ["", over_long.as_str(), "9lives", "Play SFX", "Play-SFX"] {
        let error =
            validate_document(&clip_with_event_name(name)).expect_err("a malformed name refuses");
        assert_eq!(error.code(), "TG-CLIP-EVENT-NAME", "name {name:?}");
    }
    // The evaluator refuses the same malformed document with
    // the same code — the discipline binds both surfaces.
    let text = canonical_bytes(&clip_with_event_name("Play SFX"));
    let error = parse_clip2(text.as_bytes()).expect_err("evaluator refuses a malformed name");
    assert_eq!(error.code(), "TG-CLIP-EVENT-NAME");
}

#[test]
fn well_known_payload_law_still_refuses() {
    // A well-known name that requires its payload still
    // refuses without it, and one that carries none still
    // refuses with it: the widening changed which names are
    // legal, not the subset's stated law.
    let mut doc = clip_with_event_name("hitbox_preset_swap");
    let error = validate_document(&doc).expect_err("a swap needs its preset name");
    assert_eq!(error.code(), "TG-CLIP-EVENT-PAYLOAD");
    doc["events"] = json!([{"frame": 12, "name": "flash", "payload": "stray"}]);
    let error = validate_document(&doc).expect_err("flash carries no payload");
    assert_eq!(error.code(), "TG-CLIP-EVENT-PAYLOAD");
}
