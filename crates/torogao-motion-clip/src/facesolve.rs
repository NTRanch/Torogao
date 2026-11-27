//! The compiler's face solvers (face-animation programme,
//! Stage 2, 2026-11-25; CONTRACT.md sections 2, 3 and 5 are
//! the prose of record).
//!
//! [`facetrack`](crate::facetrack) fixes the spec surface —
//! targets, physiology classes, acting overrides — and this
//! module owns the mechanisms the contract reserves to the
//! compiler: the gaze solver (per-eye rotations about the
//! measured pivot, with saccades, convergence and gaze-lead),
//! the blink generator (rate-class physiology plus the D6
//! acting overrides), and the lid couplings (lid-lag and the
//! saccade-coupled lid dip).
//!
//! Everything here is a pure function of its inputs: fixed
//! iteration counts, a seeded PRNG whose seed rides inside
//! the spec hash upstream, integration at the contract's
//! dt = 1/240 s, output sampled onto the clip's 60 Hz grid.
//! Same inputs, byte-identical keys. Nothing here panics on
//! external data; invalid input returns a typed
//! [`SolveError`].
//!
//! Frame of reference: all positions are in the armature's
//! head-local space (the head at rest), metres. Quaternions
//! are `[x, y, z, w]`, matching [`QuatKey`].

use crate::facetrack::{
    BlinkBlock, BlinkOverrideKind, BlinkRateClass, DoubleBlinkClass, SaccadeAmplitudeClass,
    SaccadeProfile, SaccadeRateClass,
};
use crate::model::{BoneTrack, ChannelTrack, Interpolation, QuatKey, ScalarKey};

/// The clip's canonical frame rate (SPEC.md section 2.1).
pub const CLIP_FPS: f64 = 60.0;
/// Integration substeps per clip frame: dt = 1/240 s
/// (CONTRACT.md section 5).
pub const SUBSTEPS_PER_FRAME: u32 = 4;
/// The face-group channel the blink generator emits.
pub const BLINK_CHANNEL: &str = "Fac_Eye_Close";
/// The left eye bone's clip id (CONTRACT.md section 1).
/// Two name spaces meet here: on the base (Blender) the
/// bone is `mixamorig:LeftEye`, but the clip format's id
/// charset (torogao-motion-clip SPEC section 1.3) admits
/// no `:`, and the estate's SkeletonDef side strips the
/// `mixamorig:` prefix — the torogao-vrm bone table's
/// `resolve_source_node` precedent (`mixamorig:Hips` ->
/// `Hips`; its GAZE_BONES are `LeftEye` / `RightEye`).
/// Clip bone tracks therefore carry the stripped id, and
/// the binding layer maps it back to the base's bone.
pub const LEFT_EYE_BONE: &str = "LeftEye";
/// The right eye bone's clip id.
pub const RIGHT_EYE_BONE: &str = "RightEye";

/// Default lid lag behind a gaze shift when the blink block
/// does not name one, in milliseconds.
pub const LID_LAG_DEFAULT_MS: u32 = 90;
/// Fixed-point iterations in the per-eye look-at solve.
/// Fixed count, so the solve is a pure function.
pub const LOOK_AT_ITERATIONS: u32 = 6;
/// Convergence gain: the block's convergence amount adds
/// this fraction of the geometric convergence angle as
/// extra symmetric toe-in (CONTRACT.md section 2: the block
/// value is the floor the solver adds in bone space).
pub const CONVERGENCE_GAIN: f64 = 0.35;

/// Largest scene the solvers will integrate. Bounded work:
/// one hour of clip at 60 Hz is far past any scene the
/// estate authors; past this the input is refused, not
/// ground through.
pub const FRAMES_MAX_SOLVE: u32 = 216_000;

/// One solver failure. Expected failures (bad compiler
/// input) return this; nothing here panics on external data.
#[derive(Debug, Clone, PartialEq)]
pub enum SolveError {
    /// The scene's frame count is zero or past the bound.
    InvalidFrames {
        /// The offending frame count.
        frames: u32,
    },
    /// A gaze solve was requested with no fixations.
    NoFixations,
    /// A position or direction is NaN or infinite.
    NonFinite {
        /// The field carrying the non-finite value.
        field: &'static str,
    },
    /// A direction that must be non-zero has ~zero length.
    ZeroDirection {
        /// The field carrying the degenerate direction.
        field: &'static str,
    },
    /// An eye's rest quaternion is not (near-)unit.
    BadRestQuat {
        /// The quaternion's length.
        length: f64,
    },
    /// A performance beat's frame range is inverted.
    BeatRangeInverted {
        /// Range start frame.
        start: u32,
        /// Range end frame.
        end: u32,
    },
    /// A performance beat ends past the scene's frames.
    BeatRangeOutOfScene {
        /// The beat's end frame.
        end: u32,
        /// The scene's frame count.
        frames: u32,
    },
    /// A performance beat carries an out-of-range value.
    BeatValueOutOfRange {
        /// The field carrying the value.
        field: &'static str,
        /// The offending value.
        value: f64,
        /// Inclusive lower bound.
        min: f64,
        /// Inclusive upper bound.
        max: f64,
    },
    /// A bounded beat list carries too many entries.
    TooManyBeats {
        /// The list field.
        field: &'static str,
        /// The entry count found.
        count: usize,
        /// The cap.
        max: usize,
    },
}

impl std::fmt::Display for SolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SolveError::InvalidFrames { frames } => {
                write!(f, "frame count {frames} is outside 1..={FRAMES_MAX_SOLVE}")
            }
            SolveError::NoFixations => write!(f, "gaze solve needs at least one fixation"),
            SolveError::NonFinite { field } => write!(f, "{field} must be finite"),
            SolveError::ZeroDirection { field } => {
                write!(f, "{field} has ~zero length and cannot be normalised")
            }
            SolveError::BadRestQuat { length } => {
                write!(f, "rest quaternion length {length} is not ~1")
            }
            SolveError::BeatRangeInverted { start, end } => {
                write!(f, "beat range {start}..{end} is inverted")
            }
            SolveError::BeatRangeOutOfScene { end, frames } => {
                write!(f, "beat ends at {end}, scene has {frames} frames")
            }
            SolveError::BeatValueOutOfRange {
                field,
                value,
                min,
                max,
            } => write!(f, "{field} = {value} is outside {min}..={max}"),
            SolveError::TooManyBeats { field, count, max } => {
                write!(f, "{field} carries {count} entries, cap is {max}")
            }
        }
    }
}

impl std::error::Error for SolveError {}

// ------------------------------------------------------------------ vec3

type Vec3 = [f64; 3];

fn v_add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn v_sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn v_scale(a: Vec3, s: f64) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn v_dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn v_cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn v_len(a: Vec3) -> f64 {
    v_dot(a, a).sqrt()
}

fn v_unit(a: Vec3, field: &'static str) -> Result<Vec3, SolveError> {
    if !a.iter().all(|c| c.is_finite()) {
        return Err(SolveError::NonFinite { field });
    }
    let len = v_len(a);
    if len < 1e-12 {
        return Err(SolveError::ZeroDirection { field });
    }
    Ok(v_scale(a, 1.0 / len))
}

// ------------------------------------------------------------------ quat

type Quat = [f64; 4]; // [x, y, z, w]

const QUAT_IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];

