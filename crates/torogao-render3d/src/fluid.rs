//! Bounded 2D grid fluid — the estate's first fluid
//! capability (Vulkan shader assets programme, lane V4).
//!
//! Scope, stated plainly: this is an effect-scale fluid,
//! not a general solver. A 2D MAC-grid (marker-and-cell)
//! fluid — emitter injection, gravity, semi-Lagrangian
//! advection, fixed-iteration Jacobi diffusion and
//! pressure projection — sized for pools, streams and
//! drips on surfaces: a vertical cross-section "tank" the
//! surface shaders render as a liquid slab. Hard bounds
//! on every dimension live in the constants below; a spec
//! that asks for more is refused at validation, never
//! clamped silently.
//!
//! Why MAC: velocities live on cell faces, pressure and
//! dye at cell centres, so the discrete divergence and
//! gradient are exact negative adjoints of each other,
//! boundary faces included. A uniform body force
//! (gravity) is a pure gradient field, so projection
//! removes it in a closed container instead of letting it
//! leak into the solenoidal field — the failure a
//! collocated central-difference pair exhibits (measured
//! during this lane's development: gravity + projection
//! from rest on a collocated grid grew kinetic energy
//! from 0 to ~122,000 in 300 steps; the MAC pair holds it
//! at ~0, gated by `gravity_is_balanced_in_a_closed_box`).
//!
//! Determinism contract: the sim advances only from
//! (initial state, spec, step count). The timestep is
//! spec data; emitter rate curves are functions of sim
//! time (`step_index * dt`), never of wall-clock. Every
//! stage is a double-buffered gather in a fixed order —
//! no atomics, no scatter — so a run to frame N
//! reproduces the frame-N state hash exactly.
//! [`FluidSim`] here is the CPU reference the GLSL
//! compute stages in `shaders/fluid_*.comp` mirror
//! operation-for-operation; the GPU driver
//! (`render3d-fluid`) hashes GPU readback with the same
//! [`hash_fields`] so a freeze is checkable on either
//! side.
//!
//! Layering: this module is API-agnostic (above the
//! backend boundary, like `reference.rs`). No GPU types
//! appear here.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Smallest grid dimension (cells) a spec may request.
pub const GRID_DIM_MIN: u32 = 8;
/// Largest grid dimension (cells) a spec may request.
pub const GRID_DIM_MAX: u32 = 128;
/// Hard cap on total cells (the budget every spec is
/// checked against): [`GRID_DIM_MAX`] squared.
pub const CELLS_MAX: u32 = GRID_DIM_MAX * GRID_DIM_MAX;
/// Hard cap on emitters per spec.
pub const EMITTERS_MAX: usize = 16;
/// Hard cap on solid obstacle discs per spec.
pub const OBSTACLES_MAX: usize = 8;
/// Hard cap on rate-curve keyframes per emitter.
pub const RATE_KEYS_MAX: usize = 16;
/// Hard cap on Jacobi iterations (diffusion or pressure).
pub const JACOBI_ITERS_MAX: u32 = 200;
/// Largest fixed timestep (seconds) a spec may request.
pub const DT_MAX: f32 = 0.1;
/// Largest emitter dye rate (dye units / second).
pub const DYE_RATE_MAX: f32 = 50.0;
/// Largest emitter exit speed (cells / second); also the
/// in-sim per-face speed clamp applied after injection.
pub const SPEED_MAX: f32 = 240.0;
/// Dye density ceiling applied at injection, so the
/// surface thickness derived from dye stays bounded.
pub const DYE_MAX: f32 = 16.0;
/// Largest total emitter footprint, as a fraction of the
/// grid's cells. An emitter set whose discs cover more
/// is over budget and refused at validation.
pub const EMITTER_FOOTPRINT_FRACTION_MAX: f32 = 0.5;

/// Why a fluid spec or step was refused. Typed, bounded
/// context; no panics cross this module's boundary.
#[derive(Debug, Clone, PartialEq)]
pub enum FluidError {
    /// A scalar field was out of range or non-finite.
    BadValue {
        /// Field name.
        field: &'static str,
        /// What was wrong.
        detail: String,
    },
    /// A count exceeded its named hard cap.
    OverBudget {
        /// What was requested.
        what: &'static str,
        /// Requested amount.
        requested: u64,
        /// The cap it exceeded.
        budget: u64,
    },
}

impl std::fmt::Display for FluidError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FluidError::BadValue { field, detail } => {
                write!(f, "fluid spec field {field}: {detail}")
            }
            FluidError::OverBudget {
                what,
                requested,
                budget,
            } => write!(
                f,
                "fluid spec over budget: {what} requested {requested}, budget {budget}"
            ),
        }
    }
}

impl std::error::Error for FluidError {}

fn bad(field: &'static str, detail: impl Into<String>) -> FluidError {
    FluidError::BadValue {
        field,
        detail: detail.into(),
    }
}

fn finite(field: &'static str, value: f32) -> Result<f32, FluidError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(bad(field, format!("{value} is not finite")))
    }
}

