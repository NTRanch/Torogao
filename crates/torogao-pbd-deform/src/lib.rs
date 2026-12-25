//! torogao-pbd-deform: the PBD deformation core (ZZZ
//! PBDDeform, census S10; programme item B3).
//!
//! ZZZ carries an engine-level PBD deformer that generates its
//! own ribbon/rectangle meshes, collides them against
//! sphere/capsule/box colliders, solves a named constraint set,
//! and hands solved particles off to bones. This crate is that
//! foundation: mesh generation with segment/radius/UV
//! parameters, a fixed-step deterministic solver (fixed
//! iteration count, constraints solved in declaration order —
//! the result is a pure function of the inputs), the six named
//! constraint classes, the three primitive colliders, the bone
//! handoff, and a freeze/bake whose bytes are identical across
//! twin runs.
//!
//! Deferred (programme item, Phase 7 ledger): the solver
//! integration order/stiffness model at production fidelity
//! and garment-class collision robustness.

#![forbid(unsafe_code)]

use std::fmt;

/// Hard bounds.
pub const PARTICLES_MAX: usize = 65_536;
/// Hard bound on generated segments per axis.
pub const SEGMENTS_MAX: u32 = 4_096;
/// Hard bound on constraints.
pub const CONSTRAINTS_MAX: usize = 1_000_000;
/// Hard bound on solver iterations per step.
pub const ITERATIONS_MAX: u32 = 256;
/// Hard bound on bake steps.
pub const BAKE_STEPS_MAX: u32 = 1_000_000;

/// Named refusals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PbdError {
    ZeroSegments,
    TooManySegments,
    BadRadius,
    BadSize,
    NonFinite,
    ParticleOutOfRange,
    TooManyParticles,
    TooManyConstraints,
    BadIterations,
    BadStep,
    BadAngleRange,
    NegativeStiffness,
    DegenerateTetra,
    BadBoneMapping,
    ZeroSteps,
}

impl fmt::Display for PbdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for PbdError {}

pub type PbdResult<T> = Result<T, PbdError>;

fn finite3(v: [f32; 3]) -> PbdResult<()> {
    if v.iter().all(|x| x.is_finite()) {
        Ok(())
    } else {
        Err(PbdError::NonFinite)
    }
}

// Small vec3 helpers (fixed operation order — determinism).
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// UV controls shared by both generated topologies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvControls {
    pub repeat: [f32; 2],
    pub offset: [f32; 2],
}

impl Default for UvControls {
    fn default() -> Self {
        Self {
            repeat: [1.0, 1.0],
            offset: [0.0, 0.0],
        }
    }
}

/// A generated mesh: positions, triangle indices, UVs.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub uvs: Vec<[f32; 2]>,
}

fn check_segments(n: u32) -> PbdResult<()> {
    if n == 0 {
        return Err(PbdError::ZeroSegments);
    }
    if n > SEGMENTS_MAX {
        return Err(PbdError::TooManySegments);
    }
    Ok(())
}

/// Ribbon topology: a strip of `segments` quads of the given
/// width, centred on the X axis, with an arc radius bending it
/// around the Y axis (`radius` infinite/0 = flat).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RibbonSpec {
    pub segments: u32,
    pub width: f32,
    pub length: f32,
    pub radius: f32,
    pub uv: UvControls,
}

pub fn generate_ribbon(spec: &RibbonSpec) -> PbdResult<Mesh> {
    check_segments(spec.segments)?;
    if !spec.width.is_finite() || spec.width <= 0.0 || !spec.length.is_finite() || spec.length <= 0.0 {
        return Err(PbdError::BadSize);
    }
    if !spec.radius.is_finite() || spec.radius < 0.0 {
        return Err(PbdError::BadRadius);
    }
    let n = spec.segments as usize;
    let mut positions = Vec::with_capacity((n + 1) * 2);
    let mut uvs = Vec::with_capacity((n + 1) * 2);
    let mut indices = Vec::with_capacity(n * 6);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let along = (t - 0.5) * spec.length;
        // Centreline point: flat, or on the arc of `radius`.
        let centre = if spec.radius > 0.0 {
            let ang = along / spec.radius;
            [
                ang.sin() * spec.radius,
                0.0,
                (1.0 - ang.cos()) * spec.radius,
            ]
        } else {
            [along, 0.0, 0.0]
        };
        let half = spec.width / 2.0;
        positions.push([centre[0], centre[1] - half, centre[2]]);
        positions.push([centre[0], centre[1] + half, centre[2]]);
        uvs.push([
            t * spec.uv.repeat[0] + spec.uv.offset[0],
            spec.uv.offset[1],
        ]);
        uvs.push([
            t * spec.uv.repeat[0] + spec.uv.offset[0],
            spec.uv.repeat[1] + spec.uv.offset[1],
        ]);
        if i < n {
            let a = (i * 2) as u32;
            indices.extend_from_slice(&[a, a + 1, a + 2, a + 1, a + 3, a + 2]);
        }
    }
    Ok(Mesh {
        positions,
        indices,
        uvs,
    })
}

