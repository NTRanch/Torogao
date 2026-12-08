//! S3 — weight transfer.
//!
//! Skin weights move from the canonical base to the conformed
//! mesh through a correspondence that carries its geometry hash
//! (Wrap W-5): the correspondence records the hash of the base
//! geometry it was derived from, and building one against a
//! different hash refuses. Transfer itself is nearest-vertex —
//! the conformed mesh shares the base's topology disposition
//! (S1 conform-by-default), so nearest-vertex correspondence is
//! the contract's anchor-set form, and its quality is measured
//! per joint (weight-mass deltas) and ultimately by the A10.1
//! battery, never assumed.

use serde::Serialize;

use crate::error::{MeshfitError, Result};
use crate::geom::PrimitiveData;
use crate::hash::geometry_hash;
use crate::spatial::PointGrid;

/// A base→target vertex correspondence, hash-bound on both ends.
#[derive(Debug, Clone, Serialize)]
pub struct Correspondence {
    /// W-5 hash of the base part's geometry.
    pub base_geometry_hash: String,
    /// Hash of the target part's geometry.
    pub target_geometry_hash: String,
    /// For each target vertex, the index of its nearest base
    /// vertex. (Not serialized into manifests — it is large; the
    /// hashes are the manifest-level identity.)
    #[serde(skip)]
    pub nearest_base_vertex: Vec<u32>,
}

/// Build the correspondence from a base part to a target part.
///
/// Refuses when the base part's actual geometry hash differs
/// from `expected_base_hash` — the set was authored against
/// other geometry (W-5's stale-state failure, priced in the
/// Wrap study at 15–18 mm of anchor error for a 0.46 mm global
/// mean: exactly the failure this check exists to catch).
pub fn build_correspondence(
    base: &PrimitiveData,
    target: &PrimitiveData,
    expected_base_hash: &str,
) -> Result<Correspondence> {
    let base_hash = geometry_hash(&base.positions, &base.indices);
    if base_hash != expected_base_hash {
        return Err(MeshfitError::CorrespondenceHashMismatch {
            expected: expected_base_hash.to_string(),
            actual: base_hash,
        });
    }
    let grid = PointGrid::new(&base.positions);
    let nearest_base_vertex = target
        .positions
        .iter()
        .map(|position| grid.nearest(*position).0)
        .collect();
    Ok(Correspondence {
        base_geometry_hash: base_hash,
        target_geometry_hash: geometry_hash(&target.positions, &target.indices),
        nearest_base_vertex,
    })
}

/// Per-joint weight-mass comparison between base and target.
#[derive(Debug, Clone, Serialize)]
pub struct JointMassDelta {
    /// Joint index (skin order).
    pub joint: u16,
    /// Total weight mass on this joint in the base.
    pub base_mass: f32,
    /// Total weight mass on this joint after transfer.
    pub target_mass: f32,
    /// |target − base|.
    pub delta: f32,
}

/// Transferred skinning for the target part.
#[derive(Debug, Clone)]
pub struct TransferResult {
    /// JOINTS_0 rows for the target, parallel to its vertices.
    pub joints: Vec<[u16; 4]>,
    /// WEIGHTS_0 rows for the target, normalized to sum 1.
    pub weights: Vec<[f32; 4]>,
    /// Per-joint mass deltas vs the base (the S3 measurement).
    pub mass_deltas: Vec<JointMassDelta>,
}

