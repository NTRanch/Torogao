//! `torogao-ribbon` — an estate ribbon surface.
//!
//! A continuous camera-facing strip along a path, laid by the estate's
//! distance-stepped emission discipline (fixed step, sub-segment placement,
//! per-frame spawn cap, ring-buffer storage) and parameterised by arc
//! length: width and colour are sampled from control-point curves at
//! `arc length from head / total length`, and the UV `u` coordinate is
//! `s_abs / tile_world`, where `s_abs` is the cumulative driver travel
//! recorded when the point was laid — so a laid point's `u` never changes
//! and the tiling is pinned to the world by construction.
//!
//! Clean-room: the mechanism is written from measured behaviour recorded
//! in the Godot 4.8 mechanism study (ribbon appearance parameterisation
//! only); the sampling core is the estate distance-trail emitter's, not
//! the oracle's threshold sampler.
//!
//! Contracts: all external input is validated and returns a typed
//! [`RibbonError`]; no function in this crate panics on input. Work is
//! bounded by [`RibbonConfig`]'s named limits. Internal invariants are
//! asserted per Tiger Style.

#![forbid(unsafe_code)]

use std::error::Error;
use std::fmt;

/// Default emission step, in world units (estate emitter discipline).
pub const STEP_DEFAULT: f64 = 0.030;
/// Default per-`advance` spawn cap.
pub const SPAWN_CAP_DEFAULT: usize = 14;
/// Default maximum total ribbon length, in world units.
pub const MAX_LENGTH_DEFAULT: f64 = 8.5;
/// Default base width, in world units.
pub const BASE_WIDTH_DEFAULT: f64 = 0.36;
/// Default world-pinned tiling period, in world units.
pub const TILE_WORLD_DEFAULT: f64 = 0.6;
/// Hard bound on stored points; the ring never grows past this.
pub const POINTS_MAX: usize = 65_536;
/// Hard bound on control points in one curve or gradient.
pub const CONTROL_POINTS_MAX: usize = 256;

/// A typed failure of ribbon construction or use. Expected failures are
/// values of this type, never panics.
#[derive(Debug, Clone, PartialEq)]
pub enum RibbonError {
    /// A curve/gradient control list was empty.
    EmptyControls,
    /// A curve/gradient control list exceeded [`CONTROL_POINTS_MAX`].
    TooManyControls {
        /// Number of controls supplied.
        count: usize,
    },
    /// Control ratios were not strictly increasing inside `[0, 1]` with
    /// endpoints exactly at 0 and 1.
    BadRatios,
    /// A control value was NaN or infinite.
    NonFiniteControl,
    /// A scalar configuration value was out of its valid range.
    BadConfig {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A head position passed to `advance` was NaN or infinite.
    NonFiniteHead,
}

impl fmt::Display for RibbonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RibbonError::EmptyControls => write!(f, "control list is empty"),
            RibbonError::TooManyControls { count } => {
                write!(
                    f,
                    "control list has {count} entries, max {CONTROL_POINTS_MAX}"
                )
            }
            RibbonError::BadRatios => {
                write!(f, "ratios must start at 0, end at 1, and strictly increase")
            }
            RibbonError::NonFiniteControl => write!(f, "control value is not finite"),
            RibbonError::BadConfig { field } => write!(f, "invalid configuration field: {field}"),
            RibbonError::NonFiniteHead => write!(f, "head position is not finite"),
        }
    }
}

impl Error for RibbonError {}

/// Minimal `f64` 3-vector: the crate's own math, no external dependency.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    /// X component.
    pub x: f64,
    /// Y component.
    pub y: f64,
    /// Z component.
    pub z: f64,
}

impl Vec3 {
    /// The zero vector.
    pub const ZERO: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    /// Construct a vector from components.
    #[must_use]
    pub const fn new(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3 { x, y, z }
    }

