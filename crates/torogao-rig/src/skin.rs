//! Weighted skinning: per-vertex bone influences blended over
//! the bone hierarchy's world transforms — the weighted-mesh
//! puppet medium's defining deformation mechanism.
//!
//! Contract (see also the crate-level evaluation contract):
//! - Bones are ordinary group nodes in the existing tree. FK is
//!   the existing absolute-transform accumulation; ride/IK are
//!   the existing constraints. There is no parallel skeleton.
//! - Bind pose: at `Evaluator::new`, the rest absolute matrix
//!   of every declared bone (parameters at defaults, no
//!   physics) is captured once, deterministically, and its
//!   inverse stored. A bone whose rest matrix is singular
//!   (authored zero scale) falls back to the identity inverse,
//!   which keeps evaluation total; such a bone contributes its
//!   raw absolute matrix as its skin matrix.
//! - Evaluation: for a skinned part, each vertex is
//!   `world_i = Σ_b w_ib · (abs_b · inv_bind_b) · (v_i + deform_i)`,
//!   where `abs_b` is the bone's final post-constraint absolute
//!   matrix for the frame, so ride/IK constraints move skinned
//!   vertices. Skin matrices are recomputed from the frame's
//!   absolute matrices on every `world_vertices` call — the
//!   blend is a pure function of the frame's inputs.
//! - The part node's own absolute matrix is NOT applied to
//!   skinned parts: skinned verts are authored in model/bind
//!   space. The part node still carries draw order, visibility
//!   and drawable state exactly as before.
//! - Parts without influences take the exact pre-skinning path
//!   (local verts + deform, transformed by the part's absolute
//!   matrix), byte-identical for every existing model.
//!
//! Import discipline (`crate::inp::parse_skinning`): per-vertex
//! influences are 1..=[`MAX_INFLUENCES_PER_VERTEX`], weights lie
//! in [0, 1] and sum to 1 within [`WEIGHT_SUM_TOLERANCE`] — no
//! silent renormalization. The cycle rule: a declared bone may
//! not be a skinned part's own node, nor a descendant of any
//! skinned part. The rule is global over the declaration (not
//! per part): a bone inside any skinned part's subtree has an
//! absolute transform that flows through that part's node, so
//! letting it drive any vertex would make skinning read a
//! transform the skinning layer conceptually owns, and two
//! skinned parts could then form a cycle through each other's
//! subtrees. Refusing the whole shape at import keeps the
//! evaluation order-free.

use std::ops::{Add, Mul};

use crate::math::{Mat4, Vec2};
use crate::model::BoneWeight;

/// Maximum influences per vertex (the medium's standard cap).
pub const MAX_INFLUENCES_PER_VERTEX: usize = 4;

/// Per-vertex weight-sum tolerance at import: |sum − 1| must
/// not exceed this; violations refuse, never renormalize.
pub const WEIGHT_SUM_TOLERANCE: f32 = 1e-4;

/// One bone's skin matrix for a frame: `abs · inv_bind`. At the
/// bind pose this is the identity (up to f32 round-off in the
/// inverse), so a skinned part at rest renders where it was
/// authored.
pub fn skin_matrix(absolute_bone: Mat4, inv_bind_bone: Mat4) -> Mat4 {
    absolute_bone.mul_mat(inv_bind_bone)
}

/// Blend one bind-space point over its influences.
/// `skin_matrices` is parallel to `bones` (declaration order);
/// each influence's bone arena index is resolved to its
/// declaration position by linear search — the bone count is
/// capped at import, so the search is bounded. An influence
/// naming an undeclared bone contributes nothing (import
/// refuses that shape; in-code declarations are the caller's
/// contract, mirroring the crate's other in-code fixtures).
pub fn blend_point(
    influences: &[BoneWeight],
    bones: &[usize],
    skin_matrices: &[Mat4],
    point: Vec2,
) -> Vec2 {
    let mut out = Vec2::ZERO;
    for influence in influences {
        if let Some(position) = bones.iter().position(|&b| b == influence.bone) {
            let moved = skin_matrices[position].transform_point2(point);
            out = out.add(moved.mul(influence.weight));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Vec3;

    #[test]
    fn skin_matrix_at_bind_is_identity() {
        let abs = Mat4::from_translation(Vec3::new(10.0, 20.0, 0.0))
            .mul_mat(Mat4::from_euler_xyz(Vec3::new(0.0, 0.0, 0.5)));
        let inv = abs.inverse().expect("invertible");
        let m = skin_matrix(abs, inv);
        let p = m.transform_point2(Vec2::new(3.0, 4.0));
        assert!(
            (p.x - 3.0).abs() < 1e-4 && (p.y - 4.0).abs() < 1e-4,
            "got {p:?}"
        );
    }

    #[test]
    fn blend_point_weights_sum_to_the_blend() {
        // Bone 7 at identity, bone 9 translated +10 in x; a
        // 50/50 vertex at the origin lands at x = 5.
        let bones = vec![7usize, 9];
        let mats = vec![
            Mat4::IDENTITY,
            Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)),
        ];
        let influences = vec![
            BoneWeight {
                bone: 7,
                weight: 0.5,
            },
            BoneWeight {
                bone: 9,
                weight: 0.5,
            },
        ];
        let p = blend_point(&influences, &bones, &mats, Vec2::ZERO);
        assert!((p.x - 5.0).abs() < 1e-6 && p.y.abs() < 1e-6, "got {p:?}");
    }
}
