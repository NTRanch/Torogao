//! S2 — canonical skeleton fitting.
//!
//! The canonical skeleton is the estate's Mixamo-compatible
//! 65-joint set, measured from the canonical base (lumen factory
//! base, 1.75 units tall): joint names and hierarchy below are
//! that base's skin, and the bone-length ratios are its measured
//! proportions. Fitting places the skeleton into a conformed
//! mesh by named anchor sets: each anchor pins one joint to a
//! landmark measured on the frozen donor shape. The anchor set
//! carries the donor part's W-5 geometry hash and refuses on
//! mismatch — an anchor set authored against other geometry is
//! never reused silently.
//!
//! Residuals are bone-length ratio deviations, computed only for
//! bones whose BOTH endpoints are anchored: a bone with a
//! ratio-placed endpoint has a zero residual by construction,
//! and reporting it would launder the fit.

use serde::{Deserialize, Serialize};

use crate::error::{MeshfitError, Result};
use crate::geom::distance;

/// The canonical joint set: (name, parent index) in skin order.
/// Measured from the canonical base GLB's skin (65 joints, root
/// `Hips`). Order is load-bearing: M4's export census compares
/// joint names in this order.
pub const CANONICAL_JOINTS: &[(&str, Option<usize>)] = &[
    ("Hips", None),
    ("Spine", Some(0)),
    ("Spine1", Some(1)),
    ("Spine2", Some(2)),
    ("Neck", Some(3)),
    ("Head", Some(4)),
    ("HeadTop_End", Some(5)),
    ("LeftShoulder", Some(3)),
    ("LeftArm", Some(7)),
    ("LeftForeArm", Some(8)),
    ("LeftHand", Some(9)),
    ("LeftHandThumb1", Some(10)),
    ("LeftHandThumb2", Some(11)),
    ("LeftHandThumb3", Some(12)),
    ("LeftHandThumb_End", Some(13)),
    ("LeftHandIndex1", Some(10)),
    ("LeftHandIndex2", Some(15)),
    ("LeftHandIndex3", Some(16)),
    ("LeftHandIndex_End", Some(17)),
    ("LeftHandMiddle1", Some(10)),
    ("LeftHandMiddle2", Some(19)),
    ("LeftHandMiddle3", Some(20)),
    ("LeftHandMiddle_End", Some(21)),
    ("LeftHandRing1", Some(10)),
    ("LeftHandRing2", Some(23)),
    ("LeftHandRing3", Some(24)),
    ("LeftHandRing_End", Some(25)),
    ("LeftHandPinky1", Some(10)),
    ("LeftHandPinky2", Some(27)),
    ("LeftHandPinky3", Some(28)),
    ("LeftHandPinky_End", Some(29)),
    ("LeftUpLeg", Some(0)),
    ("LeftLeg", Some(31)),
    ("LeftFoot", Some(32)),
    ("LeftToeBase", Some(33)),
    ("LeftToe_End", Some(34)),
    ("RightShoulder", Some(3)),
    ("RightArm", Some(36)),
    ("RightForeArm", Some(37)),
    ("RightHand", Some(38)),
    ("RightHandThumb1", Some(39)),
    ("RightHandThumb2", Some(40)),
    ("RightHandThumb3", Some(41)),
    ("RightHandThumb_End", Some(42)),
    ("RightHandIndex1", Some(39)),
    ("RightHandIndex2", Some(44)),
    ("RightHandIndex3", Some(45)),
    ("RightHandIndex_End", Some(46)),
    ("RightHandMiddle1", Some(39)),
    ("RightHandMiddle2", Some(48)),
    ("RightHandMiddle3", Some(49)),
    ("RightHandMiddle_End", Some(50)),
    ("RightHandRing1", Some(39)),
    ("RightHandRing2", Some(52)),
    ("RightHandRing3", Some(53)),
    ("RightHandRing_End", Some(54)),
    ("RightHandPinky1", Some(39)),
    ("RightHandPinky2", Some(56)),
    ("RightHandPinky3", Some(57)),
    ("RightHandPinky_End", Some(58)),
    ("RightUpLeg", Some(0)),
    ("RightLeg", Some(60)),
    ("RightFoot", Some(61)),
    ("RightToeBase", Some(62)),
    ("RightToe_End", Some(63)),
];

