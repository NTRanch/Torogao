//! The fixed-step deterministic stepper.
//!
//! Step order (the contract the gates pin):
//! 1. The step's cycle frame is `frame % duration_frames` when
//!    looping, else `frame`; emission is active while looping or
//!    while `frame < duration_frames`.
//! 2. Bursts scheduled at the cycle frame spawn first, then the
//!    rate accumulator (`rate_per_sec / step_hz` per step, f64)
//!    spawns its whole particles. Spawning stops at
//!    `max_particles`; excess spawns are counted in
//!    `dropped_spawns`, never silently lost.
//! 3. Every live particle — including ones spawned this step —
//!    integrates once: gravity, damping, velocity-over-life,
//!    position, age. A particle whose age reaches its lifetime
//!    (in whole frames) is removed before the next step's spawn,
//!    so a particle lives exactly `lifetime_frames` steps.
//!
//! All sampling draws from one SplitMix64 stream seeded by the
//! spec, in spawn order, in a fixed draw order per particle
//! (shape offset, shape direction, speed, lifetime). No other
//! randomness exists in the crate.

use sha2::{Digest, Sha256};
use torogao_spine_compositor::{DrawItem, FrameGeometry};

use crate::spec::{ParticleSpec, ShapeGeometry, eval_keys};

/// Estate gravity constant (Unity's Physics.gravity Y), scaled
/// per spec by `gravity_modifier`.
pub const GRAVITY_Y: f32 = -9.81;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
    pub id: u64,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    /// Age in whole steps.
    pub age_frames: u64,
    /// Lifetime in whole steps (>= 1).
    pub lifetime_frames: u64,
}

/// SplitMix64 — the estate's seeded stream (same generator the
/// segments player uses for its shake offsets).
#[derive(Debug, Clone, Copy)]
struct Rng {
    state: u64,
}

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    /// Uniform in [-1, 1).
    fn next_bipolar(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }
}

pub struct ParticleWorld {
    spec: ParticleSpec,
    rng: Rng,
    frame: u64,
    particles: Vec<Particle>,
    next_id: u64,
    rate_acc: f64,
    pub dropped_spawns: u64,
    pub total_spawned: u64,
}

impl ParticleWorld {
    pub fn new(spec: ParticleSpec) -> ParticleWorld {
        let seed = spec.seed;
        ParticleWorld {
            spec,
            rng: Rng { state: seed },
            frame: 0,
            particles: Vec::new(),
            next_id: 0,
            rate_acc: 0.0,
            dropped_spawns: 0,
            total_spawned: 0,
        }
    }

