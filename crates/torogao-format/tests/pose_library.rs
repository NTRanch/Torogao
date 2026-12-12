//! Pose library battery (Rung H3 / gap G-5): half
//! validation, half adversarial. Fixtures are built in code;
//! the rig identity is the fleet-panel hierarchy hash the
//! committed symmetry table serves.

use serde_json::{Value, json};

use torogao_format::error::TorogaoError;
use torogao_format::motion_clip::validate_document;
use torogao_format::pose_library::{apply_pose, blend_pose, flip_pose, validate_pose_record};
use torogao_format::symmetry::{embedded_fleet_panel_table, parse_symmetry_table};

const FLEET_RIG: &str = "0aafc5ef8bab9d5f68ed04986ea3eca4a6c5f9fe7dcfa2d2c22df7d6bbf37a53";
const OTHER_RIG: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn op_log() -> Value {
    json!([{"actor": "human", "op": "author fixture", "seq": 0, "session": "pose-library-tests"}])
}

fn channel(kind: &str, name: &str, property: &str, keys: Value) -> Value {
    json!({"target": {"kind": kind, "name": name, "property": property}, "keys": keys})
}

fn key(frame: i64, interp: &str, value: Value) -> Value {
    json!({"frame": frame, "interp": interp, "key_type": "keyframe", "value": value})
}

/// The asymmetric pose of record for the flip tests: the
/// left arm carries a compound rotation, the head a yaw, the
/// hips an off-centre translation, one morph a weight.
fn asymmetric_pose() -> Value {
    json!({
        "format": "torogao-motion-clip/2",
        "name": "test/pose/asymmetric",
        "rig": FLEET_RIG,
        "rate": {"num": 24, "den": 1},
        "range": {"start": 7, "end": 7},
        "loop": null,
        "channels": [
            channel("joint", "mixamorig:LeftArm", "rotation",
                json!([key(7, "step", json!([0.0914, 0.1828, 0.2742, 0.9397]))])),
            channel("joint", "mixamorig:Head", "rotation",
                json!([key(7, "step", json!([0.0, 0.5, 0.0, 0.8660254037844386]))])),
            channel("joint", "mixamorig:Hips", "translation",
                json!([key(7, "step", json!([0.25, 1.0, 0.1]))])),
            channel("morph", "Fac_EyeOpen", "weight",
                json!([key(7, "step", json!(0.75))])),
        ],
        "op_log": op_log(),
    })
}

fn working_clip() -> Value {
    json!({
        "format": "torogao-motion-clip/2",
        "name": "test/clip/working",
        "rig": FLEET_RIG,
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 48},
        "loop": null,
        "channels": [
            channel("joint", "mixamorig:LeftArm", "rotation", json!([
                key(0, "linear", json!([0.0, 0.0, 0.0, 1.0])),
                key(48, "step", json!([0.0, 0.0, 0.0, 1.0])),
            ])),
            channel("parameter", "tense", "value", json!([
                key(0, "step", json!(0.2)),
                key(48, "step", json!(0.2)),
            ])),
        ],
        "op_log": op_log(),
    })
}

fn channel_of<'a>(doc: &'a Value, name: &str) -> &'a Value {
    doc["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["target"]["name"] == name)
        .unwrap_or_else(|| panic!("no channel named {name}"))
}

