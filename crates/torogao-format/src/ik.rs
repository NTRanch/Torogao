//! Deterministic IK: the Tier-1 evaluator-side IK module
//! (animation-gap census layer 11 / gap G-4).
//!
//! The estate animation stack was FK-only at runtime: IK
//! existed in Blender authoring (the Rigify route) and never
//! in the evaluator. This module is the runtime half — a
//! named evaluation stage ([`IkStage`]) that runs over FK
//! joint positions and adjusts them toward effector targets,
//! held in this crate beside [`crate::motion_clip_eval`] so
//! torogao and lumen bundle the one implementation
//! independently (the facestate precedent).
//!
//! ## The contract
//!
//! - **Closed-form only.** The two-bone solver is the law of
//!   cosines: one square root, and the root angle derived
//!   from its cosine — no `acos`, no iteration anywhere. The
//!   look-at solver builds a cross-product orthonormal
//!   basis, with the optional cone clamp expressed through
//!   sine/cosine ratios — again no inverse trig, no
//!   iteration.
//! - **Integer frames only.** The stage takes `frame: i64`;
//!   there is no float-time parameter anywhere in the API.
//!   The solve itself is a pure function of the pose and the
//!   targets; the frame is carried through to the report so
//!   a consumer can pin the result to the frame it sampled.
//! - **Determinism.** Pure functions of their inputs,
//!   `BTreeMap` ordering everywhere a map is read or
//!   written, no clocks, no RNG, no hash-map iteration.
//!   Twin runs are bit-identical (the battery compares f64
//!   bit patterns and serialized bytes).
//! - **Degenerate cases by name, never NaN or panic.** A
//!   solve that completes reports what happened through
//!   [`IkStatus`] values; a solve that cannot complete
//!   refuses with a typed `TG-IK-*` error.
//! - **Pole discipline** (carried from the rigging skill
//!   into the runtime contract): a pole target is MANDATORY
//!   on every two-bone chain — a chain declared without one
//!   is an unfinished chain and the stage refuses it
//!   (`TG-IK-POLE-MISSING`). Poles are placed in the natural
//!   bend direction at authoring time (knees forward, elbows
//!   back/down), BEFORE the chain is posed, never left at a
//!   default. The runtime mirror of the skill's natural
//!   pre-bend rule: when the pole gives no bend plane (pole
//!   collinear with the chain axis), the plane falls back to
//!   the FK mid joint's own offset — the rig's authored
//!   pre-bend — then to the chain's recorded bend hint, then
//!   to a fixed canonical axis. The fallback is reported as
//!   [`IkStatus::PoleCollinear`], never silent.
//!
//! ## Two-bone statuses
//!
//! - [`IkStatus::Reached`] — the end joint sits on the
//!   target and nothing degenerate occurred.
//! - [`IkStatus::TargetBeyondReach`] — the target is past
//!   full extension; the end is clamped onto the
//!   root→target ray at distance a+b (segment lengths
//!   preserved exactly).
//! - [`IkStatus::TargetInsideMinReach`] — the target is
//!   closer than |a−b|; it is clamped outward to |a−b|
//!   along the same ray (segment lengths preserved).
//! - [`IkStatus::TargetAtRoot`] — the target coincides
//!   with the root, so the chain axis is undefined; the end
//!   sits on the root and the bend direction falls back to
//!   the pole (then the bend hint, then the FK end
//!   direction, then +X). In this one case the lower
//!   segment's length cannot also be preserved unless
//!   a == b; the end-on-target placement is the named
//!   behaviour and wins.
//! - [`IkStatus::PoleCollinear`] — the pole lies on the
//!   chain axis and names no bend plane; the fallback
//!   cascade above supplied the plane.
//!
//! ## Look-at statuses
//!
//! - [`IkStatus::TargetAtEye`] — the target coincides with
//!   the eye; the current forward is kept.
//! - [`IkStatus::UpCollinear`] — the up hint is parallel
//!   to the forward (or zero); the least-aligned canonical
//!   axis supplies the basis instead.
//! - [`IkStatus::ClampedToCone`] — a declared max angle
//!   limited the turn; the resulting forward sits exactly
//!   on the cone, in the plane of the old forward and the
//!   desired direction (for an exactly antiparallel
//!   target, the plane is fixed by the least-aligned
//!   canonical axis, deterministically).
//!
//! ## Refusals (`TG-IK-*`)
//!
//! - `TG-IK-POLE-MISSING` — a two-bone chain declares no
//!   pole, or the named pole point is absent from the pose.
//! - `TG-IK-ZERO-SEGMENT` — a targeted chain has a
//!   zero-length upper or lower segment.
//! - `TG-IK-ZERO-FORWARD` — a look-at chain declares a
//!   zero forward vector.
//! - `TG-IK-NON-FINITE` — any input coordinate (pose,
//!   target, chain data) is NaN or infinite.
//! - `TG-IK-UNKNOWN-JOINT` — a chain names a joint the pose
//!   does not carry.
//! - `TG-IK-UNKNOWN-CHAIN` — a target names a chain the
//!   stage does not declare.
//! - `TG-IK-DUPLICATE-CHAIN` — two chains share one name
//!   (targets address chains by name, so names are one
//!   namespace across both chain kinds).
//! - `TG-IK-BAD-CHAIN` — a chain declaration is malformed
//!   (an empty chain or joint name, a negative cone angle).
//!
//! Chains solve in declaration order, two-bone chains
//! first, then look-at chains; a chain that shares a joint
//! with an earlier chain sees the earlier chain's result.
//! A chain with no target is left exactly as FK placed it
//! and earns no report entry. A look-at chain moves no
//! joint: it produces an orientation basis in
//! [`IkPose::look_bases`] for the consumer to apply.
//!
//! The bend-plane collinearity floor is
//! [`BEND_PLANE_EPSILON`], an absolute length in rig units:
//! a pole whose perpendicular offset from the chain axis is
//! at or below it names no plane. Rig units are the pose's
//! own; estate rigs are metre-scale, where 1e-12 sits far
//! below any authored placement and far above f64 dust on
//! unit-scale coordinates.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{FormatResult, TorogaoError};

/// The IK module's typed error (the crate error).
pub type IkError = TorogaoError;
/// The IK module's result type.
pub type IkResult<T> = FormatResult<T>;

fn refuse<T>(code: &str, message: impl Into<String>) -> IkResult<T> {
    Err(TorogaoError::new(code, message))
}

/// A point or vector in rig space: `[x, y, z]`.
pub type IkPoint = [f64; 3];

/// The bend-plane collinearity floor, in rig units: a
/// perpendicular offset at or below this length names no
/// bend plane and engages the named fallbacks.
pub const BEND_PLANE_EPSILON: f64 = 1e-12;

/// What happened in one chain's solve. Every completed
/// solve reports at least one status; [`IkStatus::Reached`]
/// is reported exactly when no degenerate case occurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IkStatus {
    /// The target was met exactly; nothing degenerate
    /// occurred.
    Reached,
    /// Target past full extension; end clamped to a+b
    /// along the root→target ray.
    TargetBeyondReach,
    /// Target closer than |a−b|; clamped outward to |a−b|
    /// along the root→target ray.
    TargetInsideMinReach,
    /// Target coincides with the root; the end sits on the
    /// root and the bend direction fell back to the pole.
    TargetAtRoot,
    /// The pole names no bend plane; the FK mid joint, the
    /// bend hint, or a canonical axis supplied it.
    PoleCollinear,
    /// Look-at target coincides with the eye; the current
    /// forward was kept.
    TargetAtEye,
    /// The up hint was parallel to the forward (or zero);
    /// the least-aligned canonical axis supplied the basis.
    UpCollinear,
    /// A declared max angle limited the look-at turn; the
    /// forward sits exactly on the cone.
    ClampedToCone,
}

