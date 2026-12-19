//! The deterministic spring evaluator — the scene-runtime
//! evaluation this lane adds (G-6 item 1).
//!
//! Model: per-segment **angular spring-dampers** — the model
//! the references themselves ship (Hypno Worker's
//! `BreastSpring` / spring-damper "Bouncer", per the census).
//! Each chain segment carries a unit direction `d` and an
//! angular velocity `ω` (both f64 vectors). Per step, in fixed
//! order, per segment:
//!
//! 1. Angular acceleration
//!    `α = (d × ĝ) · (g·gravity_power / L)` (gravity, ĝ = -Y)
//!      `+ (d × rest_dir) · (stiffness · SPRING_SCALE)` (the
//!        payload's spring toward the rest direction)
//!      `+ (d × -â) · (inert / L)` (anchor-acceleration
//!        pseudo-force; `â` is the anchor's finite-difference
//!        acceleration from host-supplied positions, and
//!        `inert` is the coupling — the fraction of anchor
//!        motion the segment does NOT inherit quietly).
//!    (Rotating `d` around the axis `d × t` moves `d` toward
//!    the target direction `t`; that is the whole trick.)
//! 2. `ω += α·dt`, then drag: `ω *= 1 - drag · DRAG_SHAPE`.
//! 3. `d` is rotated by `ω·dt` (exact Rodrigues rotation), then
//!    hard-clamped to `limit_angle_deg` from `rest_dir` — the
//!    angle limit is an anatomical invariant, not a soft target.
//! 4. Particle positions follow by FK from the anchor:
//!    `p_i = p_{i-1} + d_i · len_i`.
//!
//! Why not Verlet particles: measured on this lane — a Verlet
//! chain with Gauss-Seidel length projection pumps energy
//! (breast step-response overshoot 128%, pinned at the angle
//! limits) at every projection-carry fraction short of the one
//! that kills the swing outright (0%). The angular model is a
//! damped oscillator per segment: its step response is
//! monotone in `drag`, which is what the gate-5b band discipline
//! needs. Inter-segment coupling is through FK positions only
//! (v1; named in the G-6 record).
//!
//! The orientation channel (the v2 input surface):
//! [`SpringWorld::step_with_orientations`] additionally takes
//! each anchor's current orientation — a unit quaternion
//! (x, y, z, w), glTF order — expressing the anchor frame's
//! rotation relative to its rest orientation. A chain's rest
//! directions are then evaluated in that frame: segment `i`
//! springs toward `R(q) · rest_dir[i]` and is angle-clamped
//! against it, so a root joint rotating about its own
//! position — invisible to the position channel, which sees
//! an unmoved anchor — drives its chains. Segment directions
//! and angular velocities remain world-frame state, and
//! gravity remains the world vector it is: the channel
//! rotates the rest frame, not the world. An anchor absent
//! from the orientation map, an explicit identity quaternion,
//! and a degenerate (zero-length or non-finite) quaternion
//! all reduce to the v1 evaluation with no extra arithmetic
//! on the v1 path.
//!
//! Determinism law (estate D-1397): fixed step `dt = 1/rate`,
//! integer frames, f64 arithmetic in fixed iteration order over
//! `Vec`s, no clock, no randomness, no hash-map iteration in
//! the step path. Same payload + same anchor trajectory ⇒ same
//! state hash, bit for bit, on the same target.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use crate::payload::{Chain, Payload};
use crate::{SpringError, SpringResult, TG_SPR_MALFORMED};

/// Per-step angular-velocity retention shaping for the
/// payload's unit-interval `drag`: retention is
/// `1 - drag * DRAG_SHAPE`. A solver constant (calibration of
/// record in the G-6 record), never per-payload tuning.
pub const DRAG_SHAPE: f64 = 0.20;

/// Scale mapping the payload's dimensionless `stiffness` to
/// angular spring acceleration (rad/s² per radian of
/// displacement). A solver constant, as above.
pub const SPRING_SCALE: f64 = 22.0;

