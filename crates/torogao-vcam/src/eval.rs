//! The host evaluator: per-frame arbitration, follow/look-at
//! evaluation, tweened transitions, noise composition, and the
//! bounds clamp — in the studied order (DESIGN.md §3–§6).
//!
//! Determinism contract: the evaluator is a pure state machine. For
//! a fixed scene and a fixed sequence of frame inputs it produces
//! a fixed sequence of outputs (f64 arithmetic in fixed order; no
//! clock, no randomness, no hash-map iteration). Per-shot state
//! (damping velocities, previous output, framed anchor, noise time)
//! advances ONLY while that shot is the arbitration winner — the
//! studied shots compute their output in their active branch.
//!
//! Ordering decisions where the studied code reads a node's current
//! transform (group pullback basis, framed basis, damping start):
//! the shot's own previous output pose stands in for the node
//! transform, falling back to the authored pose on the first
//! evaluated frame — exactly where the studied node starts.

use crate::easing::ease_factor;
use crate::math::{Pose, Quat, Vec3, look_at_quat};
use crate::noise::NoiseGen;
use crate::spec::{
    DEFAULT_FOV_DEGREES, FollowSpec, GroupDistance, LookAtSpec, NoiseSpec, SceneSpec, ShotSpec,
    SpecError,
};

/// One target's pose for a frame (targets are external actors the
/// caller animates; the evaluator only reads them).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetPose {
    pub position: Vec3,
    pub rotation: Quat,
}

impl TargetPose {
    pub const fn new(position: Vec3, rotation: Quat) -> TargetPose {
        TargetPose { position, rotation }
    }
}

/// Everything the evaluator consumes for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameInput {
    /// Frame step in seconds; finite and >= 0.
    pub delta_seconds: f64,
    /// One entry per declared target (scene `target_count`).
    pub targets: Vec<TargetPose>,
    /// Per-shot active flags (the studied `active` property).
    pub active: Vec<bool>,
    /// Per-shot visibility flags (the studied `visible` property).
    pub visible: Vec<bool>,
    /// Per-shot trauma in [0, 1]; values outside are clamped
    /// (floored at 0 per the studied noise code).
    pub trauma: Vec<f64>,
}

/// Why a frame input was refused. A refused frame changes no state.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameError {
    TargetCountMismatch {
        expected: usize,
        got: usize,
    },
    ShotCountMismatch {
        field: &'static str,
        expected: usize,
        got: usize,
    },
    NonFiniteDelta,
    NegativeDelta,
    NonFiniteTarget {
        target_index: usize,
    },
    NonFiniteTrauma {
        shot_index: usize,
    },
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrameError::TargetCountMismatch { expected, got } => write!(
                f,
                "frame carries {got} targets but the scene declares {expected}"
            ),
            FrameError::ShotCountMismatch {
                field,
                expected,
                got,
            } => write!(
                f,
                "frame field {field} carries {got} entries but the scene declares {expected} shots"
            ),
            FrameError::NonFiniteDelta => write!(f, "frame delta is not finite"),
            FrameError::NegativeDelta => write!(f, "frame delta is negative"),
            FrameError::NonFiniteTarget { target_index } => {
                write!(f, "target {target_index} pose is not finite")
            }
            FrameError::NonFiniteTrauma { shot_index } => {
                write!(f, "trauma for shot {shot_index} is not finite")
            }
        }
    }
}

impl std::error::Error for FrameError {}

/// The host's operating mode for a frame (DESIGN.md §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostMode {
    /// No eligible shot: the camera holds its last output.
    NoActiveShot,
    /// The winner's output passes through (noise/bounds aside).
    Steady,
    /// A transition toward the winner is in progress.
    Transitioning,
}

/// A transition lifecycle event, reported on the frame it happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionEvent {
    /// A transition began (from the previously current shot, if any).
    Started { from: Option<usize>, to: usize },
    /// A transition in progress was replaced by a switch to another
    /// shot before completing.
    Interrupted { from: usize, to: usize },
    /// A transition reached its destination this frame. When a
    /// transition both starts and completes on one frame (delta >=
    /// duration), only `Completed` is reported.
    Completed { shot: usize },
}