/// Rectangle topology: a `cols`×`rows` grid in the XY plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectangleSpec {
    pub cols: u32,
    pub rows: u32,
    pub size: [f32; 2],
    pub uv: UvControls,
}

pub fn generate_rectangle(spec: &RectangleSpec) -> PbdResult<Mesh> {
    check_segments(spec.cols)?;
    check_segments(spec.rows)?;
    if spec.size.iter().any(|s| !s.is_finite() || *s <= 0.0) {
        return Err(PbdError::BadSize);
    }
    let (cols, rows) = (spec.cols as usize, spec.rows as usize);
    let mut positions = Vec::with_capacity((cols + 1) * (rows + 1));
    let mut uvs = Vec::with_capacity((cols + 1) * (rows + 1));
    let mut indices = Vec::with_capacity(cols * rows * 6);
    for r in 0..=rows {
        for c in 0..=cols {
            let u = c as f32 / cols as f32;
            let v = r as f32 / rows as f32;
            positions.push([(u - 0.5) * spec.size[0], (v - 0.5) * spec.size[1], 0.0]);
            uvs.push([
                u * spec.uv.repeat[0] + spec.uv.offset[0],
                v * spec.uv.repeat[1] + spec.uv.offset[1],
            ]);
        }
    }
    for r in 0..rows {
        for c in 0..cols {
            let a = (r * (cols + 1) + c) as u32;
            let b = a + 1;
            let d = a + (cols + 1) as u32;
            let e = d + 1;
            indices.extend_from_slice(&[a, d, b, b, d, e]);
        }
    }
    Ok(Mesh {
        positions,
        indices,
        uvs,
    })
}

/// The six named constraint classes (census S10).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Constraint {
    /// Keep two particles at a rest distance.
    Distance { a: u32, b: u32, rest: f32, stiffness: f32 },
    /// Pin a particle to a fixed target.
    Fix { particle: u32, target: [f32; 3] },
    /// Preserve a tetrahedron's signed volume.
    Volume { tet: [u32; 4], rest_volume: f32, stiffness: f32 },
    /// Clamp the angle at `b` (a-b-c) into [min, max] radians.
    AngleLimit { a: u32, b: u32, c: u32, min: f32, max: f32 },
    /// Drive the angle at `b` toward a target angle.
    AngleMotor { a: u32, b: u32, c: u32, target: f32, stiffness: f32 },
    /// Ball joint: keep two particles within a max distance.
    Joint { a: u32, b: u32, max_distance: f32 },
}

impl Constraint {
    fn particles(&self) -> Vec<u32> {
        match self {
            Constraint::Distance { a, b, .. } => vec![*a, *b],
            Constraint::Fix { particle, .. } => vec![*particle],
            Constraint::Volume { tet, .. } => tet.to_vec(),
            Constraint::AngleLimit { a, b, c, .. } | Constraint::AngleMotor { a, b, c, .. } => {
                vec![*a, *b, *c]
            }
            Constraint::Joint { a, b, .. } => vec![*a, *b],
        }
    }
    fn validate(&self) -> PbdResult<()> {
        let stiffness_ok = |s: f32| {
            if !(0.0..=1.0).contains(&s) {
                Err(PbdError::NegativeStiffness)
            } else {
                Ok(())
            }
        };
        match self {
            Constraint::Distance { rest, stiffness, .. } => {
                if !rest.is_finite() || *rest < 0.0 {
                    return Err(PbdError::BadSize);
                }
                stiffness_ok(*stiffness)
            }
            Constraint::Fix { target, .. } => finite3(*target),
            Constraint::Volume { rest_volume, stiffness, .. } => {
                if !rest_volume.is_finite() || *rest_volume == 0.0 {
                    return Err(PbdError::DegenerateTetra);
                }
                stiffness_ok(*stiffness)
            }
            Constraint::AngleLimit { min, max, .. } => {
                if !min.is_finite() || !max.is_finite() || *min < 0.0 || *max > std::f32::consts::PI || min > max {
                    return Err(PbdError::BadAngleRange);
                }
                Ok(())
            }
            Constraint::AngleMotor { target, stiffness, .. } => {
                if !target.is_finite() || !(0.0..=std::f32::consts::PI).contains(target) {
                    return Err(PbdError::BadAngleRange);
                }
                stiffness_ok(*stiffness)
            }
            Constraint::Joint { max_distance, .. } => {
                if !max_distance.is_finite() || *max_distance < 0.0 {
                    return Err(PbdError::BadSize);
                }
                Ok(())
            }
        }
    }
}

