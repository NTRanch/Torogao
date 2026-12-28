//! P5 gate (host side): the game3d scene's
//! `toon_textures` authoring document and `grade`
//! binding — parse, determinism, fail-closed refusals,
//! and the legacy defaults. The rendered-sequence
//! gates live in the slice bin (`game3d-slice
//! --render-toontex`, Vulkan); this file covers the
//! data contract that feeds them.

use serde_json::json;
use torogao_game3d::spec::Scene;

fn scene(extra: serde_json::Value) -> Result<Scene, torogao_game3d::Game3dError> {
    let mut doc = json!({
        "format": "game3d/1", "kind": "scene", "id": "tex-room",
        "world": {"background": [0.16, 0.15, 0.19],
                  "sun": {"dir": [0.4, 0.8, 0.45], "energy": 3.0},
                  "fill": {"dir": [-0.5, 0.3, -0.6], "energy": 1.1}},
        "pieces": [],
        "entities": [],
        "camera": {"mode": "fixed", "pos": [0.0, 2.0, 6.0], "look_at": [0.0, 1.0, 0.0]}
    });
    if let serde_json::Value::Object(m) = extra {
        for (k, v) in m {
            doc.as_object_mut().expect("doc object").insert(k, v);
        }
    }
    Scene::parse(serde_json::to_string(&doc).expect("json").as_bytes())
}

fn toontex() -> serde_json::Value {
    json!({
        "format": "torogao-toontex/1",
        "materials": [
            {"id": 3, "ramp": {"warm": [{"up_to": 0.35, "tint": [0.42, 0.38, 0.52]},
                                        {"up_to": 1.0, "tint": [1.0, 0.98, 0.94]}]}}
        ],
        "packed": {"size": [8, 8],
                   "background": {"material_id": 3, "ao": 1.0, "spec": 0.0, "metal": 0.0}},
        "face_sdf": {"size": [2, 2], "sdf": [[1.0, 0.5], [0.25, 0.0]]},
        "sphere": {"size": [8, 8], "background": [0.0, 0.0, 0.0],
                   "center": [0.5, 0.5], "radius": 0.4, "softness": 0.5,
                   "color": [1.0, 1.0, 1.0]}
    })
}

#[test]
fn absent_bindings_are_the_legacy_defaults() {
    let s = scene(json!({})).expect("plain scene parses");
    assert_eq!(s.toon_textures, None);
    assert_eq!(s.grade, None);
    let s = scene(json!({"toon_textures": null, "grade": null})).expect("null parses as absent");
    assert_eq!(s.toon_textures, None);
    assert_eq!(s.grade, None);
}

#[test]
fn toon_textures_author_at_parse_and_are_deterministic() {
    let a = scene(json!({"toon_textures": toontex()})).expect("authored scene parses");
    let b = scene(json!({"toon_textures": toontex()})).expect("authored scene parses");
    let data = a.toon_textures.clone().expect("textures present");
    let tex = &data.textures;
    assert!(tex.validate().is_ok());
    assert_eq!((tex.ramp.width, tex.ramp.height), (256, 32));
    assert_eq!(tex.packed.material_id_at(0, 0), 3);
    // The whole scene round-trips equal: authoring is a
    // pure function of the document.
    assert_eq!(a, b);
}

#[test]
fn grade_binding_parses_to_bytes() {
    let s = scene(json!({"grade": {"palette": [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]], "grain": 0.1}}))
        .expect("graded scene parses");
    let g = s.grade.expect("grade present");
    assert_eq!(g.palette, vec![[0, 0, 0], [255, 255, 255]]);
    assert_eq!(g.grain, 0.1);
    assert_eq!(g.cell, 4, "cell default");
}

#[test]
fn bad_authoring_documents_refuse_the_scene() {
    // Missing a required texture section.
    let mut tex = toontex();
    tex.as_object_mut().unwrap().remove("sphere");
    assert!(scene(json!({"toon_textures": tex})).is_err());
    // Wrong authoring format token.
    let mut tex = toontex();
    tex["format"] = json!("torogao-toontex/9");
    assert!(scene(json!({"toon_textures": tex})).is_err());
    // Grade with an unknown field (closed set).
    assert!(scene(json!({"grade": {"palette": [[0.0, 0.0, 0.0]], "blur": 1}})).is_err());
    // Grade palette entry outside [0, 1].
    assert!(scene(json!({"grade": {"palette": [[2.0, 0.0, 0.0]]}})).is_err());
}
