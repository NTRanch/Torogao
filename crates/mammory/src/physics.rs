//! The OpenOPPAI 2D physics lab, adapted into mammory:
//! a dual-dome volume-preserving spring-damper simulation on
//! a canonical `1200 x 750` stage.
//!
//! Mechanism (adapted from OpenOPPAI Physics Lab by NyxYujin,
//! MIT; see `THIRD_PARTY_NOTICES.md` in this crate): each dome
//! is one point mass per axis under a spring whose constant
//! derives from the lab's size/stiffness parameters, integrated
//! semi-implicitly at substeps of at most 4 ms. The surface
//! deformation is the bulge kernel: a Gaussian dent at the
//! pressure-shifted contact plus a pressure patch with a
//! positive lobe and a negative surround (the volume-preserving
//! construction), blended against an 81-sample multi-contact
//! indentation field built from the same lobe/surround kernel,
//! tanh-saturated and relaxed toward its goal at 23/s.
//! Gentle mode (reduced motion without the full-motion
//! override) swaps the fixed damping for critical damping.
//!
//! Determinism: pure f64 arithmetic, fixed substep rule, no
//! clock/RNG/IO; identical inputs give bit-identical snapshots.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::SwayError;

/// Canonical stage width in logical pixels.
pub const STAGE_WIDTH: f64 = 1200.0;
/// Canonical stage height in logical pixels.
pub const STAGE_HEIGHT: f64 = 750.0;
/// Floor baseline Y coordinate in stage space.
pub const FLOOR_Y: f64 = 600.0;
/// Horizontal offset of each dome center from stage midpoint (`600 +/- 280`).
pub const DOME_OFFSET_X: f64 = 280.0;
/// Number of surface deformation samples across each dome silhouette (`u in [-1, 1]`).
pub const FIELD_SAMPLES: usize = 81;
/// Minimum supported size percentage.
pub const MIN_SIZE: f64 = 60.0;
/// Maximum supported size percentage.
pub const MAX_SIZE: f64 = 140.0;
/// Minimum supported stiffness parameter.
pub const MIN_STIFFNESS: f64 = 1.0;
/// Maximum supported stiffness parameter.
pub const MAX_STIFFNESS: f64 = 100.0;
/// Default size percentage.
pub const DEFAULT_SIZE: f64 = 100.0;
/// Default stiffness value.
pub const DEFAULT_STIFFNESS: f64 = 20.0;
/// Maximum single simulation substep in seconds.
const MAX_SUBSTEP_SEC: f64 = 0.004;
/// Maximum clamped frame delta in seconds.
const MAX_FRAME_DT_SEC: f64 = 0.05;

/// Side selector for left, right, or both domes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// Left dome (`side = -1`).
    Left,
    /// Right dome (`side = +1`).
    Right,
    /// Both domes simultaneously (`side = 0`).
    Both,
}

impl Side {
    /// Parses a side selector string (`"left"`, `"right"`, `"both"`).
    pub fn parse(value: &str) -> Result<Self, SwayError> {
        match value.trim().to_ascii_lowercase().as_str() {
            "left" | "l" | "-1" => Ok(Self::Left),
            "right" | "r" | "1" | "+1" => Ok(Self::Right),
            "both" | "all" | "0" | "" => Ok(Self::Both),
            other => Err(SwayError::InvalidArgument(format!(
                "side must be 'left', 'right', or 'both': {other:?}"
            ))),
        }
    }

    /// Returns the numeric sign (`-1.0`, `1.0`, or `0.0`).
    pub const fn sign(self) -> f64 {
        match self {
            Self::Left => -1.0,
            Self::Right => 1.0,
            Self::Both => 0.0,
        }
    }

    /// Returns the canonical lowercase string label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Both => "both",
        }
    }
}