impl IkStatus {
    /// The status's contract name (the spelling the lane
    /// records and reports use).
    pub fn name(self) -> &'static str {
        match self {
            IkStatus::Reached => "Reached",
            IkStatus::TargetBeyondReach => "TargetBeyondReach",
            IkStatus::TargetInsideMinReach => "TargetInsideMinReach",
            IkStatus::TargetAtRoot => "TargetAtRoot",
            IkStatus::PoleCollinear => "PoleCollinear",
            IkStatus::TargetAtEye => "TargetAtEye",
            IkStatus::UpCollinear => "UpCollinear",
            IkStatus::ClampedToCone => "ClampedToCone",
        }
    }
}

/// One two-bone IK chain over three named joints, with its
/// mandatory pole and its recorded bend hint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwoBoneChain {
    /// Chain name (the namespace targets address).
    pub name: String,
    /// Root joint (shoulder, hip, …).
    pub root: String,
    /// Mid joint (elbow, knee, …).
    pub mid: String,
    /// End joint — the effector (wrist, ankle, …).
    pub end: String,
    /// The pole point's name in the pose map. Mandatory:
    /// `None` is an unfinished chain and the stage refuses
    /// it with `TG-IK-POLE-MISSING`.
    pub pole: Option<String>,
    /// The chain's recorded bend hint: the authored natural
    /// bend direction, used when neither the pole nor the
    /// FK mid joint names a bend plane. May be zero, in
    /// which case the canonical-axis fallback serves.
    pub bend_hint: IkPoint,
}

/// One look-at chain over a named eye joint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookAtChain {
    /// Chain name (the namespace targets address).
    pub name: String,
    /// Eye joint (its position comes from the pose).
    pub eye: String,
    /// The joint's current forward direction (need not be
    /// unit length; never zero).
    pub forward: IkPoint,
    /// Up hint for the basis (need not be unit length; a
    /// zero or parallel hint falls back by name).
    pub up: IkPoint,
    /// Optional max turn angle in radians (the cone). When
    /// present, the solved forward never turns farther
    /// than this from the current forward.
    pub max_angle_rad: Option<f64>,
}

/// A completed two-bone solve: the mid and end joint
/// positions, and what happened on the way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwoBoneSolution {
    /// Solved mid joint position.
    pub mid: IkPoint,
    /// Solved end joint position.
    pub end: IkPoint,
    /// Named outcomes, reach status first.
    pub statuses: Vec<IkStatus>,
}

/// An orthonormal look-at basis: `right × up == forward`,
/// all three unit length.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LookAtBasis {
    /// Basis right vector.
    pub right: IkPoint,
    /// Basis up vector.
    pub up: IkPoint,
    /// Basis forward vector (the solved gaze direction).
    pub forward: IkPoint,
}

/// A completed look-at solve: the basis, and what
/// happened on the way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookAtSolution {
    /// The solved orientation basis.
    pub basis: LookAtBasis,
    /// Named outcomes.
    pub statuses: Vec<IkStatus>,
}

// ---------------------------------------------------------------------
// Vector helpers (pure, fixed operation order).
// ---------------------------------------------------------------------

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

fn is_finite_point(p: IkPoint) -> bool {
    p[0].is_finite() && p[1].is_finite() && p[2].is_finite()
}

/// The component of `v` perpendicular to the unit vector
/// `axis`.
fn perp_component(v: IkPoint, axis: IkPoint) -> IkPoint {
    sub(v, scale(axis, dot(v, axis)))
}