/// Measured bone-length ratios of the canonical base, as a
/// fraction of total height: (parent, joint, ratio). Finger
/// chains were not in the measurement set and carry no ratio —
/// they are placed nominally and never residual-scored.
pub const BONE_RATIOS: &[(&str, &str, f32)] = &[
    ("Hips", "Spine", 0.0686),
    ("Spine", "Spine1", 0.0686),
    ("Spine1", "Spine2", 0.0686),
    ("Spine2", "Neck", 0.0686),
    ("Neck", "Head", 0.0457),
    ("Head", "HeadTop_End", 0.1143),
    ("Spine2", "LeftShoulder", 0.0629),
    ("LeftShoulder", "LeftArm", 0.0805),
    ("LeftArm", "LeftForeArm", 0.1488),
    ("LeftForeArm", "LeftHand", 0.1373),
    ("Spine2", "RightShoulder", 0.0629),
    ("RightShoulder", "RightArm", 0.0805),
    ("RightArm", "RightForeArm", 0.1488),
    ("RightForeArm", "RightHand", 0.1373),
    ("Hips", "LeftUpLeg", 0.0615),
    ("LeftUpLeg", "LeftLeg", 0.2629),
    ("LeftLeg", "LeftFoot", 0.2457),
    ("LeftFoot", "LeftToeBase", 0.0732),
    ("Hips", "RightUpLeg", 0.0615),
    ("RightUpLeg", "RightLeg", 0.2629),
    ("RightLeg", "RightFoot", 0.2457),
    ("RightFoot", "RightToeBase", 0.0732),
];

/// Hips height as a fraction of total height, canonical base.
pub const HIPS_HEIGHT_RATIO: f32 = 0.5829;
/// Shoulder width (LeftArm to RightArm) as a fraction of height.
pub const SHOULDER_WIDTH_RATIO: f32 = 0.2400;
/// Hip width (LeftUpLeg to RightUpLeg) as a fraction of height.
pub const HIP_WIDTH_RATIO: f32 = 0.1143;

/// Nominal bone ratio for unmeasured end chains (fingers, toe
/// ends) when a joint must be placed without an anchor. Such
/// placements are labelled nominal in the fit result and never
/// residual-scored.
pub const NOMINAL_END_BONE_RATIO: f32 = 0.03;

/// Joints an anchor set must cover before a fit is attempted:
/// the spine chain, both arms to the hands, both legs to the
/// feet — the joints the A10.1 bend battery exercises.
pub const REQUIRED_ANCHORS: &[&str] = &[
    "Hips",
    "Spine",
    "Spine1",
    "Spine2",
    "Neck",
    "Head",
    "LeftShoulder",
    "LeftArm",
    "LeftForeArm",
    "LeftHand",
    "RightShoulder",
    "RightArm",
    "RightForeArm",
    "RightHand",
    "LeftUpLeg",
    "LeftLeg",
    "LeftFoot",
    "RightUpLeg",
    "RightLeg",
    "RightFoot",
];

/// One anchor: a joint pinned to a landmark measured on the
/// frozen donor shape (donor model space).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    /// Canonical joint name.
    pub joint: String,
    /// Landmark position in donor model space.
    pub position: [f32; 3],
}

/// A named anchor set, bound by W-5 to the geometry it was
/// measured on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnchorSet {
    /// Set name (authoring provenance).
    pub name: String,
    /// W-5 geometry hash of the donor part the landmarks were
    /// measured on.
    pub geometry_hash: String,
    /// The anchors.
    pub anchors: Vec<Anchor>,
}

/// One fitted joint.
#[derive(Debug, Clone, Serialize)]
pub struct FittedJoint {
    /// Canonical joint name.
    pub name: String,
    /// Fitted position in donor model space.
    pub position: [f32; 3],
    /// True when the position came from an anchor; false when
    /// placed by ratio continuation (labelled, never hidden).
    pub anchored: bool,
}

/// One bone's residual row.
#[derive(Debug, Clone, Serialize)]
pub struct BoneResidual {
    /// Parent joint name.
    pub parent: String,
    /// Child joint name.
    pub joint: String,
    /// Canonical ratio (fraction of height).
    pub expected_ratio: f32,
    /// Fitted ratio (fraction of height).
    pub actual_ratio: f32,
    /// |actual − expected| / expected.
    pub residual_frac: f32,
}