/// Gravitational acceleration (m/s²), scaled per region by
/// `gravity_power`.
pub const GRAVITY: f64 = 9.8;

#[derive(Debug, Clone, Copy, PartialEq)]
struct V3 {
    x: f64,
    y: f64,
    z: f64,
}

impl V3 {
    fn add(self, o: V3) -> V3 {
        V3 { x: self.x + o.x, y: self.y + o.y, z: self.z + o.z }
    }
    fn sub(self, o: V3) -> V3 {
        V3 { x: self.x - o.x, y: self.y - o.y, z: self.z - o.z }
    }
    fn scale(self, s: f64) -> V3 {
        V3 { x: self.x * s, y: self.y * s, z: self.z * s }
    }
    fn len(self) -> f64 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
    fn norm(self) -> V3 {
        let l = self.len();
        if l > 0.0 {
            self.scale(1.0 / l)
        } else {
            self
        }
    }
    fn dot(self, o: V3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    fn cross(self, o: V3) -> V3 {
        V3 {
            x: self.y * o.z - self.z * o.y,
            y: self.z * o.x - self.x * o.z,
            z: self.x * o.y - self.y * o.x,
        }
    }
}

/// The rest-pose binding for one chain: which skeleton joint
/// anchors it, and the rest world positions of its particles
/// (joints in payload order, then the tip).
#[derive(Debug, Clone, PartialEq)]
pub struct ChainRest {
    pub chain_name: String,
    pub anchor_joint: String,
    /// Rest world position of the anchor joint. Rest segment
    /// lengths/directions are frozen at build time from this
    /// point — never from a posed state (a posed freeze makes
    /// the angle limit fight the pose; measured defect, cured
    /// by this shape).
    pub anchor_rest: [f64; 3],
    /// Rest world positions: joints…, tip last.
    pub rest_positions: Vec<[f64; 3]>,
}

#[derive(Debug)]
struct ChainSim {
    region_idx: usize,
    anchor_joint: String,
    /// Per-segment current directions (unit).
    dir: Vec<V3>,
    /// Per-segment angular velocities (rad/s, vector).
    ang_vel: Vec<V3>,
    /// Rest segment lengths (anchor→j0, j0→j1, …, last→tip).
    rest_len: Vec<f64>,
    /// Rest segment directions, same indexing.
    rest_dir: Vec<V3>,
    /// Last anchor position supplied by the host, and the two
    /// before it (for the acceleration finite difference).
    anchor_hist: [V3; 3],
    anchor_pos: V3,
}

/// The spring world: all chains of one payload, stepped in
/// payload order.
#[derive(Debug)]
pub struct SpringWorld {
    payload: Payload,
    chains: Vec<ChainSim>,
    /// Chain names in payload order.
    order: Vec<String>,
    dt: f64,
    pub frame: u64,
}

fn v3(a: [f64; 3]) -> V3 {
    V3 { x: a[0], y: a[1], z: a[2] }
}

impl SpringWorld {
    /// Build a world at rest. `rate_hz` is the fixed step rate
    /// (one `step` call = one integer frame at this rate).
    /// Every payload chain must have a `ChainRest` whose
    /// particle count is joints + 1 (the tip).
    pub fn new(payload: Payload, rests: &[ChainRest], rate_hz: u32) -> SpringResult<SpringWorld> {
        if rate_hz == 0 {
            return Err(SpringError::new(TG_SPR_MALFORMED, "rate_hz must be positive"));
        }
        let mut chains = Vec::new();
        let mut order = Vec::new();
        for (region_idx, region) in payload.regions.iter().enumerate() {
            for chain in &region.chains {
                let rest = rests.iter().find(|r| r.chain_name == chain.name).ok_or_else(|| {
                    SpringError::new(
                        TG_SPR_MALFORMED,
                        format!("no rest binding for chain `{}`", chain.name),
                    )
                })?;
                chains.push(Self::build_chain(region_idx, chain, rest)?);
                order.push(chain.name.clone());
            }
        }
        Ok(SpringWorld { payload, chains, order, dt: 1.0 / f64::from(rate_hz), frame: 0 })
    }