/// Configuration parameters for the 2D physics lab.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LabConfig {
    /// Size percentage (`60.0..=140.0`, default `100.0`).
    pub size: f64,
    /// Stiffness value (`1.0..=100.0`, default `20.0`).
    pub stiffness: f64,
    /// Whether reduced-motion critical damping is active.
    pub reduced_motion: bool,
    /// Whether to override reduced-motion and play full oscillations.
    pub full_motion: bool,
    /// Whether the geodesic wireframe mesh overlay is rendered.
    pub show_mesh: bool,
}

impl Default for LabConfig {
    fn default() -> Self {
        Self {
            size: DEFAULT_SIZE,
            stiffness: DEFAULT_STIFFNESS,
            reduced_motion: false,
            full_motion: false,
            show_mesh: true,
        }
    }
}

impl LabConfig {
    /// Validates the configuration.
    pub fn validate(self) -> Result<Self, SwayError> {
        if !self.size.is_finite() || !(MIN_SIZE..=MAX_SIZE).contains(&self.size) {
            return Err(SwayError::InvalidArgument(format!(
                "size must be finite and within {MIN_SIZE}..={MAX_SIZE}: {}",
                self.size
            )));
        }
        if !self.stiffness.is_finite() || !(MIN_STIFFNESS..=MAX_STIFFNESS).contains(&self.stiffness)
        {
            return Err(SwayError::InvalidArgument(format!(
                "stiffness must be finite and within {MIN_STIFFNESS}..={MAX_STIFFNESS}: {}",
                self.stiffness
            )));
        }
        Ok(self)
    }

    /// Returns whether critical-damping gentle mode is active.
    pub const fn gentle(self) -> bool {
        self.reduced_motion && !self.full_motion
    }

    /// Normalized scale factor (`size / 100`).
    pub fn scale(self) -> f64 {
        self.size / 100.0
    }

    /// Derived dome radius in stage pixels.
    pub fn radius(self) -> f64 {
        let s = self.scale();
        285.0 * s / (1.0 + 0.58 * s)
    }

    /// Derived rest dome height in stage pixels.
    pub fn height(self) -> f64 {
        self.radius() * (1.04 + self.stiffness * 0.001)
    }

    /// Derived softness factor (`max(0, (40 - stiffness) / 39)`).
    pub fn softness(self) -> f64 {
        ((40.0 - self.stiffness) / 39.0).max(0.0)
    }

    /// Derived vertical spring constant `k`.
    pub fn spring(self) -> f64 {
        let s = self.scale();
        (98.0 + self.stiffness * 5.0 - 55.0 * self.softness()) / (s * s)
    }
}

/// Geometry descriptor used by gesture recognizers to map coordinates onto the domes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LabGeometry {
    /// Current dome radius in stage pixels.
    pub radius: f64,
    /// Current dome rest height in stage pixels.
    pub height: f64,
    /// Floor Y coordinate in stage pixels.
    pub floor: f64,
}

/// One fingertip or external contact pressing into a dome.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContactPoint {
    /// Target dome side (`"left"` or `"right"`).
    pub side: String,
    /// Normalized horizontal position across the dome (`-1.0..=1.0`).
    pub u: f64,
    /// Normalized contact force (`0.0..=1.0`).
    pub force: f64,
    /// Normalized downward approach speed (`0.0..=1.0`).
    pub speed: f64,
}

/// Runtime state of one dome.
#[derive(Clone, Debug, PartialEq)]
pub struct DomeBody {
    /// Side sign (`-1.0` for left, `+1.0` for right).
    pub side: f64,
    /// Lateral normalized displacement.
    pub x: f64,
    /// Vertical normalized displacement.
    pub y: f64,
    /// Lateral normalized velocity.
    pub vx: f64,
    /// Vertical normalized velocity.
    pub vy: f64,
    /// Active contact center `u` for single-point hold.
    pub contact: f64,
    /// Active single-point hold pressure.
    pub pressure: f64,
    /// Aggregate freehand multi-contact force.
    pub force: f64,
    /// Number of active multi-point contacts on this dome.
    pub touch_count: usize,
    /// Blend factor `[0, 1]` between single-point bulge and multi-point field.
    pub blend: f64,
    /// Smoothed 81-point surface indentation field.
    pub field: [f64; FIELD_SAMPLES],
    /// Target 81-point surface indentation field.
    pub goal: [f64; FIELD_SAMPLES],
}