/// One emitter: a disc in grid coordinates that injects
/// velocity and dye. All values are scene data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmitterSpec {
    /// Disc centre, in cell coordinates (x right, y up).
    pub center: [f32; 2],
    /// Disc radius, in cells.
    pub radius: f32,
    /// Exit velocity injected toward, in cells / second.
    pub velocity: [f32; 2],
    /// Dye injected at disc centre, dye units / second,
    /// before the radial falloff.
    pub dye_rate: f32,
    /// Rate curve: `[time_seconds, multiplier]` keyframes,
    /// linearly interpolated, clamped at the ends. Empty
    /// means a constant multiplier of 1.
    pub rate_keys: Vec<[f32; 2]>,
}

impl EmitterSpec {
    /// The rate multiplier at sim time `t` (seconds).
    pub fn rate_at(&self, t: f32) -> f32 {
        let keys = &self.rate_keys;
        if keys.is_empty() {
            return 1.0;
        }
        if t <= keys[0][0] {
            return keys[0][1];
        }
        let last = keys[keys.len() - 1];
        if t >= last[0] {
            return last[1];
        }
        for pair in keys.windows(2) {
            let (t0, m0) = (pair[0][0], pair[0][1]);
            let (t1, m1) = (pair[1][0], pair[1][1]);
            if t >= t0 && t <= t1 {
                let span = t1 - t0;
                if span <= 0.0 {
                    return m1;
                }
                return m0 + (m1 - m0) * ((t - t0) / span);
            }
        }
        last[1]
    }

    /// Cells this disc covers (centre-included), counted
    /// exactly — the budget check's ground truth.
    fn footprint_cells(&self) -> u64 {
        let r = self.radius;
        let mut count = 0u64;
        let x0 = (self.center[0] - r).floor() as i32;
        let x1 = (self.center[0] + r).ceil() as i32;
        let y0 = (self.center[1] - r).floor() as i32;
        let y1 = (self.center[1] + r).ceil() as i32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = x as f32 + 0.5 - self.center[0];
                let dy = y as f32 + 0.5 - self.center[1];
                if dx * dx + dy * dy <= r * r {
                    count += 1;
                }
            }
        }
        count
    }
}

/// The liquid surface's shading parameters, consumed by
/// `shaders/fluid_surface.frag`. Named data, like every
/// other material in the tree.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SurfaceSpec {
    /// Liquid tint (linear RGB): the colour the surface
    /// approaches as thickness grows.
    pub tint: [f32; 3],
    /// Beer–Lambert absorption per unit thickness.
    pub absorption: f32,
    /// Blinn specular roughness, 0 (mirror) .. 1 (matte).
    pub roughness: f32,
    /// World-space z displacement per unit of dye, for
    /// the surface heightfield.
    pub height_scale: f32,
    /// What shows through thin / absent liquid (linear
    /// RGB).
    pub background: [f32; 3],
}

impl Default for SurfaceSpec {
    fn default() -> Self {
        SurfaceSpec {
            tint: [0.10, 0.30, 0.85],
            absorption: 0.55,
            roughness: 0.25,
            height_scale: 0.35,
            background: [0.02, 0.02, 0.03],
        }
    }
}

/// A complete fluid setup as data: grid, fixed timestep,
/// physical parameters, emitters, solid obstacle discs
/// (the "static set pieces" of a scene) and surface
/// shading. Validated by [`FluidSpec::validate`] before
/// any sim is built from it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FluidSpec {
    /// Grid width in cells,
    /// [`GRID_DIM_MIN`]..=[`GRID_DIM_MAX`].
    pub width: u32,
    /// Grid height in cells,
    /// [`GRID_DIM_MIN`]..=[`GRID_DIM_MAX`].
    pub height: u32,
    /// Fixed timestep, seconds. The sim never reads a
    /// clock; frame N is step N at this dt.
    pub dt: f32,
    /// Kinematic viscosity, cells² / second (0 =
    /// inviscid; diffusion stage skipped when 0 or
    /// iters 0).
    pub viscosity: f32,
    /// Body acceleration, cells / second².
    pub gravity: [f32; 2],
    /// Jacobi iterations for velocity diffusion.
    pub diffuse_iters: u32,
    /// Jacobi iterations for the pressure solve.
    pub project_iters: u32,
    /// Emitters, at most [`EMITTERS_MAX`].
    pub emitters: Vec<EmitterSpec>,
    /// Solid discs `[center_x, center_y, radius]` in
    /// cell coordinates, at most [`OBSTACLES_MAX`]. The
    /// grid border is always solid (the container).
    pub obstacles: Vec<[f32; 3]>,
    /// Surface shading parameters.
    pub surface: SurfaceSpec,
}

impl FluidSpec {
    /// Total cells the grid would allocate.
    pub fn cells(&self) -> u32 {
        self.width * self.height
    }

