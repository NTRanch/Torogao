//! Item-3 torogao leg gates: planted extended-take round-trip,
//! bake mapping with unmapped-by-name reporting, adversarial
//! refusals by name, and legacy face-only backward compat.
use serde_json::{Value, json};
use torogao_cli::faceparams::{
    TG_FP_GESTURE_NONE, TG_FP_RANGE, TG_FP_UNKNOWN_CHANNEL, TG_FP_UNKNOWN_GESTURE,
    TG_FP_UNKNOWN_GROUP, bake_face_take, canonical_groups, face_bake_report, read_face_take,
};

const EXTENDED: &str = include_str!("fixtures/faceparams_extended.jsonl");
const LEGACY: &str = include_str!("fixtures/faceparams_legacy.jsonl");

fn pack() -> Value {
    json!({"trackingSets": [{"id": "full", "ids": [
        {"id": "ParamAngleX", "min": -30.0, "max": 30.0},
        {"id": "pose/Nose_X", "min": 0.0, "max": 1.0},
        {"id": "gesture/R/Thumb_Up", "min": 0.0, "max": 1.0},
    ]}]})
}

#[test]
fn planted_extended_round_trips_exactly() {
    let (take, findings) = read_face_take(EXTENDED);
    assert!(
        findings.iter().all(|f| f.severity != "error"),
        "{findings:?}"
    );
    let take = take.expect("extended take validates");
    let f0 = &take.frames[0];
    assert_eq!(f0["g"]["pose"]["LeftShoulder_X"], json!(0.11));
    assert_eq!(f0["g"]["pose"]["LeftShoulder_V"], json!(1.0));
    assert_eq!(f0["g"]["pose"]["RightFootIndex_X"], json!(0.32));
    assert_eq!(f0["g"]["hand_left"]["IndexFingerTip_Y"], json!(0.18));
    assert_eq!(f0["g"]["hand_right"]["PinkyTip_Z"], json!(-0.5));
    assert_eq!(
        take.frames[1]["gestures"][0],
        json!({"hand": "R", "score": 0.87, "t": 0.5, "type": "Thumb_Up"})
    );
    // Absence semantics: frame 1 carries no hand blocks.
    assert!(take.frames[1]["g"].get("hand_left").is_none());
    assert_eq!(take.header["groups"].as_array().unwrap().len(), 3);
}

#[test]
fn legacy_face_only_take_still_validates() {
    let (take, findings) = read_face_take(LEGACY);
    assert!(
        findings.iter().all(|f| f.severity != "error"),
        "{findings:?}"
    );
    assert!(take.is_some());
}

#[test]
fn bake_maps_declared_targets_and_reports_the_rest_by_name() {
    let (take, _) = read_face_take(EXTENDED);
    let take = take.unwrap();
    let bake = bake_face_take(&take, &pack(), 30);
    assert!(bake.mapped.contains(&"ParamAngleX".to_string()));
    assert!(bake.mapped.contains(&"pose/Nose_X".to_string()));
    // pose/Nose_X is 0.0 in frame 0 and frame 2, 0.001 in frame 1.
    let series = bake
        .curves
        .series
        .iter()
        .find(|s| s.parameter == "pose/Nose_X")
        .unwrap();
    assert_eq!(series.values[0], 0.0);
    assert!(
        bake.unmapped.contains(&"hand_left/Wrist_X".to_string()),
        "{:?}",
        bake.unmapped
    );
    assert!(bake.unmapped.contains(&"ParamMouthOpenY".to_string()));
    assert_eq!(bake.gestures.len(), 1);
    assert_eq!(bake.gestures[0]["type"], json!("Thumb_Up"));
    assert!(bake.gestures_unmapped.is_empty());
    let report = face_bake_report(&bake);
    assert_eq!(report["format"], json!("torogao-faceparams-bake/1"));
}

fn take_with(frame: Value) -> String {
    let header = json!({
        "format": "estate-faceparams/1",
        "params": [{"id": "ParamAngleX", "min": -30.0, "max": 30.0, "default": 0.0}],
        "groups": canonical_groups(),
    });
    format!("{header}\n{frame}\n")
}

fn codes(text: &str) -> Vec<String> {
    let (_, findings) = read_face_take(text);
    findings.iter().map(|f| f.code.to_string()).collect()
}

#[test]
fn adversarial_refusals_by_name_no_panic() {
    let c = codes(&take_with(
        json!({"i":0,"t":0.0,"g":{"torso":{"Nose_X":0.5}}}),
    ));
    assert!(c.contains(&TG_FP_UNKNOWN_GROUP.to_string()), "{c:?}");
    let c = codes(&take_with(
        json!({"i":0,"t":0.0,"g":{"pose":{"Nope_X":0.5}}}),
    ));
    assert!(c.contains(&TG_FP_UNKNOWN_CHANNEL.to_string()), "{c:?}");
    let c = codes(&take_with(
        json!({"i":0,"t":0.0,"g":{"pose":{"Nose_X":1.5}}}),
    ));
    assert!(c.contains(&TG_FP_RANGE.to_string()), "{c:?}");
    let c = codes(&take_with(
        json!({"i":0,"t":0.0,"gestures":[{"type":"Wave","hand":"L","t":0.0,"score":0.5}]}),
    ));
    assert!(c.contains(&TG_FP_UNKNOWN_GESTURE.to_string()), "{c:?}");
    let c = codes(&take_with(
        json!({"i":0,"t":0.0,"gestures":[{"type":"None","hand":"L","t":0.0,"score":0.5}]}),
    ));
    assert!(c.contains(&TG_FP_GESTURE_NONE.to_string()), "{c:?}");
    // Header naming an unknown group is refused too.
    let bad_header = json!({"format":"estate-faceparams/1","params":[],
        "groups":[{"id":"torso","channels":[]}]});
    let c = codes(&format!("{bad_header}\n{{\"i\":0,\"t\":0.0}}\n"));
    assert!(c.contains(&TG_FP_UNKNOWN_GROUP.to_string()), "{c:?}");
    // Garbage never panics.
    let _ = read_face_take("not json\n{\"x\":");
    let _ = read_face_take("");
}
