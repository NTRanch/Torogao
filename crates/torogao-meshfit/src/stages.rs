//! Native stage routes — the replacement for the crate's
//! former Blender-host stage scripts (`tools/blender/*.py`,
//! removed by the Class 5 Python walk, 2026-12-28).
//!
//! Each function here produces the same artefact the Blender
//! stage produced — same GLB layout contract, same sidecar
//! record shape — from the crate's own geometry code, addressing
//! parts by census name in the GLB document itself. The Blender
//! scripts addressed parts through Blender's scene namespace,
//! where an imported part's name is silently suffixed on
//! collision (`body` -> `body.001`): the conform and transfer
//! stages could not run at all when base and donor carried the
//! same part name, which is the canonical case, and
//! `carry_morphs.py` called `bpy.ops.object.modifier_apply_as_shape`,
//! an operator that does not exist in Blender 5.3. Parity against
//! the Blender oracle (primo `/opt/Blender` 5.3.0, headless) is
//! recorded in the Class 5 account: conform positions, armature
//! joint positions, and battery surface areas agree within the
//! tolerances the consuming gates already use; where the Blender
//! stage's own output was defective (empty transfer group list,
//! whole-scene export), the native route produces the artefact
//! the stage's contract describes and the divergence is named
//! there, not hidden.
//!
//! Document rebuilds carry geometry, skinning, and morph
//! targets; materials, animations, and non-geometry attributes
//! (COLOR, TANGENT) are outside the stage contract and are not
//! carried — the Blender stages' re-export dropped them too.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{MeshfitError, Result};
use crate::geom::{self, MeshPart, PrimitiveData};
use crate::glb::GlbDocument;
use crate::glb_build::BinSink;
use crate::hash::geometry_hash;
use crate::morphs::carry_morphs_for_set;
use crate::surface::SurfaceIndex;
use crate::transfer::{build_correspondence, transfer_weights};

fn structure(detail: String) -> MeshfitError {
    MeshfitError::GlbStructure { detail }
}

/// Find a part by its census name (`<mesh>#<primitive>`); a bare
/// mesh name matches that mesh's first primitive. Named sets
/// only (Wrap W-3): never scene order, never selection.
pub fn find_part<'a>(parts: &'a [MeshPart], part_name: &str) -> Result<&'a MeshPart> {
    if let Some(part) = parts.iter().find(|part| part.name == part_name) {
        return Ok(part);
    }
    let stem = part_name.split('#').next().unwrap_or(part_name);
    parts
        .iter()
        .find(|part| part.name.split('#').next() == Some(stem))
        .ok_or_else(|| {
            structure(format!(
                "no part named {part_name} among {:?}",
                parts.iter().map(|part| part.name.clone()).collect::<Vec<_>>()
            ))
        })
}

/// The skin index attached to the node that draws `mesh_index`,
/// when the document binds one.
fn skin_for_mesh(doc: &GlbDocument, mesh_index: usize) -> Option<usize> {
    doc.json
        .get("nodes")
        .and_then(Value::as_array)?
        .iter()
        .find(|node| node.get("mesh").and_then(Value::as_u64) == Some(mesh_index as u64))
        .and_then(|node| node.get("skin").and_then(Value::as_u64))
        .map(|skin| skin as usize)
}

