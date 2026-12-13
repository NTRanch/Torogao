//! Staged-scene proof for the AP-09 standalone runtime IK
//! scene surface: stages the construction-class scene of
//! record (probe-rig arm + head) OUTSIDE the G-9 corrector
//! with one hand-effector goal and one look-at goal, under
//! the target keyframe's pole discipline (ledger L-309),
//! and prints the per-goal attainment report as JSON.
//!
//! Usage: `ik_scene_check` — no arguments; the scene is
//! the authored fixture in this file, the same one the
//! `ik_scene_ap09` battery gates. Class: construction
//! (fixture rig, authored goals); no keeper claim.

use std::collections::BTreeMap;

use torogao_format::ik::{IkPoint, LookAtChain, TwoBoneChain};
use torogao_format::ik_scene::{PoleSource, SceneGoal, TargetKeyframe, evaluate_scene};

fn main() {
    let pose: BTreeMap<String, IkPoint> = BTreeMap::from([
        ("head".to_string(), [0.0, 1.60, 0.0]),
        ("shoulder.R".to_string(), [-0.21, 1.42, 0.0]),
        ("elbow.R".to_string(), [-0.30, 1.16, 0.04]),
        ("wrist.R".to_string(), [-0.34, 0.90, 0.07]),
        ("elbow_pole.R".to_string(), [-0.52, 1.16, -0.30]),
    ]);
    let two_bone = vec![TwoBoneChain {
        name: "arm.R".to_string(),
        root: "shoulder.R".to_string(),
        mid: "elbow.R".to_string(),
        end: "wrist.R".to_string(),
        pole: Some("elbow_pole.R".to_string()),
        bend_hint: [0.0, -1.0, -1.0],
    }];
    let look_at = vec![LookAtChain {
        name: "gaze".to_string(),
        eye: "head".to_string(),
        forward: [0.0, 0.0, 1.0],
        up: [0.0, 1.0, 0.0],
        max_angle_rad: None,
    }];
    let goals = vec![
        SceneGoal::HandEffector {
            name: "hand-to-point".to_string(),
            chain: "arm.R".to_string(),
            target: [-0.55, 1.20, 0.25],
            hand_forward: [0.0, -0.28734789, 0.95782629],
            hand_up: [0.0, 1.0, 0.0],
        },
        SceneGoal::LookAt {
            name: "gaze-at-point".to_string(),
            chain: "gaze".to_string(),
            target: [0.45, 1.55, 0.60],
        },
    ];
    let keyframe = TargetKeyframe {
        joints: BTreeMap::from([("elbow.R".to_string(), [-0.38956212, 1.21147732, 0.03969556])]),
    };
    let report = evaluate_scene(
        12,
        &pose,
        &two_bone,
        &look_at,
        &goals,
        Some(&keyframe),
        PoleSource::TargetKeyframe,
    )
    .expect("staged scene evaluates");
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("report serializes")
    );
}
