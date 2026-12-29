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
use torogao_live2d::eval::{evaluate, evaluate_with};
use torogao_live2d::render::{RenderOptions, Texture, render, render_with_options};
use torogao_live2d::write::{build_moc3, write_model_set};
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
fn unknown_deformer_kind_is_refused_by_name() {
    let mut value = fixture_spec();
    value["deformers"] = json!([{
        "id": "WarpRoot", "kind": "squash", "parent_part": 0, "parent_deformer": -1,
    }]);
    let spec = Spec::from_json(&value).expect("spec parses");
    let error = spec.validate().expect_err("unknown kind must refuse");
    assert!(
        error.message.contains("squash"),
        "refusal must name the kind: {error}"
    );
}

#[test]
fn deformer_keyform_product_mismatch_is_refused() {
    let mut value = deformer_gate_spec();
    // Drop one warp keyform: 3 supplied, bindings require 2 × 2.
    value["deformers"][0]["warp_keyforms"]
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

/// The Stage 1 gate specimen: a warp deformer bound by
/// two parameters (its far grid corner sits at (1.5, 1.5)
/// on the AngleX-high keyforms, so an AngleX sweep moves
/// a child quad by the synthetic fixture's amount), a
/// rotation deformer chained under the warp, a glue pair
/// set between two standalone drawables, and a masked
/// drawable.
fn deformer_gate_spec() -> Value {
    let unit_grid = json!([0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    let corner_grid = json!([0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.5, 1.5]);
    json!({
        "name": "GateRig",
        "canvas": {"pixels_per_unit": 1000.0, "width": 1000.0, "height": 1000.0},
        "textures": ["GateRig.1024/texture_00.png"],
        "parts": [
            {"id": "PartRoot", "parent": -1},
            {"id": "PartHead", "parent": 0},
        ],
        "parameters": [
            {"id": "ParamAngleX", "min": -30.0, "max": 30.0, "default": 0.0},
            {"id": "ParamAngleY", "min": -30.0, "max": 30.0, "default": 0.0},
        ],
        "deformers": [
            {
                "id": "WarpBody", "kind": "warp", "parent_part": 0, "parent_deformer": -1,
                "rows": 1, "cols": 1,
                "bindings": [
                    {"parameter": 0, "keys": [-30.0, 30.0]},
                    {"parameter": 1, "keys": [-30.0, 30.0]},
                ],
                "warp_keyforms": [
                    {"grid": unit_grid.clone(), "opacity": 1.0},
                    {"grid": unit_grid, "opacity": 1.0},
                    {"grid": corner_grid.clone(), "opacity": 1.0},
                    {"grid": corner_grid, "opacity": 1.0},
                ],
            },
            {
                "id": "RotationNeck", "kind": "rotation", "parent_part": 1,
                "parent_deformer": 0, "base_angle": 0.0,
                "bindings": [{"parameter": 0, "keys": [-30.0, 30.0]}],
                "rotation_keyforms": [
                    {"angle": -10.0, "origin_x": 0.0, "origin_y": 0.5,
                     "scale": 1.0, "opacity": 1.0},
                    {"angle": 10.0, "origin_x": 0.0, "origin_y": 0.5,
                     "scale": 1.0, "opacity": 1.0},
                ],
            },
        ],
        "drawables": [
            {
                "id": "ArtMeshQuad", "part": 0, "parent_deformer": 0,
                "texture": 0, "flags": 0,
                "uvs": [0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5],
                "indices": [0, 1, 2, 0, 2, 3],
                "masks": [],
                "keyforms": [keyform(quad(0.25, 0.25, 0.5, 0.5), 1.0, 500.0)],
            },
            {
                "id": "ArtMeshNeck", "part": 1, "parent_deformer": 1,
                "texture": 0, "flags": 0,
                "uvs": [0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5],
                "indices": [0, 1, 2, 0, 2, 3],
                "masks": [],
                "keyforms": [keyform(quad(0.4, 0.4, 0.2, 0.2), 1.0, 400.0)],
            },
            {
                "id": "ArtMeshTarget", "part": 0, "texture": 0, "flags": 0,
                "uvs": [0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5],
                "indices": [0, 1, 2, 0, 2, 3],
                "masks": [],
                "keyforms": [keyform(quad(0.0, 0.0, 0.2, 0.2), 1.0, 100.0)],
            },
            {
                "id": "ArtMeshFollower", "part": 0, "texture": 0, "flags": 0,
                "uvs": [0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5],
                "indices": [0, 1, 2, 0, 2, 3],
                "masks": [2],
                "keyforms": [keyform(quad(0.3, 0.3, 0.2, 0.2), 1.0, 200.0)],
            },
        ],
        "glues": [
            {
                "id": "GlueSeam", "drawable": 3, "target": 2, "intensity": 1.0,
                "pairs": [
                    {"vertex": 0, "target_vertex": 0, "target_weight": 1.0},
                    {"vertex": 1, "target_vertex": 1, "target_weight": 0.5},
                ],
            },
        ],
        "draw_order_groups": [
            {"min": 0, "max": 1000, "objects": [
                {"type": "drawable", "index": 2},
                {"type": "drawable", "index": 3},
                {"type": "drawable", "index": 0},
                {"type": "drawable", "index": 1},
            ]},
        ],
    })
}

#[test]
fn deformer_glue_spec_recovers_whole_and_poses() {
    let spec = Spec::from_json(&deformer_gate_spec()).expect("spec parses");
    spec.validate().expect("spec validates");

    // Twin-freeze: emission is byte-identical.
    let bytes = build_moc3(&spec);
    let twin = build_moc3(&spec);
    assert_eq!(bytes, twin, "twin emissions must be byte-identical");
    let moc3 = Moc3::parse(&bytes).expect("emitted moc3 parses");

    // Recovery, whole: deformers, the keyform-binding
    // layer, and glue all reconcile.
    assert_eq!(moc3.deformers.len(), 2);
    assert_eq!(moc3.deformers[0].grid_rows, Some(1));
    assert_eq!(moc3.deformers[0].grid_cols, Some(1));
    assert_eq!(moc3.deformers[1].base_angle, Some(0.0));
    let data = moc3
        .deformer_data
        .as_ref()
        .expect("deformer layer recovers whole");
    assert_eq!(data.warp[0].len(), 4);
    assert_eq!(data.rotation[0].len(), 2);
    // Stored order is first-listed-axis-fastest: stored
    // keyform 1 is (AngleX +30, AngleY −30) — the corner
    // grid — and stored keyform 2 is (AngleX −30,
    // AngleY +30) — the unit grid.
    assert_eq!(data.warp[0][1].grid[6], 1.5);
    assert_eq!(data.warp[0][1].grid[7], 1.5);
    assert_eq!(data.warp[0][2].grid[6], 1.0);
    // Unified bindings: [WarpBody·AngleX, RotationNeck·AngleX,
    // WarpBody·AngleY] in parameter order; the keyform
    // bindings are the empty binding, then the warp's
    // [AngleX, AngleY] axes, then the rotation's [AngleX].
    assert_eq!(
        data.keyform_bindings,
        vec![Vec::<usize>::new(), vec![0, 2], vec![1]]
    );
    assert_eq!(data.deformer_keyform_bindings, vec![1, 2]);
    assert_eq!(data.mesh_keyform_bindings, vec![0, 0, 0, 0]);
    assert_eq!(moc3.bindings.len(), 3);
    assert_eq!(moc3.bindings[0].keys, Some(vec![-30.0, 30.0]));
    assert_eq!(moc3.bindings[2].parameter, 1);
    let glues = moc3.glues.as_ref().expect("glue layer recovers whole");
    assert_eq!(glues.len(), 1);
    assert_eq!(glues[0].pairs.len(), 2);
    assert_eq!(glues[0].intensity, 1.0);
    assert_eq!(moc3.drawables[0].parent_deformer, 0);
    assert_eq!(moc3.drawables[1].parent_deformer, 1);
    assert_eq!(moc3.drawables[3].masks, vec![2]);

    // Evaluation: the undeformed baseline, then sweeps.
    let baseline = evaluate_with(&moc3, &BTreeMap::new(), false);
    let mut at_low = BTreeMap::new();
    at_low.insert("ParamAngleX".to_string(), -30.0);
    let low = evaluate(&moc3, &at_low);
    // The warp is the identity at AngleX −30 (both
    // AngleX-low grids are the unit grid): the quad sits
    // exactly at its keyform positions.
    for (got, want) in low.drawables[0]
        .positions
        .iter()
        .zip(baseline.drawables[0].positions.iter())
    {
        assert!(
            (got - want).abs() < 1e-5,
            "quad must sit at rest at AngleX −30"
        );
    }
    // The rotation still turns the neck drawable there.
    let neck_travel = low.drawables[1]
        .positions
        .iter()
        .zip(baseline.drawables[1].positions.iter())
        .map(|(got, want)| (got - want).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        neck_travel > 0.01,
        "the rotation must move the neck drawable at AngleX −30, moved {neck_travel}"
    );
    let mut at_high = BTreeMap::new();
    at_high.insert("ParamAngleX".to_string(), 30.0);
    let high = evaluate(&moc3, &at_high);
    assert_eq!(high.deformers_applied, 2);
    assert!(high.deformer_unapplied.is_empty());
    assert!(high.unapplied_bindings.is_empty());
    // The quad's far vertex rides the warp to the
    // fixture amount: (0.75, 0.75) → (1.03125, 1.03125).
    let far = &high.drawables[0].positions;
    assert!(
        (far[4] - 1.03125).abs() < 1e-4 && (far[5] - 1.03125).abs() < 1e-4,
        "far vertex must ride the warp, got ({}, {})",
        far[4],
        far[5]
    );

    // Glue and masks at defaults: both pairs pull (the
    // full-weight pair lands exactly on the target), and
    // the masked drawable is counted.
    let defaults = evaluate(&moc3, &BTreeMap::new());
    assert_eq!(defaults.glued_vertices, 2);
    assert_eq!(defaults.masked_drawables, 1);
    let follower = &defaults.drawables[3].positions;
    assert!(
        follower[0].abs() < 1e-6 && follower[1].abs() < 1e-6,
        "full-weight glued vertex must land on its target, got ({}, {})",
        follower[0],
        follower[1]
    );
    // Vertex 1 pulls halfway from (0.5, 0.3) toward
    // (0.2, 0.0): (0.35, 0.15).
    assert!(
        (follower[2] - 0.35).abs() < 1e-6 && (follower[3] - 0.15).abs() < 1e-6,
        "half-weight glued vertex must sit halfway, got ({}, {})",
        follower[2],
        follower[3]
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

/// The mask fixture: a small red quad (the mask source)
/// and a big blue quad masked by it. With masks applied
/// the blue quad may only show inside the small quad.
fn mask_spec() -> Value {
    json!({
        "name": "MaskRig",
        "canvas": {"pixels_per_unit": 1000.0, "width": 1000.0, "height": 1000.0},
        "textures": ["MaskRig.1024/texture_00.png", "MaskRig.1024/texture_01.png"],
        "parts": [{"id": "PartRoot", "parent": -1}],
        "parameters": [
            {"id": "ParamAngleX", "min": -30.0, "max": 30.0, "default": 0.0},
        ],
        "drawables": [
            {
                "id": "ArtMeshMaskSource", "part": 0, "texture": 0, "flags": 0,
                "uvs": [0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5],
                "indices": [0, 1, 2, 0, 2, 3],
                "masks": [],
                "keyforms": [keyform(quad(-0.25, -0.25, 0.5, 0.5), 1.0, 100.0)],
            },
            {
                "id": "ArtMeshBig", "part": 0, "texture": 1, "flags": 0,
                "uvs": [0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5],
                "indices": [0, 1, 2, 0, 2, 3],
                "masks": [0],
                "keyforms": [keyform(quad(-1.0, -1.0, 2.0, 2.0), 1.0, 200.0)],
            },
        ],
        "bindings": [],
        "draw_order_groups": [
            {"min": 0, "max": 1000, "objects": [
                {"type": "drawable", "index": 0},
                {"type": "drawable", "index": 1},
            ]},
        ],
    })
}

#[test]
fn masked_drawable_clips_to_its_mask() {
    let dir = temp_dir("mask");
    let spec = Spec::from_json(&mask_spec()).expect("mask spec parses");
    spec.validate().expect("mask spec validates");
    write_model_set(&spec, &dir).expect("mask model set writes");
    let bytes = std::fs::read(dir.join("MaskRig.moc3")).expect("moc3");
    let moc3 = Moc3::parse(&bytes).expect("mask moc3 parses");
    assert_eq!(moc3.drawables[1].masks, vec![0]);
    let evaluation = evaluate(&moc3, &BTreeMap::new());
    assert_eq!(evaluation.masked_drawables, 1);
    let textures = vec![
        Texture::solid(8, 8, [255, 0, 0, 255]),
        Texture::solid(8, 8, [0, 0, 255, 255]),
    ];
    let pixel = |frame: &torogao_live2d::Canvas, x: usize, y: usize| -> [u8; 4] {
        let at = (y * frame.width + x) * 4;
        frame.pixels[at..at + 4].try_into().expect("pixel")
    };
    // Masks on (the default): the corner is inside the big
    // quad but outside the mask, so nothing lands there;
    // the centre is inside the mask, so the blue quad
    // covers the red source.
    let masked = render(&moc3, &evaluation, &textures, 128, 128).expect("masked render");
    assert_eq!(
        pixel(&masked, 6, 6),
        [0, 0, 0, 0],
        "masked drawable must clip outside its mask"
    );
    assert_eq!(
        pixel(&masked, 64, 64),
        [0, 0, 255, 255],
        "masked drawable must show inside its mask"
    );
    // Masks off (the measurement baseline): the corner is
    // covered by the big quad.
    let unmasked = render_with_options(
        &moc3,
        &evaluation,
        &textures,
        128,
        128,
        &RenderOptions { apply_masks: false },
    )
    .expect("unmasked render");
    assert_eq!(pixel(&unmasked, 6, 6), [0, 0, 255, 255]);
    assert!(masked.non_blank() < unmasked.non_blank());
    let twin = render(&moc3, &evaluation, &textures, 128, 128).expect("twin render");
    assert_eq!(masked.pixels, twin.pixels, "twin renders must be identical");
}

/// Specimen gate: atomholly (the estate's deformer
/// specimen of record) — deformer data recovers, deformer
/// transforms apply and move deformer-parented drawables
/// against the unapplied baseline, warp chains are the
/// identity at parameter defaults, and masked drawables
/// clip in the render. Runs only when
/// TOROGAO_LIVE2D_ATOMHOLLY_DIR names the model directory;
/// TOROGAO_LIVE2D_REQUIRE_SPECIMENS turns a missing
/// specimen into a failure rather than a skip.
#[test]
fn atomholly_deformers_and_masks_apply() {
    let Some(dir) = std::env::var_os("TOROGAO_LIVE2D_ATOMHOLLY_DIR") else {
        assert!(
            std::env::var_os("TOROGAO_LIVE2D_REQUIRE_SPECIMENS").is_none(),
            "TOROGAO_LIVE2D_REQUIRE_SPECIMENS is set but TOROGAO_LIVE2D_ATOMHOLLY_DIR is not"
        );
        return;
    };
    let model = Model::load_dir(std::path::Path::new(&dir)).expect("atomholly loads");
    let moc3 = &model.moc3;
    assert_eq!(moc3.deformers.len(), 100);
    assert_eq!(moc3.drawables.len(), 128);
    let data = moc3
        .deformer_data
        .as_ref()
        .expect("atomholly deformer data must recover");
    eprintln!(
        "atomholly deformer data: {} keyform bindings, {} deformer refs, \
         {} extra records, {} extra slots",
        data.keyform_bindings.len(),
        data.deformer_keyform_bindings.len(),
        data.extra_records,
        data.extra_keyform_slots,
    );
    assert_eq!(data.extra_records, 284);
    assert_eq!(data.extra_keyform_slots, 273);

    // The glue layer recovers whole: 26 glues, 626 pairs
    // (the B3 mechanism programme's leg-1 identification).
    let glues = moc3
        .glues
        .as_ref()
        .expect("atomholly glue data must recover");
    assert_eq!(glues.len(), 26);
    assert_eq!(
        glues.iter().map(|glue| glue.pairs.len()).sum::<usize>(),
        626
    );

    let defaults = evaluate(moc3, &BTreeMap::new());
    assert_eq!(defaults.glued_vertices, 626);
    assert_eq!(defaults.deformer_parented_drawables, 128);
    assert_eq!(defaults.masked_drawables, 39);
    eprintln!(
        "atomholly defaults: deformers applied {}, unapplied {:?}",
        defaults.deformers_applied, defaults.deformer_unapplied,
    );
    assert_eq!(
        defaults.deformers_applied, 100,
        "every atomholly deformer must apply"
    );
    assert!(
        defaults.deformer_unapplied.is_empty(),
        "every atomholly deformer must apply, got {:?}",
        defaults.deformer_unapplied,
    );

    // Stage-semantics correctness against the commercial
    // runtime is gated by the Core-truth comparator below;
    // here the specimen proves the stage is live
    // end-to-end: at defaults the applied evaluation sits
    // far from the unapplied baseline (the chains carry
    // the drawables from their local frames into model
    // space), and the posed sweep below isolates the
    // deformer contribution per parameter.
    let baseline = evaluate_with(moc3, &BTreeMap::new(), false);
    let defaults_displacement = defaults.max_displacement(&baseline);
    eprintln!("atomholly defaults displacement vs unapplied baseline: {defaults_displacement}");
    assert!(
        defaults_displacement > 0.05,
        "deformers must carry drawables into model space at defaults, moved {defaults_displacement}"
    );

    // Posed sweep: every parameter in turn to its maximum;
    // the deformer stage must move deformer-parented
    // drawables against the same-pose baseline somewhere.
    let mut max_posed_displacement = 0.0_f32;
    for parameter in &moc3.parameters {
        let mut overrides = BTreeMap::new();
        overrides.insert(parameter.id.clone(), parameter.max);
        let applied = evaluate(moc3, &overrides);
        let base = evaluate_with(moc3, &overrides, false);
        for (a, b) in applied.drawables.iter().zip(&base.drawables) {
            for (x, y) in a.positions.iter().zip(&b.positions) {
                max_posed_displacement = max_posed_displacement.max((x - y).abs());
            }
        }
    }
    eprintln!("atomholly max posed deformer displacement {max_posed_displacement}");
    assert!(
        max_posed_displacement > 0.05,
        "deformers must move drawables when parameters move, moved {max_posed_displacement}"
    );

    // Masks in the render: the masked frame differs from
    // the unmasked baseline, clipping only removes pixels,
    // and twin renders are byte-identical.
    let textures: Vec<Texture> = model
        .textures
        .iter()
        .map(|relative| {
            Texture::load(&std::path::Path::new(&dir).join(relative)).expect("texture loads")
        })
        .collect();
    let masked = render(moc3, &defaults, &textures, 256, 256).expect("masked render");
    let unmasked = render_with_options(
        moc3,
        &defaults,
        &textures,
        256,
        256,
        &RenderOptions { apply_masks: false },
    )
    .expect("unmasked render");
    assert_ne!(
        masked.frame_hash(),
        unmasked.frame_hash(),
        "masks must change the atomholly frame"
    );
    assert!(
        masked.non_blank() <= unmasked.non_blank(),
        "clipping only removes pixels ({} vs {})",
        masked.non_blank(),
        unmasked.non_blank(),
    );
    let twin = render(moc3, &defaults, &textures, 256, 256).expect("twin render");
    assert_eq!(masked.pixels, twin.pixels, "twin renders must be identical");
}

#[test]
fn unknown_edit_op_is_refused_by_name() {
    let mut spec = Spec::from_json(&fixture_spec()).expect("spec parses");
    let error = spec
        .apply_edits(&json!([{"op": "explode", "drawable": 0}]))
        .expect_err("unknown op must refuse");
    assert!(error.message.contains("explode"), "refusal: {error}");
}

/// A hand-built minimal shipped-layout moc3 carrying one
/// warp deformer (1x1 grid, two keyforms over one parameter
/// with keys -1 and 1) and one quad drawable parented to
/// it. The estate writer refuses deformer specs by design,
/// so the warp convention is gated on these exact bytes:
/// keyform 0 is the rest square, keyform 1 moves the far
/// corner to (1.5, 1.5).
fn synthetic_warp_moc3() -> Vec<u8> {
    fn i32s(values: &[i32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
    fn f32s(values: &[f32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
    fn id(text: &str) -> Vec<u8> {
        let mut bytes = vec![0_u8; 64];
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        bytes
    }
    let mut sections: std::collections::BTreeMap<usize, Vec<u8>> =
        std::collections::BTreeMap::new();
    sections.insert(1, f32s(&[100.0, 0.0, 0.0, 100.0, 100.0]));
    sections.insert(3, id("PartRoot"));
    sections.insert(9, i32s(&[-1]));
    sections.insert(11, id("WarpBody"));
    sections.insert(12, i32s(&[0]));
    sections.insert(15, i32s(&[-1]));
    sections.insert(16, i32s(&[-1]));
    sections.insert(17, i32s(&[0]));
    sections.insert(18, i32s(&[0]));
    sections.insert(19, i32s(&[0]));
    sections.insert(20, i32s(&[0]));
    sections.insert(21, i32s(&[2]));
    sections.insert(23, i32s(&[1]));
    sections.insert(24, i32s(&[1]));
    sections.insert(33, id("ArtMeshQuad"));
    sections.insert(34, i32s(&[0]));
    sections.insert(35, i32s(&[0]));
    sections.insert(36, i32s(&[2]));
    sections.insert(39, i32s(&[0]));
    sections.insert(40, i32s(&[0]));
    sections.insert(41, i32s(&[0]));
    sections.insert(42, vec![0_u8]);
    sections.insert(43, i32s(&[4]));
    sections.insert(44, i32s(&[0]));
    sections.insert(45, i32s(&[0]));
    sections.insert(46, i32s(&[6]));
    sections.insert(47, i32s(&[0]));
    sections.insert(48, i32s(&[0]));
    sections.insert(50, id("ParamWarp"));
    sections.insert(51, f32s(&[1.0]));
    sections.insert(52, f32s(&[-1.0]));
    sections.insert(53, f32s(&[0.0]));
    sections.insert(56, i32s(&[0]));
    sections.insert(57, i32s(&[1]));
    sections.insert(59, f32s(&[1.0, 1.0]));
    sections.insert(60, i32s(&[0, 16]));
    sections.insert(68, f32s(&[1.0, 1.0]));
    sections.insert(69, f32s(&[500.0, 500.0]));
    sections.insert(70, i32s(&[32, 40]));
    let mut positions: Vec<f32> = Vec::new();
    // Warp keyform 0: the rest square, row-major.
    positions.extend([0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    positions.extend([0.0; 8]);
    // Warp keyform 1: the far corner moved to (1.5, 1.5).
    positions.extend([0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.5, 1.5]);
    positions.extend([0.0; 8]);
    // The drawable's two (identical) keyforms.
    let quad = [0.25, 0.25, 0.75, 0.25, 0.75, 0.75, 0.25, 0.75];
    positions.extend(quad);
    positions.extend(quad);
    sections.insert(71, f32s(&positions));
    sections.insert(72, i32s(&[0]));
    sections.insert(73, i32s(&[0]));
    sections.insert(74, i32s(&[1]));
    sections.insert(75, i32s(&[0]));
    sections.insert(76, i32s(&[2]));
    sections.insert(77, f32s(&[-1.0, 1.0]));
    sections.insert(78, f32s(&[0.5; 8]));
    sections.insert(
        79,
        [0_i16, 1, 2, 0, 2, 3]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect(),
    );

    let count_info_at = 64 + 128 * 4;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"MOC3");
    bytes.push(5);
    bytes.push(0);
    bytes.resize(count_info_at, 0);
    let mut counts = [0_i32; 32];
    counts[0] = 1; // parts
    counts[1] = 1; // deformers
    counts[2] = 1; // warps
    counts[4] = 1; // drawables
    counts[5] = 1; // parameters
    counts[7] = 2; // deformer records
    counts[9] = 2; // keyform slots
    counts[10] = 48; // keyform position floats
    counts[11] = 1; // keyform-binding index length
    counts[12] = 1; // keyform bindings
    counts[13] = 1; // parameter bindings
    counts[14] = 2; // keys
    counts[15] = 8; // uv floats
    counts[16] = 6; // indices
    bytes.extend_from_slice(&i32s(&counts));
    let mut placed: Vec<(usize, u32)> = Vec::new();
    for (entry, data) in &sections {
        placed.push((*entry, u32::try_from(bytes.len()).unwrap()));
        bytes.extend_from_slice(data);
    }
    let total = u32::try_from(bytes.len()).unwrap();
    let mut offsets = [0_u32; 128];
    offsets[0] = u32::try_from(count_info_at).unwrap();
    for (entry, slot) in offsets.iter_mut().enumerate().skip(1) {
        *slot = placed
            .iter()
            .find(|(e, _)| *e == entry)
            .or_else(|| placed.iter().find(|(e, _)| *e > entry))
            .map_or(total, |(_, at)| *at);
    }
    for (index, offset) in offsets.iter().enumerate() {
        let at = 64 + index * 4;
        bytes[at..at + 4].copy_from_slice(&offset.to_le_bytes());
    }
    bytes
}

#[test]
fn synthetic_warp_deformer_maps_through_its_grid() {
    let moc3 = Moc3::parse(&synthetic_warp_moc3()).expect("the synthetic warp moc3 must parse");
    let data = moc3
        .deformer_data
        .as_ref()
        .expect("the deformer layer must recover");
    assert_eq!(data.warp.len(), 1);
    assert_eq!(data.warp[0].len(), 2);
    assert_eq!(data.keyform_bindings, vec![vec![0]]);
    assert_eq!(data.deformer_keyform_bindings, vec![0]);

    // At ParamWarp = -1 the first keyform is selected
    // exactly: the grid is the unit square lattice, so the
    // warp stage is the identity map and the applied
    // evaluation equals the unapplied baseline.
    let mut at_rest = BTreeMap::new();
    at_rest.insert("ParamWarp".to_owned(), -1.0_f32);
    let applied = evaluate(&moc3, &at_rest);
    assert_eq!(applied.deformers_applied, 1);
    assert!(applied.deformer_unapplied.is_empty());
    let baseline = evaluate_with(&moc3, &at_rest, false);
    let identity_error = applied.max_displacement(&baseline);
    eprintln!("synthetic warp identity error at the rest keyform: {identity_error}");
    assert!(
        identity_error < 1.0e-5,
        "a lattice grid must map points to themselves, error {identity_error}"
    );

    // At ParamWarp = 1 the far corner sits at (1.5, 1.5);
    // the bilinear read of the grid moves each vertex by
    // an exactly computable amount: the vertex at grid
    // fraction (0.75, 0.75) lands on (1.03125, 1.03125),
    // the one at (0.25, 0.25) on (0.28125, 0.28125).
    let mut overrides = BTreeMap::new();
    overrides.insert("ParamWarp".to_owned(), 1.0_f32);
    let posed = evaluate(&moc3, &overrides);
    let posed_baseline = evaluate_with(&moc3, &overrides, false);
    let travel = |vertex: usize| -> f32 {
        let a = &posed.drawables[0].positions;
        let b = &posed_baseline.drawables[0].positions;
        ((a[vertex * 2] - b[vertex * 2]).powi(2) + (a[vertex * 2 + 1] - b[vertex * 2 + 1]).powi(2))
            .sqrt()
    };
    eprintln!(
        "synthetic warp travel: near corner {}, far corner {}",
        travel(0),
        travel(2)
    );
    let expected_far = (2.0_f32 * 0.28125_f32.powi(2)).sqrt();
    let expected_near = (2.0_f32 * 0.03125_f32.powi(2)).sqrt();
    assert!(
        (travel(2) - expected_far).abs() < 1.0e-5,
        "far vertex travel {} != expected {expected_far}",
        travel(2)
    );
    assert!(
        (travel(0) - expected_near).abs() < 1.0e-5,
        "near vertex travel {} != expected {expected_near}",
        travel(0)
    );

    // Determinism: a twin evaluation is bit-identical.
    assert_eq!(evaluate(&moc3, &overrides), posed);
}

/// The gate of record for deformer stage semantics: the
/// crate's evaluated vertex positions against the
/// commercial runtime's (Cubism Core 5.1.0, run under Wine
/// on the specimen moc3) for the same parameter values.
/// Truth files are JSON {drawable index: [[x, y], ...]}
/// in Core space (y-up); moc3 space is y-down, so the
/// comparison negates y. The truth directory comes from
/// the gate environment (TOROGAO_LIVE2D_CORE_TRUTH_DIR);
/// without it the test skips unless specimens are
/// required.
///
/// The bounds are the measured ones, not aspirations:
/// at defaults every drawable matches within float noise
/// (the B3a residual on the mirrored pair 43/73 was the
/// then-unrecovered glue layer; with glue applied the
/// defaults case is exact on all 128 drawables, worst
/// 1.6e-6); at posed values a further small discrepancy
/// in deformer-bearing chains is bounded per case below.
/// That residual is recorded in the eval module note.
#[test]
fn atomholly_matches_cubism_core_truth() {
    let (Some(dir), Some(truth_dir)) = (
        std::env::var_os("TOROGAO_LIVE2D_ATOMHOLLY_DIR"),
        std::env::var_os("TOROGAO_LIVE2D_CORE_TRUTH_DIR"),
    ) else {
        assert!(
            std::env::var_os("TOROGAO_LIVE2D_REQUIRE_SPECIMENS").is_none(),
            "TOROGAO_LIVE2D_REQUIRE_SPECIMENS is set but the atomholly or Core truth env is not"
        );
        return;
    };
    let model = Model::load_dir(std::path::Path::new(&dir)).expect("atomholly loads");
    let moc3 = &model.moc3;

    // (truth file, overrides, exact threshold, minimum
    // exact count, worst bound)
    struct TruthCase {
        file: &'static str,
        overrides: Vec<(&'static str, f32)>,
        exact_threshold: f32,
        exact_min: usize,
        worst_bound: f32,
    }
    let cases: Vec<TruthCase> = vec![
        TruthCase {
            file: "truth3-defaults.json",
            overrides: vec![],
            exact_threshold: 2.0e-5,
            exact_min: 128,
            worst_bound: 2.0e-5,
        },
        TruthCase {
            file: "truth3-posed-43-10.json",
            overrides: vec![("ParamBodyAngleX", 10.0)],
            exact_threshold: 2.0e-3,
            exact_min: 127,
            worst_bound: 0.005,
        },
        TruthCase {
            file: "truth3-posed-45-10.json",
            overrides: vec![("ParamBodyAngleZ", 10.0)],
            exact_threshold: 2.0e-3,
            exact_min: 127,
            worst_bound: 0.005,
        },
        TruthCase {
            file: "truth3-posed-39-30.json",
            overrides: vec![("ParamAngleX", 30.0)],
            exact_threshold: 2.0e-3,
            exact_min: 66,
            worst_bound: 0.025,
        },
        TruthCase {
            file: "truth3-posed-48-1.json",
            overrides: vec![("ParamBreath", 1.0)],
            exact_threshold: 2.0e-3,
            exact_min: 128,
            worst_bound: 0.002,
        },
    ];
    for case in &cases {
        let file = case.file;
        let (exact_threshold, exact_min, worst_bound) =
            (case.exact_threshold, case.exact_min, case.worst_bound);
        let text = std::fs::read_to_string(std::path::Path::new(&truth_dir).join(file))
            .expect("truth file reads");
        let truth: Value = serde_json::from_str(&text).expect("truth file parses");
        let overrides: BTreeMap<String, f32> = case
            .overrides
            .iter()
            .map(|(id, value)| (id.to_string(), *value))
            .collect();
        let evaluation = evaluate(moc3, &overrides);
        let mut exact = 0_usize;
        let mut worst = 0.0_f32;
        let mut worst_drawable = 0_usize;
        for (index, drawable) in evaluation.drawables.iter().enumerate() {
            let expected = truth
                .get(index.to_string())
                .and_then(Value::as_array)
                .expect("truth carries every drawable");
            assert_eq!(expected.len() * 2, drawable.positions.len());
            let mut drawable_worst = 0.0_f32;
            for (vertex, point) in expected.iter().enumerate() {
                let ex = point[0].as_f64().expect("truth x") as f32;
                let ey = -(point[1].as_f64().expect("truth y") as f32);
                let dx = drawable.positions[vertex * 2] - ex;
                let dy = drawable.positions[vertex * 2 + 1] - ey;
                drawable_worst = drawable_worst.max((dx * dx + dy * dy).sqrt());
            }
            if drawable_worst <= exact_threshold {
                exact += 1;
            }
            if drawable_worst > worst {
                worst = drawable_worst;
                worst_drawable = index;
            }
        }
        eprintln!(
            "core truth {file}: exact {exact}/128 (threshold {exact_threshold}), worst {worst} (drawable {worst_drawable})"
        );
        assert!(
            exact >= exact_min,
            "{file}: only {exact} drawables within {exact_threshold}, need {exact_min}"
        );
        assert!(
            worst <= worst_bound,
            "{file}: worst drawable error {worst} exceeds the bound {worst_bound}"
        );
    }
}

// ---------- B3b: physics3 + motion3 ----------

use torogao_live2d::{MotionClip, MotionPlayer, PhysicsRig, PhysicsSim};

/// A one-strand physics rig: three particles on the +X
/// axis under gravity (0, -1), one X input driving the
/// root, one Angle output reading the first segment.
fn synthetic_physics_json() -> Value {
    json!({
        "Version": 3,
        "Meta": {
            "PhysicsSettingCount": 1,
            "TotalInputCount": 1,
            "TotalOutputCount": 1,
            "VertexCount": 3,
            "Fps": 60,
            "EffectiveForces": {
                "Gravity": {"X": 0, "Y": -1},
                "Wind": {"X": 0, "Y": 0}
            }
        },
        "PhysicsSettings": [{
            "Id": "PhysicsSetting1",
            "Input": [{
                "Source": {"Target": "Parameter", "Id": "ParamRoot"},
                "Weight": 100,
                "Type": "X",
                "Reflect": false
            }],
            "Output": [{
                "Destination": {"Target": "Parameter", "Id": "ParamSwing"},
                "VertexIndex": 1,
                "Scale": 40,
                "Weight": 100,
                "Type": "Angle",
                "Reflect": false
            }],
            "Vertices": [
                {"Position": {"X": 0, "Y": 0}, "Mobility": 1, "Delay": 0.9, "Acceleration": 1, "Radius": 0},
                {"Position": {"X": 1, "Y": 0}, "Mobility": 1, "Delay": 0.9, "Acceleration": 1, "Radius": 1},
                {"Position": {"X": 2, "Y": 0}, "Mobility": 1, "Delay": 0.9, "Acceleration": 1, "Radius": 1}
            ],
            "Normalization": {
                "Position": {"Minimum": -10, "Default": 0, "Maximum": 10},
                "Angle": {"Minimum": -10, "Default": 0, "Maximum": 10}
            }
        }]
    })
}

/// The synthetic rig's parameter table: physics
/// normalization and output clamping read the moc
/// parameter ranges, so the sim needs them.
fn synthetic_physics_parameters() -> Vec<torogao_live2d::moc3::Parameter> {
    vec![
        torogao_live2d::moc3::Parameter {
            id: "ParamRoot".to_string(),
            min: -10.0,
            max: 10.0,
            default: 0.0,
        },
        torogao_live2d::moc3::Parameter {
            id: "ParamSwing".to_string(),
            min: -30.0,
            max: 30.0,
            default: 0.0,
        },
    ]
}

#[test]
fn synthetic_physics_strand_falls_and_settles() {
    let rig = PhysicsRig::from_json(&synthetic_physics_json()).expect("physics rig parses");
    assert_eq!(rig.settings.len(), 1);
    let parameters = synthetic_physics_parameters();
    let mut sim = PhysicsSim::new(rig.clone(), &parameters);
    let mut twin = PhysicsSim::new(rig, &parameters);

    // SDK initialization: the strand starts as a
    // vertical chain of authored radii above the root —
    // (0,0), (0,1), (0,2) — not at the authored
    // positions, and at zero angle input the gravity
    // direction runs along the chain, so one step from
    // rest leaves the strand vertical and the Angle
    // output at (numerically) zero.
    let out = sim.step(&BTreeMap::new());
    twin.step(&BTreeMap::new());
    let swing = out["ParamSwing"];
    assert!(
        swing.abs() < 1.0e-3,
        "one-step swing must be ~0 under SDK semantics, got {swing}"
    );
    let first = sim.positions(0)[1];
    assert!(
        first.0.abs() < 1.0e-5 && (first.1 - 1.0).abs() < 1.0e-5,
        "particle 1 must sit at ~(0, 1), got {first:?}"
    );

    // The X input at its maximum pins the root at
    // exactly -10: the SDK's normalization negates
    // non-reflected inputs.
    let mut driven = BTreeMap::new();
    driven.insert("ParamRoot".to_string(), 10.0_f32);
    sim.step(&driven);
    twin.step(&driven);
    assert_eq!(sim.positions(0)[0], (-10.0, 0.0));

    // Twin runs agree at every step; with the input
    // released the strand settles back to vertical and
    // the Angle output settles to ~0.
    let mut last = 0.0_f32;
    for _ in 0..600 {
        let out = sim.step(&BTreeMap::new());
        twin.step(&BTreeMap::new());
        assert_eq!(sim.state_hash(), twin.state_hash(), "twin sims must agree");
        last = out["ParamSwing"];
        assert!(last.is_finite(), "outputs stay finite");
    }
    eprintln!("synthetic physics settled swing: {last}");
    assert!(
        last.abs() < 1.0,
        "the strand must settle vertical, swing {last}"
    );
}

#[test]
fn atomholly_physics_simulates_deterministically() {
    let Some(dir) = std::env::var_os("TOROGAO_LIVE2D_ATOMHOLLY_DIR") else {
        assert!(
            std::env::var_os("TOROGAO_LIVE2D_REQUIRE_SPECIMENS").is_none(),
            "TOROGAO_LIVE2D_REQUIRE_SPECIMENS is set but TOROGAO_LIVE2D_ATOMHOLLY_DIR is not"
        );
        return;
    };
    let model = Model::load_dir(std::path::Path::new(&dir)).expect("atomholly loads");
    let rig = model
        .physics_rig()
        .expect("atomholly carries physics")
        .expect("atomholly physics parses");
    assert_eq!(rig.settings.len(), 12);
    let mut sim = PhysicsSim::new(rig.clone(), &model.moc3.parameters);
    let mut twin = PhysicsSim::new(rig, &model.moc3.parameters);

    let mut values: BTreeMap<String, f32> = model
        .moc3
        .parameters
        .iter()
        .map(|parameter| (parameter.id.clone(), parameter.default))
        .collect();
    let mut ranges: BTreeMap<String, (f32, f32)> = BTreeMap::new();
    for step in 0..600 {
        if step == 60 {
            values.insert("ParamEyeROpen".to_string(), 0.0);
        }
        let out = sim.step(&values);
        twin.step(&values);
        assert_eq!(sim.state_hash(), twin.state_hash(), "twin sims must agree");
        // Runtime flow: physics outputs persist in the
        // model's parameter state.
        for (id, value) in &out {
            values.insert(id.clone(), *value);
        }
        for (id, value) in &out {
            assert!(value.is_finite(), "output {id} must stay finite");
            let entry = ranges.entry(id.clone()).or_insert((*value, *value));
            entry.0 = entry.0.min(*value);
            entry.1 = entry.1.max(*value);
        }
    }
    let max_range = ranges
        .values()
        .map(|(min, max)| max - min)
        .fold(0.0_f32, f32::max);
    eprintln!(
        "atomholly physics: {} driven parameters, max output range {max_range}",
        ranges.len()
    );
    assert!(
        max_range > 0.01,
        "stepping ParamEyeROpen must move a physics output, max range {max_range}"
    );
}

/// Bit-parity gate of record for physics3: atomholly
/// driven through the real Cubism SDK runtime (Framework
/// `CubismPhysics` from SDK for Native 5-r.3 on Core)
/// under a recorded input sequence, compared bit-for-bit
/// against this crate's simulation over the full moc
/// parameter table at every step. Runs only when
/// TOROGAO_LIVE2D_PHYSICS_SPECIMEN_DIR names the specimen
/// home (inputs.txt + core-outputs.txt, see the B3M
/// leg-3 account); TOROGAO_LIVE2D_REQUIRE_SPECIMENS turns
/// a missing specimen into a failure.
#[test]
fn atomholly_physics_matches_sdk_specimen() {
    let (Some(dir), Some(specimen_dir)) = (
        std::env::var_os("TOROGAO_LIVE2D_ATOMHOLLY_DIR"),
        std::env::var_os("TOROGAO_LIVE2D_PHYSICS_SPECIMEN_DIR"),
    ) else {
        assert!(
            std::env::var_os("TOROGAO_LIVE2D_REQUIRE_SPECIMENS").is_none(),
            "TOROGAO_LIVE2D_REQUIRE_SPECIMENS is set but the atomholly or physics specimen env is not"
        );
        return;
    };
    let specimen_dir = std::path::PathBuf::from(specimen_dir);
    let model = Model::load_dir(std::path::Path::new(&dir)).expect("atomholly loads");
    let rig = model
        .physics_rig()
        .expect("atomholly carries physics")
        .expect("atomholly physics parses");

    // Specimen inputs: "steps N" then "<step> <Id> <value>".
    let inputs_text =
        std::fs::read_to_string(specimen_dir.join("inputs.txt")).expect("specimen inputs read");
    let mut input_lines = inputs_text.lines();
    let steps: usize = input_lines
        .next()
        .and_then(|line| line.strip_prefix("steps "))
        .and_then(|n| n.parse().ok())
        .expect("specimen inputs header");
    let mut assignments: BTreeMap<usize, Vec<(String, f32)>> = BTreeMap::new();
    for line in input_lines {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let step: usize = parts
            .next()
            .and_then(|p| p.parse().ok())
            .expect("input step");
        let id = parts.next().expect("input id").to_string();
        let value: f32 = parts
            .next()
            .and_then(|p| p.parse().ok())
            .expect("input value");
        assignments.entry(step).or_default().push((id, value));
    }

    // Recorded SDK outputs: a parameter table (id, min,
    // max, default as %.9g text) then one "step" line per
    // step with every parameter's f32 bits in hex.
    let core_text = std::fs::read_to_string(specimen_dir.join("core-outputs.txt"))
        .expect("specimen core outputs read");
    let mut core_steps: Vec<Vec<u32>> = Vec::new();
    for line in core_text.lines() {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("param") => {
                let _index: usize = parts
                    .next()
                    .and_then(|p| p.parse().ok())
                    .expect("param index");
                let id = parts.next().expect("param id");
                let expected = model
                    .moc3
                    .parameters
                    .iter()
                    .find(|p| p.id == id)
                    .expect("core param exists in moc");
                // %.9g round-trips f32 exactly.
                let mut fields = parts;
                assert_eq!(fields.next(), Some("min"));
                let min: f32 = fields
                    .next()
                    .and_then(|p| p.parse().ok())
                    .expect("param min");
                assert_eq!(fields.next(), Some("max"));
                let max: f32 = fields
                    .next()
                    .and_then(|p| p.parse().ok())
                    .expect("param max");
                assert_eq!(fields.next(), Some("default"));
                let default: f32 = fields
                    .next()
                    .and_then(|p| p.parse().ok())
                    .expect("param default");
                assert_eq!(
                    (min, max, default),
                    (expected.min, expected.max, expected.default),
                    "core parameter table disagrees with the moc for {id}"
                );
            }
            Some("step") => {
                let _step: usize = parts
                    .next()
                    .and_then(|p| p.parse().ok())
                    .expect("step index");
                core_steps.push(
                    parts
                        .map(|p| u32::from_str_radix(p, 16).expect("step bits"))
                        .collect(),
                );
            }
            _ => {}
        }
    }
    assert_eq!(core_steps.len(), steps, "specimen step count");

    let mut values: BTreeMap<String, f32> = model
        .moc3
        .parameters
        .iter()
        .map(|parameter| (parameter.id.clone(), parameter.default))
        .collect();
    let mut sim = PhysicsSim::new(rig, &model.moc3.parameters);
    let mut compared = 0_usize;
    for (step, core_row) in core_steps.iter().enumerate() {
        if let Some(list) = assignments.get(&step) {
            for (id, value) in list {
                values.insert(id.clone(), *value);
            }
        }
        let driven = sim.step(&values);
        for (id, value) in &driven {
            values.insert(id.clone(), *value);
        }
        for (index, parameter) in model.moc3.parameters.iter().enumerate() {
            let estate = values[&parameter.id].to_bits();
            let core = core_row[index];
            assert_eq!(
                estate, core,
                "step {step} parameter {}: estate {estate:08x} != SDK {core:08x}",
                parameter.id
            );
            compared += 1;
        }
    }
    eprintln!("atomholly physics specimen: {compared} values bit-identical");
    assert_eq!(compared, steps * model.moc3.parameters.len());
}

/// A five-curve clip exercising every segment kind plus a
/// PartOpacity curve.
fn synthetic_motion_json(looping: bool) -> Value {
    json!({
        "Meta": {
            "Duration": 1.0,
            "Fps": 30.0,
            "Loop": looping,
            "CurveCount": 5,
            "TotalSegmentCount": 5,
            "TotalPointCount": 12
        },
        "Curves": [
            {"Target": "Parameter", "Id": "PLinear", "Segments": [0, 0, 0, 1, 2]},
            {"Target": "Parameter", "Id": "PBezier", "Segments": [0, 0, 1, 0.25, 0, 0.75, 2, 1, 2]},
            {"Target": "Parameter", "Id": "PStepped", "Segments": [0, 3, 2, 1, 7]},
            {"Target": "Parameter", "Id": "PInverse", "Segments": [0, 3, 3, 1, 7]},
            {"Target": "PartOpacity", "Id": "Part1", "Segments": [0, 1, 0, 1, 0]}
        ]
    })
}

#[test]
fn synthetic_motion_segments_and_player() {
    let clip = MotionClip::from_json(&synthetic_motion_json(false)).expect("motion clip parses");
    assert_eq!(clip.curves.len(), 5);
    let value = |id: &str, t: f32| {
        clip.curves
            .iter()
            .find(|curve| curve.id == id)
            .expect("curve exists")
            .value_at(t)
    };
    assert!((value("PLinear", 0.5) - 1.0).abs() < 1.0e-6);
    assert!((value("PBezier", 0.5) - 1.0).abs() < 1.0e-4);
    assert_eq!(value("PStepped", 0.999), 3.0);
    assert_eq!(value("PStepped", 1.0), 7.0);
    assert_eq!(value("PInverse", 0.0), 3.0);
    assert_eq!(value("PInverse", 0.001), 7.0);
    assert_eq!(value("PInverse", 1.0), 7.0);

    // Fade-in: at half the ramp the sample sits halfway
    // between the start value and the curve value.
    let mut start = BTreeMap::new();
    start.insert("PLinear".to_string(), 0.0_f32);
    let mut player = MotionPlayer::new(clip.clone(), start, 0.5, 0.0);
    assert_eq!(
        player
            .unapplied
            .get("part opacity has no evaluation surface"),
        Some(&1)
    );
    player.advance(0.25);
    let sample = player.sample();
    assert!(
        (sample["PLinear"] - 0.25).abs() < 1.0e-6,
        "half-faded sample must be 0.25, got {}",
        sample["PLinear"]
    );
    // One-shot: advancing past the end finishes, clamped.
    player.advance(10.0);
    assert!(player.finished);
    assert_eq!(player.time, 1.0);

    // Looping: the playhead wraps modulo the duration.
    let looping = MotionClip::from_json(&synthetic_motion_json(true)).expect("looping clip parses");
    let mut player = MotionPlayer::new(looping, BTreeMap::new(), 0.0, 0.0);
    player.advance(1.25);
    assert!(!player.finished);
    assert!((player.time - 0.25).abs() < 1.0e-6);
}

#[test]
fn specimen_motion_clips_play() {
    let Some(dir) = std::env::var_os("TOROGAO_LIVE2D_T0158_DIR") else {
        assert!(
            std::env::var_os("TOROGAO_LIVE2D_REQUIRE_SPECIMENS").is_none(),
            "TOROGAO_LIVE2D_REQUIRE_SPECIMENS is set but TOROGAO_LIVE2D_T0158_DIR is not"
        );
        return;
    };
    let dir = std::path::Path::new(&dir);
    let cross_text = std::fs::read_to_string(dir.join("cross/motion/cross_1-0181.motion3.json"))
        .expect("cross motion reads");
    let cross_doc: Value = serde_json::from_str(&cross_text).expect("cross motion parses");
    let clip = MotionClip::from_json(&cross_doc).expect("cross clip decodes");
    eprintln!(
        "cross clip: {} curves, duration {}",
        clip.curves.len(),
        clip.duration
    );
    assert!(clip.curves.len() >= 39, "the cross clip is a rich specimen");

    let mut player = MotionPlayer::new(clip.clone(), BTreeMap::new(), 0.0, 0.0);
    let mut twin = MotionPlayer::new(clip, BTreeMap::new(), 0.0, 0.0);
    let at_start = player.sample();
    for _ in 0..150 {
        player.advance(1.0 / 30.0);
        twin.advance(1.0 / 30.0);
    }
    let at_five = player.sample();
    assert_eq!(at_five, twin.sample(), "twin players must agree");
    let changed = at_start
        .iter()
        .filter(|(id, value)| (at_five[*id] - *value).abs() > 1.0e-6)
        .count();
    eprintln!("cross clip: {changed} parameters moved by t=5s");
    assert!(changed > 0, "the cross clip must move parameters over time");

    // The choose model loads with its motions carried.
    let choose = Model::load_dir(&dir.join("choose")).expect("choose_yukie loads");
    assert!(!choose.motions.is_empty(), "choose_yukie carries motions");
    for motion in &choose.motions {
        MotionClip::from_json(&motion.document).expect("choose motion decodes");
    }
}
