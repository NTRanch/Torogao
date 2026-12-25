//! The shot-planning family gate (anime-studio intake):
//! `shot.define` authors a shot through the decide() gate —
//! route by name, hold arithmetic, identity reference — the
//! record lands in `project.ron`'s shots section, validation
//! and replay reproduce it, and the named refusals fire.

mod common;

use common::{fresh, init, log, query, request, verb};
use serde_json::{Value, json};
use torogao_author::{Status, run_requests};

/// The HIT_34 shot (intake spec §4): 34 frames at 24 fps,
/// spans 8/1/2/6/17.
fn hit_shot() -> Value {
    json!({
        "id": "shot-hit",
        "seconds": 34.0 / 24.0,
        "size": "medium",
        "camera": "locked",
        "novelty": "the first hit",
        "route": "spec_timeline",
        "identity_ref": "hero",
        "keys": [
            {"kind": "first", "drawing_ref": "sheet/hero-hit-a"},
            {"kind": "last", "drawing_ref": "sheet/hero-hit-b"},
        ],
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
    let answer = run_requests(root, root, &[init("shots"), request("shot.define", hit_shot())]);
    assert_eq!(answer.status, Status::Ok, "build: {}", answer.doc);
    assert_eq!(answer.doc["result"], "applied");
}

#[test]
fn shot_define_lands_validates_and_replays() {
    let root = fresh("shot-gate");
    build(&root);

    // The record is in the project's shots section.
    let text = std::fs::read_to_string(root.join("project.ron")).expect("project file");
    assert!(text.contains("shots:"), "shots section: {text}");
    assert!(text.contains("Shot("), "shot record: {text}");
    assert!(text.contains("\"spec_timeline\""), "route: {text}");

    // Validation rebuilds the shot through its verb and is
    // clean; replay reproduces the project hash.
    let validated = query(&root, "project_validate");
    assert_eq!(validated.status, Status::Ok, "{}", validated.doc);
    assert_eq!(validated.doc["result"], "clean");
    let replayed = query(&root, "project_replay");
    assert_eq!(replayed.status, Status::Ok, "{}", replayed.doc);
    assert_eq!(replayed.doc["result"], "identical");

    // Identical re-definition is a no-op.
    let again = verb(&root, "shot.define", hit_shot());
    assert_eq!(again.status, Status::Ok, "{}", again.doc);
    assert_eq!(again.doc["result"], "no-op");
    let entries = log(&root);
    let verbs: Vec<&str> = entries
        .iter()
        .map(|entry| entry["verb"].as_str().expect("verb"))
        .collect();
    assert!(verbs.contains(&"shot.define"), "{verbs:?}");
}

#[test]
fn shot_define_refuses_by_name() {
    let root = fresh("shot-refusals");
    let answer = run_requests(&root, &root, &[init("shots")]);
    assert_eq!(answer.status, Status::Ok, "{}", answer.doc);

    // NoRouteForShot: a route no estate route can carry.
    let mut unrouted = hit_shot();
    unrouted["route"] = json!("diffusion_video");
    let refused = verb(&root, "shot.define", unrouted);
    assert_eq!(refused.status, Status::Refused, "{}", refused.doc);
    assert_eq!(refused.doc["code"], "TG-AUTH-UNKNOWN-KIND");
    assert!(
        refused.doc["message"]
            .as_str()
            .expect("message")
            .contains("NoRouteForShot"),
        "refusal: {}",
        refused.doc
    );

    // Hold sum short of the frame count.
    let mut short = hit_shot();
    short["holds"].as_array_mut().expect("holds").pop();
    let refused = verb(&root, "shot.define", short);
    assert_eq!(refused.status, Status::Refused, "{}", refused.doc);
    assert!(
        refused.doc["message"]
            .as_str()
            .expect("message")
            .contains("hold sum must equal the frame count"),
        "refusal: {}",
        refused.doc
    );

    // A length that names no whole frame count at 24 fps.
    let mut fractional = hit_shot();
    fractional["seconds"] = json!(0.1);
    let refused = verb(&root, "shot.define", fractional);
    assert_eq!(refused.status, Status::Refused, "{}", refused.doc);
    assert_eq!(refused.doc["code"], "TG-AUTH-RANGE");

    // An override-style flag is refused by the schema.
    let mut forced = hit_shot();
    forced["force"] = json!(true);
    let refused = verb(&root, "shot.define", forced);
    assert_eq!(refused.status, Status::Refused, "{}", refused.doc);
    assert_eq!(refused.doc["code"], "TG-AUTH-MALFORMED");

    // A differing re-definition conflicts.
    let landed = verb(&root, "shot.define", hit_shot());
    assert_eq!(landed.status, Status::Ok, "{}", landed.doc);
    let mut changed = hit_shot();
    changed["camera"] = json!("push-in");
    let refused = verb(&root, "shot.define", changed);
    assert_eq!(refused.status, Status::Refused, "{}", refused.doc);
    assert_eq!(refused.doc["code"], "TG-AUTH-CONFLICT");
}