    fn build_chain(region_idx: usize, chain: &Chain, rest: &ChainRest) -> SpringResult<ChainSim> {
        let n = chain.joints.len() + 1; // + tip
        if rest.rest_positions.len() != n {
            return Err(SpringError::new(
                TG_SPR_MALFORMED,
                format!(
                    "chain `{}`: rest binding has {} positions, expected {} (joints + tip)",
                    chain.name,
                    rest.rest_positions.len(),
                    n
                ),
            ));
        }
        let anchor_pos = v3(rest.anchor_rest);
        let mut rest_len = Vec::with_capacity(n);
        let mut rest_dir = Vec::with_capacity(n);
        let mut parent = anchor_pos;
        for p in &rest.rest_positions {
            let seg = v3(*p).sub(parent);
            rest_len.push(seg.len());
            rest_dir.push(seg.norm());
            parent = v3(*p);
        }
        Ok(ChainSim {
            region_idx,
            anchor_joint: rest.anchor_joint.clone(),
            dir: rest_dir.clone(),
            ang_vel: vec![V3 { x: 0.0, y: 0.0, z: 0.0 }; n],
            rest_len,
            rest_dir,
            anchor_hist: [anchor_pos; 3],
            anchor_pos,
        })
    }

    /// Step one integer frame. `anchors` maps anchor joint name
    /// → world position for this frame. A chain whose anchor is
    /// absent holds its last anchor position (and sees zero
    /// anchor acceleration).
    pub fn step(&mut self, anchors: &BTreeMap<String, [f64; 3]>) {
        self.step_frame(anchors, None);
    }

    /// Step one integer frame with the orientation channel:
    /// as [`SpringWorld::step`], plus each anchor's current
    /// orientation. `orientations` maps anchor joint name →
    /// unit quaternion (x, y, z, w), glTF order: the anchor
    /// frame's rotation relative to its rest orientation
    /// (for a skeletal host, `W_current · W_rest⁻¹` of the
    /// anchor joint). A chain anchored at that joint has its
    /// rest directions evaluated in the rotated frame for
    /// this step — the spring target and the angle-limit
    /// reference rotate with the root; segment state stays in
    /// world axes and gravity stays the world vector.
    ///
    /// Input posture mirrors the position channel's: the step
    /// path never fails. An anchor absent from the map is
    /// evaluated exactly as in [`SpringWorld::step`]; a
    /// non-unit quaternion is normalized; a degenerate one
    /// (zero length, or a non-finite component) is treated as
    /// no orientation. An explicit identity quaternion is
    /// bit-identical to the un-oriented path.
    pub fn step_with_orientations(
        &mut self,
        anchors: &BTreeMap<String, [f64; 3]>,
        orientations: &BTreeMap<String, [f64; 4]>,
    ) {
        self.step_frame(anchors, Some(orientations));
    }