/// Hamilton product `a * b`: applies `b` first, then `a`.
fn q_mul(a: Quat, b: Quat) -> Quat {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn q_conj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

fn q_unit(q: Quat) -> Quat {
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if len < 1e-300 {
        return QUAT_IDENTITY;
    }
    [q[0] / len, q[1] / len, q[2] / len, q[3] / len]
}

fn q_rotate(q: Quat, v: Vec3) -> Vec3 {
    let u = [q[0], q[1], q[2]];
    let s = q[3];
    let t = v_scale(v_cross(u, v), 2.0);
    v_add(v_add(v, v_scale(t, s)), v_cross(u, t))
}

fn q_axis_angle(axis: Vec3, angle_rad: f64) -> Quat {
    let half = angle_rad * 0.5;
    let s = half.sin();
    [axis[0] * s, axis[1] * s, axis[2] * s, half.cos()]
}

/// The shortest-arc rotation taking unit `from` to unit
/// `to`. Deterministic even for opposed vectors: the pivot
/// axis is chosen from the smallest component of `from`.
fn q_shortest_arc(from: Vec3, to: Vec3) -> Quat {
    let dot = v_dot(from, to).clamp(-1.0, 1.0);
    if dot > 1.0 - 1e-12 {
        return QUAT_IDENTITY;
    }
    if dot < -1.0 + 1e-12 {
        let mut axis = [1.0, 0.0, 0.0];
        let mut best = from[0].abs();
        if from[1].abs() < best {
            axis = [0.0, 1.0, 0.0];
            best = from[1].abs();
        }
        if from[2].abs() < best {
            axis = [0.0, 0.0, 1.0];
        }
        let ortho = v_cross(from, axis);
        let len = v_len(ortho);
        let axis = v_scale(ortho, 1.0 / len);
        return q_axis_angle(axis, std::f64::consts::PI);
    }
    let axis = v_cross(from, to);
    let len = v_len(axis);
    let axis = v_scale(axis, 1.0 / len);
    q_axis_angle(axis, dot.acos())
}

fn smootherstep(p: f64) -> f64 {
    let p = p.clamp(0.0, 1.0);
    p * p * p * (p * (p * 6.0 - 15.0) + 10.0)
}

// ------------------------------------------------------------------ rng

/// SplitMix64: small, fast, fully deterministic. The seed
/// rides inside the spec hash upstream (D-1397), so a frozen
/// spec reproduces its jitter exactly.
#[derive(Debug, Clone)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// A generator seeded with `seed`.
    pub fn new(seed: u64) -> Self {
        SplitMix64 { state: seed }
    }

    /// The next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The next value in `0.0..1.0`.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }
}

// ------------------------------------------------------------------ gaze

/// One eye's measured geometry (Stage 0 census quantities,
/// on the candidate as built): where its bone pivots, where
/// the ball sits at rest, which way it looks at rest, and
/// the bone's rest orientation in armature space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EyeGeometry {
    /// The eye bone's head (the rotation pivot), metres.
    pub pivot: Vec3,
    /// The ball (iris) centre at rest, metres.
    pub centre: Vec3,
    /// The rest gaze forward (need not be exactly unit; it
    /// is normalised on use).
    pub forward: Vec3,
    /// The bone's rest orientation, `[x, y, z, w]`.
    pub rest_quat: Quat,
}

fn check_eye(eye: &EyeGeometry) -> Result<(Vec3, Quat), SolveError> {
    let forward = v_unit(eye.forward, "eye forward")?;
    for (value, field) in [(eye.pivot, "eye pivot"), (eye.centre, "eye centre")] {
        if !value.iter().all(|c| c.is_finite()) {
            return Err(SolveError::NonFinite { field });
        }
    }
    if !eye.rest_quat.iter().all(|c| c.is_finite()) {
        return Err(SolveError::NonFinite {
            field: "eye rest_quat",
        });
    }
    let len = (eye.rest_quat.iter().map(|c| c * c).sum::<f64>()).sqrt();
    if (len - 1.0).abs() > 1e-3 {
        return Err(SolveError::BadRestQuat { length: len });
    }
    Ok((forward, q_unit(eye.rest_quat)))
}

/// Solve one eye's pose quaternion for one target point.
///
/// The rotation `R` takes the eye's rest forward onto the
/// direction from the *rotated* ball centre to the target —
/// a fixed point, because rotating about an offset pivot
/// moves the centre. [`LOOK_AT_ITERATIONS`] rounds of
/// shortest-arc refinement land it; the count is fixed so
/// the solve is a pure function. `inward_yaw_rad` is an
/// extra rotation about the head's up axis (+Z), signed by
/// the caller (convergence toe-in).
///
/// The returned pose is the Blender pose-bone quaternion:
/// with `D = rest * pose * rest^-1` the deformation, this
/// returns the `pose` whose `D` has rotation `R`.
pub fn solve_eye_pose(
    eye: &EyeGeometry,
    target: Vec3,
    inward_yaw_rad: f64,
) -> Result<Quat, SolveError> {
    let (forward, rest) = check_eye(eye)?;
    if !target.iter().all(|c| c.is_finite()) {
        return Err(SolveError::NonFinite {
            field: "gaze target",
        });
    }
    let to_target = v_sub(target, eye.centre);
    if v_len(to_target) < 1e-9 {
        // Target sits on the ball centre: no direction to
        // solve; hold rest.
        return Ok(QUAT_IDENTITY);
    }
    let offset = v_sub(eye.centre, eye.pivot);
    let mut desired = v_unit(to_target, "gaze target direction")?;
    let mut rotation = QUAT_IDENTITY;
    for _ in 0..LOOK_AT_ITERATIONS {
        rotation = q_shortest_arc(forward, desired);
        let moved_centre = v_add(eye.pivot, q_rotate(rotation, offset));
        let next = v_sub(target, moved_centre);
        if v_len(next) < 1e-12 {
            break;
        }
        desired = v_unit(next, "gaze target direction")?;
    }
    if inward_yaw_rad != 0.0 {
        let yaw = q_axis_angle([0.0, 0.0, 1.0], inward_yaw_rad);
        rotation = q_mul(yaw, rotation);
    }
    let pose = q_mul(q_mul(q_conj(rest), rotation), rest);
    Ok(q_unit(pose))
}

/// One directed gaze shift in a scene: from `frame`, fixate
/// `target` (head-local metres). The compiler resolves the
/// spec's gaze block (actor / prop / camera / point) into
/// these before solving.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fixation {
    /// The frame the fixation begins.
    pub frame: u32,
    /// The target point, head-local metres.
    pub target: Vec3,
}

/// A saccade the gaze solver performed, for the blink
/// generator's coupled dip and the channel census.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SaccadeEvent {
    /// The frame the saccade midpoint falls on.
    pub frame: u32,
    /// The saccade's amplitude, degrees.
    pub amplitude_deg: f64,
}

/// Everything the gaze solver needs for one actor.
#[derive(Debug, Clone, PartialEq)]
pub struct GazeSolveInput {
    /// Scene frame count.
    pub frames: u32,
    /// Fixations, sorted by frame (the solver sorts a copy;
    /// the input is not mutated).
    pub fixations: Vec<Fixation>,
    /// The spec's saccade profile (class tables are the
    /// compiler's).
    pub profile: SaccadeProfile,
    /// The spec's convergence amount, `0.0..=1.0`.
    pub convergence: f32,
    /// Gaze-lead, seconds; the compiler default applies
    /// upstream when the spec omits it.
    pub lead_s: Option<f32>,
    /// Windows (frame ranges `[start, end)`) where the gaze
    /// is phase-locked: jitter is suppressed and the target
    /// held exactly.
    pub lock_windows: Vec<[u32; 2]>,
    /// PRNG seed (inside the spec hash upstream).
    pub seed: u64,
    /// The head centre both eyes' directions are reckoned
    /// from, head-local metres.
    pub head_centre: Vec3,
    /// `[left, right]` eye geometry.
    pub eyes: [EyeGeometry; 2],
}

/// The gaze solver's output: dense 60 Hz pose keys per eye
/// plus the saccade census.
#[derive(Debug, Clone, PartialEq)]
pub struct GazeSolveOutput {
    /// Pose keys for [`LEFT_EYE_BONE`].
    pub left: Vec<QuatKey>,
    /// Pose keys for [`RIGHT_EYE_BONE`].
    pub right: Vec<QuatKey>,
    /// Every directed saccade performed, in frame order.
    pub saccades: Vec<SaccadeEvent>,
}

fn saccade_duration_s(amplitude_deg: f64, class: SaccadeAmplitudeClass) -> f64 {
    let factor = match class {
        SaccadeAmplitudeClass::Micro => 0.8,
        SaccadeAmplitudeClass::Standard => 1.0,
        SaccadeAmplitudeClass::Wide => 1.2,
    };
    (0.055 + 0.0021 * amplitude_deg).clamp(0.05, 0.32) * factor
}

