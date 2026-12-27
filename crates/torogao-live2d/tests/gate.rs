//! Gate tests for torogao-live2d: the fixture rig (the same
//! shape the estate's writer evidence uses — 2 parts, 3
//! parameters, 2 drawables, one drawable bound by two
//! parameters into a 3×2 keyform grid) goes spec → moc3 →
//! reader → evaluator → rasterizer, and the refusal legs
//! (deformers, keyform-product mismatch, non-empty output,
//! truncated binary) refuse by name.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};
use torogao_live2d::eval::evaluate;
use torogao_live2d::render::{Texture, render};
use torogao_live2d::write::write_model_set;
use torogao_live2d::{Moc3, Model, Spec};

fn quad(x: f32, y: f32, w: f32, h: f32) -> Vec<f32> {
    vec![x, y, x + w, y, x + w, y + h, x, y + h]
}

fn keyform(positions: Vec<f32>, opacity: f32, draw_order: f32) -> Value {
    json!({"positions": positions, "opacity": opacity, "draw_order": draw_order})
}

/// The fixture spec: ArtMeshEye is bound by ParamAngleX
/// (3 keys) and ParamEyeLOpen (2 keys) into 6 keyforms whose
/// quads march +0.25 in x per step, so a ParamAngleX sweep
/// moves the eye measurably; ArtMeshBody is unbound.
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