/// The evaluator's output for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameOutput {
    /// The winning shot's index, or `None` when no shot is eligible.
    pub active_shot: Option<usize>,
    pub pose: Pose,
    pub fov_degrees: f64,
    pub mode: HostMode,
    pub transition: Option<TransitionEvent>,
    /// True when the bounds clamp moved the position this frame.
    pub bounds_clamped: bool,
}

struct ShotNoiseState {
    generator: NoiseGen,
    time: f64,
}

struct ShotState {
    damp_velocity: Vec3,
    prev_output: Option<Pose>,
    framed_anchor: Option<Vec3>,
    noise: Option<ShotNoiseState>,
}

impl ShotState {
    fn new(shot: &ShotSpec) -> ShotState {
        ShotState {
            damp_velocity: Vec3::ZERO,
            prev_output: None,
            framed_anchor: None,
            noise: shot.noise.map(|spec| ShotNoiseState {
                generator: NoiseGen::new(spec.seed),
                time: 0.0,
            }),
        }
    }

    /// The pose standing in for the shot node's current transform:
    /// its own previous output, else its authored pose.
    fn current_pose(&self, shot: &ShotSpec) -> Pose {
        self.prev_output
            .unwrap_or(Pose::new(shot.authored_position, shot.authored_rotation))
    }
}

struct TweenState {
    from_pose: Pose,
    from_fov: f64,
    elapsed: f64,
}

/// The virtual-camera host. Construct with a validated scene, then
/// feed one [`FrameInput`] per frame.
pub struct Host {
    scene: SceneSpec,
    states: Vec<ShotState>,
    current: Option<usize>,
    tween: Option<TweenState>,
    last_output: Option<(Pose, f64)>,
}

impl Host {
    /// Validate the scene and build the host. Refusals are the
    /// named [`SpecError`]s.
    pub fn new(scene: SceneSpec) -> Result<Host, SpecError> {
        scene.validate()?;
        let states = scene.shots.iter().map(ShotState::new).collect();
        Ok(Host {
            scene,
            states,
            current: None,
            tween: None,
            last_output: None,
        })
    }

    /// The scene this host evaluates.
    pub fn scene(&self) -> &SceneSpec {
        &self.scene
    }

    fn validate_frame(&self, input: &FrameInput) -> Result<(), FrameError> {
        if !input.delta_seconds.is_finite() {
            return Err(FrameError::NonFiniteDelta);
        }
        if input.delta_seconds < 0.0 {
            return Err(FrameError::NegativeDelta);
        }
        if input.targets.len() != self.scene.target_count {
            return Err(FrameError::TargetCountMismatch {
                expected: self.scene.target_count,
                got: input.targets.len(),
            });
        }
        let shots = self.scene.shots.len();
        for (field, len) in [
            ("active", input.active.len()),
            ("visible", input.visible.len()),
            ("trauma", input.trauma.len()),
        ] {
            if len != shots {
                return Err(FrameError::ShotCountMismatch {
                    field,
                    expected: shots,
                    got: len,
                });
            }
        }
        for (index, target) in input.targets.iter().enumerate() {
            if !target.position.is_finite() || !target.rotation.is_finite() {
                return Err(FrameError::NonFiniteTarget {
                    target_index: index,
                });
            }
        }
        for (index, trauma) in input.trauma.iter().enumerate() {
            if !trauma.is_finite() {
                return Err(FrameError::NonFiniteTrauma { shot_index: index });
            }
        }
        Ok(())
    }

    /// The studied arbitration (DESIGN.md §3.1): among shots that
    /// are active, visible, and layer-eligible, the LAST one in
    /// declaration order at the maximal priority wins.
    fn arbitrate(&self, input: &FrameInput) -> Option<usize> {
        let mut winner: Option<usize> = None;
        let mut winner_priority = i32::MIN;
        for (index, shot) in self.scene.shots.iter().enumerate() {
            let eligible = input.active[index]
                && input.visible[index]
                && (shot.host_layers & self.scene.host_layers) != 0;
            if eligible && shot.priority >= winner_priority {
                winner = Some(index);
                winner_priority = shot.priority;
            }
        }
        winner
    }

