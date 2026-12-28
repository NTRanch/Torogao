//! The software renderer: draws the simulation's particles into a
//! fixed frame and hashes the pixels — the renderer's proof is
//! data, not pictures.
//!
//! Camera of record: orthographic, 256x256 RGBA pixels, world
//! window [-16, 16] on X and Y (Effekseer effects are authored
//! around the origin at roughly this scale, scaled by the effect's
//! magnification), looking down -Z with Y up; particles paint in
//! ascending Z (painter's algorithm, stable order). Background is
//! opaque black.
//!
//! Sprite nodes draw as textured-less quads: the node's sprite
//! corners (or the unit quad when the node carries none), scaled by
//! the instance scale, rotated about Z by the instance rotation,
//! filled with the instance tint. Textures live outside the
//! `.efkefc` (stage 2's companion territory), so the tint is the
//! node's all-type color sampled at spawn. Ribbon, ring, track and
//! model instances draw as 3x3 point blocks at their positions —
//! their strip/mesh geometry is likewise stage-2 territory; the
//! stage-1 scope line is named in the programme account.
//!
//! Blending: alpha blend 1 (Add) composites additively; every other
//! mode uses standard alpha-over. Frame hash = the crate's FNV-1a
//! over the RGBA buffer; the render chain folds each frame hash in
//! order, so the chain identifies the whole sequence.
#![forbid(unsafe_code)]

use crate::fnv1a64;
use crate::nodes::DecodedEffect;
use crate::nodes::NodeKind;
use crate::sim::{Particle, Sim};

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 256;
/// Half-extent of the orthographic world window, in effect units.
pub const WORLD_HALF: f32 = 16.0;

pub struct RenderOutcome {
    pub frame_hashes: Vec<String>,
    pub chain_hash: String,
    pub max_particles: usize,
    pub total_spawned: usize,
}

fn to_pixel(x: f32, y: f32) -> (f32, f32) {
    let px = (x / WORLD_HALF * 0.5 + 0.5) * WIDTH as f32;
    let py = (0.5 - y / WORLD_HALF * 0.5) * HEIGHT as f32;
    (px, py)
}

fn blend(buf: &mut [u8], idx: usize, color: [u8; 4], additive: bool) {
    let a = u32::from(color[3]);
    if additive {
        for c in 0..3 {
            let add = u32::from(color[c]) * a / 255;
            buf[idx + c] = (u32::from(buf[idx + c]) + add).min(255) as u8;
        }
    } else {
        for c in 0..3 {
            buf[idx + c] =
                ((u32::from(color[c]) * a + u32::from(buf[idx + c]) * (255 - a)) / 255) as u8;
        }
        buf[idx + 3] = 255;
    }
}

fn plot(buf: &mut [u8], x: i32, y: i32, color: [u8; 4], additive: bool) {
    if x < 0 || y < 0 || x >= WIDTH as i32 || y >= HEIGHT as i32 {
        return;
    }
    let idx = ((y as usize) * WIDTH + x as usize) * 4;
    blend(buf, idx, color, additive);
}

