//! Procedurally synthesized starter clips: idle, walk, run.
//!
//! Clips are baked keyframes (30 fps) of per-bone euler rotations
//! plus a Hips height offset. Ground-contact discipline is by
//! construction and then *certified numerically* by the tests and
//! by `clip_min_foot_y`. The construction rules: leg swings are
//! rotations about the hip/knee X axes, which can only raise a
//! hanging foot (cos <= 1), never press it down; knee flexion is
//! one-signed (flex only), for the same reason; the Hips bob is
//! upward-only (`amp * (1 - cos) / 2 >= 0`) on top of a small
//! constant base lift that covers the blend dip of sole vertices
//! part-weighted to the shin; and the Foot bone counter-rotates
//! by the full accumulated leg swing, keeping the foot world-flat.
//! Forward is +Z, up is +Y; a positive X rotation swings a hanging
//! limb backward, so gait phases below are signed accordingly and
//! the certification gate — not the sign convention — is the proof.

use crate::math::Quat;
use crate::skeleton::*;
use crate::skin::Pose;

#[derive(Clone, Debug)]
pub struct Clip {
    pub name: &'static str,
    pub duration_s: f32,
    pub fps: f32,
    /// Baked frames: one Pose per frame, `frames = duration*fps + 1`
    /// with the last frame equal to the first (loop closure).
    pub frames: Vec<Pose>,
}

fn pose_at(bones: usize, set: &[(usize, (f32, f32, f32))], hips_y: f32) -> Pose {
    let mut p = Pose::rest(bones);
    for &(b, (x, y, z)) in set {
        p.rotations[b] = Quat::euler(x, y, z);
    }
    p.hips_offset = [0.0, hips_y, 0.0];
    p
}

const D: f32 = std::f32::consts::PI / 180.0;

fn bake(
    name: &'static str,
    duration_s: f32,
    fps: f32,
    bones: usize,
    f: impl Fn(f32) -> Pose,
) -> Clip {
    let steps = (duration_s * fps).round() as usize;
    let mut frames = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let phase = i as f32 / steps as f32; // 0..=1, loop-closed
        frames.push(f(phase));
    }
    let _ = bones;
    Clip {
        name,
        duration_s,
        fps,
        frames,
    }
}