/// The S2 fit result: all 65 joints placed, with residuals.
#[derive(Debug, Clone, Serialize)]
pub struct FitResult {
    /// Fitted joints in canonical order.
    pub joints: Vec<FittedJoint>,
    /// Residual rows for doubly-anchored measured bones.
    pub residuals: Vec<BoneResidual>,
    /// Largest residual fraction across `residuals` (0 when no
    /// bone qualified — itself a finding the caller must read).
    pub max_residual_frac: f32,
}

fn joint_index(name: &str) -> Option<usize> {
    CANONICAL_JOINTS
        .iter()
        .position(|(joint, _)| *joint == name)
}

fn bone_ratio(parent: &str, joint: &str) -> Option<f32> {
    BONE_RATIOS
        .iter()
        .find(|(p, j, _)| *p == parent && *j == joint)
        .map(|(_, _, ratio)| *ratio)
}

/// Fit the canonical skeleton to an anchor set.
///
/// Refuses (W-5) when the set's geometry hash differs from
/// `donor_geometry_hash`, when a required anchor is missing,
/// when an anchor names a non-canonical joint, or when an
/// anchor repeats. `character_height` is the donor's measured
/// height in donor units (the ratio denominator).
pub fn fit_skeleton(
    anchor_set: &AnchorSet,
    donor_geometry_hash: &str,
    character_height: f32,
) -> Result<FitResult> {
    if anchor_set.geometry_hash != donor_geometry_hash {
        return Err(MeshfitError::CorrespondenceHashMismatch {
            expected: anchor_set.geometry_hash.clone(),
            actual: donor_geometry_hash.to_string(),
        });
    }
    if !character_height.is_finite() || character_height <= 0.0 {
        return Err(MeshfitError::InvalidAnchorSet {
            detail: "character height must be positive and finite".to_string(),
        });
    }
    let mut anchored: Vec<Option<[f32; 3]>> = vec![None; CANONICAL_JOINTS.len()];
    for anchor in &anchor_set.anchors {
        let index = joint_index(&anchor.joint).ok_or_else(|| MeshfitError::InvalidAnchorSet {
            detail: format!("anchor names non-canonical joint {}", anchor.joint),
        })?;
        if anchored[index].is_some() {
            return Err(MeshfitError::InvalidAnchorSet {
                detail: format!("joint {} is anchored twice", anchor.joint),
            });
        }
        if !anchor
            .position
            .iter()
            .all(|component| component.is_finite())
        {
            return Err(MeshfitError::InvalidAnchorSet {
                detail: format!("anchor {} has a non-finite position", anchor.joint),
            });
        }
        anchored[index] = Some(anchor.position);
    }
    for required in REQUIRED_ANCHORS {
        let index = joint_index(required).expect("required anchors are canonical");
        if anchored[index].is_none() {
            return Err(MeshfitError::InvalidAnchorSet {
                detail: format!("required anchor {required} is missing"),
            });
        }
    }
    // Canonical order is parent-before-child, so one pass places
    // every joint: anchored joints at their landmarks, the rest
    // by ratio continuation along the parent's bone direction.
    let mut positions: Vec<[f32; 3]> = vec![[0.0; 3]; CANONICAL_JOINTS.len()];
    let mut directions: Vec<[f32; 3]> = vec![[0.0, 1.0, 0.0]; CANONICAL_JOINTS.len()];
    let mut joints = Vec::with_capacity(CANONICAL_JOINTS.len());
    for (index, (name, parent)) in CANONICAL_JOINTS.iter().enumerate() {
        match anchored[index] {
            Some(position) => {
                positions[index] = position;
                if let Some(parent_index) = parent {
                    let delta = [
                        position[0] - positions[*parent_index][0],
                        position[1] - positions[*parent_index][1],
                        position[2] - positions[*parent_index][2],
                    ];
                    let length = distance(position, positions[*parent_index]);
                    if length > 1e-9 {
                        directions[index] =
                            [delta[0] / length, delta[1] / length, delta[2] / length];
                    } else {
                        directions[index] = directions[*parent_index];
                    }
                }
                joints.push(FittedJoint {
                    name: name.to_string(),
                    position,
                    anchored: true,
                });
            }
            None => {
                let parent_index = parent
                    .as_ref()
                    .copied()
                    .expect("only the root lacks a parent, and it is required");
                let ratio = bone_ratio(CANONICAL_JOINTS[parent_index].0, name)
                    .unwrap_or(NOMINAL_END_BONE_RATIO);
                let direction = directions[parent_index];
                let length = ratio * character_height;
                let position = [
                    positions[parent_index][0] + direction[0] * length,
                    positions[parent_index][1] + direction[1] * length,
                    positions[parent_index][2] + direction[2] * length,
                ];
                positions[index] = position;
                directions[index] = direction;
                joints.push(FittedJoint {
                    name: name.to_string(),
                    position,
                    anchored: false,
                });
            }
        }
    }
    let mut residuals = Vec::new();
    let mut max_residual_frac = 0.0f32;
    for (parent, joint, expected) in BONE_RATIOS {
        let parent_index = joint_index(parent).expect("ratio parents are canonical");
        let child_index = joint_index(joint).expect("ratio joints are canonical");
        if anchored[parent_index].is_none() || anchored[child_index].is_none() {
            continue;
        }
        let actual = distance(positions[parent_index], positions[child_index]) / character_height;
        let residual_frac = (actual - expected).abs() / expected;
        max_residual_frac = max_residual_frac.max(residual_frac);
        residuals.push(BoneResidual {
            parent: parent.to_string(),
            joint: joint.to_string(),
            expected_ratio: *expected,
            actual_ratio: actual,
            residual_frac,
        });
    }
    Ok(FitResult {
        joints,
        residuals,
        max_residual_frac,
    })
}