    fn step_frame(
        &mut self,
        anchors: &BTreeMap<String, [f64; 3]>,
        orientations: Option<&BTreeMap<String, [f64; 4]>>,
    ) {
        let dt = self.dt;
        for ci in 0..self.chains.len() {
            let params = self.payload.regions[self.chains[ci].region_idx].params;
            let sim = &mut self.chains[ci];
            let anchor_now = anchors.get(&sim.anchor_joint).map(|p| v3(*p)).unwrap_or(sim.anchor_pos);
            // Anchor acceleration, finite difference over the
            // host-supplied trajectory (zero until the anchor
            // has moved through three distinct frames).
            let accel = anchor_now
                .sub(sim.anchor_hist[0].scale(2.0))
                .add(sim.anchor_hist[1])
                .scale(1.0 / (dt * dt));
            sim.anchor_hist = [anchor_now, sim.anchor_hist[0], sim.anchor_hist[1]];
            sim.anchor_pos = anchor_now;
            let g_dir = V3 { x: 0.0, y: -1.0, z: 0.0 };
            let retention = 1.0 - params.drag * DRAG_SHAPE;
            let limit_rad = params.limit_angle_deg.to_radians();
            // This frame's rest directions for the chain: the
            // build-time directions, rotated by the anchor's
            // orientation when the host supplied a usable one
            // (v2 channel). `None` keeps the build-time slice —
            // the v1 path performs no extra arithmetic.
            let oriented: Option<Vec<V3>> = orientations
                .and_then(|m| m.get(&sim.anchor_joint))
                .and_then(|q| quat_unit(*q))
                .map(|q| sim.rest_dir.iter().map(|d| quat_rotate(q, *d)).collect());
            for i in 0..sim.dir.len() {
                let d = sim.dir[i];
                let len = sim.rest_len[i].max(1e-6);
                let rest_i = oriented.as_ref().map_or(sim.rest_dir[i], |v| v[i]);
                let mut alpha = d
                    .cross(g_dir)
                    .scale(GRAVITY * params.gravity_power / len)
                    .add(d.cross(rest_i).scale(params.stiffness * SPRING_SCALE));
                if params.inert > 0.0 {
                    alpha = alpha.add(d.cross(accel.scale(-1.0)).scale(params.inert / len));
                }
                let w = sim.ang_vel[i].add(alpha.scale(dt)).scale(retention);
                sim.ang_vel[i] = w;
                let rotated = rotate(d, w, dt);
                sim.dir[i] = clamp_dir(rotated, rest_i, limit_rad);
            }
        }
        self.frame += 1;
    }

    /// FK positions of one chain's particles from its current
    /// anchor position and segment directions.
    fn fk(&self, sim: &ChainSim) -> Vec<[f64; 3]> {
        let mut out = Vec::with_capacity(sim.dir.len());
        let mut parent = sim.anchor_pos;
        for i in 0..sim.dir.len() {
            let p = parent.add(sim.dir[i].scale(sim.rest_len[i]));
            out.push([p.x, p.y, p.z]);
            parent = p;
        }
        out
    }

    /// Pose one chain directly: segment directions are set from
    /// the given particle positions and angular velocities are
    /// zeroed (a pose change, not an impulse). Rest geometry is
    /// unaffected: it was frozen at build time.
    pub fn pose_chain(&mut self, chain_name: &str, positions: &[[f64; 3]]) -> SpringResult<()> {
        let idx = self
            .order
            .iter()
            .position(|n| n == chain_name)
            .ok_or_else(|| SpringError::new(TG_SPR_MALFORMED, format!("no chain `{chain_name}`")))?;
        let sim = &mut self.chains[idx];
        if positions.len() != sim.dir.len() {
            return Err(SpringError::new(
                TG_SPR_MALFORMED,
                format!(
                    "chain `{chain_name}`: pose has {} positions, expected {}",
                    positions.len(),
                    sim.dir.len()
                ),
            ));
        }
        let mut parent = sim.anchor_pos;
        for (i, p) in positions.iter().enumerate() {
            let target = v3(*p);
            sim.dir[i] = target.sub(parent).norm();
            sim.ang_vel[i] = V3 { x: 0.0, y: 0.0, z: 0.0 };
            parent = target;
        }
        Ok(())
    }

    /// Displace every particle of one chain by `offset`. A pure
    /// translation changes no segment direction, so this is a
    /// no-op on the angular state — it exists for API parity
    /// with hosts that think in positions; the displacement of
    /// record is the anchor's, supplied per frame to `step`.
    pub fn displace_chain(&mut self, _chain_name: &str, _offset: [f64; 3]) {}