/// The canonical axis least aligned with `v` (smallest
/// absolute dot; ties break in X, Y, Z order). The result's
/// cross with a unit `v` always has length ≥ √(2/3), so it
/// can always name a plane or a basis.
fn least_aligned_axis(v: IkPoint) -> IkPoint {
    let axes: [IkPoint; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut best = axes[0];
    let mut best_dot = dot(axes[0], v).abs();
    for axis in axes.into_iter().skip(1) {
        let d = dot(axis, v).abs();
        if d < best_dot {
            best = axis;
            best_dot = d;
        }
    }
    best
}

/// Refuses a non-finite point under the module's one
/// non-finite code, naming the value's role.
fn require_finite(role: &str, p: IkPoint) -> IkResult<()> {
    if is_finite_point(p) {
        Ok(())
    } else {
        refuse(
            "TG-IK-NON-FINITE",
            format!("{role} carries a non-finite coordinate: {p:?}"),
        )
    }
}

// ---------------------------------------------------------------------
// The two-bone solver.
// ---------------------------------------------------------------------

/// Solves one two-bone chain in closed form.
///
/// `root`, `mid_fk`, `end_fk` are the FK joint positions;
/// `pole` is the placed pole point; `bend_hint` is the
/// chain's recorded natural bend direction; `target` is
/// where the end joint is asked to go. Segment lengths are
/// taken from the FK positions (a = |mid−root|,
/// b = |end−mid|) and are preserved exactly in every
/// outcome except the named [`IkStatus::TargetAtRoot`]
/// case. Pure: the same inputs always return the same
/// bits.
pub fn solve_two_bone(
    root: IkPoint,
    mid_fk: IkPoint,
    end_fk: IkPoint,
    pole: IkPoint,
    bend_hint: IkPoint,
    target: IkPoint,
) -> IkResult<TwoBoneSolution> {
    require_finite("two-bone root", root)?;
    require_finite("two-bone mid", mid_fk)?;
    require_finite("two-bone end", end_fk)?;
    require_finite("two-bone pole", pole)?;
    require_finite("two-bone bend hint", bend_hint)?;
    require_finite("two-bone target", target)?;

    let upper = sub(mid_fk, root);
    let lower = sub(end_fk, mid_fk);
    let a = length(upper);
    let b = length(lower);
    if a == 0.0 || b == 0.0 {
        return refuse(
            "TG-IK-ZERO-SEGMENT",
            format!(
                "two-bone chain has a zero-length segment (upper {a}, lower {b}); \
                 a chain needs two real segments to bend"
            ),
        );
    }

    let to_target = sub(target, root);
    let d = length(to_target);
    let mut statuses: Vec<IkStatus> = Vec::new();

    if d == 0.0 {
        // The chain axis is undefined: the end sits on the
        // root and the bend direction falls back to the
        // pole, then the hint, then the FK end direction,
        // then +X (each step taken only when the previous
        // names no direction at all).
        statuses.push(IkStatus::TargetAtRoot);
        let bend_dir = unit_or_fallback_chain(
            sub(pole, root),
            [bend_hint, sub(end_fk, root), [1.0, 0.0, 0.0]],
        );
        return Ok(TwoBoneSolution {
            mid: add(root, scale(bend_dir, a)),
            end: root,
            statuses,
        });
    }

    let dir = scale(to_target, 1.0 / d);
    let full = a + b;
    let min_reach = (a - b).abs();
    let mut d_clamped = d;
    if d > full {
        statuses.push(IkStatus::TargetBeyondReach);
        d_clamped = full;
    } else if d < min_reach {
        statuses.push(IkStatus::TargetInsideMinReach);
        d_clamped = min_reach;
    }
    let end = add(root, scale(dir, d_clamped));

    // Law of cosines, acos-free: the mid's coordinate along
    // the axis is x = (a² − b² + d²) / 2d and its height off
    // the axis is h = √(a² − x²) — the module's one square
    // root per solve. The clamp guards f64 dust when the
    // chain sits exactly at full extension or full fold.
    let x = (a * a - b * b + d_clamped * d_clamped) / (2.0 * d_clamped);
    let h = (a * a - x * x).max(0.0).sqrt();

    // The bend plane: the pole's perpendicular component
    // owns it; the named fallbacks serve in order.
    let mut bend = perp_component(sub(pole, root), dir);
    if length(bend) <= BEND_PLANE_EPSILON {
        statuses.push(IkStatus::PoleCollinear);
        bend = perp_component(upper, dir);
        if length(bend) <= BEND_PLANE_EPSILON {
            bend = perp_component(bend_hint, dir);
            if length(bend) <= BEND_PLANE_EPSILON {
                bend = perp_component(least_aligned_axis(dir), dir);
            }
        }
    }
    let bend_dir = scale(bend, 1.0 / length(bend));

    if statuses.is_empty() {
        statuses.push(IkStatus::Reached);
    }
    Ok(TwoBoneSolution {
        mid: add(root, add(scale(dir, x), scale(bend_dir, h))),
        end,
        statuses,
    })
}

/// The first of `primary` and the `fallbacks` that names a
/// direction (length over the collinearity floor),
/// normalized; the last fallback is the constant +X, so
/// this always returns a unit vector.
fn unit_or_fallback_chain(primary: IkPoint, fallbacks: [IkPoint; 3]) -> IkPoint {
    for v in [primary, fallbacks[0], fallbacks[1], fallbacks[2]] {
        let len = length(v);
        if len > BEND_PLANE_EPSILON {
            return scale(v, 1.0 / len);
        }
    }
    [1.0, 0.0, 0.0]
}

// ---------------------------------------------------------------------
// The look-at solver.
// ---------------------------------------------------------------------

/// Builds the orthonormal basis around a unit `forward`,
/// with the up hint served by the named fallback when it
/// names no plane. Returns the basis and whether the
/// fallback served.
fn basis_around(forward: IkPoint, up: IkPoint) -> (LookAtBasis, bool) {
    let mut fell_back = false;
    let mut r = cross(up, forward);
    if length(r) <= BEND_PLANE_EPSILON {
        fell_back = true;
        r = cross(least_aligned_axis(forward), forward);
    }
    let right = scale(r, 1.0 / length(r));
    let up_out = cross(forward, right);
    (
        LookAtBasis {
            right,
            up: up_out,
            forward,
        },
        fell_back,
    )
}

/// Solves one look-at in closed form: the basis that aims
/// `forward` from `eye` toward `target`, honouring the
/// optional cone `max_angle_rad`.
///
/// The cone clamp is expressed through sine/cosine ratios
/// of the angle between the current and desired forwards
/// (whose cosine is their dot and whose sine is their
/// cross length) — no inverse trig is taken. Pure: the
/// same inputs always return the same bits.
pub fn solve_look_at(
    eye: IkPoint,
    forward: IkPoint,
    up: IkPoint,
    target: IkPoint,
    max_angle_rad: Option<f64>,
) -> IkResult<LookAtSolution> {
    require_finite("look-at eye", eye)?;
    require_finite("look-at forward", forward)?;
    require_finite("look-at up", up)?;
    require_finite("look-at target", target)?;
    if let Some(max) = max_angle_rad {
        if !max.is_finite() {
            return refuse(
                "TG-IK-NON-FINITE",
                format!("look-at cone angle is not finite: {max}"),
            );
        }
        if max < 0.0 {
            return refuse(
                "TG-IK-BAD-CHAIN",
                format!("look-at cone angle is negative: {max}"),
            );
        }
    }
    let forward_len = length(forward);
    if forward_len == 0.0 {
        return refuse(
            "TG-IK-ZERO-FORWARD",
            "look-at forward is the zero vector; a look-at chain needs a current facing",
        );
    }
    let current = scale(forward, 1.0 / forward_len);

    let desired = sub(target, eye);
    let desired_len = length(desired);
    if desired_len == 0.0 {
        let (basis, fell_back) = basis_around(current, up);
        let mut statuses = vec![IkStatus::TargetAtEye];
        if fell_back {
            statuses.push(IkStatus::UpCollinear);
        }
        return Ok(LookAtSolution { basis, statuses });
    }
    let mut aim = scale(desired, 1.0 / desired_len);
    let mut statuses: Vec<IkStatus> = Vec::new();

    if let Some(max) = max_angle_rad {
        let cos_a = dot(current, aim).clamp(-1.0, 1.0);
        let cos_max = max.cos();
        if cos_a < cos_max {
            statuses.push(IkStatus::ClampedToCone);
            let sin_a = length(cross(current, aim));
            if sin_a <= BEND_PLANE_EPSILON {
                // Exactly antiparallel: the turn plane is
                // fixed by the least-aligned canonical axis.
                let perp = perp_component(least_aligned_axis(current), current);
                let perp = scale(perp, 1.0 / length(perp));
                aim = add(scale(current, cos_max), scale(perp, max.sin()));
            } else {
                // aim' = current·sin(a−max)/sin(a) +
                //        aim·sin(max)/sin(a), with
                // sin(a−max) = sin(a)cos(max) − cos(a)sin(max).
                let sin_max = max.sin();
                let w_current = (sin_a * cos_max - cos_a * sin_max) / sin_a;
                let w_aim = sin_max / sin_a;
                aim = add(scale(current, w_current), scale(aim, w_aim));
                aim = scale(aim, 1.0 / length(aim));
            }
        }
    }

    let (basis, fell_back) = basis_around(aim, up);
    if fell_back {
        statuses.push(IkStatus::UpCollinear);
    }
    if statuses.is_empty() {
        statuses.push(IkStatus::Reached);
    }
    Ok(LookAtSolution { basis, statuses })
}

// ---------------------------------------------------------------------
// The stage.
// ---------------------------------------------------------------------

/// The result of one [`IkStage::apply`]: the adjusted pose
/// and the per-chain account of what the stage did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IkPose {
    /// The frame the stage was applied at (echoed from the
    /// call; the solve carries no float time).
    pub frame: i64,
    /// Joint positions after IK, in name order. Untouched
    /// joints are bit-identical to the input pose.
    pub joints: BTreeMap<String, IkPoint>,
    /// Per-chain named outcomes for every chain that had a
    /// target, in chain-name order.
    pub reports: BTreeMap<String, Vec<IkStatus>>,
    /// Per-look-chain orientation bases, in chain-name
    /// order. Look-at chains move no joint; the consumer
    /// applies the basis.
    pub look_bases: BTreeMap<String, LookAtBasis>,
}

/// The IK stage: a declared set of chains, applied to FK
/// joint positions as one named evaluation stage. Build it
/// through [`IkStage::new`], which enforces the contract's
/// declaration-time refusals (pole discipline, unique
/// names, finite chain data, a real forward).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IkStage {
    two_bone: Vec<TwoBoneChain>,
    look_at: Vec<LookAtChain>,
}