fn jitter_interval_s(rate: SaccadeRateClass, rng: &mut SplitMix64) -> Option<f64> {
    match rate {
        SaccadeRateClass::Locked => None,
        SaccadeRateClass::Calm => Some(1.1 + 0.9 * rng.next_f64()),
        SaccadeRateClass::Alert => Some(0.5 + 0.6 * rng.next_f64()),
    }
}

fn jitter_cap_rad(class: SaccadeAmplitudeClass) -> f64 {
    let deg = match class {
        SaccadeAmplitudeClass::Micro => 0.30,
        SaccadeAmplitudeClass::Standard => 0.70,
        SaccadeAmplitudeClass::Wide => 1.20,
    };
    deg * std::f64::consts::PI / 180.0
}

/// Solve the gaze track: per-eye pose keys for the whole
/// scene. Directed shifts between fixations are saccades
/// (smootherstep direction steps at 240 Hz); between them,
/// seeded micro-jitter wanders the aim within the profile's
/// cap unless the rate class locks it or a phase-lock
/// window suppresses it. Gaze-lead shifts the fixation
/// schedule earlier, so the eyes settle before the face
/// state they precede (CONTRACT.md sections 2 and 5).
pub fn solve_gaze_track(input: &GazeSolveInput) -> Result<GazeSolveOutput, SolveError> {
    if input.frames == 0 || input.frames > FRAMES_MAX_SOLVE {
        return Err(SolveError::InvalidFrames {
            frames: input.frames,
        });
    }
    if input.fixations.is_empty() {
        return Err(SolveError::NoFixations);
    }
    for eye in &input.eyes {
        check_eye(eye)?;
    }
    if !input.head_centre.iter().all(|c| c.is_finite()) {
        return Err(SolveError::NonFinite {
            field: "head centre",
        });
    }
    let lead_sub = match input.lead_s {
        Some(lead) => {
            if !lead.is_finite() || lead < 0.0 {
                return Err(SolveError::NonFinite {
                    field: "gaze.lead_s",
                });
            }
            (lead as f64 * CLIP_FPS * SUBSTEPS_PER_FRAME as f64).round() as i64
        }
        None => 0,
    };

    let mut fixations = input.fixations.clone();
    fixations.sort_by_key(|f| f.frame);
    for fixation in &fixations {
        if !fixation.target.iter().all(|c| c.is_finite()) {
            return Err(SolveError::NonFinite {
                field: "fixation target",
            });
        }
    }

    let total_sub = (input.frames * SUBSTEPS_PER_FRAME) as usize;
    let dt = 1.0 / (CLIP_FPS * SUBSTEPS_PER_FRAME as f64);
    let mut rng = SplitMix64::new(input.seed);

    let dir_of = |target: Vec3| -> Result<Vec3, SolveError> {
        v_unit(v_sub(target, input.head_centre), "fixation direction")
    };
    let mut fixation_idx = 0usize;
    let mut base_dir = dir_of(fixations[0].target)?;
    let mut flight: Option<(Vec3, Vec3, usize, usize)> = None; // from, to, start_sub, dur_sub
    let mut jitter_offset: Vec3 = [0.0, 0.0, 0.0];
    let mut jitter_target: Vec3 = [0.0, 0.0, 0.0];
    let mut next_jitter_sub: Option<usize> =
        jitter_interval_s(input.profile.rate_class, &mut rng).map(|s| (s / dt) as usize);
    let mut saccades: Vec<SaccadeEvent> = Vec::new();

    let mut left: Vec<QuatKey> = Vec::with_capacity(input.frames as usize);
    let mut right: Vec<QuatKey> = Vec::with_capacity(input.frames as usize);

    let in_lock = |sub: usize, windows: &[[u32; 2]]| -> bool {
        let frame = (sub / SUBSTEPS_PER_FRAME as usize) as u32;
        windows.iter().any(|w| frame >= w[0] && frame < w[1])
    };

    for sub in 0..total_sub {
        // Advance the fixation schedule (lead-shifted).
        while fixation_idx + 1 < fixations.len() {
            let start = (fixations[fixation_idx + 1].frame as i64 * SUBSTEPS_PER_FRAME as i64
                - lead_sub)
                .max(0) as usize;
            if sub >= start {
                fixation_idx += 1;
                let to = dir_of(fixations[fixation_idx].target)?;
                let amp = angle_between_deg(base_dir, to);
                let dur =
                    ((saccade_duration_s(amp, input.profile.amplitude_class) / dt) as usize).max(1);
                flight = Some((base_dir, to, sub, dur));
                saccades.push(SaccadeEvent {
                    frame: ((sub + dur / 2) / SUBSTEPS_PER_FRAME as usize) as u32,
                    amplitude_deg: amp,
                });
            } else {
                break;
            }
        }
        // Saccade flight.
        if let Some((from, to, start, dur)) = flight {
            let p = (sub - start) as f64 / dur as f64;
            if p >= 1.0 {
                base_dir = to;
                flight = None;
            } else {
                base_dir = slerp_dir(from, to, smootherstep(p));
            }
        }
        // Micro-jitter (suppressed while locked, in flight,
        // or under a phase-lock window).
        let locked = in_lock(sub, &input.lock_windows);
        if flight.is_none() && !locked {
            if let Some(at) = next_jitter_sub {
                if sub >= at {
                    let cap = jitter_cap_rad(input.profile.amplitude_class);
                    let angle = rng.next_f64() * std::f64::consts::TAU;
                    let radius = cap * rng.next_f64().sqrt();
                    // Offset in the plane perpendicular to
                    // the current base direction.
                    let mut u = v_cross(base_dir, [0.0, 0.0, 1.0]);
                    if v_len(u) < 1e-6 {
                        u = v_cross(base_dir, [1.0, 0.0, 0.0]);
                    }
                    let u = v_unit(u, "jitter basis")?;
                    let w = v_cross(base_dir, u);
                    jitter_target = v_add(
                        v_scale(u, angle.cos() * radius),
                        v_scale(w, angle.sin() * radius),
                    );
                    next_jitter_sub = jitter_interval_s(input.profile.rate_class, &mut rng)
                        .map(|s| sub + (s / dt) as usize);
                }
            }
        } else {
            jitter_target = [0.0, 0.0, 0.0];
        }
        // Offset chases its target fast; the target itself
        // is re-drawn per event, so between events the aim
        // settles back toward the fixation.
        let chase = 1.0 - (-dt / 0.03).exp();
        jitter_offset = v_add(
            jitter_offset,
            v_scale(v_sub(jitter_target, jitter_offset), chase),
        );
        if flight.is_none() && !locked {
            // Decay the target so each micro-saccade is a
            // step away and a drift back, not a new fixation.
            jitter_target = v_scale(jitter_target, (-dt / 0.4).exp());
        }

        if sub % SUBSTEPS_PER_FRAME as usize == 0 {
            let frame = (sub / SUBSTEPS_PER_FRAME as usize) as u32;
            let aim = v_unit(v_add(base_dir, jitter_offset), "aim direction")?;
            let fixation = fixations[fixation_idx].target;
            let dist = v_len(v_sub(fixation, input.head_centre));
            let aim_point = v_add(input.head_centre, v_scale(aim, dist));
            let mut keys = [QUAT_IDENTITY, QUAT_IDENTITY];
            for (side, eye) in input.eyes.iter().enumerate() {
                let half_baseline = (eye.centre[0] - input.head_centre[0]).abs();
                let gamma = (half_baseline / dist.max(1e-6)).atan();
                let inward = -((eye.centre[0] - input.head_centre[0]).signum())
                    * input.convergence as f64
                    * CONVERGENCE_GAIN
                    * gamma;
                keys[side] = solve_eye_pose(eye, aim_point, inward)?;
            }
            left.push(QuatKey {
                frame,
                value: keys[0],
                interpolation: Interpolation::Linear,
            });
            right.push(QuatKey {
                frame,
                value: keys[1],
                interpolation: Interpolation::Linear,
            });
        }
    }

    Ok(GazeSolveOutput {
        left,
        right,
        saccades,
    })
}

fn angle_between_deg(a: Vec3, b: Vec3) -> f64 {
    let dot = v_dot(a, b).clamp(-1.0, 1.0);
    dot.acos() * 180.0 / std::f64::consts::PI
}

