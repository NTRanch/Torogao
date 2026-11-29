//! Per-character target sets (Phase 2, Owner ruling
//! 2026-11-29 14:54 PT, decision walk #2 item 2).
//!
//! The fitting destination is the character's OWN rig census —
//! her joint set in her name space, her morph set by name, per
//! part — taken from the admitted rig itself and bound to its
//! S0 freeze hash (W-5 style: a target set authored against
//! other geometry is never reused silently). The canonical
//! 65-joint / 28-morph set remains the compiled default for a
//! character with no admitted rig, and only there.
//! Fit-to-canonical-and-retarget is rejected by the ruling:
//! retarget losses land on identity (27 of Lana's 55 morph
//! instances have no canonical counterpart).
//!
//! This module is the census and the contract. S2/S4/M4 read
//! their expectations from here when a rig-derived set exists.

use std::collections::HashMap;

use serde::Serialize;

use crate::census::FrozenInput;
use crate::error::{MeshfitError, Result};
use crate::geom;
use crate::morphs::CANONICAL_EXPRESSIONS;
use crate::skeleton::CANONICAL_JOINTS;

/// One joint of the target skeleton, in skin order.
#[derive(Debug, Clone, Serialize)]
pub struct TargetJoint {
    /// Joint name, verbatim from the rig (name space included —
    /// e.g. `mixamorig:Hips`; the name space is part of the set).
    pub name: String,
    /// Index of the parent joint within this set, when the
    /// joint's nearest joint ancestor exists.
    pub parent: Option<usize>,
    /// World-space joint position in the rig's bind pose.
    pub world_position: [f32; 3],
    /// Joint height as a fraction of the rig's total height.
    pub height_fraction: f32,
}

/// One part's morph census.
#[derive(Debug, Clone, Serialize)]
pub struct TargetMorphPart {
    /// Part name, matching the S0 census exactly.
    pub part: String,
    /// Morph target names in document order.
    pub names: Vec<String>,
}

/// A character's fitting target: skeleton + morph census +
/// proportions, hash-bound to the rig it was measured on.
#[derive(Debug, Clone, Serialize)]
pub struct TargetSet {
    /// Human label: the rig's source name, or the compiled
    /// default's name.
    pub name: String,
    /// S0 freeze SHA-256 of the rig this set was measured from
    /// (empty for the compiled canonical default, which is
    /// measured from the estate base at Phase 1 build time and
    /// pinned in `skeleton`/`morphs` constants instead).
    pub source_sha256: String,
    /// True when `joints` carry measured bind-pose positions
    /// (rig-derived sets); the canonical default places joints
    /// by ratio at fit time, so its positions are placeholders.
    pub positions_measured: bool,
    /// The common joint-name prefix (`mixamorig:`), when every
    /// joint shares one. Recorded because downstream consumers
    /// (battery bone maps, landmark matching) must translate
    /// between name spaces explicitly, never by assumption.
    pub joint_name_prefix: Option<String>,
    /// Joints in skin order.
    pub joints: Vec<TargetJoint>,
    /// Per-part morph census, in document order.
    pub morph_parts: Vec<TargetMorphPart>,
    /// Total height in rig units (Y extent over all parts).
    pub height: f32,
    /// Union bounds minimum over all parts, in rig space. The
    /// skeleton placement maps bind positions rigidly from
    /// this origin, so it is part of the set's measured state.
    pub bounds_min: [f32; 3],
}