impl DomeBody {
    fn new(side: f64) -> Self {
        Self {
            side,
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            contact: 0.0,
            pressure: 0.0,
            force: 0.0,
            touch_count: 0,
            blend: 0.0,
            field: [0.0; FIELD_SAMPLES],
            goal: [0.0; FIELD_SAMPLES],
        }
    }

    fn clear_dynamic(&mut self) {
        self.contact = 0.0;
        self.pressure = 0.0;
        self.x = 0.0;
        self.y = 0.0;
        self.vx = 0.0;
        self.vy = 0.0;
        self.blend = 0.0;
        self.force = 0.0;
        self.touch_count = 0;
        self.field.fill(0.0);
        self.goal.fill(0.0);
    }

    /// Evaluates the vertical surface indentation/bulge at normalized horizontal position `u`.
    pub fn bulge(&self, u: f64, r: f64, dent: f64, softness: f64) -> f64 {
        let d = (u - self.contact).powi(2);
        let patch = 1.24 * (-16.0 * d).exp() - 0.24 * (-4.0 * d).exp();
        let center = self.contact * (self.pressure * 4.0).min(1.0);
        let single = dent * (-12.0 * (u - center).powi(2)).exp() * (1.0 - center * center)
            + self.pressure * r * (1.0 - u * u) * patch;
        if self.blend == 0.0 {
            return single;
        }
        let index = ((u + 1.0) * 40.0).clamp(0.0, 80.0);
        let i = (index.floor() as usize).min(79);
        let frac = index - (i as f64);
        let amount = self.field[i] + (self.field[i + 1] - self.field[i]) * frac;
        single * (1.0 - self.blend) + r * amount * (1.0 - u * u) * (0.09 + 0.26 * softness)
    }
}

/// Serializable telemetry snapshot for one dome.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DomeSnapshot {
    /// Side label (`"left"` or `"right"`).
    pub side: String,
    /// Lateral normalized displacement.
    pub x: f64,
    /// Vertical normalized displacement.
    pub y: f64,
    /// Lateral normalized velocity.
    pub vx: f64,
    /// Vertical normalized velocity.
    pub vy: f64,
    /// Active single-point hold pressure.
    pub pressure: f64,
    /// Active contact center `u`.
    pub contact: f64,
    /// Blend weight of the multi-touch surface field.
    pub blend: f64,
}

/// Serializable telemetry snapshot for the full lab state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LabSnapshot {
    /// Total number of recorded interaction trials.
    pub trials: u64,
    /// Whether the idle poster-diagram preview pose is currently shown.
    pub preview: bool,
    /// Remaining blend weight `[0, 1]` of the preview pose.
    pub preview_weight: f64,
    /// Whether the simulation still has active motion or held contacts.
    pub active: bool,
    /// Left dome telemetry.
    pub left: DomeSnapshot,
    /// Right dome telemetry.
    pub right: DomeSnapshot,
}

/// Active input ownership slot: single-owner semantics across
/// the pointer and freehand input routes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputMode {
    None,
    Pointer,
    Freehand,
}

/// Precomputed subdivided geodesic hemisphere wireframe topology.
#[derive(Clone, Debug)]
pub struct HemisphereMesh {
    /// Unit-sphere vertices `[x, y, z]` on the upper hemisphere (`y >= 0`).
    pub points: Vec<[f64; 3]>,
    /// Unique undirected triangle edges `(i, j)`.
    pub edges: Vec<(usize, usize)>,
}

