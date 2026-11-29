//! The A10.1 bend battery as an in-tree module (Phase 2
//! step 5; T-8 port-in).
//!
//! The battery itself runs in Blender — posing and evaluated
//! surface areas are engine work — through the crate's stage
//! driver (`tools/blender/bend_battery.py`), which renders
//! every pose at judging size and records the mechanical
//! measures. This module owns the parts that must not live in
//! a script: the bone map from a target set's name space onto
//! the battery's canonical table, the bounded invocation, the
//! sidecar's typed shape, and the envelope judgement.
//!
//! The envelope discipline (proposal §"Phase 2 scope"): the
//! admitted rig's own battery run is the envelope of record; a
//! candidate is judged against it mechanically — every pose
//! the envelope measured must be measured on the candidate,
//! and the candidate's surface-area loss at any pose must not
//! exceed the envelope's loss by more than
//! [`AREA_LOSS_TOLERANCE`] of the envelope's rest area. The
//! deformation *verdict* still reads the renders under the
//! M3/M6 discipline; this gate carries the mechanical half.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::blender;
use crate::error::{MeshfitError, Result};
use crate::gates::GateEntry;
use crate::proc::{STAGE_DEADLINE_MS, run_bounded};
use crate::targetset::TargetSet;

/// Canonical bones the battery table poses. Mirrors the stage
/// script's table; the map translates them into a rig's name
/// space.
pub const BATTERY_BONES: &[&str] = &[
    "LeftForeArm",
    "RightForeArm",
    "LeftLeg",
    "RightLeg",
    "LeftArm",
    "RightArm",
    "LeftUpLeg",
    "RightUpLeg",
    "Spine1",
];

/// How much worse than the envelope a candidate's area loss
/// may be, as a fraction of the envelope's rest surface area.
pub const AREA_LOSS_TOLERANCE: f32 = 0.02;

/// One pose's battery record (the stage sidecar's row).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatteryPose {
    /// Pose label (`rest`, or `<Bone>_<degrees>`).
    pub pose: String,
    /// Canonical bone name, when posed.
    #[serde(default)]
    pub bone: Option<String>,
    /// The rig's own bone name, when a map applied.
    #[serde(default)]
    pub rig_bone: Option<String>,
    /// Applied rotation in degrees.
    #[serde(default)]
    pub degrees: f32,
    /// Evaluated surface area at this pose, when measured.
    #[serde(default)]
    pub surface_area: Option<f32>,
    /// Area delta against the rest pose, when measured.
    #[serde(default)]
    pub area_delta_vs_rest: Option<f32>,
    /// `missing bone ...` when the rig lacks the bone.
    #[serde(default)]
    pub status: Option<String>,
    /// Render path (evidence), when rendered.
    #[serde(default)]
    pub render: Option<String>,
}

/// One battery run's full record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatteryRecord {
    /// Stage name from the sidecar.
    pub stage: String,
    /// SHA-256 of the input GLB (`sha256:<hex>`).
    pub input: String,
    /// Render size used.
    pub render_size: u32,
    /// Per-pose rows, rest first.
    pub poses: Vec<BatteryPose>,
}

impl BatteryRecord {
    /// The rest pose's surface area.
    pub fn rest_area(&self) -> Option<f32> {
        self.poses
            .iter()
            .find(|pose| pose.pose == "rest")
            .and_then(|pose| pose.surface_area)
    }

    /// Poses that were actually measured (area present).
    pub fn measured(&self) -> impl Iterator<Item = &BatteryPose> {
        self.poses
            .iter()
            .filter(|pose| pose.area_delta_vs_rest.is_some())
    }
}

/// The bone map for a target set: canonical battery bone ->
/// the rig's joint name (identity where the rig already uses
/// canonical names; the set's prefix otherwise).
pub fn bone_map_for_set(set: &TargetSet) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for bone in BATTERY_BONES {
        let rig_name = if set.joints.iter().any(|joint| joint.name == *bone) {
            bone.to_string()
        } else if let Some(prefix) = &set.joint_name_prefix {
            format!("{prefix}{bone}")
        } else {
            bone.to_string()
        };
        map.insert(bone.to_string(), rig_name);
    }
    map
}

