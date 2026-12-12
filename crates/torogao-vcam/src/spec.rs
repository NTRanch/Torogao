//! Shot / scene data model: the hand-authorable data the evaluator
//! consumes. Every type here is plain data with a canonical text
//! form (see `format`); there is no behaviour in this module beyond
//! validation.
//!
//! Defaults mirror the studied design: priority 0, host layers 1,
//! fov 75 degrees (Godot's Camera3D default), up +Y, tween duration
//! 1.0 s LINEAR / EASE_IN_OUT, follow damping (0.1, 0.1, 0.1) s,
//! look-at damping 0.25 s, noise amplitude 10, frequency 0.2.

use crate::easing::{Ease, Transition};
use crate::math::{Quat, Vec3};

/// The format version this crate reads and writes.
pub const FORMAT_VERSION: u32 = 1;

/// Godot's default Camera3D field of view, degrees.
pub const DEFAULT_FOV_DEGREES: f64 = 75.0;
/// Studied default follow damping, seconds per axis.
pub const DEFAULT_FOLLOW_DAMPING: Vec3 = Vec3::new(0.1, 0.1, 0.1);
/// Studied default look-at damping, seconds.
pub const DEFAULT_LOOK_AT_DAMPING_SECONDS: f64 = 0.25;

/// A transition (tween) specification: how the camera moves when it
/// switches TO the shot carrying this spec (the studied
/// destination-shot rule).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TweenSpec {
    /// Seconds; 0 means the switch is instant.
    pub duration_seconds: f64,
    pub transition: Transition,
    pub ease: Ease,
}

impl Default for TweenSpec {
    fn default() -> TweenSpec {
        TweenSpec {
            duration_seconds: 1.0,
            transition: Transition::Linear,
            ease: Ease::InOut,
        }
    }
}

/// How a shot's distance is chosen in GROUP follow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GroupDistance {
    /// A fixed pullback distance along the shot's back axis.
    Fixed(f64),
    /// Studied auto-distance: `lerp(min, max, longest_aabb_axis /
    /// divisor)` clamped to [min, max].
    Auto { min: f64, max: f64, divisor: f64 },
}

/// Follow behaviour: computes the shot's position each frame.
#[derive(Debug, Clone, PartialEq)]
pub enum FollowSpec {
    /// No follow: the shot's authored position.
    None,
    /// Position = the target's position exactly.
    Glued { target: u32, damping: Option<Vec3> },
    /// Position = target position + offset.
    Simple {
        target: u32,
        offset: Vec3,
        damping: Option<Vec3>,
    },
    /// Frame all targets: AABB centre + offset, pulled back along
    /// the shot's back axis by the group distance.
    Group {
        targets: Vec<u32>,
        offset: Vec3,
        distance: GroupDistance,
        damping: Option<Vec3>,
    },
    /// Position confined to the closest point of a baked world-space
    /// polyline to (target position + offset).
    Path {
        target: u32,
        offset: Vec3,
        points: Vec<Vec3>,
        damping: Option<Vec3>,
    },
    /// Dead-zone follow (studied FRAMED): the camera holds still
    /// while the target stays inside the screen-space dead zone and
    /// moves by exactly the overshoot when it leaves. `aspect` is
    /// the viewport width/height the dead-zone fractions are
    /// measured against; the shot's own fov supplies the frame size.
    Framed {
        target: u32,
        offset: Vec3,
        distance: f64,
        /// (left, right) fractions of the screen width.
        dead_zone_width: (f64, f64),
        /// (top, bottom) fractions of the screen height.
        dead_zone_height: (f64, f64),
        /// (forward, back) metres of depth slack around `distance`.
        dead_zone_depth: (f64, f64),
        aspect: f64,
        /// Centre the camera on the target when the shot first
        /// becomes valid (studied default: true).
        center_on_active: bool,
        damping: Option<Vec3>,
    },
}

impl FollowSpec {
    /// Every target id this follow spec references, in declared
    /// order. Used by validation; the evaluation path re-derives
    /// nothing.
    pub fn referenced_targets(&self) -> Vec<u32> {
        match self {
            FollowSpec::None => Vec::new(),
            FollowSpec::Glued { target, .. }
            | FollowSpec::Simple { target, .. }
            | FollowSpec::Path { target, .. }
            | FollowSpec::Framed { target, .. } => vec![*target],
            FollowSpec::Group { targets, .. } => targets.clone(),
        }
    }

    /// The damping vector of this follow spec, if any.
    pub fn damping(&self) -> Option<Vec3> {
        match self {
            FollowSpec::None => None,
            FollowSpec::Glued { damping, .. }
            | FollowSpec::Simple { damping, .. }
            | FollowSpec::Group { damping, .. }
            | FollowSpec::Path { damping, .. }
            | FollowSpec::Framed { damping, .. } => *damping,
        }
    }
}

