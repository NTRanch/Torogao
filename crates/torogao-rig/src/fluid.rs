//! The §9.1 fluid system (PLAN softbody-reaction §9.1, Owner
//! ruling 2026-11-29 18:02 PT): a deterministic CPU fixed-pool
//! particle emitter + coherent-jet ribbon descriptor + wetness
//! accumulation grid, for the lactation declaration block.
//!
//! Design law (PLAN §2.2 determinism):
//! - Fixed step: [`step`](FluidSim::step) advances exactly one
//!   [`FIXED_STEP`] tick (1/60 s, the softbody solver's step).
//! - All randomness comes from a pinned SplitMix64 PRNG seeded
//!   from `(emitter seed, tick, spawn ordinal)` — no wall clock,
//!   no system RNG, no transcendentals beyond `sqrt` via the
//!   crate's existing `Vec3` helpers (the pinned libm the solver
//!   already accepts).
//! - Fixed pool: all storage is preallocated at construction;
//!   nothing allocates afterwards. Iteration is always in
//!   pool-index order. Pool exhaustion is fail-closed: excess
//!   spawn requests are dropped and counted in
//!   [`FluidSim::dropped_count`]; the sim never reallocates,
//!   never panics, and never iterates unordered.
//! - The sim owns no skeleton: each tick the driver passes the
//!   anchor's posed world position + direction (the same
//!   consume-posed-state pattern as `SoftbodySim`).
//!
//! Wetness binding (PLAN §11 reconciliation): there is no
//! `mat.*` channel namespace in the tree. The wetness output is
//! published as a named channel value under the declaration's
//! `wetness_channel` name (e.g. `lact_wetness`) — see
//! [`FluidSim::wetness_channel_value`].

use crate::math::Vec3;
use crate::model::{FluidParams, LactationDecl};
use crate::softbody::FIXED_STEP;

/// Wetness grid resolution (cells per side, square grid).
pub const WETNESS_GRID_RES: usize = 32;
/// Wetness grid total cell count.
pub const WETNESS_CELLS: usize = WETNESS_GRID_RES * WETNESS_GRID_RES;
/// Default ground plane height (metres, world Y).
pub const GROUND_Y: f32 = 0.0;
/// Particle lifetime cap, ticks.
pub const PARTICLE_LIFETIME_TICKS: u32 = 240;
/// Ribbon spine sample count while the jet is coherent.
pub const RIBBON_POINTS: usize = 9;
/// Letdown state duration, ticks.
pub const LETDOWN_TICKS: u32 = 30;
/// Spray state duration, ticks.
pub const SPRAY_TICKS: u32 = 60;
/// Dribble state duration, ticks.
pub const DRIBBLE_TICKS: u32 = 60;
/// Droplet state duration, ticks.
pub const DROPLET_TICKS: u32 = 20;
/// Idle ticks between droplet emissions at readiness.
pub const DROPLET_INTERVAL_TICKS: u32 = 90;

/// SplitMix64 step (pinned PRNG; Stafford's mix13 variant of
/// the SplitMix64 finalizer over a Weyl-sequence state).
pub fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A deterministic unit-interval f32 from `(seed, tick, ordinal)`.
fn prng_unit(seed: u64, tick: u64, ordinal: u64) -> f32 {
    let mut s = seed
        ^ tick.wrapping_mul(0xD1B5_4A32_D192_ED03)
        ^ ordinal.wrapping_mul(0x8CB9_2E37_7134_D617);
    let v = splitmix64(&mut s);
    // Top 24 bits into [0, 1).
    ((v >> 40) as f32) / 16_777_216.0
}

/// Emitter state machine states (PLAN §9.1(a)):
/// Idle → Droplet → Idle (readiness drip, no event needed);
/// Idle → Letdown → Spray → Dribble → Idle (event-driven).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmitterState {
    /// No emission (a droplet may form when ready).
    Idle,
    /// A single droplet forming / falling.
    Droplet,
    /// Letdown burst (event-driven, coherent jet).
    Letdown,
    /// Sustained spray (coherent jet).
    Spray,
    /// Trailing dribble after spray.
    Dribble,
}