    /// Check every bound. A spec that fails is refused
    /// whole — nothing is clamped or repaired silently.
    pub fn validate(&self) -> Result<(), FluidError> {
        for (field, dim) in [("width", self.width), ("height", self.height)] {
            if !(GRID_DIM_MIN..=GRID_DIM_MAX).contains(&dim) {
                return Err(bad(
                    field,
                    format!("{dim} outside {GRID_DIM_MIN}..={GRID_DIM_MAX}"),
                ));
            }
        }
        if self.cells() > CELLS_MAX {
            return Err(FluidError::OverBudget {
                what: "grid cells",
                requested: self.cells() as u64,
                budget: CELLS_MAX as u64,
            });
        }
        let dt = finite("dt", self.dt)?;
        if dt <= 0.0 || dt > DT_MAX {
            return Err(bad("dt", format!("{dt} outside (0, {DT_MAX}]")));
        }
        let viscosity = finite("viscosity", self.viscosity)?;
        if viscosity < 0.0 {
            return Err(bad("viscosity", format!("{viscosity} is negative")));
        }
        finite("gravity[0]", self.gravity[0])?;
        finite("gravity[1]", self.gravity[1])?;
        for (field, iters) in [
            ("diffuse_iters", self.diffuse_iters),
            ("project_iters", self.project_iters),
        ] {
            if iters > JACOBI_ITERS_MAX {
                return Err(FluidError::OverBudget {
                    what: field,
                    requested: iters as u64,
                    budget: JACOBI_ITERS_MAX as u64,
                });
            }
        }
        if self.emitters.len() > EMITTERS_MAX {
            return Err(FluidError::OverBudget {
                what: "emitters",
                requested: self.emitters.len() as u64,
                budget: EMITTERS_MAX as u64,
            });
        }
        if self.obstacles.len() > OBSTACLES_MAX {
            return Err(FluidError::OverBudget {
                what: "obstacles",
                requested: self.obstacles.len() as u64,
                budget: OBSTACLES_MAX as u64,
            });
        }
        let mut footprint_total = 0u64;
        for (i, emitter) in self.emitters.iter().enumerate() {
            self.validate_emitter(i, emitter)?;
            footprint_total += emitter.footprint_cells();
        }
        let footprint_budget = (self.cells() as f32 * EMITTER_FOOTPRINT_FRACTION_MAX) as u64;
        if footprint_total > footprint_budget {
            return Err(FluidError::OverBudget {
                what: "emitter footprint cells",
                requested: footprint_total,
                budget: footprint_budget,
            });
        }
        for (i, obstacle) in self.obstacles.iter().enumerate() {
            let (cx, cy, r) = (obstacle[0], obstacle[1], obstacle[2]);
            finite("obstacle center", cx)?;
            finite("obstacle center", cy)?;
            finite("obstacle radius", r)?;
            if r <= 0.0 {
                return Err(bad(
                    "obstacle radius",
                    format!("obstacle {i} radius {r} is not positive"),
                ));
            }
            if cx < 0.0 || cx > self.width as f32 || cy < 0.0 || cy > self.height as f32 {
                return Err(bad(
                    "obstacle center",
                    format!("obstacle {i} centre ({cx}, {cy}) outside the grid"),
                ));
            }
        }
        for (i, c) in self.surface.tint.iter().enumerate() {
            let v = finite("surface tint", *c)?;
            if !(0.0..=1.0).contains(&v) {
                return Err(bad("surface tint", format!("tint[{i}] {v} outside 0..=1")));
            }
        }
        for (i, c) in self.surface.background.iter().enumerate() {
            let v = finite("surface background", *c)?;
            if !(0.0..=1.0).contains(&v) {
                return Err(bad(
                    "surface background",
                    format!("background[{i}] {v} outside 0..=1"),
                ));
            }
        }
        let absorption = finite("surface absorption", self.surface.absorption)?;
        if absorption < 0.0 {
            return Err(bad(
                "surface absorption",
                format!("{absorption} is negative"),
            ));
        }
        let roughness = finite("surface roughness", self.surface.roughness)?;
        if !(0.0..=1.0).contains(&roughness) {
            return Err(bad(
                "surface roughness",
                format!("{roughness} outside 0..=1"),
            ));
        }
        finite("surface height_scale", self.surface.height_scale)?;
        Ok(())
    }

    fn validate_emitter(&self, i: usize, emitter: &EmitterSpec) -> Result<(), FluidError> {
        let (cx, cy) = (emitter.center[0], emitter.center[1]);
        finite("emitter center", cx)?;
        finite("emitter center", cy)?;
        if cx < 0.0 || cx > self.width as f32 || cy < 0.0 || cy > self.height as f32 {
            return Err(bad(
                "emitter center",
                format!("emitter {i} centre ({cx}, {cy}) outside the grid"),
            ));
        }
        let radius = finite("emitter radius", emitter.radius)?;
        if radius <= 0.0 || radius > GRID_DIM_MAX as f32 {
            return Err(bad(
                "emitter radius",
                format!("emitter {i} radius {radius} outside (0, {GRID_DIM_MAX}]"),
            ));
        }
        let speed = (emitter.velocity[0] * emitter.velocity[0]
            + emitter.velocity[1] * emitter.velocity[1])
            .sqrt();
        finite("emitter velocity", speed)?;
        if speed > SPEED_MAX {
            return Err(FluidError::OverBudget {
                what: "emitter exit speed (cells/s)",
                requested: speed as u64,
                budget: SPEED_MAX as u64,
            });
        }
        let dye_rate = finite("emitter dye_rate", emitter.dye_rate)?;
        if !(0.0..=DYE_RATE_MAX).contains(&dye_rate) {
            return Err(FluidError::OverBudget {
                what: "emitter dye rate",
                requested: dye_rate as u64,
                budget: DYE_RATE_MAX as u64,
            });
        }
        if emitter.rate_keys.len() > RATE_KEYS_MAX {
            return Err(FluidError::OverBudget {
                what: "emitter rate keys",
                requested: emitter.rate_keys.len() as u64,
                budget: RATE_KEYS_MAX as u64,
            });
        }
        let mut prev_t = f32::NEG_INFINITY;
        for (k, key) in emitter.rate_keys.iter().enumerate() {
            let (t, m) = (
                finite("rate key time", key[0])?,
                finite("rate key value", key[1])?,
            );
            if t < 0.0 {
                return Err(bad(
                    "rate key time",
                    format!("emitter {i} key {k} time {t} is negative"),
                ));
            }
            if t < prev_t {
                return Err(bad(
                    "rate key time",
                    format!("emitter {i} keys not sorted by time at key {k}"),
                ));
            }
            if !(0.0..=4.0).contains(&m) {
                return Err(bad(
                    "rate key value",
                    format!("emitter {i} key {k} multiplier {m} outside 0..=4"),
                ));
            }
            prev_t = t;
        }
        Ok(())
    }

