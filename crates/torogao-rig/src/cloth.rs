//! Grid cloth: a verlet particle grid with structural distance
//! constraints, pin sets, and sphere/capsule collider response
//! (gap B9, the corpus-proven MagicaCloth subset).
//!
//! The chain solver in [`crate::softbody`] simulates spring-bone
//! *chains*; it has no cloth *mesh*. This module is the mesh leg:
//! a rectangular grid of particles stepped with the same
//! discipline as the chain solver — the softbody
//! [`FIXED_STEP`](crate::softbody::FIXED_STEP), declaration order
//! as the iteration order everywhere (particles row-major,
//! constraints in construction order, colliders in declaration
//! order), and all state evolution a pure function of the step
//! count and the collider set, so the same script run twice
//! produces bit-identical positions (gated by [`ClothSim::state_hash`]).
//!
//! Per step: verlet integration under gravity (damped), then
//! `iterations` relaxation passes; each pass satisfies the
//! structural constraints (right and down neighbours), pushes
//! every unpinned particle out of every collider, and re-seats
//! the pins exactly. A pinned particle never moves: its position
//! is its authored grid position at every step boundary.
//!
//! Named residuals (full MagicaCloth parity is a programme of
//! its own, not this build): self-collision, wind fields,
//! surface-based push, shear/bend constraint families, and
//! friction. Colliders are world-space values supplied by the
//! caller per step set; binding them to posed skeleton nodes
//! (the chain solver's collider route) is the caller's transform
//! work, not this solver's.

use sha2::{Digest, Sha256};

use crate::error::RigError;
use crate::math::Vec3;
use crate::softbody::FIXED_STEP;

/// Grid column cap (particles per row).
pub const CLOTH_COLS_MAX: usize = 128;
/// Grid row cap.
pub const CLOTH_ROWS_MAX: usize = 128;
/// Collider count cap.
pub const CLOTH_COLLIDERS_MAX: usize = 512;
/// Relaxation-pass cap per step.
pub const CLOTH_ITERATIONS_MAX: u32 = 32;
/// Collider push-out sweep cap per relaxation pass (see
/// `ClothSim::push_out_colliders`).
pub const CLOTH_COLLIDER_SWEEPS_MAX: u32 = 8;

/// One cloth collider, in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClothCollider {
    /// Sphere: centre + radius, metres.
    Sphere {
        /// World-space centre.
        center: Vec3,
        /// Radius, metres.
        radius: f32,
    },
    /// Capsule: segment `a`–`b` + radius, metres.
    Capsule {
        /// Segment start, world space.
        a: Vec3,
        /// Segment end, world space.
        b: Vec3,
        /// Radius, metres.
        radius: f32,
    },
}

/// The frozen cloth specification: grid geometry plus the
/// solver parameters. Grid particle (col, row) starts at
/// `origin + right * (col * spacing) + down * (row * spacing)`;
/// `right` and `down` must be unit length.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClothSpec {
    /// Columns (particles per row), 2..=CLOTH_COLS_MAX.
    pub cols: usize,
    /// Rows, 2..=CLOTH_ROWS_MAX.
    pub rows: usize,
    /// Neighbour spacing, metres (> 0).
    pub spacing: f32,
    /// World position of particle (0, 0).
    pub origin: Vec3,
    /// Unit direction of increasing col.
    pub right: Vec3,
    /// Unit direction of increasing row.
    pub down: Vec3,
    /// Gravity acceleration, m/s² (applied as authored).
    pub gravity: Vec3,
    /// Velocity damping in [0, 1): fraction of the verlet
    /// displacement shed per step.
    pub damping: f32,
    /// Relaxation passes per step, 1..=CLOTH_ITERATIONS_MAX.
    pub iterations: u32,
    /// Particle radius, metres (>= 0): colliders are expanded
    /// by this much, as the chain solver expands by hit radius.
    pub particle_radius: f32,
}

impl ClothSpec {
    /// The authored world position of grid particle (col, row).
    pub fn grid_position(&self, col: usize, row: usize) -> Vec3 {
        self.origin
            + self.right * (col as f32 * self.spacing)
            + self.down * (row as f32 * self.spacing)
    }