/// Idle: 2.4 s breath loop — chest/spine sway, arm breath, head
/// counter-sway. Feet do not move; ground contact is trivially
/// preserved and still certified by the same gate as the gaits.
pub fn idle_clip(bones: usize) -> Clip {
    bake("idle", 2.4, 30.0, bones, |ph| {
        let s = (ph * std::f32::consts::TAU).sin();
        pose_at(
            bones,
            &[
                (SPINE, (0.0, 0.0, 0.8 * D * s)),
                (CHEST, (1.6 * D * s, 0.0, 1.2 * D * s)),
                (NECK, (0.0, 0.0, -0.8 * D * s)),
                (HEAD, (0.7 * D * s, 0.0, -0.6 * D * s)),
                (L_UPPER_ARM, (0.0, 0.0, 2.2 * D * s)),
                (R_UPPER_ARM, (0.0, 0.0, -2.2 * D * s)),
                (L_LOWER_ARM, (1.5 * D * s, 0.0, 0.0)),
                (R_LOWER_ARM, (1.5 * D * s, 0.0, 0.0)),
            ],
            0.0015 * (0.5 - 0.5 * (ph * std::f32::consts::TAU).cos()),
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn gait(
    name: &'static str,
    duration_s: f32,
    bones: usize,
    swing_deg: f32,
    knee_deg: f32,
    arm_deg: f32,
    bob: f32,
    foot_comp: f32,
    base_lift: f32,
) -> Clip {
    bake(name, duration_s, 30.0, bones, |ph| {
        let t = ph * std::f32::consts::TAU;
        let sl = t.sin();
        let sr = (t + std::f32::consts::PI).sin();
        // Knee flexes while its leg is in swing (moving forward =
        // negative X rotation phase), one-signed flex only.
        let kl = knee_deg * (0.5 - 0.5 * (t - 1.1).cos()).max(0.0) * (-sl).clamp(0.0, 1.0)
            + knee_deg * 0.35 * (-sl).clamp(0.0, 1.0);
        let kr = knee_deg
            * (0.5 - 0.5 * (t + std::f32::consts::PI - 1.1).cos()).max(0.0)
            * (-sr).clamp(0.0, 1.0)
            + knee_deg * 0.35 * (-sr).clamp(0.0, 1.0);
        let thigh_l = swing_deg * sl;
        let thigh_r = swing_deg * sr;
        pose_at(
            bones,
            &[
                (L_UPPER_LEG, (thigh_l * D, 0.0, 0.0)),
                (R_UPPER_LEG, (thigh_r * D, 0.0, 0.0)),
                (L_LOWER_LEG, (kl * D, 0.0, 0.0)),
                (R_LOWER_LEG, (kr * D, 0.0, 0.0)),
                (L_FOOT, (-(thigh_l + kl) * foot_comp * D, 0.0, 0.0)),
                (R_FOOT, (-(thigh_r + kr) * foot_comp * D, 0.0, 0.0)),
                (L_UPPER_ARM, (arm_deg * sr * D, 0.0, 3.0 * D)),
                (R_UPPER_ARM, (arm_deg * sl * D, 0.0, -3.0 * D)),
                (L_LOWER_ARM, (6.0 * D + 4.0 * D * sr, 0.0, 0.0)),
                (R_LOWER_ARM, (6.0 * D + 4.0 * D * sl, 0.0, 0.0)),
                (CHEST, (2.0 * D, 2.5 * D * sl, 0.0)),
                (HEAD, (-2.0 * D, -2.0 * D * sl, 0.0)),
            ],
            base_lift + bob * (0.5 - 0.5 * (2.0 * t).cos()),
        )
    })
}

/// Walk: 1.0 s cycle, 26° thigh swing, upward-only 12 mm bob.
/// Foot compensation is 1.0 (full): the foot stays world-flat, so
/// a sole vertex's height is exactly the ankle's height minus its
/// rest offset — and the ankle can only rise under X-axis leg
/// swings. Partial compensation measurably dipped toes 5.2 mm
/// below ground on the synthetic gate (2026-12-25 run), which is
/// why the factor is 1.0 and not a tuned fraction.
pub fn walk_clip(bones: usize) -> Clip {
    // base_lift 5 mm: blended sole vertices (part-weighted to the
    // shin) dip ~0.34 mm under knee flex (measured on the synthetic
    // gate, 2026-12-25); the lift keeps the certified margin an
    // order of magnitude above that blend dip.
    gait("walk", 1.0, bones, 26.0, 32.0, 20.0, 0.012, 1.0, 0.005)
}

/// Run: 0.72 s cycle, 42° thigh swing, 26 mm bob, 8 mm base lift.
pub fn run_clip(bones: usize) -> Clip {
    gait("run", 0.72, bones, 42.0, 55.0, 34.0, 0.026, 1.0, 0.008)
}

pub fn starter_clips(bones: usize) -> Vec<Clip> {
    vec![idle_clip(bones), walk_clip(bones), run_clip(bones)]
}

/// Certify a clip: skin the foot-region vertices (dominant weight
/// on Foot/Toes of either side) at every baked frame and return
/// the minimum world y seen. The gate is `>= -1e-4`.
pub fn clip_min_foot_y(
    clip: &Clip,
    skel: &crate::skeleton::Skeleton,
    skin: &crate::weights::SkinWeights,
    positions: &[[f32; 3]],
) -> f32 {
    let mut min_y = f32::INFINITY;
    let foot_dominant: Vec<usize> = (0..positions.len())
        .filter(|&i| {
            let mut best = 0usize;
            let mut best_w = 0.0f32;
            for k in 0..4 {
                if skin.weights[i][k] > best_w {
                    best_w = skin.weights[i][k];
                    best = skin.joints[i][k] as usize;
                }
            }
            matches!(best, L_FOOT | L_TOES | R_FOOT | R_TOES)
        })
        .collect();
    for frame in &clip.frames {
        let mats = crate::skin::skin_matrices(skel, frame);
        for &i in &foot_dominant {
            let p = crate::skin::skin_vertex(&mats, skin, i, positions[i]);
            if p[1] < min_y {
                min_y = p[1];
            }
        }
    }
    min_y
}
