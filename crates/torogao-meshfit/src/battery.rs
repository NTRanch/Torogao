//! The A10.1 bend battery as an in-tree module (Phase 2
//! step 5; T-8 port-in).
//!
//! The battery runs natively in this module (Class 5 Python
//! walk, 2026-12-28 — it replaces the former Blender stage
//! driver `tools/blender/bend_battery.py`): each pose is
//! applied to the rig's joints, the skinned geometry is
//! evaluated by linear blend skinning, and the mechanical
//! measures (surface area per pose) are recorded in the
//! sidecar's typed shape. The bone map from a target set's
//! name space onto the battery's canonical table and the
//! envelope judgement live here too.
//!
//! Renders are not produced: the Blender stage's PNGs were
//! evidence for a human deformation verdict under M3/M6, and
//! no native route reproduces EEVEE's pixels. The gate this
//! module feeds ([`judge_battery`]) reads only the mechanical
//! measures, whose parity against the Blender oracle is
//! recorded in the Class 5 account; the human-verdict render
//! step is the named residual there.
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
use serde_json::Value;

use crate::error::{MeshfitError, Result};
use crate::gates::GateEntry;
use crate::geom;
use crate::glb::GlbDocument;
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

/// The battery pose table: (canonical bone, axis index
/// 0=X/1=Y/2=Z, degrees). Mirrors the former stage script's
/// table exactly — the envelope of record was measured against
/// these poses.
pub const BATTERY_POSES: &[(&str, usize, f32)] = &[
    ("LeftForeArm", 0, 45.0),
    ("LeftForeArm", 0, 90.0),
    ("LeftForeArm", 0, 120.0),
    ("RightForeArm", 0, 90.0),
    ("LeftLeg", 0, 45.0),
    ("LeftLeg", 0, 90.0),
    ("LeftLeg", 0, 120.0),
    ("RightLeg", 0, 90.0),
    ("LeftArm", 2, 45.0),
    ("LeftArm", 2, 90.0),
    ("RightArm", 2, 90.0),
    ("LeftUpLeg", 0, 45.0),
    ("LeftUpLeg", 0, 90.0),
    ("RightUpLeg", 0, 90.0),
    ("Spine1", 0, 20.0),
    ("Spine1", 0, 35.0),
];

/// The judging size the battery's records carry (the former
/// stage rendered at this size; the native route records it
/// for record-shape parity and produces no renders — see the
/// module doc).
pub const BATTERY_RENDER_SIZE: u32 = 512;

/// A quaternion (x, y, z, w) for a single-axis rotation.
fn axis_quaternion(axis: usize, degrees: f32) -> [f32; 4] {
    let half = degrees.to_radians() * 0.5;
    let (sin, cos) = (half.sin(), half.cos());
    let mut quat = [0.0, 0.0, 0.0, cos];
    quat[axis] = sin;
    quat
}

/// Hamilton product `a * b` for (x, y, z, w) quaternions.
fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

/// A node's local matrix with its rotation replaced by
/// `rest * pose` (pose rotations act in the joint's own frame,
/// as Blender pose-bone rotations do). Nodes stored as a raw
/// `matrix` get the pose rotation multiplied on the right,
/// which is the same composition for the unit-scale joint
/// nodes armature exports carry.
fn posed_local_matrix(node: &Value, pose: Option<[f32; 4]>) -> Result<[f32; 16]> {
    let Some(pose) = pose else {
        return geom::node_local_matrix(node);
    };
    if let Some(rotation) = node.get("rotation").and_then(Value::as_array) {
        let rest = [
            rotation[0].as_f64().unwrap_or(0.0) as f32,
            rotation[1].as_f64().unwrap_or(0.0) as f32,
            rotation[2].as_f64().unwrap_or(0.0) as f32,
            rotation[3].as_f64().unwrap_or(1.0) as f32,
        ];
        let posed = quat_mul(rest, pose);
        let mut rewritten = node.clone();
        rewritten["rotation"] = serde_json::json!(posed);
        return geom::node_local_matrix(&rewritten);
    }
    if node.get("matrix").is_some() {
        let base = geom::node_local_matrix(node)?;
        // Column-major rotation matrix for the pose quaternion.
        let (x, y, z, w) = (pose[0], pose[1], pose[2], pose[3]);
        let rotation: [f32; 16] = [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
            0.0,
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
            0.0,
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ];
        return Ok(geom::mat4_mul(&base, &rotation));
    }
    let mut rewritten = node.clone();
    rewritten["rotation"] = serde_json::json!(pose);
    geom::node_local_matrix(&rewritten)
}