/// Place a rig-derived target set's skeleton into a conformed
/// mesh's space (Phase 2 S2 form). The placement is the
/// proportion-lock contract in skeleton form: joint positions
/// come from the admitted rig's measured bind pose, mapped
/// rigidly (translation + uniform scale by height) onto the
/// conformed mesh's bounds. Identity dimensions are the lock's;
/// nothing is re-derived from the donor.
///
/// Residuals are deliberately empty: under a rigid map every
/// bone ratio is preserved by construction, and reporting zeros
/// would launder the placement. The fit's honesty is carried by
/// M1's landmark deltas (placed joints vs the rig's own
/// positions), which the pipeline measures separately.
///
/// Refuses a target set without measured positions (the
/// canonical default places by ratio through [`fit_skeleton`],
/// never through here).
pub fn place_target_skeleton(
    set: &crate::targetset::TargetSet,
    target_bounds_min: [f32; 3],
    target_height: f32,
) -> Result<FitResult> {
    if !set.positions_measured {
        return Err(MeshfitError::InvalidAnchorSet {
            detail: "target skeleton placement requires a rig-derived set \
                     with measured positions"
                .to_string(),
        });
    }
    if !target_height.is_finite() || target_height <= 0.0 {
        return Err(MeshfitError::InvalidAnchorSet {
            detail: "target height must be positive and finite".to_string(),
        });
    }
    let scale = target_height / set.height;
    let joints = set
        .joints
        .iter()
        .map(|joint| FittedJoint {
            name: joint.name.clone(),
            position: [
                target_bounds_min[0] + (joint.world_position[0] - set.bounds_min[0]) * scale,
                target_bounds_min[1] + (joint.world_position[1] - set.bounds_min[1]) * scale,
                target_bounds_min[2] + (joint.world_position[2] - set.bounds_min[2]) * scale,
            ],
            anchored: true,
        })
        .collect();
    Ok(FitResult {
        joints,
        residuals: Vec::new(),
        max_residual_frac: 0.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::geometry_hash;

    /// Anchor set placing every required joint exactly at the
    /// canonical proportions for a 1.75-tall character (T-pose:
    /// spine up, arms out along X then down is NOT used — arms
    /// straight along X, legs down).
    fn canonical_anchor_set() -> (AnchorSet, String) {
        let hash = geometry_hash(&[[0.0, 0.0, 0.0]], &[0]);
        let height = 1.75f32;
        let hips = [0.0, HIPS_HEIGHT_RATIO * height, 0.0];
        let mut anchors = vec![Anchor {
            joint: "Hips".into(),
            position: hips,
        }];
        let mut y = hips[1];
        for joint in ["Spine", "Spine1", "Spine2"] {
            y += 0.0686 * height;
            anchors.push(Anchor {
                joint: joint.into(),
                position: [0.0, y, 0.0],
            });
        }
        let spine2_y = y;
        y += 0.0686 * height;
        anchors.push(Anchor {
            joint: "Neck".into(),
            position: [0.0, y, 0.0],
        });
        y += 0.0457 * height;
        anchors.push(Anchor {
            joint: "Head".into(),
            position: [0.0, y, 0.0],
        });
        for (side, sign) in [("Left", 1.0f32), ("Right", -1.0f32)] {
            let shoulder = [sign * 0.0629 * height, spine2_y, 0.0];
            anchors.push(Anchor {
                joint: format!("{side}Shoulder"),
                position: shoulder,
            });
            let arm = [shoulder[0] + sign * 0.0805 * height, spine2_y, 0.0];
            anchors.push(Anchor {
                joint: format!("{side}Arm"),
                position: arm,
            });
            let fore = [arm[0] + sign * 0.1488 * height, spine2_y, 0.0];
            anchors.push(Anchor {
                joint: format!("{side}ForeArm"),
                position: fore,
            });
            let hand = [fore[0] + sign * 0.1373 * height, spine2_y, 0.0];
            anchors.push(Anchor {
                joint: format!("{side}Hand"),
                position: hand,
            });
            // The UpLeg joint sits at the hip-width offset AND
            // below Hips: the measured Hips->UpLeg ratio (0.0615)
            // is the 3D distance, so the drop is derived from it.
            let up_leg_drop = (0.0615f32.powi(2) - (HIP_WIDTH_RATIO / 2.0).powi(2)).sqrt() * height;
            let up_leg = [
                sign * HIP_WIDTH_RATIO * height / 2.0,
                hips[1] - up_leg_drop,
                0.0,
            ];
            anchors.push(Anchor {
                joint: format!("{side}UpLeg"),
                position: up_leg,
            });
            let leg = [up_leg[0], up_leg[1] - 0.2629 * height, 0.0];
            anchors.push(Anchor {
                joint: format!("{side}Leg"),
                position: leg,
            });
            let foot = [up_leg[0], up_leg[1] - (0.2629 + 0.2457) * height, 0.0];
            anchors.push(Anchor {
                joint: format!("{side}Foot"),
                position: foot,
            });
        }
        (
            AnchorSet {
                name: "canonical-test".into(),
                geometry_hash: hash.clone(),
                anchors,
            },
            hash,
        )
    }

    #[test]
    fn canonical_proportions_fit_with_zero_residuals() {
        let (set, hash) = canonical_anchor_set();
        let fit = fit_skeleton(&set, &hash, 1.75).expect("fit succeeds");
        assert_eq!(fit.joints.len(), 65);
        assert!(
            fit.max_residual_frac < 1e-4,
            "max residual {}",
            fit.max_residual_frac
        );
        // Unanchored end joints are placed, and labelled as such.
        let head_top = &fit.joints[6];
        assert_eq!(head_top.name, "HeadTop_End");
        assert!(!head_top.anchored);
    }

    #[test]
    fn planted_landmark_error_shows_in_residuals() {
        let (mut set, hash) = canonical_anchor_set();
        // Plant a 20% too-long left thigh.
        for anchor in &mut set.anchors {
            if anchor.joint == "LeftLeg" {
                anchor.position[1] -= 0.2 * 0.2629 * 1.75;
            }
        }
        let fit = fit_skeleton(&set, &hash, 1.75).expect("fit succeeds");
        let thigh = fit
            .residuals
            .iter()
            .find(|row| row.joint == "LeftLeg")
            .expect("thigh residual row");
        assert!((thigh.residual_frac - 0.2).abs() < 0.01);
        assert!(fit.max_residual_frac > 0.19);
    }

    #[test]
    fn hash_mismatch_refuses() {
        let (set, _) = canonical_anchor_set();
        assert!(matches!(
            fit_skeleton(&set, "sha256:other", 1.75),
            Err(MeshfitError::CorrespondenceHashMismatch { .. })
        ));
    }

    #[test]
    fn missing_required_anchor_refuses() {
        let (mut set, hash) = canonical_anchor_set();
        set.anchors.retain(|anchor| anchor.joint != "Neck");
        assert!(matches!(
            fit_skeleton(&set, &hash, 1.75),
            Err(MeshfitError::InvalidAnchorSet { .. })
        ));
    }
}