fn temp_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("torogao-live2d-gate-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// A deterministic test texture: opaque, left half red,
/// right half blue, so UV orientation shows in the frame.
fn write_test_texture(dir: &std::path::Path) {
    let texture_dir = dir.join("FixtureRig.1024");
    std::fs::create_dir_all(&texture_dir).expect("texture dir");
    let mut pixels = Vec::new();
    for _y in 0..64 {
        for x in 0..64 {
            if x < 32 {
                pixels.extend_from_slice(&[255, 0, 0, 255]);
            } else {
                pixels.extend_from_slice(&[0, 0, 255, 255]);
            }
        }
    }
    let image = image::RgbaImage::from_raw(64, 64, pixels).expect("texture image");
    image
        .save(texture_dir.join("texture_00.png"))
        .expect("texture png");
}

#[test]
fn round_trip_spec_write_read_evaluate_render() {
    let dir = temp_dir("round-trip");
    let spec = Spec::from_json(&fixture_spec()).expect("spec parses");
    spec.validate().expect("spec validates");
    let written = write_model_set(&spec, &dir).expect("model set writes");
    assert!(written.iter().any(|(name, _)| name == "FixtureRig.moc3"));
    write_test_texture(&dir);

    // Reader agreement with the spec, field by field where
    // the gate depends on it.
    let model = Model::load_dir(&dir).expect("model loads");
    assert_eq!(model.moc3.parts.len(), 2);
    assert_eq!(model.moc3.parameters.len(), 3);
    assert_eq!(model.moc3.drawables.len(), 2);
    assert_eq!(model.moc3.bindings.len(), 2);
    assert_eq!(model.moc3.draw_order_groups.len(), 1);
    assert_eq!(model.eye_blink, vec!["ParamEyeLOpen".to_string()]);
    let eye = &model.moc3.drawables[0];
    assert_eq!(eye.keyforms.len(), 6);
    assert_eq!(eye.keyforms[5].positions, quad(0.75, 0.25, 0.25, 0.125));
    // Keys are in the file (entries 75/77): both bindings
    // carry their authored keys.
    assert_eq!(model.moc3.bindings[0].keys, Some(vec![-30.0, 0.0, 30.0]));
    assert_eq!(model.moc3.bindings[1].keys, Some(vec![0.0, 1.0]));

    // Evaluation: defaults sit at keyform grid (AngleX key
    // 0.0 → segment midpoint weight, EyeLOpen 1.0 → key 1).
    let defaults = evaluate(&model.moc3, &BTreeMap::new());
    assert_eq!(defaults.applied_bindings, 2);
    assert!(defaults.unapplied_bindings.is_empty());
    let mut sweep = BTreeMap::new();
    sweep.insert("ParamAngleX".to_string(), 30.0);
    let posed = evaluate(&model.moc3, &sweep);
    let displacement = defaults.max_displacement(&posed);
    assert!(
        displacement >= 0.5,
        "ParamAngleX sweep must move the eye measurably, moved {displacement}"
    );

    // Render: non-blank, deterministic, and the sweep shows.
    let textures =
        vec![Texture::load(&dir.join("FixtureRig.1024/texture_00.png")).expect("texture")];
    let frame = render(&model.moc3, &defaults, &textures, 256, 256).expect("render");
    let twin = render(&model.moc3, &defaults, &textures, 256, 256).expect("render twin");
    assert!(frame.non_blank() > 1_000, "frame must not be blank");
    assert_eq!(frame.pixels, twin.pixels, "twin renders must be identical");
    let posed_frame = render(&model.moc3, &posed, &textures, 256, 256).expect("posed render");
    assert_ne!(
        frame.frame_hash(),
        posed_frame.frame_hash(),
        "the sweep must change the frame"
    );
}

#[test]
fn edit_then_emit_changes_the_recovered_model() {
    let dir = temp_dir("edit");
    let mut spec = Spec::from_json(&fixture_spec()).expect("spec parses");
    let edits = json!([
        {"op": "set_binding_keys", "parameter": 0, "drawable": 0, "keys": [-30.0, 15.0, 30.0]},
        {"op": "set_keyform_positions", "drawable": 0, "keyform": 5,
         "positions": quad(0.9, 0.25, 0.25, 0.125)},
        {"op": "set_parameter_default", "parameter": 0, "default": 15.0},
    ]);
    spec.apply_edits(&edits).expect("edits apply");
    write_model_set(&spec, &dir).expect("model set writes");
    let bytes = std::fs::read(dir.join("FixtureRig.moc3")).expect("moc3");
    let moc3 = Moc3::parse(&bytes).expect("edited moc3 parses");
    assert_eq!(moc3.bindings[0].keys, Some(vec![-30.0, 15.0, 30.0]));
    assert_eq!(
        moc3.drawables[0].keyforms[5].positions,
        quad(0.9, 0.25, 0.25, 0.125)
    );
    assert_eq!(moc3.parameters[0].default, 15.0);
}

#[test]
fn deformer_spec_is_refused_by_name() {
    let mut value = fixture_spec();
    value["deformers"] = json!([{"id": "WarpRoot", "type": "warp"}]);
    let spec = Spec::from_json(&value).expect("spec parses");
    let error = spec.validate().expect_err("deformers must refuse");
    assert!(
        error.message.contains("deformers"),
        "refusal must name deformers: {error}"
    );
}

#[test]
fn keyform_product_mismatch_is_refused() {
    let mut value = fixture_spec();
    // Drop one keyform: 5 supplied, bindings require 3 × 2.
    value["drawables"][0]["keyforms"]
        .as_array_mut()
        .expect("keyforms array")
        .pop();
    let spec = Spec::from_json(&value).expect("spec parses");
    let error = spec.validate().expect_err("mismatch must refuse");
    assert!(
        error.message.contains("keyforms"),
        "refusal must name the keyform count: {error}"
    );
}

#[test]
fn non_empty_output_dir_is_refused() {
    let dir = temp_dir("non-empty");
    std::fs::write(dir.join("occupant.txt"), b"here first").expect("occupant");
    let spec = Spec::from_json(&fixture_spec()).expect("spec parses");
    let error = write_model_set(&spec, &dir).expect_err("non-empty dir must refuse");
    assert!(error.message.contains("empty"), "refusal: {error}");
}

#[test]
fn truncated_and_wrong_version_moc3_are_refused() {
    let dir = temp_dir("truncated");
    let spec = Spec::from_json(&fixture_spec()).expect("spec parses");
    write_model_set(&spec, &dir).expect("model set writes");
    let bytes = std::fs::read(dir.join("FixtureRig.moc3")).expect("moc3");
    let error = Moc3::parse(&bytes[..bytes.len() / 2]).expect_err("truncated must refuse");
    assert!(!error.message.is_empty());
    let mut wrong_version = bytes.clone();
    wrong_version[4] = 4;
    let error = Moc3::parse(&wrong_version).expect_err("version 4 must refuse");
    assert!(
        error.message.contains("version 4"),
        "refusal must name the version: {error}"
    );
}

#[test]
fn unknown_edit_op_is_refused_by_name() {
    let mut spec = Spec::from_json(&fixture_spec()).expect("spec parses");
    let error = spec
        .apply_edits(&json!([{"op": "explode", "drawable": 0}]))
        .expect_err("unknown op must refuse");
    assert!(error.message.contains("explode"), "refusal: {error}");
}