    /// True when every component is finite.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    /// Component-wise `self + other`.
    #[must_use]
    pub fn plus(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    /// Component-wise `self - other`.
    #[must_use]
    pub fn minus(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    /// Scalar multiple `self * scale`.
    #[must_use]
    pub fn scale(self, scale: f64) -> Vec3 {
        Vec3::new(self.x * scale, self.y * scale, self.z * scale)
    }

    /// Linear interpolation: `self` at `t = 0`, `other` at `t = 1`.
    #[must_use]
    pub fn lerp(self, other: Vec3, t: f64) -> Vec3 {
        self.plus(other.minus(self).scale(t))
    }

    /// Dot product.
    #[must_use]
    pub fn dot(self, other: Vec3) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    /// Cross product.
    #[must_use]
    pub fn cross(self, other: Vec3) -> Vec3 {
        Vec3::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    /// Euclidean length.
    #[must_use]
    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// Unit vector in the same direction, or [`Vec3::ZERO`] when the
    /// length is zero or non-finite (callers treat zero as degenerate).
    #[must_use]
    pub fn normalize_or_zero(self) -> Vec3 {
        let len = self.length();
        if len > 0.0 && len.is_finite() {
            self.scale(1.0 / len)
        } else {
            Vec3::ZERO
        }
    }
}

/// Validate a control-point ratio list shared by curves and gradients.
///
/// Contract: non-empty, at most [`CONTROL_POINTS_MAX`] entries, first
/// ratio exactly 0, last exactly 1, strictly increasing, all finite.
fn validate_ratios(ratios: &[f64]) -> Result<(), RibbonError> {
    if ratios.is_empty() {
        return Err(RibbonError::EmptyControls);
    }
    if ratios.len() > CONTROL_POINTS_MAX {
        return Err(RibbonError::TooManyControls {
            count: ratios.len(),
        });
    }
    for &ratio in ratios {
        if !ratio.is_finite() {
            return Err(RibbonError::NonFiniteControl);
        }
    }
    if ratios[0] != 0.0 || ratios[ratios.len() - 1] != 1.0 {
        return Err(RibbonError::BadRatios);
    }
    for pair in ratios.windows(2) {
        if pair[1] <= pair[0] {
            return Err(RibbonError::BadRatios);
        }
    }
    Ok(())
}

/// Find the segment index `i` such that `ratios[i] <= ratio <= ratios[i+1]`,
/// plus the local interpolation factor. `ratio` is clamped into `[0, 1]`
/// by the callers' contract; the scan is bounded by the control count.
fn locate(ratios: &[f64], ratio: f64) -> (usize, f64) {
    debug_assert!(ratios.len() >= 2);
    let clamped = ratio.clamp(0.0, 1.0);
    let mut idx = 0usize;
    while idx + 2 < ratios.len() && ratios[idx + 1] < clamped {
        idx += 1;
    }
    let span = ratios[idx + 1] - ratios[idx];
    debug_assert!(span > 0.0);
    let t = if span > 0.0 {
        (clamped - ratios[idx]) / span
    } else {
        0.0
    };
    (idx, t.clamp(0.0, 1.0))
}

/// A width multiplier as a function of arc-length ratio.
///
/// Constructed from validated `(ratio, value)` control points; sampling
/// is piecewise-linear and exact at the endpoints.
#[derive(Debug, Clone, PartialEq)]
pub struct WidthCurve {
    ratios: Vec<f64>,
    values: Vec<f64>,
}

impl WidthCurve {
    /// Build from `(ratio, value)` control points.
    ///
    /// # Errors
    /// [`RibbonError`] when the list is empty, oversized, non-finite, or
    /// its ratios do not start at 0, end at 1, and strictly increase.
    pub fn new(controls: &[(f64, f64)]) -> Result<WidthCurve, RibbonError> {
        let ratios: Vec<f64> = controls.iter().map(|c| c.0).collect();
        validate_ratios(&ratios)?;
        for c in controls {
            if !c.1.is_finite() {
                return Err(RibbonError::NonFiniteControl);
            }
        }
        Ok(WidthCurve {
            ratios,
            values: controls.iter().map(|c| c.1).collect(),
        })
    }

    /// The flat curve: multiplier 1.0 at every ratio.
    #[must_use]
    pub fn flat() -> WidthCurve {
        WidthCurve {
            ratios: vec![0.0, 1.0],
            values: vec![1.0, 1.0],
        }
    }

    /// Sample the multiplier at `ratio` (clamped into `[0, 1]`).
    #[must_use]
    pub fn sample(&self, ratio: f64) -> f64 {
        if ratio <= 0.0 {
            return self.values[0];
        }
        if ratio >= 1.0 {
            return self.values[self.values.len() - 1];
        }
        if self.ratios.len() == 1 {
            return self.values[0];
        }
        let (idx, t) = locate(&self.ratios, ratio);
        self.values[idx] + (self.values[idx + 1] - self.values[idx]) * t
    }
}

/// An RGBA colour as a function of arc-length ratio.
///
/// Constructed and sampled like [`WidthCurve`], per channel.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorGradient {
    ratios: Vec<f64>,
    values: Vec<[f64; 4]>,
}

impl ColorGradient {
    /// Build from `(ratio, [r, g, b, a])` control points.
    ///
    /// # Errors
    /// [`RibbonError`] under the same conditions as [`WidthCurve::new`].
    pub fn new(controls: &[(f64, [f64; 4])]) -> Result<ColorGradient, RibbonError> {
        let ratios: Vec<f64> = controls.iter().map(|c| c.0).collect();
        validate_ratios(&ratios)?;
        for c in controls {
            for channel in c.1 {
                if !channel.is_finite() {
                    return Err(RibbonError::NonFiniteControl);
                }
            }
        }
        Ok(ColorGradient {
            ratios,
            values: controls.iter().map(|c| c.1).collect(),
        })
    }

    /// The flat gradient: opaque white at every ratio.
    #[must_use]
    pub fn flat() -> ColorGradient {
        ColorGradient {
            ratios: vec![0.0, 1.0],
            values: vec![[1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0]],
        }
    }

    /// Sample the colour at `ratio` (clamped into `[0, 1]`).
    #[must_use]
    pub fn sample(&self, ratio: f64) -> [f64; 4] {
        if ratio <= 0.0 {
            return self.values[0];
        }
        if ratio >= 1.0 {
            return self.values[self.values.len() - 1];
        }
        if self.ratios.len() == 1 {
            return self.values[0];
        }
        let (idx, t) = locate(&self.ratios, ratio);
        let a = self.values[idx];
        let b = self.values[idx + 1];
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
            a[3] + (b[3] - a[3]) * t,
        ]
    }
}

/// Configuration for a [`RibbonBuilder`]. Every field is validated by
/// [`RibbonBuilder::new`]; limits are named and carry world units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RibbonConfig {
    /// Distance between laid points, world units.
    pub step: f64,
    /// Maximum points laid per `advance` call.
    pub spawn_cap: usize,
    /// Maximum total arc length, world units.
    pub max_length: f64,
    /// Width at curve multiplier 1.0, world units.
    pub base_width: f64,
    /// World-pinned tiling period, world units (`u = s_abs / tile_world`).
    pub tile_world: f64,
}

