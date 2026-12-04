//! Gate tests for the gauge core. Half validation (the
//! contract behaving as specified), half adversarial (the
//! contract refusing what it must refuse, by name).

use expression_gauge_core::{Command, GaugeSession, Panel, Preset};

const PANEL_JSON: &str = r#"{
  "format": "torogao-expression-panel/1",
  "character": "synthetic",
  "source": "test fixture (no character data)",
  "channels": [
    {"name": "Fac_Eye_Close", "class": "morph", "min": 0.0, "max": 1.0, "neutral": 0.0, "default_smoothing": 0.0},
    {"name": "Fac_Eye_L_Open", "class": "morph", "min": 0.0, "max": 1.0, "neutral": 1.0, "default_smoothing": 0.0},
    {"name": "Fac_Mth_Smile", "class": "morph", "min": 0.0, "max": 1.0, "neutral": 0.0, "default_smoothing": 0.25},
    {"name": "mat.iris_pattern_natural", "class": "material", "min": 0.0, "max": 1.0, "neutral": 0.0, "default_smoothing": 0.0},
    {"name": "mat.iris_pattern_heart", "class": "material", "min": 0.0, "max": 1.0, "neutral": 0.0, "default_smoothing": 0.0},
    {"name": "mat.iris_pattern_spiral", "class": "material", "min": 0.0, "max": 1.0, "neutral": 0.0, "default_smoothing": 0.0},
    {"name": "mat.iris_emissive_hue", "class": "material", "min": 0.0, "max": 360.0, "neutral": 0.0, "default_smoothing": 0.0},
    {"name": "mat.flush", "class": "material", "min": 0.0, "max": 1.0, "neutral": 0.0, "default_smoothing": 0.0}
  ]
}"#;

fn panel() -> Panel {
    Panel::from_json(PANEL_JSON.as_bytes()).expect("fixture panel validates")
}

fn session() -> GaugeSession {
    GaugeSession::new(panel())
}

// -- validation ---------------------------------------------------

#[test]
fn panel_round_trips_through_json() {
    let p = panel();
    let bytes = p.to_json().expect("panel writes");
    let back = Panel::from_json(&bytes).expect("panel re-reads");
    assert_eq!(p, back);
    assert_eq!(p.channels.len(), 8);
}

#[test]
fn fresh_session_is_neutral_and_settled() {
    let s = session();
    assert!(s.settled());
    assert_eq!(s.target("Fac_Eye_L_Open").unwrap(), 1.0);
    assert_eq!(s.current("Fac_Eye_Close").unwrap(), 0.0);
    assert!(!s.can_undo());
    assert!(!s.can_redo());
}

#[test]
fn set_key_moves_target_and_current_follows_on_settle() {
    let mut s = session();
    let cmd = s.set_key("Fac_Eye_Close", 0.8).unwrap();
    assert_eq!(cmd.name(), "set-key");
    assert_eq!(s.target("Fac_Eye_Close").unwrap(), 0.8);
    // Smoothing 0: one tick snaps.
    assert!(s.tick());
    assert_eq!(s.current("Fac_Eye_Close").unwrap(), 0.8);
    assert!(s.settled());
}

#[test]
fn set_key_clamps_to_the_channel_range() {
    let mut s = session();
    s.set_key("Fac_Eye_Close", 1.7).unwrap();
    assert_eq!(s.target("Fac_Eye_Close").unwrap(), 1.0);
    s.set_key("Fac_Eye_Close", -0.25).unwrap();
    assert_eq!(s.target("Fac_Eye_Close").unwrap(), 0.0);
    s.set_key("mat.iris_emissive_hue", 400.0).unwrap();
    assert_eq!(s.target("mat.iris_emissive_hue").unwrap(), 360.0);
}

#[test]
fn smoothing_approach_is_the_documented_geometric_step() {
    let mut s = session();
    // Fac_Mth_Smile carries default smoothing 0.25.
    assert_eq!(s.smoothing_of("Fac_Mth_Smile").unwrap(), 0.25);
    s.set_key("Fac_Mth_Smile", 1.0).unwrap();
    let mut expected = 0.0f32;
    for _ in 0..5 {
        s.tick();
        expected += (1.0 - expected) * (1.0 - 0.25);
        assert_eq!(s.current("Fac_Mth_Smile").unwrap(), expected);
    }
    s.settle().unwrap();
    assert_eq!(s.current("Fac_Mth_Smile").unwrap(), 1.0);
}