/// One pooled particle. Inactive slots carry `alive == false`
/// and are skipped in pool-index order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
    /// World position.
    pub pos: Vec3,
    /// World velocity, m/s.
    pub vel: Vec3,
    /// Age in ticks since spawn.
    pub age: u32,
    /// Whether the slot is live.
    pub alive: bool,
}

impl Particle {
    const DEAD: Particle = Particle {
        pos: Vec3::ZERO,
        vel: Vec3::ZERO,
        age: 0,
        alive: false,
    };
}

/// The ribbon descriptor for one tick: pure data describing the
/// coherent jet, consumed by whatever renders it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ribbon {
    /// Whether the jet is coherent this tick (Letdown / Spray).
    pub coherent: bool,
    /// Ordered spine points, emitter origin outward.
    pub spine: [Vec3; RIBBON_POINTS],
    /// Width (metres) at each spine point.
    pub widths: [f32; RIBBON_POINTS],
}

impl Ribbon {
    const ABSENT: Ribbon = Ribbon {
        coherent: false,
        spine: [Vec3::ZERO; RIBBON_POINTS],
        widths: [0.0; RIBBON_POINTS],
    };
}

/// A tick-tagged scene event for the fluid sim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FluidEvent {
    /// Letdown trigger: enters Letdown at the tick it is
    /// delivered, if fullness is at/above the threshold.
    Letdown,
    /// Refill: restores fullness by the driver's amount is not
    /// carried here; refill is `FluidSim::refill` (driver-set).
    Refill,
}

/// The fluid simulation for one emitter.
pub struct FluidSim {
    params: FluidParams,
    seed: u64,
    pool: Vec<Particle>,
    wetness: Vec<f32>,
    state: EmitterState,
    state_ticks: u32,
    idle_ticks: u32,
    tick: u64,
    fullness: f32,
    dropped_count: u64,
    spawned_total: u64,
    pending_letdown: bool,
    anchor_pos: Vec3,
    anchor_dir: Vec3,
    patch_center: Vec3,
    ribbon: Ribbon,
}

impl FluidSim {
    /// Construct with all storage preallocated. `patch_center`
    /// is the world centre of the wetness target patch (the
    /// patch spans `params.patch_size_m` metres square in the
    /// XZ plane at ground height).
    pub fn new(params: FluidParams, seed: u64, patch_center: Vec3) -> FluidSim {
        assert!(params.pool_capacity >= 1, "pool capacity must be >= 1");
        assert!(
            params.pool_capacity <= 16_384,
            "pool capacity above the declared cap"
        );
        let pool = vec![Particle::DEAD; params.pool_capacity];
        let wetness = vec![0.0f32; WETNESS_CELLS];
        FluidSim {
            params,
            seed,
            pool,
            wetness,
            state: EmitterState::Idle,
            state_ticks: 0,
            idle_ticks: 0,
            tick: 0,
            fullness: 0.0,
            dropped_count: 0,
            spawned_total: 0,
            pending_letdown: false,
            anchor_pos: Vec3::ZERO,
            anchor_dir: Vec3::new(0.0, 0.0, 1.0),
            patch_center,
            ribbon: Ribbon::ABSENT,
        }
    }

    /// Construct from a resolved lactation declaration.
    pub fn from_decl(decl: &LactationDecl, seed: u64, patch_center: Vec3) -> FluidSim {
        FluidSim::new(decl.fluid, seed, patch_center)
    }

    /// The declared parameters in force.
    pub fn params(&self) -> FluidParams {
        self.params
    }

    /// Current tick (number of steps taken).
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Current emitter state.
    pub fn state(&self) -> EmitterState {
        self.state
    }

    /// Current fullness in [0, 1].
    pub fn fullness(&self) -> f32 {
        self.fullness
    }