/// The three primitive collider classes (census S10).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Collider {
    Sphere { center: [f32; 3], radius: f32 },
    Capsule { a: [f32; 3], b: [f32; 3], radius: f32 },
    /// Axis-aligned box.
    Box { center: [f32; 3], half_extents: [f32; 3] },
}

impl Collider {
    fn validate(&self) -> PbdResult<()> {
        match self {
            Collider::Sphere { center, radius } => {
                finite3(*center)?;
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(PbdError::BadRadius);
                }
                Ok(())
            }
            Collider::Capsule { a, b, radius } => {
                finite3(*a)?;
                finite3(*b)?;
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(PbdError::BadRadius);
                }
                Ok(())
            }
            Collider::Box { center, half_extents } => {
                finite3(*center)?;
                finite3(*half_extents)?;
                if half_extents.iter().any(|h| *h <= 0.0) {
                    return Err(PbdError::BadSize);
                }
                Ok(())
            }
        }
    }
    /// Push a point out of the collider (no-op inside-free).
    fn resolve(&self, p: [f32; 3]) -> [f32; 3] {
        match self {
            Collider::Sphere { center, radius } => {
                let d = sub(p, *center);
                let l = len(d);
                if l < *radius {
                    if l > 1e-12 {
                        add(*center, scale(d, radius / l))
                    } else {
                        add(*center, [0.0, *radius, 0.0])
                    }
                } else {
                    p
                }
            }
            Collider::Capsule { a, b, radius } => {
                let ab = sub(*b, *a);
                let denom = dot(ab, ab);
                let t = if denom > 1e-12 {
                    (dot(sub(p, *a), ab) / denom).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let closest = add(*a, scale(ab, t));
                let d = sub(p, closest);
                let l = len(d);
                if l < *radius {
                    if l > 1e-12 {
                        add(closest, scale(d, radius / l))
                    } else {
                        add(closest, [0.0, *radius, 0.0])
                    }
                } else {
                    p
                }
            }
            Collider::Box { center, half_extents } => {
                let local = sub(p, *center);
                if local
                    .iter()
                    .zip(half_extents.iter())
                    .all(|(v, h)| v.abs() < *h)
                {
                    // Push out along the smallest penetration axis.
                    let mut axis = 0usize;
                    let mut best = f32::INFINITY;
                    for i in 0..3 {
                        let pen = half_extents[i] - local[i].abs();
                        if pen < best {
                            best = pen;
                            axis = i;
                        }
                    }
                    let mut out = p;
                    out[axis] = center[axis]
                        + if local[axis] < 0.0 {
                            -half_extents[axis]
                        } else {
                            half_extents[axis]
                        };
                    out
                } else {
                    p
                }
            }
        }
    }
}

/// The deterministic fixed-step PBD solver.
#[derive(Debug, Clone, PartialEq)]
pub struct Solver {
    pub positions: Vec<[f32; 3]>,
    prev: Vec<[f32; 3]>,
    inv_mass: Vec<f32>,
    pub constraints: Vec<Constraint>,
    pub colliders: Vec<Collider>,
    pub gravity: [f32; 3],
    pub iterations: u32,
}