impl Default for RibbonConfig {
    fn default() -> RibbonConfig {
        RibbonConfig {
            step: STEP_DEFAULT,
            spawn_cap: SPAWN_CAP_DEFAULT,
            max_length: MAX_LENGTH_DEFAULT,
            base_width: BASE_WIDTH_DEFAULT,
            tile_world: TILE_WORLD_DEFAULT,
        }
    }
}

impl RibbonConfig {
    fn validate(&self) -> Result<(), RibbonError> {
        if !self.step.is_finite() || self.step <= 0.0 {
            return Err(RibbonError::BadConfig { field: "step" });
        }
        if self.spawn_cap == 0 || self.spawn_cap > POINTS_MAX {
            return Err(RibbonError::BadConfig { field: "spawn_cap" });
        }
        if !self.max_length.is_finite() || self.max_length <= 0.0 {
            return Err(RibbonError::BadConfig {
                field: "max_length",
            });
        }
        if !self.base_width.is_finite() || self.base_width < 0.0 {
            return Err(RibbonError::BadConfig {
                field: "base_width",
            });
        }
        if !self.tile_world.is_finite() || self.tile_world <= 0.0 {
            return Err(RibbonError::BadConfig {
                field: "tile_world",
            });
        }
        Ok(())
    }
}

/// One laid ribbon point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RibbonPoint {
    /// World position.
    pub position: Vec3,
    /// Unit direction of travel when the point was laid.
    pub tangent: Vec3,
    /// Cumulative driver travel at lay time, world units. Monotone
    /// non-decreasing from tail to head; the source of the pinned UV.
    pub s_abs: f64,
}

/// The ribbon builder: feed it head positions, read out points and meshes.
///
/// Storage is a ring buffer. The discipline that matters: the slot is
/// taken *before* the head index advances — advancing first writes the
/// new point one slot late and every point appears where its predecessor
/// started (the estate emitter's ordering trap, proven by the battery's
/// planted inversion control).
#[derive(Debug)]
pub struct RibbonBuilder {
    config: RibbonConfig,
    width_curve: WidthCurve,
    gradient: ColorGradient,
    ring: Vec<RibbonPoint>,
    /// Ring capacity, fixed at construction (bounded by [`POINTS_MAX`]).
    capacity: usize,
    /// Slot the newest point will take on the next lay.
    head_slot: usize,
    /// Number of live points.
    len: usize,
    /// Last head position accepted by `advance` (segment start).
    last_head: Option<Vec3>,
    /// Unspent distance accumulator, world units.
    accumulator: f64,
    /// Total driver travel, world units (the `s_abs` source).
    travel: f64,
}