/// Look-at behaviour: computes the shot's rotation each frame.
#[derive(Debug, Clone, PartialEq)]
pub enum LookAtSpec {
    /// No look-at: the shot's authored rotation.
    None,
    /// Copy the target's rotation (via the studied aim construction).
    Mimic {
        target: u32,
        offset: Vec3,
        damping_seconds: Option<f64>,
    },
    /// Aim at the target's position (+ offset).
    Simple {
        target: u32,
        offset: Vec3,
        damping_seconds: Option<f64>,
    },
    /// Aim at the centre of the AABB over all targets (+ offset).
    Group {
        targets: Vec<u32>,
        offset: Vec3,
        damping_seconds: Option<f64>,
    },
}

impl LookAtSpec {
    /// Every target id this look-at spec references, in declared order.
    pub fn referenced_targets(&self) -> Vec<u32> {
        match self {
            LookAtSpec::None => Vec::new(),
            LookAtSpec::Mimic { target, .. } | LookAtSpec::Simple { target, .. } => {
                vec![*target]
            }
            LookAtSpec::Group { targets, .. } => targets.clone(),
        }
    }

    /// The aim offset shared by all modes.
    pub fn offset(&self) -> Vec3 {
        match self {
            LookAtSpec::None => Vec3::ZERO,
            LookAtSpec::Mimic { offset, .. }
            | LookAtSpec::Simple { offset, .. }
            | LookAtSpec::Group { offset, .. } => *offset,
        }
    }

    /// The look-at damping time in seconds, if damping is enabled.
    pub fn damping_seconds(&self) -> Option<f64> {
        match self {
            LookAtSpec::None => None,
            LookAtSpec::Mimic {
                damping_seconds, ..
            }
            | LookAtSpec::Simple {
                damping_seconds, ..
            }
            | LookAtSpec::Group {
                damping_seconds, ..
            } => *damping_seconds,
        }
    }
}

/// Follow axis lock (studied FollowLockAxis): after follow and
/// look-at, the locked position axes are overwritten with `values`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisLock {
    pub lock_x: bool,
    pub lock_y: bool,
    pub lock_z: bool,
    pub values: Vec3,
}

/// A per-shot noise (shake) resource. Always seeded — the studied
/// `randomize_noise_seed` is deliberately not carried (DESIGN.md §5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoiseSpec {
    pub seed: i64,
    /// Sample scale; studied default 10.
    pub amplitude: f64,
    /// Sample density; studied default 0.2.
    pub frequency: f64,
    pub rotational: bool,
    pub positional: bool,
    pub rotational_multiplier: Vec3,
    pub positional_multiplier: Vec3,
}

impl Default for NoiseSpec {
    fn default() -> NoiseSpec {
        NoiseSpec {
            seed: 0,
            amplitude: 10.0,
            frequency: 0.2,
            rotational: true,
            positional: false,
            rotational_multiplier: Vec3::new(1.0, 1.0, 1.0),
            positional_multiplier: Vec3::new(1.0, 1.0, 1.0),
        }
    }
}

/// One virtual camera (a "shot").
#[derive(Debug, Clone, PartialEq)]
pub struct ShotSpec {
    /// Single-token name ([A-Za-z0-9_-]+), used in errors and traces.
    pub name: String,
    /// Arbitration priority; higher wins. Default 0.
    pub priority: i32,
    /// Layer bitmask tested against the host's layers. Default 1.
    pub host_layers: u32,
    /// The shot's own pose: the position when follow is NONE, the
    /// rotation when look-at is NONE.
    pub authored_position: Vec3,
    pub authored_rotation: Quat,
    /// Vertical field of view, degrees, in (0, 180).
    pub fov_degrees: f64,
    /// Up direction for the look-at construction.
    pub up: Vec3,
    pub follow: FollowSpec,
    pub look_at: LookAtSpec,
    pub axis_lock: Option<AxisLock>,
    pub tween: TweenSpec,
    pub noise: Option<NoiseSpec>,
}

impl ShotSpec {
    /// A shot with studied defaults and the given name; builder-style
    /// setters on the public fields are the intended authoring path
    /// for code, the text format for files.
    pub fn new(name: &str) -> ShotSpec {
        ShotSpec {
            name: name.to_string(),
            priority: 0,
            host_layers: 1,
            authored_position: Vec3::ZERO,
            authored_rotation: Quat::IDENTITY,
            fov_degrees: DEFAULT_FOV_DEGREES,
            up: Vec3::UP,
            follow: FollowSpec::None,
            look_at: LookAtSpec::None,
            axis_lock: None,
            tween: TweenSpec::default(),
            noise: None,
        }
    }
}

