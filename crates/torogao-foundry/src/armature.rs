//! Armature construction with Blender's bone frames.
//!
//! A Blender edit bone with roll 0 gets its armature-space frame
//! from `vec_roll_to_mat3_normalized`: the frame whose Y axis is
//! the bone direction, built by the closed form below. The glTF
//! exporter then maps the frame into glTF space as
//! `R_gl = C * R_blender` (positions by `C` on both sides), with
//! `C: (x, y, z) -> (x, z, -y)` — both facts fitted against the
//! Blender 5.3.0 oracle to <= 2e-7 over every bone the two
//! builders emit (73 bones) plus a 166-direction probe sweep.
//!
//! The near-(-Y) zone uses the same closed form evaluated through
//! the stable ratio `theta = (x^2 + z^2) / (1 - y)` (algebraically
//! identical, no cancellation); the exactly-(-Y) direction takes
//! Blender's fixed fallback frame. Blender's innermost Taylor
//! branch (directions within ~1e-3 rad of -Y but not on it) is not
//! reproduced — no bone either builder emits lands there (the eye
//! bones are exactly -Y and take the fallback).

use crate::geom::{Mat3, Quat, V3};

/// Blender (x,y,z) -> glTF (x,z,-y) as a rotation matrix.
pub fn c_mat() -> Mat3 {
    Mat3 {
        cols: [
            V3::new(1.0, 0.0, 0.0),
            V3::new(0.0, 0.0, -1.0),
            V3::new(0.0, 1.0, 0.0),
        ],
    }
}

pub fn bl_to_gl_point(v: &V3) -> V3 {
    V3::new(v.x(), v.z(), -v.y())
}

pub fn gl_to_bl_point(v: &V3) -> V3 {
    V3::new(v.x(), -v.z(), v.y())
}

/// Blender's roll-0 bone frame for a unit direction (Blender
/// space). Columns are the bone's X, Y, Z axes; Y is the direction.
pub fn bone_frame_bl(dir: &V3) -> Mat3 {
    let d = dir.normalized();
    let (x, y, z) = (d.x(), d.y(), d.z());
    let s = x * x + z * z;
    if y < 0.0 && s < 1e-7 {
        // Exactly (or indistinguishably) -Y: Blender's fallback.
        return Mat3 {
            cols: [V3::new(-1.0, 0.0, 0.0), d, V3::new(0.0, 0.0, 1.0)],
        };
    }
    let theta = if y >= 0.0 { 1.0 + y } else { s / (1.0 - y) };
    let xc = V3::new(1.0 - x * x / theta, -x, -x * z / theta);
    let zc = V3::new(-x * z / theta, -z, 1.0 - z * z / theta);
    Mat3 { cols: [xc, d, zc] }
}

#[derive(Clone, Debug)]
pub struct Bone {
    pub name: String,
    /// Head/tail in the builder's frame (Blender space, metres).
    pub head: V3,
    pub tail: V3,
    pub parent: Option<usize>,
}

/// A solved armature in glTF space: per-bone world matrices and
/// node-local TRS, in bone-table order.
pub struct SolvedArmature {
    /// World rotation per bone (glTF space).
    pub world_rot: Vec<Mat3>,
    /// World head position per bone (glTF space).
    pub world_pos: Vec<V3>,
    /// Node-local (translation, rotation) per bone (glTF space).
    pub local_trs: Vec<(V3, Quat)>,
}

/// Solve the armature: bone frames from head/tail, worlds by
/// hierarchy composition, locals against the parent's world.
pub fn solve(bones: &[Bone]) -> SolvedArmature {
    let c = c_mat();
    let mut world_rot = Vec::with_capacity(bones.len());
    let mut world_pos = Vec::with_capacity(bones.len());
    for b in bones {
        let dir_bl = b.tail - b.head;
        let frame_bl = bone_frame_bl(&dir_bl);
        // Exporter map: R_gl = C * R_bl (fitted, see module docs).
        let r_gl = c.mul_m(&frame_bl);
        world_rot.push(r_gl);
        world_pos.push(bl_to_gl_point(&b.head));
    }
    let mut local_trs = Vec::with_capacity(bones.len());
    for (i, b) in bones.iter().enumerate() {
        let (t, r) = match b.parent {
            None => (world_pos[i], Quat::from_mat3(&world_rot[i])),
            Some(p) => {
                let pinv = world_rot[p].inverted_rot();
                let local_r = pinv.mul_m(&world_rot[i]);
                let local_t = pinv.mul_v(&(world_pos[i] - world_pos[p]));
                (local_t, Quat::from_mat3(&local_r))
            }
        };
        local_trs.push((t, r));
    }
    SolvedArmature {
        world_rot,
        world_pos,
        local_trs,
    }
}