/// Rebuild a document with one part's decoded data replaced.
/// Every other part is re-emitted from its decoded form; node
/// transforms, hierarchy, scenes, and skins are carried from
/// the source document (skin IBMs are re-emitted from their
/// decoded values). See the module doc for what is not carried.
pub fn rebuild_with_part(
    doc: &GlbDocument,
    replace_mesh: usize,
    replace_primitive: usize,
    replacement: &PrimitiveData,
) -> Result<GlbDocument> {
    let parts = geom::extract_parts(doc)?;
    let mut sink = BinSink::new();
    let meshes_json = doc
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .ok_or_else(|| structure("document has no meshes array".to_string()))?;
    let mut meshes: Vec<Value> = Vec::with_capacity(meshes_json.len());
    for (mesh_index, mesh) in meshes_json.iter().enumerate() {
        let primitives_json = mesh
            .get("primitives")
            .and_then(Value::as_array)
            .ok_or_else(|| structure(format!("mesh {mesh_index} has no primitives")))?;
        let mut primitives: Vec<Value> = Vec::with_capacity(primitives_json.len());
        let mut target_names: Vec<String> = Vec::new();
        for primitive_index in 0..primitives_json.len() {
            let part = parts
                .iter()
                .find(|part| part.mesh_index == mesh_index && part.primitive_index == primitive_index)
                .ok_or_else(|| structure(format!("part {mesh_index}#{primitive_index} undecodable")))?;
            let data = if mesh_index == replace_mesh && primitive_index == replace_primitive {
                replacement
            } else {
                &part.data
            };
            primitives.push(emit_primitive(&mut sink, data));
            if !data.morph_names.is_empty() {
                target_names = data.morph_names.clone();
            }
        }
        let mut mesh_out = json!({ "primitives": primitives });
        if let Some(name) = mesh.get("name") {
            mesh_out["name"] = name.clone();
        }
        if !target_names.is_empty() {
            mesh_out["extras"] = json!({ "targetNames": target_names });
        }
        meshes.push(mesh_out);
    }
    // Skins: re-emit IBM accessors from decoded values; joint
    // lists and skeleton roots carry over by index.
    let mut skins: Vec<Value> = Vec::new();
    if let Some(skins_json) = doc.json.get("skins").and_then(Value::as_array) {
        for (skin_index, skin) in skins_json.iter().enumerate() {
            let info = geom::extract_skin(doc, skin_index)?;
            let ibm = sink.accessor_mat4(&info.inverse_bind);
            let mut skin_out = json!({
                "joints": skin.get("joints").cloned().unwrap_or(Value::Null),
                "inverseBindMatrices": ibm,
            });
            if let Some(skeleton) = skin.get("skeleton") {
                skin_out["skeleton"] = skeleton.clone();
            }
            if let Some(name) = skin.get("name") {
                skin_out["name"] = name.clone();
            }
            skins.push(skin_out);
        }
    }
    let mut out = json!({
        "asset": { "version": "2.0", "generator": "torogao-meshfit native stage" },
        "nodes": doc.json.get("nodes").cloned().unwrap_or(json!([])),
        "meshes": meshes,
        "buffers": [{ "byteLength": sink.bin().len().div_ceil(4) * 4 }],
        "bufferViews": sink.buffer_views(),
        "accessors": sink.accessors(),
    });
    if let Some(scene) = doc.json.get("scene") {
        out["scene"] = scene.clone();
    }
    if let Some(scenes) = doc.json.get("scenes") {
        out["scenes"] = scenes.clone();
    }
    if !skins.is_empty() {
        out["skins"] = json!(skins);
    }
    Ok(GlbDocument {
        json: out,
        bin: sink.bin().to_vec(),
    })
}

/// Emit one primitive's accessors into the sink and return its
/// glTF primitive object.
fn emit_primitive(sink: &mut BinSink, data: &PrimitiveData) -> Value {
    let position = sink.accessor_vec3(&data.positions);
    let mut attributes = json!({ "POSITION": position });
    if let Some(normals) = &data.normals {
        attributes["NORMAL"] = json!(sink.accessor_vec3(normals));
    }
    if let Some(uvs) = &data.uvs {
        attributes["TEXCOORD_0"] = json!(sink.accessor_vec2(uvs));
    }
    if let Some(joints) = &data.joints {
        attributes["JOINTS_0"] = json!(sink.accessor_vec4_u16(joints));
    }
    if let Some(weights) = &data.weights {
        attributes["WEIGHTS_0"] = json!(sink.accessor_vec4_f32(weights));
    }
    let indices = sink.accessor_indices(&data.indices);
    let mut primitive = json!({ "attributes": attributes, "indices": indices, "mode": 4 });
    if !data.morph_positions.is_empty() {
        let targets: Vec<Value> = data
            .morph_positions
            .iter()
            .map(|deltas| json!({ "POSITION": sink.accessor_vec3(deltas) }))
            .collect();
        primitive["targets"] = json!(targets);
    }
    primitive
}

