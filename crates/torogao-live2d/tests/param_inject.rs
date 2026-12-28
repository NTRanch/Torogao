//! Gate tests for param-inject/1 in torogao-live2d: the
//! drive core's set/add/weight/watchdog/clamp semantics
//! proven against torogao-live2d's parameter state (the
//! resolved vector feeds `evaluate` on the fixture rig),
//! and the adversarial half — every named refusal.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};
use torogao_live2d::drive::{
    CAP_CREATE_PARAMETERS, CAP_INJECT_PARAMETERS, CAP_SUBSCRIBE_EVENTS, Drive, Session,
};
use torogao_live2d::eval::evaluate;
use torogao_live2d::write::write_model_set;
use torogao_live2d::{Model, Spec};

const ALL_CAPS: [&str; 3] = [
    CAP_CREATE_PARAMETERS,
    CAP_INJECT_PARAMETERS,
    CAP_SUBSCRIBE_EVENTS,
];

fn frame(request_id: &str, message_type: &str, data: Value) -> String {
    json!({
        "apiName": "EstateParamInject",
        "apiVersion": "1.0",
        "requestID": request_id,
        "messageType": message_type,
        "data": data,
    })
    .to_string()
}

fn send(drive: &mut Drive, session: &mut Session, message_type: &str, data: Value, now: u64) -> Value {
    let text = frame("req-1", message_type, data);
    serde_json::from_str(&drive.handle(session, &text, now)).expect("response is JSON")
}

fn error_id(response: &Value) -> &str {
    assert_eq!(response["messageType"], "APIError", "expected APIError: {response}");
    response["data"]["errorID"].as_str().expect("errorID")
}

/// A drive with TestPlugin allowlisted, plus an authenticated
/// session for it. Returns (drive, session).
fn authed_drive() -> (Drive, Session) {
    let mut drive = Drive::new();
    drive.allow_plugin("TestPlugin", &ALL_CAPS);
    let mut session = Session::new();
    let token_response = send(
        &mut drive,
        &mut session,
        "AuthenticationTokenRequest",
        json!({"pluginName": "TestPlugin", "pluginDeveloper": "Gate"}),
        0,
    );
    let token = token_response["data"]["authenticationToken"]
        .as_str()
        .expect("token issued")
        .to_string();
    let auth = send(
        &mut drive,
        &mut session,
        "AuthenticationRequest",
        json!({"pluginName": "TestPlugin", "pluginDeveloper": "Gate", "authenticationToken": token}),
        0,
    );
    assert_eq!(auth["data"]["authenticated"], true);
    (drive, session)
}

fn inject(
    drive: &mut Drive,
    session: &mut Session,
    mode: &str,
    values: Value,
    now: u64,
) -> Value {
    send(
        drive,
        session,
        "InjectParameterDataRequest",
        json!({"faceFound": true, "mode": mode, "values": values}),
        now,
    )
}

fn no_live() -> BTreeMap<String, f32> {
    BTreeMap::new()
}

// ---------- validation half ----------

#[test]
fn set_mode_is_exclusive_and_feeds_evaluate() {
    let (mut drive, mut session) = authed_drive();
    let ok = inject(
        &mut drive,
        &mut session,
        "set",
        json!([{"id": "ParamAngleX", "value": 30.0}]),
        0,
    );
    assert_eq!(ok["messageType"], "InjectParameterDataRequestResponse");
    // A second set replaces the first: one exclusive writer.
    inject(
        &mut drive,
        &mut session,
        "set",
        json!([{"id": "ParamAngleX", "value": -30.0}]),
        10,
    );
    let resolved = drive.resolve(20, &no_live(), false);
    assert_eq!(resolved["ParamAngleX"], -30.0);

    // The resolved vector is the overrides map `evaluate`
    // consumes: on the fixture rig, ParamAngleX at -30 vs the
    // default evaluation must move the bound eye drawable.
    let dir = fixture_dir();
    let model = Model::load_dir(&dir).expect("fixture model loads");
    let defaults = evaluate(&model.moc3, &BTreeMap::new());
    let posed = evaluate(&model.moc3, &resolved);
    assert!(
        defaults.max_displacement(&posed) >= 0.5,
        "resolved ParamAngleX must move the eye measurably"
    );
}

#[test]
fn add_mode_sums_contributions() {
    let (mut drive, mut session) = authed_drive();
    inject(
        &mut drive,
        &mut session,
        "add",
        json!([{"id": "ParamMouthOpenY", "value": 0.3}]),
        0,
    );
    inject(
        &mut drive,
        &mut session,
        "add",
        json!([{"id": "ParamMouthOpenY", "value": 0.4}]),
        10,
    );
    let resolved = drive.resolve(20, &no_live(), false);
    assert!((resolved["ParamMouthOpenY"] - 0.7).abs() < 1e-6);
}