impl RibbonBuilder {
    /// Create a builder. The ring capacity is derived from the config:
    /// enough points to cover `max_length` at `step` spacing, plus the
    /// head point and slack, bounded by [`POINTS_MAX`].
    ///
    /// # Errors
    /// [`RibbonError::BadConfig`] when any config field is out of range.
    pub fn new(
        config: RibbonConfig,
        width_curve: WidthCurve,
        gradient: ColorGradient,
    ) -> Result<RibbonBuilder, RibbonError> {
        config.validate()?;
        let needed = (config.max_length / config.step).ceil();
        #[allow(clippy::cast_precision_loss)]
        let capacity_f = needed + config.spawn_cap as f64 + 2.0;
        let capacity = if capacity_f >= POINTS_MAX as f64 {
            POINTS_MAX
        } else {
            // capacity_f is finite and >= 2 here by validation.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let cap = capacity_f as usize;
            cap.max(2)
        };
        debug_assert!((2..=POINTS_MAX).contains(&capacity));
        Ok(RibbonBuilder {
            config,
            width_curve,
            gradient,
            ring: vec![
                RibbonPoint {
                    position: Vec3::ZERO,
                    tangent: Vec3::ZERO,
                    s_abs: 0.0
                };
                capacity
            ],
            capacity,
            head_slot: 0,
            len: 0,
            last_head: None,
            accumulator: 0.0,
            travel: 0.0,
        })
    }

    /// The configuration this builder was created with.
    #[must_use]
    pub fn config(&self) -> RibbonConfig {
        self.config
    }

    /// Number of live points.
    #[must_use]
    pub fn point_count(&self) -> usize {
        self.len
    }

    /// Total driver travel so far, world units.
    #[must_use]
    pub fn travel(&self) -> f64 {
        self.travel
    }

    /// Unspent distance in the accumulator, world units.
    #[must_use]
    pub fn accumulator(&self) -> f64 {
        self.accumulator
    }

    /// Slot of the `age`-th point counting back from the head
    /// (age 0 = newest). Caller guarantees `age < len`.
    fn slot_of_age(&self, age: usize) -> usize {
        debug_assert!(age < self.len);
        // head_slot points one past the newest point.
        (self.head_slot + self.capacity - 1 - (age % self.capacity)) % self.capacity
    }

    /// Point at `age` counting back from the head (0 = newest), if any.
    #[must_use]
    pub fn point_at_age(&self, age: usize) -> Option<RibbonPoint> {
        if age >= self.len {
            return None;
        }
        Some(self.ring[self.slot_of_age(age)])
    }