// ---------------------------------------------------------------------
// S2 — armature construction (replaces fit_skeleton.py)

/// One joint of the skeleton document the crate emits for S2:
/// glTF-space position, parent by name (canonical order).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkeletonJoint {
    /// Joint name.
    pub name: String,
    /// Parent joint name, or null for a root.
    pub parent: Option<String>,
    /// Fitted position in glTF coordinates.
    pub position: [f32; 3],
}

/// The skeleton document (`{"joints": [...]}`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkeletonDoc {
    /// Joints in canonical order.
    pub joints: Vec<SkeletonJoint>,
}

/// Build the armature GLB for a fitted skeleton: one joint node
/// per joint (translation-only locals, so joint world positions
/// are exactly the fitted positions), a `canonical` root node,
/// and a skin whose inverse bind matrices are the inverses of
/// the joint world translations. Returns the document and the
/// stage sidecar record (the former `fit_skeleton.py` shape).
pub fn build_armature(skeleton: &SkeletonDoc) -> Result<(GlbDocument, Value)> {
    let index_of: BTreeMap<&str, usize> = skeleton
        .joints
        .iter()
        .enumerate()
        .map(|(index, joint)| (joint.name.as_str(), index))
        .collect();
    let mut sink = BinSink::new();
    let inverse_bind: Vec<[f32; 16]> = skeleton
        .joints
        .iter()
        .map(|joint| {
            let p = joint.position;
            [
                1.0, 0.0, 0.0, 0.0, //
                0.0, 1.0, 0.0, 0.0, //
                0.0, 0.0, 1.0, 0.0, //
                -p[0], -p[1], -p[2], 1.0,
            ]
        })
        .collect();
    let ibm = sink.accessor_mat4(&inverse_bind);
    let root_index = skeleton.joints.len();
    let mut nodes: Vec<Value> = Vec::with_capacity(skeleton.joints.len() + 1);
    let mut root_children: Vec<usize> = Vec::new();
    for (index, joint) in skeleton.joints.iter().enumerate() {
        let local = match &joint.parent {
            Some(parent) => {
                let parent_index = *index_of.get(parent.as_str()).ok_or_else(|| {
                    structure(format!("joint {} names unknown parent {parent}", joint.name))
                })?;
                let p = skeleton.joints[parent_index].position;
                [
                    joint.position[0] - p[0],
                    joint.position[1] - p[1],
                    joint.position[2] - p[2],
                ]
            }
            None => {
                root_children.push(index);
                joint.position
            }
        };
        let children: Vec<usize> = skeleton
            .joints
            .iter()
            .enumerate()
            .filter(|(_, child)| child.parent.as_deref() == Some(joint.name.as_str()))
            .map(|(child_index, _)| child_index)
            .collect();
        let mut node = json!({ "name": joint.name, "translation": local });
        if !children.is_empty() {
            node["children"] = json!(children);
        }
        nodes.push(node);
    }
    nodes.push(json!({ "name": "canonical", "children": root_children }));
    let document = json!({
        "asset": { "version": "2.0", "generator": "torogao-meshfit native stage" },
        "scene": 0,
        "scenes": [{ "nodes": [root_index] }],
        "nodes": nodes,
        "skins": [{
            "joints": (0..skeleton.joints.len()).collect::<Vec<usize>>(),
            "inverseBindMatrices": ibm,
            "skeleton": root_index,
        }],
        "buffers": [{ "byteLength": sink.bin().len().div_ceil(4) * 4 }],
        "bufferViews": sink.buffer_views(),
        "accessors": sink.accessors(),
    });
    let sidecar = json!({
        "stage": "S2-armature",
        "switches": { "export": { "export_format": "GLB", "export_apply": true, "export_yup": true } },
        "joint_count": skeleton.joints.len(),
        "joints": skeleton.joints.iter().map(|joint| joint.name.clone()).collect::<Vec<_>>(),
    });
    Ok((
        GlbDocument {
            json: document,
            bin: sink.bin().to_vec(),
        },
        sidecar,
    ))
}

