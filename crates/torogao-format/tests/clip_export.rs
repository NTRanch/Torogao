//! H4 (G-8) battery for the gated clip exporters.
//!
//! Half validation (the exporters work, and the round-trip
//! gate reconciles), half adversarial (malformed clips are
//! refused by name, losses are named with magnitudes, and a
//! tampered loss report fails reconciliation).

use serde_json::{Value, json};
use torogao_format::clip_export::{
    export_gltf, export_unity_humanoid, humanoid_bone_names, humanoid_muscles, parse_skeleton,
    skeleton_from_glb, verify_gltf, verify_unity_humanoid,
};

const RIG: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn skeleton() -> torogao_format::clip_export::Skeleton {
    parse_skeleton(
        json!({
            "format": "torogao-export-skeleton/1",
            "height_m": 1.6,
            "nodes": [
                {"name": "Hips", "parent": null, "translation": [0.0, 0.95, 0.0]},
                {"name": "Spine", "parent": 0},
                {"name": "LeftUpperArm", "parent": 1},
                {"name": "Hair1", "parent": 1},
                {"name": "Face", "parent": 1, "morph_names": ["Fac_EyeBlink_L", "Fac_MouthSmile"]},
            ],
        })
        .to_string()
        .as_bytes(),
    )
    .expect("fixture skeleton parses")
}

fn clip(name: &str, channels: Value) -> Vec<u8> {
    json!({
        "format": "torogao-motion-clip/2",
        "name": name,
        "rig": RIG,
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 48},
        "loop": null,
        "channels": channels,
        "op_log": [{"seq": 0, "actor": "agent", "session": "g8-tests", "op": "author fixture"}],
    })
    .to_string()
    .into_bytes()
}

fn qx(degrees: f64) -> [f64; 4] {
    let half = degrees.to_radians() / 2.0;
    [half.sin(), 0.0, 0.0, half.cos()]
}

fn joint(name: &str, property: &str, keys: Value) -> Value {
    json!({"target": {"kind": "joint", "name": name, "property": property}, "keys": keys})
}

fn key(frame: i64, interp: &str, value: Value) -> Value {
    json!({"frame": frame, "interp": interp, "value": value})
}

// ----------------------------------------------------------
// Validation

#[test]
fn gltf_step_translation_is_lossless_and_reconciles() {
    let bytes = clip(
        "step-move",
        json!([joint(
            "Spine",
            "translation",
            json!([
                key(0, "step", json!([0.5, -0.25, 1.0])),
                key(24, "step", json!([1.0, 0.5, -0.5])),
                key(48, "step", json!([1.0, 0.5, -0.5])),
            ]),
        )]),
    );
    let export = export_gltf(&bytes, &skeleton()).expect("export succeeds");
    let entry = export
        .report
        .entry("joint", "Spine", "translation")
        .expect("ledger entry exists");
    assert_eq!(entry.disposition, "exported");
    assert_eq!(entry.predicted_max_delta, 0.0, "step f32-exact values are lossless");
    let measured = verify_gltf(&bytes, &skeleton(), &export.glb, &export.report).expect("round-trip reconciles");
    assert_eq!(measured[0].1, 0.0);
}

#[test]
fn gltf_cubic_rotation_uses_cubicspline_and_reconciles() {
    let bytes = clip(
        "cubic-sway",
        json!([joint(
            "Spine",
            "rotation",
            json!([
                {"frame": 0, "interp": "cubic", "value": qx(0.0), "out_tangent": [0.004, 0.0, 0.0, 0.0]},
                {"frame": 24, "interp": "cubic", "value": qx(10.0), "in_tangent": [0.004, 0.0, 0.0, 0.0], "out_tangent": [0.004, 0.0, 0.0, 0.0]},
                {"frame": 48, "interp": "step", "value": qx(20.0), "in_tangent": [0.004, 0.0, 0.0, 0.0]},
            ]),
        )]),
    );
    let export = export_gltf(&bytes, &skeleton()).expect("export succeeds");
    let text = String::from_utf8_lossy(&export.glb).into_owned();
    assert!(text.contains("CUBICSPLINE"), "cubic channels keep their tangents via CUBICSPLINE");
    let entry = export.report.entry("joint", "Spine", "rotation").expect("entry");
    assert!(
        entry.losses.iter().any(|l| l.kind == "tangent_f32_quantisation" || l.kind == "f32_quantisation"),
        "quantisation is named: {:?}",
        entry.losses
    );
    let measured = verify_gltf(&bytes, &skeleton(), &export.glb, &export.report).expect("reconciles");
    assert!(measured[0].1 < 1e-4, "cubic round-trip delta is tiny: {}", measured[0].1);
}