impl IkStage {
    /// Declares a stage, validating the chain set.
    pub fn new(two_bone: Vec<TwoBoneChain>, look_at: Vec<LookAtChain>) -> IkResult<IkStage> {
        let stage = IkStage { two_bone, look_at };
        stage.validate()?;
        Ok(stage)
    }

    /// The declared two-bone chains, in declaration order.
    pub fn two_bone_chains(&self) -> &[TwoBoneChain] {
        &self.two_bone
    }

    /// The declared look-at chains, in declaration order.
    pub fn look_at_chains(&self) -> &[LookAtChain] {
        &self.look_at
    }

    /// The declaration-time contract checks (also run by
    /// [`IkStage::new`]). A stage that arrived by
    /// deserialization rather than construction can be
    /// checked here before it is applied.
    pub fn validate(&self) -> IkResult<()> {
        let mut names: Vec<&str> = Vec::new();
        for chain in &self.two_bone {
            check_name(&mut names, &chain.name)?;
            for (role, joint) in [
                ("root", &chain.root),
                ("mid", &chain.mid),
                ("end", &chain.end),
            ] {
                if joint.is_empty() {
                    return refuse(
                        "TG-IK-BAD-CHAIN",
                        format!(
                            "two-bone chain {:?} has an empty {role} joint name",
                            chain.name
                        ),
                    );
                }
            }
            match &chain.pole {
                None => {
                    return refuse(
                        "TG-IK-POLE-MISSING",
                        format!(
                            "two-bone chain {:?} declares no pole; poles are mandatory \
                             on IK chains (pole discipline)",
                            chain.name
                        ),
                    );
                }
                Some(pole) if pole.is_empty() => {
                    return refuse(
                        "TG-IK-BAD-CHAIN",
                        format!("two-bone chain {:?} has an empty pole name", chain.name),
                    );
                }
                Some(_) => {}
            }
            require_finite("two-bone bend hint", chain.bend_hint)?;
        }
        for chain in &self.look_at {
            check_name(&mut names, &chain.name)?;
            if chain.eye.is_empty() {
                return refuse(
                    "TG-IK-BAD-CHAIN",
                    format!("look-at chain {:?} has an empty eye joint name", chain.name),
                );
            }
            require_finite("look-at forward", chain.forward)?;
            require_finite("look-at up", chain.up)?;
            if length(chain.forward) == 0.0 {
                return refuse(
                    "TG-IK-ZERO-FORWARD",
                    format!(
                        "look-at chain {:?} declares a zero forward vector",
                        chain.name
                    ),
                );
            }
            if let Some(max) = chain.max_angle_rad {
                if !max.is_finite() {
                    return refuse(
                        "TG-IK-NON-FINITE",
                        format!(
                            "look-at chain {:?} cone angle is not finite: {max}",
                            chain.name
                        ),
                    );
                }
                if max < 0.0 {
                    return refuse(
                        "TG-IK-BAD-CHAIN",
                        format!(
                            "look-at chain {:?} cone angle is negative: {max}",
                            chain.name
                        ),
                    );
                }
            }
        }
        Ok(())
    }

    /// Applies the stage to an FK pose at `frame`.
    ///
    /// `pose` maps joint names to FK positions; `targets`
    /// maps chain names to effector target points. Chains
    /// solve in declaration order (two-bone first, then
    /// look-at); a chain with no target is left exactly as
    /// FK placed it. The input pose is never mutated.
    pub fn apply(
        &self,
        frame: i64,
        pose: &BTreeMap<String, IkPoint>,
        targets: &BTreeMap<String, IkPoint>,
    ) -> IkResult<IkPose> {
        self.validate()?;
        for (name, point) in pose {
            require_finite(&format!("pose joint {name:?}"), *point)?;
        }
        for (name, point) in targets {
            require_finite(&format!("target for chain {name:?}"), *point)?;
            if !self.two_bone.iter().any(|c| c.name == *name)
                && !self.look_at.iter().any(|c| c.name == *name)
            {
                return refuse(
                    "TG-IK-UNKNOWN-CHAIN",
                    format!("target names chain {name:?}, which the stage does not declare"),
                );
            }
        }

        let mut joints: BTreeMap<String, IkPoint> = pose.clone();
        let mut reports: BTreeMap<String, Vec<IkStatus>> = BTreeMap::new();
        let mut look_bases: BTreeMap<String, LookAtBasis> = BTreeMap::new();

        for chain in &self.two_bone {
            let Some(target) = targets.get(&chain.name) else {
                continue;
            };
            let root = joint(&joints, &chain.root, &chain.name)?;
            let mid = joint(&joints, &chain.mid, &chain.name)?;
            let end = joint(&joints, &chain.end, &chain.name)?;
            let pole_name = chain.pole.as_deref().unwrap_or_default();
            let pole = joints.get(pole_name).copied().ok_or_else(|| {
                TorogaoError::new(
                    "TG-IK-POLE-MISSING",
                    format!(
                        "two-bone chain {:?} pole point {pole_name:?} is absent from the pose; \
                         poles are mandatory on IK chains (pole discipline)",
                        chain.name
                    ),
                )
            })?;
            let solved = solve_two_bone(root, mid, end, pole, chain.bend_hint, *target)?;
            joints.insert(chain.mid.clone(), solved.mid);
            joints.insert(chain.end.clone(), solved.end);
            reports.insert(chain.name.clone(), solved.statuses);
        }

        for chain in &self.look_at {
            let Some(target) = targets.get(&chain.name) else {
                continue;
            };
            let eye = joint(&joints, &chain.eye, &chain.name)?;
            let solved = solve_look_at(eye, chain.forward, chain.up, *target, chain.max_angle_rad)?;
            look_bases.insert(chain.name.clone(), solved.basis);
            reports.insert(chain.name.clone(), solved.statuses);
        }

        Ok(IkPose {
            frame,
            joints,
            reports,
            look_bases,
        })
    }
}

/// Registers one chain name in the stage namespace,
/// refusing empties and duplicates.
fn check_name<'a>(names: &mut Vec<&'a str>, name: &'a str) -> IkResult<()> {
    if name.is_empty() {
        return refuse("TG-IK-BAD-CHAIN", "a chain declares an empty name");
    }
    if names.contains(&name) {
        return refuse(
            "TG-IK-DUPLICATE-CHAIN",
            format!("chain name {name:?} is declared twice; targets address chains by name"),
        );
    }
    names.push(name);
    Ok(())
}

/// Reads one named joint from the pose, refusing by name
/// when the pose does not carry it.
fn joint(pose: &BTreeMap<String, IkPoint>, name: &str, chain: &str) -> IkResult<IkPoint> {
    pose.get(name).copied().ok_or_else(|| {
        TorogaoError::new(
            "TG-IK-UNKNOWN-JOINT",
            format!("chain {chain:?} names joint {name:?}, which the pose does not carry"),
        )
    })
}

