//! Linear-blend skinning over the placed skeleton, used by the
//! pose battery and the clip ground-contact certification.
//! Poses are per-bone local rotations (quaternions) plus an
//! optional Hips translation offset, evaluated through the bone
//! hierarchy — the same math a glTF runtime applies.

use crate::math::{Mat4, Quat, V3};
use crate::skeleton::{Skeleton, parents};
use crate::weights::SkinWeights;

#[derive(Clone, Debug)]
pub struct Pose {
    /// Local rotation per bone (index-aligned with the skeleton).
    pub rotations: Vec<Quat>,
    /// Extra translation applied at the Hips bone (e.g. gait bob).
    pub hips_offset: V3,
}

impl Pose {
    pub fn rest(bone_count: usize) -> Pose {
        Pose {
            rotations: vec![Quat::IDENTITY; bone_count],
            hips_offset: [0.0; 3],
        }
    }
}

/// Global (model-space) bone matrices for a pose.
pub fn global_matrices(skel: &Skeleton, pose: &Pose) -> Vec<Mat4> {
    let par = parents();
    let n = skel.joints.len();
    let mut globals = vec![Mat4::IDENTITY; n];
    // Bones are stored parent-before-child, so one pass suffices.
    for b in 0..n {
        let local_t = match par[b] {
            None => skel.joints[b],
            Some(p) => crate::math::sub(skel.joints[b], skel.joints[p]),
        };
        let mut t = local_t;
        if b == crate::skeleton::HIPS {
            t = crate::math::add(t, pose.hips_offset);
        }
        let local = Mat4::translation(t).compose(Mat4::from_quat(pose.rotations[b]));
        globals[b] = match par[b] {
            None => local,
            Some(p) => globals[p].compose(local),
        };
    }
    globals
}

/// Skin matrices: global * inverse-bind. Rest pose is
/// translation-only, so the inverse bind matrix of bone b is
/// exactly `translation(-joint[b])`.
pub fn skin_matrices(skel: &Skeleton, pose: &Pose) -> Vec<Mat4> {
    global_matrices(skel, pose)
        .iter()
        .enumerate()
        .map(|(b, g)| g.compose(Mat4::translation(crate::math::scale(skel.joints[b], -1.0))))
        .collect()
}

pub fn skin_vertex(mats: &[Mat4], skin: &SkinWeights, i: usize, p: V3) -> V3 {
    let mut out = [0.0f32; 3];
    for k in 0..4 {
        let w = skin.weights[i][k];
        if w == 0.0 {
            continue;
        }
        let t = mats[skin.joints[i][k] as usize].transform_point(p);
        out[0] += w * t[0];
        out[1] += w * t[1];
        out[2] += w * t[2];
    }
    out
}

pub fn skin_all(mats: &[Mat4], skin: &SkinWeights, positions: &[V3]) -> Vec<V3> {
    positions
        .iter()
        .enumerate()
        .map(|(i, p)| skin_vertex(mats, skin, i, *p))
        .collect()
}