    /// Evaluate one frame.
    pub fn evaluate(&mut self, input: &FrameInput) -> Result<FrameOutput, FrameError> {
        self.validate_frame(input)?;
        let winner = self.arbitrate(input);
        let Some(winner) = winner else {
            // No eligible shot: the camera holds its last output
            // (or the identity pose at the default fov before the
            // first live frame).
            let (pose, fov) = self
                .last_output
                .unwrap_or((Pose::IDENTITY, DEFAULT_FOV_DEGREES));
            return Ok(FrameOutput {
                active_shot: None,
                pose,
                fov_degrees: fov,
                mode: HostMode::NoActiveShot,
                transition: None,
                bounds_clamped: false,
            });
        };

        let (raw_pose, raw_fov) = self.evaluate_shot(winner, input);
        let delta = input.delta_seconds;

        // --- transition bookkeeping (destination shot's tween) ---
        let mut event: Option<TransitionEvent> = None;
        let mut mode = HostMode::Steady;
        let (mut out_pose, mut out_fov) = (raw_pose, raw_fov);
        if self.current != Some(winner) {
            let previous = self.current;
            let was_tweening = self.tween.is_some();
            self.current = Some(winner);
            self.tween = None;
            let duration = self.scene.shots[winner].tween.duration_seconds;
            if duration > 0.0
                && let Some((from_pose, from_fov)) = self.last_output
            {
                self.tween = Some(TweenState {
                    from_pose,
                    from_fov,
                    elapsed: 0.0,
                });
                event = Some(if was_tweening {
                    TransitionEvent::Interrupted {
                        from: previous.unwrap_or(winner),
                        to: winner,
                    }
                } else {
                    TransitionEvent::Started {
                        from: previous,
                        to: winner,
                    }
                });
            }
        }
        if let Some(tween) = &mut self.tween {
            let duration = self.scene.shots[winner].tween.duration_seconds;
            tween.elapsed = (tween.elapsed + delta).min(duration);
            let raw_factor = if duration > 0.0 {
                tween.elapsed / duration
            } else {
                1.0
            };
            let tween_spec = self.scene.shots[winner].tween;
            let factor = ease_factor(tween_spec.transition, tween_spec.ease, raw_factor);
            out_pose = Pose::new(
                tween.from_pose.position.lerp(raw_pose.position, factor),
                tween.from_pose.rotation.slerp(raw_pose.rotation, factor),
            );
            out_fov = tween.from_fov + (raw_fov - tween.from_fov) * factor;
            if tween.elapsed >= duration {
                self.tween = None;
                event = Some(TransitionEvent::Completed { shot: winner });
            } else {
                mode = HostMode::Transitioning;
            }
        }

        // --- noise composition (camera-local, after tween) ---
        if let Some(noise_spec) = self.scene.shots[winner].noise {
            let trauma = input.trauma[winner].clamp(0.0, 1.0);
            let state = &mut self.states[winner];
            let noise_state = state
                .noise
                .as_mut()
                .expect("noise state is built for every shot with a noise spec");
            if trauma == 0.0 {
                noise_state.time = 0.0;
            } else {
                noise_state.time += delta;
            }
            let (rot_euler, pos_offset) = noise_offsets(&noise_spec, noise_state, trauma);
            let noise_quat = Quat::from_euler_yxz(rot_euler);
            // Studied composition: camera_transform * noise_transform.
            out_pose = Pose::new(
                out_pose.position + out_pose.rotation.rotate(pos_offset),
                out_pose.rotation * noise_quat,
            );
        }

        // --- bounds clamp (the estate contract input) ---
        let mut bounds_clamped = false;
        if let Some(bounds) = &self.scene.bounds {
            let (clamped, changed) = bounds.clamp(out_pose.position);
            out_pose.position = clamped;
            bounds_clamped = changed;
        }

        self.last_output = Some((out_pose, out_fov));
        Ok(FrameOutput {
            active_shot: Some(winner),
            pose: out_pose,
            fov_degrees: out_fov,
            mode,
            transition: event,
            bounds_clamped,
        })
    }

