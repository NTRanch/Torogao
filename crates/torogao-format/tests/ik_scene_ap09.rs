//! AP-09 staged-scene battery for the standalone runtime
//! IK scene surface (`torogao_format::ik_scene`).
//!
//! Half validation, half adversarial. The staged scene is
//! a construction-class figure (the ik-probe rig's arm plus
//! a head look-at chain) staged OUTSIDE the G-9 corrector:
//! one hand-effector goal and one look-at goal, attainment
//! measured per goal. The pole-discipline control uses a
//! leg chain whose geometry reproduces the ledger L-309
//! class (raw-pose pole mid error in the 0.47–0.49 m band).

use std::collections::BTreeMap;

use torogao_format::ik::{IkPoint, IkStatus, LookAtChain, TwoBoneChain};
use torogao_format::ik_scene::{PoleSource, SceneGoal, TargetKeyframe, evaluate_scene};

fn arm_chain() -> TwoBoneChain {
    TwoBoneChain {
        name: "arm.R".to_string(),
        root: "shoulder.R".to_string(),
        mid: "elbow.R".to_string(),
        end: "wrist.R".to_string(),
        pole: Some("elbow_pole.R".to_string()),
        bend_hint: [0.0, -1.0, -1.0],
    }
}

fn gaze_chain() -> LookAtChain {
    LookAtChain {
        name: "gaze".to_string(),
        eye: "head".to_string(),
        forward: [0.0, 0.0, 1.0],
        up: [0.0, 1.0, 0.0],
        max_angle_rad: None,
    }
}

/// The staged scene's FK pose (probe-rig arm + head).
fn scene_pose() -> BTreeMap<String, IkPoint> {
    BTreeMap::from([
        ("head".to_string(), [0.0, 1.60, 0.0]),
        ("shoulder.R".to_string(), [-0.21, 1.42, 0.0]),
        ("elbow.R".to_string(), [-0.30, 1.16, 0.04]),
        ("wrist.R".to_string(), [-0.34, 0.90, 0.07]),
        ("elbow_pole.R".to_string(), [-0.52, 1.16, -0.30]),
    ])
}

/// The target keyframe: the elbow's authored position at
/// the key the hand goal aims at (segment lengths preserved
/// against the FK pose: |mid-root| and |target-mid| match
/// the FK chain's to 1e-6).
fn scene_keyframe() -> TargetKeyframe {
    TargetKeyframe {
        joints: BTreeMap::from([("elbow.R".to_string(), [-0.38956212, 1.21147732, 0.03969556])]),
    }
}

fn hand_goal() -> SceneGoal {
    SceneGoal::HandEffector {
        name: "hand-to-point".to_string(),
        chain: "arm.R".to_string(),
        target: [-0.55, 1.20, 0.25],
        hand_forward: [0.0, -0.28734789, 0.95782629],
        hand_up: [0.0, 1.0, 0.0],
    }
}

fn gaze_goal() -> SceneGoal {
    SceneGoal::LookAt {
        name: "gaze-at-point".to_string(),
        chain: "gaze".to_string(),
        target: [0.45, 1.55, 0.60],
    }
}

fn err_code<T>(res: torogao_format::ik::IkResult<T>) -> String {
    match res {
        Ok(_) => panic!("expected a refusal, got Ok"),
        Err(e) => e.code().to_string(),
    }
}

// ------------------------- validation -------------------------

#[test]
fn staged_scene_hand_goal_attains_position_and_orientation() {
    let report = evaluate_scene(
        12,
        &scene_pose(),
        &[arm_chain()],
        &[gaze_chain()],
        &[hand_goal()],
        Some(&scene_keyframe()),
        PoleSource::TargetKeyframe,
    )
    .unwrap();
    let g = &report.goals[0];
    assert!(
        g.position_error_mm < 0.001,
        "hand position error {} mm",
        g.position_error_mm
    );
    let ori = g.orientation_error_deg.expect("hand orientation part");
    assert!(ori < 0.001, "hand orientation error {ori} deg");
    assert_eq!(g.shortfall_mm, 0.0);
    assert!(g.statuses.contains(&IkStatus::Reached));
}

#[test]
fn staged_scene_look_at_goal_attains() {
    let report = evaluate_scene(
        12,
        &scene_pose(),
        &[arm_chain()],
        &[gaze_chain()],
        &[hand_goal(), gaze_goal()],
        Some(&scene_keyframe()),
        PoleSource::TargetKeyframe,
    )
    .unwrap();
    let g = &report.goals[1];
    let ori = g.orientation_error_deg.expect("gaze orientation part");
    assert!(ori < 0.001, "gaze orientation error {ori} deg");
    assert!(g.statuses.contains(&IkStatus::Reached));
}

#[test]
fn target_keyframe_pole_lands_mid_on_the_key() {
    let report = evaluate_scene(
        12,
        &scene_pose(),
        &[arm_chain()],
        &[gaze_chain()],
        &[hand_goal()],
        Some(&scene_keyframe()),
        PoleSource::TargetKeyframe,
    )
    .unwrap();
    let mid_err = report.goals[0].mid_error_mm.expect("mid measure");
    assert!(mid_err < 0.01, "mid error {mid_err} mm under target pole");
}

#[test]
fn twin_evaluation_is_byte_identical() {
    let run = || {
        evaluate_scene(
            12,
            &scene_pose(),
            &[arm_chain()],
            &[gaze_chain()],
            &[hand_goal(), gaze_goal()],
            Some(&scene_keyframe()),
            PoleSource::TargetKeyframe,
        )
        .unwrap()
    };
    let a = serde_json::to_string(&run()).unwrap();
    let b = serde_json::to_string(&run()).unwrap();
    assert_eq!(a, b, "twin scene evaluations must serialize identically");
}

