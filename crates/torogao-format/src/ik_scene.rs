//! Standalone runtime IK for general scene staging
//! (animation-parity AP-09; census layer 11 / gap G-4).
//!
//! [`crate::ik`] ships the analytic solvers and the
//! evaluator-side [`crate::ik::IkStage`], but until this
//! module they were exercised only inside the G-9 motion
//! -contact corrector and by a construction probe rig. This
//! module is the scene-staging surface a stager (human or
//! code) actually calls: named goals over a named pose, with
//! per-goal attainment measured and reported. It does not
//! modify the corrector and does not re-implement a solver:
//! every solve routes through [`crate::ik`].
//!
//! ## The goal kinds (the named operations)
//!
//! - [`SceneGoal::TwoBone`] — an end-effector position goal
//!   on a declared two-bone chain.
//! - [`SceneGoal::HandEffector`] — a hand goal: an
//!   end-effector position goal PLUS a hand-orientation goal
//!   (a desired hand forward direction). Position solves
//!   through the chain's two-bone solver; orientation solves
//!   through the look-at solver aimed from the solved wrist
//!   along the desired forward. Both errors are reported.
//! - [`SceneGoal::LookAt`] — a gaze goal on a declared
//!   look-at chain; attainment is the angle between the
//!   solved basis forward and the eye→target direction.
//!
//! The same named operations serve both surfaces of the
//! dual-usability rule: code calls [`evaluate_scene`]
//! directly to surgical precision, and the
//! `ik-scene-check` example drives the identical surface
//! from a staged-scene document a human stager authors.
//!
//! ## Pole discipline (ledger L-309, keeper for the L-74
//! class; rigging skill §7)
//!
//! A two-bone chain's bend plane is governed by the TARGET
//! KEYFRAME's pole, never by the raw (FK) pose's pole: with
//! root and end pinned and lengths fixed, the mid joint
//! lies on a circle around the root→end axis and the pole
//! alone chooses the point on it. The raw pose's pole
//! preserved a model's bend and landed the knees 0.47–0.49 m
//! from the seated keyframes' knees in the ledger's
//! evidence — worse than no correction. So
//! [`PoleSource::TargetKeyframe`] is the shipped default:
//! the pole point is derived from the target keyframe's own
//! mid-joint position (placed beyond the keyframe mid, on
//! its side of the axis). [`PoleSource::RawPose`] exists
//! only as the named control that demonstrates the
//! discipline does something; it is never the default.
//!
//! ## Attainment, never silent clamping
//!
//! Every goal's report carries its measured position error
//! (mm) and, where the goal has an orientation part, its
//! orientation error (degrees), against the AUTHORED goal.
//! A goal outside the chain's reach envelope is reported
//! with [`GoalAttainment::shortfall_mm`] naming the exact
//! shortfall and the solver's `TargetBeyondReach` status —
//! it is never projected silently into a pass. A degenerate
//! chain (a zero-length segment) is refused by name with
//! the solver's `TG-IK-ZERO-SEGMENT`; a target keyframe
//! that does not carry a needed mid joint is refused with
//! `TG-IK-SCENE-KEYFRAME-MID-MISSING`.
//!
//! ## Determinism
//!
//! Pure functions of their inputs, `BTreeMap` ordering
//! everywhere, no clocks, no RNG. Twin evaluations of the
//! same scene serialize byte-identically.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::TorogaoError;
use crate::ik::{IkPoint, IkResult, IkStage, IkStatus, LookAtChain, TwoBoneChain, solve_look_at};

fn refuse<T>(code: &str, message: impl Into<String>) -> IkResult<T> {
    Err(TorogaoError::new(code, message))
}

fn add(a: IkPoint, b: IkPoint) -> IkPoint {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: IkPoint, b: IkPoint) -> IkPoint {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: IkPoint, s: f64) -> IkPoint {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: IkPoint, b: IkPoint) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: IkPoint, b: IkPoint) -> IkPoint {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: IkPoint) -> f64 {
    dot(a, a).sqrt()
}

fn dist(a: IkPoint, b: IkPoint) -> f64 {
    length(sub(a, b))
}

/// The angle between two vectors, in degrees. Measurement
/// only (the solvers themselves take no inverse trig): the
/// angle is `atan2(|a×b|, a·b)`, stable at both ends of the
/// range.
fn angle_deg(a: IkPoint, b: IkPoint) -> f64 {
    let la = length(a);
    let lb = length(b);
    if la == 0.0 || lb == 0.0 {
        return 0.0;
    }
    let ua = scale(a, 1.0 / la);
    let ub = scale(b, 1.0 / lb);
    length(cross(ua, ub)).atan2(dot(ua, ub)).to_degrees()
}