// ---------------------------------------------------------------------
// S1 — shrinkwrap conform (replaces conform.py)

/// W-2 height tolerance: closer than this needs no rescale.
pub const CONFORM_HEIGHT_TOLERANCE: f64 = 0.001;

/// The S1 conform, natively: pre-align the donor to the base
/// part's height (uniform scale about the origin, recorded),
/// then move every base-part vertex to the nearest point on the
/// donor part's triangle surface — Blender's
/// `SHRINKWRAP / NEAREST_SURFACEPOINT` with offset 0, computed
/// on the GLB geometry directly. This is the *stage* route; the
/// pipeline's proportion-locked conform ([`crate::conform`])
/// remains the canonical per-character conform and is a
/// different, deliberately guarded operation.
pub fn conform_shrinkwrap(
    base: &GlbDocument,
    donor: &GlbDocument,
    part_name: &str,
) -> Result<(GlbDocument, Value)> {
    let base_parts = geom::extract_parts(base)?;
    let donor_parts = geom::extract_parts(donor)?;
    let base_part = find_part(&base_parts, part_name)?;
    let donor_part = find_part(&donor_parts, part_name)?;
    let height = |positions: &[[f32; 3]]| -> f64 {
        let (min, max) = geom::bounds(positions);
        (max[1] - min[1]) as f64
    };
    let base_height = height(&base_part.data.positions);
    let donor_height = height(&donor_part.data.positions);
    let mut applied_scale = 1.0f64;
    let donor_positions: Vec<[f32; 3]> = if donor_height > 0.0
        && (donor_height - base_height).abs() / base_height.max(1e-9) > CONFORM_HEIGHT_TOLERANCE
    {
        applied_scale = base_height / donor_height;
        donor_part
            .data
            .positions
            .iter()
            .map(|p| {
                [
                    (p[0] as f64 * applied_scale) as f32,
                    (p[1] as f64 * applied_scale) as f32,
                    (p[2] as f64 * applied_scale) as f32,
                ]
            })
            .collect()
    } else {
        donor_part.data.positions.clone()
    };
    let surface = SurfaceIndex::new(donor_positions, &donor_part.data.indices);
    let mut conformed = base_part.data.clone();
    for (index, position) in base_part.data.positions.iter().enumerate() {
        let (hit, _, _) = surface.closest_point(*position, f32::MAX, usize::MAX);
        if let Some(hit) = hit {
            conformed.positions[index] = hit.point;
        }
    }
    let out = rebuild_with_part(base, base_part.mesh_index, base_part.primitive_index, &conformed)?;
    let sidecar = json!({
        "stage": "S1-conform",
        "switches": {
            "wrap": { "type": "SHRINKWRAP", "wrap_method": "NEAREST_SURFACEPOINT", "offset": 0.0 },
            "export": { "export_format": "GLB", "export_apply": true, "export_yup": true },
        },
        "part": part_name,
        "alignment": {
            "base_height": base_height,
            "donor_height": donor_height,
            "applied_donor_scale": applied_scale,
        },
    });
    Ok((out, sidecar))
}

// ---------------------------------------------------------------------
// S3 — weight transfer + armature bind (replaces transfer_weights.py)