/// The camera bounds contract input: an axis-aligned box the final
/// camera position is clamped into (level construction's gated
/// camera bounds, consumed as data).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraBounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl CameraBounds {
    /// Clamp a position component-wise into the box; returns the
    /// clamped position and whether anything changed.
    pub fn clamp(&self, position: Vec3) -> (Vec3, bool) {
        let clamped = Vec3::new(
            position.x.clamp(self.min.x, self.max.x),
            position.y.clamp(self.min.y, self.max.y),
            position.z.clamp(self.min.z, self.max.z),
        );
        (clamped, clamped != position)
    }
}

/// A whole scene: the shots, the target count they reference, the
/// host's layer mask, and the optional camera bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneSpec {
    pub shots: Vec<ShotSpec>,
    pub target_count: usize,
    pub host_layers: u32,
    pub bounds: Option<CameraBounds>,
}

/// Why a scene spec was refused at load. Every variant names the
/// offending shot (by index and name) or field.
#[derive(Debug, Clone, PartialEq)]
pub enum SpecError {
    /// A referenced target id is >= the scene's target count.
    TargetOutOfRange {
        shot_index: usize,
        shot_name: String,
        target: u32,
        target_count: usize,
    },
    /// A GROUP follow or look-at with no targets.
    EmptyGroup {
        shot_index: usize,
        shot_name: String,
    },
    /// A PATH follow with no points.
    EmptyPath {
        shot_index: usize,
        shot_name: String,
    },
    /// Camera bounds with min > max on an axis.
    DegenerateBounds { axis: usize },
    /// A field that must be finite was NaN or infinite.
    NonFinite { context: String },
    /// A field outside its valid range (duration < 0, fov outside
    /// (0, 180), damping <= 0, distance <= 0, aspect <= 0, ...).
    OutOfRange { context: String, value: f64 },
    /// A shot name that is not a single [A-Za-z0-9_-]+ token.
    BadShotName {
        shot_index: usize,
        shot_name: String,
    },
    /// The scene declares no shots at all.
    NoShots,
}

impl std::fmt::Display for SpecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpecError::TargetOutOfRange {
                shot_index,
                shot_name,
                target,
                target_count,
            } => write!(
                f,
                "shot {shot_index} ({shot_name}) references target {target}, \
                 but the scene declares only {target_count} targets"
            ),
            SpecError::EmptyGroup {
                shot_index,
                shot_name,
            } => {
                write!(
                    f,
                    "shot {shot_index} ({shot_name}) has a GROUP mode with no targets"
                )
            }
            SpecError::EmptyPath {
                shot_index,
                shot_name,
            } => {
                write!(
                    f,
                    "shot {shot_index} ({shot_name}) has a PATH follow with no points"
                )
            }
            SpecError::DegenerateBounds { axis } => {
                write!(f, "camera bounds have min > max on axis {axis}")
            }
            SpecError::NonFinite { context } => write!(f, "non-finite value in {context}"),
            SpecError::OutOfRange { context, value } => {
                write!(f, "value {value} out of range in {context}")
            }
            SpecError::BadShotName {
                shot_index,
                shot_name,
            } => {
                write!(f, "shot {shot_index} has invalid name {shot_name:?}")
            }
            SpecError::NoShots => write!(f, "the scene declares no shots"),
        }
    }
}

impl std::error::Error for SpecError {}

fn require_finite(value: f64, context: &str) -> Result<(), SpecError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(SpecError::NonFinite {
            context: context.to_string(),
        })
    }
}

fn require_vec3_finite(v: Vec3, context: &str) -> Result<(), SpecError> {
    require_finite(v.x, context)?;
    require_finite(v.y, context)?;
    require_finite(v.z, context)
}

fn require_positive(value: f64, context: &str) -> Result<(), SpecError> {
    require_finite(value, context)?;
    if value > 0.0 {
        Ok(())
    } else {
        Err(SpecError::OutOfRange {
            context: context.to_string(),
            value,
        })
    }
}

fn require_non_negative(value: f64, context: &str) -> Result<(), SpecError> {
    require_finite(value, context)?;
    if value >= 0.0 {
        Ok(())
    } else {
        Err(SpecError::OutOfRange {
            context: context.to_string(),
            value,
        })
    }
}

fn valid_shot_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

impl SceneSpec {
    /// Validate the whole scene. Called by `Host::new` and by the
    /// format parser; a scene that fails validation is never
    /// evaluated.
    pub fn validate(&self) -> Result<(), SpecError> {
        if self.shots.is_empty() {
            return Err(SpecError::NoShots);
        }
        if let Some(bounds) = &self.bounds {
            require_vec3_finite(bounds.min, "bounds.min")?;
            require_vec3_finite(bounds.max, "bounds.max")?;
            for axis in 0..3 {
                if bounds.min.get(axis) > bounds.max.get(axis) {
                    return Err(SpecError::DegenerateBounds { axis });
                }
            }
        }
        for (index, shot) in self.shots.iter().enumerate() {
            shot.validate(index, self.target_count)?;
        }
        Ok(())
    }
}