/// Fill a convex quad by scanline over its pixel-space corners.
fn fill_quad(buf: &mut [u8], corners: [(f32, f32); 4], color: [u8; 4], additive: bool) {
    let min_y = corners.iter().map(|c| c.1).fold(f32::MAX, f32::min);
    let max_y = corners.iter().map(|c| c.1).fold(f32::MIN, f32::max);
    let y0 = (min_y.floor() as i32).max(0);
    let y1 = (max_y.ceil() as i32).min(HEIGHT as i32 - 1);
    // Two triangles: (ll, lr, ur) and (ll, ur, ul) in corner order
    // 0=ll, 1=lr, 2=ul, 3=ur as stored on disk.
    let tris = [(0, 1, 3), (0, 3, 2)];
    for y in y0..=y1 {
        let cy = y as f32 + 0.5;
        for &(a, b, c) in &tris {
            let (x1, y1_) = corners[a];
            let (x2, y2_) = corners[b];
            let (x3, y3_) = corners[c];
            let d = (y2_ - y3_) * (x1 - x3) + (x3 - x2) * (y1_ - y3_);
            if d.abs() < f32::EPSILON {
                continue;
            }
            // Scan the triangle's x-range on this scanline via
            // barycentric coverage of pixel centers is O(w*h); the
            // quads are small, so walk the bounding box instead.
            let min_x = x1.min(x2).min(x3);
            let max_x = x1.max(x2).max(x3);
            let xa = (min_x.floor() as i32).max(0);
            let xb = (max_x.ceil() as i32).min(WIDTH as i32 - 1);
            for x in xa..=xb {
                let cx = x as f32 + 0.5;
                let w1 = ((y2_ - y3_) * (cx - x3) + (x3 - x2) * (cy - y3_)) / d;
                let w2 = ((y3_ - y1_) * (cx - x3) + (x1 - x3) * (cy - y3_)) / d;
                let w3 = 1.0 - w1 - w2;
                if w1 >= 0.0 && w2 >= 0.0 && w3 >= 0.0 {
                    plot(buf, x, y, color, additive);
                }
            }
        }
    }
}

/// Render one frame of particle state into a fresh buffer.
pub fn render_frame(sim: &Sim) -> Vec<u8> {
    let mut buf = vec![0u8; WIDTH * HEIGHT * 4];
    for i in 0..WIDTH * HEIGHT {
        buf[i * 4 + 3] = 255;
    }
    let mut order: Vec<&Particle> = sim.particles.iter().collect();
    order.sort_by(|a, b| a.pos[2].total_cmp(&b.pos[2]));
    for p in order {
        let e = &sim.emitters[p.emitter];
        let additive = e.alpha_blend == 1;
        match e.kind {
            NodeKind::Sprite => {
                let unit = [[-0.5, -0.5], [0.5, -0.5], [-0.5, 0.5], [0.5, 0.5]];
                let corners = e.sprite_corners.unwrap_or(unit);
                let (cos, sin) = (p.rot_z.cos(), p.rot_z.sin());
                let mut px = [(0.0f32, 0.0f32); 4];
                for (i, c) in corners.iter().enumerate() {
                    let lx = c[0] * p.scale[0];
                    let ly = c[1] * p.scale[1];
                    let wx = p.pos[0] + lx * cos - ly * sin;
                    let wy = p.pos[1] + lx * sin + ly * cos;
                    px[i] = to_pixel(wx, wy);
                }
                fill_quad(&mut buf, px, p.color, additive);
            }
            _ => {
                let (cx, cy) = to_pixel(p.pos[0], p.pos[1]);
                let (cx, cy) = (cx as i32, cy as i32);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        plot(&mut buf, cx + dx, cy + dy, p.color, additive);
                    }
                }
            }
        }
    }
    buf
}

/// Run the simulation for `frames` frames, hashing every frame.
/// The seed is FNV-1a over the primary BIN_ body, folded with the
/// effect's own default random seed when it carries one — a pure
/// function of the file bytes, so twin runs agree byte-for-byte.
pub fn render_effect(fx: &DecodedEffect, body: &[u8], frames: u32) -> RenderOutcome {
    let mut seed = fnv1a64(body);
    if fx.seed >= 0 {
        seed ^= fx.seed as u64;
    }
    let mut sim = Sim::new(fx, seed);
    let mut chain: u64 = 0xcbf2_9ce4_8422_2325;
    let mut frame_hashes = Vec::new();
    let mut max_particles = 0usize;
    for _ in 0..frames {
        sim.step();
        max_particles = max_particles.max(sim.particles.len());
        let buf = render_frame(&sim);
        let h = fnv1a64(&buf);
        frame_hashes.push(format!("{h:016x}"));
        chain ^= h;
        chain = chain.wrapping_mul(0x0000_0100_0000_01b3);
        chain ^= chain >> 29;
    }
    RenderOutcome {
        frame_hashes,
        chain_hash: format!("{chain:016x}"),
        max_particles,
        total_spawned: sim.spawned_total,
    }
}