    /// Iterate points newest-to-oldest (head first).
    pub fn iter_head_first(&self) -> impl Iterator<Item = RibbonPoint> + '_ {
        (0..self.len).map(move |age| {
            let slot = self.slot_of_age(age);
            self.ring[slot]
        })
    }

    /// Total arc length of the live polyline, head to tail, world units.
    #[must_use]
    pub fn total_length(&self) -> f64 {
        let mut total = 0.0f64;
        let mut previous: Option<Vec3> = None;
        for point in self.iter_head_first() {
            if let Some(prev) = previous {
                total += point.position.minus(prev).length();
            }
            previous = Some(point.position);
        }
        total
    }

    /// Lay one point: take the current slot, *then* advance the index.
    fn lay(&mut self, position: Vec3, tangent: Vec3, s_abs: f64) {
        let slot = self.head_slot;
        self.ring[slot] = RibbonPoint {
            position,
            tangent,
            s_abs,
        };
        self.head_slot = (slot + 1) % self.capacity;
        if self.len < self.capacity {
            self.len += 1;
        }
    }

    /// Advance the driver to `head`, laying points by distance.
    ///
    /// The frame's movement segment is `last_head -> head`. Distance is
    /// accumulated and spent in fixed `step` increments; accounting is by
    /// cumulative travel: the `k`-th point laid in this call sits at
    /// distance `k * step - accumulator_before` along the segment, where
    /// `accumulator_before` is the unspent distance carried into the call,
    /// clamped into the segment (debt from a capped teleport drains at
    /// the segment start, the most recent known path position). At most
    /// `spawn_cap` points are laid per call; unspent distance stays in
    /// the accumulator, never exploded into extra points. The first call
    /// lays the head point itself. After laying, the tail is shortened
    /// to `max_length` by [`RibbonBuilder::enforce_length_limit`].
    ///
    /// Returns the number of points laid by this call.
    ///
    /// # Errors
    /// [`RibbonError::NonFiniteHead`] when `head` has a non-finite
    /// component; the builder state is unchanged in that case.
    pub fn advance(&mut self, head: Vec3) -> Result<usize, RibbonError> {
        if !head.is_finite() {
            return Err(RibbonError::NonFiniteHead);
        }
        let Some(start) = self.last_head else {
            // First contact: the head point itself, tangent unknown yet.
            self.lay(head, Vec3::ZERO, self.travel);
            self.last_head = Some(head);
            return Ok(1);
        };
        let segment = head.minus(start);
        let moved = segment.length();
        self.last_head = Some(head);
        if moved == 0.0 {
            return Ok(0);
        }
        let tangent = segment.scale(1.0 / moved);
        let accumulator_before = self.accumulator;
        self.accumulator += moved;
        let mut laid = 0usize;
        while self.accumulator >= self.config.step && laid < self.config.spawn_cap {
            self.accumulator -= self.config.step;
            self.travel += self.config.step;
            laid += 1;
            #[allow(clippy::cast_precision_loss)]
            let along = (laid as f64) * self.config.step - accumulator_before;
            let t = (along / moved).clamp(0.0, 1.0);
            let position = start.lerp(head, t);
            let s_abs = self.travel;
            self.lay(position, tangent, s_abs);
        }
        if laid > 0 {
            self.fix_head_tangent(tangent);
            self.enforce_length_limit();
        }
        Ok(laid)
    }

    /// The first point ever laid carries a zero tangent (no segment
    /// existed yet); once a real segment exists, backfill it so the mesh
    /// never sees a degenerate tangent at the tail.
    fn fix_head_tangent(&mut self, tangent: Vec3) {
        if self.len < 2 {
            return;
        }
        let oldest_age = self.len - 1;
        let slot = self.slot_of_age(oldest_age);
        if self.ring[slot].tangent == Vec3::ZERO {
            self.ring[slot].tangent = tangent;
        }
    }

    /// Shorten the tail until the total arc length is at most
    /// `max_length` (plus float slack): interpolate the tail point toward
    /// its predecessor by the excess fraction — position and `s_abs`
    /// lerped together, so UV pinning survives the trim — or drop the
    /// tail point when the excess consumes its whole section.
    pub fn enforce_length_limit(&mut self) {
        let mut guard = 0usize;
        while self.len >= 2 && guard < self.capacity {
            guard += 1;
            let total = self.total_length();
            let excess = total - self.config.max_length;
            if excess <= 0.0 {
                return;
            }
            let tail_age = self.len - 1;
            let tail = self.ring[self.slot_of_age(tail_age)];
            let predecessor = self.ring[self.slot_of_age(tail_age - 1)];
            let section = tail.position.minus(predecessor.position).length();
            if section <= 0.0 || excess >= section {
                // Section fully consumed: drop the tail point.
                self.len -= 1;
            } else {
                let fraction = excess / section;
                let slot = self.slot_of_age(tail_age);
                self.ring[slot].position = tail.position.lerp(predecessor.position, fraction);
                self.ring[slot].s_abs = tail.s_abs + (predecessor.s_abs - tail.s_abs) * fraction;
            }
        }
        debug_assert!(self.len < 2 || self.total_length() <= self.config.max_length + 1e-9);
    }

    /// Sample the width multiplier at `ratio` (0 = head, 1 = tail tip).
    #[must_use]
    pub fn sample_width(&self, ratio: f64) -> f64 {
        self.width_curve.sample(ratio)
    }

    /// Sample the colour at `ratio` (0 = head, 1 = tail tip).
    #[must_use]
    pub fn sample_color(&self, ratio: f64) -> [f64; 4] {
        self.gradient.sample(ratio)
    }

    /// Build the camera-facing triangle mesh for the current points.
    ///
    /// Three vertices per point (left, centre, right) in head-first
    /// order; the side vector is `normalize(cross(tangent, view_dir))`
    /// with `view_dir` from the point toward `camera_pos`. Per point:
    /// `ratio = arc length from head / total length`, width
    /// `base_width * width_curve.sample(ratio)`, colour
    /// `gradient.sample(ratio)`, `uv.u = s_abs / tile_world` (pinned),
    /// `uv.v` in {0, 0.5, 1}. Twelve indices (four triangles) per
    /// segment. A point whose tangent is parallel to the view direction
    /// reuses the previous point's side vector (or +X for the first).
    #[must_use]
    pub fn build_mesh(&self, camera_pos: Vec3) -> RibbonMesh {
        let count = self.len;
        let mut mesh = RibbonMesh {
            positions: Vec::with_capacity(count * 3),
            uvs: Vec::with_capacity(count * 3),
            colors: Vec::with_capacity(count * 3),
            indices: Vec::with_capacity(count.saturating_sub(1) * 12),
        };
        if count == 0 {
            return mesh;
        }
        // Arc length from the head for each point, head-first.
        let points: Vec<RibbonPoint> = self.iter_head_first().collect();
        let mut arc_from_head = vec![0.0f64; count];
        for i in 1..count {
            arc_from_head[i] =
                arc_from_head[i - 1] + points[i].position.minus(points[i - 1].position).length();
        }
        let total = arc_from_head[count - 1];
        let mut side = Vec3::new(1.0, 0.0, 0.0);
        for (i, point) in points.iter().enumerate() {
            let ratio = if total > 0.0 {
                arc_from_head[i] / total
            } else {
                0.0
            };
            let view_dir = camera_pos.minus(point.position).normalize_or_zero();
            let candidate = point.tangent.cross(view_dir).normalize_or_zero();
            if candidate != Vec3::ZERO {
                side = candidate;
            }
            let half_width = 0.5 * self.config.base_width * self.width_curve.sample(ratio);
            let color = self.gradient.sample(ratio);
            let u = point.s_abs / self.config.tile_world;
            let left = point.position.minus(side.scale(half_width));
            let right = point.position.plus(side.scale(half_width));
            mesh.positions.push(left);
            mesh.positions.push(point.position);
            mesh.positions.push(right);
            mesh.uvs.push([u, 0.0]);
            mesh.uvs.push([u, 0.5]);
            mesh.uvs.push([u, 1.0]);
            mesh.colors.push(color);
            mesh.colors.push(color);
            mesh.colors.push(color);
        }
        for i in 0..count.saturating_sub(1) {
            #[allow(clippy::cast_possible_truncation)]
            let a = (i * 3) as u32;
            #[allow(clippy::cast_possible_truncation)]
            let b = ((i + 1) * 3) as u32;
            // Two quads per segment: left-centre and centre-right.
            mesh.indices
                .extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
            mesh.indices
                .extend_from_slice(&[a + 1, b + 1, a + 2, a + 2, b + 1, b + 2]);
        }
        debug_assert_eq!(mesh.positions.len(), count * 3);
        debug_assert_eq!(mesh.indices.len(), count.saturating_sub(1) * 12);
        mesh
    }
}

