//! The deterministic particle simulation: the stage-1 successor of
//! the `play` stepper.
//!
//! Steps a decoded effect (`nodes::DecodedEffect`) at a fixed 60 Hz.
//! Every random range in the node tree is sampled from one SplitMix64
//! stream seeded from the effect's own bytes (FNV-1a of the canonical
//! header plus the payload hash E1 already computes), so a twin run
//! reproduces every frame byte-for-byte. No clock, no map iteration.
//!
//! Stated model (a simplification of the upstream instance system,
//! chosen for determinism and named here so the frame hashes have a
//! precise meaning):
//! - The tree is flattened pre-order. Each non-root node is an
//!   emitter anchored at the sum of its ancestors' translation
//!   anchors plus its own (hierarchy composes positions; instances
//!   are not individually parented).
//! - An emitter starts at frame `round(gen_offset)` and spawns one
//!   instance per generation tick; the gap to the next tick is a
//!   fresh sample of the generation interval (clamped to >= 1
//!   frame). Live instances of a node are capped at its
//!   MaxGeneration.
//! - An instance samples, in a fixed order: life, spawn offset (from
//!   the generation location), velocity and acceleration (PVA
//!   translation; zero otherwise), scale, tint, and z-rotation.
//!   Per frame it ages, integrates velocity then position, and dies
//!   when its age reaches its life.
//! - Spawning happens at the start of a frame, integration after;
//!   the renderer draws the post-integration state.
#![forbid(unsafe_code)]

use crate::nodes::{
    AllColor, DecodedEffect, GenLocation, Node, NodeKind, RandF, RandI, RandV3, Rotation, Scaling,
    Translation,
};

/// SplitMix64: a small deterministic PRNG (Stafford's mix13
/// constants), adequate for sampling parameter ranges.
#[derive(Debug, Clone)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng { state: seed }
    }
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range_f(&mut self, r: RandF) -> f32 {
        r.min + (r.max - r.min) * self.unit()
    }
    pub fn range_i(&mut self, r: RandI) -> i32 {
        if r.max <= r.min {
            return r.min;
        }
        let span = (r.max - r.min) as u64;
        r.min + (self.next_u64() % span) as i32
    }
    pub fn range_v3(&mut self, r: RandV3) -> [f32; 3] {
        [
            self.range_f(RandF {
                min: r.min[0],
                max: r.max[0],
            }),
            self.range_f(RandF {
                min: r.min[1],
                max: r.max[1],
            }),
            self.range_f(RandF {
                min: r.min[2],
                max: r.max[2],
            }),
        ]
    }
    fn range_channel(&mut self, min: u8, max: u8) -> u8 {
        if max <= min {
            return min;
        }
        min + (self.next_u64() % u64::from(max - min)) as u8
    }
    pub fn color(&mut self, c: &AllColor) -> [u8; 4] {
        match c {
            AllColor::Fixed(v) => *v,
            AllColor::Random { min, max } => [
                self.range_channel(min[0], max[0]),
                self.range_channel(min[1], max[1]),
                self.range_channel(min[2], max[2]),
                self.range_channel(min[3], max[3]),
            ],
            AllColor::Easing {
                start_min,
                start_max,
                ..
            } => [
                self.range_channel(start_min[0], start_max[0]),
                self.range_channel(start_min[1], start_max[1]),
                self.range_channel(start_min[2], start_max[2]),
                self.range_channel(start_min[3], start_max[3]),
            ],
            AllColor::Other => [255, 255, 255, 255],
        }
    }
}

/// One emitter: a node plus its composed world anchor.
#[derive(Debug, Clone)]
pub struct Emitter {
    pub node_index: usize,
    pub kind: NodeKind,
    pub anchor: [f32; 3],
    pub max_generation: i32,
    pub life: RandI,
    pub gen_interval: RandF,
    pub translation: Translation,
    pub rotation: Rotation,
    pub scaling: Scaling,
    pub location: GenLocation,
    pub alpha_blend: i32,
    pub all_color: AllColor,
    pub sprite_corners: Option<[[f32; 2]; 4]>,
    pub next_spawn: i32,
    pub gap: i32,
}

/// One live particle instance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
    pub emitter: usize,
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    pub acc: [f32; 3],
    pub scale: [f32; 3],
    pub rot_z: f32,
    pub color: [u8; 4],
    pub age: u32,
    pub life: u32,
}

fn flatten(node: &Node, anchor: [f32; 3], out: &mut Vec<Emitter>, rng: &mut Rng) {
    for child in &node.children {
        let a = child.translation.anchor();
        let composed = [anchor[0] + a[0], anchor[1] + a[1], anchor[2] + a[2]];
        let offset = rng.range_f(child.gen_offset).round() as i32;
        out.push(Emitter {
            node_index: out.len(),
            kind: child.kind,
            anchor: composed,
            max_generation: child.max_generation,
            life: child.life,
            gen_interval: child.gen_interval,
            translation: child.translation,
            rotation: child.rotation,
            scaling: child.scaling,
            location: child.location,
            alpha_blend: child.alpha_blend,
            all_color: child.all_color,
            sprite_corners: child.sprite_corners,
            next_spawn: offset.max(0),
            gap: 0,
        });
        flatten(child, composed, out, rng);
    }
}