/// The S3 transfer, natively: weights move from the base part to
/// the target part through the crate's hash-bound nearest-vertex
/// correspondence ([`crate::transfer`], the canonical S3), joint
/// rows are remapped into the target document's skin by joint
/// *name* (named sets only, W-3), and the target part's node is
/// bound to that skin. Returns the document and the sidecar
/// record; `vertex_groups_transferred` lists the groups the
/// target actually carries after the transfer.
pub fn transfer_weights_stage(
    base: &GlbDocument,
    target: &GlbDocument,
    part_name: &str,
    armature_name: &str,
) -> Result<(GlbDocument, Value)> {
    let base_parts = geom::extract_parts(base)?;
    let target_parts = geom::extract_parts(target)?;
    let base_part = find_part(&base_parts, part_name)?;
    let target_part = find_part(&target_parts, part_name)?;
    let base_skin_index = skin_for_mesh(base, base_part.mesh_index)
        .ok_or_else(|| structure("base part carries no skin".to_string()))?;
    let target_skin_index = skin_for_mesh(target, target_part.mesh_index)
        .or_else(|| first_skin_with_root(target, armature_name))
        .ok_or_else(|| {
            structure(format!("no skin for armature {armature_name} in the target document"))
        })?;
    let base_skin = geom::extract_skin(base, base_skin_index)?;
    let target_skin = geom::extract_skin(target, target_skin_index)?;
    let expected = geometry_hash(&base_part.data.positions, &base_part.data.indices);
    let correspondence = build_correspondence(&base_part.data, &target_part.data, &expected)?;
    let result = transfer_weights(&base_part.data, &correspondence)?;
    // Remap joint rows from base-skin order into target-skin
    // order by joint name; a base joint with no namesake in the
    // target skin is a named refusal, never a silent drop.
    let mut remap: Vec<u16> = Vec::with_capacity(base_skin.joint_names.len());
    for name in &base_skin.joint_names {
        let target_slot = target_skin
            .joint_names
            .iter()
            .position(|candidate| candidate == name)
            .ok_or_else(|| {
                structure(format!(
                    "base joint {name} has no namesake in the target skin"
                ))
            })?;
        remap.push(target_slot as u16);
    }
    let mut moved = target_part.data.clone();
    moved.joints = Some(
        result
            .joints
            .iter()
            .map(|row| row.map(|joint| remap[joint as usize]))
            .collect(),
    );
    moved.weights = Some(result.weights.clone());
    let mut out = rebuild_with_part(target, target_part.mesh_index, target_part.primitive_index, &moved)?;
    bind_part_to_skin(&mut out, target_part.mesh_index, target_skin_index);
    let mut group_names: Vec<String> = target_skin.joint_names.clone();
    group_names.sort();
    let sidecar = json!({
        "stage": "S3-blender-transfer",
        "switches": {
            "transfer": { "type": "DATA_TRANSFER", "data_types_verts": ["VGROUP_WEIGHTS"] },
            "export": { "export_format": "GLB", "export_apply": true, "export_yup": true },
        },
        "part": part_name,
        "vertex_groups_transferred": group_names,
    });
    Ok((out, sidecar))
}

/// The first skin that belongs to the armature called `name`:
/// either the skin itself carries the name (Blender's glTF
/// export names the skin after its armature and omits the
/// `skeleton` field), or its skeleton root node does.
fn first_skin_with_root(doc: &GlbDocument, name: &str) -> Option<usize> {
    let skins = doc.json.get("skins").and_then(Value::as_array)?;
    let nodes = doc.json.get("nodes").and_then(Value::as_array)?;
    skins.iter().position(|skin| {
        skin.get("name").and_then(Value::as_str) == Some(name)
            || skin
                .get("skeleton")
                .and_then(Value::as_u64)
                .and_then(|root| nodes.get(root as usize))
                .and_then(|node| node.get("name"))
                .and_then(Value::as_str)
                == Some(name)
    })
}

/// Set the `skin` field of the node that draws `mesh_index`.
fn bind_part_to_skin(doc: &mut GlbDocument, mesh_index: usize, skin_index: usize) {
    if let Some(nodes) = doc.json.get_mut("nodes").and_then(Value::as_array_mut) {
        for node in nodes.iter_mut() {
            if node.get("mesh").and_then(Value::as_u64) == Some(mesh_index as u64) {
                node["skin"] = json!(skin_index);
            }
        }
    }
}

// ---------------------------------------------------------------------
// S4 — morph carry-over (replaces carry_morphs.py)

/// The W-8 correction layer's key name.
pub const CORRECTION_KEY: &str = "Correction";