fn slerp_dir(a: Vec3, b: Vec3, p: f64) -> Vec3 {
    let dot = v_dot(a, b).clamp(-1.0, 1.0);
    let angle = dot.acos();
    if angle < 1e-9 {
        return a;
    }
    let sin = angle.sin();
    let wa = ((1.0 - p) * angle).sin() / sin;
    let wb = (p * angle).sin() / sin;
    v_add(v_scale(a, wa), v_scale(b, wb))
}

// ------------------------------------------------------------------ blink

/// Everything the blink generator needs for one actor.
#[derive(Debug, Clone, PartialEq)]
pub struct BlinkSolveInput {
    /// The spec's blink block (physiology + overrides).
    pub block: BlinkBlock,
    /// Scene frame count.
    pub frames: u32,
    /// PRNG seed (inside the spec hash upstream).
    pub seed: u64,
    /// The gaze solver's saccades, for the coupled dip.
    pub saccades: Vec<SaccadeEvent>,
}

struct BlinkProfile {
    mean_interval_s: f64,
    depth: f64,
    down_s: f64,
    hold_s: f64,
    up_s: f64,
}

fn blink_profile(class: BlinkRateClass) -> Option<BlinkProfile> {
    match class {
        BlinkRateClass::Calm => Some(BlinkProfile {
            mean_interval_s: 3.4,
            depth: 1.0,
            down_s: 0.085,
            hold_s: 0.03,
            up_s: 0.22,
        }),
        BlinkRateClass::Alert => Some(BlinkProfile {
            mean_interval_s: 2.1,
            depth: 1.0,
            down_s: 0.075,
            hold_s: 0.02,
            up_s: 0.18,
        }),
        BlinkRateClass::Drowsy => Some(BlinkProfile {
            mean_interval_s: 5.8,
            depth: 0.9,
            down_s: 0.17,
            hold_s: 0.14,
            up_s: 0.40,
        }),
        BlinkRateClass::LockedOpen => None,
    }
}

/// One blink pulse's closure at time `t` (seconds since
/// the pulse began); 0 outside the pulse.
fn blink_pulse(t: f64, profile: &BlinkProfile, depth_scale: f64) -> f64 {
    let depth = profile.depth * depth_scale;
    if t < 0.0 {
        return 0.0;
    }
    if t < profile.down_s {
        return depth * smootherstep(t / profile.down_s);
    }
    let t = t - profile.down_s;
    if t < profile.hold_s {
        return depth;
    }
    let t = t - profile.hold_s;
    if t < profile.up_s {
        return depth * (1.0 - smootherstep(t / profile.up_s));
    }
    0.0
}

/// Generate the blink track: dense 60 Hz closure keys for
/// [`BLINK_CHANNEL`]. Physiology is generated from the rate
/// class (seeded intervals, class-shaped pulses, class
/// double-blink probability); the gaze solver's saccades
/// add their coupled dip, delayed by the block's lid lag;
/// the D6 acting overrides then win over generation inside
/// their ranges (held-open pins 0, held-closed pins a soft
/// 0.92 with in-range edge ramps, flutter replaces with a
/// partial oscillation, deliberate-blink forces one full
/// pulse at the range head). Overrides are applied in the
/// order given; the validator upstream requires them
/// sorted and disjoint, and where a direct caller passes
/// overlapping ranges the later one wins per frame.
pub fn generate_blink_track(input: &BlinkSolveInput) -> Result<Vec<ScalarKey>, SolveError> {
    if input.frames == 0 || input.frames > FRAMES_MAX_SOLVE {
        return Err(SolveError::InvalidFrames {
            frames: input.frames,
        });
    }
    let block = &input.block;
    let total_sub = (input.frames * SUBSTEPS_PER_FRAME) as usize;
    let dt = 1.0 / (CLIP_FPS * SUBSTEPS_PER_FRAME as f64);
    let mut closure = vec![0.0f64; total_sub];
    let mut rng = SplitMix64::new(input.seed);

    // Generated physiology.
    if let Some(profile) = blink_profile(block.rate_class) {
        let double_p = match block.double_blink {
            DoubleBlinkClass::Never => 0.0,
            DoubleBlinkClass::Occasional => 0.18,
            DoubleBlinkClass::Frequent => 0.42,
        };
        let pulse_len = profile.down_s + profile.hold_s + profile.up_s;
        let mut t = profile.mean_interval_s * (0.35 + 0.65 * rng.next_f64());
        while t < total_sub as f64 * dt {
            let start = (t / dt) as usize;
            let span = ((pulse_len / dt) as usize).max(1);
            for i in 0..span {
                let idx = start + i;
                if idx >= total_sub {
                    break;
                }
                let v = blink_pulse(i as f64 * dt, &profile, 1.0);
                if v > closure[idx] {
                    closure[idx] = v;
                }
            }
            let mut advance = profile.mean_interval_s * (0.55 + 0.9 * rng.next_f64());
            if rng.next_f64() < double_p {
                let t2 = t + pulse_len + 0.30;
                let start2 = (t2 / dt) as usize;
                for i in 0..span {
                    let idx = start2 + i;
                    if idx >= total_sub {
                        break;
                    }
                    let v = blink_pulse(i as f64 * dt, &profile, 0.85);
                    if v > closure[idx] {
                        closure[idx] = v;
                    }
                }
                advance = advance.max(pulse_len + 0.30 + pulse_len);
            }
            t += advance;
        }
    }

    // Saccade-coupled dip, delayed by the lid lag.
    let lag_s = block.lid_lag_ms.unwrap_or(LID_LAG_DEFAULT_MS) as f64 / 1000.0;
    for event in &input.saccades {
        let depth = (0.012 * event.amplitude_deg).min(0.5);
        if depth <= 0.0 {
            continue;
        }
        let centre = event.frame as f64 / CLIP_FPS + lag_s;
        let half_width = 0.11;
        let start = (((centre - half_width) / dt) as usize).min(total_sub);
        let end = (((centre + half_width) / dt) as usize + 1).min(total_sub);
        for (off, slot) in closure[start..end].iter_mut().enumerate() {
            let t = (start + off) as f64 * dt;
            let phase = (t - centre) / half_width;
            let bump = (0.5 + 0.5 * (phase * std::f64::consts::PI).cos()).powi(2);
            *slot = (*slot + depth * bump).min(1.0);
        }
    }

    // Acting overrides win inside their ranges.
    let standard = blink_profile(BlinkRateClass::Calm).expect("calm profile exists");
    for item in &block.overrides {
        let start_frame = (item.frames[0] as usize).min(input.frames as usize);
        let end_frame = (item.frames[1] as usize).min(input.frames as usize);
        let start = start_frame * SUBSTEPS_PER_FRAME as usize;
        let end = (end_frame * SUBSTEPS_PER_FRAME as usize).min(total_sub);
        match item.kind {
            BlinkOverrideKind::HeldOpen => {
                for slot in closure.iter_mut().take(end).skip(start) {
                    *slot = 0.0;
                }
            }
            BlinkOverrideKind::HeldClosed => {
                let ramp = (0.12 / dt) as usize;
                let span = end - start;
                for (off, slot) in closure[start..end].iter_mut().enumerate() {
                    let edge = off.min(span - 1 - off) as f64 / ramp.max(1) as f64;
                    let v = 0.92 * smootherstep(edge);
                    if v > *slot {
                        *slot = v;
                    }
                }
            }
            BlinkOverrideKind::Flutter => {
                for (off, slot) in closure[start..end].iter_mut().enumerate() {
                    let t = (start + off) as f64 * dt;
                    let v = 0.32 + 0.26 * (t * 8.5 * std::f64::consts::TAU).sin();
                    *slot = v.clamp(0.02, 0.62);
                }
            }
            BlinkOverrideKind::DeliberateBlink => {
                let span =
                    (((standard.down_s + standard.hold_s + standard.up_s) / dt) as usize).max(1);
                for i in 0..span {
                    let idx = start + i;
                    if idx >= total_sub {
                        break;
                    }
                    let v = blink_pulse(i as f64 * dt, &standard, 1.0);
                    if v > closure[idx] {
                        closure[idx] = v;
                    }
                }
            }
        }
    }

    // Sample onto the 60 Hz grid (mean of the frame's
    // substeps, so the fast down-phase cannot alias away).
    let mut keys = Vec::with_capacity(input.frames as usize);
    for frame in 0..input.frames as usize {
        let base = frame * SUBSTEPS_PER_FRAME as usize;
        let mut sum = 0.0;
        for s in 0..SUBSTEPS_PER_FRAME as usize {
            sum += closure[base + s];
        }
        keys.push(ScalarKey {
            frame: frame as u32,
            value: (sum / SUBSTEPS_PER_FRAME as f64).clamp(0.0, 1.0),
            interpolation: Interpolation::Linear,
        });
    }
    Ok(keys)
}