    /// Evaluate the winning shot's own output (follow, look-at,
    /// axis lock) — pre-tween, pre-noise, pre-bounds. Advances the
    /// shot's per-shot state.
    fn evaluate_shot(&mut self, index: usize, input: &FrameInput) -> (Pose, f64) {
        let shot = self.scene.shots[index].clone();
        let state = &mut self.states[index];
        let delta = input.delta_seconds;
        let start_pose = state.current_pose(&shot);

        // Look-at is resolved first only where a follow mode needs
        // its basis; the position/rotation pair is then finalized
        // in the studied order: follow -> look-at -> axis lock.
        let position = follow_position(&shot, state, input, start_pose);
        let position = apply_follow_damping(&shot, state, position, start_pose.position, delta);
        let rotation = look_at_rotation(&shot, state, input, position, start_pose);
        let rotation = apply_look_at_damping(&shot, rotation, start_pose.rotation, delta);

        let mut position = position;
        if let Some(lock) = &shot.axis_lock {
            if lock.lock_x {
                position.x = lock.values.x;
            }
            if lock.lock_y {
                position.y = lock.values.y;
            }
            if lock.lock_z {
                position.z = lock.values.z;
            }
        }

        let pose = Pose::new(position, rotation);
        state.prev_output = Some(pose);
        (pose, shot.fov_degrees)
    }
}

/// Unity's SmoothDamp (the studied damping, DESIGN.md §4.3),
/// one axis. `velocity` is the carried per-axis state.
fn smooth_damp_axis(
    current: f64,
    target: f64,
    velocity: &mut f64,
    smooth_time: f64,
    delta: f64,
) -> f64 {
    if delta == 0.0 {
        return current;
    }
    let omega = 2.0 / smooth_time;
    let x = omega * delta;
    let exp = 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);
    let change = current - target;
    let temp = (*velocity + omega * change) * delta;
    *velocity = (*velocity - omega * temp) * exp;
    let output = target + (change + temp) * exp;
    // Overshoot guard, as in the reference algorithm.
    if (target - current > 0.0) == (output > target) {
        *velocity = 0.0;
        return target;
    }
    output
}

fn apply_follow_damping(
    shot: &ShotSpec,
    state: &mut ShotState,
    desired: Vec3,
    start: Vec3,
    delta: f64,
) -> Vec3 {
    let Some(damping) = shot.follow.damping() else {
        return desired;
    };
    if matches!(shot.follow, FollowSpec::Framed { .. }) {
        // Framed follow damps the movement itself (exponential
        // approach, DESIGN.md §4.2); handled inside the framed
        // computation, which already consumed the damping.
        return desired;
    }
    let mut out = start;
    for axis in 0..3 {
        let mut velocity = state.damp_velocity.get(axis);
        let value = smooth_damp_axis(
            start.get(axis),
            desired.get(axis),
            &mut velocity,
            damping.get(axis),
            delta,
        );
        state.damp_velocity.set(axis, velocity);
        out.set(axis, value);
    }
    out
}

fn apply_look_at_damping(shot: &ShotSpec, desired: Quat, start: Quat, delta: f64) -> Quat {
    let Some(seconds) = shot.look_at.damping_seconds() else {
        return desired;
    };
    if delta == 0.0 {
        return start;
    }
    let t = (delta / seconds).min(1.0);
    start.slerp(desired, t)
}

fn target_aabb(shot_targets: &[u32], input: &FrameInput) -> (Vec3, Vec3) {
    let mut min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for target in shot_targets {
        let p = input.targets[*target as usize].position;
        min = Vec3::new(min.x.min(p.x), min.y.min(p.y), min.z.min(p.z));
        max = Vec3::new(max.x.max(p.x), max.y.max(p.y), max.z.max(p.z));
    }
    (min, max)
}