/// The skin joint order the Blender exporter emits: DFS pre-order
/// from the root bones, siblings sorted by name. Returns indices
/// into the bone table.
pub fn joints_order(bones: &[Bone]) -> Vec<usize> {
    fn children_of(bones: &[Bone], parent: Option<usize>) -> Vec<usize> {
        let mut idx: Vec<usize> = bones
            .iter()
            .enumerate()
            .filter(|(_, b)| b.parent == parent)
            .map(|(i, _)| i)
            .collect();
        idx.sort_by(|&a, &b| bones[a].name.cmp(&bones[b].name));
        idx
    }
    fn walk(bones: &[Bone], i: usize, out: &mut Vec<usize>) {
        out.push(i);
        for c in children_of(bones, Some(i)) {
            walk(bones, c, out);
        }
    }
    let mut out = Vec::with_capacity(bones.len());
    for r in children_of(bones, None) {
        walk(bones, r, &mut out);
    }
    out
}

/// Inverse bind matrices (column-major 4x4, glTF order) per joint,
/// in the given joint order: IBM = inverse of the joint's world
/// matrix (rotation + head position).
pub fn inverse_bind_matrices(solved: &SolvedArmature, order: &[usize]) -> Vec<[f64; 16]> {
    order
        .iter()
        .map(|&j| {
            let r = solved.world_rot[j].inverted_rot();
            let p = solved.world_pos[j];
            let t = -(r.mul_v(&p));
            // column-major: columns are (R col, 0), translation last
            let c = r.cols;
            [
                c[0].0[0], c[0].0[1], c[0].0[2], 0.0, //
                c[1].0[0], c[1].0[1], c[1].0[2], 0.0, //
                c[2].0[0], c[2].0[1], c[2].0[2], 0.0, //
                t.0[0], t.0[1], t.0[2], 1.0,
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_err(dir: [f64; 3], want_cols: [[f64; 3]; 3]) -> f64 {
        let f = bone_frame_bl(&V3(dir));
        let mut err = 0.0f64;
        for c in 0..3 {
            for r in 0..3 {
                err = err.max((f.cols[c].0[r] - want_cols[c][r]).abs());
            }
        }
        err
    }

    #[test]
    fn frame_controls_from_blender_probe() {
        // (direction, X col, Y col, Z col) captured from Blender
        // 5.3.0 edit bones (probe sweep, 2026-12-28).
        let cases: [([f64; 3], [[f64; 3]; 3]); 5] = [
            // +Z (the spine bones)
            (
                [0.0, 0.0, 1.0],
                [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]],
            ),
            // exactly -Y (the eye bones): fallback frame
            (
                [0.0, -1.0, 0.0],
                [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]],
            ),
            // LeftArm of the canonical rig
            (
                [-0.255189, 0.018228, -0.966719],
                [
                    [0.936045, 0.255189, -0.24228],
                    [-0.255189, 0.018228, -0.966719],
                    [-0.24228, 0.96672, 0.082183],
                ],
            ),
            // LeftToeBase: near -Y with x = 0
            (
                [0.0, -0.993126, -0.117047],
                [
                    [1.0, 0.0, 0.0],
                    [0.0, -0.993126, -0.117047],
                    [0.0, 0.117047, -0.993127],
                ],
            ),
            // LeftShoulder: +X
            (
                [1.0, 0.0, 0.0],
                [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            ),
        ];
        for (dir, want) in cases {
            // Constants above are rounded to 6 dp from the f32
            // probe dump; the full-precision fit (73 builder bones)
            // measured <= 2e-7. This test guards regressions, not
            // the fit itself.
            assert!(frame_err(dir, want) < 1e-4, "dir {dir:?}");
        }
    }
}