// ---------------------------------------------------------------------
// Battery: half validation, half adversarial.
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const TOL: f64 = 1e-9;

    fn dist(a: IkPoint, b: IkPoint) -> f64 {
        length(sub(a, b))
    }

    fn assert_point(actual: IkPoint, expected: IkPoint, tol: f64, what: &str) {
        assert!(
            dist(actual, expected) <= tol,
            "{what}: {actual:?} != {expected:?} (tol {tol})"
        );
    }

    fn assert_unit(v: IkPoint, what: &str) {
        assert!(
            (length(v) - 1.0).abs() <= 1e-9,
            "{what}: |{v:?}| = {}",
            length(v)
        );
    }

    fn err_code<T>(res: IkResult<T>) -> String {
        match res {
            Ok(_) => panic!("expected a refusal, got Ok"),
            Err(e) => e.code().to_string(),
        }
    }

    /// The standard arm fixture: a = |(1, .25, 0)|, b = 1.
    fn arm() -> (IkPoint, IkPoint, IkPoint) {
        ([0.0, 0.0, 0.0], [1.0, 0.25, 0.0], [2.0, 0.25, 0.0])
    }

    fn arm_stage() -> IkStage {
        IkStage::new(
            vec![TwoBoneChain {
                name: "arm.R".to_string(),
                root: "shoulder".to_string(),
                mid: "elbow".to_string(),
                end: "wrist".to_string(),
                pole: Some("elbow_pole".to_string()),
                bend_hint: [0.0, 0.0, -1.0],
            }],
            vec![],
        )
        .unwrap()
    }

    fn arm_pose() -> BTreeMap<String, IkPoint> {
        BTreeMap::from([
            ("shoulder".to_string(), [0.0, 1.4, 0.0]),
            ("elbow".to_string(), [0.3, 1.1, 0.05]),
            ("wrist".to_string(), [0.35, 0.85, 0.1]),
            ("elbow_pole".to_string(), [0.55, 1.1, -0.4]),
            ("hips".to_string(), [0.0, 1.0, 0.0]),
        ])
    }

    // ------------------------- validation -------------------------

    #[test]
    fn two_bone_reaches_a_reachable_target() {
        let (root, mid, end) = arm();
        let a = dist(mid, root);
        let b = dist(end, mid);
        let target = [1.2, 0.8, 0.3];
        let sol = solve_two_bone(root, mid, end, [1.0, 1.0, 0.0], [0.0, 1.0, 0.0], target).unwrap();
        assert_eq!(sol.statuses, vec![IkStatus::Reached]);
        assert_point(sol.end, target, TOL, "end on target");
        assert!(
            (dist(sol.mid, root) - a).abs() <= TOL,
            "upper length preserved"
        );
        assert!(
            (dist(sol.end, sol.mid) - b).abs() <= TOL,
            "lower length preserved"
        );
    }

    #[test]
    fn two_bone_beyond_reach_clamps_along_the_ray() {
        let (root, mid, end) = arm();
        let full = dist(mid, root) + dist(end, mid);
        let sol = solve_two_bone(
            root,
            mid,
            end,
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [10.0, 0.0, 0.0],
        )
        .unwrap();
        assert_eq!(sol.statuses, vec![IkStatus::TargetBeyondReach]);
        assert_point(
            sol.end,
            [full, 0.0, 0.0],
            TOL,
            "end clamped to a+b on the ray",
        );
        assert!((dist(sol.mid, root) - dist(mid, root)).abs() <= TOL);
        assert!((dist(sol.end, sol.mid) - dist(end, mid)).abs() <= TOL);
    }

    #[test]
    fn two_bone_inside_min_reach_clamps_outward() {
        // a = 2, b = 0.6, min reach 1.4; target at 0.5.
        let root = [0.0, 0.0, 0.0];
        let mid = [2.0, 0.0, 0.0];
        let end = [2.6, 0.0, 0.0];
        let sol = solve_two_bone(
            root,
            mid,
            end,
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.5, 0.0, 0.0],
        )
        .unwrap();
        assert_eq!(sol.statuses, vec![IkStatus::TargetInsideMinReach]);
        assert_point(sol.end, [1.4, 0.0, 0.0], TOL, "end clamped out to |a-b|");
        assert!((dist(sol.mid, root) - 2.0).abs() <= TOL);
        assert!((dist(sol.end, sol.mid) - 0.6).abs() <= TOL);
    }

    #[test]
    fn two_bone_target_at_root_uses_the_pole_direction() {
        let (root, mid, end) = arm();
        let a = dist(mid, root);
        let sol = solve_two_bone(root, mid, end, [0.0, 1.0, 0.0], [0.0, 1.0, 0.0], root).unwrap();
        assert_eq!(sol.statuses, vec![IkStatus::TargetAtRoot]);
        assert_eq!(sol.end, root, "end sits exactly on the root");
        assert!(
            (dist(sol.mid, root) - a).abs() <= TOL,
            "mid at upper length along the pole direction"
        );
        assert!(
            sol.mid[1] > 0.0,
            "bend followed the pole upward: {:?}",
            sol.mid
        );
    }

    #[test]
    fn two_bone_pole_collinear_falls_back_to_fk_mid() {
        // Axis along +X; the pole sits exactly on it.
        let root = [0.0, 0.0, 0.0];
        let mid = [1.0, 0.5, 0.0];
        let end = [2.0, 0.5, 0.0];
        let sol = solve_two_bone(
            root,
            mid,
            end,
            [3.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.6, 0.0, 0.0],
        )
        .unwrap();
        assert!(
            sol.statuses.contains(&IkStatus::PoleCollinear),
            "statuses: {:?}",
            sol.statuses
        );
        assert!(
            sol.mid[1] > 0.1,
            "bend followed the FK mid's side: {:?}",
            sol.mid
        );
        assert!((dist(sol.mid, root) - dist(mid, root)).abs() <= TOL);
        assert!((dist(sol.end, sol.mid) - dist(end, mid)).abs() <= TOL);
    }

    #[test]
    fn two_bone_pole_collinear_straight_chain_uses_bend_hint() {
        // Perfectly straight FK chain AND a collinear pole:
        // only the recorded bend hint names a plane.
        let root = [0.0, 0.0, 0.0];
        let mid = [1.0, 0.0, 0.0];
        let end = [2.0, 0.0, 0.0];
        let sol = solve_two_bone(
            root,
            mid,
            end,
            [5.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.2, 0.0, 0.0],
        )
        .unwrap();
        assert!(sol.statuses.contains(&IkStatus::PoleCollinear));
        assert!(
            sol.mid[2] > 0.1,
            "bend followed the hint toward +Z: {:?}",
            sol.mid
        );
    }

    #[test]
    fn two_bone_bend_follows_the_pole_side() {
        let root = [0.0, 0.0, 0.0];
        let mid = [1.0, 0.1, 0.0];
        let end = [2.0, 0.1, 0.0];
        let target = [1.6, 0.0, 0.0];
        let up = solve_two_bone(root, mid, end, [1.0, 5.0, 0.0], [0.0, 1.0, 0.0], target).unwrap();
        let down =
            solve_two_bone(root, mid, end, [1.0, -5.0, 0.0], [0.0, 1.0, 0.0], target).unwrap();
        assert!(up.mid[1] > 0.0, "pole above bends up: {:?}", up.mid);
        assert!(down.mid[1] < 0.0, "pole below bends down: {:?}", down.mid);
    }

    #[test]
    fn look_at_basis_is_orthonormal_and_aimed() {
        let sol = solve_look_at(
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.5, 0.5],
            None,
        )
        .unwrap();
        assert_eq!(sol.statuses, vec![IkStatus::Reached]);
        let basis = sol.basis;
        assert_unit(basis.right, "right");
        assert_unit(basis.up, "up");
        assert_unit(basis.forward, "forward");
        assert!(dot(basis.right, basis.up).abs() <= TOL);
        assert!(dot(basis.right, basis.forward).abs() <= TOL);
        assert!(dot(basis.up, basis.forward).abs() <= TOL);
        assert_point(
            cross(basis.right, basis.up),
            basis.forward,
            TOL,
            "right x up == forward",
        );
        let want = scale([1.0, 0.5, 0.5], 1.0 / length([1.0, 0.5, 0.5]));
        assert_point(basis.forward, want, TOL, "forward aims at the target");
    }

    #[test]
    fn look_at_target_at_eye_keeps_the_forward() {
        let eye = [0.25, 1.6, 0.0];
        let sol = solve_look_at(eye, [0.0, 0.0, 2.0], [0.0, 1.0, 0.0], eye, None).unwrap();
        assert_eq!(sol.statuses, vec![IkStatus::TargetAtEye]);
        assert_point(
            sol.basis.forward,
            [0.0, 0.0, 1.0],
            TOL,
            "forward kept (normalized)",
        );
    }

    #[test]
    fn look_at_up_collinear_falls_back() {
        // Looking straight up with an up hint parallel to
        // the forward.
        let sol = solve_look_at(
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 3.0, 0.0],
            [0.0, 5.0, 0.0],
            None,
        )
        .unwrap();
        assert_eq!(sol.statuses, vec![IkStatus::UpCollinear]);
        assert_unit(sol.basis.right, "right");
        assert_unit(sol.basis.up, "up");
        assert!(dot(sol.basis.right, sol.basis.forward).abs() <= TOL);
    }

    #[test]
    fn look_at_within_the_cone_is_unclamped() {
        // Target 10 degrees off a +X forward, cone 30.
        let target = [1.0, 0.17364817766693033, 0.0]; // tan(10 deg) ~ 0.1763; direction normalized below
        let sol = solve_look_at(
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            target,
            Some(30.0_f64.to_radians()),
        )
        .unwrap();
        assert_eq!(sol.statuses, vec![IkStatus::Reached]);
        let want = scale(target, 1.0 / length(target));
        assert_point(
            sol.basis.forward,
            want,
            TOL,
            "forward reaches the target inside the cone",
        );
    }

    #[test]
    fn look_at_clamped_to_the_cone() {
        // Target 90 degrees off, cone 30: the forward stops
        // exactly on the cone, in the turn plane.
        let max = 30.0_f64.to_radians();
        let sol = solve_look_at(
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 5.0, 0.0],
            Some(max),
        )
        .unwrap();
        assert_eq!(sol.statuses, vec![IkStatus::ClampedToCone]);
        let f = sol.basis.forward;
        assert!(
            (dot(f, [1.0, 0.0, 0.0]) - max.cos()).abs() <= TOL,
            "forward sits on the cone"
        );
        assert!(f[1] > 0.0, "turned toward the target side");
        assert!(f[2].abs() <= TOL, "stayed in the turn plane");
    }

    #[test]
    fn stage_applies_a_chain_and_reports() {
        let stage = arm_stage();
        let pose = arm_pose();
        let targets = BTreeMap::from([("arm.R".to_string(), [0.45, 1.25, 0.35])]);
        let out = stage.apply(42, &pose, &targets).unwrap();
        assert_eq!(out.frame, 42, "frame echoed, integer only");
        assert_point(
            out.joints["wrist"],
            [0.45, 1.25, 0.35],
            TOL,
            "wrist on target",
        );
        assert_eq!(out.reports["arm.R"], vec![IkStatus::Reached]);
        assert_eq!(
            out.joints["hips"], pose["hips"],
            "untouched joint bit-identical"
        );
        let a = dist(pose["elbow"], pose["shoulder"]);
        assert!((dist(out.joints["elbow"], out.joints["shoulder"]) - a).abs() <= TOL);
    }

    #[test]
    fn stage_look_at_produces_a_basis_and_moves_no_joint() {
        let stage = IkStage::new(
            vec![],
            vec![LookAtChain {
                name: "gaze".to_string(),
                eye: "head".to_string(),
                forward: [0.0, 0.0, 1.0],
                up: [0.0, 1.0, 0.0],
                max_angle_rad: None,
            }],
        )
        .unwrap();
        let pose = BTreeMap::from([("head".to_string(), [0.0, 1.6, 0.0])]);
        let targets = BTreeMap::from([("gaze".to_string(), [0.5, 1.7, 0.8])]);
        let out = stage.apply(7, &pose, &targets).unwrap();
        assert_eq!(out.joints["head"], pose["head"], "look-at moves no joint");
        let basis = out.look_bases["gaze"];
        let want = scale([0.5, 0.1, 0.8], 1.0 / length([0.5, 0.1, 0.8]));
        assert_point(basis.forward, want, TOL, "gaze aims at the target");
        assert_eq!(out.reports["gaze"], vec![IkStatus::Reached]);
    }

    #[test]
    fn stage_without_targets_leaves_the_pose_exactly() {
        let stage = arm_stage();
        let pose = arm_pose();
        let out = stage.apply(0, &pose, &BTreeMap::new()).unwrap();
        assert_eq!(out.joints, pose, "FK stands, bit for bit");
        assert!(out.reports.is_empty());
        assert!(out.look_bases.is_empty());
    }

    #[test]
    fn stage_twin_runs_are_bit_identical() {
        let stage = IkStage::new(
            vec![TwoBoneChain {
                name: "arm.R".to_string(),
                root: "shoulder".to_string(),
                mid: "elbow".to_string(),
                end: "wrist".to_string(),
                pole: Some("elbow_pole".to_string()),
                bend_hint: [0.0, 0.0, -1.0],
            }],
            vec![LookAtChain {
                name: "gaze".to_string(),
                eye: "elbow".to_string(),
                forward: [0.0, 0.0, 1.0],
                up: [0.0, 1.0, 0.0],
                max_angle_rad: Some(0.5),
            }],
        )
        .unwrap();
        let pose = arm_pose();
        // Beyond-reach arm target (exercises the clamp) and
        // a gaze target past the cone (exercises the clamp).
        let targets = BTreeMap::from([
            ("arm.R".to_string(), [0.9, 1.3, 0.9]),
            ("gaze".to_string(), [0.5, 1.7, 0.8]),
        ]);
        let one = stage.apply(11, &pose, &targets).unwrap();
        let two = stage.apply(11, &pose, &targets).unwrap();
        assert_eq!(
            serde_json::to_string(&one).unwrap(),
            serde_json::to_string(&two).unwrap(),
            "serialized outputs identical"
        );
        for (name, p) in &one.joints {
            for i in 0..3 {
                assert_eq!(
                    p[i].to_bits(),
                    two.joints[name][i].to_bits(),
                    "{name}[{i}] bits"
                );
            }
        }
        assert_eq!(one.reports["arm.R"], vec![IkStatus::TargetBeyondReach]);
    }

    #[test]
    fn status_names_match_the_contract() {
        assert_eq!(IkStatus::Reached.name(), "Reached");
        assert_eq!(IkStatus::TargetBeyondReach.name(), "TargetBeyondReach");
        assert_eq!(
            IkStatus::TargetInsideMinReach.name(),
            "TargetInsideMinReach"
        );
        assert_eq!(IkStatus::TargetAtRoot.name(), "TargetAtRoot");
        assert_eq!(IkStatus::PoleCollinear.name(), "PoleCollinear");
        assert_eq!(IkStatus::TargetAtEye.name(), "TargetAtEye");
        assert_eq!(IkStatus::UpCollinear.name(), "UpCollinear");
        assert_eq!(IkStatus::ClampedToCone.name(), "ClampedToCone");
    }

    // ------------------------- adversarial -------------------------

    #[test]
    fn pole_missing_is_refused_at_declaration() {
        let res = IkStage::new(
            vec![TwoBoneChain {
                name: "arm".to_string(),
                root: "s".to_string(),
                mid: "e".to_string(),
                end: "w".to_string(),
                pole: None,
                bend_hint: [0.0, 1.0, 0.0],
            }],
            vec![],
        );
        assert_eq!(err_code(res), "TG-IK-POLE-MISSING");
    }

    #[test]
    fn pole_point_missing_from_the_pose_is_refused() {
        let stage = arm_stage();
        let mut pose = arm_pose();
        pose.remove("elbow_pole");
        let targets = BTreeMap::from([("arm.R".to_string(), [0.45, 1.25, 0.35])]);
        assert_eq!(
            err_code(stage.apply(0, &pose, &targets)),
            "TG-IK-POLE-MISSING"
        );
    }

    #[test]
    fn zero_length_upper_segment_is_refused() {
        let res = solve_two_bone(
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.5, 0.0, 0.0],
        );
        assert_eq!(err_code(res), "TG-IK-ZERO-SEGMENT");
    }

    #[test]
    fn zero_length_lower_segment_is_refused() {
        let res = solve_two_bone(
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.5, 0.0, 0.0],
        );
        assert_eq!(err_code(res), "TG-IK-ZERO-SEGMENT");
    }

    #[test]
    fn nonfinite_target_is_refused() {
        let (root, mid, end) = arm();
        let res = solve_two_bone(
            root,
            mid,
            end,
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [f64::NAN, 0.0, 0.0],
        );
        assert_eq!(err_code(res), "TG-IK-NON-FINITE");
    }

    #[test]
    fn nonfinite_pose_point_is_refused_even_when_untargeted() {
        let stage = arm_stage();
        let mut pose = arm_pose();
        pose.insert("junk".to_string(), [f64::INFINITY, 0.0, 0.0]);
        let targets = BTreeMap::from([("arm.R".to_string(), [0.45, 1.25, 0.35])]);
        assert_eq!(
            err_code(stage.apply(0, &pose, &targets)),
            "TG-IK-NON-FINITE"
        );
    }

    #[test]
    fn zero_forward_is_refused_at_declaration() {
        let res = IkStage::new(
            vec![],
            vec![LookAtChain {
                name: "gaze".to_string(),
                eye: "head".to_string(),
                forward: [0.0, 0.0, 0.0],
                up: [0.0, 1.0, 0.0],
                max_angle_rad: None,
            }],
        );
        assert_eq!(err_code(res), "TG-IK-ZERO-FORWARD");
    }

    #[test]
    fn unknown_joint_is_refused() {
        let stage = IkStage::new(
            vec![TwoBoneChain {
                name: "arm".to_string(),
                root: "nope".to_string(),
                mid: "e".to_string(),
                end: "w".to_string(),
                pole: Some("p".to_string()),
                bend_hint: [0.0, 1.0, 0.0],
            }],
            vec![],
        )
        .unwrap();
        let pose = BTreeMap::from([
            ("e".to_string(), [1.0, 0.0, 0.0]),
            ("w".to_string(), [2.0, 0.0, 0.0]),
            ("p".to_string(), [1.0, 1.0, 0.0]),
        ]);
        let targets = BTreeMap::from([("arm".to_string(), [1.0, 0.5, 0.0])]);
        assert_eq!(
            err_code(stage.apply(0, &pose, &targets)),
            "TG-IK-UNKNOWN-JOINT"
        );
    }

    #[test]
    fn unknown_chain_target_is_refused() {
        let stage = arm_stage();
        let targets = BTreeMap::from([("nope".to_string(), [0.0, 0.0, 0.0])]);
        assert_eq!(
            err_code(stage.apply(0, &arm_pose(), &targets)),
            "TG-IK-UNKNOWN-CHAIN"
        );
    }

    #[test]
    fn duplicate_chain_names_are_refused_across_kinds() {
        let res = IkStage::new(
            vec![TwoBoneChain {
                name: "x".to_string(),
                root: "s".to_string(),
                mid: "e".to_string(),
                end: "w".to_string(),
                pole: Some("p".to_string()),
                bend_hint: [0.0, 1.0, 0.0],
            }],
            vec![LookAtChain {
                name: "x".to_string(),
                eye: "head".to_string(),
                forward: [0.0, 0.0, 1.0],
                up: [0.0, 1.0, 0.0],
                max_angle_rad: None,
            }],
        );
        assert_eq!(err_code(res), "TG-IK-DUPLICATE-CHAIN");
    }

    #[test]
    fn pole_abuse_drag_never_flips_or_corkscrews() {
        // The rigging skill's gate case: drag the pole
        // across the chain's plane. While the pole owns the
        // plane the bend must track it continuously; at the
        // crossing the named fallback engages; no solve may
        // produce NaN or break a segment length.
        let root = [0.0, 0.0, 0.0];
        let mid = [1.0, 0.3, 0.0];
        let end = [2.0, 0.3, 0.0];
        let target = [1.4, 0.3, 0.0];
        let a = dist(mid, root);
        let b = dist(end, mid);
        // The crossing: pole offset s where (1, 0.3+s, 0)
        // becomes parallel to the root->target direction.
        let s0 = 0.3 / 1.4 - 0.3;
        let mut mids: Vec<(f64, IkPoint)> = Vec::new();
        for i in -20..=20 {
            let s = f64::from(i) * 0.1;
            let pole = [1.0, 0.3 + s, 0.0];
            let sol = solve_two_bone(root, mid, end, pole, [0.0, 1.0, 0.0], target)
                .unwrap_or_else(|e| panic!("drag step s={s} refused: {e}"));
            assert!(
                is_finite_point(sol.mid) && is_finite_point(sol.end),
                "drag step s={s} produced a non-finite point"
            );
            assert!(
                (dist(sol.mid, root) - a).abs() <= TOL,
                "upper length at s={s}"
            );
            assert!(
                (dist(sol.end, sol.mid) - b).abs() <= TOL,
                "lower length at s={s}"
            );
            mids.push((s, sol.mid));
        }
        // Continuity between adjacent drag steps that both
        // sit clear of the collinear window: the mid may
        // not jump (a jump is a flip; a flip is a failure).
        for pair in mids.windows(2) {
            let (s_prev, m_prev) = pair[0];
            let (s_cur, m_cur) = pair[1];
            if (s_prev - s0).abs() > 0.5 && (s_cur - s0).abs() > 0.5 {
                assert!(
                    dist(m_cur, m_prev) < 0.5,
                    "mid jumped {} between s={s_prev} and s={s_cur} (flip/corkscrew)",
                    dist(m_cur, m_prev)
                );
            }
        }
        // Exactly on the plane: the named fallback engages
        // and the solve still lands cleanly.
        let dir = scale(sub(target, root), 1.0 / dist(target, root));
        let pole_on_axis = add(root, scale(dir, 2.0));
        let sol = solve_two_bone(root, mid, end, pole_on_axis, [0.0, 1.0, 0.0], target).unwrap();
        assert!(sol.statuses.contains(&IkStatus::PoleCollinear));
        assert!((dist(sol.mid, root) - a).abs() <= TOL);
        assert!((dist(sol.end, sol.mid) - b).abs() <= TOL);
    }

    #[test]
    fn target_exactly_at_full_extension_is_reached_not_clamped() {
        let root = [0.0, 0.0, 0.0];
        let mid = [1.0, 0.0, 0.0];
        let end = [2.0, 0.0, 0.0];
        let sol = solve_two_bone(root, mid, end, [0.0, 1.0, 0.0], [0.0, 1.0, 0.0], end).unwrap();
        assert_eq!(sol.statuses, vec![IkStatus::Reached]);
        assert_point(
            sol.mid,
            mid,
            TOL,
            "mid stays on the segment at full extension",
        );
        assert_point(sol.end, end, TOL, "end on target");
    }

    #[test]
    fn equal_segments_with_target_near_root_stay_finite() {
        // a == b == 1, min reach 0: a target a hair from
        // the root must not divide by the clamped distance
        // or NaN the height.
        let root = [0.0, 0.0, 0.0];
        let mid = [1.0, 0.0, 0.0];
        let end = [2.0, 0.0, 0.0];
        let target = [1e-9, 0.0, 0.0];
        let sol = solve_two_bone(root, mid, end, [0.0, 1.0, 0.0], [0.0, 1.0, 0.0], target).unwrap();
        assert!(is_finite_point(sol.mid) && is_finite_point(sol.end));
        assert_point(sol.end, target, TOL, "end on the near-root target");
        assert!(
            (dist(sol.mid, root) - 1.0).abs() <= 1e-6,
            "upper length holds"
        );
        assert!(
            (dist(sol.end, sol.mid) - 1.0).abs() <= 1e-6,
            "lower length holds"
        );
    }

    #[test]
    fn look_at_antiparallel_target_clamps_deterministically() {
        let max = 30.0_f64.to_radians();
        let args = (
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [-5.0, 0.0, 0.0],
            Some(max),
        );
        let one = solve_look_at(args.0, args.1, args.2, args.3, args.4).unwrap();
        let two = solve_look_at(args.0, args.1, args.2, args.3, args.4).unwrap();
        assert_eq!(one.statuses, vec![IkStatus::ClampedToCone]);
        assert!(
            (dot(one.basis.forward, [1.0, 0.0, 0.0]) - max.cos()).abs() <= TOL,
            "forward on the cone even for the antiparallel target"
        );
        assert_unit(one.basis.forward, "forward");
        for i in 0..3 {
            assert_eq!(
                one.basis.forward[i].to_bits(),
                two.basis.forward[i].to_bits(),
                "antiparallel axis choice is deterministic"
            );
        }
    }

    #[test]
    fn look_at_zero_up_uses_the_fallback() {
        let sol = solve_look_at(
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            None,
        )
        .unwrap();
        assert!(sol.statuses.contains(&IkStatus::UpCollinear));
        assert_unit(sol.basis.right, "right");
        assert_unit(sol.basis.up, "up");
        assert!(dot(sol.basis.right, sol.basis.up).abs() <= TOL);
    }

    #[test]
    fn extreme_scales_stay_finite() {
        // Far target, unit chain.
        let sol = solve_two_bone(
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [1e6, 0.0, 0.0],
        )
        .unwrap();
        assert_eq!(sol.statuses, vec![IkStatus::TargetBeyondReach]);
        assert_point(sol.end, [2.0, 0.0, 0.0], TOL, "clamped at full extension");
        // Microscopic chain.
        let sol = solve_two_bone(
            [0.0, 0.0, 0.0],
            [1e-6, 0.0, 0.0],
            [2e-6, 0.0, 0.0],
            [0.0, 1e-6, 0.0],
            [0.0, 1.0, 0.0],
            [1.5e-6, 0.5e-6, 0.0],
        )
        .unwrap();
        assert!(is_finite_point(sol.mid) && is_finite_point(sol.end));
        assert!((dist(sol.mid, [0.0, 0.0, 0.0]) - 1e-6).abs() <= 1e-12);
        assert!((dist(sol.end, sol.mid) - 1e-6).abs() <= 1e-12);
    }

    #[test]
    fn shared_joint_chains_compose_in_declaration_order() {
        // Chain B's root is chain A's end: the stage must
        // equal manual sequential composition, bit for bit.
        let chain_a = TwoBoneChain {
            name: "a".to_string(),
            root: "s".to_string(),
            mid: "e".to_string(),
            end: "w".to_string(),
            pole: Some("pa".to_string()),
            bend_hint: [0.0, -1.0, 0.0],
        };
        let chain_b = TwoBoneChain {
            name: "b".to_string(),
            root: "w".to_string(),
            mid: "f1".to_string(),
            end: "f2".to_string(),
            pole: Some("pb".to_string()),
            bend_hint: [0.0, 1.0, 0.0],
        };
        let stage = IkStage::new(vec![chain_a.clone(), chain_b.clone()], vec![]).unwrap();
        let pose = BTreeMap::from([
            ("s".to_string(), [0.0, 0.0, 0.0]),
            ("e".to_string(), [1.0, 0.0, 0.0]),
            ("w".to_string(), [2.0, 0.0, 0.0]),
            ("pa".to_string(), [1.0, -1.0, 0.0]),
            ("f1".to_string(), [2.5, 0.1, 0.0]),
            ("f2".to_string(), [3.0, 0.1, 0.0]),
            ("pb".to_string(), [2.5, 1.0, 0.0]),
        ]);
        let target_a = [1.2, 0.6, 0.0];
        let target_b = [2.6, 0.9, 0.3];
        let targets = BTreeMap::from([("a".to_string(), target_a), ("b".to_string(), target_b)]);
        let out = stage.apply(3, &pose, &targets).unwrap();

        let sol_a = solve_two_bone(
            pose["s"],
            pose["e"],
            pose["w"],
            pose["pa"],
            chain_a.bend_hint,
            target_a,
        )
        .unwrap();
        let sol_b = solve_two_bone(
            sol_a.end,
            pose["f1"],
            pose["f2"],
            pose["pb"],
            chain_b.bend_hint,
            target_b,
        )
        .unwrap();
        assert_eq!(out.joints["w"], sol_a.end, "chain A result feeds chain B");
        assert_eq!(
            out.joints["f1"], sol_b.mid,
            "chain B solved from the moved root"
        );
        assert_eq!(out.joints["f2"], sol_b.end);
    }

    #[test]
    fn negative_cone_is_refused_at_declaration() {
        let res = IkStage::new(
            vec![],
            vec![LookAtChain {
                name: "gaze".to_string(),
                eye: "head".to_string(),
                forward: [0.0, 0.0, 1.0],
                up: [0.0, 1.0, 0.0],
                max_angle_rad: Some(-0.5),
            }],
        );
        assert_eq!(err_code(res), "TG-IK-BAD-CHAIN");
    }

    #[test]
    fn nonfinite_bend_hint_is_refused_at_declaration() {
        let res = IkStage::new(
            vec![TwoBoneChain {
                name: "arm".to_string(),
                root: "s".to_string(),
                mid: "e".to_string(),
                end: "w".to_string(),
                pole: Some("p".to_string()),
                bend_hint: [f64::INFINITY, 0.0, 0.0],
            }],
            vec![],
        );
        assert_eq!(err_code(res), "TG-IK-NON-FINITE");
    }
}