/// Run the battery on a rigged GLB through the Blender stage.
/// `work_dir` receives the bone map and renders; the parsed
/// record is returned and also written to `sidecar_path` by
/// the stage itself.
pub fn run_battery(
    rig_path: &Path,
    work_dir: &Path,
    sidecar_path: &Path,
    set: &TargetSet,
) -> Result<BatteryRecord> {
    std::fs::create_dir_all(work_dir).map_err(|err| MeshfitError::Io {
        path: work_dir.to_string_lossy().into_owned(),
        detail: err.to_string(),
    })?;
    let map_path = work_dir.join("bone-map.json");
    let map_json = serde_json::to_string_pretty(&bone_map_for_set(set)).map_err(|err| {
        MeshfitError::GlbStructure {
            detail: err.to_string(),
        }
    })?;
    std::fs::write(&map_path, map_json).map_err(|err| MeshfitError::Io {
        path: map_path.to_string_lossy().into_owned(),
        detail: err.to_string(),
    })?;
    let argv = blender::stage_argv(
        "bend_battery.py",
        &[
            "--rig".to_string(),
            rig_path.to_string_lossy().into_owned(),
            "--out-dir".to_string(),
            work_dir.to_string_lossy().into_owned(),
            "--sidecar".to_string(),
            sidecar_path.to_string_lossy().into_owned(),
            "--bone-map".to_string(),
            map_path.to_string_lossy().into_owned(),
        ],
    );
    let output = run_bounded("blender-battery", &argv, STAGE_DEADLINE_MS)?;
    // Blender exits 0 even when the stage script raises, so a
    // zero exit is not evidence of success: the sidecar's
    // existence is. A missing sidecar is a stage failure and
    // reports the stderr tail.
    if output.exit_code != Some(0) || !sidecar_path.exists() {
        return Err(MeshfitError::Subprocess {
            tool: "blender-battery",
            detail: format!(
                "exit {:?}, sidecar present: {}; stderr tail: {}",
                output.exit_code,
                sidecar_path.exists(),
                output.stderr.chars().rev().take(400).collect::<String>()
            ),
        });
    }
    let bytes = std::fs::read(sidecar_path).map_err(|err| MeshfitError::Io {
        path: sidecar_path.to_string_lossy().into_owned(),
        detail: err.to_string(),
    })?;
    serde_json::from_slice(&bytes).map_err(|err| MeshfitError::GlbStructure {
        detail: format!("battery sidecar: {err}"),
    })
}