#[test]
fn gltf_morph_weights_resample_is_named_and_reconciles() {
    let bytes = clip(
        "face",
        json!([
            {"target": {"kind": "morph", "name": "Fac_EyeBlink_L", "property": "weight"},
             "keys": [key(0, "linear", json!(0.0)), key(48, "step", json!(1.0))]},
            {"target": {"kind": "morph", "name": "Fac_MouthSmile", "property": "weight"},
             "keys": [key(0, "step", json!(0.25)), key(24, "step", json!(0.625)), key(48, "step", json!(0.625))]},
        ]),
    );
    let export = export_gltf(&bytes, &skeleton()).expect("export succeeds");
    for name in ["Fac_EyeBlink_L", "Fac_MouthSmile"] {
        let entry = export.report.entry("morph", name, "weight").expect("entry");
        assert_eq!(entry.disposition, "exported");
        assert!(
            entry.losses.iter().any(|l| l.kind == "weights_resampled"),
            "{name} names the union resample: {:?}",
            entry.losses
        );
    }
    verify_gltf(&bytes, &skeleton(), &export.glb, &export.report).expect("reconciles");
}

#[test]
fn gltf_skeleton_round_trips_through_the_glb() {
    let bytes = clip(
        "step-move",
        json!([joint(
            "Spine",
            "translation",
            json!([key(0, "step", json!([0.0, 0.0, 0.0])), key(48, "step", json!([0.0, 0.0, 0.0]))]),
        )]),
    );
    let export = export_gltf(&bytes, &skeleton()).expect("export succeeds");
    let back = skeleton_from_glb(&export.glb).expect("skeleton reads back");
    assert_eq!(back.nodes.len(), 5);
    assert_eq!(back.nodes[4].morph_names, vec!["Fac_EyeBlink_L", "Fac_MouthSmile"]);
    assert_eq!(back.nodes[2].parent, Some(1));
    assert_eq!(back.nodes[0].translation, [0.0, 0.95, 0.0]);
}

#[test]
fn unity_muscle_round_trip_reconciles() {
    let bytes = clip(
        "arm-wave",
        json!([joint(
            "LeftUpperArm",
            "rotation",
            json!([
                key(0, "linear", json!(qx(0.0))),
                key(24, "linear", json!(qx(30.0))),
                key(48, "step", json!(qx(10.0))),
            ]),
        )]),
    );
    let export = export_unity_humanoid(&bytes, &skeleton()).expect("export succeeds");
    let curves = export.document["curves"].as_array().expect("curves");
    assert!(curves.iter().any(|c| c["name"] == "Left Upper Arm Front-Back"), "muscle curve named");
    let entry = export.report.entry("joint", "LeftUpperArm", "rotation").expect("entry");
    assert_eq!(entry.disposition, "exported");
    let measured =
        verify_unity_humanoid(&bytes, &skeleton(), &export.document, &export.report).expect("reconciles");
    assert!(measured[0].1 < 0.02, "muscle round-trip delta small: {}", measured[0].1);
}

#[test]
fn unity_hips_root_motion_reconciles() {
    let bytes = clip(
        "root",
        json!([
            joint("Hips", "translation", json!([
                key(0, "linear", json!([0.0, 0.95, 0.0])),
                key(48, "step", json!([0.5, 0.9, 0.25])),
            ])),
            joint("Hips", "rotation", json!([
                key(0, "linear", json!(qx(0.0))),
                key(48, "step", json!(qx(15.0))),
            ])),
        ]),
    );
    let export = export_unity_humanoid(&bytes, &skeleton()).expect("export succeeds");
    let curves = export.document["curves"].as_array().expect("curves");
    for name in ["RootT.x", "RootT.y", "RootT.z", "RootQ.x", "RootQ.w"] {
        assert!(curves.iter().any(|c| c["name"] == name), "curve {name} present");
    }
    verify_unity_humanoid(&bytes, &skeleton(), &export.document, &export.report).expect("reconciles");
}