    /// The trial scene of record for lane V4: an emitter
    /// jet filling the container around one solid
    /// set-piece disc. Authored data, like any other
    /// scene.
    pub fn trial() -> FluidSpec {
        FluidSpec {
            width: 96,
            height: 96,
            dt: 1.0 / 60.0,
            viscosity: 0.05,
            gravity: [0.0, -30.0],
            diffuse_iters: 20,
            project_iters: 120,
            emitters: vec![EmitterSpec {
                center: [18.0, 14.0],
                radius: 6.0,
                velocity: [30.0, 34.0],
                dye_rate: 9.0,
                rate_keys: vec![[0.0, 0.0], [0.5, 1.0], [4.0, 1.0], [4.5, 0.0]],
            }],
            obstacles: vec![[58.0, 42.0, 10.0]],
            surface: SurfaceSpec::default(),
        }
    }
}

/// Counted facts about a sim state, computed
/// mechanically from the fields — the conservation
/// census the gates read, never an eyeballed claim.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FluidCensus {
    /// Sum of dye over all cells (the volume proxy).
    pub dye_mass: f32,
    /// Largest dye value in any cell.
    pub dye_max: f32,
    /// Sum of 0.5 * |v|² over all velocity faces.
    pub kinetic_energy: f32,
    /// Largest absolute divergence over fluid cells,
    /// after projection (1 / second).
    pub max_divergence: f32,
}

/// The deterministic MAC-grid fluid simulation.
///
/// Layout: `u` holds x-velocities on vertical faces,
/// `(width + 1) * height` entries, face (i, y) at
/// position (i, y + 0.5); `v` holds y-velocities on
/// horizontal faces, `width * (height + 1)` entries,
/// face (x, j) at (x + 0.5, j); `dye`, `pressure` and
/// `divergence` live at cell centres, `width * height`.
/// A face is *blocked* — held at zero — when it lies on
/// the container wall or touches a solid cell.
#[derive(Debug, Clone)]
pub struct FluidSim {
    spec: FluidSpec,
    /// Steps taken so far. Frame N = state after N
    /// steps.
    pub step_index: u64,
    u: Vec<f32>,
    v: Vec<f32>,
    dye: Vec<f32>,
    u_next: Vec<f32>,
    v_next: Vec<f32>,
    dye_next: Vec<f32>,
    u_src: Vec<f32>,
    v_src: Vec<f32>,
    pressure: Vec<f32>,
    pressure_next: Vec<f32>,
    divergence: Vec<f32>,
    solid: Vec<bool>,
    u_blocked: Vec<bool>,
    v_blocked: Vec<bool>,
}

