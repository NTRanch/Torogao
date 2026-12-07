//! F6 gate: a matcher-shaped assembled working document freezes
//! through torogao-format's freeze path into a true frozen
//! motion-clip/2, validates under the tree's own validator, and a
//! tampered key is refused with TG-CLIP-FREEZE-MISMATCH.

use torogao_format::motion_clip::{freeze_document, validate_clip};

fn working_assembly() -> serde_json::Value {
    // The shape matcher2.py exports: per-joint rotation channels
    // plus a Hips translation channel, one key per sample at
    // 30 Hz, final key of each channel step-interp, one op-log
    // entry carrying the assembly's provenance.
    let quat_keys = |base: f64| {
        serde_json::json!([
            {"frame": 0, "interp": "linear", "value": [0.0, 0.0, 0.0, 1.0]},
            {"frame": 1, "interp": "linear", "value": [0.0, base, 0.0, (1.0 - base * base).sqrt()]},
            {"frame": 2, "interp": "linear", "value": [0.0, 0.0, 0.0, 1.0]},
            {"frame": 3, "interp": "step", "value": [0.0, 0.0, 0.0, 1.0]},
        ])
    };
    serde_json::json!({
        "format": "torogao-motion-clip/2",
        "name": "prima-motion-matched-f6-test",
        "rate": {"num": 30, "den": 1},
        "range": {"start": 0, "end": 3},
        "loop": null,
        "rig": "1c6087af79f67c63d719b24ae4625260f75372dafcdba9d5e8d4d833abee7638",
        "channels": [
            {"target": {"kind": "joint", "name": "mixamorig:Hips", "property": "rotation"},
             "keys": quat_keys(0.1)},
            {"target": {"kind": "joint", "name": "mixamorig:Spine", "property": "rotation"},
             "keys": quat_keys(0.05)},
            {"target": {"kind": "joint", "name": "mixamorig:Hips", "property": "translation"},
             "keys": [
                 {"frame": 0, "interp": "linear", "value": [0.0, 0.9133902192115784, 0.0]},
                 {"frame": 1, "interp": "linear", "value": [0.0, 0.92, 0.0]},
                 {"frame": 2, "interp": "linear", "value": [0.0, 0.9133902192115784, 0.0]},
                 {"frame": 3, "interp": "step", "value": [0.0, 0.9133902192115784, 0.0]},
             ]},
        ],
        "op_log": [
            {"actor": "agent", "session": "f6-motion-matching-20261206",
             "op": "motion-match assembly: 1 windows over 1 clips, FK-position metric v3, chain seed test@0",
             "seq": 0},
        ],
    })
}

#[test]
fn assembly_freezes_and_validates() {
    let frozen = freeze_document(&working_assembly(), "torogao-motion-match/1", "f6-assembly")
        .expect("a matcher-shaped working assembly freezes");
    let freeze = frozen.get("freeze").expect("freeze block present");
    assert_eq!(
        freeze.get("compiler").and_then(serde_json::Value::as_str),
        Some("torogao-motion-match/1")
    );
    let text = torogao_format::jsonfmt::to_d_json(&frozen);
    let report = validate_clip(text.as_bytes()).expect("the frozen assembly validates");
    assert_eq!(
        report.freeze_sha256.as_deref(),
        freeze.get("sha256").and_then(serde_json::Value::as_str)
    );
}

#[test]
fn tampered_assembly_refuses_with_freeze_mismatch() {
    let mut frozen = freeze_document(&working_assembly(), "torogao-motion-match/1", "f6-assembly")
        .expect("freezes");
    // Positive control: alter exactly one rotation key value.
    frozen["channels"][0]["keys"][1]["value"][1] = serde_json::json!(0.5);
    let text = torogao_format::jsonfmt::to_d_json(&frozen);
    let refused = validate_clip(text.as_bytes()).expect_err("a tampered frozen assembly refuses");
    assert_eq!(refused.code(), "TG-CLIP-FREEZE-MISMATCH");
}