#[test]
fn unity_blendshape_curves_and_parameter_drop() {
    let bytes = clip(
        "face-param",
        json!([
            {"target": {"kind": "morph", "name": "Fac_MouthSmile", "property": "weight"},
             "keys": [key(0, "linear", json!(0.0)), key(48, "step", json!(0.5))]},
            {"target": {"kind": "parameter", "name": "Desire", "property": "value"},
             "keys": [key(0, "linear", json!(0.0)), key(48, "step", json!(1.0))]},
        ]),
    );
    let unity = export_unity_humanoid(&bytes, &skeleton()).expect("unity export succeeds");
    let curves = unity.document["curves"].as_array().expect("curves");
    let smile = curves.iter().find(|c| c["name"] == "blendShape.Fac_MouthSmile").expect("blendshape curve");
    assert_eq!(smile["keys"][1][1], 50.0, "weights rescale to the Unity 0..100 convention");
    let param = unity.report.entry("parameter", "Desire", "value").expect("parameter entry");
    assert_eq!(param.disposition, "dropped");
    verify_unity_humanoid(&bytes, &skeleton(), &unity.document, &unity.report).expect("reconciles");

    let gltf = export_gltf(&bytes, &skeleton()).expect("gltf export succeeds");
    let param = gltf.report.entry("parameter", "Desire", "value").expect("parameter entry");
    assert_eq!(param.disposition, "dropped");
    assert!(param.losses.iter().any(|l| l.kind == "channel_dropped"));
    verify_gltf(&bytes, &skeleton(), &gltf.glb, &gltf.report).expect("gltf reconciles");
}

#[test]
fn humanoid_table_covers_the_55_bone_standard_set() {
    let names = humanoid_bone_names();
    assert_eq!(names.len(), 55, "the census's 51–55 mapped bones top out at the 55-bone set");
    for name in &names {
        if *name == "Hips" {
            continue; // Hips maps to RootT/RootQ, not muscles
        }
        let muscles = humanoid_muscles(name).unwrap_or_else(|| panic!("{name} has a muscle mapping"));
        assert!(!muscles.is_empty(), "{name} maps at least one muscle");
    }
    assert!(humanoid_muscles("Hair1").is_none(), "aux bones are not Humanoid bones");
}

// ----------------------------------------------------------
// Adversarial

#[test]
fn malformed_float_frame_is_refused_by_name() {
    let mut doc: Value = serde_json::from_slice(&clip("bad", json!([joint(
        "Spine",
        "translation",
        json!([key(0, "step", json!([0.0, 0.0, 0.0])), key(48, "step", json!([0.0, 0.0, 0.0]))]),
    )]))).expect("json");
    doc["channels"][0]["keys"][1]["frame"] = json!(48.0);
    let bytes = doc.to_string().into_bytes();
    let error = export_gltf(&bytes, &skeleton()).expect_err("float frame must refuse");
    assert_eq!(error.code(), "TG-CLIP-FLOAT-FRAME", "{error}");
    let error = export_unity_humanoid(&bytes, &skeleton()).expect_err("float frame must refuse");
    assert_eq!(error.code(), "TG-CLIP-FLOAT-FRAME", "{error}");
}

#[test]
fn freeze_mismatch_is_refused_by_name() {
    let mut doc: Value = serde_json::from_slice(&clip("bad", json!([joint(
        "Spine",
        "translation",
        json!([key(0, "step", json!([0.0, 0.0, 0.0])), key(48, "step", json!([0.0, 0.0, 0.0]))]),
    )]))).expect("json");
    doc["freeze"] = json!({
        "band": "tier2-1e-6",
        "compiler": "test",
        "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
    });
    let bytes = doc.to_string().into_bytes();
    let error = export_gltf(&bytes, &skeleton()).expect_err("freeze mismatch must refuse");
    assert_eq!(error.code(), "TG-CLIP-FREEZE-MISMATCH", "{error}");
}

#[test]
fn unknown_joint_is_refused_not_dropped() {
    let bytes = clip(
        "ghost",
        json!([joint(
            "NoSuchBone",
            "rotation",
            json!([key(0, "step", json!(qx(0.0))), key(48, "step", json!(qx(5.0)))])
        )]),
    );
    let error = export_gltf(&bytes, &skeleton()).expect_err("unknown joint must refuse");
    assert_eq!(error.code(), "TG-EXPORT-UNKNOWN-NODE", "{error}");
    let error = export_unity_humanoid(&bytes, &skeleton()).expect_err("unknown joint must refuse");
    assert_eq!(error.code(), "TG-EXPORT-UNKNOWN-NODE", "{error}");
}