/// A built ribbon mesh: parallel vertex attribute arrays plus indices.
/// Vertex order per point is (left, centre, right), points head-first.
#[derive(Debug, Clone, PartialEq)]
pub struct RibbonMesh {
    /// Vertex positions, 3 per point.
    pub positions: Vec<Vec3>,
    /// UV per vertex; `u` is world-pinned, `v` in {0, 0.5, 1}.
    pub uvs: Vec<[f64; 2]>,
    /// RGBA colour per vertex.
    pub colors: Vec<[f64; 4]>,
    /// Triangle indices, 12 per segment.
    pub indices: Vec<u32>,
}

impl RibbonMesh {
    /// A stable byte serialisation of every buffer, for determinism
    /// comparison by hash (used by the battery and available to callers).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.positions.len() * 80);
        for p in &self.positions {
            out.extend_from_slice(&p.x.to_le_bytes());
            out.extend_from_slice(&p.y.to_le_bytes());
            out.extend_from_slice(&p.z.to_le_bytes());
        }
        for uv in &self.uvs {
            out.extend_from_slice(&uv[0].to_le_bytes());
            out.extend_from_slice(&uv[1].to_le_bytes());
        }
        for c in &self.colors {
            for channel in c {
                out.extend_from_slice(&channel.to_le_bytes());
            }
        }
        for idx in &self.indices {
            out.extend_from_slice(&idx.to_le_bytes());
        }
        out
    }
}