    /// Set fullness (driver input; stands in for the
    /// Lact_Fullness morph value). Clamped to [0, 1]; a
    /// non-finite input is treated as 0 (fail-closed).
    pub fn set_fullness(&mut self, value: f32) {
        self.fullness = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Refill event: fullness rises by `amount` (clamped).
    pub fn refill(&mut self, amount: f32) {
        if amount.is_finite() && amount > 0.0 {
            self.fullness = (self.fullness + amount).clamp(0.0, 1.0);
        }
    }

    /// Queue a tick-tagged scene event, delivered at the start
    /// of the next [`step`](FluidSim::step).
    pub fn queue_event(&mut self, event: FluidEvent) {
        match event {
            FluidEvent::Letdown => self.pending_letdown = true,
            FluidEvent::Refill => self.refill(0.25),
        }
    }

    /// Spawn requests dropped for pool exhaustion (fail-closed
    /// counter; the sim continues deterministically).
    pub fn dropped_count(&self) -> u64 {
        self.dropped_count
    }

    /// Total particles ever spawned.
    pub fn spawned_total(&self) -> u64 {
        self.spawned_total
    }

    /// Live particle count.
    pub fn alive_count(&self) -> usize {
        self.pool.iter().filter(|p| p.alive).count()
    }

    /// The particle pool, in pool-index order.
    pub fn pool(&self) -> &[Particle] {
        &self.pool
    }

    /// Pool storage identity for the no-allocation invariant:
    /// (data pointer, length, capacity).
    pub fn pool_identity(&self) -> (usize, usize, usize) {
        (
            self.pool.as_ptr() as usize,
            self.pool.len(),
            self.pool.capacity(),
        )
    }

    /// The wetness grid snapshot (row-major, `WETNESS_CELLS`).
    pub fn wetness_grid(&self) -> &[f32] {
        &self.wetness
    }

    /// Total accumulated wetness over the grid.
    pub fn wetness_total(&self) -> f32 {
        self.wetness.iter().sum()
    }

    /// The wetness channel binding: (declared channel name,
    /// scalar gloss value in [0, 1]). This is the §11 surface —
    /// a named channel value, not a `mat.*` namespace entry.
    pub fn wetness_channel_value(&self, decl: &LactationDecl) -> (String, f32) {
        let gloss = (self.wetness_total() / WETNESS_CELLS as f32).clamp(0.0, 1.0);
        (decl.wetness_channel.clone(), gloss)
    }

    /// Scalar gloss value in [0, 1] (mean grid wetness).
    pub fn wetness_gloss(&self) -> f32 {
        (self.wetness_total() / WETNESS_CELLS as f32).clamp(0.0, 1.0)
    }

    /// The current ribbon descriptor.
    pub fn ribbon(&self) -> Ribbon {
        self.ribbon
    }

    /// Force-spawn `count` particles at the current anchor
    /// (driver/test injection route; obeys the same fail-closed
    /// pool discipline and dropped counting as state spawns).
    pub fn inject_particles(&mut self, count: usize) {
        for _ in 0..count {
            self.spawn_one(0.8);
        }
    }

    fn ready(&self) -> bool {
        self.fullness >= self.params.fullness_threshold
    }

    fn spawn_rate(&self) -> usize {
        // Monotonic in fullness by construction (floor of a
        // non-decreasing function of fullness).
        match self.state {
            EmitterState::Letdown => 2 + (self.fullness * 6.0) as usize,
            EmitterState::Spray => 1 + (self.fullness * 4.0) as usize,
            EmitterState::Dribble => {
                if self.state_ticks % 10 == 0 {
                    1
                } else {
                    0
                }
            }
            EmitterState::Droplet => {
                if self.state_ticks == 0 {
                    1
                } else {
                    0
                }
            }
            EmitterState::Idle => 0,
        }
    }

    fn jet_speed(&self) -> f32 {
        match self.state {
            EmitterState::Letdown => 1.1 + self.fullness * 0.9,
            EmitterState::Spray => 1.6 + self.fullness * 1.0,
            EmitterState::Dribble => 0.35,
            EmitterState::Droplet => 0.15,
            EmitterState::Idle => 0.0,
        }
    }

    fn spawn_one(&mut self, speed: f32) {
        let ordinal = self.spawned_total;
        // Find the first dead slot in pool-index order.
        let mut slot = None;
        for (i, p) in self.pool.iter().enumerate() {
            if !p.alive {
                slot = Some(i);
                break;
            }
        }
        let Some(idx) = slot else {
            self.dropped_count += 1;
            return;
        };
        let jx = prng_unit(self.seed, self.tick, ordinal * 3) - 0.5;
        let jy = prng_unit(self.seed, self.tick, ordinal * 3 + 1) - 0.5;
        let jz = prng_unit(self.seed, self.tick, ordinal * 3 + 2) - 0.5;
        let spread = 0.12f32;
        let dir = Vec3::new(
            self.anchor_dir.x + jx * spread,
            self.anchor_dir.y + jy * spread,
            self.anchor_dir.z + jz * spread,
        );
        let len = dir.length();
        let dir = if len > 1e-6 {
            Vec3::new(dir.x / len, dir.y / len, dir.z / len)
        } else {
            self.anchor_dir
        };
        self.pool[idx] = Particle {
            pos: self.anchor_pos,
            vel: Vec3::new(dir.x * speed, dir.y * speed, dir.z * speed),
            age: 0,
            alive: true,
        };
        self.spawned_total += 1;
        // Depletion: emitting drains fullness (state coupling).
        self.fullness = (self.fullness - self.params.depletion_per_particle).max(0.0);
    }

    fn transition(&mut self, next: EmitterState) {
        self.state = next;
        self.state_ticks = 0;
        if next == EmitterState::Idle {
            self.idle_ticks = 0;
        }
    }

    /// Advance exactly one fixed step (1/60 s). `anchor_pos` /
    /// `anchor_dir` are the anchor node's posed world position
    /// and emission direction for this tick.
    pub fn step(&mut self, anchor_pos: Vec3, anchor_dir: Vec3) {
        self.anchor_pos = anchor_pos;
        let dlen = anchor_dir.length();
        self.anchor_dir = if dlen > 1e-6 {
            Vec3::new(
                anchor_dir.x / dlen,
                anchor_dir.y / dlen,
                anchor_dir.z / dlen,
            )
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };

        // 1. Tick-tagged events drive the state machine.
        if self.pending_letdown {
            self.pending_letdown = false;
            if self.ready()
                && self.state != EmitterState::Letdown
                && self.state != EmitterState::Spray
            {
                self.transition(EmitterState::Letdown);
            }
        }

        // 2. State progression (durations are tick counts).
        match self.state {
            EmitterState::Idle => {
                self.idle_ticks += 1;
                if self.ready() && self.idle_ticks >= DROPLET_INTERVAL_TICKS {
                    self.transition(EmitterState::Droplet);
                }
            }
            EmitterState::Droplet => {
                if self.state_ticks >= DROPLET_TICKS {
                    self.transition(EmitterState::Idle);
                }
            }
            EmitterState::Letdown => {
                if self.state_ticks >= LETDOWN_TICKS || self.fullness <= 0.0 {
                    self.transition(EmitterState::Spray);
                    if self.fullness <= 0.0 {
                        self.transition(EmitterState::Idle);
                    }
                }
            }
            EmitterState::Spray => {
                if self.state_ticks >= SPRAY_TICKS || self.fullness <= 0.0 {
                    if self.fullness <= 0.0 {
                        self.transition(EmitterState::Idle);
                    } else {
                        self.transition(EmitterState::Dribble);
                    }
                }
            }
            EmitterState::Dribble => {
                if self.state_ticks >= DRIBBLE_TICKS || self.fullness <= 0.0 {
                    self.transition(EmitterState::Idle);
                }
            }
        }

        // 3. Spawn for the (possibly newly entered) state.
        let rate = self.spawn_rate();
        if rate > 0 {
            let speed = self.jet_speed();
            for _ in 0..rate {
                self.spawn_one(speed);
            }
        }

        // 4. Ballistic integration in pool-index order:
        // gravity + linear drag, ground-plane kill with a
        // wetness deposit when the landing is inside the patch.
        let dt = FIXED_STEP;
        let drag_factor = 1.0 - self.params.drag_per_s * dt;
        for i in 0..self.pool.len() {
            if !self.pool[i].alive {
                continue;
            }
            let mut p = self.pool[i];
            p.age += 1;
            p.vel.y += self.params.gravity_mps2 * dt;
            p.vel = Vec3::new(
                p.vel.x * drag_factor,
                p.vel.y * drag_factor,
                p.vel.z * drag_factor,
            );
            p.pos = Vec3::new(
                p.pos.x + p.vel.x * dt,
                p.pos.y + p.vel.y * dt,
                p.pos.z + p.vel.z * dt,
            );
            if p.age >= PARTICLE_LIFETIME_TICKS {
                p.alive = false;
            } else if p.pos.y <= GROUND_Y && p.vel.y < 0.0 {
                self.deposit_wetness(p.pos);
                p.alive = false;
            }
            self.pool[i] = p;
        }

        // 5. Wetness decay: fixed per-tick multiplier, grid order.
        let decay = self.params.wetness_decay_per_tick;
        for cell in self.wetness.iter_mut() {
            *cell *= decay;
        }

        // 6. Ribbon descriptor: deterministic function of state.
        self.ribbon = self.build_ribbon();

        self.state_ticks += 1;
        self.tick += 1;
    }

    fn deposit_wetness(&mut self, pos: Vec3) {
        let half = self.params.patch_size_m * 0.5;
        let u = (pos.x - self.patch_center.x) / self.params.patch_size_m + 0.5;
        let v = (pos.z - self.patch_center.z) / self.params.patch_size_m + 0.5;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            let _ = half;
            return;
        }
        let cx = (u * WETNESS_GRID_RES as f32) as usize;
        let cz = (v * WETNESS_GRID_RES as f32) as usize;
        let idx = cz.min(WETNESS_GRID_RES - 1) * WETNESS_GRID_RES + cx.min(WETNESS_GRID_RES - 1);
        self.wetness[idx] = (self.wetness[idx] + self.params.wetness_per_landing).min(1.0);
    }