impl HemisphereMesh {
    /// Subdivides six spherical triangles twice, sharing midpoints and deduplicating edges.
    pub fn generate() -> Self {
        let mut points: Vec<[f64; 3]> = Vec::with_capacity(64);
        points.push([0.0, 1.0, 0.0]);
        for i in 0..6 {
            let angle = (i as f64) * std::f64::consts::PI / 3.0;
            points.push([angle.cos(), 0.0, angle.sin()]);
        }
        let mut edges = Vec::new();
        let mut seen: HashSet<usize> = HashSet::new();
        let mut middle: HashMap<usize, usize> = HashMap::new();

        fn edge_key(a: usize, b: usize) -> usize {
            a.min(b) * 1000 + a.max(b)
        }

        fn midpoint(
            a: usize,
            b: usize,
            points: &mut Vec<[f64; 3]>,
            middle: &mut HashMap<usize, usize>,
        ) -> usize {
            let id = edge_key(a, b);
            if let Some(&idx) = middle.get(&id) {
                return idx;
            }
            let pa = points[a];
            let pb = points[b];
            let sum = [pa[0] + pb[0], pa[1] + pb[1], pa[2] + pb[2]];
            let len = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
            let idx = points.len();
            points.push([sum[0] / len, sum[1] / len, sum[2] / len]);
            middle.insert(id, idx);
            idx
        }

        #[allow(clippy::too_many_arguments)]
        fn subdivide(
            a: usize,
            b: usize,
            c: usize,
            depth: u8,
            points: &mut Vec<[f64; 3]>,
            edges: &mut Vec<(usize, usize)>,
            seen: &mut HashSet<usize>,
            middle: &mut HashMap<usize, usize>,
        ) {
            if depth == 0 {
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    let key = edge_key(i, j);
                    if seen.insert(key) {
                        edges.push((i, j));
                    }
                }
                return;
            }
            let d = midpoint(a, b, points, middle);
            let e = midpoint(b, c, points, middle);
            let f = midpoint(c, a, points, middle);
            subdivide(a, d, f, depth - 1, points, edges, seen, middle);
            subdivide(d, b, e, depth - 1, points, edges, seen, middle);
            subdivide(f, e, c, depth - 1, points, edges, seen, middle);
            subdivide(d, e, f, depth - 1, points, edges, seen, middle);
        }

        for i in 0..6 {
            subdivide(
                0,
                i + 1,
                (i + 1) % 6 + 1,
                2,
                &mut points,
                &mut edges,
                &mut seen,
                &mut middle,
            );
        }

        Self { points, edges }
    }
}

/// The 2D dual-dome physics lab simulator.
#[derive(Clone, Debug)]
pub struct LabPhysics {
    config: LabConfig,
    bodies: [DomeBody; 2],
    trials: u64,
    preview: bool,
    preview_weight: f64,
    held_side: Option<Side>,
    target_contact: f64,
    input_mode: InputMode,
    active: bool,
}

impl LabPhysics {
    /// Creates a new simulation initialized in the idle preview pose.
    pub fn new(config: LabConfig) -> Result<Self, SwayError> {
        let config = config.validate()?;
        Ok(Self {
            config,
            bodies: [DomeBody::new(-1.0), DomeBody::new(1.0)],
            trials: 0,
            preview: true,
            preview_weight: 1.0,
            held_side: None,
            target_contact: 0.0,
            input_mode: InputMode::None,
            active: false,
        })
    }

    /// Returns the active configuration.
    pub const fn config(&self) -> LabConfig {
        self.config
    }

    /// Updates configuration parameters after validation.
    pub fn set_config(&mut self, config: LabConfig) -> Result<(), SwayError> {
        self.config = config.validate()?;
        Ok(())
    }

    /// Returns current stage geometry for gesture recognizers.
    pub fn geometry(&self) -> LabGeometry {
        LabGeometry {
            radius: self.config.radius(),
            height: self.config.height(),
            floor: FLOOR_Y,
        }
    }