/// The closest point on a polyline to `p` (a single-point polyline
/// yields that point). Segment order is fixed; ties keep the
/// earliest segment's point.
fn closest_point_on_polyline(points: &[Vec3], p: Vec3) -> Vec3 {
    if points.len() == 1 {
        return points[0];
    }
    let mut best = points[0];
    let mut best_distance_sq = f64::INFINITY;
    for segment in points.windows(2) {
        let (a, b) = (segment[0], segment[1]);
        let ab = b - a;
        let length_sq = ab.dot(ab);
        let t = if length_sq == 0.0 {
            0.0
        } else {
            ((p - a).dot(ab) / length_sq).clamp(0.0, 1.0)
        };
        let candidate = a + ab * t;
        let distance_sq = (p - candidate).dot(p - candidate);
        if distance_sq < best_distance_sq {
            best_distance_sq = distance_sq;
            best = candidate;
        }
    }
    best
}

fn follow_position(
    shot: &ShotSpec,
    state: &mut ShotState,
    input: &FrameInput,
    start_pose: Pose,
) -> Vec3 {
    match &shot.follow {
        FollowSpec::None => shot.authored_position,
        FollowSpec::Glued { target, .. } => input.targets[*target as usize].position,
        FollowSpec::Simple { target, offset, .. } => {
            input.targets[*target as usize].position + *offset
        }
        FollowSpec::Group {
            targets,
            offset,
            distance,
            ..
        } => {
            let (min, max) = target_aabb(targets, input);
            let centre = (min + max) * 0.5;
            let extents = max - min;
            let distance = match distance {
                GroupDistance::Fixed(d) => *d,
                GroupDistance::Auto {
                    min: auto_min,
                    max: auto_max,
                    divisor,
                } => {
                    let longest = extents.x.max(extents.y).max(extents.z);
                    (auto_min + (auto_max - auto_min) * (longest / divisor))
                        .clamp(*auto_min, *auto_max)
                }
            };
            centre + *offset + start_pose.rotation.basis_z() * distance
        }
        FollowSpec::Path {
            target,
            offset,
            points,
            ..
        } => closest_point_on_polyline(points, input.targets[*target as usize].position + *offset),
        FollowSpec::Framed {
            target,
            offset,
            distance,
            dead_zone_width,
            dead_zone_height,
            dead_zone_depth,
            aspect,
            center_on_active,
            damping,
        } => framed_position(
            shot,
            state,
            input,
            start_pose,
            FramedArgs {
                target: *target,
                offset: *offset,
                distance: *distance,
                dead_zone_width: *dead_zone_width,
                dead_zone_height: *dead_zone_height,
                dead_zone_depth: *dead_zone_depth,
                aspect: *aspect,
                center_on_active: *center_on_active,
                damping: *damping,
            },
        ),
    }
}

struct FramedArgs {
    target: u32,
    offset: Vec3,
    distance: f64,
    dead_zone_width: (f64, f64),
    dead_zone_height: (f64, f64),
    dead_zone_depth: (f64, f64),
    aspect: f64,
    center_on_active: bool,
    damping: Option<Vec3>,
}

