//! The shot execution-binding gate (anime-studio Q1):
//! `shot.compile` compiles a 3-shot scene — one shot per
//! route — end-to-end from shot records alone, byte-identical
//! across two compiles, with measured drawing counts equal to
//! the distinct drawings in each shot's hold spans, and the
//! named refusals firing for an unknown shot and for a
//! spec_timeline key with no matching span.

mod common;

use common::{fresh, init, log, project_sha, request, verb};
use serde_json::{Value, json};
use torogao_author::{Status, run_requests};

/// One HIT_34-shaped shot (34 frames, spans 8/1/2/6/17, five
/// drawings) on the given route.
fn shot(id: &str, route: &str, keys: Value) -> Value {
    json!({
        "id": id,
        "seconds": 34.0 / 24.0,
        "size": "medium",
        "camera": "locked",
        "novelty": "q1 gate shot",
        "route": route,
        "identity_ref": "hero",
        "keys": keys,
        "holds": [
            {"drawing": 0, "from_frame": 0, "frames": 8},
            {"drawing": 1, "from_frame": 8, "frames": 1},
            {"drawing": 2, "from_frame": 9, "frames": 2},
            {"drawing": 3, "from_frame": 11, "frames": 6},
            {"drawing": 4, "from_frame": 17, "frames": 17},
        ],
    })
}

fn build(root: &std::path::Path) {
    let timeline_keys = json!([
        {"kind": "first", "drawing_ref": "sheet/hero-hit-0"},
        {"kind": "extreme", "drawing_ref": "sheet/hero-hit-2"},
        {"kind": "last", "drawing_ref": "sheet/hero-hit-4"},
    ]);
    let answer = run_requests(
        root,
        root,
        &[
            init("compile"),
            request(
                "shot.define",
                shot("shot-layered", "layered_code", json!([])),
            ),
            request(
                "shot.define",
                shot("shot-timeline", "spec_timeline", timeline_keys),
            ),
            request("shot.define", shot("shot-staged", "stage_3d", json!([]))),
        ],
    );
    assert_eq!(answer.status, Status::Ok, "build: {}", answer.doc);
    assert_eq!(answer.doc["result"], "applied");
}

/// The distinct-drawing count a shot's hold spans declare.
fn declared_drawings(shot: &Value) -> usize {
    let mut drawings: Vec<u64> = shot["holds"]
        .as_array()
        .expect("holds")
        .iter()
        .map(|span| span["drawing"].as_u64().expect("drawing"))
        .collect();
    drawings.sort_unstable();
    drawings.dedup();
    drawings.len()
}

#[test]
fn three_route_scene_compiles_end_to_end_and_deterministically() {
    let root = fresh("shot-compile-gate");
    build(&root);
    let sha_before = project_sha(&root);

    let scene = json!({"shots": ["shot-layered", "shot-timeline", "shot-staged"]});
    let compiled = verb(&root, "shot.compile", scene.clone());
    assert_eq!(compiled.status, Status::Ok, "{}", compiled.doc);
    assert_eq!(compiled.doc["result"], "compiled");
    assert_eq!(compiled.doc["format"], "shot-execution/1");
    assert_eq!(compiled.doc["shots"], 3);
    assert_eq!(compiled.doc["frames"], 102);
    let document = compiled.doc["document"]
        .as_str()
        .expect("document")
        .to_string();
    assert!(
        document.contains("format: \"shot-execution/1\""),
        "{document}"
    );

    // Per-shot plans: route, identity, frame count, and the
    // measured drawing count — equal to the distinct drawings
    // declared by each shot's hold spans (five per shot here).
    for (id, route) in [
        ("shot-layered", "layered_code"),
        ("shot-timeline", "spec_timeline"),
        ("shot-staged", "stage_3d"),
    ] {
        assert!(document.contains(&format!("shot: \"{id}\"")), "{document}");
        assert!(
            document.contains(&format!("route: \"{route}\"")),
            "{document}"
        );
        let declared = declared_drawings(&shot(id, route, json!([])));
        assert_eq!(declared, 5);
        assert_eq!(
            document.matches("drawings: 5").count(),
            3,
            "measured counts: {document}"
        );
    }
    assert!(document.contains("identity_ref: \"hero\""), "{document}");
    assert_eq!(document.matches("frames: 34").count(), 3, "{document}");

    // The expanded schedule: 102 frame rows, global indices
    // running across the scene boundary.
    assert_eq!(document.matches("Frame(").count(), 102, "{document}");
    assert!(document.contains("frame: 0,"), "{document}");
    assert!(document.contains("frame: 101,"), "{document}");

    // Route annotations are real per route: layer-stack frames
    // for layered_code, layout frames for stage_3d, and key
    // annotations for spec_timeline (first at shot frame 0,
    // extreme at the start of drawing 2's span — frame 9 —,
    // last at the final frame).
    assert_eq!(document.matches("layer_stack: true").count(), 34);
    assert_eq!(document.matches("layout: true").count(), 34);
    assert!(document.contains("key: \"first\""), "{document}");
    assert!(document.contains("key: \"extreme\""), "{document}");
    assert!(document.contains("key: \"last\""), "{document}");
    let extreme_at = document.find("key: \"extreme\"").expect("extreme key row");
    let row_start = document[..extreme_at].rfind("Frame(").expect("row start");
    assert!(
        document[row_start..extreme_at].contains("shot_frame: 9,"),
        "extreme row: {}",
        &document[row_start..extreme_at]
    );

    // Byte-identical across two compiles.
    let again = verb(&root, "shot.compile", scene);
    assert_eq!(again.status, Status::Ok, "{}", again.doc);
    assert_eq!(again.doc["document"].as_str().expect("document"), document);

    // A single-shot compile works through the `shot` input.
    let single = verb(&root, "shot.compile", json!({"shot": "shot-timeline"}));
    assert_eq!(single.status, Status::Ok, "{}", single.doc);
    assert_eq!(single.doc["frames"], 34);

    // Non-mutating: the project file is untouched and the op
    // log carries no shot.compile entry.
    assert_eq!(project_sha(&root), sha_before);
    let entries = log(&root);
    let verbs: Vec<&str> = entries
        .iter()
        .map(|entry| entry["verb"].as_str().expect("verb"))
        .collect();
    assert!(!verbs.contains(&"shot.compile"), "{verbs:?}");
}