#[test]
fn set_beats_add_when_both_active() {
    let (mut drive, mut session) = authed_drive();
    inject(
        &mut drive,
        &mut session,
        "add",
        json!([{"id": "ParamMouthOpenY", "value": 0.4}]),
        0,
    );
    inject(
        &mut drive,
        &mut session,
        "set",
        json!([{"id": "ParamMouthOpenY", "value": 0.9}]),
        10,
    );
    let resolved = drive.resolve(20, &no_live(), false);
    assert_eq!(resolved["ParamMouthOpenY"], 0.9);
}

#[test]
fn weight_blends_against_live_then_default() {
    let (mut drive, mut session) = authed_drive();
    inject(
        &mut drive,
        &mut session,
        "set",
        json!([{"id": "ParamAngleX", "value": 30.0, "weight": 0.5}]),
        0,
    );
    let mut live = BTreeMap::new();
    live.insert("ParamAngleX".to_string(), 10.0);
    // faceFound: blend with the live tracker value.
    let resolved = drive.resolve(10, &live, true);
    assert_eq!(resolved["ParamAngleX"], 20.0);
    // No face: the live leg is the parameter default (0).
    let resolved = drive.resolve(10, &live, false);
    assert_eq!(resolved["ParamAngleX"], 15.0);
}

#[test]
fn watchdog_expires_at_1000ms_and_reverts() {
    let (mut drive, mut session) = authed_drive();
    inject(
        &mut drive,
        &mut session,
        "set",
        json!([{"id": "ParamAngleX", "value": 25.0}]),
        0,
    );
    assert_eq!(drive.resolve(999, &no_live(), false)["ParamAngleX"], 25.0);
    // At 1000 ms the contribution is expired: back to default.
    assert_eq!(drive.resolve(1000, &no_live(), false)["ParamAngleX"], 0.0);
}

#[test]
fn values_clamp_to_parameter_range() {
    let (mut drive, mut session) = authed_drive();
    inject(
        &mut drive,
        &mut session,
        "set",
        json!([
            {"id": "ParamAngleX", "value": 999.0},
            {"id": "ParamEyeLOpen", "value": -5.0},
        ]),
        0,
    );
    let resolved = drive.resolve(0, &no_live(), false);
    assert_eq!(resolved["ParamAngleX"], 30.0);
    assert_eq!(resolved["ParamEyeLOpen"], 0.0);
}

#[test]
fn custom_parameter_create_inject_delete_drops_contribution() {
    let (mut drive, mut session) = authed_drive();
    let created = send(
        &mut drive,
        &mut session,
        "CreateParameterRequest",
        json!({"parameterName": "ParamCustomGlow", "explanation": "gate", "min": 0.0, "max": 2.0, "defaultValue": 0.5}),
        0,
    );
    assert_eq!(created["messageType"], "CreateParameterRequestResponse");
    let list = send(&mut drive, &mut session, "ParameterListRequest", json!({}), 0);
    let customs = list["data"]["customParameters"].as_array().expect("custom list");
    assert_eq!(customs.len(), 1);
    assert_eq!(customs[0]["parameterName"], "ParamCustomGlow");
    assert_eq!(list["data"]["defaultParameters"].as_array().expect("builtins").len(), 11);

    inject(
        &mut drive,
        &mut session,
        "set",
        json!([{"id": "ParamCustomGlow", "value": 2.0}]),
        0,
    );
    assert_eq!(drive.resolve(0, &no_live(), false)["ParamCustomGlow"], 2.0);
    send(
        &mut drive,
        &mut session,
        "DeleteParameterRequest",
        json!({"parameterName": "ParamCustomGlow"}),
        0,
    );
    let resolved = drive.resolve(0, &no_live(), false);
    assert!(!resolved.contains_key("ParamCustomGlow"));
}

// ---------- adversarial half ----------

#[test]
fn unauthenticated_injection_is_refused() {
    let mut drive = Drive::new();
    drive.allow_plugin("TestPlugin", &ALL_CAPS);
    let mut session = Session::new();
    let response = inject(
        &mut drive,
        &mut session,
        "set",
        json!([{"id": "ParamAngleX", "value": 10.0}]),
        0,
    );
    assert_eq!(error_id(&response), "not_authenticated");
}