/// The S4 carry, natively: the base face's shape keys are
/// re-derived on the target body through the crate's hash-bound
/// correspondence ([`crate::morphs`], the canonical S4 —
/// blend-don't-swap, W-10), and an empty `Correction` key is
/// appended last (W-8). A base face with no shape keys refuses,
/// as the Blender stage did. Returns the document and the
/// sidecar record.
pub fn carry_morphs_stage(
    base: &GlbDocument,
    face_part_name: &str,
    target: &GlbDocument,
    body_part_name: &str,
) -> Result<(GlbDocument, Value)> {
    let base_parts = geom::extract_parts(base)?;
    let target_parts = geom::extract_parts(target)?;
    let face = find_part(&base_parts, face_part_name)?;
    let body = find_part(&target_parts, body_part_name)?;
    if face.data.morph_names.is_empty() {
        return Err(structure("base face carries no shape keys".to_string()));
    }
    let expected = geometry_hash(&face.data.positions, &face.data.indices);
    let correspondence = build_correspondence(&face.data, &body.data, &expected)?;
    let names: Vec<&str> = face.data.morph_names.iter().map(String::as_str).collect();
    let (carried, _records) = carry_morphs_for_set(&face.data, &correspondence, &names)?;
    let mut moved = body.data.clone();
    moved.morph_names = carried.iter().map(|morph| morph.name.clone()).collect();
    moved.morph_positions = carried.iter().map(|morph| morph.deltas.clone()).collect();
    moved.morph_names.push(CORRECTION_KEY.to_string());
    moved
        .morph_positions
        .push(vec![[0.0; 3]; body.data.positions.len()]);
    let out = rebuild_with_part(target, body.mesh_index, body.primitive_index, &moved)?;
    let results: BTreeMap<String, String> = carried
        .iter()
        .map(|morph| (morph.name.clone(), "transferred".to_string()))
        .collect();
    let sidecar = json!({
        "stage": "S4-blender-morphs",
        "switches": { "export": { "export_format": "GLB", "export_apply": true, "export_yup": true } },
        "results": results,
        "failures": [],
        "correction_layer": CORRECTION_KEY,
    });
    Ok((out, sidecar))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc_from(json: Value, sink: &BinSink) -> GlbDocument {
        let mut json = json;
        json["buffers"] = json!([{ "byteLength": sink.bin().len().div_ceil(4) * 4 }]);
        json["bufferViews"] = json!(sink.buffer_views());
        json["accessors"] = json!(sink.accessors());
        GlbDocument { json, bin: sink.bin().to_vec() }
    }

    /// A box-side surface (8 corners, 8 triangles) as one part.
    fn quad_doc(name: &str, half: f32, height: f32) -> GlbDocument {
        let mut positions = Vec::new();
        for y in [0.0, height] {
            for (x, z) in [(-half, -half), (half, -half), (half, half), (-half, half)] {
                positions.push([x, y, z]);
            }
        }
        let mut indices: Vec<u32> = Vec::new();
        for side in 0..4u32 {
            let (a, b) = (side, (side + 1) % 4);
            let (a2, b2) = (a + 4, b + 4);
            indices.extend([a, a2, b, b, a2, b2]);
        }
        let data = PrimitiveData {
            positions,
            normals: None,
            uvs: None,
            indices,
            joints: None,
            weights: None,
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        };
        let mut sink = BinSink::new();
        let primitive = emit_primitive(&mut sink, &data);
        doc_from(
            json!({
                "asset": { "version": "2.0" },
                "scene": 0,
                "scenes": [{ "nodes": [0] }],
                "nodes": [{ "name": name, "mesh": 0 }],
                "meshes": [{ "name": name, "primitives": [primitive] }],
            }),
            &sink,
        )
    }

    /// Base doc: skinned `body` (skin order Spine1, Hips) plus a
    /// `face` part carrying one morph, `smile`.
    fn skinned_doc() -> GlbDocument {
        let positions = vec![
            [0.0, 0.0, 0.0],
            [0.2, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.2, 1.0, 0.0],
        ];
        let body = PrimitiveData {
            positions: positions.clone(),
            normals: None,
            uvs: None,
            indices: vec![0, 1, 2, 2, 1, 3],
            joints: Some(vec![[1, 0, 0, 0], [1, 0, 0, 0], [0, 1, 0, 0], [0, 1, 0, 0]]),
            weights: Some(vec![[1.0, 0.0, 0.0, 0.0]; 4]),
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        };
        let face = PrimitiveData {
            positions: positions.clone(),
            normals: None,
            uvs: None,
            indices: vec![0, 1, 2, 2, 1, 3],
            joints: None,
            weights: None,
            morph_names: vec!["smile".to_string()],
            morph_positions: vec![vec![[0.0, 0.05, 0.0]; 4]],
        };
        let mut sink = BinSink::new();
        let body_prim = emit_primitive(&mut sink, &body);
        let face_prim = emit_primitive(&mut sink, &face);
        let ibm = sink.accessor_mat4(&[
            [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        ]);
        doc_from(
            json!({
                "asset": { "version": "2.0" },
                "scene": 0,
                "scenes": [{ "nodes": [0, 1, 4] }],
                "nodes": [
                    { "name": "body", "mesh": 0, "skin": 0 },
                    { "name": "face", "mesh": 1 },
                    { "name": "Spine1", "translation": [0.0, 1.0, 0.0] },
                    { "name": "Hips", "translation": [0.0, 0.0, 0.0] },
                    { "name": "rig", "children": [2, 3] },
                ],
                "meshes": [
                    { "name": "body", "primitives": [body_prim] },
                    { "name": "face", "primitives": [face_prim], "extras": { "targetNames": ["smile"] } },
                ],
                "skins": [{ "joints": [2, 3], "inverseBindMatrices": ibm, "skeleton": 4 }],
            }),
            &sink,
        )
    }

    /// Target doc: the S2 armature (skin order Hips, Spine1)
    /// plus an unskinned `body` mesh over the same vertices.
    fn armature_target_doc() -> GlbDocument {
        let skeleton = SkeletonDoc {
            joints: vec![
                SkeletonJoint { name: "Hips".into(), parent: None, position: [0.0, 0.0, 0.0] },
                SkeletonJoint {
                    name: "Spine1".into(),
                    parent: Some("Hips".into()),
                    position: [0.0, 1.0, 0.0],
                },
            ],
        };
        let (mut doc, _) = build_armature(&skeleton).expect("armature builds");
        let data = PrimitiveData {
            positions: vec![
                [0.0, 0.0, 0.0],
                [0.2, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.2, 1.0, 0.0],
            ],
            normals: None,
            uvs: None,
            indices: vec![0, 1, 2, 2, 1, 3],
            joints: None,
            weights: None,
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        };
        // Rebuild the armature doc with the mesh added: emit the
        // primitive into a fresh sink and graft nodes/meshes in,
        // re-emitting the skin IBM into the same sink.
        let mut sink = BinSink::new();
        let primitive = emit_primitive(&mut sink, &data);
        let skin = geom::extract_skin(&doc, 0).expect("skin decodes");
        let ibm = sink.accessor_mat4(&skin.inverse_bind);
        doc.json["skins"][0]["inverseBindMatrices"] = json!(ibm);
        doc.json["meshes"] = json!([{ "name": "body", "primitives": [primitive] }]);
        let mesh_node = doc.json["nodes"].as_array().unwrap().len();
        doc.json["nodes"].as_array_mut().unwrap().push(json!({ "name": "body", "mesh": 0, "skin": 0 }));
        doc.json["scenes"][0]["nodes"].as_array_mut().unwrap().push(json!(mesh_node));
        doc.json["buffers"] = json!([{ "byteLength": sink.bin().len().div_ceil(4) * 4 }]);
        doc.json["bufferViews"] = json!(sink.buffer_views());
        doc.json["accessors"] = json!(sink.accessors());
        doc.bin = sink.bin().to_vec();
        doc
    }

    #[test]
    fn armature_glb_places_joints_at_the_fitted_positions() {
        let skeleton = SkeletonDoc {
            joints: vec![
                SkeletonJoint { name: "Hips".into(), parent: None, position: [0.0, 1.0, 0.0] },
                SkeletonJoint {
                    name: "Spine1".into(),
                    parent: Some("Hips".into()),
                    position: [0.0, 1.35, 0.0],
                },
                SkeletonJoint {
                    name: "Head".into(),
                    parent: Some("Spine1".into()),
                    position: [0.0, 1.7, 0.0],
                },
            ],
        };
        let (doc, sidecar) = build_armature(&skeleton).expect("armature builds");
        assert_eq!(sidecar["joint_count"], json!(3));
        let infos = geom::node_world_transforms(&doc).expect("world transforms");
        let skin = geom::extract_skin(&doc, 0).expect("skin decodes");
        assert_eq!(skin.joint_names, vec!["Hips", "Spine1", "Head"]);
        for (joint, node) in skeleton.joints.iter().zip(skin.joint_nodes.iter()) {
            let world = geom::transform_point(&infos[*node].world, [0.0, 0.0, 0.0]);
            assert_eq!(world, joint.position, "joint {} world position", joint.name);
        }
        let reparsed = GlbDocument::parse(&doc.to_bytes()).expect("GLB round-trips");
        assert_eq!(geom::extract_skin(&reparsed, 0).expect("skin").joint_names.len(), 3);
    }

    #[test]
    fn conform_shrinkwrap_scales_the_donor_and_snaps_to_its_surface() {
        let base = quad_doc("body", 0.2, 2.0);
        let donor = quad_doc("body", 0.3, 2.2);
        let (out, sidecar) = conform_shrinkwrap(&base, &donor, "body#0").expect("conform runs");
        assert_eq!(sidecar["stage"], json!("S1-conform"));
        let scale = sidecar["alignment"]["applied_donor_scale"].as_f64().unwrap();
        assert!((scale - 2.0 / 2.2).abs() < 1e-6, "scale {scale}");
        let parts = geom::extract_parts(&out).expect("parts decode");
        let part = find_part(&parts, "body#0").expect("part present");
        let half = (0.3 * (2.0 / 2.2)) as f32;
        for position in &part.data.positions {
            let on = (position[0].abs() - half).abs() < 1e-4 || (position[2].abs() - half).abs() < 1e-4;
            assert!(on, "vertex {position:?} not on the donor surface (half {half})");
        }
    }

    #[test]
    fn transfer_and_morph_stages_carry_by_name() {
        let base = skinned_doc();
        let target = armature_target_doc();
        let (out, sidecar) =
            transfer_weights_stage(&base, &target, "body#0", "canonical").expect("transfer runs");
        assert_eq!(sidecar["stage"], json!("S3-blender-transfer"));
        let groups = sidecar["vertex_groups_transferred"].as_array().unwrap();
        assert_eq!(groups.len(), 2, "both groups transferred: {sidecar}");
        let parts = geom::extract_parts(&out).expect("parts decode");
        let part = find_part(&parts, "body#0").expect("part present");
        let joints = part.data.joints.as_ref().expect("joints carried");
        // Base skin order is (Spine1, Hips); the target skin is
        // (Hips, Spine1). Base verts 0,1 ride joint row 1 (Hips
        // in base order) — after the by-name remap they must
        // ride target joint 0 (Hips), and verts 2,3 target 1.
        assert_eq!(joints[0][0], 0, "Hips remapped by name");
        assert_eq!(joints[2][0], 1, "Spine1 remapped by name");
        assert!(part.data.weights.is_some());

        let (out, sidecar) =
            carry_morphs_stage(&base, "face#0", &out, "body#0").expect("morph carry runs");
        assert_eq!(sidecar["correction_layer"], json!(CORRECTION_KEY));
        let parts = geom::extract_parts(&out).expect("parts decode");
        let part = find_part(&parts, "body#0").expect("part present");
        assert_eq!(part.data.morph_names.last().map(String::as_str), Some(CORRECTION_KEY));
        assert!(part.data.morph_names.contains(&"smile".to_string()));
    }
}