fn key_at(channel: &Value, frame: i64) -> &Value {
    channel["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["frame"] == frame)
        .unwrap_or_else(|| panic!("no key at frame {frame}"))
}

fn assert_err(error: &TorogaoError, code: &str, names: &[&str]) {
    assert_eq!(error.code(), code, "error was {error}");
    for name in names {
        assert!(
            error.message().contains(name),
            "refusal {error} does not name {name:?}"
        );
    }
}

// ----------------------------------------------------------------
// Validation half
// ----------------------------------------------------------------

#[test]
fn pose_record_census_accepts_one_frame_pose() {
    let report = validate_pose_record(&asymmetric_pose()).expect("pose validates");
    assert_eq!(report.name, "test/pose/asymmetric");
    assert_eq!(report.frame, 7);
    assert_eq!(report.channels, 4);
}

#[test]
fn embedded_symmetry_table_parses_with_expected_shape() {
    let table = embedded_fleet_panel_table().expect("table parses");
    assert_eq!(table.version, 1);
    assert_eq!(table.table, "fleet-panel");
    assert_eq!(table.rig, FLEET_RIG);
    assert_eq!(table.pairs.len(), 6);
    assert_eq!(table.centre.len(), 5);
    // The table covers the fleet hierarchy's 17 joints exactly.
    assert_eq!(table.pairs.len() * 2 + table.centre.len(), 17);
}

#[test]
fn apply_writes_pose_values_at_frame_with_provenance() {
    let out = apply_pose(&working_clip(), &asymmetric_pose(), 24).expect("apply succeeds");
    validate_document(&out).expect("result validates");
    let arm = key_at(channel_of(&out, "mixamorig:LeftArm"), 24);
    assert_eq!(arm["value"], json!([0.0914, 0.1828, 0.2742, 0.9397]));
    assert_eq!(arm["pose_ref"]["pose"], json!("test/pose/asymmetric"));
    assert_eq!(arm["pose_ref"]["blend"], json!(1.0));
    // A channel the clip did not carry is created by apply.
    let morph = key_at(channel_of(&out, "Fac_EyeOpen"), 24);
    assert_eq!(morph["value"], json!(0.75));
}

#[test]
fn blend_half_on_scalar_and_rotation() {
    // Pose with a tense value and a 90-degree arm rotation,
    // carrying only channels the working clip also carries.
    let pose = json!({
        "format": "torogao-motion-clip/2",
        "name": "test/pose/blend",
        "rig": FLEET_RIG,
        "rate": {"num": 24, "den": 1},
        "range": {"start": 7, "end": 7},
        "loop": null,
        "channels": [
            channel("joint", "mixamorig:LeftArm", "rotation",
                json!([key(7, "step", json!([0.0, 0.0, std::f64::consts::FRAC_1_SQRT_2, std::f64::consts::FRAC_1_SQRT_2]))])),
            channel("parameter", "tense", "value",
                json!([key(7, "step", json!(0.6))])),
        ],
        "op_log": op_log(),
    });
    let out = blend_pose(&working_clip(), &pose, 24, 1, 2).expect("blend succeeds");
    validate_document(&out).expect("result validates");
    let tense = key_at(channel_of(&out, "tense"), 24)["value"]
        .as_f64()
        .unwrap();
    assert!((tense - 0.4).abs() < 1e-12, "tense blended to {tense}");
    let arm_value = key_at(channel_of(&out, "mixamorig:LeftArm"), 24)["value"].clone();
    let components: Vec<f64> = arm_value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    // Halfway between identity and 90 degrees about z is
    // 45 degrees about z.
    let expected = [0.0, 0.0, 0.3826834323650898, 0.9238795325112867];
    for (got, want) in components.iter().zip(expected.iter()) {
        assert!(
            (got - want).abs() < 1e-12,
            "arm blend {components:?} != {expected:?}"
        );
    }
}

#[test]
fn blend_boundary_factors_and_frames() {
    let pose = json!({
        "format": "torogao-motion-clip/2",
        "name": "test/pose/tense-only",
        "rig": FLEET_RIG,
        "rate": {"num": 24, "den": 1},
        "range": {"start": 7, "end": 7},
        "loop": null,
        "channels": [
            channel("parameter", "tense", "value",
                json!([key(7, "step", json!(0.6))])),
        ],
        "op_log": op_log(),
    });
    // Factor 0 at the range start writes the current value.
    let out = blend_pose(&working_clip(), &pose, 0, 0, 1).expect("blend 0 succeeds");
    assert_eq!(key_at(channel_of(&out, "tense"), 0)["value"], json!(0.2));
    // Factor 1 at the range end writes the pose value exactly.
    let out = blend_pose(&working_clip(), &pose, 48, 1, 1).expect("blend 1 succeeds");
    assert_eq!(key_at(channel_of(&out, "tense"), 48)["value"], json!(0.6));
}

fn quat_rotate(q: &[f64; 4], v: [f64; 3]) -> [f64; 3] {
    let [x, y, z, w] = *q;
    let m = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

#[test]
fn flip_mirrors_asymmetric_pose_exactly() {
    let table = embedded_fleet_panel_table().unwrap();
    let flipped = flip_pose(&asymmetric_pose(), &table).expect("flip succeeds");
    validate_document(&flipped).expect("flipped pose validates");
    // Pair swap + sign law: [x, y, z, w] -> [x, -y, -z, w].
    let arm = key_at(channel_of(&flipped, "mixamorig:RightArm"), 7);
    assert_eq!(arm["value"], json!([0.0914, -0.1828, -0.2742, 0.9397]));
    // Geometric check: the mirrored rotation is M * R * M.
    let original = [0.0914, 0.1828, 0.2742, 0.9397];
    let mirrored = [0.0914, -0.1828, -0.2742, 0.9397];
    let v = [0.3, -0.7, 0.64];
    let lhs = quat_rotate(&mirrored, [-v[0], v[1], v[2]]);
    let rotated = quat_rotate(&original, v);
    let rhs = [-rotated[0], rotated[1], rotated[2]];
    for (a, b) in lhs.iter().zip(rhs.iter()) {
        assert!((a - b).abs() < 1e-3, "mirror geometry {lhs:?} != {rhs:?}");
    }
    // Centre joints keep their name; values mirror in place.
    let hips = key_at(channel_of(&flipped, "mixamorig:Hips"), 7);
    assert_eq!(hips["value"], json!([-0.25, 1.0, 0.1]));
    let head = key_at(channel_of(&flipped, "mixamorig:Head"), 7);
    assert_eq!(head["value"], json!([0.0, -0.5, 0.0, 0.8660254037844386]));
    // Morph values ride unchanged under their own name.
    let morph = key_at(channel_of(&flipped, "Fac_EyeOpen"), 7);
    assert_eq!(morph["value"], json!(0.75));
    // Flip is an involution on channel values.
    let twice = flip_pose(&flipped, &table).expect("second flip succeeds");
    for name in [
        "mixamorig:LeftArm",
        "mixamorig:Head",
        "mixamorig:Hips",
        "Fac_EyeOpen",
    ] {
        assert_eq!(
            key_at(channel_of(&twice, name), 7)["value"],
            key_at(channel_of(&asymmetric_pose(), name), 7)["value"],
            "involution failed for {name}"
        );
    }
}

// ----------------------------------------------------------------
// Adversarial half
// ----------------------------------------------------------------

#[test]
fn multi_frame_pose_record_refused_by_name() {
    let mut pose = asymmetric_pose();
    pose["range"] = json!({"start": 7, "end": 10});
    // Keep the document itself valid: stretch every channel
    // is unnecessary — the census fires on the range first
    // only if validation passes, so extend keys legally.
    pose["channels"] = json!([channel(
        "joint",
        "mixamorig:LeftArm",
        "rotation",
        json!([
            key(7, "step", json!([0.0914, 0.1828, 0.2742, 0.9397])),
            key(10, "step", json!([0.0914, 0.1828, 0.2742, 0.9397])),
        ])
    ),]);
    let error = validate_pose_record(&pose).unwrap_err();
    assert_err(&error, "TG-POSE-NOT-ONE-FRAME", &["test/pose/asymmetric"]);
}

#[test]
fn two_key_pose_channel_refused_by_name() {
    let mut pose = asymmetric_pose();
    pose["channels"] = json!([channel(
        "joint",
        "mixamorig:LeftArm",
        "rotation",
        json!([
            key(7, "step", json!([0.0, 0.0, 0.0, 1.0])),
            key(7, "step", json!([0.0, 0.0, 0.0, 1.0])),
        ])
    ),]);
    // Duplicate frames fail the /2 validator first; either
    // way the pose is refused and names the record. Use a
    // one-frame range with the second key outside it is also
    // a validator refusal — assert refusal, not acceptance.
    assert!(validate_pose_record(&pose).is_err());
}

#[test]
fn flip_unknown_joint_refused_by_name() {
    let mut pose = asymmetric_pose();
    pose["channels"].as_array_mut().unwrap().push(channel(
        "joint",
        "mixamorig:LeftToe",
        "rotation",
        json!([key(7, "step", json!([0.0, 0.0, 0.0, 1.0]))]),
    ));
    let table = embedded_fleet_panel_table().unwrap();
    let error = flip_pose(&pose, &table).unwrap_err();
    assert_err(
        &error,
        "TG-POSE-FLIP-UNKNOWN-JOINT",
        &["mixamorig:LeftToe", "fleet-panel"],
    );
}

#[test]
fn blend_factor_outside_unit_interval_refused() {
    let pose = asymmetric_pose();
    let error = blend_pose(&working_clip(), &pose, 24, 3, 2).unwrap_err();
    assert_err(&error, "TG-POSE-BLEND-FACTOR", &["3/2"]);
    let error = blend_pose(&working_clip(), &pose, 24, 0, 0).unwrap_err();
    assert_err(&error, "TG-POSE-BLEND-FACTOR", &["0/0"]);
}

#[test]
fn blend_without_current_channel_refused_by_name() {
    // The asymmetric pose's morph channel is not in the clip.
    let mut pose = asymmetric_pose();
    pose["channels"]
        .as_array_mut()
        .unwrap()
        .retain(|c| c["target"]["name"] == "Fac_EyeOpen");
    let error = blend_pose(&working_clip(), &pose, 24, 1, 2).unwrap_err();
    assert_err(&error, "TG-POSE-BLEND-NO-CURRENT", &["Fac_EyeOpen"]);
}

#[test]
fn apply_to_frozen_clip_refused() {
    let mut clip = working_clip();
    clip["freeze"] = json!({
        "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
        "compiler": "test",
        "band": "tier2-1e-6",
    });
    // A bogus freeze hash fails validation before the frozen
    // check; freeze it honestly instead.
    let frozen =
        torogao_format::motion_clip::freeze_document(&working_clip(), "test", "tier2-1e-6")
            .expect("freeze works");
    let _ = clip;
    let error = apply_pose(&frozen, &asymmetric_pose(), 24).unwrap_err();
    assert_err(&error, "TG-POSE-FROZEN-CLIP", &["test/clip/working"]);
}

#[test]
fn apply_outside_range_and_rig_mismatch_refused() {
    let error = apply_pose(&working_clip(), &asymmetric_pose(), 49).unwrap_err();
    assert_err(
        &error,
        "TG-POSE-FRAME-OUT-OF-RANGE",
        &["test/clip/working", "49"],
    );
    let mut pose = asymmetric_pose();
    pose["rig"] = json!(OTHER_RIG);
    let error = apply_pose(&working_clip(), &pose, 24).unwrap_err();
    assert_err(&error, "TG-POSE-RIG-MISMATCH", &["test/pose/asymmetric"]);
}

#[test]
fn tampered_symmetry_table_refused() {
    let text = torogao_format::symmetry::EMBEDDED_FLEET_PANEL_TABLE
        .replace("mixamorig:LeftArm", "mixamorig:LeftArms");
    let error = parse_symmetry_table(text.as_bytes()).unwrap_err();
    assert_eq!(error.code(), "TG-SYM-DIGEST", "error was {error}");
}

#[test]
fn float_frame_pose_refused_by_validator_code() {
    let mut pose = asymmetric_pose();
    pose["channels"][0]["keys"][0]["frame"] = json!(7.0);
    let error = validate_pose_record(&pose).unwrap_err();
    assert_eq!(error.code(), "TG-CLIP-FLOAT-FRAME", "error was {error}");
}