#[test]
fn revoked_and_unknown_tokens_are_refused() {
    // Capture a token, open a session, revoke through the
    // session, then present the same token again.
    let mut drive = Drive::new();
    drive.allow_plugin("TestPlugin", &ALL_CAPS);
    let mut session = Session::new();
    let token_response = send(
        &mut drive,
        &mut session,
        "AuthenticationTokenRequest",
        json!({"pluginName": "TestPlugin", "pluginDeveloper": "Gate"}),
        0,
    );
    let token = token_response["data"]["authenticationToken"]
        .as_str()
        .expect("token")
        .to_string();
    send(
        &mut drive,
        &mut session,
        "AuthenticationRequest",
        json!({"pluginName": "TestPlugin", "pluginDeveloper": "Gate", "authenticationToken": token}),
        0,
    );
    let revoked = send(
        &mut drive,
        &mut session,
        "RevokeAuthenticationRequest",
        json!({}),
        0,
    );
    assert_eq!(revoked["data"]["revoked"], true);
    let mut fresh = Session::new();
    let response = send(
        &mut drive,
        &mut fresh,
        "AuthenticationRequest",
        json!({"pluginName": "TestPlugin", "pluginDeveloper": "Gate", "authenticationToken": token}),
        0,
    );
    assert_eq!(error_id(&response), "auth_token_invalid");

    // A fabricated token is refused the same way.
    let response = send(
        &mut drive,
        &mut fresh,
        "AuthenticationRequest",
        json!({"pluginName": "TestPlugin", "pluginDeveloper": "Gate", "authenticationToken": "deadbeefdeadbeefdeadbeefdeadbeef"}),
        0,
    );
    assert_eq!(error_id(&response), "auth_token_invalid");
}

#[test]
fn over_cap_custom_parameter_is_refused() {
    let (mut drive, mut session) = authed_drive();
    for index in 0..100 {
        let created = send(
            &mut drive,
            &mut session,
            "CreateParameterRequest",
            json!({"parameterName": format!("ParamCap{index}"), "explanation": "", "min": 0.0, "max": 1.0, "defaultValue": 0.0}),
            0,
        );
        assert_eq!(
            created["messageType"], "CreateParameterRequestResponse",
            "create {index} must pass"
        );
    }
    let refused = send(
        &mut drive,
        &mut session,
        "CreateParameterRequest",
        json!({"parameterName": "ParamCap100", "explanation": "", "min": 0.0, "max": 1.0, "defaultValue": 0.0}),
        0,
    );
    assert_eq!(error_id(&refused), "parameter_cap_exceeded");
}

#[test]
fn unknown_parameter_refuses_whole_request_no_partial() {
    let (mut drive, mut session) = authed_drive();
    let response = inject(
        &mut drive,
        &mut session,
        "set",
        json!([
            {"id": "ParamAngleX", "value": 20.0},
            {"id": "ParamNope", "value": 1.0},
        ]),
        0,
    );
    assert_eq!(error_id(&response), "parameter_unknown");
    // No partial application: ParamAngleX stayed at default.
    assert_eq!(drive.resolve(0, &no_live(), false)["ParamAngleX"], 0.0);
}

#[test]
fn weight_out_of_range_is_refused() {
    let (mut drive, mut session) = authed_drive();
    for weight in [1.5, -0.1] {
        let response = inject(
            &mut drive,
            &mut session,
            "set",
            json!([{"id": "ParamAngleX", "value": 10.0, "weight": weight}]),
            0,
        );
        assert_eq!(error_id(&response), "weight_out_of_range");
    }
    assert_eq!(drive.resolve(0, &no_live(), false)["ParamAngleX"], 0.0);
}

#[test]
fn missing_capability_is_refused_by_name() {
    let mut drive = Drive::new();
    drive.allow_plugin("InjectOnly", &[CAP_INJECT_PARAMETERS]);
    let mut session = Session::new();
    let token_response = send(
        &mut drive,
        &mut session,
        "AuthenticationTokenRequest",
        json!({"pluginName": "InjectOnly", "pluginDeveloper": "Gate"}),
        0,
    );
    let token = token_response["data"]["authenticationToken"]
        .as_str()
        .expect("token")
        .to_string();
    send(
        &mut drive,
        &mut session,
        "AuthenticationRequest",
        json!({"pluginName": "InjectOnly", "pluginDeveloper": "Gate", "authenticationToken": token}),
        0,
    );
    let response = send(
        &mut drive,
        &mut session,
        "CreateParameterRequest",
        json!({"parameterName": "ParamNope1", "explanation": "", "min": 0.0, "max": 1.0, "defaultValue": 0.0}),
        0,
    );
    assert_eq!(error_id(&response), "permission_denied");
    assert!(
        response["data"]["message"].as_str().expect("message").contains(CAP_CREATE_PARAMETERS),
        "refusal names the missing capability"
    );
}