// ------------------------------------------------------------------ tongue

/// The face-group channel the tongue solver emits for the
/// protrusion morph (CONTRACT.md section 1; Stage 4 Tier 1).
pub const TONGUE_CHANNEL: &str = "Fac_Tng_Out";
/// The tongue bone chain, names as authored on the base
/// (CONTRACT.md section 1 reserves the `Tongue1..Tongue4`
/// pattern; the Stage 4 base build follows it).
pub const TONGUE_BONES: [&str; 4] = ["Tongue1", "Tongue2", "Tongue3", "Tongue4"];

/// Per-joint share of the chain's pitch rotation: the base
/// joints bend most, the tip least (shares sum to 1).
const TONGUE_PITCH_SHARES: [f64; 4] = [0.40, 0.30, 0.20, 0.10];
/// Per-joint share of the chain's lateral swing.
const TONGUE_YAW_SHARES: [f64; 4] = [0.50, 0.30, 0.15, 0.05];
/// Chain pitch at full protrusion with no curl, radians:
/// a protruded tongue tips slightly down.
pub const TONGUE_PROTRUDE_PITCH_RAD: f64 = 0.10;
/// Chain pitch at full curl, radians (downward tip curl).
pub const TONGUE_CURL_PITCH_RAD: f64 = 0.55;
/// Chain yaw at full lateral deflection, radians.
pub const TONGUE_LATERAL_YAW_RAD: f64 = 0.30;
/// Envelope attack/release ramp for one tongue beat, in
/// frames at 60 Hz (shortens to half the beat when the beat
/// is shorter than twice the ramp).
pub const TONGUE_RAMP_FRAMES: u32 = 12;
/// Maximum tongue beats in one solve. Bounded work: past
/// this the input is refused, not ground through.
pub const TONGUE_BEATS_MAX: usize = 256;

/// One tongue performance beat: performance state, never
/// mechanism (the contract's design law). The solver turns
/// the state into the protrusion morph envelope and the
/// chain's bone curves; the morph translates the tongue in
/// head space and the chain articulates the morphed tongue
/// (morph-then-LBS composition, named in STAGE4.md).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TongueBeat {
    /// Frame range `[start, end)` the beat covers.
    pub frames: [u32; 2],
    /// Protrusion amount, `0.0..=1.0`: drives the
    /// [`TONGUE_CHANNEL`] morph and a slight downward
    /// chain pitch.
    pub protrusion: f64,
    /// Downward tip curl, `0.0..=1.0`: chain pitch.
    pub curl: f64,
    /// Lateral deflection, `-1.0..=1.0` (positive swings
    /// the tip toward the actor's left, +x in head space).
    pub lateral: f64,
}

/// Everything the tongue solver needs for one actor.
#[derive(Debug, Clone, PartialEq)]
pub struct TongueSolveInput {
    /// Performance beats; may overlap (envelopes sum and
    /// clamp). Order does not affect the result.
    pub beats: Vec<TongueBeat>,
    /// Scene frame count.
    pub frames: u32,
}

/// The tongue solver's output: dense 60 Hz keys.
#[derive(Debug, Clone, PartialEq)]
pub struct TongueSolveOutput {
    /// Protrusion envelope keys for [`TONGUE_CHANNEL`].
    pub morph: Vec<ScalarKey>,
    /// Per-joint local rotation keys, in
    /// [`TONGUE_BONES`] order.
    pub bones: [Vec<QuatKey>; 4],
}

fn check_beat_value(field: &'static str, value: f64, min: f64, max: f64) -> Result<(), SolveError> {
    if !value.is_finite() {
        return Err(SolveError::NonFinite { field });
    }
    if value < min || value > max {
        return Err(SolveError::BeatValueOutOfRange {
            field,
            value,
            min,
            max,
        });
    }
    Ok(())
}

/// Validate one beat's frame range against the scene.
pub fn check_beat_range(frames: [u32; 2], scene_frames: u32) -> Result<(), SolveError> {
    let (start, end) = (frames[0], frames[1]);
    if start >= end {
        return Err(SolveError::BeatRangeInverted { start, end });
    }
    if end > scene_frames {
        return Err(SolveError::BeatRangeOutOfScene {
            end,
            frames: scene_frames,
        });
    }
    Ok(())
}

/// One beat's envelope weight at `frame`: smootherstep
/// attack and release over `ramp` frames, 1 between them,
/// 0 outside the beat.
fn beat_envelope(frame: u32, beat_frames: [u32; 2], ramp: u32) -> f64 {
    let (start, end) = (beat_frames[0], beat_frames[1]);
    if frame < start || frame >= end {
        return 0.0;
    }
    let ramp = ramp.min((end - start) / 2).max(1);
    let attack = if frame - start < ramp {
        smootherstep((frame - start) as f64 / ramp as f64)
    } else {
        1.0
    };
    let release = if end - frame <= ramp {
        smootherstep((end - frame) as f64 / ramp as f64)
    } else {
        1.0
    };
    attack.min(release)
}

/// Solve the tongue track: the protrusion morph envelope
/// plus the four chain joints' local rotation keys. Pure
/// and deterministic: no PRNG, no state; the same input
/// yields the same keys bit for bit (D-1397 twin law).
///
/// Joint axes are the bones' local axes as authored on the
/// Stage 4 base (measured in STAGE4.md's probe record):
/// local X is head-space X (pitch), local Z is ~head-space
/// -Z, so a positive lateral deflection (tip toward +x)
/// takes a negative local-Z rotation.
pub fn solve_tongue_track(input: &TongueSolveInput) -> Result<TongueSolveOutput, SolveError> {
    if input.frames == 0 || input.frames > FRAMES_MAX_SOLVE {
        return Err(SolveError::InvalidFrames {
            frames: input.frames,
        });
    }
    if input.beats.len() > TONGUE_BEATS_MAX {
        return Err(SolveError::TooManyBeats {
            field: "tongue beats",
            count: input.beats.len(),
            max: TONGUE_BEATS_MAX,
        });
    }
    for beat in &input.beats {
        check_beat_range(beat.frames, input.frames)?;
        check_beat_value("tongue protrusion", beat.protrusion, 0.0, 1.0)?;
        check_beat_value("tongue curl", beat.curl, 0.0, 1.0)?;
        check_beat_value("tongue lateral", beat.lateral, -1.0, 1.0)?;
    }
    let n = input.frames as usize;
    let mut protrusion = vec![0.0f64; n];
    let mut curl = vec![0.0f64; n];
    let mut lateral = vec![0.0f64; n];
    for frame in 0..input.frames {
        let f = frame as usize;
        for beat in &input.beats {
            let e = beat_envelope(frame, beat.frames, TONGUE_RAMP_FRAMES);
            if e > 0.0 {
                protrusion[f] += e * beat.protrusion;
                curl[f] += e * beat.curl;
                lateral[f] += e * beat.lateral;
            }
        }
        protrusion[f] = protrusion[f].clamp(0.0, 1.0);
        curl[f] = curl[f].clamp(0.0, 1.0);
        lateral[f] = lateral[f].clamp(-1.0, 1.0);
    }
    let morph: Vec<ScalarKey> = (0..input.frames)
        .map(|frame| ScalarKey {
            frame,
            value: protrusion[frame as usize],
            interpolation: Interpolation::Linear,
        })
        .collect();
    let mut bones: [Vec<QuatKey>; 4] = Default::default();
    for (joint, keys) in bones.iter_mut().enumerate() {
        keys.reserve(n);
        for frame in 0..input.frames {
            let f = frame as usize;
            let pitch = TONGUE_PITCH_SHARES[joint]
                * (TONGUE_PROTRUDE_PITCH_RAD * protrusion[f] + TONGUE_CURL_PITCH_RAD * curl[f]);
            let yaw = -TONGUE_YAW_SHARES[joint] * TONGUE_LATERAL_YAW_RAD * lateral[f];
            let q = q_mul(
                q_axis_angle([1.0, 0.0, 0.0], pitch),
                q_axis_angle([0.0, 0.0, 1.0], yaw),
            );
            keys.push(QuatKey {
                frame,
                value: q,
                interpolation: Interpolation::Linear,
            });
        }
    }
    Ok(TongueSolveOutput { morph, bones })
}