    /// Current particle positions for one chain (joints…, tip),
    /// by chain name.
    pub fn chain_positions(&self, chain_name: &str) -> Option<Vec<[f64; 3]>> {
        let idx = self.order.iter().position(|n| n == chain_name)?;
        Some(self.fk(&self.chains[idx]))
    }

    /// All chains' positions, in payload order:
    /// (chain name, positions).
    pub fn all_positions(&self) -> Vec<(String, Vec<[f64; 3]>)> {
        self.order
            .iter()
            .cloned()
            .zip(self.chains.iter().map(|c| self.fk(c)))
            .collect()
    }

    /// SHA-256 over the full sim state (frame counter + every
    /// segment direction and angular velocity, f64 LE bits,
    /// payload order). The twin-run determinism evidence.
    pub fn state_hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.frame.to_le_bytes());
        for c in &self.chains {
            for v in c.dir.iter().chain(c.ang_vel.iter()) {
                h.update(v.x.to_le_bytes());
                h.update(v.y.to_le_bytes());
                h.update(v.z.to_le_bytes());
            }
        }
        format!("{:x}", h.finalize())
    }
}

/// Rotate unit vector `d` by the angular-velocity vector `w`
/// over `dt` (exact Rodrigues rotation about the axis `w`).
fn rotate(d: V3, w: V3, dt: f64) -> V3 {
    let angle = w.len() * dt;
    if angle == 0.0 {
        return d;
    }
    let axis = w.scale(1.0 / w.len());
    // Rodrigues: d·cos + (axis × d)·sin + axis·(axis·d)·(1-cos)
    d.scale(angle.cos())
        .add(axis.cross(d).scale(angle.sin()))
        .add(axis.scale(axis.dot(d) * (1.0 - angle.cos())))
        .norm()
}

/// Normalize a host-supplied orientation quaternion
/// (x, y, z, w). Returns `None` for a degenerate input
/// (zero length or a non-finite component): the step path
/// is infallible, and a degenerate orientation is treated
/// as no orientation — the same posture as an absent anchor
/// in the position channel. An exact identity quaternion
/// also returns `None`: rotation by it is the identity, and
/// the un-oriented path must stay bit-identical.
fn quat_unit(q: [f64; 4]) -> Option<[f64; 4]> {
    if q == [0.0, 0.0, 0.0, 1.0] {
        return None;
    }
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if !n.is_finite() || n == 0.0 {
        return None;
    }
    Some([q[0] / n, q[1] / n, q[2] / n, q[3] / n])
}

/// Rotate vector `v` by unit quaternion `q` (x, y, z, w):
/// `v' = v + w·t + u × t` with `t = 2·(u × v)`, `u` the
/// vector part. The same right-hand convention as the
/// glTF rotation the estate's GLB layer composes.
fn quat_rotate(q: [f64; 4], v: V3) -> V3 {
    let u = V3 { x: q[0], y: q[1], z: q[2] };
    let t = u.cross(v).scale(2.0);
    v.add(t.scale(q[3])).add(u.cross(t))
}

/// Clamp `dir` to within `limit_rad` of `rest_dir` (both unit).
fn clamp_dir(dir: V3, rest_dir: V3, limit_rad: f64) -> V3 {
    let cosang = dir.dot(rest_dir).clamp(-1.0, 1.0);
    if cosang >= limit_rad.cos() {
        return dir;
    }
    let angle = cosang.acos();
    if angle <= 0.0 {
        return rest_dir;
    }
    // Fraction along the arc from dir to rest_dir that leaves
    // exactly limit_rad remaining.
    let t = 1.0 - limit_rad / angle;
    let denom = angle.sin();
    if denom == 0.0 {
        return rest_dir;
    }
    let a = ((1.0 - t) * angle).sin() / denom;
    let b = (t * angle).sin() / denom;
    dir.scale(a).add(rest_dir.scale(b)).norm()
}
