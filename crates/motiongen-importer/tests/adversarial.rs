//! Adversarial: every malformed, tampered, or off-contract input
//! is refused with its named MGIN-* code, and nothing else. The
//! estate split: this file is the hostile half — malformed JSON,
//! unknown schema, missing or reordered joints, fps edge cases,
//! provenance-block tampering against the manifest pin.

use motiongen_importer::djson::{Value, parse, to_d_json};
use motiongen_importer::motion::{Refusal, parse_motion, verify_manifest};

fn fixture_bytes(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn wave_value() -> Value {
    let text = String::from_utf8(fixture_bytes("wave.json")).expect("utf8");
    parse(&text).expect("fixture parses")
}

fn field_mut<'a>(v: &'a mut Value, key: &str) -> &'a mut Value {
    match v {
        Value::Obj(fields) => {
            &mut fields
                .iter_mut()
                .find(|(k, _)| k == key)
                .unwrap_or_else(|| panic!("field {key} exists"))
                .1
        }
        _ => panic!("not an object"),
    }
}

fn item_mut(v: &mut Value, idx: usize) -> &mut Value {
    match v {
        Value::Arr(items) => &mut items[idx],
        _ => panic!("not an array"),
    }
}

fn set(v: &mut Value, key: &str, val: Value) {
    *field_mut(v, key) = val;
}

fn mutated_refusal(mutate: impl Fn(&mut Value)) -> Refusal {
    let mut doc = wave_value();
    mutate(&mut doc);
    match parse_motion(to_d_json(&doc).as_bytes()) {
        Err(r) => r,
        Ok(_) => panic!("mutation must be refused"),
    }
}

fn raw_refusal(text: &str) -> Refusal {
    match parse_motion(text.as_bytes()) {
        Err(r) => r,
        Ok(_) => panic!("raw input must be refused"),
    }
}

#[test]
fn schema_refusals() {
    let r = mutated_refusal(|d| set(d, "schema", Value::Str("avl.motion.v2".to_string())));
    assert_eq!(r.code, "MGIN-SCHEMA");
    let r = mutated_refusal(|d| {
        d.remove_field("schema");
    });
    assert_eq!(r.code, "MGIN-SCHEMA");
    let r = mutated_refusal(|d| set(d, "schema", Value::Int(1)));
    assert_eq!(r.code, "MGIN-SCHEMA");
}

#[test]
fn skeleton_refusals() {
    // Two joints swapped.
    let r = mutated_refusal(|d| {
        let joints = field_mut(d, "joints").clone();
        if let Value::Arr(mut items) = joints {
            items.swap(1, 2);
            set(d, "joints", Value::Arr(items));
        }
    });
    assert_eq!(r.code, "MGIN-SKELETON");
    // One parent changed (left_knee's parent is 1, not 0).
    let r = mutated_refusal(|d| {
        let parents = field_mut(d, "parents");
        *item_mut(parents, 4) = Value::Int(0);
    });
    assert_eq!(r.code, "MGIN-SKELETON");
    // A joint missing entirely.
    let r = mutated_refusal(|d| {
        let joints = field_mut(d, "joints").clone();
        if let Value::Arr(mut items) = joints {
            items.pop();
            set(d, "joints", Value::Arr(items));
        }
    });
    assert_eq!(r.code, "MGIN-SKELETON");
}

#[test]
fn coordinates_refusals() {
    let r = mutated_refusal(|d| set(d, "coordinates", Value::Str("Y_UP".to_string())));
    assert_eq!(r.code, "MGIN-COORDINATES");
    let r = mutated_refusal(|d| {
        d.remove_field("coordinates");
    });
    assert_eq!(r.code, "MGIN-COORDINATES");
}

#[test]
fn fps_refusals() {
    let r = mutated_refusal(|d| set(d, "fps", Value::Float(0.5)));
    assert_eq!(r.code, "MGIN-FPS");
    let r = mutated_refusal(|d| set(d, "fps", Value::Float(240.5)));
    assert_eq!(r.code, "MGIN-FPS");
    let r = mutated_refusal(|d| set(d, "fps", Value::Str("24".to_string())));
    assert_eq!(r.code, "MGIN-FPS");
    // A rate with float noise has no exact small-denominator
    // rational: refused rather than retimed.
    let r = mutated_refusal(|d| set(d, "fps", Value::Float(29.97 + 1e-12)));
    assert_eq!(r.code, "MGIN-FPS-RATIONAL");
}