    fn build_ribbon(&self) -> Ribbon {
        if self.state != EmitterState::Letdown && self.state != EmitterState::Spray {
            return Ribbon::ABSENT;
        }
        let speed = self.jet_speed();
        let mut spine = [Vec3::ZERO; RIBBON_POINTS];
        let mut widths = [0.0f32; RIBBON_POINTS];
        for i in 0..RIBBON_POINTS {
            // Fixed arc steps of 0.03 s of jet travel.
            let t = i as f32 * 0.03;
            spine[i] = Vec3::new(
                self.anchor_pos.x + self.anchor_dir.x * speed * t,
                self.anchor_pos.y
                    + self.anchor_dir.y * speed * t
                    + 0.5 * self.params.gravity_mps2 * t * t,
                self.anchor_pos.z + self.anchor_dir.z * speed * t,
            );
            widths[i] = 0.012 * (1.0 - 0.5 * (i as f32 / (RIBBON_POINTS - 1) as f32));
        }
        Ribbon {
            coherent: true,
            spine,
            widths,
        }
    }

    /// FNV-1a hash over the full simulation state, in a fixed
    /// order (tick, state, fullness bits, counters, pool in
    /// index order, wetness grid in index order). Two runs of
    /// the same script produce identical hash trajectories.
    pub fn state_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mix = |h: &mut u64, v: u64| {
            *h ^= v;
            *h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        mix(&mut h, self.tick);
        mix(&mut h, self.state as u64);
        mix(&mut h, self.fullness.to_bits() as u64);
        mix(&mut h, self.dropped_count);
        mix(&mut h, self.spawned_total);
        for p in &self.pool {
            mix(&mut h, p.alive as u64);
            if p.alive {
                mix(&mut h, p.pos.x.to_bits() as u64);
                mix(&mut h, p.pos.y.to_bits() as u64);
                mix(&mut h, p.pos.z.to_bits() as u64);
                mix(&mut h, p.vel.x.to_bits() as u64);
                mix(&mut h, p.vel.y.to_bits() as u64);
                mix(&mut h, p.vel.z.to_bits() as u64);
                mix(&mut h, p.age as u64);
            }
        }
        for cell in &self.wetness {
            mix(&mut h, cell.to_bits() as u64);
        }
        h
    }
}