#[test]
fn compile_refuses_by_name() {
    let root = fresh("shot-compile-refusals");
    build(&root);

    // Unknown shot id.
    let refused = verb(&root, "shot.compile", json!({"shot": "shot-missing"}));
    assert_eq!(refused.status, Status::Refused, "{}", refused.doc);
    assert_eq!(refused.doc["code"], "TG-AUTH-UNKNOWN-TARGET");
    assert!(
        refused.doc["message"]
            .as_str()
            .expect("message")
            .contains("NoShotForCompile"),
        "refusal: {}",
        refused.doc
    );

    // A spec_timeline extreme key whose drawing_ref matches
    // no hold span refuses as NoSpanForKey. (shot.define
    // admits the record — key placement is a compile-time
    // contract.)
    let bad = shot(
        "shot-bad-key",
        "spec_timeline",
        json!([{"kind": "extreme", "drawing_ref": "sheet/hero-hit-x"}]),
    );
    let defined = verb(&root, "shot.define", bad);
    assert_eq!(defined.status, Status::Ok, "{}", defined.doc);
    let refused = verb(&root, "shot.compile", json!({"shot": "shot-bad-key"}));
    assert_eq!(refused.status, Status::Refused, "{}", refused.doc);
    assert!(
        refused.doc["message"]
            .as_str()
            .expect("message")
            .contains("NoSpanForKey"),
        "refusal: {}",
        refused.doc
    );
}

#[test]
fn compile_rechecks_hold_tiling() {
    // A record whose hold spans do not tile its frames —
    // constructible only behind the define gate — refuses at
    // compile time as HoldTilingBroken.
    use torogao_author::model::{HoldSpan, MotionRoute, Project, Shot};
    use torogao_author::op::Op;
    use torogao_author::shot::{ShotCompileInput, decide_shot_compile};

    let mut project = Project::default();
    project.shots.push(Shot {
        id: "shot-broken".to_string(),
        seconds: 1.0,
        frames: 24,
        size: "medium".to_string(),
        camera: "locked".to_string(),
        novelty: "broken".to_string(),
        route: MotionRoute::LayeredCode,
        identity_ref: "hero".to_string(),
        keys: Vec::new(),
        holds: vec![HoldSpan {
            drawing: 0,
            from_frame: 0,
            frames: 12,
        }],
    });
    let op = Op::ShotCompile(ShotCompileInput {
        shot: Some("shot-broken".to_string()),
        shots: None,
    });
    let err = decide_shot_compile(&project, &op).expect_err("tiling");
    assert!(
        err.message.contains("HoldTilingBroken"),
        "refusal: {}",
        err.message
    );
}