/// The studied FRAMED dead-zone follow (DESIGN.md §4.2), expressed
/// against the shot's anchor: the anchor is the camera position the
/// dead zone is measured from; the camera moves by exactly the
/// overshoot past the zone. The frame size is computed at the
/// follow distance with the shot's fov (the studied formulation
/// uses the live host distance and camera fov; for a shot whose
/// look-at keeps it aimed at the target the two coincide, and the
/// shot-fov form keeps the mode self-contained and deterministic).
fn framed_position(
    shot: &ShotSpec,
    state: &mut ShotState,
    input: &FrameInput,
    start_pose: Pose,
    args: FramedArgs,
) -> Vec3 {
    let basis = start_pose.rotation;
    let back = basis.basis_z();
    let target_point = input.targets[args.target as usize].position + args.offset;
    let anchor = match state.framed_anchor {
        Some(anchor) => anchor,
        None => {
            let initial = if args.center_on_active {
                target_point + back * args.distance
            } else {
                start_pose.position
            };
            state.framed_anchor = Some(initial);
            initial
        }
    };
    let view = target_point - anchor;
    if view.length() < 1e-12 {
        return anchor;
    }
    let right = basis.rotate(Vec3::new(1.0, 0.0, 0.0));
    let up_axis = basis.rotate(Vec3::new(0.0, 1.0, 0.0));
    let cx = view.dot(right);
    let cy = view.dot(up_axis);
    let cz = view.dot(back);
    let half_height = args.distance * (shot.fov_degrees.to_radians() * 0.5).tan();
    let half_width = half_height * args.aspect;
    let mut movement = Vec3::ZERO;
    let limit_x = (if cx >= 0.0 {
        args.dead_zone_width.1
    } else {
        args.dead_zone_width.0
    }) * half_width;
    if cx.abs() > limit_x {
        movement = movement + right * (cx - limit_x * cx.signum());
    }
    let limit_y = (if cy >= 0.0 {
        args.dead_zone_height.0
    } else {
        args.dead_zone_height.1
    }) * half_height;
    if cy.abs() > limit_y {
        movement = movement + up_axis * (cy - limit_y * cy.signum());
    }
    // Depth is measured along the camera's forward axis (-back):
    // a target at the follow distance in front has depth ==
    // distance. dead_zone_depth is (forward, back) slack in metres.
    let depth = -cz;
    let far_limit = args.distance + args.dead_zone_depth.1;
    let near_limit = args.distance - args.dead_zone_depth.0;
    if depth > far_limit {
        movement = movement + back * (-(depth - far_limit));
    } else if depth < near_limit {
        movement = movement + back * (near_limit - depth);
    }
    let raw = anchor + movement;
    let damped = match args.damping {
        Some(damping) => {
            let mut out = anchor;
            for axis in 0..3 {
                // Studied framed smoothing: 1 - exp(-ln(1000)/0.5 *
                // delta / time) per axis (DESIGN.md §4.3).
                let factor =
                    1.0 - (-4.605_170_185_988_092 * input.delta_seconds / damping.get(axis)).exp();
                out.set(
                    axis,
                    anchor.get(axis) + (raw.get(axis) - anchor.get(axis)) * factor,
                );
            }
            out
        }
        None => raw,
    };
    state.framed_anchor = Some(damped);
    damped
}

fn look_at_rotation(
    shot: &ShotSpec,
    _state: &mut ShotState,
    input: &FrameInput,
    position: Vec3,
    start_pose: Pose,
) -> Quat {
    let aim = match &shot.look_at {
        LookAtSpec::None => return shot.authored_rotation,
        LookAtSpec::Mimic { target, offset, .. } => {
            let target_pose = input.targets[*target as usize];
            // Studied mimic (DESIGN.md SS4.4): the aim point is the
            // camera position MINUS the target's basis Z, which makes
            // the resulting rotation copy the target's heading.
            let aim_point = position - target_pose.rotation.basis_z() + *offset;
            return look_at_quat(position, aim_point, shot.up).unwrap_or(start_pose.rotation);
        }
        LookAtSpec::Simple { target, offset, .. } => {
            input.targets[*target as usize].position + *offset
        }
        LookAtSpec::Group {
            targets, offset, ..
        } => {
            let (min, max) = target_aabb(targets, input);
            (min + max) * 0.5 + *offset
        }
    };
    look_at_quat(position, aim, shot.up).unwrap_or(start_pose.rotation)
}

/// The studied noise sample contract (DESIGN.md §5): per axis,
/// `sample = clamp(perlin2((seed + axis) * frequency, time *
/// frequency), -1, 1) * amplitude`; rotational offsets are degrees
/// scaled by `multiplier * trauma^2`, positional offsets the same
/// divided by 10. Returns (euler radians, positional offset).
fn noise_offsets(spec: &NoiseSpec, state: &ShotNoiseState, trauma: f64) -> (Vec3, Vec3) {
    let trauma_sq = trauma * trauma;
    let mut euler = Vec3::ZERO;
    let mut positional = Vec3::ZERO;
    for axis in 0..3 {
        let sample = state.generator.perlin2(
            (spec.seed + axis as i64) as f64 * spec.frequency,
            state.time * spec.frequency,
        ) * spec.amplitude;
        if spec.rotational {
            let degrees = spec.rotational_multiplier.get(axis) * trauma_sq * sample;
            euler.set(axis, degrees.to_radians());
        }
        if spec.positional {
            let value = spec.positional_multiplier.get(axis) / 10.0 * trauma_sq * sample;
            positional.set(axis, value);
        }
    }
    (euler, positional)
}