impl FluidSim {
    /// Build a sim at rest (all fields zero) from a
    /// spec. The spec is validated whole first.
    pub fn new(spec: FluidSpec) -> Result<FluidSim, FluidError> {
        spec.validate()?;
        let (w, h) = (spec.width as usize, spec.height as usize);
        let cells = w * h;
        let mut solid = vec![false; cells];
        for y in 0..h {
            for x in 0..w {
                let border = x == 0 || y == 0 || x == w - 1 || y == h - 1;
                let in_obstacle = spec.obstacles.iter().any(|o| {
                    let dx = x as f32 + 0.5 - o[0];
                    let dy = y as f32 + 0.5 - o[1];
                    dx * dx + dy * dy <= o[2] * o[2]
                });
                solid[y * w + x] = border || in_obstacle;
            }
        }
        let cell_solid = |x: i32, y: i32| -> bool {
            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                true
            } else {
                solid[y as usize * w + x as usize]
            }
        };
        let mut u_blocked = vec![false; (w + 1) * h];
        for y in 0..h {
            for i in 0..=w {
                u_blocked[y * (w + 1) + i] =
                    cell_solid(i as i32 - 1, y as i32) || cell_solid(i as i32, y as i32);
            }
        }
        let mut v_blocked = vec![false; w * (h + 1)];
        for j in 0..=h {
            for x in 0..w {
                v_blocked[j * w + x] =
                    cell_solid(x as i32, j as i32 - 1) || cell_solid(x as i32, j as i32);
            }
        }
        Ok(FluidSim {
            spec,
            step_index: 0,
            u: vec![0.0; (w + 1) * h],
            v: vec![0.0; w * (h + 1)],
            dye: vec![0.0; cells],
            u_next: vec![0.0; (w + 1) * h],
            v_next: vec![0.0; w * (h + 1)],
            dye_next: vec![0.0; cells],
            u_src: vec![0.0; (w + 1) * h],
            v_src: vec![0.0; w * (h + 1)],
            pressure: vec![0.0; cells],
            pressure_next: vec![0.0; cells],
            divergence: vec![0.0; cells],
            solid,
            u_blocked,
            v_blocked,
        })
    }

    /// The spec this sim runs.
    pub fn spec(&self) -> &FluidSpec {
        &self.spec
    }

    /// X-velocity faces, `(width + 1) * height`.
    pub fn u(&self) -> &[f32] {
        &self.u
    }

    /// Y-velocity faces, `width * (height + 1)`.
    pub fn v(&self) -> &[f32] {
        &self.v
    }

    /// Dye (density tracer) at cell centres.
    pub fn dye(&self) -> &[f32] {
        &self.dye
    }

    /// Solid mask for cells, row-major.
    pub fn solid(&self) -> &[bool] {
        &self.solid
    }

    /// Blocked mask for x-velocity faces.
    pub fn u_blocked(&self) -> &[bool] {
        &self.u_blocked
    }

    /// Blocked mask for y-velocity faces.
    pub fn v_blocked(&self) -> &[bool] {
        &self.v_blocked
    }

    /// SHA-256 of the full state at the current step.
    pub fn state_hash(&self) -> String {
        hash_fields(self.step_index, &self.u, &self.v, &self.dye)
    }

    /// Advance one fixed step. Stage order: inject,
    /// gravity, advect (velocity then dye), diffuse,
    /// project, boundary enforcement. Mirrors the GPU
    /// compute stages one-for-one.
    pub fn step(&mut self) {
        let dt = self.spec.dt;
        let t = self.step_index as f32 * dt;
        self.inject(t);
        self.apply_gravity();
        self.advect_velocity();
        self.advect_dye();
        self.diffuse_velocity();
        self.project();
        self.enforce_boundaries();
        self.step_index += 1;
    }

    /// Advance `steps` fixed steps.
    pub fn run(&mut self, steps: u64) {
        for _ in 0..steps {
            self.step();
        }
    }

    /// The counted facts about the current state.
    pub fn census(&self) -> FluidCensus {
        census_of(&self.spec, &self.solid, &self.u, &self.v, &self.dye)
    }

    fn inject(&mut self, t: f32) {
        let dt = self.spec.dt;
        let (w, h) = (self.spec.width as usize, self.spec.height as usize);
        for emitter in &self.spec.emitters {
            let rate = emitter.rate_at(t);
            if rate == 0.0 {
                continue;
            }
            let r = emitter.radius;
            // X-faces whose position falls in the disc.
            for y in 0..h {
                for i in 0..=w {
                    let fi = y * (w + 1) + i;
                    if self.u_blocked[fi] {
                        continue;
                    }
                    let dx = i as f32 - emitter.center[0];
                    let dy = y as f32 + 0.5 - emitter.center[1];
                    let dist = (dx * dx + dy * dy).sqrt();
                    if dist > r {
                        continue;
                    }
                    let falloff = 1.0 - dist / r;
                    self.u[fi] = (self.u[fi] + emitter.velocity[0] * rate * falloff * dt)
                        .clamp(-SPEED_MAX, SPEED_MAX);
                }
            }
            // Y-faces.
            for j in 0..=h {
                for x in 0..w {
                    let fi = j * w + x;
                    if self.v_blocked[fi] {
                        continue;
                    }
                    let dx = x as f32 + 0.5 - emitter.center[0];
                    let dy = j as f32 - emitter.center[1];
                    let dist = (dx * dx + dy * dy).sqrt();
                    if dist > r {
                        continue;
                    }
                    let falloff = 1.0 - dist / r;
                    self.v[fi] = (self.v[fi] + emitter.velocity[1] * rate * falloff * dt)
                        .clamp(-SPEED_MAX, SPEED_MAX);
                }
            }
            // Dye at cell centres.
            let x0 = ((emitter.center[0] - r).floor() as i32).max(0);
            let x1 = ((emitter.center[0] + r).ceil() as i32).min(w as i32 - 1);
            let y0 = ((emitter.center[1] - r).floor() as i32).max(0);
            let y1 = ((emitter.center[1] + r).ceil() as i32).min(h as i32 - 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let i = y as usize * w + x as usize;
                    if self.solid[i] {
                        continue;
                    }
                    let dx = x as f32 + 0.5 - emitter.center[0];
                    let dy = y as f32 + 0.5 - emitter.center[1];
                    let dist = (dx * dx + dy * dy).sqrt();
                    if dist > r {
                        continue;
                    }
                    let falloff = 1.0 - dist / r;
                    self.dye[i] =
                        (self.dye[i] + emitter.dye_rate * rate * falloff * dt).min(DYE_MAX);
                }
            }
        }
    }

    fn apply_gravity(&mut self) {
        let dt = self.spec.dt;
        let (gx, gy) = (self.spec.gravity[0], self.spec.gravity[1]);
        if gx == 0.0 && gy == 0.0 {
            return;
        }
        for i in 0..self.u.len() {
            if !self.u_blocked[i] {
                self.u[i] += gx * dt;
            }
        }
        for i in 0..self.v.len() {
            if !self.v_blocked[i] {
                self.v[i] += gy * dt;
            }
        }
    }

    /// Bilinear sample of a staggered or centred field.
    /// `origin` is the world position of index (0, 0) of
    /// the field; samples clamp to the field's extent.
    fn sample(field: &[f32], fw: usize, fh: usize, origin: [f32; 2], px: f32, py: f32) -> f32 {
        let cx = (px - origin[0]).clamp(0.0, (fw - 1) as f32);
        let cy = (py - origin[1]).clamp(0.0, (fh - 1) as f32);
        let x0 = cx.floor() as usize;
        let y0 = cy.floor() as usize;
        let x1 = (x0 + 1).min(fw - 1);
        let y1 = (y0 + 1).min(fh - 1);
        let tx = cx - x0 as f32;
        let ty = cy - y0 as f32;
        let a = field[y0 * fw + x0];
        let b = field[y0 * fw + x1];
        let c = field[y1 * fw + x0];
        let d = field[y1 * fw + x1];
        (a * (1.0 - tx) + b * tx) * (1.0 - ty) + (c * (1.0 - tx) + d * tx) * ty
    }

    /// Interpolated velocity at a world point.
    fn velocity_at(&self, px: f32, py: f32) -> [f32; 2] {
        let (w, h) = (self.spec.width as usize, self.spec.height as usize);
        [
            Self::sample(&self.u, w + 1, h, [0.0, 0.5], px, py),
            Self::sample(&self.v, w, h + 1, [0.5, 0.0], px, py),
        ]
    }

    fn advect_velocity(&mut self) {
        let (w, h) = (self.spec.width as usize, self.spec.height as usize);
        let dt = self.spec.dt;
        for y in 0..h {
            for i in 0..=w {
                let fi = y * (w + 1) + i;
                if self.u_blocked[fi] {
                    self.u_next[fi] = 0.0;
                    continue;
                }
                let (px, py) = (i as f32, y as f32 + 0.5);
                let vel = self.velocity_at(px, py);
                self.u_next[fi] = Self::sample(
                    &self.u,
                    w + 1,
                    h,
                    [0.0, 0.5],
                    px - vel[0] * dt,
                    py - vel[1] * dt,
                );
            }
        }
        for j in 0..=h {
            for x in 0..w {
                let fi = j * w + x;
                if self.v_blocked[fi] {
                    self.v_next[fi] = 0.0;
                    continue;
                }
                let (px, py) = (x as f32 + 0.5, j as f32);
                let vel = self.velocity_at(px, py);
                self.v_next[fi] = Self::sample(
                    &self.v,
                    w,
                    h + 1,
                    [0.5, 0.0],
                    px - vel[0] * dt,
                    py - vel[1] * dt,
                );
            }
        }
        std::mem::swap(&mut self.u, &mut self.u_next);
        std::mem::swap(&mut self.v, &mut self.v_next);
    }

    fn advect_dye(&mut self) {
        let (w, h) = (self.spec.width as usize, self.spec.height as usize);
        let dt = self.spec.dt;
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if self.solid[i] {
                    self.dye_next[i] = 0.0;
                    continue;
                }
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let vel = self.velocity_at(px, py);
                self.dye_next[i] = Self::sample(
                    &self.dye,
                    w,
                    h,
                    [0.5, 0.5],
                    px - vel[0] * dt,
                    py - vel[1] * dt,
                );
            }
        }
        std::mem::swap(&mut self.dye, &mut self.dye_next);
    }

    fn diffuse_velocity(&mut self) {
        let iters = self.spec.diffuse_iters;
        let viscosity = self.spec.viscosity;
        if iters == 0 || viscosity == 0.0 {
            return;
        }
        let a = viscosity * self.spec.dt;
        self.u_src.copy_from_slice(&self.u);
        self.v_src.copy_from_slice(&self.v);
        for _ in 0..iters {
            Self::jacobi_faces(
                &self.u_src,
                &self.u,
                &mut self.u_next,
                &self.u_blocked,
                self.spec.width as usize + 1,
                self.spec.height as usize,
                a,
            );
            Self::jacobi_faces(
                &self.v_src,
                &self.v,
                &mut self.v_next,
                &self.v_blocked,
                self.spec.width as usize,
                self.spec.height as usize + 1,
                a,
            );
            std::mem::swap(&mut self.u, &mut self.u_next);
            std::mem::swap(&mut self.v, &mut self.v_next);
        }
    }

    /// One Jacobi sweep over a face field: `out` =
    /// (`src` + a * sum of `cur` neighbours) / (1 + 4a),
    /// with a blocked neighbour resolving to the centre
    /// value and blocked centres held at zero.
    fn jacobi_faces(
        src: &[f32],
        cur: &[f32],
        out: &mut [f32],
        blocked: &[bool],
        fw: usize,
        fh: usize,
        a: f32,
    ) {
        for y in 0..fh {
            for x in 0..fw {
                let i = y * fw + x;
                if blocked[i] {
                    out[i] = 0.0;
                    continue;
                }
                let pick = |nx: usize, ny: usize| {
                    let ni = ny * fw + nx;
                    if blocked[ni] { cur[i] } else { cur[ni] }
                };
                let l = pick(x.saturating_sub(1), y);
                let r = pick((x + 1).min(fw - 1), y);
                let b = pick(x, y.saturating_sub(1));
                let t = pick(x, (y + 1).min(fh - 1));
                out[i] = (src[i] + a * (l + r + b + t)) / (1.0 + 4.0 * a);
            }
        }
    }

    fn project(&mut self) {
        let iters = self.spec.project_iters;
        if iters == 0 {
            return;
        }
        let (w, h) = (self.spec.width as usize, self.spec.height as usize);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if self.solid[i] {
                    self.divergence[i] = 0.0;
                    self.pressure[i] = 0.0;
                    continue;
                }
                self.divergence[i] = (self.u[y * (w + 1) + x + 1] - self.u[y * (w + 1) + x])
                    + (self.v[(y + 1) * w + x] - self.v[y * w + x]);
                // Hydrostatic seed: the exact pressure
                // whose face differences equal the gravity
                // added this step, so the Jacobi solve
                // starts from the exact bulk solution and
                // only has to fix the boundary layer and
                // the flow-induced divergence. (Without
                // the seed, Jacobi's slow smooth-mode
                // damping leaves a residual creep:
                // measured KE ~1024 after 300 gravity
                // steps from rest on a 32-grid.)
                self.pressure[i] = (self.spec.gravity[0] * (x as f32 + 0.5)
                    + self.spec.gravity[1] * (y as f32 + 0.5))
                    * self.spec.dt;
            }
        }
        self.pressure_next.copy_from_slice(&self.pressure);
        for _ in 0..iters {
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    if self.solid[i] {
                        self.pressure_next[i] = 0.0;
                        continue;
                    }
                    let (l, r, b, t) = self.cell_neighbours(i, x, y);
                    self.pressure_next[i] =
                        (self.pressure[l] + self.pressure[r] + self.pressure[b] + self.pressure[t]
                            - self.divergence[i])
                            / 4.0;
                }
            }
            std::mem::swap(&mut self.pressure, &mut self.pressure_next);
        }
        for y in 0..h {
            for i in 1..w {
                let fi = y * (w + 1) + i;
                if self.u_blocked[fi] {
                    continue;
                }
                self.u[fi] -= self.pressure[y * w + i] - self.pressure[y * w + i - 1];
            }
        }
        for j in 1..h {
            for x in 0..w {
                let fi = j * w + x;
                if self.v_blocked[fi] {
                    continue;
                }
                self.v[fi] -= self.pressure[j * w + x] - self.pressure[(j - 1) * w + x];
            }
        }
    }

    /// Cell-neighbour indices with the solid rule: a
    /// solid neighbour resolves to the centre index
    /// itself (zero normal pressure gradient).
    fn cell_neighbours(&self, i: usize, x: usize, y: usize) -> (usize, usize, usize, usize) {
        let (w, h) = (self.spec.width as usize, self.spec.height as usize);
        let pick = |nx: usize, ny: usize| {
            let ni = ny * w + nx;
            if self.solid[ni] { i } else { ni }
        };
        (
            pick(x.saturating_sub(1), y),
            pick((x + 1).min(w - 1), y),
            pick(x, y.saturating_sub(1)),
            pick(x, (y + 1).min(h - 1)),
        )
    }

    fn enforce_boundaries(&mut self) {
        for i in 0..self.u.len() {
            if self.u_blocked[i] {
                self.u[i] = 0.0;
            }
        }
        for i in 0..self.v.len() {
            if self.v_blocked[i] {
                self.v[i] = 0.0;
            }
        }
        for i in 0..self.dye.len() {
            if self.solid[i] {
                self.dye[i] = 0.0;
            }
        }
    }
}