/// World transforms for every node under one pose (a map from
/// joint node index to its pose quaternion).
fn posed_world_transforms(
    doc: &GlbDocument,
    poses: &std::collections::HashMap<usize, [f32; 4]>,
) -> Result<Vec<[f32; 16]>> {
    let nodes = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "document has no nodes array".to_string(),
        })?;
    let mut worlds = vec![geom::MAT4_IDENTITY; nodes.len()];
    let scene_index = doc.json.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
    let roots: Vec<usize> = doc
        .json
        .get("scenes")
        .and_then(Value::as_array)
        .and_then(|scenes| scenes.get(scene_index))
        .and_then(|scene| scene.get("nodes"))
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_u64).map(|v| v as usize).collect())
        .unwrap_or_default();
    let mut stack: Vec<(usize, [f32; 16])> =
        roots.iter().map(|root| (*root, geom::MAT4_IDENTITY)).collect();
    let mut visited = 0usize;
    while let Some((index, parent_world)) = stack.pop() {
        visited += 1;
        if visited > nodes.len() {
            return Err(MeshfitError::GlbStructure {
                detail: "node graph has a cycle or duplicate parenting".to_string(),
            });
        }
        let local = posed_local_matrix(&nodes[index], poses.get(&index).copied())?;
        let world = geom::mat4_mul(&parent_world, &local);
        worlds[index] = world;
        if let Some(children) = nodes[index].get("children").and_then(Value::as_array) {
            for child in children.iter().filter_map(Value::as_u64) {
                stack.push((child as usize, world));
            }
        }
    }
    Ok(worlds)
}

/// Total surface area of the rig's skinned geometry under one
/// pose, evaluated by linear blend skinning in f64 (the
/// evaluated-mesh measure the battery records).
fn posed_surface_area(
    doc: &GlbDocument,
    worlds: &[[f32; 16]],
) -> Result<f64> {
    let parts = geom::extract_parts(doc)?;
    let nodes = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "document has no nodes array".to_string(),
        })?;
    let mut total = 0.0f64;
    for (mesh_index, mesh) in doc
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .map(|meshes| meshes.iter().enumerate().collect::<Vec<_>>())
        .unwrap_or_default()
    {
        let _ = mesh;
        // The skin bound to this mesh, via any node drawing it.
        let skin_index = nodes.iter().find_map(|node| {
            if node.get("mesh").and_then(Value::as_u64) == Some(mesh_index as u64) {
                node.get("skin").and_then(Value::as_u64).map(|s| s as usize)
            } else {
                None
            }
        });
        for part in parts.iter().filter(|part| part.mesh_index == mesh_index) {
            let data = &part.data;
            let posed: Vec<[f64; 3]> = match (skin_index, &data.joints, &data.weights) {
                (Some(skin_index), Some(joints), Some(weights)) => {
                    let skin = geom::extract_skin(doc, skin_index)?;
                    let joint_matrices: Vec<[f32; 16]> = skin
                        .joint_nodes
                        .iter()
                        .zip(skin.inverse_bind.iter())
                        .map(|(node, ibm)| geom::mat4_mul(&worlds[*node], ibm))
                        .collect();
                    data.positions
                        .iter()
                        .enumerate()
                        .map(|(vertex, position)| {
                            let mut blended = [0.0f64; 3];
                            for slot in 0..4 {
                                let weight = weights[vertex][slot] as f64;
                                if weight == 0.0 {
                                    continue;
                                }
                                let matrix = &joint_matrices[joints[vertex][slot] as usize];
                                let moved = geom::transform_point(matrix, *position);
                                for axis in 0..3 {
                                    blended[axis] += weight * moved[axis] as f64;
                                }
                            }
                            blended
                        })
                        .collect()
                }
                _ => data
                    .positions
                    .iter()
                    .map(|p| [p[0] as f64, p[1] as f64, p[2] as f64])
                    .collect(),
            };
            for triangle in data.indices.chunks_exact(3) {
                let (a, b, c) = (
                    posed[triangle[0] as usize],
                    posed[triangle[1] as usize],
                    posed[triangle[2] as usize],
                );
                let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let cross = [
                    ab[1] * ac[2] - ab[2] * ac[1],
                    ab[2] * ac[0] - ab[0] * ac[2],
                    ab[0] * ac[1] - ab[1] * ac[0],
                ];
                total += 0.5 * (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
            }
        }
    }
    Ok(total)
}