#[test]
fn preset_round_trips_and_applies_as_one_command() {
    let panel = panel();
    let preset = Preset::from_json(
        br#"{"format": "torogao-expression-preset/1", "name": "grin", "character": "synthetic",
             "values": [["Fac_Mth_Smile", 0.9], ["Fac_Eye_Close", 0.2]]}"#,
        &panel,
    )
    .unwrap();
    let bytes = preset.to_json().unwrap();
    let back = Preset::from_json(&bytes, &panel).unwrap();
    assert_eq!(preset, back);

    let mut s = GaugeSession::new(panel);
    s.set_key("Fac_Eye_Close", 0.5).unwrap();
    let depth = s.stack_view().len();
    s.apply_preset(&preset).unwrap();
    assert_eq!(s.stack_view().len(), depth + 1, "preset is one stack entry");
    assert_eq!(s.target("Fac_Mth_Smile").unwrap(), 0.9);
    assert_eq!(s.target("Fac_Eye_Close").unwrap(), 0.2);
    // One undo step restores both keys.
    s.undo().unwrap();
    assert_eq!(s.target("Fac_Mth_Smile").unwrap(), 0.0);
    assert_eq!(s.target("Fac_Eye_Close").unwrap(), 0.5);
    s.redo().unwrap();
    assert_eq!(s.target("Fac_Mth_Smile").unwrap(), 0.9);
}

#[test]
fn capture_preset_records_only_non_neutral_targets() {
    let mut s = session();
    s.set_key("Fac_Eye_Close", 0.3).unwrap();
    s.set_key("Fac_Eye_L_Open", 1.0).unwrap(); // already neutral: not captured
    let preset = s.capture_preset("blink-ish");
    assert_eq!(preset.values, vec![("Fac_Eye_Close".to_string(), 0.3)]);
}

#[test]
fn undo_redo_round_trip_every_command_class() {
    let mut s = session();
    s.set_key("Fac_Eye_Close", 0.7).unwrap();
    s.set_smoothing("Fac_Eye_Close", 0.5).unwrap();
    s.reset_all().unwrap();
    assert_eq!(s.target("Fac_Eye_Close").unwrap(), 0.0);
    s.undo().unwrap(); // reset-all
    assert_eq!(s.target("Fac_Eye_Close").unwrap(), 0.7);
    s.undo().unwrap(); // set-smoothing
    assert_eq!(s.smoothing_of("Fac_Eye_Close").unwrap(), 0.0);
    s.undo().unwrap(); // set-key
    assert_eq!(s.target("Fac_Eye_Close").unwrap(), 0.0);
    assert!(!s.can_undo());
    s.redo().unwrap();
    s.redo().unwrap();
    s.redo().unwrap();
    assert_eq!(s.target("Fac_Eye_Close").unwrap(), 0.0);
    assert_eq!(s.smoothing_of("Fac_Eye_Close").unwrap(), 0.5);
    assert!(!s.can_redo());
}

#[test]
fn a_fresh_command_truncates_the_redo_tail() {
    let mut s = session();
    s.set_key("Fac_Eye_Close", 0.7).unwrap();
    s.undo().unwrap();
    assert!(s.can_redo());
    s.set_key("Fac_Mth_Smile", 0.4).unwrap();
    assert!(!s.can_redo());
    assert_eq!(s.stack_view().len(), 1);
    assert_eq!(s.stack_view()[0].name, "set-key");
}

#[test]
fn stack_serialization_restores_state_and_redo_tail() {
    let mut s = session();
    s.set_key("Fac_Eye_Close", 0.7).unwrap();
    s.set_smoothing("Fac_Mth_Smile", 0.5).unwrap();
    s.set_key("Fac_Mth_Smile", 0.9).unwrap();
    s.undo().unwrap(); // cursor mid-stack; redo tail = the smile set
    let bytes = s.stack_bytes().unwrap();
    let mut restored = GaugeSession::from_stack_bytes(panel(), &bytes).unwrap();
    assert_eq!(restored.target_state(), s.target_state());
    assert_eq!(restored.stack_bytes().unwrap(), bytes);
    assert!(restored.can_redo());
    restored.redo().unwrap();
    assert_eq!(restored.target("Fac_Mth_Smile").unwrap(), 0.9);
}