impl ShotSpec {
    fn validate(&self, index: usize, target_count: usize) -> Result<(), SpecError> {
        if !valid_shot_name(&self.name) {
            return Err(SpecError::BadShotName {
                shot_index: index,
                shot_name: self.name.clone(),
            });
        }
        let ctx = |field: &str| format!("shot {index} ({}) field {field}", self.name);
        require_vec3_finite(self.authored_position, &ctx("position"))?;
        if !self.authored_rotation.is_finite() {
            return Err(SpecError::NonFinite {
                context: ctx("rotation"),
            });
        }
        require_vec3_finite(self.up, &ctx("up"))?;
        require_finite(self.fov_degrees, &ctx("fov"))?;
        if self.fov_degrees <= 0.0 || self.fov_degrees >= 180.0 {
            return Err(SpecError::OutOfRange {
                context: ctx("fov"),
                value: self.fov_degrees,
            });
        }
        require_non_negative(self.tween.duration_seconds, &ctx("tween duration"))?;
        for target in self
            .follow
            .referenced_targets()
            .into_iter()
            .chain(self.look_at.referenced_targets())
        {
            if (target as usize) >= target_count {
                return Err(SpecError::TargetOutOfRange {
                    shot_index: index,
                    shot_name: self.name.clone(),
                    target,
                    target_count,
                });
            }
        }
        match &self.follow {
            FollowSpec::Group {
                targets, distance, ..
            } => {
                if targets.is_empty() {
                    return Err(SpecError::EmptyGroup {
                        shot_index: index,
                        shot_name: self.name.clone(),
                    });
                }
                match distance {
                    GroupDistance::Fixed(d) => require_positive(*d, &ctx("group distance"))?,
                    GroupDistance::Auto { min, max, divisor } => {
                        require_positive(*min, &ctx("group auto min"))?;
                        require_positive(*max, &ctx("group auto max"))?;
                        require_positive(*divisor, &ctx("group auto divisor"))?;
                        if min > max {
                            return Err(SpecError::OutOfRange {
                                context: ctx("group auto min>max"),
                                value: *min,
                            });
                        }
                    }
                }
            }
            FollowSpec::Path { points, .. } => {
                if points.is_empty() {
                    return Err(SpecError::EmptyPath {
                        shot_index: index,
                        shot_name: self.name.clone(),
                    });
                }
                for point in points {
                    require_vec3_finite(*point, &ctx("path point"))?;
                }
            }
            FollowSpec::Framed {
                distance,
                aspect,
                dead_zone_width,
                dead_zone_height,
                dead_zone_depth,
                ..
            } => {
                require_positive(*distance, &ctx("framed distance"))?;
                require_positive(*aspect, &ctx("framed aspect"))?;
                for (label, pair) in [
                    ("dead_zone_width", dead_zone_width),
                    ("dead_zone_height", dead_zone_height),
                    ("dead_zone_depth", dead_zone_depth),
                ] {
                    require_non_negative(pair.0, &ctx(label))?;
                    require_non_negative(pair.1, &ctx(label))?;
                }
            }
            _ => {}
        }
        if let Some(damping) = self.follow.damping() {
            for axis in 0..3 {
                require_positive(damping.get(axis), &ctx("follow damping"))?;
            }
        }
        if let Some(seconds) = self.look_at.damping_seconds() {
            require_positive(seconds, &ctx("look-at damping"))?;
        }
        require_vec3_finite(self.follow_offset_all(), &ctx("offset"))?;
        if let Some(noise) = &self.noise {
            require_non_negative(noise.amplitude, &ctx("noise amplitude"))?;
            require_non_negative(noise.frequency, &ctx("noise frequency"))?;
            require_vec3_finite(noise.rotational_multiplier, &ctx("noise rot multiplier"))?;
            require_vec3_finite(noise.positional_multiplier, &ctx("noise pos multiplier"))?;
        }
        Ok(())
    }

    /// The follow offset if the follow mode carries one, else zero;
    /// used only by validation.
    fn follow_offset_all(&self) -> Vec3 {
        match &self.follow {
            FollowSpec::Simple { offset, .. }
            | FollowSpec::Group { offset, .. }
            | FollowSpec::Path { offset, .. }
            | FollowSpec::Framed { offset, .. } => *offset,
            FollowSpec::None | FollowSpec::Glued { .. } => Vec3::ZERO,
        }
    }
}