    pub fn spec(&self) -> &ParticleSpec {
        &self.spec
    }
    /// Steps completed so far.
    pub fn frame(&self) -> u64 {
        self.frame
    }
    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }
    pub fn alive(&self) -> usize {
        self.particles.len()
    }
    /// True once a non-looping emitter's cycle is over and every
    /// particle has died. A looping world never finishes.
    pub fn finished(&self) -> bool {
        !self.spec.looping && self.frame >= self.spec.duration_frames && self.particles.is_empty()
    }

    fn cycle_frame(&self) -> u64 {
        if self.spec.looping {
            self.frame % self.spec.duration_frames
        } else {
            self.frame
        }
    }

    fn spawn_one(&mut self) {
        if self.particles.len() >= self.spec.max_particles as usize {
            self.dropped_spawns += 1;
            return;
        }
        let hz = self.spec.step_hz as f32;
        // Draw order is fixed: shape offset draws, direction
        // draws, speed, lifetime.
        let (offset, shape_dir) = self.sample_shape();
        let dir = self.apply_spread(shape_dir);
        let speed_range = self.spec.initial.speed;
        let speed = speed_range.sample(self.rng.next_f32());
        let life_range = self.spec.initial.lifetime_sec;
        let life_sec = life_range.sample(self.rng.next_f32());
        let lifetime_frames = ((life_sec * hz).round() as u64).max(1);
        let e = self.spec.emitter.position;
        let pos = [e[0] + offset[0], e[1] + offset[1], e[2] + offset[2]];
        self.particles.push(Particle {
            id: self.next_id,
            position: pos,
            velocity: [dir[0] * speed, dir[1] * speed, dir[2] * speed],
            age_frames: 0,
            lifetime_frames,
        });
        self.next_id += 1;
        self.total_spawned += 1;
    }

    /// Sample (spawn offset, emission direction) from the shape.
    fn sample_shape(&mut self) -> ([f32; 3], [f32; 3]) {
        let spec_dir = self.spec.shape.direction;
        let (offset, dir) = match self.spec.shape.geometry {
            ShapeGeometry::Point => ([0.0; 3], spec_dir),
            ShapeGeometry::Sphere { radius } | ShapeGeometry::Hemisphere { radius } => {
                // Uniform in the ball by rejection from the cube;
                // the draw count varies but the stream is the
                // same for every run of the same spec.
                let hemisphere =
                    matches!(self.spec.shape.geometry, ShapeGeometry::Hemisphere { .. });
                loop {
                    let p = [
                        self.rng.next_bipolar(),
                        self.rng.next_bipolar(),
                        self.rng.next_bipolar(),
                    ];
                    let r2 = p[0] * p[0] + p[1] * p[1] + p[2] * p[2];
                    if r2 > 1.0 || r2 == 0.0 {
                        continue;
                    }
                    let mut off = [p[0] * radius, p[1] * radius, p[2] * radius];
                    if hemisphere {
                        // Fold into the hemisphere the spec
                        // direction faces.
                        let dot =
                            off[0] * spec_dir[0] + off[1] * spec_dir[1] + off[2] * spec_dir[2];
                        if dot < 0.0 {
                            off = [-off[0], -off[1], -off[2]];
                        }
                    }
                    let len = (off[0] * off[0] + off[1] * off[1] + off[2] * off[2]).sqrt();
                    break (off, [off[0] / len, off[1] / len, off[2] / len]);
                }
            }
            ShapeGeometry::Circle { radius } => {
                let a = self.rng.next_f32() * std::f32::consts::TAU;
                let r = radius * self.rng.next_f32().sqrt();
                ([a.cos() * r, a.sin() * r, 0.0], spec_dir)
            }
            ShapeGeometry::Cone {
                angle_deg,
                radius,
                length,
            } => {
                // Along the axis: t in [0,1]; the disc radius
                // grows linearly from the apex, so the offset is
                // a true cone volume sample in the shape's local
                // frame (axis = +Y before direction mapping is
                // NOT applied — the cone axis IS the direction).
                let t = self.rng.next_f32();
                let a = self.rng.next_f32() * std::f32::consts::TAU;
                let disc_r = radius * t * self.rng.next_f32().sqrt();
                // Orthonormal basis around the axis.
                let axis = spec_dir;
                let helper = if axis[1].abs() < 0.9 {
                    [0.0, 1.0, 0.0]
                } else {
                    [1.0, 0.0, 0.0]
                };
                let u = norm(cross(axis, helper));
                let v = cross(axis, u);
                let along = length * t;
                let off = [
                    axis[0] * along + (u[0] * a.cos() + v[0] * a.sin()) * disc_r,
                    axis[1] * along + (u[1] * a.cos() + v[1] * a.sin()) * disc_r,
                    axis[2] * along + (u[2] * a.cos() + v[2] * a.sin()) * disc_r,
                ];
                // Direction: the axis tilted by up to angle_deg.
                let tilt = (angle_deg * self.rng.next_f32().sqrt()).to_radians();
                let dir = norm([
                    axis[0] + (u[0] * a.cos() + v[0] * a.sin()) * tilt.tan(),
                    axis[1] + (u[1] * a.cos() + v[1] * a.sin()) * tilt.tan(),
                    axis[2] + (u[2] * a.cos() + v[2] * a.sin()) * tilt.tan(),
                ]);
                (off, dir)
            }
            ShapeGeometry::Box { half_extents } => (
                [
                    self.rng.next_bipolar() * half_extents[0],
                    self.rng.next_bipolar() * half_extents[1],
                    self.rng.next_bipolar() * half_extents[2],
                ],
                spec_dir,
            ),
        };
        // random_position_amount jitter, scaled by shape extent.
        let amt = self.spec.shape.random_position_amount;
        if amt > 0.0 {
            let extent = match self.spec.shape.geometry {
                ShapeGeometry::Point => [0.0; 3],
                ShapeGeometry::Sphere { radius }
                | ShapeGeometry::Hemisphere { radius }
                | ShapeGeometry::Circle { radius } => [radius, radius, radius],
                ShapeGeometry::Cone { radius, length, .. } => [radius, length, radius],
                ShapeGeometry::Box { half_extents } => half_extents,
            };
            let off = [
                offset[0] + self.rng.next_bipolar() * extent[0] * amt,
                offset[1] + self.rng.next_bipolar() * extent[1] * amt,
                offset[2] + self.rng.next_bipolar() * extent[2] * amt,
            ];
            return (off, dir);
        }
        (offset, dir)
    }

    /// Apply the cone spread around the shape direction. A zero
    /// spread returns the direction untouched (and draws no RNG,
    /// keeping the stream aligned with the no-spread case).
    fn apply_spread(&mut self, dir: [f32; 3]) -> [f32; 3] {
        let spread = self.spec.shape.spread_deg;
        if spread == 0.0 {
            return dir;
        }
        let axis = self.spec.shape.direction;
        let a = self.rng.next_f32() * std::f32::consts::TAU;
        let tilt = (spread * self.rng.next_f32().sqrt()).to_radians();
        let helper = if axis[1].abs() < 0.9 {
            [0.0, 1.0, 0.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let u = norm(cross(axis, helper));
        let v = cross(axis, u);
        // Tilt the shape's own direction away from the axis by
        // up to `spread` degrees at azimuth `a`.
        norm([
            dir[0] + (u[0] * a.cos() + v[0] * a.sin()) * tilt.tan(),
            dir[1] + (u[1] * a.cos() + v[1] * a.sin()) * tilt.tan(),
            dir[2] + (u[2] * a.cos() + v[2] * a.sin()) * tilt.tan(),
        ])
    }

    /// Advance exactly one frame at the spec's step rate.
    pub fn step(&mut self) {
        let cycle = self.cycle_frame();
        let emitting = self.spec.looping || self.frame < self.spec.duration_frames;
        if emitting {
            let burst_count: u32 = self
                .spec
                .emitter
                .bursts
                .iter()
                .filter(|b| b.frame == cycle)
                .map(|b| b.count)
                .sum();
            for _ in 0..burst_count {
                self.spawn_one();
            }
            self.rate_acc += self.spec.emitter.rate_per_sec as f64 / self.spec.step_hz as f64;
            // The 1e-9 tolerance makes the accumulator agree
            // with the spec's exact arithmetic (10/s at 60 Hz
            // spawns on steps 6, 12, 18, ... — six additions of
            // the f64 nearest to 1/6 sum to 0.9999999999999999).
            // The operation sequence is fixed, so twin runs stay
            // byte-identical.
            while self.rate_acc >= 1.0 - 1e-9 {
                self.rate_acc -= 1.0;
                if self.rate_acc < 0.0 && self.rate_acc > -1e-6 {
                    self.rate_acc = 0.0;
                }
                self.spawn_one();
            }
        }
        let dt = 1.0 / self.spec.step_hz as f32;
        let gravity = GRAVITY_Y * self.spec.initial.gravity_modifier * dt;
        let damp = (1.0 - self.spec.initial.damping * dt).max(0.0);
        let vol = self.spec.velocity_over_life;
        for p in &mut self.particles {
            p.velocity[1] += gravity;
            p.velocity = [
                p.velocity[0] * damp,
                p.velocity[1] * damp,
                p.velocity[2] * damp,
            ];
            let (add, mult) = match vol {
                Some(v) => (v.add, v.speed_modifier),
                None => ([0.0; 3], 1.0),
            };
            p.position = [
                p.position[0] + (p.velocity[0] * mult + add[0]) * dt,
                p.position[1] + (p.velocity[1] * mult + add[1]) * dt,
                p.position[2] + (p.velocity[2] * mult + add[2]) * dt,
            ];
            p.age_frames += 1;
        }
        self.particles.retain(|p| p.age_frames < p.lifetime_frames);
        self.frame += 1;
    }

    /// Life fraction in [0, 1) for curve evaluation.
    fn life_t(p: &Particle) -> f32 {
        p.age_frames as f32 / p.lifetime_frames as f32
    }

    /// Current size (start size × size-over-life) for a particle.
    pub fn particle_size(&self, p: &Particle) -> f32 {
        let m = match &self.spec.size_over_life {
            Some(keys) => eval_keys(keys, Self::life_t(p), |a, b, f| a + (b - a) * f),
            None => 1.0,
        };
        self.spec.initial.size * m
    }

    /// Current RGBA (start colour × colour-over-life).
    pub fn particle_color(&self, p: &Particle) -> [f32; 4] {
        let base = self.spec.initial.color;
        match &self.spec.color_over_life {
            Some(c) => {
                let t = Self::life_t(p);
                let rgb = eval_keys(&c.color, t, |a, b, f| {
                    [
                        a[0] + (b[0] - a[0]) * f,
                        a[1] + (b[1] - a[1]) * f,
                        a[2] + (b[2] - a[2]) * f,
                    ]
                });
                let a = eval_keys(&c.alpha, t, |a, b, f| a + (b - a) * f);
                [
                    base[0] * rgb[0],
                    base[1] * rgb[1],
                    base[2] * rgb[2],
                    base[3] * a,
                ]
            }
            None => base,
        }
    }

    /// This frame's draw items, in spawn order, in the
    /// spine-compositor geometry form: one billboard quad per
    /// live particle (axis-aligned, centred on the particle's
    /// X/Y, edge = current size), the sprite's UV rect, and the
    /// current colour as the item's light colour.
    pub fn frame_geometry(&self) -> FrameGeometry {
        let mut items = Vec::with_capacity(self.particles.len());
        for (i, p) in self.particles.iter().enumerate() {
            let half = self.particle_size(p) / 2.0;
            let (x, y) = (p.position[0], p.position[1]);
            let [u0, v0, u1, v1] = self.spec.sprite.uv;
            items.push(DrawItem {
                slot: self.spec.name.clone(),
                slot_index: i,
                attachment: self.spec.sprite.name.clone(),
                region: Some(self.spec.sprite.name.clone()),
                vertices: vec![
                    [x - half, y - half],
                    [x + half, y - half],
                    [x + half, y + half],
                    [x - half, y + half],
                ],
                uvs: vec![[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
                indices: vec![0, 1, 2, 0, 2, 3],
                light: self.particle_color(p),
                dark: [0.0, 0.0, 0.0, 0.0],
                clip: None,
            });
        }
        FrameGeometry {
            items,
            clips: Vec::new(),
            events: Vec::new(),
        }
    }

    /// SHA-256 over the full simulation state (frame, RNG state,
    /// rate accumulator, and every particle's id / position /
    /// velocity / age / lifetime as bit patterns, in spawn
    /// order). Twin runs of one spec agree byte-for-byte.
    pub fn state_hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.frame.to_le_bytes());
        h.update(self.rng.state.to_le_bytes());
        h.update(self.rate_acc.to_bits().to_le_bytes());
        h.update(self.total_spawned.to_le_bytes());
        h.update(self.dropped_spawns.to_le_bytes());
        for p in &self.particles {
            h.update(p.id.to_le_bytes());
            for v in p.position.iter().chain(p.velocity.iter()) {
                h.update(v.to_bits().to_le_bytes());
            }
            h.update(p.age_frames.to_le_bytes());
            h.update(p.lifetime_frames.to_le_bytes());
        }
        format!("{:x}", h.finalize())
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len == 0.0 {
        return [0.0, 1.0, 0.0];
    }
    [v[0] / len, v[1] / len, v[2] / len]
}