impl TargetSet {
    /// Measure the target set from an admitted rig's frozen
    /// intake. Refuses: a rig with no skin, duplicate joint
    /// names, a joint whose node is missing, or an empty morph
    /// census on a part that carries targets.
    pub fn from_rig(rig: &FrozenInput) -> Result<TargetSet> {
        let skin = geom::extract_skin(&rig.doc, 0)?;
        let nodes = geom::node_world_transforms(&rig.doc)?;
        // Node -> parent node, from the document's children lists.
        let mut node_parent: HashMap<usize, usize> = HashMap::new();
        if let Some(node_list) = rig.doc.json.get("nodes").and_then(|v| v.as_array()) {
            for (index, node) in node_list.iter().enumerate() {
                if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
                    for child in children.iter().filter_map(|v| v.as_u64()) {
                        node_parent.insert(child as usize, index);
                    }
                }
            }
        }
        let joint_slot: HashMap<usize, usize> = skin
            .joint_nodes
            .iter()
            .enumerate()
            .map(|(slot, node)| (*node, slot))
            .collect();
        // Height first: joint fractions are measured against it.
        let mut bounds_min = [f32::INFINITY; 3];
        let mut max_y = f32::NEG_INFINITY;
        for part in &rig.parts {
            let (min, max) = geom::bounds(&part.data.positions);
            for axis in 0..3 {
                bounds_min[axis] = bounds_min[axis].min(min[axis]);
            }
            max_y = max_y.max(max[1]);
        }
        let min_y = bounds_min[1];
        let height = (max_y - min_y).max(1e-9);
        let mut seen_names: Vec<&str> = Vec::new();
        let mut joints = Vec::with_capacity(skin.joint_names.len());
        for (slot, name) in skin.joint_names.iter().enumerate() {
            if seen_names.contains(&name.as_str()) {
                return Err(MeshfitError::GlbStructure {
                    detail: format!("rig skin names joint {name} twice"),
                });
            }
            seen_names.push(name.as_str());
            let node_index = skin.joint_nodes[slot];
            let info = nodes
                .get(node_index)
                .ok_or_else(|| MeshfitError::GlbStructure {
                    detail: format!("joint {name} node {node_index} missing"),
                })?;
            let world_position = geom::transform_point(&info.world, [0.0, 0.0, 0.0]);
            // Parent joint = nearest ancestor node that is itself
            // a joint of this skin.
            let mut parent = None;
            let mut cursor = node_parent.get(&node_index).copied();
            while let Some(node) = cursor {
                if let Some(&ancestor_slot) = joint_slot.get(&node) {
                    parent = Some(ancestor_slot);
                    break;
                }
                cursor = node_parent.get(&node).copied();
            }
            joints.push(TargetJoint {
                name: name.clone(),
                parent,
                world_position,
                height_fraction: (world_position[1] - min_y) / height,
            });
        }
        let mut morph_parts = Vec::new();
        for part in &rig.parts {
            if part.data.morph_positions.is_empty() {
                continue;
            }
            if part.data.morph_names.len() != part.data.morph_positions.len() {
                return Err(MeshfitError::GlbStructure {
                    detail: format!(
                        "part {} carries {} morph targets with {} names",
                        part.name,
                        part.data.morph_positions.len(),
                        part.data.morph_names.len()
                    ),
                });
            }
            morph_parts.push(TargetMorphPart {
                part: part.name.clone(),
                names: part.data.morph_names.clone(),
            });
        }
        // Common joint-name prefix: the text up to and including
        // the first ':' when every joint shares it.
        let joint_name_prefix = joints.first().and_then(|first| {
            let cut = first.name.find(':')? + 1;
            let prefix = &first.name[..cut];
            joints
                .iter()
                .all(|joint| joint.name.starts_with(prefix))
                .then(|| prefix.to_string())
        });
        Ok(TargetSet {
            name: rig.record.source_name.clone(),
            source_sha256: rig.record.sha256.clone(),
            positions_measured: true,
            joint_name_prefix,
            joints,
            morph_parts,
            height,
            bounds_min,
        })
    }

    /// The compiled canonical default (65 joints / 28 morphs),
    /// for characters with no admitted rig. Joint positions are
    /// placeholders — the canonical fit places by measured
    /// ratios (`skeleton::BONE_RATIOS`) at fit time.
    pub fn canonical() -> TargetSet {
        TargetSet {
            name: "canonical-65/28 (compiled default)".to_string(),
            source_sha256: String::new(),
            positions_measured: false,
            joint_name_prefix: None,
            joints: CANONICAL_JOINTS
                .iter()
                .map(|(name, parent)| TargetJoint {
                    name: name.to_string(),
                    parent: *parent,
                    world_position: [0.0, 0.0, 0.0],
                    height_fraction: 0.0,
                })
                .collect(),
            morph_parts: vec![TargetMorphPart {
                part: "face".to_string(),
                names: CANONICAL_EXPRESSIONS
                    .iter()
                    .map(|name| name.to_string())
                    .collect(),
            }],
            height: 1.75,
            bounds_min: [0.0, 0.0, 0.0],
        }
    }

    /// Joint count of the set.
    pub fn joint_count(&self) -> usize {
        self.joints.len()
    }

    /// Morph target instances across all parts (a name carried
    /// by three parts counts three times — that is the census
    /// the export must reproduce per part).
    pub fn morph_instance_count(&self) -> usize {
        self.morph_parts.iter().map(|part| part.names.len()).sum()
    }

    /// Morph names with duplicates across parts removed, in
    /// first-seen order.
    pub fn morph_unique_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        for part in &self.morph_parts {
            for name in &part.names {
                if !names.contains(&name.as_str()) {
                    names.push(name.as_str());
                }
            }
        }
        names
    }

    /// Look up one joint by its full (name-spaced) name.
    pub fn joint(&self, name: &str) -> Option<&TargetJoint> {
        self.joints.iter().find(|joint| joint.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::census::intake;
    use crate::test_fixtures::{sparse_morph_glb, synthetic_base_glb};

    #[test]
    fn canonical_default_is_65_and_28() {
        let set = TargetSet::canonical();
        assert_eq!(set.joint_count(), 65);
        assert_eq!(set.morph_instance_count(), 28);
        assert!(!set.positions_measured);
    }

    #[test]
    fn synthetic_base_measures_its_own_set() {
        let rig = intake(
            &synthetic_base_glb(),
            "synthetic base",
            "not a generator output",
        )
        .expect("intake");
        let set = TargetSet::from_rig(&rig).expect("target set");
        assert_eq!(set.joint_count(), 65);
        assert_eq!(set.morph_instance_count(), 28);
        assert!(set.positions_measured);
        assert_eq!(set.source_sha256, rig.record.sha256);
        let hips = set.joint("Hips").expect("hips");
        assert!(hips.parent.is_none());
        assert!((hips.height_fraction - crate::skeleton::HIPS_HEIGHT_RATIO).abs() < 1e-4);
        let spine = set.joint("Spine").expect("spine");
        assert_eq!(spine.parent, Some(0));
    }

    #[test]
    fn unskinned_input_refuses() {
        let rig = intake(
            &sparse_morph_glb(&[1], &[[0.0, 0.5, 0.0]]),
            "unskinned",
            "not a generator output",
        )
        .expect("intake");
        assert!(TargetSet::from_rig(&rig).is_err());
    }
}