    /// Returns the two dome bodies `[left, right]`.
    pub const fn bodies(&self) -> &[DomeBody; 2] {
        &self.bodies
    }

    /// Returns whether the idle preview diagram is currently visible.
    pub const fn is_preview(&self) -> bool {
        self.preview
    }

    /// Returns the current preview fade weight `[0, 1]`.
    pub const fn preview_weight(&self) -> f64 {
        self.preview_weight
    }

    /// Returns whether the simulation needs further frame stepping.
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Returns the total trial count.
    pub const fn trials(&self) -> u64 {
        self.trials
    }

    /// Resets the simulation to its initial preview pose and zeroes the trial counter.
    pub fn reset(&mut self) {
        self.release_hold();
        self.rest();
        self.preview = true;
        self.preview_weight = 1.0;
        self.trials = 0;
    }

    /// Stops motion and clears transient deformation fields and active holds without altering `trials`.
    pub fn rest(&mut self) {
        self.held_side = None;
        self.input_mode = InputMode::None;
        self.active = false;
        self.preview_weight = 0.0;
        for body in &mut self.bodies {
            body.clear_dynamic();
        }
    }

    /// Increments the trial counter and applies a unit bounce impulse to `side`.
    pub fn bounce(&mut self, side: Side) {
        self.trials = self.trials.saturating_add(1);
        self.impulse(side, 1.0);
    }

    /// Applies a velocity impulse to one or both domes without incrementing `trials`.
    pub fn impulse(&mut self, side: Side, amount: f64) {
        if !amount.is_finite() {
            return;
        }
        self.preview = false;
        let speed = self.config.spring().sqrt();
        let softness = self.config.softness();
        let motion_scale = if self.config.gentle() { 0.31 } else { 0.47 };
        for body in &mut self.bodies {
            let matches_side = side == Side::Both || body.side == side.sign();
            let weight = if matches_side { 1.0 } else { 0.13 };
            let kick = speed * (1.0 + 0.5 * softness) * weight * amount * motion_scale;
            body.vy = (body.vy - kick).max(-speed);
            body.vx = (body.vx + body.side * kick * 0.075).clamp(-speed * 0.12, speed * 0.12);
        }
        self.active = true;
    }

    /// Starts holding and pressing one dome at stage X coordinate `stage_x` (`-600..=600` relative to center).
    pub fn begin_hold(&mut self, stage_x: f64) {
        if !stage_x.is_finite() {
            return;
        }
        self.clear_freehand_contacts();
        let side = if stage_x < 0.0 {
            Side::Left
        } else {
            Side::Right
        };
        self.input_mode = InputMode::Pointer;
        self.held_side = Some(side);
        self.target_contact = self.contact_from_stage_x(side, stage_x);
        let idx = if side == Side::Left { 0 } else { 1 };
        if self.bodies[idx].pressure < 0.01 {
            self.bodies[idx].contact = self.target_contact;
        }
        self.trials = self.trials.saturating_add(1);
        self.impulse(side, 0.0);
    }

    /// Updates the horizontal contact point while a dome is held.
    pub fn move_hold(&mut self, stage_x: f64) {
        if !stage_x.is_finite() {
            return;
        }
        if let Some(side) = self.held_side {
            self.target_contact = self.contact_from_stage_x(side, stage_x);
        }
    }

    /// Releases any active single-point or freehand press.
    pub fn release_hold(&mut self) {
        self.held_side = None;
        if self.input_mode == InputMode::Freehand {
            self.clear_freehand_contacts();
        }
        self.input_mode = InputMode::None;
    }

