//! Core laws of the native bench surface, in code: the
//! clipdoc document discipline and the NLA evaluator's
//! fitted blend/time laws on a synthetic in-code scene
//! (the full stack battery against Blender lives in the
//! build-out account; these are the regression pins).

use serde_json::{Value, json};
use torogao_blendanim::doc;
use torogao_blendanim::neutral::{
    ActionDoc, AnimationDoc, FCurveDoc, KeyPointDoc, SceneDoc, SceneInfo, StripDoc, TrackDoc,
};
use torogao_blendanim::nla;

#[test]
fn op_log_caps_at_128_bytes() {
    let mut document = doc::new_document("t", "r", (24, 1), 0, 10, None);
    let long = "x".repeat(200);
    doc::append_op(&mut document, "agent", "s", &long);
    let op = document["op_log"][0]["op"].as_str().unwrap();
    assert_eq!(op.len(), 128);
    assert!(op.ends_with("..."));
}

#[test]
fn add_channel_refuses_duplicates_and_unsorted() {
    let mut document = doc::new_document("t", "r", (24, 1), 0, 10, None);
    let key = |frame: i64| json!({"frame": frame, "value": [0.0], "interp": "step"});
    doc::add_channel(&mut document, "joint", "A", "rotation", vec![key(0)]).unwrap();
    assert!(doc::add_channel(&mut document, "joint", "A", "rotation", vec![key(1)]).is_err());
    assert!(
        doc::add_channel(
            &mut document,
            "joint",
            "B",
            "rotation",
            vec![key(5), key(5)]
        )
        .is_err()
    );
}

#[test]
fn document_write_load_round_trip() {
    let mut document = doc::new_document("t", "r", (24, 1), 0, 10, None);
    doc::append_op(&mut document, "agent", "s", "hello");
    doc::add_channel(
        &mut document,
        "morph",
        "Smile",
        "weight",
        vec![
            json!({"frame": 0, "value": [0.0], "interp": "linear"}),
            json!({"frame": 10, "value": [1.0], "interp": "linear"}),
        ],
    )
    .unwrap();
    let dir = std::env::temp_dir();
    let path = dir.join("blendanim-doc-roundtrip.json");
    doc::write_document(&document, &path).unwrap();
    let back = doc::load_document(&path).unwrap();
    assert!(doc::document_equal(&back, &document));
    let _ = std::fs::remove_file(path);
}

fn point(frame: f64, value: f64, interp: &str) -> KeyPointDoc {
    KeyPointDoc {
        co: [frame, value],
        handle_left: [frame - 1.0, value],
        handle_right: [frame + 1.0, value],
        handle_left_type: "FREE".to_string(),
        handle_right_type: "FREE".to_string(),
        interpolation: interp.to_string(),
        key_type: "KEYFRAME".to_string(),
        easing: "AUTO".to_string(),
        back: 1.70158,
        amplitude: 1.0,
        period: 0.3,
    }
}

fn morph_action(name: &str, keys: &[(f64, f64)]) -> ActionDoc {
    ActionDoc {
        name: name.to_string(),
        is_asset: false,
        stash: None,
        fcurves: vec![FCurveDoc {
            data_path: "key_blocks[\"Smile\"].value".to_string(),
            array_index: 0,
            modifiers: vec![],
            extrapolation: "CONSTANT".to_string(),
            points: keys.iter().map(|(f, v)| point(*f, *v, "LINEAR")).collect(),
        }],
    }
}

fn strip(name: &str, action: &str, blend: &str) -> StripDoc {
    StripDoc {
        name: name.to_string(),
        strip_type: "CLIP".to_string(),
        action: Some(action.to_string()),
        frame_start: 0.0,
        frame_end: 20.0,
        action_frame_start: 0.0,
        action_frame_end: 20.0,
        blend_type: blend.to_string(),
        blend_in: 0.0,
        blend_out: 0.0,
        use_auto_blend: false,
        influence: 1.0,
        use_animated_influence: false,
        use_animated_time: false,
        repeat: 1.0,
        scale: 1.0,
        strip_time: 0.0,
        use_reverse: false,
        extrapolation: "HOLD".to_string(),
        mute: false,
    }
}