/// Where a two-bone goal's pole point comes from. See the
/// module docs: the target keyframe governs (L-309).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PoleSource {
    /// The shipped discipline: the pole is derived from
    /// the target keyframe's mid-joint position.
    TargetKeyframe,
    /// The named control: the pole is derived from the raw
    /// FK pose's mid joint. Exists to demonstrate the
    /// discipline; never the default.
    RawPose,
}

/// An authored target keyframe for a staged scene: joint
/// positions at the key the goals aim at. Only the mid
/// joints of goal chains are read (for pole derivation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetKeyframe {
    /// Joint positions at the target key, by joint name.
    pub joints: BTreeMap<String, IkPoint>,
}

/// One authored scene goal, addressed by chain name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SceneGoal {
    /// An end-effector position goal on a two-bone chain.
    TwoBone {
        /// The goal's report name.
        name: String,
        /// The two-bone chain it drives.
        chain: String,
        /// Where the end joint is asked to go.
        target: IkPoint,
    },
    /// A hand goal: position plus hand orientation.
    HandEffector {
        /// The goal's report name.
        name: String,
        /// The two-bone arm chain it drives.
        chain: String,
        /// Where the hand (the chain's end joint) goes.
        target: IkPoint,
        /// The desired hand forward direction (need not be
        /// unit length; never zero).
        hand_forward: IkPoint,
        /// The hand's up hint for the orientation basis.
        hand_up: IkPoint,
    },
    /// A gaze goal on a look-at chain.
    LookAt {
        /// The goal's report name.
        name: String,
        /// The look-at chain it drives.
        chain: String,
        /// The point the eye is asked to look at.
        target: IkPoint,
    },
}

impl SceneGoal {
    /// The goal's report name.
    pub fn name(&self) -> &str {
        match self {
            SceneGoal::TwoBone { name, .. }
            | SceneGoal::HandEffector { name, .. }
            | SceneGoal::LookAt { name, .. } => name,
        }
    }

    /// The chain the goal drives.
    pub fn chain(&self) -> &str {
        match self {
            SceneGoal::TwoBone { chain, .. }
            | SceneGoal::HandEffector { chain, .. }
            | SceneGoal::LookAt { chain, .. } => chain,
        }
    }
}

/// One goal's measured attainment. Errors are against the
/// authored goal, in the units the field names carry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoalAttainment {
    /// The goal's name (as authored).
    pub goal: String,
    /// The chain the goal drove.
    pub chain: String,
    /// Position error of the end effector (or, for look-at,
    /// 0.0 — a gaze goal has no position part), in
    /// millimetres (rig units are metres).
    pub position_error_mm: f64,
    /// Orientation error in degrees, where the goal has an
    /// orientation part (hand-effector and look-at goals).
    pub orientation_error_deg: Option<f64>,
    /// Mid-joint error against the target keyframe's mid,
    /// in millimetres, where a target keyframe was supplied
    /// for this chain. This is the pole-discipline measure:
    /// it reads ~0 under the target keyframe's pole and
    /// large under the raw pose's pole.
    pub mid_error_mm: Option<f64>,
    /// For a goal outside the reach envelope: the exact
    /// shortfall, `|root→target| − (a + b)`, in
    /// millimetres. Zero for an attainable goal. The goal
    /// is reported with this number, never clamped into a
    /// pass.
    pub shortfall_mm: f64,
    /// The solver's named statuses for this goal's solve.
    pub statuses: Vec<IkStatus>,
}

/// The result of one [`evaluate_scene`]: the solved pose
/// (joint positions after IK, plus per-look-chain bases
/// from the underlying stage) and the per-goal attainment
/// account, in goal-authoring order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneReport {
    /// The frame the scene was evaluated at.
    pub frame: i64,
    /// Joint positions after IK, in name order.
    pub joints: BTreeMap<String, IkPoint>,
    /// Per-goal attainment, in goal-authoring order.
    pub goals: Vec<GoalAttainment>,
}

/// Derives a pole point from a mid-joint position: the
/// pole sits beyond the mid, on the mid's own side of the
/// root→end axis, at the mid's perpendicular distance
/// again past it (`mid + perp(mid)` where `perp` is taken
/// against the root→target axis). Any point on that ray
/// names the same bend plane; this placement is the
/// deterministic one of record.
pub fn pole_point_from_mid(root: IkPoint, end: IkPoint, mid: IkPoint) -> IkPoint {
    let axis = sub(end, root);
    let axis_len = length(axis);
    if axis_len == 0.0 {
        // No axis: the mid itself names the bend direction.
        return add(mid, sub(mid, root));
    }
    let dir = scale(axis, 1.0 / axis_len);
    let rel = sub(mid, root);
    let perp = sub(rel, scale(dir, dot(rel, dir)));
    add(mid, perp)
}