#[test]
fn rest_refusals() {
    // Collapsed segment: left_hip rest moved onto the pelvis rest.
    let r = mutated_refusal(|d| {
        let rest = field_mut(d, "rest_joints").clone();
        if let Value::Arr(items) = rest {
            let pelvis = items[0].clone();
            let rest_mut = field_mut(d, "rest_joints");
            *item_mut(rest_mut, 1) = pelvis;
        }
    });
    assert_eq!(r.code, "MGIN-REST");
    // Non-numeric rest component.
    let r = mutated_refusal(|d| {
        let rest = field_mut(d, "rest_joints");
        let joint = item_mut(rest, 4);
        *item_mut(joint, 0) = Value::Str("x".to_string());
    });
    assert_eq!(r.code, "MGIN-REST");
    // 21 rest positions.
    let r = mutated_refusal(|d| {
        let rest = field_mut(d, "rest_joints").clone();
        if let Value::Arr(mut items) = rest {
            items.pop();
            set(d, "rest_joints", Value::Arr(items));
        }
    });
    assert_eq!(r.code, "MGIN-REST");
}

#[test]
fn track_refusals() {
    // Unknown track key.
    let r = mutated_refusal(|d| {
        let tracks = field_mut(d, "tracks");
        if let Value::Obj(fields) = tracks {
            fields.push(("mocap".to_string(), Value::Obj(vec![])));
        }
    });
    assert_eq!(r.code, "MGIN-TRACKS");
    // No world track.
    let r = mutated_refusal(|d| {
        let tracks = field_mut(d, "tracks");
        tracks.remove_field("world");
    });
    assert_eq!(r.code, "MGIN-TRACKS");
    // Empty tracks.
    let r = mutated_refusal(|d| set(d, "tracks", Value::Obj(vec![])));
    assert_eq!(r.code, "MGIN-TRACKS");
    // A camera track: refused by its own name, never guessed at.
    let r = mutated_refusal(|d| {
        let tracks = field_mut(d, "tracks");
        if let Value::Obj(fields) = tracks {
            fields.push(("camera".to_string(), Value::Obj(vec![])));
        }
    });
    assert_eq!(r.code, "MGIN-CAMERA-TRACK");
    // A top-level camera block: same discipline.
    let r = mutated_refusal(|d| {
        if let Value::Obj(fields) = d {
            fields.push((
                "camera".to_string(),
                Value::obj(vec![
                    ("width", Value::Int(1920)),
                    ("height", Value::Int(1080)),
                    ("fx", Value::Float(1000.0)),
                    ("fy", Value::Float(1000.0)),
                    ("cx", Value::Float(960.0)),
                    ("cy", Value::Float(540.0)),
                ]),
            ));
        }
    });
    assert_eq!(r.code, "MGIN-CAMERA-BLOCK");
}

#[test]
fn frame_and_quaternion_refusals() {
    // One frame only.
    let r = mutated_refusal(|d| {
        let world = field_mut(field_mut(d, "tracks"), "world").clone();
        let mut w = world;
        let rotations = field_mut(&mut w, "rotations").clone();
        let roots = field_mut(&mut w, "root_positions").clone();
        if let (Value::Arr(mut r1), Value::Arr(mut r2)) = (rotations, roots) {
            r1.truncate(1);
            r2.truncate(1);
            let world_mut = field_mut(field_mut(d, "tracks"), "world");
            set(world_mut, "rotations", Value::Arr(r1));
            set(world_mut, "root_positions", Value::Arr(r2));
        }
    });
    assert_eq!(r.code, "MGIN-FRAMES");
    // Root positions shorter than rotations.
    let r = mutated_refusal(|d| {
        let world = field_mut(field_mut(d, "tracks"), "world");
        let roots = field_mut(world, "root_positions").clone();
        if let Value::Arr(mut items) = roots {
            items.pop();
            let world = field_mut(field_mut(d, "tracks"), "world");
            set(world, "root_positions", Value::Arr(items));
        }
    });
    assert_eq!(r.code, "MGIN-FRAMES");
    // A quaternion scaled off unit norm.
    let r = mutated_refusal(|d| {
        let world = field_mut(field_mut(d, "tracks"), "world");
        let rotations = field_mut(world, "rotations");
        let frame0 = item_mut(rotations, 0);
        let joint0 = item_mut(frame0, 0);
        *item_mut(joint0, 0) = Value::Float(1.5);
    });
    assert_eq!(r.code, "MGIN-QUATERNION");
    // A zero quaternion.
    let r = mutated_refusal(|d| {
        let world = field_mut(field_mut(d, "tracks"), "world");
        let rotations = field_mut(world, "rotations");
        let frame0 = item_mut(rotations, 0);
        *item_mut(frame0, 5) = Value::Arr(vec![
            Value::Float(0.0),
            Value::Float(0.0),
            Value::Float(0.0),
            Value::Float(0.0),
        ]);
    });
    assert_eq!(r.code, "MGIN-QUATERNION");
    // A three-component quaternion.
    let r = mutated_refusal(|d| {
        let world = field_mut(field_mut(d, "tracks"), "world");
        let rotations = field_mut(world, "rotations");
        let frame0 = item_mut(rotations, 0);
        *item_mut(frame0, 5) = Value::Arr(vec![
            Value::Float(1.0),
            Value::Float(0.0),
            Value::Float(0.0),
        ]);
    });
    assert_eq!(r.code, "MGIN-QUATERNION");
}