impl Solver {
    pub fn new(
        positions: Vec<[f32; 3]>,
        inv_mass: Vec<f32>,
        constraints: Vec<Constraint>,
        colliders: Vec<Collider>,
        iterations: u32,
    ) -> PbdResult<Self> {
        if positions.len() > PARTICLES_MAX {
            return Err(PbdError::TooManyParticles);
        }
        if positions.len() != inv_mass.len() {
            return Err(PbdError::BadSize);
        }
        if constraints.len() > CONSTRAINTS_MAX {
            return Err(PbdError::TooManyConstraints);
        }
        if iterations == 0 || iterations > ITERATIONS_MAX {
            return Err(PbdError::BadIterations);
        }
        for p in &positions {
            finite3(*p)?;
        }
        for m in &inv_mass {
            if !m.is_finite() || *m < 0.0 {
                return Err(PbdError::NonFinite);
            }
        }
        for c in &constraints {
            c.validate()?;
            for p in c.particles() {
                if p as usize >= positions.len() {
                    return Err(PbdError::ParticleOutOfRange);
                }
            }
        }
        for c in &colliders {
            c.validate()?;
        }
        Ok(Self {
            prev: positions.clone(),
            positions,
            inv_mass,
            constraints,
            colliders,
            gravity: [0.0, -9.81, 0.0],
            iterations,
        })
    }