/// The reserved pose-map name under which a derived pole
/// point is injected for one chain.
fn pole_slot(chain_name: &str) -> String {
    format!("__ik_scene_pole::{chain_name}")
}

/// Evaluates one staged scene: applies every goal through
/// the [`IkStage`] built from `two_bone` / `look_at` chain
/// declarations over the FK `pose`, with two-bone poles
/// derived per `pole_source`, and measures every goal's
/// attainment against its authored target.
///
/// The chains' declared `pole` fields are NOT consulted
/// for the pole point (the scene surface derives it per
/// the L-309 discipline); a declaration must still carry
/// `Some(..)` — pole discipline at declaration time is the
/// solver module's contract and is not weakened here.
///
/// Refusals: the solver module's `TG-IK-*` codes surface
/// unchanged (unknown chain, zero segment, pole missing,
/// non-finite); a goal chain with no mid in the target
/// keyframe (under [`PoleSource::TargetKeyframe`]) refuses
/// `TG-IK-SCENE-KEYFRAME-MID-MISSING`; a hand goal with a
/// zero hand-forward refuses `TG-IK-ZERO-FORWARD`.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_scene(
    frame: i64,
    pose: &BTreeMap<String, IkPoint>,
    two_bone: &[TwoBoneChain],
    look_at: &[LookAtChain],
    goals: &[SceneGoal],
    keyframe: Option<&TargetKeyframe>,
    pole_source: PoleSource,
) -> IkResult<SceneReport> {
    // Rebuild the stage with scene-derived pole slots.
    let mut working_pose: BTreeMap<String, IkPoint> = pose.clone();
    let mut chains: Vec<TwoBoneChain> = Vec::with_capacity(two_bone.len());
    for chain in two_bone {
        let goal = goals.iter().find(|g| g.chain() == chain.name);
        let mut rewritten = chain.clone();
        if let Some(goal) = goal {
            if matches!(goal, SceneGoal::LookAt { .. }) {
                return refuse(
                    "TG-IK-BAD-CHAIN",
                    format!(
                        "goal {:?} addresses two-bone chain {:?} as a look-at goal",
                        goal.name(),
                        chain.name
                    ),
                );
            }
            let target = match goal {
                SceneGoal::TwoBone { target, .. } | SceneGoal::HandEffector { target, .. } => {
                    *target
                }
                SceneGoal::LookAt { .. } => unreachable!(),
            };
            let root = pose.get(&chain.root).copied().ok_or_else(|| {
                TorogaoError::new(
                    "TG-IK-UNKNOWN-JOINT",
                    format!(
                        "chain {:?} names joint {:?}, which the pose does not carry",
                        chain.name, chain.root
                    ),
                )
            })?;
            let mid_source = match pole_source {
                PoleSource::TargetKeyframe => {
                    let kf = keyframe.ok_or_else(|| {
                        TorogaoError::new(
                            "TG-IK-SCENE-KEYFRAME-MID-MISSING",
                            format!(
                                "chain {:?}: pole discipline needs a target keyframe, none supplied",
                                chain.name
                            ),
                        )
                    })?;
                    kf.joints.get(&chain.mid).copied().ok_or_else(|| {
                        TorogaoError::new(
                            "TG-IK-SCENE-KEYFRAME-MID-MISSING",
                            format!(
                                "chain {:?}: target keyframe carries no mid joint {:?}",
                                chain.name, chain.mid
                            ),
                        )
                    })?
                }
                PoleSource::RawPose => pose.get(&chain.mid).copied().ok_or_else(|| {
                    TorogaoError::new(
                        "TG-IK-UNKNOWN-JOINT",
                        format!(
                            "chain {:?} names joint {:?}, which the pose does not carry",
                            chain.name, chain.mid
                        ),
                    )
                })?,
            };
            let slot = pole_slot(&chain.name);
            working_pose.insert(slot.clone(), pole_point_from_mid(root, target, mid_source));
            rewritten.pole = Some(slot);
        }
        chains.push(rewritten);
    }
    let stage = IkStage::new(chains.clone(), look_at.to_vec())?;

    // Targets for the stage, in goal order (BTreeMap: the
    // stage reads them by chain name).
    let mut targets: BTreeMap<String, IkPoint> = BTreeMap::new();
    for goal in goals {
        let target = match goal {
            SceneGoal::TwoBone { target, .. }
            | SceneGoal::HandEffector { target, .. }
            | SceneGoal::LookAt { target, .. } => *target,
        };
        targets.insert(goal.chain().to_string(), target);
    }
    let solved = stage.apply(frame, &working_pose, &targets)?;

    // Measure attainment per goal, in authoring order.
    let mut attainments: Vec<GoalAttainment> = Vec::with_capacity(goals.len());
    for goal in goals {
        let statuses = solved
            .reports
            .get(goal.chain())
            .cloned()
            .unwrap_or_default();
        match goal {
            SceneGoal::LookAt { chain, target, .. } => {
                let look_chain = look_at.iter().find(|c| c.name == *chain).ok_or_else(|| {
                    TorogaoError::new(
                        "TG-IK-UNKNOWN-CHAIN",
                        format!("goal names look-at chain {chain:?}, not declared"),
                    )
                })?;
                let eye = *solved.joints.get(&look_chain.eye).ok_or_else(|| {
                    TorogaoError::new(
                        "TG-IK-UNKNOWN-JOINT",
                        format!("look-at chain {chain:?} eye joint absent from solved pose"),
                    )
                })?;
                let basis = solved.look_bases.get(chain).ok_or_else(|| {
                    TorogaoError::new(
                        "TG-IK-UNKNOWN-CHAIN",
                        format!("look-at chain {chain:?} produced no basis"),
                    )
                })?;
                let desired = sub(*target, eye);
                attainments.push(GoalAttainment {
                    goal: goal.name().to_string(),
                    chain: chain.clone(),
                    position_error_mm: 0.0,
                    orientation_error_deg: Some(angle_deg(basis.forward, desired)),
                    mid_error_mm: None,
                    shortfall_mm: 0.0,
                    statuses,
                });
            }
            SceneGoal::TwoBone { chain, target, .. }
            | SceneGoal::HandEffector { chain, target, .. } => {
                let chain_decl = chains.iter().find(|c| c.name == *chain).ok_or_else(|| {
                    TorogaoError::new(
                        "TG-IK-UNKNOWN-CHAIN",
                        format!("goal names two-bone chain {chain:?}, not declared"),
                    )
                })?;
                let end = *solved.joints.get(&chain_decl.end).ok_or_else(|| {
                    TorogaoError::new(
                        "TG-IK-UNKNOWN-JOINT",
                        format!("chain {chain:?} end joint absent from solved pose"),
                    )
                })?;
                let root = *pose.get(&chain_decl.root).ok_or_else(|| {
                    TorogaoError::new(
                        "TG-IK-UNKNOWN-JOINT",
                        format!("chain {chain:?} root joint absent from pose"),
                    )
                })?;
                let mid_fk = *pose.get(&chain_decl.mid).ok_or_else(|| {
                    TorogaoError::new(
                        "TG-IK-UNKNOWN-JOINT",
                        format!("chain {chain:?} mid joint absent from pose"),
                    )
                })?;
                let end_fk = *pose.get(&chain_decl.end).ok_or_else(|| {
                    TorogaoError::new(
                        "TG-IK-UNKNOWN-JOINT",
                        format!("chain {chain:?} end joint absent from pose"),
                    )
                })?;
                let seg_a = dist(root, mid_fk);
                let seg_b = dist(mid_fk, end_fk);
                let reach = seg_a + seg_b;
                let goal_dist = dist(root, *target);
                let shortfall_mm = if goal_dist > reach {
                    (goal_dist - reach) * 1000.0
                } else {
                    0.0
                };
                let mid_error_mm = match (keyframe, solved.joints.get(&chain_decl.mid)) {
                    (Some(kf), Some(solved_mid)) => kf
                        .joints
                        .get(&chain_decl.mid)
                        .map(|kf_mid| dist(*solved_mid, *kf_mid) * 1000.0),
                    _ => None,
                };
                let orientation_error_deg = match goal {
                    SceneGoal::HandEffector {
                        hand_forward,
                        hand_up,
                        ..
                    } => {
                        if length(*hand_forward) == 0.0 {
                            return refuse(
                                "TG-IK-ZERO-FORWARD",
                                format!("hand goal {:?} declares a zero hand-forward", goal.name()),
                            );
                        }
                        // The hand's current forward is its
                        // forearm direction in the FK pose; the
                        // orientation solve rotates it to the
                        // authored desired forward.
                        let current_forward = sub(end_fk, mid_fk);
                        let aim_target = add(end, *hand_forward);
                        let sol = solve_look_at(end, current_forward, *hand_up, aim_target, None)?;
                        Some(angle_deg(sol.basis.forward, *hand_forward))
                    }
                    _ => None,
                };
                attainments.push(GoalAttainment {
                    goal: goal.name().to_string(),
                    chain: chain.clone(),
                    position_error_mm: dist(end, *target) * 1000.0,
                    orientation_error_deg,
                    mid_error_mm,
                    shortfall_mm,
                    statuses,
                });
            }
        }
    }

    // The report's pose is the solved pose without the
    // injected pole slots (staging machinery, not joints).
    let joints: BTreeMap<String, IkPoint> = solved
        .joints
        .into_iter()
        .filter(|(name, _)| !name.starts_with("__ik_scene_pole::"))
        .collect();
    Ok(SceneReport {
        frame,
        joints,
        goals: attainments,
    })
}