// ------------------------- adversarial -------------------------

/// The pole-discipline control rig: a leg chain with
/// a = b = 0.45 m whose FK (raw) knee sits on the opposite
/// side of the root→target axis from the seated target
/// keyframe's knee — the L-309 configuration.
fn leg_chain() -> TwoBoneChain {
    TwoBoneChain {
        name: "leg.L".to_string(),
        root: "hip.L".to_string(),
        mid: "knee.L".to_string(),
        end: "ankle.L".to_string(),
        pole: Some("knee_pole.L".to_string()),
        bend_hint: [0.0, 0.0, 1.0],
    }
}

fn leg_pose() -> BTreeMap<String, IkPoint> {
    BTreeMap::from([
        ("hip.L".to_string(), [0.10, 0.95, 0.0]),
        // Raw-pose knee (the model's own bend).
        ("knee.L".to_string(), [0.10, 0.50984466, 0.09361239]),
        ("ankle.L".to_string(), [0.10, 0.40, 0.53]),
        ("knee_pole.L".to_string(), [0.10, 0.30, -0.40]),
    ])
}

fn leg_keyframe() -> TargetKeyframe {
    TargetKeyframe {
        joints: BTreeMap::from([("knee.L".to_string(), [0.10, 0.84015534, 0.43638761])]),
    }
}

fn leg_goal() -> SceneGoal {
    SceneGoal::TwoBone {
        name: "foot-to-seat".to_string(),
        chain: "leg.L".to_string(),
        target: [0.10, 0.40, 0.53],
    }
}

#[test]
fn pole_discipline_control_raw_pole_reads_ledger_class_worse() {
    let shipped = evaluate_scene(
        0,
        &leg_pose(),
        &[leg_chain()],
        &[],
        &[leg_goal()],
        Some(&leg_keyframe()),
        PoleSource::TargetKeyframe,
    )
    .unwrap();
    let control = evaluate_scene(
        0,
        &leg_pose(),
        &[leg_chain()],
        &[],
        &[leg_goal()],
        Some(&leg_keyframe()),
        PoleSource::RawPose,
    )
    .unwrap();
    let shipped_err = shipped.goals[0].mid_error_mm.expect("shipped mid");
    let control_err = control.goals[0].mid_error_mm.expect("control mid");
    println!("POLE-CONTROL shipped_mid_err_mm={shipped_err} raw_mid_err_mm={control_err}");
    assert!(
        shipped_err < 0.01,
        "target-keyframe pole mid error {shipped_err} mm"
    );
    assert!(
        (400.0..=550.0).contains(&control_err),
        "raw-pose pole mid error {control_err} mm must read in the ledger's 0.47-0.49 m class"
    );
    // Both attain the end goal exactly — the pole choice is
    // invisible in the end error and total in the mid error.
    assert!(shipped.goals[0].position_error_mm < 0.001);
    assert!(control.goals[0].position_error_mm < 0.001);
}

#[test]
fn unreachable_hand_goal_is_reported_with_its_shortfall() {
    let goal = SceneGoal::HandEffector {
        name: "hand-too-far".to_string(),
        chain: "arm.R".to_string(),
        target: [-1.20, 1.42, 0.0],
        hand_forward: [0.0, 0.0, 1.0],
        hand_up: [0.0, 1.0, 0.0],
    };
    let report = evaluate_scene(
        0,
        &scene_pose(),
        &[arm_chain()],
        &[],
        &[goal],
        Some(&scene_keyframe()),
        PoleSource::TargetKeyframe,
    )
    .unwrap();
    let g = &report.goals[0];
    assert!(g.statuses.contains(&IkStatus::TargetBeyondReach));
    // Shortfall of record for this geometry: 447.2 mm.
    assert!(
        (g.shortfall_mm - 447.207).abs() < 1.0,
        "shortfall {} mm",
        g.shortfall_mm
    );
    // The reported position error IS the shortfall — never
    // clamped into a pass.
    assert!((g.position_error_mm - g.shortfall_mm).abs() < 1e-6);
}

#[test]
fn degenerate_chain_is_refused_by_name() {
    // Zero-length upper segment: elbow coincides with shoulder.
    let mut pose = scene_pose();
    pose.insert("elbow.R".to_string(), [-0.21, 1.42, 0.0]);
    let code = err_code(evaluate_scene(
        0,
        &pose,
        &[arm_chain()],
        &[],
        &[hand_goal()],
        Some(&scene_keyframe()),
        PoleSource::TargetKeyframe,
    ));
    assert_eq!(code, "TG-IK-ZERO-SEGMENT");
}

#[test]
fn missing_keyframe_mid_is_refused_by_name() {
    let empty_kf = TargetKeyframe {
        joints: BTreeMap::new(),
    };
    let code = err_code(evaluate_scene(
        0,
        &scene_pose(),
        &[arm_chain()],
        &[],
        &[hand_goal()],
        Some(&empty_kf),
        PoleSource::TargetKeyframe,
    ));
    assert_eq!(code, "TG-IK-SCENE-KEYFRAME-MID-MISSING");
}

#[test]
fn unknown_chain_goal_is_refused_by_name() {
    let goal = SceneGoal::TwoBone {
        name: "ghost".to_string(),
        chain: "arm.L".to_string(),
        target: [0.0, 1.0, 0.0],
    };
    let code = err_code(evaluate_scene(
        0,
        &scene_pose(),
        &[arm_chain()],
        &[],
        &[goal],
        Some(&scene_keyframe()),
        PoleSource::TargetKeyframe,
    ));
    assert_eq!(code, "TG-IK-UNKNOWN-CHAIN");
}