#[test]
fn twin_run_is_byte_identical() {
    fn drive() -> (Vec<u8>, Vec<u8>) {
        let mut s = session();
        s.set_key("Fac_Eye_Close", 0.66).unwrap();
        s.set_smoothing("Fac_Eye_Close", 0.3).unwrap();
        for _ in 0..7 {
            s.tick();
        }
        s.set_key("Fac_Mth_Smile", 0.45).unwrap();
        s.settle().unwrap();
        s.undo().unwrap();
        s.redo().unwrap();
        (s.facestate_bytes().unwrap(), s.stack_bytes().unwrap())
    }
    assert_eq!(drive(), drive());
}

// -- adversarial ----------------------------------------------------

#[test]
fn unknown_keys_refuse_by_name() {
    let mut s = session();
    assert_eq!(
        s.set_key("Fac_Nope", 0.5).unwrap_err().code(),
        "GAUGE-UNKNOWN-KEY"
    );
    assert_eq!(
        s.set_smoothing("Fac_Nope", 0.5).unwrap_err().code(),
        "GAUGE-UNKNOWN-KEY"
    );
    assert_eq!(
        s.target("mat.bogus").unwrap_err().code(),
        "GAUGE-UNKNOWN-KEY"
    );
}

#[test]
fn non_finite_values_refuse() {
    let mut s = session();
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            s.set_key("Fac_Eye_Close", v).unwrap_err().code(),
            "GAUGE-NON-FINITE"
        );
    }
    // The refused sets left no trace on the stack.
    assert_eq!(s.stack_view().len(), 0);
}

#[test]
fn smoothing_outside_the_range_refuses() {
    let mut s = session();
    for v in [1.0, 1.5, -0.1, f32::NAN] {
        assert_eq!(
            s.set_smoothing("Fac_Eye_Close", v).unwrap_err().code(),
            "GAUGE-SMOOTHING-RANGE"
        );
    }
}

#[test]
fn panel_validation_refuses_bad_panels() {
    let bad = |doc: &str| Panel::from_json(doc.as_bytes()).unwrap_err().code();
    // Duplicate channel name.
    assert_eq!(
        bad(
            r#"{"format":"torogao-expression-panel/1","character":"x","source":"t","channels":[
          {"name":"Fac_A","class":"morph","min":0.0,"max":1.0,"neutral":0.0,"default_smoothing":0.0},
          {"name":"Fac_A","class":"morph","min":0.0,"max":1.0,"neutral":0.0,"default_smoothing":0.0}]}"#
        ),
        "GAUGE-PANEL-FORMAT"
    );
    // Morph range leaves the facecurves range.
    assert_eq!(
        bad(
            r#"{"format":"torogao-expression-panel/1","character":"x","source":"t","channels":[
          {"name":"Fac_A","class":"morph","min":0.0,"max":1.5,"neutral":0.0,"default_smoothing":0.0}]}"#
        ),
        "GAUGE-VALUE-RANGE"
    );
    // Morph channel not named Fac_*.
    assert_eq!(
        bad(
            r#"{"format":"torogao-expression-panel/1","character":"x","source":"t","channels":[
          {"name":"smile","class":"morph","min":0.0,"max":1.0,"neutral":0.0,"default_smoothing":0.0}]}"#
        ),
        "GAUGE-UNKNOWN-CHANNEL"
    );
    // Material channel outside the contract table.
    assert_eq!(
        bad(
            r#"{"format":"torogao-expression-panel/1","character":"x","source":"t","channels":[
          {"name":"mat.bogus","class":"material","min":0.0,"max":1.0,"neutral":0.0,"default_smoothing":0.0}]}"#
        ),
        "GAUGE-UNKNOWN-CHANNEL"
    );
    // Material channel at a range other than the table's.
    assert_eq!(
        bad(
            r#"{"format":"torogao-expression-panel/1","character":"x","source":"t","channels":[
          {"name":"mat.iris_emissive_hue","class":"material","min":0.0,"max":180.0,"neutral":0.0,"default_smoothing":0.0}]}"#
        ),
        "GAUGE-VALUE-RANGE"
    );
    // Wrong format string.
    assert_eq!(
        bad(
            r#"{"format":"torogao-expression-panel/2","character":"x","source":"t","channels":[
          {"name":"Fac_A","class":"morph","min":0.0,"max":1.0,"neutral":0.0,"default_smoothing":0.0}]}"#
        ),
        "GAUGE-PANEL-FORMAT"
    );
}