#[test]
fn mixed_interp_linearisation_is_named_with_magnitude_and_reconciles() {
    let bytes = clip(
        "mixed",
        json!([joint(
            "Spine",
            "translation",
            json!([
                {"frame": 0, "interp": "cubic", "value": [0.0, 0.0, 0.0], "out_tangent": [2.0, 0.0, 0.0]},
                {"frame": 24, "interp": "linear", "value": [1.0, 0.0, 0.0], "in_tangent": [0.0, 0.0, 0.0]},
                key(48, "step", json!([1.0, 0.0, 0.0])),
            ]),
        )]),
    );
    let export = export_gltf(&bytes, &skeleton()).expect("export succeeds");
    let entry = export.report.entry("joint", "Spine", "translation").expect("entry");
    let linearised = entry
        .losses
        .iter()
        .find(|l| l.kind == "interpolation_linearised")
        .expect("linearisation is named");
    assert!(linearised.magnitude > 1.0, "the named magnitude is the real one: {}", linearised.magnitude);
    let measured = verify_gltf(&bytes, &skeleton(), &export.glb, &export.report).expect("reconciles");
    assert!(measured[0].1 > 1.0, "the measured loss is real: {}", measured[0].1);
}

#[test]
fn muscle_clamp_is_named_in_degrees_and_reconciles() {
    let bytes = clip(
        "overreach",
        json!([joint(
            "LeftUpperArm",
            "rotation",
            json!([
                key(0, "linear", json!(qx(0.0))),
                key(48, "step", json!(qx(170.0))),
            ]),
        )]),
    );
    let export = export_unity_humanoid(&bytes, &skeleton()).expect("export succeeds");
    let entry = export.report.entry("joint", "LeftUpperArm", "rotation").expect("entry");
    let clamp = entry.losses.iter().find(|l| l.kind == "muscle_clamp").expect("clamp is named");
    assert_eq!(clamp.unit, "degrees");
    assert!((clamp.magnitude - 80.0).abs() < 1.0, "170° against a 90° limit clamps 80°: {}", clamp.magnitude);
    let measured =
        verify_unity_humanoid(&bytes, &skeleton(), &export.document, &export.report).expect("reconciles");
    assert!(measured[0].1 > 0.05, "the clamped loss is measurable: {}", measured[0].1);
}

#[test]
fn tampered_loss_report_fails_reconciliation() {
    let bytes = clip(
        "mixed",
        json!([joint(
            "Spine",
            "translation",
            json!([
                {"frame": 0, "interp": "cubic", "value": [0.0, 0.0, 0.0], "out_tangent": [2.0, 0.0, 0.0]},
                {"frame": 24, "interp": "linear", "value": [1.0, 0.0, 0.0], "in_tangent": [0.0, 0.0, 0.0]},
                key(48, "step", json!([1.0, 0.0, 0.0])),
            ]),
        )]),
    );
    let export = export_gltf(&bytes, &skeleton()).expect("export succeeds");
    let mut report = export.report.clone();
    report.channels[0].predicted_max_delta = 0.0; // the lie
    let error = verify_gltf(&bytes, &skeleton(), &export.glb, &report)
        .expect_err("an understating report must fail");
    assert_eq!(error.code(), "TG-EXPORT-RECONCILE-UNDERSTATED", "{error}");

    let mut report = export.report.clone();
    report.channels.clear(); // the omission
    let error = verify_gltf(&bytes, &skeleton(), &export.glb, &report)
        .expect_err("a report missing the channel must fail");
    assert!(
        ["TG-EXPORT-RECONCILE-MISSING", "TG-EXPORT-RECONCILE-UNREPORTED"].contains(&error.code()),
        "{error}"
    );
}

// ----------------------------------------------------------
// Accessor-bounds spec leg (the Bevy-refusal cure)
//
// The verdict lane found Bevy's spec-strict loader refusing
// every morph-carrying export: the synthetic dummy mesh's
// POSITION accessor carried no min/max. The exporter now
// emits recomputed bounds on every accessor, and
// verify_gltf runs an independent leg that requires bounds
// where the spec does and checks the rest for correctness.

fn glb_json(glb: &[u8]) -> Value {
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&glb[20..20 + json_len]).expect("GLB JSON chunk parses")
}

fn rebuild_glb(gltf: &Value, glb: &[u8]) -> Vec<u8> {
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let bin_chunk = &glb[20 + json_len..]; // BIN chunk header + payload, reused as-is
    let mut json_bytes = serde_json::to_vec(gltf).expect("modified JSON serialises");
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + bin_chunk.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(bin_chunk);
    out
}

fn morph_clip() -> Vec<u8> {
    clip(
        "face",
        json!([
            {"target": {"kind": "morph", "name": "Fac_EyeBlink_L", "property": "weight"},
             "keys": [key(0, "linear", json!(0.0)), key(48, "step", json!(1.0))]},
        ]),
    )
}