/// Wrap tongue morph keys as a clip channel track.
pub fn tongue_channel_track(keys: Vec<ScalarKey>) -> ChannelTrack {
    ChannelTrack {
        channel: TONGUE_CHANNEL.to_string(),
        keys,
    }
}

/// Wrap one tongue joint's keys as a clip bone track.
pub fn tongue_bone_track(bone: &str, keys: Vec<QuatKey>) -> BoneTrack {
    BoneTrack {
        bone: bone.to_string(),
        rotation: Some(keys),
        scale: None,
        translation: None,
    }
}

#[cfg(test)]
mod tongue_tests {
    use super::*;

    fn beat(frames: [u32; 2], protrusion: f64, curl: f64, lateral: f64) -> TongueBeat {
        TongueBeat {
            frames,
            protrusion,
            curl,
            lateral,
        }
    }

    #[test]
    fn empty_beats_solve_to_rest() {
        let out = solve_tongue_track(&TongueSolveInput {
            beats: vec![],
            frames: 30,
        })
        .expect("solves");
        assert_eq!(out.morph.len(), 30);
        assert!(out.morph.iter().all(|k| k.value == 0.0));
        for keys in &out.bones {
            assert_eq!(keys.len(), 30);
            assert!(keys.iter().all(|k| k.value == QUAT_IDENTITY));
        }
    }

    #[test]
    fn envelope_ramps_and_holds() {
        let out = solve_tongue_track(&TongueSolveInput {
            beats: vec![beat([24, 96], 1.0, 0.0, 0.0)],
            frames: 120,
        })
        .expect("solves");
        assert_eq!(out.morph[0].value, 0.0);
        assert_eq!(out.morph[24].value, 0.0);
        assert!(out.morph[30].value > 0.0 && out.morph[30].value < 1.0);
        assert_eq!(out.morph[60].value, 1.0);
        assert!(out.morph[95].value > 0.0 && out.morph[95].value < 1.0);
        assert_eq!(out.morph[119].value, 0.0);
    }

    #[test]
    fn curl_pitch_sums_to_the_chain_constant() {
        let out = solve_tongue_track(&TongueSolveInput {
            beats: vec![beat([0, 60], 0.0, 1.0, 0.0)],
            frames: 60,
        })
        .expect("solves");
        // At the hold frame the four joints' pitch angles
        // (rotation about local X) sum to the curl constant.
        let frame = 30;
        let mut total = 0.0;
        for keys in &out.bones {
            let q = keys[frame].value;
            total += 2.0 * q[0].atan2(q[3]);
        }
        assert!((total - TONGUE_CURL_PITCH_RAD).abs() < 1e-9, "got {total}");
        // Base joint bends most.
        let first = 2.0 * out.bones[0][frame].value[0].atan2(out.bones[0][frame].value[3]);
        let last = 2.0 * out.bones[3][frame].value[0].atan2(out.bones[3][frame].value[3]);
        assert!(first > last && last > 0.0);
    }

    #[test]
    fn lateral_swings_positive_toward_left() {
        let out = solve_tongue_track(&TongueSolveInput {
            beats: vec![beat([0, 60], 0.0, 0.0, 1.0)],
            frames: 60,
        })
        .expect("solves");
        // Compose the chain at the hold frame in the
        // bones' local frame, where the bone direction is
        // +Y: the tip must swing toward local +X, which
        // the base measurement (STAGE4.md) shows is head
        // +X (see the solver's axis note).
        let mut dir = [0.0, 1.0, 0.0];
        for keys in &out.bones {
            dir = q_rotate(keys[30].value, dir);
        }
        assert!(dir[0] > 0.1, "tip x = {}", dir[0]);
        assert!(dir[1] > 0.9, "tip y = {}", dir[1]);
    }

    #[test]
    fn overlapping_beats_clamp() {
        let out = solve_tongue_track(&TongueSolveInput {
            beats: vec![beat([0, 60], 0.8, 0.0, 0.0), beat([0, 60], 0.8, 0.0, 0.0)],
            frames: 60,
        })
        .expect("solves");
        assert_eq!(out.morph[30].value, 1.0);
    }

    #[test]
    fn beat_validation_rejects_bad_input() {
        let frames = 60;
        let bad = |b: TongueBeat| {
            solve_tongue_track(&TongueSolveInput {
                beats: vec![b],
                frames,
            })
        };
        assert!(matches!(
            bad(beat([40, 40], 0.5, 0.0, 0.0)),
            Err(SolveError::BeatRangeInverted { .. })
        ));
        assert!(matches!(
            bad(beat([40, 90], 0.5, 0.0, 0.0)),
            Err(SolveError::BeatRangeOutOfScene { .. })
        ));
        assert!(matches!(
            bad(beat([0, 30], 1.5, 0.0, 0.0)),
            Err(SolveError::BeatValueOutOfRange { .. })
        ));
        assert!(matches!(
            bad(beat([0, 30], 0.0, 0.0, -1.5)),
            Err(SolveError::BeatValueOutOfRange { .. })
        ));
        assert!(matches!(
            bad(beat([0, 30], f64::NAN, 0.0, 0.0)),
            Err(SolveError::NonFinite { .. })
        ));
        assert!(matches!(
            solve_tongue_track(&TongueSolveInput {
                beats: vec![],
                frames: 0,
            }),
            Err(SolveError::InvalidFrames { .. })
        ));
    }

    #[test]
    fn solve_is_deterministic() {
        let input = TongueSolveInput {
            beats: vec![
                beat([10, 100], 0.7, 0.3, -0.4),
                beat([50, 140], 0.2, 0.9, 0.1),
            ],
            frames: 180,
        };
        let a = solve_tongue_track(&input).expect("solves");
        let b = solve_tongue_track(&input).expect("solves");
        assert_eq!(a, b);
    }
}

// ------------------------------------------------------------------ tracks

/// Wrap gaze keys as a clip bone track.
pub fn eye_bone_track(bone: &str, keys: Vec<QuatKey>) -> BoneTrack {
    BoneTrack {
        bone: bone.to_string(),
        rotation: Some(keys),
        scale: None,
        translation: None,
    }
}