    /// Distance constraints from a mesh's triangle edges —
    /// the standard generated-mesh wiring.
    pub fn distance_constraints_from_mesh(mesh: &Mesh, stiffness: f32) -> Vec<Constraint> {
        let mut edges: Vec<(u32, u32)> = Vec::new();
        for tri in mesh.indices.chunks_exact(3) {
            for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                let (a, b) = if a < b { (a, b) } else { (b, a) };
                if !edges.contains(&(a, b)) {
                    edges.push((a, b));
                }
            }
        }
        edges.sort();
        edges
            .into_iter()
            .map(|(a, b)| Constraint::Distance {
                a,
                b,
                rest: len(sub(mesh.positions[a as usize], mesh.positions[b as usize])),
                stiffness,
            })
            .collect()
    }

    /// One fixed step of `dt`: predict, solve constraints in
    /// declaration order for the fixed iteration count, then
    /// resolve colliders. Pure function of state + dt.
    pub fn step(&mut self, dt: f32) -> PbdResult<()> {
        if !dt.is_finite() || dt <= 0.0 {
            return Err(PbdError::BadStep);
        }
        let n = self.positions.len();
        let mut vel = vec![[0.0f32; 3]; n];
        for i in 0..n {
            if self.inv_mass[i] > 0.0 {
                vel[i] = scale(sub(self.positions[i], self.prev[i]), 1.0 / dt);
                vel[i] = add(vel[i], scale(self.gravity, dt));
                self.prev[i] = self.positions[i];
                self.positions[i] = add(self.positions[i], scale(vel[i], dt));
            } else {
                self.prev[i] = self.positions[i];
            }
        }
        for _ in 0..self.iterations {
            for ci in 0..self.constraints.len() {
                self.solve_constraint(ci);
            }
            for i in 0..n {
                if self.inv_mass[i] > 0.0 {
                    for col in &self.colliders.clone() {
                        self.positions[i] = col.resolve(self.positions[i]);
                    }
                }
            }
        }
        Ok(())
    }

    fn move_particle(&mut self, i: usize, delta: [f32; 3]) {
        if self.inv_mass[i] > 0.0 {
            self.positions[i] = add(self.positions[i], delta);
        }
    }

    fn solve_constraint(&mut self, ci: usize) {
        match self.constraints[ci] {
            Constraint::Distance { a, b, rest, stiffness } => {
                let (a, b) = (a as usize, b as usize);
                let (wa, wb) = (self.inv_mass[a], self.inv_mass[b]);
                let wsum = wa + wb;
                if wsum <= 0.0 {
                    return;
                }
                let d = sub(self.positions[b], self.positions[a]);
                let l = len(d);
                if l <= 1e-12 {
                    return;
                }
                let diff = (l - rest) / l * stiffness;
                self.move_particle(a, scale(d, diff * (wa / wsum)));
                self.move_particle(b, scale(d, -diff * (wb / wsum)));
            }
            Constraint::Fix { particle, target } => {
                self.positions[particle as usize] = target;
            }
            Constraint::Volume { tet, rest_volume, stiffness } => {
                let [ia, ib, ic, id] = tet.map(|t| t as usize);
                let (a, b, c, d) = (
                    self.positions[ia],
                    self.positions[ib],
                    self.positions[ic],
                    self.positions[id],
                );
                let vol = dot(sub(b, a), cross(sub(c, a), sub(d, a))) / 6.0;
                let err = vol - rest_volume;
                if err.abs() <= 1e-12 {
                    return;
                }
                // Gradient of volume wrt d is cross(b-a, c-a)/6;
                // apply the correction along it to d only when
                // d is free (foundation scope: single-point
                // correction, named in the ledger residual).
                let g = scale(cross(sub(b, a), sub(c, a)), 1.0 / 6.0);
                let gl = len(g);
                if gl <= 1e-12 || self.inv_mass[id] <= 0.0 {
                    return;
                }
                let delta = scale(g, -err * stiffness / (gl * gl));
                self.move_particle(id, delta);
            }
            Constraint::AngleLimit { a, b, c, min, max } => {
                self.solve_angle(a, b, c, Some((min, max)), None, 1.0);
            }
            Constraint::AngleMotor { a, b, c, target, stiffness } => {
                self.solve_angle(a, b, c, None, Some(target), stiffness);
            }
            Constraint::Joint { a, b, max_distance } => {
                let (a, b) = (a as usize, b as usize);
                let (wa, wb) = (self.inv_mass[a], self.inv_mass[b]);
                let wsum = wa + wb;
                if wsum <= 0.0 {
                    return;
                }
                let d = sub(self.positions[b], self.positions[a]);
                let l = len(d);
                if l <= max_distance || l <= 1e-12 {
                    return;
                }
                let diff = (l - max_distance) / l;
                self.move_particle(a, scale(d, diff * (wa / wsum)));
                self.move_particle(b, scale(d, -diff * (wb / wsum)));
            }
        }
    }

    /// Shared angle solver: rotate `a` around the axis through
    /// `b` perpendicular to the a-b-c plane to bring the angle
    /// into range (limit) or toward the target (motor).
    fn solve_angle(
        &mut self,
        a: u32,
        b: u32,
        c: u32,
        limit: Option<(f32, f32)>,
        motor: Option<f32>,
        stiffness: f32,
    ) {
        let (ia, ib, ic) = (a as usize, b as usize, c as usize);
        if self.inv_mass[ia] <= 0.0 {
            return;
        }
        let pa = self.positions[ia];
        let pb = self.positions[ib];
        let pc = self.positions[ic];
        let u = sub(pa, pb);
        let v = sub(pc, pb);
        let (lu, lv) = (len(u), len(v));
        if lu <= 1e-12 || lv <= 1e-12 {
            return;
        }
        let cosang = (dot(u, v) / (lu * lv)).clamp(-1.0, 1.0);
        let angle = cosang.acos();
        let target = match (limit, motor) {
            (Some((min, max)), _) => {
                if angle < min {
                    min
                } else if angle > max {
                    max
                } else {
                    return;
                }
            }
            (None, Some(t)) => t,
            (None, None) => return,
        };
        let delta = (target - angle) * stiffness;
        if delta.abs() <= 1e-12 {
            return;
        }
        let axis = cross(u, v);
        let la = len(axis);
        if la <= 1e-12 {
            return;
        }
        let axis = scale(axis, 1.0 / la);
        // Rodrigues rotation of u by `delta` around `axis`.
        let rotated = add(
            add(scale(u, delta.cos()), scale(cross(axis, u), delta.sin())),
            scale(axis, dot(axis, u) * (1.0 - delta.cos())),
        );
        self.positions[ia] = add(pb, rotated);
    }

    /// Freeze/bake: run `steps` fixed steps and encode the
    /// final particle positions canonically. Byte-identical
    /// across twin runs from identical initial state.
    pub fn bake(&self, dt: f32, steps: u32) -> PbdResult<Vec<u8>> {
        if steps == 0 {
            return Err(PbdError::ZeroSteps);
        }
        if steps > BAKE_STEPS_MAX {
            return Err(PbdError::BadStep);
        }
        let mut sim = self.clone();
        for _ in 0..steps {
            sim.step(dt)?;
        }
        let mut out = Vec::with_capacity(sim.positions.len() * 12 + 8);
        out.extend_from_slice(b"pbd1");
        out.extend_from_slice(&(sim.positions.len() as u32).to_le_bytes());
        for p in &sim.positions {
            for v in p {
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
        }
        Ok(out)
    }
}

/// One generated-bone mapping entry: bone `bone` follows
/// particle `particle`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoneBinding {
    pub bone: u32,
    pub particle: u32,
}