#[test]
fn unknown_message_type_and_malformed_frames_are_refused() {
    let (mut drive, mut session) = authed_drive();
    let response = send(&mut drive, &mut session, "FlyToMoonRequest", json!({}), 0);
    assert_eq!(error_id(&response), "unknown_message_type");
    let raw = drive.handle(&mut session, "this is not json", 0);
    let parsed: Value = serde_json::from_str(&raw).expect("error frame is JSON");
    assert_eq!(error_id(&parsed), "malformed_request");
}

#[test]
fn duplicate_and_invalid_parameters_are_refused() {
    let (mut drive, mut session) = authed_drive();
    let duplicate = send(
        &mut drive,
        &mut session,
        "CreateParameterRequest",
        json!({"parameterName": "ParamAngleX", "explanation": "", "min": 0.0, "max": 1.0, "defaultValue": 0.0}),
        0,
    );
    assert_eq!(error_id(&duplicate), "parameter_exists");
    let invalid = send(
        &mut drive,
        &mut session,
        "CreateParameterRequest",
        json!({"parameterName": "ParamBadRange", "explanation": "", "min": 1.0, "max": 1.0, "defaultValue": 1.0}),
        0,
    );
    assert_eq!(error_id(&invalid), "parameter_invalid");
}

#[test]
fn unlisted_plugin_gets_no_token() {
    let mut drive = Drive::new();
    let mut session = Session::new();
    let response = send(
        &mut drive,
        &mut session,
        "AuthenticationTokenRequest",
        json!({"pluginName": "Stranger", "pluginDeveloper": "Gate"}),
        0,
    );
    assert_eq!(error_id(&response), "permission_denied");
}

// ---------- fixture rig (from the crate's gate shape) ----------

fn fixture_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "torogao-live2d-param-inject-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let spec = Spec::from_json(&fixture_spec()).expect("spec parses");
    write_model_set(&spec, &dir).expect("model set writes");
    let texture_dir = dir.join("FixtureRig.1024");
    std::fs::create_dir_all(&texture_dir).expect("texture dir");
    let image = image::RgbaImage::from_raw(64, 64, vec![255_u8; 64 * 64 * 4]).expect("texture");
    image.save(texture_dir.join("texture_00.png")).expect("texture png");
    dir
}

fn quad(x: f32, y: f32, w: f32, h: f32) -> Vec<f32> {
    vec![x, y, x + w, y, x + w, y + h, x, y + h]
}

fn keyform(positions: Vec<f32>, opacity: f32, draw_order: f32) -> Value {
    json!({"positions": positions, "opacity": opacity, "draw_order": draw_order})
}

fn fixture_spec() -> Value {
    let mut bound_keyforms = Vec::new();
    for step in 0..6 {
        bound_keyforms.push(keyform(
            quad(-0.5 + 0.25 * step as f32, 0.25, 0.25, 0.125),
            1.0,
            500.0,
        ));
    }
    json!({
        "name": "FixtureRig",
        "canvas": {"pixels_per_unit": 1000.0, "width": 1000.0, "height": 1000.0},
        "textures": ["FixtureRig.1024/texture_00.png"],
        "parts": [
            {"id": "PartRoot", "parent": -1},
            {"id": "PartEye", "parent": 0},
        ],
        "parameters": [
            {"id": "ParamAngleX", "min": -30.0, "max": 30.0, "default": 0.0},
            {"id": "ParamEyeLOpen", "min": 0.0, "max": 1.0, "default": 1.0},
            {"id": "ParamMouthOpenY", "min": 0.0, "max": 1.0, "default": 0.0},
        ],
        "drawables": [
            {
                "id": "ArtMeshEye", "part": 1, "texture": 0, "flags": 0,
                "uvs": [0.125, 0.125, 0.25, 0.125, 0.25, 0.25, 0.125, 0.25],
                "indices": [0, 1, 2, 0, 2, 3],
                "masks": [],
                "keyforms": bound_keyforms,
            },
            {
                "id": "ArtMeshBody", "part": 0, "texture": 0, "flags": 0,
                "uvs": [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0],
                "indices": [0, 1, 2, 0, 2, 3],
                "masks": [-1],
                "keyforms": [keyform(quad(-1.0, -1.0, 2.0, 2.0), 1.0, 100.0)],
            },
        ],
        "bindings": [
            {"parameter": 0, "drawable": 0, "keys": [-30.0, 0.0, 30.0]},
            {"parameter": 1, "drawable": 0, "keys": [0.0, 1.0]},
        ],
        "draw_order_groups": [
            {"min": 0, "max": 1000, "objects": [
                {"type": "drawable", "index": 1},
                {"type": "drawable", "index": 0},
            ]},
        ],
        "groups": {"eye_blink": ["ParamEyeLOpen"], "lip_sync": ["ParamMouthOpenY"]},
    })
}