/// The census over raw fields — the one definition,
/// shared by [`FluidSim::census`] and the GPU driver
/// (which feeds it GPU readback). Divergence is the
/// exact MAC face difference, as in the sim.
pub fn census_of(
    spec: &FluidSpec,
    solid: &[bool],
    u: &[f32],
    v: &[f32],
    dye: &[f32],
) -> FluidCensus {
    let (w, h) = (spec.width as usize, spec.height as usize);
    let mut dye_mass = 0.0f32;
    let mut dye_max = 0.0f32;
    for value in dye {
        dye_mass += value;
        dye_max = dye_max.max(*value);
    }
    let mut kinetic_energy = 0.0f32;
    for value in u {
        kinetic_energy += 0.5 * value * value;
    }
    for value in v {
        kinetic_energy += 0.5 * value * value;
    }
    let mut max_divergence = 0.0f32;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if solid[i] {
                continue;
            }
            let div =
                (u[y * (w + 1) + x + 1] - u[y * (w + 1) + x]) + (v[(y + 1) * w + x] - v[y * w + x]);
            max_divergence = max_divergence.max(div.abs());
        }
    }
    FluidCensus {
        dye_mass,
        dye_max,
        kinetic_energy,
        max_divergence,
    }
}

/// The one state-hash definition, shared by the CPU
/// reference and the GPU driver: SHA-256 over the step
/// index (LE u64), then for each field in (u, v, dye)
/// order its length (LE u64) and its little-endian f32
/// bytes.
pub fn hash_fields(step_index: u64, u: &[f32], v: &[f32], dye: &[f32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(step_index.to_le_bytes());
    for field in [u, v, dye] {
        hasher.update((field.len() as u64).to_le_bytes());
        for value in field {
            hasher.update(value.to_le_bytes());
        }
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small_spec() -> FluidSpec {
        FluidSpec {
            width: 32,
            height: 32,
            dt: 1.0 / 60.0,
            viscosity: 0.05,
            gravity: [0.0, -30.0],
            diffuse_iters: 10,
            project_iters: 120,
            emitters: vec![EmitterSpec {
                center: [10.0, 8.0],
                radius: 4.0,
                velocity: [20.0, 25.0],
                dye_rate: 8.0,
                rate_keys: vec![[0.0, 1.0], [1.0, 1.0], [1.5, 0.0]],
            }],
            obstacles: vec![[20.0, 16.0, 5.0]],
            surface: SurfaceSpec::default(),
        }
    }

    #[test]
    fn spec_round_trips_through_json() {
        let spec = FluidSpec::trial();
        spec.validate().expect("trial spec validates");
        let json = serde_json::to_string(&spec).expect("serialize");
        let back: FluidSpec = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(spec, back);
    }

    #[test]
    fn over_budget_emitter_is_refused() {
        // One disc covering most of a small grid:
        // footprint budget is half the cells.
        let mut spec = small_spec();
        spec.emitters[0].radius = 14.0;
        spec.emitters[0].center = [16.0, 16.0];
        match spec.validate() {
            Err(FluidError::OverBudget { what, .. }) => {
                assert_eq!(what, "emitter footprint cells");
            }
            other => panic!("expected OverBudget refusal, got {other:?}"),
        }
    }

    #[test]
    fn over_cap_grid_is_refused() {
        let mut spec = small_spec();
        spec.width = GRID_DIM_MAX + 1;
        assert!(matches!(
            spec.validate(),
            Err(FluidError::BadValue { field: "width", .. })
        ));
    }

    #[test]
    fn nan_is_refused() {
        let mut spec = small_spec();
        spec.dt = f32::NAN;
        assert!(matches!(
            spec.validate(),
            Err(FluidError::BadValue { field: "dt", .. })
        ));
    }

    #[test]
    fn emitter_off_control_state_never_changes() {
        let mut spec = small_spec();
        spec.emitters.clear();
        spec.gravity = [0.0, 0.0];
        let mut sim = FluidSim::new(spec).expect("sim");
        sim.run(120);
        assert!(
            sim.u().iter().all(|&x| x == 0.0) && sim.v().iter().all(|&x| x == 0.0),
            "rest state must be a fixed point: all faces stay zero"
        );
        assert_eq!(sim.census().dye_mass, 0.0);
        assert_eq!(sim.census().kinetic_energy, 0.0);
    }

    #[test]
    fn gravity_is_balanced_in_a_closed_box() {
        // The MAC property: uniform gravity in a closed
        // container is a pure gradient field; projection
        // removes it. From rest, 300 steps of gravity at
        // full trial strength must leave the box at rest
        // (the collocated pair this replaced grew KE from
        // 0 to ~122,000 here).
        let mut spec = small_spec();
        spec.emitters.clear();
        spec.viscosity = 0.0;
        spec.diffuse_iters = 0;
        let mut sim = FluidSim::new(spec).expect("sim");
        sim.run(300);
        let ke = sim.census().kinetic_energy;
        assert!(
            ke < 1.0,
            "kinetic energy {ke} after 300 gravity steps from rest exceeds the stated 1.0 bound"
        );
    }

    #[test]
    fn frame_n_reproduction_cpu() {
        let mut a = FluidSim::new(small_spec()).expect("sim a");
        let mut b = FluidSim::new(small_spec()).expect("sim b");
        a.run(90);
        b.run(90);
        assert_eq!(a.state_hash(), b.state_hash());
        assert!(a.census().dye_mass > 0.0, "emitter must have injected dye");
    }

    #[test]
    fn dye_mass_conserved_after_emitter_stops() {
        // Rate keys stop injection at t = 1.5 s (step
        // 90). From there the only dye change is
        // semi-Lagrangian resampling loss; over the next
        // 120 steps the mass must stay within the stated
        // 10% band.
        let mut sim = FluidSim::new(small_spec()).expect("sim");
        sim.run(90);
        let mass_at_stop = sim.census().dye_mass;
        assert!(mass_at_stop > 0.0);
        sim.run(120);
        let mass_later = sim.census().dye_mass;
        let drift = (mass_later - mass_at_stop).abs() / mass_at_stop;
        assert!(
            drift < 0.10,
            "dye mass drift {drift} exceeds the stated 0.10 band ({mass_at_stop} -> {mass_later})"
        );
    }

    #[test]
    fn projection_bounds_divergence() {
        let mut sim = FluidSim::new(small_spec()).expect("sim");
        sim.run(90);
        let census = sim.census();
        assert!(
            census.max_divergence < 1.0,
            "max divergence {} not below the stated 1.0 bound",
            census.max_divergence
        );
        assert!(census.dye_max <= DYE_MAX);
    }

    #[test]
    fn rate_curve_interpolates_and_clamps() {
        let emitter = EmitterSpec {
            center: [1.0, 1.0],
            radius: 1.0,
            velocity: [0.0, 0.0],
            dye_rate: 0.0,
            rate_keys: vec![[0.0, 0.0], [2.0, 1.0], [4.0, 0.5]],
        };
        assert_eq!(emitter.rate_at(-1.0), 0.0);
        assert_eq!(emitter.rate_at(0.0), 0.0);
        assert_eq!(emitter.rate_at(1.0), 0.5);
        assert_eq!(emitter.rate_at(3.0), 0.75);
        assert_eq!(emitter.rate_at(99.0), 0.5);
    }
}