/// Transfer the base part's skin weights through the
/// correspondence. Refuses when the base part is unskinned or a
/// base vertex row carries zero total weight (a corrupt base —
/// the transfer would invent skinning).
pub fn transfer_weights(
    base: &PrimitiveData,
    correspondence: &Correspondence,
) -> Result<TransferResult> {
    let base_joints = base
        .joints
        .as_ref()
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "base part has no JOINTS_0".to_string(),
        })?;
    let base_weights = base
        .weights
        .as_ref()
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "base part has no WEIGHTS_0".to_string(),
        })?;
    if correspondence.base_geometry_hash != geometry_hash(&base.positions, &base.indices) {
        return Err(MeshfitError::CorrespondenceHashMismatch {
            expected: correspondence.base_geometry_hash.clone(),
            actual: geometry_hash(&base.positions, &base.indices),
        });
    }
    let mut joints = Vec::with_capacity(correspondence.nearest_base_vertex.len());
    let mut weights = Vec::with_capacity(correspondence.nearest_base_vertex.len());
    for nearest in &correspondence.nearest_base_vertex {
        let source = *nearest as usize;
        let row = base_weights[source];
        let sum: f32 = row.iter().sum();
        if sum <= 0.0 {
            return Err(MeshfitError::GlbStructure {
                detail: format!("base vertex {source} carries zero total skin weight"),
            });
        }
        joints.push(base_joints[source]);
        weights.push([row[0] / sum, row[1] / sum, row[2] / sum, row[3] / sum]);
    }
    let mass_deltas = mass_deltas_for(base_joints, base_weights, &joints, &weights);
    Ok(TransferResult {
        joints,
        weights,
        mass_deltas,
    })
}

/// Per-joint mass deltas between a base row set and a target
/// row set. Factored out of [`transfer_weights`] so S3b can
/// rebuild a [`TransferResult`] from refined rows with the
/// same accounting.
pub fn mass_deltas_for(
    base_joints: &[[u16; 4]],
    base_weights: &[[f32; 4]],
    joints: &[[u16; 4]],
    weights: &[[f32; 4]],
) -> Vec<JointMassDelta> {
    let joint_count = (base_joints
        .iter()
        .chain(joints.iter())
        .flat_map(|row| row.iter())
        .max()
        .copied()
        .unwrap_or(0) as usize)
        + 1;
    let mut base_mass = vec![0.0f32; joint_count];
    let mut target_mass = vec![0.0f32; joint_count];
    for (row_joints, row_weights) in base_joints.iter().zip(base_weights.iter()) {
        for (joint, weight) in row_joints.iter().zip(row_weights.iter()) {
            base_mass[*joint as usize] += weight;
        }
    }
    for (row_joints, row_weights) in joints.iter().zip(weights.iter()) {
        for (joint, weight) in row_joints.iter().zip(row_weights.iter()) {
            target_mass[*joint as usize] += weight;
        }
    }
    (0..joint_count)
        .map(|joint| JointMassDelta {
            joint: joint as u16,
            base_mass: base_mass[joint],
            target_mass: target_mass[joint],
            delta: (target_mass[joint] - base_mass[joint]).abs(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(positions: Vec<[f32; 3]>, skinned: bool) -> PrimitiveData {
        let count = positions.len();
        PrimitiveData {
            positions,
            normals: None,
            uvs: None,
            indices: vec![0, 1, 2],
            joints: if skinned {
                Some(vec![[0, 1, 0, 0]; count])
            } else {
                None
            },
            weights: if skinned {
                Some(vec![[0.75, 0.25, 0.0, 0.0]; count])
            } else {
                None
            },
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        }
    }

    #[test]
    fn transfer_copies_and_normalizes() {
        let base = part(
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            true,
        );
        let target = part(
            vec![[0.1, 0.0, 0.0], [0.9, 0.1, 0.0], [0.0, 0.9, 0.0]],
            false,
        );
        let hash = geometry_hash(&base.positions, &base.indices);
        let correspondence = build_correspondence(&base, &target, &hash).expect("correspondence");
        let result = transfer_weights(&base, &correspondence).expect("transfer");
        assert_eq!(result.weights.len(), 3);
        for row in &result.weights {
            assert!((row.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        }
        // Identical weight distribution: mass deltas are zero.
        assert!(result.mass_deltas.iter().all(|row| row.delta < 1e-5));
    }

    #[test]
    fn stale_hash_refuses() {
        let base = part(
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            true,
        );
        let target = part(
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            false,
        );
        assert!(matches!(
            build_correspondence(&base, &target, "sha256:stale"),
            Err(MeshfitError::CorrespondenceHashMismatch { .. })
        ));
    }
}