#[test]
fn gltf_dummy_position_accessor_carries_spec_bounds() {
    let bytes = morph_clip();
    let export = export_gltf(&bytes, &skeleton()).expect("export succeeds");
    let gltf = glb_json(&export.glb);
    let position = gltf["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
        .as_u64()
        .expect("dummy mesh has a POSITION accessor") as usize;
    let accessor = &gltf["accessors"][position];
    assert_eq!(accessor["min"], json!([0.0, 0.0, 0.0]), "dummy triangle min, from the data");
    assert_eq!(accessor["max"], json!([1.0, 1.0, 0.0]), "dummy triangle max, from the data");
    // The exporter's guarantee is file-wide: every accessor
    // it writes carries bounds recomputed from its data.
    for (i, accessor) in gltf["accessors"].as_array().expect("accessors").iter().enumerate() {
        assert!(accessor["min"].is_array() && accessor["max"].is_array(), "accessor {i} carries bounds");
    }
    verify_gltf(&bytes, &skeleton(), &export.glb, &export.report).expect("spec leg passes on the export");
}

#[test]
fn gltf_missing_position_bounds_fail_the_spec_leg() {
    let bytes = morph_clip();
    let export = export_gltf(&bytes, &skeleton()).expect("export succeeds");
    let mut gltf = glb_json(&export.glb);
    let position = gltf["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
        .as_u64()
        .expect("POSITION accessor") as usize;
    // Strip the bounds: the file the pre-cure exporter wrote.
    gltf["accessors"][position].as_object_mut().expect("accessor object").remove("min");
    gltf["accessors"][position].as_object_mut().expect("accessor object").remove("max");
    let tampered = rebuild_glb(&gltf, &export.glb);
    let error = verify_gltf(&bytes, &skeleton(), &tampered, &export.report)
        .expect_err("a bare POSITION accessor must fail the spec leg");
    assert_eq!(error.code(), "TG-EXPORT-GLB-SPEC-BOUNDS", "{error}");
}

#[test]
fn gltf_wrong_bounds_fail_the_spec_leg() {
    let bytes = morph_clip();
    let export = export_gltf(&bytes, &skeleton()).expect("export succeeds");
    // A POSITION bound that lies about the data.
    let mut gltf = glb_json(&export.glb);
    let position = gltf["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
        .as_u64()
        .expect("POSITION accessor") as usize;
    gltf["accessors"][position]["max"] = json!([9.0, 9.0, 9.0]);
    let tampered = rebuild_glb(&gltf, &export.glb);
    let error = verify_gltf(&bytes, &skeleton(), &tampered, &export.report)
        .expect_err("a wrong POSITION bound must fail the spec leg");
    assert_eq!(error.code(), "TG-EXPORT-GLB-SPEC-BOUNDS-WRONG", "{error}");
    // An animation-input bound that lies about the data.
    let mut gltf = glb_json(&export.glb);
    let input = gltf["animations"][0]["samplers"][0]["input"]
        .as_u64()
        .expect("sampler input accessor") as usize;
    gltf["accessors"][input]["max"] = json!([123.0]);
    let tampered = rebuild_glb(&gltf, &export.glb);
    let error = verify_gltf(&bytes, &skeleton(), &tampered, &export.report)
        .expect_err("a wrong time bound must fail the spec leg");
    assert_eq!(error.code(), "TG-EXPORT-GLB-SPEC-BOUNDS-WRONG", "{error}");
}

#[test]
fn aux_bone_is_dropped_by_name_in_unity_but_exported_in_gltf() {
    let bytes = clip(
        "hair-sway",
        json!([joint(
            "Hair1",
            "rotation",
            json!([
                key(0, "linear", json!(qx(0.0))),
                key(48, "step", json!(qx(25.0))),
            ]),
        )]),
    );
    let unity = export_unity_humanoid(&bytes, &skeleton()).expect("unity export succeeds");
    let entry = unity.report.entry("joint", "Hair1", "rotation").expect("entry");
    assert_eq!(entry.disposition, "dropped");
    assert!(entry.losses.iter().any(|l| l.kind == "channel_dropped"));
    verify_unity_humanoid(&bytes, &skeleton(), &unity.document, &unity.report).expect("reconciles");

    let gltf = export_gltf(&bytes, &skeleton()).expect("gltf export succeeds");
    let entry = gltf.report.entry("joint", "Hair1", "rotation").expect("entry");
    assert_eq!(entry.disposition, "exported", "glTF carries aux bones fine");
    verify_gltf(&bytes, &skeleton(), &gltf.glb, &gltf.report).expect("reconciles");
}