/// Judge a candidate battery record against the envelope of
/// record (the admitted rig's own run).
pub fn judge_battery(candidate: &BatteryRecord, envelope: &BatteryRecord) -> GateEntry {
    let envelope_rest = envelope.rest_area().unwrap_or(0.0);
    let tolerance = AREA_LOSS_TOLERANCE * envelope_rest;
    let mut failures: Vec<String> = Vec::new();
    let mut worst_margin = f32::INFINITY;
    let mut worst_pose = String::new();
    for envelope_pose in envelope.measured() {
        let Some(candidate_pose) = candidate
            .poses
            .iter()
            .find(|pose| pose.pose == envelope_pose.pose)
        else {
            failures.push(format!(
                "pose {} absent on the candidate",
                envelope_pose.pose
            ));
            continue;
        };
        let (Some(candidate_delta), Some(envelope_delta)) = (
            candidate_pose.area_delta_vs_rest,
            envelope_pose.area_delta_vs_rest,
        ) else {
            failures.push(format!(
                "pose {} unmeasured on the candidate ({})",
                envelope_pose.pose,
                candidate_pose
                    .status
                    .as_deref()
                    .unwrap_or("no area recorded")
            ));
            continue;
        };
        // Deltas are negative on loss; the margin is how much
        // loss headroom the candidate keeps vs the envelope.
        let margin = candidate_delta - envelope_delta + tolerance;
        if margin < worst_margin {
            worst_margin = margin;
            worst_pose = envelope_pose.pose.clone();
        }
        if candidate_delta < envelope_delta - tolerance {
            failures.push(format!(
                "pose {} loses {:.4} vs the envelope's {:.4} (tolerance {:.4})",
                envelope_pose.pose, -candidate_delta, -envelope_delta, tolerance
            ));
        }
    }
    let measurements = serde_json::json!({
        "envelope_input": envelope.input,
        "candidate_input": candidate.input,
        "envelope_rest_area": envelope_rest,
        "area_loss_tolerance": tolerance,
        "worst_pose": worst_pose,
        "worst_margin": worst_margin,
    });
    if failures.is_empty() {
        GateEntry::pass(
            format!(
                "every envelope pose measured on the candidate; worst margin \
                 {worst_margin:.4} at {worst_pose} (area-loss tolerance {tolerance:.4})"
            ),
            measurements,
        )
    } else {
        GateEntry::fail(failures.join("; "), measurements)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(label: &str, delta: Option<f32>) -> BatteryPose {
        BatteryPose {
            pose: label.to_string(),
            bone: None,
            rig_bone: None,
            degrees: 0.0,
            surface_area: delta.map(|d| 10.0 + d),
            area_delta_vs_rest: delta,
            status: None,
            render: None,
        }
    }

    fn record(poses: Vec<BatteryPose>) -> BatteryRecord {
        BatteryRecord {
            stage: "A10.1-bend-battery".to_string(),
            input: "sha256:test".to_string(),
            render_size: 512,
            poses,
        }
    }

    #[test]
    fn envelope_judgement_passes_an_equal_candidate() {
        let envelope = record(vec![
            pose("rest", Some(0.0)),
            pose("LeftLeg_90", Some(-0.5)),
        ]);
        let candidate = record(vec![
            pose("rest", Some(0.0)),
            pose("LeftLeg_90", Some(-0.55)),
        ]);
        let entry = judge_battery(&candidate, &envelope);
        assert_eq!(entry.status, "pass", "{}", entry.detail);
    }

    #[test]
    fn envelope_judgement_fails_excess_loss_and_missing_poses() {
        let envelope = record(vec![
            pose("rest", Some(0.0)),
            pose("LeftLeg_90", Some(-0.5)),
            pose("Spine1_35", Some(-0.1)),
        ]);
        // Rest area 10 -> tolerance 0.2; a loss of 1.0 vs 0.5
        // exceeds it, and Spine1_35 is missing entirely.
        let candidate = record(vec![
            pose("rest", Some(0.0)),
            pose("LeftLeg_90", Some(-1.0)),
        ]);
        let entry = judge_battery(&candidate, &envelope);
        assert_eq!(entry.status, "fail");
        assert!(entry.detail.contains("LeftLeg_90"), "{}", entry.detail);
        assert!(entry.detail.contains("Spine1_35"), "{}", entry.detail);
    }

    #[test]
    fn bone_map_uses_the_target_sets_prefix() {
        let set = TargetSet {
            name: "test".to_string(),
            source_sha256: "sha256:test".to_string(),
            positions_measured: true,
            joint_name_prefix: Some("mixamorig:".to_string()),
            joints: vec![crate::targetset::TargetJoint {
                name: "mixamorig:LeftLeg".to_string(),
                parent: None,
                world_position: [0.0; 3],
                height_fraction: 0.5,
            }],
            morph_parts: Vec::new(),
            height: 1.7,
            bounds_min: [0.0; 3],
        };
        let map = bone_map_for_set(&set);
        assert_eq!(map["LeftLeg"], "mixamorig:LeftLeg");
        assert_eq!(map["Spine1"], "mixamorig:Spine1");
    }
}