    /// Applies multi-finger freehand pressure contacts.
    ///
    /// All contacts are validated before any state mutates, so an
    /// `Err` leaves the simulation untouched.
    pub fn press_contacts(
        &mut self,
        contacts: &[ContactPoint],
        hand_visible: bool,
    ) -> Result<(), SwayError> {
        if self.input_mode == InputMode::Pointer {
            return Ok(());
        }

        // Validate all contacts before mutating any simulation state.
        let mut parsed: Vec<(f64, f64, f64, f64)> = Vec::with_capacity(contacts.len());
        for c in contacts {
            let side = Side::parse(&c.side)?;
            if side == Side::Both {
                return Err(SwayError::InvalidArgument(
                    "contact point side must be 'left' or 'right'".to_owned(),
                ));
            }
            if !c.u.is_finite() || !c.force.is_finite() || !c.speed.is_finite() {
                return Err(SwayError::InvalidArgument(
                    "contact point values must be finite".to_owned(),
                ));
            }
            parsed.push((
                side.sign(),
                c.u.clamp(-1.0, 1.0),
                c.force.clamp(0.0, 1.0),
                c.speed.clamp(0.0, 1.0),
            ));
        }

        if hand_visible && self.preview {
            self.impulse(Side::Both, 0.0);
        }
        if parsed.is_empty() {
            if self.input_mode == InputMode::Freehand {
                self.release_hold();
            }
            return Ok(());
        }

        if self.input_mode == InputMode::None {
            self.input_mode = InputMode::Freehand;
            self.trials = self.trials.saturating_add(1);
            self.impulse(Side::Both, 0.0);
        }

        let speed_base = self.config.spring().sqrt();
        let gentle = self.config.gentle();
        for body in &mut self.bodies {
            let mut count = 0usize;
            let mut max_speed = 0.0f64;
            let mut force_sum = 0.0f64;
            for &(sign, _, force, spd) in &parsed {
                if sign == body.side {
                    count += 1;
                    max_speed = max_speed.max(spd);
                    force_sum += 0.59 * force;
                }
            }
            if count > 0 && body.touch_count == 0 && !gentle {
                body.vy = (body.vy - speed_base * 0.34 * max_speed).max(-speed_base);
            }
            body.touch_count = count;
            body.force = force_sum.min(1.0);
            for i in 0..FIELD_SAMPLES {
                let mut sum = 0.0;
                let sample_u = (i as f64) / 40.0 - 1.0;
                for &(sign, u, force, _) in &parsed {
                    if sign == body.side {
                        let d = (sample_u - u).powi(2);
                        sum += force * (1.14 * (-32.0 * d).exp() - 0.14 * (-8.0 * d).exp());
                    }
                }
                body.goal[i] = (1.35 * sum).tanh();
            }
        }
        self.active = true;
        Ok(())
    }