#[test]
fn preset_validation_refuses_bad_presets() {
    let panel = panel();
    let bad = |doc: &[u8]| Preset::from_json(doc, &panel).unwrap_err().code();
    // Unknown key.
    assert_eq!(
        bad(br#"{"format":"torogao-expression-preset/1","name":"p","character":"synthetic","values":[["Fac_Nope",0.5]]}"#),
        "GAUGE-UNKNOWN-KEY"
    );
    // Out-of-range value (refused, never clamped).
    assert_eq!(
        bad(br#"{"format":"torogao-expression-preset/1","name":"p","character":"synthetic","values":[["Fac_Eye_Close",1.5]]}"#),
        "GAUGE-VALUE-RANGE"
    );
    // Character mismatch.
    assert_eq!(
        bad(br#"{"format":"torogao-expression-preset/1","name":"p","character":"someone-else","values":[["Fac_Eye_Close",0.5]]}"#),
        "GAUGE-PRESET-FORMAT"
    );
    // Iris pattern sum over the bound.
    assert_eq!(
        bad(br#"{"format":"torogao-expression-preset/1","name":"p","character":"synthetic","values":[
          ["mat.iris_pattern_natural",0.5],["mat.iris_pattern_heart",0.5],["mat.iris_pattern_spiral",0.5]]}"#),
        "GAUGE-PATTERN-SUM"
    );
}

#[test]
fn live_sets_cannot_break_the_pattern_sum() {
    let mut s = session();
    s.set_key("mat.iris_pattern_natural", 0.6).unwrap();
    let err = s.set_key("mat.iris_pattern_heart", 0.6).unwrap_err();
    assert_eq!(err.code(), "GAUGE-PATTERN-SUM");
    // The refused set did not move the target or the stack.
    assert_eq!(s.target("mat.iris_pattern_heart").unwrap(), 0.0);
    assert_eq!(s.stack_view().len(), 1);
}

#[test]
fn tampered_stack_bytes_refuse() {
    let mut s = session();
    s.set_key("Fac_Eye_Close", 0.7).unwrap();
    let bytes = s.stack_bytes().unwrap();
    let mut doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    doc["commands"][0]["before"] = serde_json::json!(0.25);
    let tampered = serde_json::to_vec(&doc).unwrap();
    assert_eq!(
        GaugeSession::from_stack_bytes(panel(), &tampered)
            .unwrap_err()
            .code(),
        "GAUGE-STACK-FORMAT"
    );
    // Cursor past the end.
    doc["commands"][0]["before"] = serde_json::json!(0.0);
    doc["cursor"] = serde_json::json!(9);
    let tampered = serde_json::to_vec(&doc).unwrap();
    assert_eq!(
        GaugeSession::from_stack_bytes(panel(), &tampered)
            .unwrap_err()
            .code(),
        "GAUGE-STACK-FORMAT"
    );
}

#[test]
fn settle_refuses_past_its_bound() {
    let mut s = session();
    s.set_smoothing("Fac_Eye_Close", 0.999_999).unwrap();
    s.set_key("Fac_Eye_Close", 1.0).unwrap();
    assert_eq!(s.settle().unwrap_err().code(), "GAUGE-SETTLE-BOUND");
}

#[test]
fn commands_are_data_and_round_trip() {
    let mut s = session();
    let cmd = s.set_key("Fac_Eye_Close", 0.7).unwrap();
    let bytes = serde_json::to_vec(&cmd).unwrap();
    let back: Command = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(cmd, back);
}