/// The simulation state for one effect.
#[derive(Debug)]
pub struct Sim {
    pub emitters: Vec<Emitter>,
    pub particles: Vec<Particle>,
    pub spawned_total: usize,
    rng: Rng,
    frame: i32,
}

impl Sim {
    pub fn new(fx: &DecodedEffect, seed: u64) -> Sim {
        let mut rng = Rng::new(seed);
        let mut emitters = Vec::new();
        flatten(&fx.root, [0.0; 3], &mut emitters, &mut rng);
        Sim {
            emitters,
            particles: Vec::new(),
            spawned_total: 0,
            rng,
            frame: 0,
        }
    }

    fn spawn_offset(&mut self, loc: &GenLocation) -> [f32; 3] {
        match loc {
            GenLocation::Point(p) => self.rng.range_v3(*p),
            GenLocation::Sphere {
                radius,
                rot_x,
                rot_y,
            } => {
                let rad = self.rng.range_f(*radius);
                let polar = self.rng.range_f(*rot_x);
                let azim = self.rng.range_f(*rot_y);
                [
                    rad * polar.sin() * azim.cos(),
                    rad * polar.cos(),
                    rad * polar.sin() * azim.sin(),
                ]
            }
            GenLocation::Circle {
                radius,
                angle_start,
                angle_end,
                ..
            } => {
                let rad = self.rng.range_f(*radius);
                let (a0, a1) = (angle_start.min, angle_end.max);
                let ang = a0 + (a1 - a0) * self.rng.unit();
                [rad * ang.cos(), rad * ang.sin(), 0.0]
            }
            GenLocation::Line { start, end, .. } => {
                let s = self.rng.range_v3(*start);
                let e = self.rng.range_v3(*end);
                let t = self.rng.unit();
                [
                    s[0] + (e[0] - s[0]) * t,
                    s[1] + (e[1] - s[1]) * t,
                    s[2] + (e[2] - s[2]) * t,
                ]
            }
            GenLocation::Model(_) | GenLocation::Other => [0.0; 3],
        }
    }

    fn spawn(&mut self, emitter_idx: usize) {
        let (life_r, loc, trans, scal, rot, color_p, anchor) = {
            let e = &self.emitters[emitter_idx];
            (
                e.life,
                e.location,
                e.translation,
                e.scaling,
                e.rotation,
                e.all_color,
                e.anchor,
            )
        };
        let life = self.rng.range_i(life_r).max(1) as u32;
        let off = self.spawn_offset(&loc);
        let (vel, acc) = match trans {
            Translation::Pva { vel, acc, .. } => (self.rng.range_v3(vel), self.rng.range_v3(acc)),
            _ => ([0.0; 3], [0.0; 3]),
        };
        let scale = match scal {
            Scaling::Fixed(v) => v,
            Scaling::Pva { loc, .. } => self.rng.range_v3(loc),
            Scaling::Easing { start, .. } => self.rng.range_v3(start),
            Scaling::SinglePva { pos, .. } => {
                let v = self.rng.range_f(pos);
                [v, v, v]
            }
            Scaling::SingleEasing { start, .. } => {
                let v = self.rng.range_f(start);
                [v, v, v]
            }
            Scaling::Other => [1.0, 1.0, 1.0],
        };
        let rot_z = match rot {
            Rotation::Fixed(v) => v[2],
            Rotation::Pva { loc, .. } => self.rng.range_v3(loc)[2],
            Rotation::Easing { start, .. } => self.rng.range_v3(start)[2],
            Rotation::Other => 0.0,
        };
        let color = self.rng.color(&color_p);
        self.particles.push(Particle {
            emitter: emitter_idx,
            pos: [anchor[0] + off[0], anchor[1] + off[1], anchor[2] + off[2]],
            vel,
            acc,
            scale,
            rot_z,
            color,
            age: 0,
            life,
        });
        self.spawned_total += 1;
    }

    /// Advance one frame: spawn due instances, then integrate.
    pub fn step(&mut self) {
        let frame = self.frame;
        for idx in 0..self.emitters.len() {
            if self.emitters[idx].max_generation <= 0 {
                continue;
            }
            if frame < self.emitters[idx].next_spawn {
                continue;
            }
            let alive = self.particles.iter().filter(|p| p.emitter == idx).count();
            if (alive as i32) < self.emitters[idx].max_generation {
                self.spawn(idx);
            }
            let gap = self.rng.range_f(self.emitters[idx].gen_interval).round() as i32;
            self.emitters[idx].next_spawn = frame + gap.max(1);
        }
        for p in &mut self.particles {
            p.age += 1;
            p.vel[0] += p.acc[0];
            p.vel[1] += p.acc[1];
            p.vel[2] += p.acc[2];
            p.pos[0] += p.vel[0];
            p.pos[1] += p.vel[1];
            p.pos[2] += p.vel[2];
        }
        self.particles.retain(|p| p.age < p.life);
        self.frame += 1;
    }
}