    /// Advances the simulation by `dt_sec` seconds (clamped to `[0, 0.05]`).
    ///
    /// Returns `true` if the simulation remains active and needs further frames.
    pub fn step(&mut self, dt_sec: f64) -> Result<bool, SwayError> {
        if !dt_sec.is_finite() || dt_sec < 0.0 {
            return Err(SwayError::InvalidArgument(format!(
                "dt must be finite and >= 0: {dt_sec}"
            )));
        }
        let mut dt = dt_sec.clamp(0.0, MAX_FRAME_DT_SEC);
        if dt == 0.0 {
            return Ok(self.active);
        }

        let scale = self.config.scale();
        let k = self.config.spring();
        let k_sqrt = k.sqrt();
        let gentle = self.config.gentle();
        let damping = if gentle { 2.0 * k_sqrt } else { 4.6 / scale };
        let lateral_damping = if gentle { 1.6 * k_sqrt } else { 5.0 / scale };
        let press_damping = 2.0 * k_sqrt;

        let mix = 1.0 - (-dt * 23.0).exp();
        for body in &mut self.bodies {
            if body.touch_count == 0 && body.blend == 0.0 {
                continue;
            }
            let target_blend = if body.touch_count > 0 { 1.0 } else { 0.0 };
            body.blend += (target_blend - body.blend) * mix;
            for i in 0..FIELD_SAMPLES {
                body.field[i] += (body.goal[i] - body.field[i]) * mix;
            }
        }

        let scale_sq = scale * scale;
        let load_cap = k * (42.0 / (k * scale_sq)).min(0.37);
        let single_pressure = 0.28 * 48.0 / (k * scale_sq);
        while dt > 0.0 {
            let step = dt.min(MAX_SUBSTEP_SEC);
            self.preview_weight *= (-step * 12.0).exp();
            let contact_alpha = 1.0 - (-step * 28.0).exp();
            let pressure_alpha = 1.0 - (-step * 15.0).exp();
            for body in &mut self.bodies {
                let single = self.held_side.is_some_and(|s| s.sign() == body.side);
                let pressing = single || body.touch_count > 0;
                let load_factor = if single { 1.0 } else { body.force };
                let load = load_factor * load_cap;
                if single {
                    body.contact += (self.target_contact - body.contact) * contact_alpha;
                }
                let target_pressure = if single { single_pressure } else { 0.0 };
                body.pressure += (target_pressure - body.pressure) * pressure_alpha;
                let v_damp = if pressing { press_damping } else { damping };
                body.vy -= step * (k * body.y + load + v_damp * body.vy);
                body.vx -= step * (0.64 * k * body.x + lateral_damping * body.vx);
                body.y += step * body.vy;
                body.x += step * body.vx;
            }
            dt -= step;
        }

        let has_energy = self.held_side.is_some()
            || self.input_mode == InputMode::Freehand
            || self.preview_weight > 0.001
            || self.bodies.iter().any(|b| {
                b.blend + b.pressure + b.vx.abs() + b.vy.abs() + b.x.abs() + b.y.abs() > 0.006
            });

        if has_energy {
            self.active = true;
        } else {
            self.rest();
        }
        Ok(self.active)
    }

    /// Captures a serializable telemetry snapshot of the current simulation state.
    pub fn snapshot(&self) -> LabSnapshot {
        LabSnapshot {
            trials: self.trials,
            preview: self.preview,
            preview_weight: self.preview_weight,
            active: self.active,
            left: DomeSnapshot {
                side: "left".to_owned(),
                x: self.bodies[0].x,
                y: self.bodies[0].y,
                vx: self.bodies[0].vx,
                vy: self.bodies[0].vy,
                pressure: self.bodies[0].pressure,
                contact: self.bodies[0].contact,
                blend: self.bodies[0].blend,
            },
            right: DomeSnapshot {
                side: "right".to_owned(),
                x: self.bodies[1].x,
                y: self.bodies[1].y,
                vx: self.bodies[1].vx,
                vy: self.bodies[1].vy,
                pressure: self.bodies[1].pressure,
                contact: self.bodies[1].contact,
                blend: self.bodies[1].blend,
            },
        }
    }

    fn contact_from_stage_x(&self, side: Side, stage_x: f64) -> f64 {
        ((stage_x - side.sign() * DOME_OFFSET_X) / self.config.radius()).clamp(-0.65, 0.65)
    }

    fn clear_freehand_contacts(&mut self) {
        for body in &mut self.bodies {
            body.touch_count = 0;
            body.goal.fill(0.0);
            body.force = 0.0;
        }
    }
}

/// Maps a point in rendered viewport pixels `(vx, vy)` to canonical stage X offset `[-600, 600]`.
pub fn viewport_x_to_stage_offset(vx: f64, width: f64, height: f64) -> f64 {
    if !vx.is_finite() || !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0
    {
        return 0.0;
    }
    let scale = (width / STAGE_WIDTH).min(height / STAGE_HEIGHT);
    let offset_x = (width - STAGE_WIDTH * scale) * 0.5;
    let stage_x = (vx - offset_x) / scale;
    stage_x - STAGE_WIDTH * 0.5
}