/// Run the battery on a rigged GLB, natively. `work_dir` is
/// created for caller artefacts (the bone map is computed in
/// memory now; no stage files are written there). The record
/// is returned and also written to `sidecar_path`, in the
/// former stage sidecar's shape.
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
    let bytes = std::fs::read(rig_path).map_err(|err| MeshfitError::Io {
        path: rig_path.to_string_lossy().into_owned(),
        detail: err.to_string(),
    })?;
    let input_hash = format!("sha256:{}", crate::hash::sha256_hex(&bytes));
    let doc = GlbDocument::parse(&bytes)?;
    // The rig's first skin is the battery's subject (the stage
    // imported the whole scene and measured every mesh; the
    // estate's rigged GLBs carry one skin).
    let skin = geom::extract_skin(&doc, 0)?;
    let bone_map = bone_map_for_set(set);
    let mut records: Vec<BatteryPose> = Vec::with_capacity(BATTERY_POSES.len() + 1);
    let mut rest_area: Option<f32> = None;
    let mut poses: Vec<(String, Option<String>, Option<String>, f32, Option<usize>)> =
        vec![("rest".to_string(), None, None, 0.0, None)];
    for (bone, axis, degrees) in BATTERY_POSES {
        poses.push((
            format!("{bone}_{}", *degrees as i32),
            Some(bone.to_string()),
            bone_map.get(*bone).cloned(),
            *degrees,
            Some(*axis),
        ));
    }
    for (label, bone, rig_bone, degrees, axis) in &poses {
        let (surface_area, status) = if let (Some(rig_bone), Some(axis)) = (rig_bone, axis) {
            match skin.joint_names.iter().position(|name| name == rig_bone) {
                Some(slot) => {
                    let mut pose_map = std::collections::HashMap::new();
                    pose_map.insert(
                        skin.joint_nodes[slot],
                        axis_quaternion(*axis, *degrees),
                    );
                    let worlds = posed_world_transforms(&doc, &pose_map)?;
                    (Some(posed_surface_area(&doc, &worlds)? as f32), None)
                }
                None => (None, Some(format!("missing bone {rig_bone}"))),
            }
        } else {
            let worlds = posed_world_transforms(&doc, &std::collections::HashMap::new())?;
            (Some(posed_surface_area(&doc, &worlds)? as f32), None)
        };
        if label == "rest" {
            rest_area = surface_area;
        }
        records.push(BatteryPose {
            pose: label.clone(),
            bone: bone.clone(),
            rig_bone: rig_bone.clone(),
            degrees: *degrees,
            surface_area,
            area_delta_vs_rest: match (surface_area, rest_area) {
                (Some(area), Some(rest)) => Some(area - rest),
                _ => None,
            },
            status,
            render: None,
        });
    }
    let record = BatteryRecord {
        stage: "A10.1-bend-battery".to_string(),
        input: input_hash,
        render_size: BATTERY_RENDER_SIZE,
        poses: records,
    };
    let sidecar = serde_json::to_string_pretty(&record).map_err(|err| MeshfitError::GlbStructure {
        detail: format!("battery sidecar: {err}"),
    })?;
    std::fs::write(sidecar_path, sidecar).map_err(|err| MeshfitError::Io {
        path: sidecar_path.to_string_lossy().into_owned(),
        detail: err.to_string(),
    })?;
    Ok(record)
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