#[test]
fn provenance_refusals() {
    // Provenance present but not an object.
    let r = mutated_refusal(|d| set(d, "provenance", Value::Str("tampered".to_string())));
    assert_eq!(r.code, "MGIN-PROVENANCE-TYPE");
}

#[test]
fn manifest_tampering_refusals() {
    let manifest = fixture_bytes("manifest.json");
    let wave = fixture_bytes("wave.json");
    // One byte flipped in the action file: the pin no longer matches.
    let mut tampered = wave.clone();
    let mid = tampered.len() / 2;
    tampered[mid] ^= 0x01;
    let r = verify_manifest(&manifest, "wave.json", &tampered).expect_err("tamper refused");
    assert_eq!(r.code, "MGIN-PROVENANCE-HASH");
    // No entry for the file.
    let r = verify_manifest(&manifest, "cartwheel.json", &wave).expect_err("missing refused");
    assert_eq!(r.code, "MGIN-MANIFEST-MISSING");
    // Approval revoked in the manifest.
    let text = String::from_utf8(manifest).expect("utf8");
    let mut mdoc = parse(&text).expect("manifest parses");
    let actions = field_mut(&mut mdoc, "actions");
    let wave_entry = field_mut(actions, "wave");
    set(wave_entry, "approved", Value::Bool(false));
    let r = verify_manifest(to_d_json(&mdoc).as_bytes(), "wave.json", &wave)
        .expect_err("unapproved refused");
    assert_eq!(r.code, "MGIN-MANIFEST-UNAPPROVED");
    // Wrong manifest schema.
    let mut mdoc2 = parse(&String::from_utf8(fixture_bytes("manifest.json")).expect("utf8"))
        .expect("manifest parses");
    set(
        &mut mdoc2,
        "schema",
        Value::Str("avl.something-else".to_string()),
    );
    let r = verify_manifest(to_d_json(&mdoc2).as_bytes(), "wave.json", &wave)
        .expect_err("schema refused");
    assert_eq!(r.code, "MGIN-MANIFEST-SCHEMA");
}

#[test]
fn raw_text_refusals() {
    let text = String::from_utf8(fixture_bytes("wave.json")).expect("utf8");
    // Truncated mid-document.
    assert_eq!(raw_refusal(&text[..500]).code, "MGIN-NOT-JSON");
    // Trailing garbage.
    assert_eq!(raw_refusal(&format!("{text} x")).code, "MGIN-NOT-JSON");
    // Empty input.
    assert_eq!(raw_refusal("").code, "MGIN-NOT-JSON");
    // NaN is not JSON.
    let nan = text.replacen("\"fps\":24.0", "\"fps\":NaN", 1);
    assert_eq!(raw_refusal(&nan).code, "MGIN-NOT-JSON");
    // An overflowing fps literal: refused (parse or finite check).
    let big = text.replacen("\"fps\":24.0", "\"fps\":1e999", 1);
    let code = raw_refusal(&big).code;
    assert!(code == "MGIN-NOT-JSON" || code == "MGIN-FPS", "got {code}");
    // Duplicate object keys are refused by the parser.
    let r = raw_refusal("{\"schema\":\"avl.motion.v1\",\"schema\":\"avl.motion.v1\"}");
    assert_eq!(r.code, "MGIN-NOT-JSON");
    assert!(r.message.contains("duplicate"), "message: {}", r.message);
    // Nesting past the parser's depth cap is refused, not crashed.
    let deep = format!("{}{}", "[".repeat(500), "]".repeat(500));
    let r = raw_refusal(&deep);
    assert_eq!(r.code, "MGIN-NOT-JSON");
    assert!(r.message.contains("nesting"), "message: {}", r.message);
    // A root that is not an object.
    assert_eq!(raw_refusal("[1,2,3]").code, "MGIN-NOT-OBJECT");
}

#[test]
fn unknown_top_level_keys_are_reported_not_dropped() {
    let mut doc = wave_value();
    if let Value::Obj(fields) = &mut doc {
        fields.push((
            "route_calibration".to_string(),
            Value::obj(vec![("kind", Value::Str("example".to_string()))]),
        ));
    }
    let parsed = parse_motion(to_d_json(&doc).as_bytes()).expect("extras do not refuse");
    assert_eq!(parsed.extra_top_level_keys, ["route_calibration"]);
    let out = motiongen_importer::emit::convert(&parsed, "wave");
    assert!(
        out.report
            .notes
            .iter()
            .any(|n| n.contains("route_calibration")),
        "the report must name the uncarried key"
    );
}