fn scene_with(tracks: Vec<TrackDoc>, actions: Vec<ActionDoc>) -> SceneDoc {
    SceneDoc {
        format: "torogao-blend-anim/1".to_string(),
        scene: SceneInfo {
            fps: 24,
            fps_base: 1.0,
            frame_start: 0,
            frame_end: 20,
        },
        armature: None,
        body: Some(torogao_blendanim::neutral::BodyDoc {
            object: "Body".to_string(),
            key_block_name: "Keys".to_string(),
            shape_keys: vec!["Basis".to_string(), "Smile".to_string()],
            key_action: None,
        }),
        actions,
        animation: Some(AnimationDoc {
            active_action: None,
            tracks: vec![],
            key_tracks: tracks,
        }),
    }
}

fn track(name: &str, strips: Vec<StripDoc>) -> TrackDoc {
    TrackDoc {
        name: name.to_string(),
        mute: false,
        solo: false,
        lock: false,
        strips,
    }
}

#[test]
fn nla_replace_then_add_laws() {
    // Base REPLACE ramp 0 -> 0.4; top ADD constant 0.4.
    // At frame 10: 0.2 + 0.4 = 0.6.
    let scene = scene_with(
        vec![
            track("T1", vec![strip("S1", "Ramp", "REPLACE")]),
            track("T2", vec![strip("S2", "Const", "ADD")]),
        ],
        vec![
            morph_action("Ramp", &[(0.0, 0.0), (20.0, 0.4)]),
            morph_action("Const", &[(0.0, 0.4), (20.0, 0.4)]),
        ],
    );
    let pose = nla::evaluate_pose(&scene, 10.0).unwrap();
    let smile = pose
        .morphs
        .iter()
        .find(|(n, _)| n == "Smile")
        .map(|(_, v)| *v)
        .unwrap();
    assert!((smile - 0.6).abs() < 1e-12, "smile {smile}");
}

#[test]
fn nla_first_touch_sets_outright_and_influence_is_inert() {
    // A single strip with influence 0.25 still sets its
    // value outright (the fitted Blender 5.3 law).
    let mut only = strip("S1", "Const", "REPLACE");
    only.influence = 0.25;
    let scene = scene_with(
        vec![track("T1", vec![only])],
        vec![morph_action("Const", &[(0.0, 0.4), (20.0, 0.4)])],
    );
    let pose = nla::evaluate_pose(&scene, 10.0).unwrap();
    let smile = pose
        .morphs
        .iter()
        .find(|(n, _)| n == "Smile")
        .map(|(_, v)| *v)
        .unwrap();
    assert!((smile - 0.4).abs() < 1e-12, "smile {smile}");
}

#[test]
fn nla_animated_time_refused_by_name() {
    let mut bad = strip("S1", "Const", "REPLACE");
    bad.use_animated_time = true;
    let scene = scene_with(
        vec![track("T1", vec![bad])],
        vec![morph_action("Const", &[(0.0, 0.4), (20.0, 0.4)])],
    );
    let err = nla::evaluate_pose(&scene, 10.0)
        .err()
        .expect("animated time must be refused");
    assert!(err.0.contains("S1"), "refusal names the strip: {}", err.0);
}

#[test]
fn nla_time_tiles_and_hold_extrapolates() {
    // Strip 5..15 over a 0..10 action (Smile 0 -> 1):
    // frame 12 -> action frame 7 -> 0.7; frame 18 under
    // HOLD -> the end edge (action frame 10) -> 1.0.
    let mut win = strip("Win", "Ramp10", "REPLACE");
    win.frame_start = 5.0;
    win.frame_end = 15.0;
    win.action_frame_start = 0.0;
    win.action_frame_end = 10.0;
    let scene = scene_with(
        vec![track("T1", vec![win])],
        vec![morph_action("Ramp10", &[(0.0, 0.0), (10.0, 1.0)])],
    );
    let at = |f: f64| {
        nla::evaluate_pose(&scene, f)
            .unwrap()
            .morphs
            .iter()
            .find(|(n, _)| n == "Smile")
            .map(|(_, v)| *v)
            .unwrap()
    };
    assert!((at(12.0) - 0.7).abs() < 1e-12, "at12 {}", at(12.0));
    assert!((at(18.0) - 1.0).abs() < 1e-12, "at18 {}", at(18.0));
    let _: Value = json!(null);
}