/// A bone transform produced by the handoff.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoneTransform {
    pub bone: u32,
    pub pos: [f32; 3],
    /// Translation relative to the particle's rest position.
    pub offset: [f32; 3],
}

/// The bone handoff: solved particle positions -> bone
/// transforms via the generated-bone mapping.
pub fn bone_handoff(
    rest: &[[f32; 3]],
    solved: &[[f32; 3]],
    mapping: &[BoneBinding],
) -> PbdResult<Vec<BoneTransform>> {
    if rest.len() != solved.len() {
        return Err(PbdError::BadBoneMapping);
    }
    let mut out = Vec::with_capacity(mapping.len());
    for m in mapping {
        let p = m.particle as usize;
        if p >= rest.len() {
            return Err(PbdError::ParticleOutOfRange);
        }
        out.push(BoneTransform {
            bone: m.bone,
            pos: solved[p],
            offset: sub(solved[p], rest[p]),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect_solver() -> Solver {
        let mesh = generate_rectangle(&RectangleSpec {
            cols: 2,
            rows: 2,
            size: [2.0, 2.0],
            uv: UvControls::default(),
        })
        .unwrap();
        let cons = Solver::distance_constraints_from_mesh(&mesh, 1.0);
        let n = mesh.positions.len();
        let mut inv = vec![1.0; n];
        inv[0] = 0.0; // pinned corner
        let mut cons = cons;
        cons.push(Constraint::Fix {
            particle: 0,
            target: mesh.positions[0],
        });
        Solver::new(mesh.positions, inv, cons, vec![], 10).unwrap()
    }

    // --- validation half ---
    #[test]
    fn ribbon_and_rectangle_generation() {
        let rib = generate_ribbon(&RibbonSpec {
            segments: 4,
            width: 1.0,
            length: 4.0,
            radius: 0.0,
            uv: UvControls::default(),
        })
        .unwrap();
        assert_eq!(rib.positions.len(), 10);
        assert_eq!(rib.indices.len(), 24);
        let rect = generate_rectangle(&RectangleSpec {
            cols: 3,
            rows: 2,
            size: [3.0, 2.0],
            uv: UvControls { repeat: [2.0, 1.0], offset: [0.5, 0.0] },
        })
        .unwrap();
        assert_eq!(rect.positions.len(), 12);
        assert_eq!(rect.uvs[11][0], 2.5);
    }
    #[test]
    fn solver_runs_and_fix_holds() {
        let mut s = rect_solver();
        let pinned = s.positions[0];
        for _ in 0..20 {
            s.step(1.0 / 60.0).unwrap();
        }
        assert_eq!(s.positions[0], pinned);
        // Free particles fell under gravity.
        assert!(s.positions[8][1] < 1.0);
    }
    #[test]
    fn sphere_collider_pushes_particles_out() {
        let mesh = generate_rectangle(&RectangleSpec {
            cols: 1,
            rows: 1,
            size: [0.5, 0.5],
            uv: UvControls::default(),
        })
        .unwrap();
        let n = mesh.positions.len();
        let mut s = Solver::new(
            mesh.positions,
            vec![1.0; n],
            vec![],
            vec![Collider::Sphere { center: [0.0, 0.0, 0.0], radius: 1.0 }],
            4,
        )
        .unwrap();
        s.gravity = [0.0; 3];
        s.step(1.0 / 60.0).unwrap();
        for p in &s.positions {
            assert!(len(*p) >= 0.999);
        }
    }
    #[test]
    fn bake_is_byte_identical_across_twin_runs() {
        let s = rect_solver();
        let b1 = s.bake(1.0 / 60.0, 30).unwrap();
        let b2 = s.bake(1.0 / 60.0, 30).unwrap();
        assert_eq!(b1, b2);
        assert!(b1.len() > 8);
    }
    #[test]
    fn bone_handoff_maps_particles_to_bones() {
        let rest = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        let solved = vec![[0.0, -0.5, 0.0], [1.0, -0.25, 0.0]];
        let out = bone_handoff(
            &rest,
            &solved,
            &[BoneBinding { bone: 7, particle: 1 }],
        )
        .unwrap();
        assert_eq!(out[0].bone, 7);
        assert_eq!(out[0].offset, [0.0, -0.25, 0.0]);
    }
    #[test]
    fn joint_and_angle_constraints_construct_and_step() {
        let positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
        let mut s = Solver::new(
            positions,
            vec![1.0, 0.0, 1.0],
            vec![
                Constraint::Joint { a: 0, b: 2, max_distance: 1.5 },
                Constraint::AngleLimit { a: 0, b: 1, c: 2, min: 0.1, max: 3.0 },
                Constraint::AngleMotor { a: 0, b: 1, c: 2, target: 1.0, stiffness: 0.5 },
            ],
            vec![
                Collider::Capsule { a: [0.0, -5.0, 0.0], b: [0.0, 5.0, 0.0], radius: 0.1 },
                Collider::Box { center: [10.0, 10.0, 10.0], half_extents: [1.0, 1.0, 1.0] },
            ],
            4,
        )
        .unwrap();
        s.step(1.0 / 60.0).unwrap();
        let d = len(sub(s.positions[2], s.positions[0]));
        assert!(d <= 1.5 + 1e-4, "joint violated: {d}");
    }

    #[test]
    fn volume_constraint_constructs_and_steps() {
        // A genuine tetrahedron: volume correction moves the
        // free apex and keeps every position finite.
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        let mut s = Solver::new(
            positions,
            vec![0.0, 0.0, 0.0, 1.0],
            vec![Constraint::Volume { tet: [0, 1, 2, 3], rest_volume: 0.5, stiffness: 0.5 }],
            vec![],
            4,
        )
        .unwrap();
        s.gravity = [0.0; 3];
        s.step(1.0 / 60.0).unwrap();
        assert!(s.positions.iter().flatten().all(|v| v.is_finite()));
    }

    // --- adversarial half ---
    #[test]
    fn degenerate_mesh_specs_are_refused() {
        assert_eq!(
            generate_ribbon(&RibbonSpec { segments: 0, width: 1.0, length: 1.0, radius: 0.0, uv: UvControls::default() }),
            Err(PbdError::ZeroSegments)
        );
        assert_eq!(
            generate_ribbon(&RibbonSpec { segments: 1, width: -1.0, length: 1.0, radius: 0.0, uv: UvControls::default() }),
            Err(PbdError::BadSize)
        );
        assert_eq!(
            generate_rectangle(&RectangleSpec { cols: 1, rows: 1, size: [f32::NAN, 1.0], uv: UvControls::default() }),
            Err(PbdError::BadSize)
        );
    }
    #[test]
    fn out_of_range_particles_and_bad_params_are_refused() {
        assert_eq!(
            Solver::new(
                vec![[0.0; 3]],
                vec![1.0],
                vec![Constraint::Distance { a: 0, b: 5, rest: 1.0, stiffness: 1.0 }],
                vec![],
                4
            ),
            Err(PbdError::ParticleOutOfRange)
        );
        assert_eq!(
            Solver::new(vec![[0.0; 3]], vec![1.0], vec![], vec![], 0),
            Err(PbdError::BadIterations)
        );
        assert_eq!(
            Solver::new(
                vec![[0.0; 3], [1.0, 0.0, 0.0]],
                vec![1.0, 1.0],
                vec![Constraint::AngleLimit { a: 0, b: 1, c: 0, min: 2.0, max: 1.0 }],
                vec![],
                4
            ),
            Err(PbdError::BadAngleRange)
        );
        assert_eq!(
            Solver::new(
                vec![[0.0; 3]],
                vec![1.0],
                vec![],
                vec![Collider::Sphere { center: [0.0; 3], radius: -1.0 }],
                4
            ),
            Err(PbdError::BadRadius)
        );
    }
    #[test]
    fn bad_steps_are_refused() {
        let mut s = rect_solver();
        assert_eq!(s.step(0.0), Err(PbdError::BadStep));
        assert_eq!(s.step(f32::NAN), Err(PbdError::BadStep));
        assert_eq!(s.bake(1.0 / 60.0, 0), Err(PbdError::ZeroSteps));
    }
    #[test]
    fn bad_bone_mapping_is_refused() {
        assert_eq!(
            bone_handoff(&[[0.0; 3]], &[[0.0; 3], [1.0, 0.0, 0.0]], &[]),
            Err(PbdError::BadBoneMapping)
        );
        assert_eq!(
            bone_handoff(&[[0.0; 3]], &[[0.0; 3]], &[BoneBinding { bone: 0, particle: 9 }]),
            Err(PbdError::ParticleOutOfRange)
        );
    }
}