/// Wrap blink keys as the clip's blink channel track.
pub fn blink_channel_track(keys: Vec<ScalarKey>) -> ChannelTrack {
    ChannelTrack {
        channel: BLINK_CHANNEL.to_string(),
        keys,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facetrack::{BlinkOverride, GazeBlock, GazeTarget, PhaseLock};

    fn eye(pivot: Vec3, centre: Vec3) -> EyeGeometry {
        EyeGeometry {
            pivot,
            centre,
            forward: [0.0, -1.0, 0.0],
            rest_quat: [0.0, 0.0, 1.0, 0.0], // 180 deg about Z, as on the base
        }
    }

    fn prima_eyes(pivot_l: Vec3, pivot_r: Vec3) -> [EyeGeometry; 2] {
        [
            eye(pivot_l, [0.038294, -0.056989, 1.531176]),
            eye(pivot_r, [-0.038294, -0.056989, 1.531176]),
        ]
    }

    fn head() -> Vec3 {
        [0.0, -0.056989, 1.531176]
    }

    fn target_at(yaw_deg: f64, pitch_deg: f64, dist: f64) -> Vec3 {
        let y = yaw_deg * std::f64::consts::PI / 180.0;
        let p = pitch_deg * std::f64::consts::PI / 180.0;
        let dir = [y.sin(), -y.cos() * p.cos(), y.cos() * p.sin()];
        v_add(head(), v_scale(dir, dist))
    }

    fn applied_forward(eye: &EyeGeometry, pose: Quat) -> Vec3 {
        // D = rest * pose * rest^-1, forward rotated by D.
        let d = q_mul(q_mul(eye.rest_quat, pose), q_conj(eye.rest_quat));
        let f = v_unit(eye.forward, "f").expect("unit");
        v_unit(q_rotate(d, f), "applied").expect("unit")
    }

    fn rotated_centre(eye: &EyeGeometry, pose: Quat) -> Vec3 {
        let d = q_mul(q_mul(eye.rest_quat, pose), q_conj(eye.rest_quat));
        v_add(eye.pivot, q_rotate(d, v_sub(eye.centre, eye.pivot)))
    }

    // ------------------------------------------------ validation

    #[test]
    fn dead_ahead_target_lands_on_the_point() {
        let e = eye([0.031, -0.036, 1.531], [0.038294, -0.056989, 1.531176]);
        let target = target_at(0.0, 0.0, 0.55);
        let pose = solve_eye_pose(&e, target, 0.0).expect("solves");
        // The eye toes in slightly for a centre point (its
        // centre is 38 mm off-axis); what must land is the
        // forward measured from the ROTATED centre, which
        // is the solver's actual contract.
        let f = applied_forward(&e, pose);
        let centre = rotated_centre(&e, pose);
        let want = v_unit(v_sub(target, centre), "w").expect("unit");
        assert!(angle_between_deg(f, want) < 0.05);
    }

    #[test]
    fn grid_targets_land_within_tolerance() {
        let eyes = prima_eyes([0.031, -0.036134, 1.531176], [-0.031, -0.036134, 1.531176]);
        for yaw in [-20.0, 0.0, 20.0] {
            for pitch in [-12.0, 0.0, 12.0] {
                let target = target_at(yaw, pitch, 0.55);
                for e in &eyes {
                    let pose = solve_eye_pose(e, target, 0.0).expect("solves");
                    let f = applied_forward(e, pose);
                    let centre = rotated_centre(e, pose);
                    let want = v_unit(v_sub(target, centre), "w").expect("unit");
                    let err = angle_between_deg(f, want);
                    assert!(err < 0.05, "yaw {yaw} pitch {pitch} err {err}");
                }
            }
        }
    }

    #[test]
    fn convergence_adds_toe_in() {
        let eyes = prima_eyes([0.031, -0.036134, 1.531176], [-0.031, -0.036134, 1.531176]);
        let target = target_at(0.0, 0.0, 0.55);
        let yaw_of = |e: &EyeGeometry, inward: f64| {
            let pose = solve_eye_pose(e, target, inward).expect("solves");
            let f = applied_forward(e, pose);
            f[0].atan2(-f[1])
        };
        let gamma = (0.038294f64 / 0.55).atan();
        let plain_l = yaw_of(&eyes[0], 0.0);
        let conv_l = yaw_of(&eyes[0], -CONVERGENCE_GAIN * gamma);
        assert!(conv_l < plain_l, "left eye toes in: {conv_l} < {plain_l}");
        let plain_r = yaw_of(&eyes[1], 0.0);
        let conv_r = yaw_of(&eyes[1], CONVERGENCE_GAIN * gamma);
        assert!(conv_r > plain_r, "right eye toes in: {conv_r} > {plain_r}");
    }

    #[test]
    fn gaze_track_is_deterministic_and_settles() {
        let input = GazeSolveInput {
            frames: 240,
            fixations: vec![
                Fixation {
                    frame: 0,
                    target: target_at(0.0, 0.0, 0.55),
                },
                Fixation {
                    frame: 120,
                    target: target_at(20.0, 12.0, 0.55),
                },
            ],
            profile: SaccadeProfile::default(),
            convergence: 0.0,
            lead_s: None,
            lock_windows: vec![],
            seed: 42,
            head_centre: head(),
            eyes: prima_eyes([0.031, -0.036134, 1.531176], [-0.031, -0.036134, 1.531176]),
        };
        let a = solve_gaze_track(&input).expect("solves");
        let b = solve_gaze_track(&input).expect("solves");
        assert_eq!(a, b);
        assert_eq!(a.left.len(), 240);
        assert_eq!(a.saccades.len(), 1);
        assert!((a.saccades[0].amplitude_deg - 23.3).abs() < 1.0);
        // Settled end pose aims at the second target,
        // measured from the rotated centre; the tolerance
        // carries the calm profile's 0.7 deg jitter cap,
        // which is physiology, not solver error.
        let last = a.left[239].value;
        let f = applied_forward(&input.eyes[0], last);
        let centre = rotated_centre(&input.eyes[0], last);
        let want = v_unit(v_sub(target_at(20.0, 12.0, 0.55), centre), "w").expect("unit");
        assert!(angle_between_deg(f, want) < 1.0);
    }

    #[test]
    fn gaze_lead_settles_earlier() {
        let base = GazeSolveInput {
            frames: 240,
            fixations: vec![
                Fixation {
                    frame: 0,
                    target: target_at(0.0, 0.0, 0.55),
                },
                Fixation {
                    frame: 180,
                    target: target_at(-20.0, 0.0, 0.55),
                },
            ],
            profile: SaccadeProfile::default(),
            convergence: 0.0,
            lead_s: None,
            lock_windows: vec![],
            seed: 7,
            head_centre: head(),
            eyes: prima_eyes([0.031, -0.036134, 1.531176], [-0.031, -0.036134, 1.531176]),
        };
        let plain = solve_gaze_track(&base).expect("solves");
        let mut leaded = base.clone();
        leaded.lead_s = Some(1.0);
        let lead = solve_gaze_track(&leaded).expect("solves");
        assert_eq!(plain.saccades[0].frame - lead.saccades[0].frame, 60);
    }

    #[test]
    fn blink_calm_track_is_plausible() {
        let keys = generate_blink_track(&BlinkSolveInput {
            block: BlinkBlock::default(),
            frames: 3600,
            seed: 99,
            saccades: vec![],
        })
        .expect("generates");
        assert_eq!(keys.len(), 3600);
        assert!(keys.iter().all(|k| (0.0..=1.0).contains(&k.value)));
        let peaks = keys
            .windows(3)
            .filter(|w| w[1].value > 0.95 && w[1].value >= w[0].value && w[1].value >= w[2].value)
            .count();
        assert!(
            (8..=30).contains(&peaks),
            "calm blink peaks in a minute: {peaks}"
        );
    }

    #[test]
    fn blink_overrides_are_honoured() {
        let block = BlinkBlock {
            rate_class: BlinkRateClass::Calm,
            double_blink: DoubleBlinkClass::Occasional,
            lid_lag_ms: Some(90),
            overrides: vec![
                BlinkOverride {
                    frames: [600, 660],
                    kind: BlinkOverrideKind::HeldOpen,
                },
                BlinkOverride {
                    frames: [900, 1020],
                    kind: BlinkOverrideKind::HeldClosed,
                },
                BlinkOverride {
                    frames: [1500, 1512],
                    kind: BlinkOverrideKind::DeliberateBlink,
                },
                BlinkOverride {
                    frames: [2100, 2220],
                    kind: BlinkOverrideKind::Flutter,
                },
            ],
        };
        let keys = generate_blink_track(&BlinkSolveInput {
            block,
            frames: 3600,
            seed: 5,
            saccades: vec![],
        })
        .expect("generates");
        assert!(keys[600..660].iter().all(|k| k.value == 0.0));
        assert!(
            keys[960].value > 0.9,
            "held closed mid: {}",
            keys[960].value
        );
        assert!(
            keys[1500..1512].iter().any(|k| k.value > 0.9),
            "deliberate blink fires"
        );
        let flutter = &keys[2100..2220];
        let fmax = flutter.iter().map(|k| k.value).fold(0.0f64, f64::max);
        let fmin = flutter.iter().map(|k| k.value).fold(1.0f64, f64::min);
        assert!(
            fmax <= 0.62 && fmax - fmin > 0.2,
            "flutter oscillates: {fmin}..{fmax}"
        );
    }

    #[test]
    fn lid_lag_shifts_the_saccade_dip() {
        let solve = |lag: u32| {
            generate_blink_track(&BlinkSolveInput {
                block: BlinkBlock {
                    rate_class: BlinkRateClass::LockedOpen,
                    double_blink: DoubleBlinkClass::Never,
                    lid_lag_ms: Some(lag),
                    overrides: vec![],
                },
                frames: 600,
                seed: 3,
                saccades: vec![SaccadeEvent {
                    frame: 300,
                    amplitude_deg: 30.0,
                }],
            })
            .expect("generates")
        };
        let peak_frame = |keys: &[ScalarKey]| {
            keys.iter()
                .enumerate()
                .max_by(|a, b| a.1.value.total_cmp(&b.1.value))
                .map(|(i, _)| i)
                .expect("peak")
        };
        let p0 = peak_frame(&solve(0));
        let p200 = peak_frame(&solve(200));
        assert!(p200 > p0, "lag moves the dip later: {p0} -> {p200}");
        assert!(
            (10..=14).contains(&(p200 - p0)),
            "200 ms ~ 12 frames: {}",
            p200 - p0
        );
    }

    #[test]
    fn blink_track_is_deterministic() {
        let input = BlinkSolveInput {
            block: BlinkBlock::default(),
            frames: 1200,
            seed: 1234,
            saccades: vec![SaccadeEvent {
                frame: 500,
                amplitude_deg: 18.0,
            }],
        };
        assert_eq!(
            generate_blink_track(&input).expect("a"),
            generate_blink_track(&input).expect("b")
        );
    }

    // ------------------------------------------------ adversarial

    #[test]
    fn contradictory_fixations_stay_finite() {
        // The target flips to opposite extremes every frame
        // for half a second: saccades restart constantly and
        // the solver must still emit finite unit quats.
        let mut fixations = Vec::new();
        for f in 0..30u32 {
            fixations.push(Fixation {
                frame: f,
                target: target_at(if f % 2 == 0 { 35.0 } else { -35.0 }, 0.0, 0.55),
            });
        }
        fixations.push(Fixation {
            frame: 30,
            target: target_at(0.0, 0.0, 0.55),
        });
        let out = solve_gaze_track(&GazeSolveInput {
            frames: 120,
            fixations,
            profile: SaccadeProfile::default(),
            convergence: 0.5,
            lead_s: None,
            lock_windows: vec![],
            seed: 1,
            head_centre: head(),
            eyes: prima_eyes([0.031, -0.036134, 1.531176], [-0.031, -0.036134, 1.531176]),
        })
        .expect("solves");
        for key in out.left.iter().chain(out.right.iter()) {
            assert!(key.value.iter().all(|c| c.is_finite()));
            let len = (key.value.iter().map(|c| c * c).sum::<f64>()).sqrt();
            assert!((len - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn target_behind_head_and_on_pivot_are_safe() {
        let e = eye([0.031, -0.036, 1.531], [0.038294, -0.056989, 1.531176]);
        let behind = solve_eye_pose(&e, [0.0, 0.5, 1.53], 0.0).expect("solves");
        assert!(behind.iter().all(|c| c.is_finite()));
        let on_centre = solve_eye_pose(&e, e.centre, 0.0).expect("solves");
        assert_eq!(on_centre, QUAT_IDENTITY);
        let bad = EyeGeometry {
            forward: [0.0, 0.0, 0.0],
            ..e
        };
        assert!(matches!(
            solve_eye_pose(&bad, target_at(0.0, 0.0, 0.55), 0.0),
            Err(SolveError::ZeroDirection { .. })
        ));
        let nan = EyeGeometry {
            pivot: [f64::NAN, 0.0, 0.0],
            ..e
        };
        assert!(matches!(
            solve_eye_pose(&nan, target_at(0.0, 0.0, 0.55), 0.0),
            Err(SolveError::NonFinite { .. })
        ));
    }

    #[test]
    fn overlapping_overrides_do_not_panic_and_later_wins() {
        // validate_face_blocks rejects these upstream, but a
        // direct caller must get defined behaviour, not a
        // panic: ranges apply in order, later wins.
        let block = BlinkBlock {
            rate_class: BlinkRateClass::LockedOpen,
            double_blink: DoubleBlinkClass::Never,
            lid_lag_ms: None,
            overrides: vec![
                BlinkOverride {
                    frames: [100, 200],
                    kind: BlinkOverrideKind::HeldClosed,
                },
                BlinkOverride {
                    frames: [150, 250],
                    kind: BlinkOverrideKind::HeldOpen,
                },
            ],
        };
        let keys = generate_blink_track(&BlinkSolveInput {
            block,
            frames: 600,
            seed: 0,
            saccades: vec![],
        })
        .expect("generates");
        assert!(
            keys[120].value > 0.9,
            "first override holds: {}",
            keys[120].value
        );
        assert_eq!(keys[180].value, 0.0, "later override wins the overlap");
    }

    #[test]
    fn extreme_lag_and_locked_open_with_deliberate_blink() {
        let block = BlinkBlock {
            rate_class: BlinkRateClass::LockedOpen,
            double_blink: DoubleBlinkClass::Never,
            lid_lag_ms: Some(500),
            overrides: vec![BlinkOverride {
                frames: [300, 312],
                kind: BlinkOverrideKind::DeliberateBlink,
            }],
        };
        let keys = generate_blink_track(&BlinkSolveInput {
            block,
            frames: 600,
            seed: 8,
            saccades: vec![],
        })
        .expect("generates");
        let peaks = keys
            .windows(3)
            .filter(|w| w[1].value > 0.9 && w[1].value >= w[0].value && w[1].value >= w[2].value)
            .count();
        assert_eq!(peaks, 1, "exactly the deliberate blink fires");
        assert!(keys[..290].iter().all(|k| k.value == 0.0));
    }

    #[test]
    fn one_frame_scene_and_huge_scene_bounds() {
        let keys = generate_blink_track(&BlinkSolveInput {
            block: BlinkBlock::default(),
            frames: 1,
            seed: 0,
            saccades: vec![],
        })
        .expect("one frame generates");
        assert_eq!(keys.len(), 1);
        assert!(matches!(
            generate_blink_track(&BlinkSolveInput {
                block: BlinkBlock::default(),
                frames: FRAMES_MAX_SOLVE + 1,
                seed: 0,
                saccades: vec![],
            }),
            Err(SolveError::InvalidFrames { .. })
        ));
        assert!(matches!(
            solve_gaze_track(&GazeSolveInput {
                frames: 60,
                fixations: vec![],
                profile: SaccadeProfile::default(),
                convergence: 0.0,
                lead_s: None,
                lock_windows: vec![],
                seed: 0,
                head_centre: head(),
                eyes: prima_eyes([0.031, -0.036134, 1.531176], [-0.031, -0.036134, 1.531176]),
            }),
            Err(SolveError::NoFixations)
        ));
    }

    #[test]
    fn spec_blocks_validate_then_solve() {
        // The Stage 1 surface and the Stage 2 solvers agree:
        // a block set that validates also solves.
        let blocks = crate::facetrack::FaceBlocks {
            gaze: Some(GazeBlock {
                target: GazeTarget::Camera,
                phase_lock: Some(PhaseLock { at_phase: 0.0 }),
                saccade: SaccadeProfile::default(),
                convergence: 0.25,
                lead_s: Some(0.5),
            }),
            blink: Some(BlinkBlock::default()),
            dialogue: vec![],
            couplings: None,
        };
        assert_eq!(crate::facetrack::validate_face_blocks(&blocks, 240), Ok(()));
        let gaze = blocks.gaze.as_ref().expect("gaze");
        let out = solve_gaze_track(&GazeSolveInput {
            frames: 240,
            fixations: vec![Fixation {
                frame: 0,
                target: target_at(5.0, 0.0, 0.55),
            }],
            profile: gaze.saccade,
            convergence: gaze.convergence,
            lead_s: gaze.lead_s,
            lock_windows: vec![[0, 240]],
            seed: 11,
            head_centre: head(),
            eyes: prima_eyes([0.031, -0.036134, 1.531176], [-0.031, -0.036134, 1.531176]),
        })
        .expect("solves");
        assert_eq!(out.left.len(), 240);
    }
}
