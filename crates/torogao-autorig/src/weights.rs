//! Skin weights, CONSTRUCTED — never transferred.
//!
//! Rig-lessons L-157 failure mode (1) was a transfer operator that
//! reported success while writing nothing. This crate has no
//! transfer operator: every weight below is computed directly by
//! this function from segment geometry, and the census gate in
//! `census.rs` verifies coverage *by count* (every vertex weighted,
//! sums 1 ± 1e-3), never by an operation's success return.
//!
//! Failure mode (2) was nearest-surface correspondence across
//! rest-pose divergence (hand verts took thigh weights while
//! coverage read full). There is no surface correspondence here:
//! a vertex may only be weighted by bones in its own body region
//! (assigned from the mesh's own band/cluster analysis in
//! `skeleton.rs`), and within the region by deterministic
//! segment-capsule proximity — inverse-square falloff over the
//! distance to each bone's segment, top-4 influences, normalized.
//! A hand vertex is in the arm region; thigh bones are not in its
//! candidate set, so the L-157 assignment is impossible by
//! construction, not merely unlikely. The per-bone mass census
//! (both hand bones must carry mass — the exact L-157 tell) is
//! enforced as a gate in `census.rs`.
//!
//! Determinism: candidates are evaluated in fixed bone-index
//! order; the top-4 selection sorts by (weight desc, bone asc);
//! no hash maps, no RNG.

use crate::skeleton::{Region, Skeleton};

/// Candidate bone sets per region, in fixed index order.
/// Indices per `skeleton.rs`: 1 Hips, 2 Spine, 3 Chest, 4 Neck,
/// 5 Head, 6..9 left arm chain, 10..13 right arm chain,
/// 14..17 left leg chain, 18..21 right leg chain.
fn candidates(region: Region) -> &'static [usize] {
    match region {
        Region::Torso => &[1, 2, 3, 4],
        Region::Head => &[3, 4, 5],
        Region::ArmL => &[3, 6, 7, 8, 9],
        Region::ArmR => &[3, 10, 11, 12, 13],
        Region::LegL => &[1, 14, 15, 16, 17],
        Region::LegR => &[1, 18, 19, 20, 21],
    }
}

/// Capsule radius: a bone may only weight a vertex whose distance
/// to the bone's segment is at most this far. This bounds every
/// influence to the bone's neighbourhood — the pose battery's
/// locality check gates at exactly this radius plus margin.
pub const CAPSULE_RADIUS: f32 = 0.30;

/// Per-vertex skinning: (joint indices [u16;4], weights [f32;4]).
pub struct SkinWeights {
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
}

pub fn build_weights(skel: &Skeleton, positions: &[[f32; 3]]) -> SkinWeights {
    let mut joints = Vec::with_capacity(positions.len());
    let mut weights = Vec::with_capacity(positions.len());
    for (i, p) in positions.iter().enumerate() {
        let cands = candidates(skel.regions[i]);
        let mut scored: Vec<(usize, f32)> = cands
            .iter()
            .map(|&b| {
                let d = crate::math::segment_distance(*p, skel.joints[b], skel.segment_end[b]);
                (b, d)
            })
            .filter(|&(_, d)| d <= CAPSULE_RADIUS)
            .map(|(b, d)| (b, 1.0 / (d * d + 1e-6)))
            .collect();
        if scored.is_empty() {
            // Coverage is a hard guarantee: a vertex outside every
            // capsule in its region still takes its nearest bone.
            let mut best: Option<(usize, f32)> = None;
            for &b in cands {
                let d = crate::math::segment_distance(*p, skel.joints[b], skel.segment_end[b]);
                if best.is_none() || d < best.unwrap().1 {
                    best = Some((b, d));
                }
            }
            let (b, d) = best.unwrap();
            scored.push((b, 1.0 / (d * d + 1e-6)));
        }
        // Fixed order: weight descending, bone index ascending on ties.
        scored.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.0.cmp(&b.0))
        });
        scored.truncate(4);
        let sum: f32 = scored.iter().map(|s| s.1).sum();
        let mut j = [0u16; 4];
        let mut w = [0.0f32; 4];
        for (k, (b, raw)) in scored.iter().enumerate() {
            j[k] = *b as u16;
            w[k] = raw / sum;
        }
        joints.push(j);
        weights.push(w);
    }
    SkinWeights { joints, weights }
}