    fn validate(&self) -> Result<(), RigError> {
        let bad = |msg: &str| RigError::new("TRG-CLOTH-001", msg.to_string());
        if self.cols < 2 || self.cols > CLOTH_COLS_MAX {
            return Err(bad("cloth cols outside 2..=128"));
        }
        if self.rows < 2 || self.rows > CLOTH_ROWS_MAX {
            return Err(bad("cloth rows outside 2..=128"));
        }
        if !self.spacing.is_finite() || self.spacing <= 0.0 {
            return Err(bad("cloth spacing must be finite and > 0"));
        }
        if (self.right.length() - 1.0).abs() > 1e-4 || (self.down.length() - 1.0).abs() > 1e-4 {
            return Err(bad("cloth right/down must be unit length"));
        }
        if !self.gravity.x.is_finite() || !self.gravity.y.is_finite() || !self.gravity.z.is_finite()
        {
            return Err(bad("cloth gravity must be finite"));
        }
        if !self.damping.is_finite() || !(0.0..1.0).contains(&self.damping) {
            return Err(bad("cloth damping outside [0, 1)"));
        }
        if self.iterations < 1 || self.iterations > CLOTH_ITERATIONS_MAX {
            return Err(bad("cloth iterations outside 1..=32"));
        }
        if !self.particle_radius.is_finite() || self.particle_radius < 0.0 {
            return Err(bad("cloth particle_radius must be finite and >= 0"));
        }
        Ok(())
    }
}

/// The cloth simulation: spec + per-particle verlet state.
#[derive(Debug)]
pub struct ClothSim {
    spec: ClothSpec,
    curr: Vec<Vec3>,
    prev: Vec<Vec3>,
    pinned: Vec<bool>,
    /// Structural constraints as (a, b, rest) in construction
    /// order: row-major particles, right neighbour before down.
    constraints: Vec<(usize, usize, f32)>,
    colliders: Vec<ClothCollider>,
    tick: u64,
}

impl ClothSim {
    /// Build a simulation from a spec and a pin set of
    /// (col, row) pairs. Pins outside the grid refuse as
    /// TRG-CLOTH-002; an invalid spec refuses as TRG-CLOTH-001.
    pub fn new(spec: ClothSpec, pins: &[(usize, usize)]) -> Result<ClothSim, RigError> {
        spec.validate()?;
        let n = spec.cols * spec.rows;
        let mut pinned = vec![false; n];
        for &(col, row) in pins {
            if col >= spec.cols || row >= spec.rows {
                return Err(RigError::new(
                    "TRG-CLOTH-002",
                    format!("pin ({col}, {row}) outside the cloth grid"),
                ));
            }
            pinned[row * spec.cols + col] = true;
        }
        let mut curr = Vec::with_capacity(n);
        for row in 0..spec.rows {
            for col in 0..spec.cols {
                curr.push(spec.grid_position(col, row));
            }
        }
        let prev = curr.clone();
        let mut constraints =
            Vec::with_capacity((spec.cols - 1) * spec.rows + spec.cols * (spec.rows - 1));
        for row in 0..spec.rows {
            for col in 0..spec.cols {
                let i = row * spec.cols + col;
                if col + 1 < spec.cols {
                    constraints.push((i, i + 1, spec.spacing));
                }
                if row + 1 < spec.rows {
                    constraints.push((i, i + spec.cols, spec.spacing));
                }
            }
        }
        Ok(ClothSim {
            spec,
            curr,
            prev,
            pinned,
            constraints,
            colliders: Vec::new(),
            tick: 0,
        })
    }

    /// The spec this simulation runs.
    pub fn spec(&self) -> &ClothSpec {
        &self.spec
    }

    /// Steps taken since construction.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Replace the collider set (declaration order is the
    /// push-out order). Over the cap refuses as TRG-CLOTH-003
    /// and leaves the previous set in place.
    pub fn set_colliders(&mut self, colliders: Vec<ClothCollider>) -> Result<(), RigError> {
        if colliders.len() > CLOTH_COLLIDERS_MAX {
            return Err(RigError::new(
                "TRG-CLOTH-003",
                format!(
                    "cloth collider count {} over cap {CLOTH_COLLIDERS_MAX}",
                    colliders.len()
                ),
            ));
        }
        for c in &colliders {
            let radius = match c {
                ClothCollider::Sphere { radius, .. } => *radius,
                ClothCollider::Capsule { radius, .. } => *radius,
            };
            if !radius.is_finite() || radius < 0.0 {
                return Err(RigError::new(
                    "TRG-CLOTH-003",
                    "cloth collider radius must be finite and >= 0".to_string(),
                ));
            }
        }
        self.colliders = colliders;
        Ok(())
    }

    /// The current collider set.
    pub fn colliders(&self) -> &[ClothCollider] {
        &self.colliders
    }

    /// Whether grid particle (col, row) is pinned.
    pub fn is_pinned(&self, col: usize, row: usize) -> bool {
        self.pinned[row * self.spec.cols + col]
    }

    /// All particle positions, row-major.
    pub fn positions(&self) -> &[Vec3] {
        &self.curr
    }

    /// One particle's position.
    pub fn position(&self, col: usize, row: usize) -> Vec3 {
        self.curr[row * self.spec.cols + col]
    }

    /// Advance one fixed step ([`FIXED_STEP`] seconds).
    pub fn step(&mut self) {
        self.tick += 1;
        let dt = FIXED_STEP;
        let keep = 1.0 - self.spec.damping;
        let accel = self.spec.gravity * (dt * dt);
        for i in 0..self.curr.len() {
            if self.pinned[i] {
                continue;
            }
            let curr = self.curr[i];
            let next = curr + (curr - self.prev[i]) * keep + accel;
            self.prev[i] = curr;
            self.curr[i] = next;
        }
        for _ in 0..self.spec.iterations {
            self.relax_constraints();
            self.push_out_colliders();
            self.seat_pins();
        }
    }

    /// Advance `steps` fixed steps.
    pub fn advance(&mut self, steps: u32) {
        for _ in 0..steps {
            self.step();
        }
    }

    fn relax_constraints(&mut self) {
        for &(a, b, rest) in &self.constraints {
            let pa = self.curr[a];
            let pb = self.curr[b];
            let delta = pb - pa;
            let dist = delta.length();
            if dist < 1e-9 {
                continue;
            }
            let diff = (dist - rest) / dist;
            let wa = if self.pinned[a] { 0.0 } else { 1.0 };
            let wb = if self.pinned[b] { 0.0 } else { 1.0 };
            let wsum = wa + wb;
            if wsum == 0.0 {
                continue;
            }
            self.curr[a] = pa + delta * (diff * (wa / wsum));
            self.curr[b] = pb - delta * (diff * (wb / wsum));
        }
    }

    fn push_out_colliders(&mut self) {
        // One sweep can push a particle out of a later collider
        // back into an earlier one (overlapping colliders are
        // the norm in a census population), so the sweep repeats
        // until it moves nothing, capped: fixed order and a
        // fixed cap keep the result a pure function of the step.
        for _sweep in 0..CLOTH_COLLIDER_SWEEPS_MAX {
            let mut moved = 0.0f32;
            for i in 0..self.curr.len() {
                if self.pinned[i] {
                    continue;
                }
                let before = self.curr[i];
                self.curr[i] = push_out_all(before, &self.colliders, self.spec.particle_radius);
                moved = moved.max((self.curr[i] - before).length());
            }
            if moved < 1e-6 {
                break;
            }
        }
    }

    fn seat_pins(&mut self) {
        for row in 0..self.spec.rows {
            for col in 0..self.spec.cols {
                let i = row * self.spec.cols + col;
                if self.pinned[i] {
                    let rest = self.spec.grid_position(col, row);
                    self.curr[i] = rest;
                    self.prev[i] = rest;
                }
            }
        }
    }

    /// SHA-256 over the tick and every particle position's bit
    /// pattern in row-major order: the twin-run determinism gate
    /// compares this, never floats.
    pub fn state_hash(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(self.tick.to_le_bytes());
        for p in &self.curr {
            h.update(p.x.to_bits().to_le_bytes());
            h.update(p.y.to_bits().to_le_bytes());
            h.update(p.z.to_bits().to_le_bytes());
        }
        h.finalize().into()
    }
}

/// Push one point out of every collider in declaration order
/// (sphere rule; a capsule resolves against its segment's
/// closest point).
fn push_out_all(point: Vec3, colliders: &[ClothCollider], particle_radius: f32) -> Vec3 {
    let mut p = point;
    for collider in colliders {
        p = match collider {
            ClothCollider::Sphere { center, radius } => {
                push_out_of_sphere(p, *center, radius + particle_radius)
            }
            ClothCollider::Capsule { a, b, radius } => {
                let ab = *b - *a;
                let len2 = ab.dot(ab);
                let t = if len2 < 1e-12 {
                    0.0
                } else {
                    ((p - *a).dot(ab) / len2).clamp(0.0, 1.0)
                };
                let center = *a + ab * t;
                push_out_of_sphere(p, center, radius + particle_radius)
            }
        };
    }
    p
}

/// Push a point out of a sphere of `radius` about `center`
/// (the chain solver's rule, softbody `push_out_of_sphere`):
/// a point at the centre exits along +Y deterministically.
fn push_out_of_sphere(point: Vec3, center: Vec3, radius: f32) -> Vec3 {
    let d = point - center;
    let dist = d.length();
    if dist >= radius {
        return point;
    }
    if dist < 1e-9 {
        return center + Vec3::new(0.0, radius, 0.0);
    }
    center + d.normalize() * radius
}
