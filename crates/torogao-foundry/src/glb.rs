//! The foundry GLB writer.
//!
//! Emits the same document shape the Blender glTF exporter
//! produces for these two builders (fitted against the oracle
//! GLBs): one skin, alphabetical meshes, per-face-material
//! primitives, vertex splitting keyed on (vertex, fan, face
//! colour) — the fan key carries Blender's loop-normal splits
//! at non-manifold welds — COLOR_0 as the exporter's all-white
//! default attribute and COLOR_1 as the real per-corner
//! palette colours, morph targets as dense accessors (the
//! exporter writes sparse; the values are the same), node TRS
//! from the solved armature.
//!
//! The one deliberate divergence is provenance: `asset.generator`
//! names this crate, not the Khronos Blender I/O.

use crate::armature::{SolvedArmature, inverse_bind_matrices, joints_order};
use crate::geom::V3;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io;

#[derive(Clone, Debug)]
pub struct Material {
    pub name: String,
    pub base_color: [f64; 4],
    pub roughness: f64,
    pub metallic: f64,
    pub double_sided: bool,
}

#[derive(Clone, Debug)]
pub struct MorphSet {
    pub names: Vec<String>,
    /// Per target: per-source-vertex position delta (Blender
    /// space, unquantised). The writer applies the Blender
    /// storage quantisation (f32 absolute key coords minus f32
    /// basis coords) when emitting.
    pub deltas: Vec<Vec<V3>>,
    /// Per target: per-source-vertex, per-fan normal delta
    /// (Blender space), emitted as-is in f32. None -> no NORMAL
    /// in targets.
    pub normal_deltas: Option<Vec<Vec<Vec<V3>>>>,
}

#[derive(Clone, Debug)]
pub struct MeshIn {
    pub name: String,
    pub verts: Vec<V3>,
    /// (polygon vertex indices, source material slot)
    pub faces: Vec<(Vec<u32>, usize)>,
    /// Per face, per corner: the fan id of that corner (see
    /// normals::fan_partition), parallel to `faces`.
    pub corner_fan: Vec<Vec<u32>>,
    /// Per source vertex, per fan normals.
    pub normals: Vec<Vec<V3>>,
    /// Source material slots in first-appearance order:
    /// (name, linear RGBA colour).
    pub src_materials: Vec<(String, [f64; 4])>,
    pub out_materials: Vec<Material>,
    /// Source slot -> emitted material index.
    pub slot_map: Vec<usize>,
    pub vertex_colours: bool,
    pub uv: Option<Vec<(f64, f64)>>,
    /// Per source vertex: (bone-table index, weight) in export
    /// slot order (descending weight; the caller resolves ties).
    /// The writer remaps bone-table indices to skin-joint indices
    /// (JOINTS_0 addresses the skin's joints array, not the bone
    /// table).
    pub skin: Vec<Vec<(u16, f32)>>,
    pub morphs: Option<MorphSet>,
}

pub struct ArmatureIn {
    pub name: String,
    pub bones: Vec<crate::armature::Bone>,
    pub solved: SolvedArmature,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SceneShape {
    /// Character builder: meshes and root bones are children of
    /// the armature node, which is the single scene root.
    MeshesUnderArmature,
    /// Template builder: mesh nodes and the armature node are
    /// all scene roots.
    MeshesAtRoot,
}

struct Buf {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Buf {
    fn new() -> Self {
        Buf {
            data: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }
    fn align(&mut self) {
        while self.data.len() % 4 != 0 {
            self.data.push(0);
        }
    }
    /// Append raw bytes as a new bufferView + accessor; returns
    /// the accessor index.
    fn push_accessor(
        &mut self,
        bytes: &[u8],
        component_type: u32,
        acc_type: &str,
        count: usize,
        normalized: bool,
        minmax: Option<(Vec<f64>, Vec<f64>)>,
    ) -> usize {
        self.align();
        let offset = self.data.len();
        self.data.extend_from_slice(bytes);
        let view = self.views.len();
        self.views.push(json!({
            "buffer": 0,
            "byteLength": bytes.len(),
            "byteOffset": offset,
        }));
        let mut acc = json!({
            "bufferView": view,
            "componentType": component_type,
            "count": count,
            "type": acc_type,
        });
        if normalized {
            acc["normalized"] = json!(true);
        }
        if let Some((mn, mx)) = minmax {
            acc["min"] = json!(mn);
            acc["max"] = json!(mx);
        }
        self.accessors.push(acc);
        self.accessors.len() - 1
    }
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(v.len() * 4);
    for x in v {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b
}
fn u16_bytes(v: &[u16]) -> Vec<u8> {
    let mut b = Vec::with_capacity(v.len() * 2);
    for x in v {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b
}
fn u8_bytes(v: &[u8]) -> Vec<u8> {
    v.to_vec()
}
fn u32_bytes(v: &[u32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(v.len() * 4);
    for x in v {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b
}

fn gl(v: &V3) -> [f32; 3] {
    [v.x() as f32, v.z() as f32, (-v.y()) as f32]
}

/// Fan triangulation: (vertex, fan) corners, same fan pattern.
fn triangulate_fans(face: &[u32], fans: &[u32]) -> Vec<[(u32, u32); 3]> {
    let mut out = Vec::new();
    for i in 1..face.len() - 1 {
        out.push([
            (face[0], fans[0]),
            (face[i], fans[i]),
            (face[i + 1], fans[i + 1]),
        ]);
    }
    out
}

struct ExportedMesh {
    json: Value,
}

fn export_mesh(
    buf: &mut Buf,
    mesh: &MeshIn,
    registry: &mut Vec<Material>,
    joint_remap: &[u16],
) -> ExportedMesh {
    // Global material indices for this mesh's emitted slots.
    let mut reg_map: Vec<usize> = Vec::with_capacity(mesh.out_materials.len());
    for mat in &mesh.out_materials {
        reg_map.push(match registry.iter().position(|m| m.name == mat.name) {
            Some(i) => i,
            None => {
                registry.push(mat.clone());
                registry.len() - 1
            }
        });
    }
    // Vertex splitting: key = (source vertex, fan, source slot
    // colour when vertex colours are emitted).
    let mut key_to_idx: HashMap<(u32, u32, usize), u32> = HashMap::new();
    let mut src_of: Vec<u32> = Vec::new();
    let mut fan_of: Vec<u32> = Vec::new();
    let mut slot_of: Vec<usize> = Vec::new();
    // Per emitted material: index list.
    let mut prim_indices: Vec<Vec<u32>> = vec![Vec::new(); mesh.out_materials.len()];
    for (fi, (face, src_slot)) in mesh.faces.iter().enumerate() {
        let out_slot = mesh.slot_map[*src_slot];
        for tri in triangulate_fans(face, &mesh.corner_fan[fi]) {
            for (corner, fan) in tri {
                let key = (corner, fan, if mesh.vertex_colours { *src_slot } else { 0 });
                let idx = *key_to_idx.entry(key).or_insert_with(|| {
                    src_of.push(corner);
                    fan_of.push(fan);
                    slot_of.push(*src_slot);
                    (src_of.len() - 1) as u32
                });
                prim_indices[out_slot].push(idx);
            }
        }
    }
    let n = src_of.len();
    // POSITION (+ min/max)
    let mut pos: Vec<f32> = Vec::with_capacity(n * 3);
    let mut mn = [f64::INFINITY; 3];
    let mut mx = [f64::NEG_INFINITY; 3];
    for &s in &src_of {
        let p = gl(&mesh.verts[s as usize]);
        for i in 0..3 {
            mn[i] = mn[i].min(p[i] as f64);
            mx[i] = mx[i].max(p[i] as f64);
        }
        pos.extend_from_slice(&p);
    }
    let pos_acc = buf.push_accessor(
        &f32_bytes(&pos),
        5126,
        "VEC3",
        n,
        false,
        Some((mn.to_vec(), mx.to_vec())),
    );
    let mut nor: Vec<f32> = Vec::with_capacity(n * 3);
    for (i, &s) in src_of.iter().enumerate() {
        nor.extend_from_slice(&gl(&mesh.normals[s as usize][fan_of[i] as usize]));
    }
    let nor_acc = buf.push_accessor(&f32_bytes(&nor), 5126, "VEC3", n, false, None);
    let mut attrs = serde_json::Map::new();
    attrs.insert("POSITION".into(), json!(pos_acc));
    attrs.insert("NORMAL".into(), json!(nor_acc));
    if let Some(uvs) = &mesh.uv {
        let mut uv: Vec<f32> = Vec::with_capacity(n * 2);
        for &s in &src_of {
            let (u, v) = uvs[s as usize];
            uv.push(u as f32);
            uv.push((1.0 - v) as f32);
        }
        let acc = buf.push_accessor(&f32_bytes(&uv), 5126, "VEC2", n, false, None);
        attrs.insert("TEXCOORD_0".into(), json!(acc));
    }
    if mesh.vertex_colours {
        // COLOR_0: the exporter's all-white default (u8).
        let white = vec![255u8; n * 4];
        let acc0 = buf.push_accessor(&u8_bytes(&white), 5121, "VEC4", n, true, None);
        attrs.insert("COLOR_0".into(), json!(acc0));
        // COLOR_1: the real palette colours (u16 normalised).
        let mut c1: Vec<u16> = Vec::with_capacity(n * 4);
        for (i, _) in src_of.iter().enumerate() {
            let col = mesh.src_materials[slot_of[i]].1;
            for c in col {
                c1.push((c.clamp(0.0, 1.0) * 65535.0).round() as u16);
            }
        }
        let acc1 = buf.push_accessor(&u16_bytes(&c1), 5123, "VEC4", n, true, None);
        attrs.insert("COLOR_1".into(), json!(acc1));
    }
    // Skin (bone-table indices remapped to skin-joint indices)
    let max_joint = mesh
        .skin
        .iter()
        .flatten()
        .map(|(j, _)| joint_remap[*j as usize])
        .max()
        .unwrap_or(0);
    if max_joint < 256 {
        let mut j: Vec<u8> = Vec::with_capacity(n * 4);
        for &s in &src_of {
            let infl = &mesh.skin[s as usize];
            for k in 0..4 {
                j.push(if k < infl.len() {
                    joint_remap[infl[k].0 as usize] as u8
                } else {
                    0
                });
            }
        }
        let acc = buf.push_accessor(&u8_bytes(&j), 5121, "VEC4", n, false, None);
        attrs.insert("JOINTS_0".into(), json!(acc));
    } else {
        let mut j: Vec<u16> = Vec::with_capacity(n * 4);
        for &s in &src_of {
            let infl = &mesh.skin[s as usize];
            for k in 0..4 {
                j.push(if k < infl.len() {
                    joint_remap[infl[k].0 as usize]
                } else {
                    0
                });
            }
        }
        let acc = buf.push_accessor(&u16_bytes(&j), 5123, "VEC4", n, false, None);
        attrs.insert("JOINTS_0".into(), json!(acc));
    }
    let mut w: Vec<f32> = Vec::with_capacity(n * 4);
    for &s in &src_of {
        let infl = &mesh.skin[s as usize];
        for k in 0..4 {
            w.push(if k < infl.len() { infl[k].1 } else { 0.0 });
        }
    }
    let w_acc = buf.push_accessor(&f32_bytes(&w), 5126, "VEC4", n, false, None);
    attrs.insert("WEIGHTS_0".into(), json!(w_acc));
    // Morph targets
    let mut targets_json: Vec<Value> = Vec::new();
    if let Some(morphs) = &mesh.morphs {
        for (ti, delta) in morphs.deltas.iter().enumerate() {
            let mut tp: Vec<f32> = Vec::with_capacity(n * 3);
            for &s in &src_of {
                let v = mesh.verts[s as usize];
                let d = delta[s as usize];
                // Blender stores f32 absolute key coords; the
                // exporter emits key - basis in that arithmetic.
                let q = [
                    (v.0[0] as f32 + d.0[0] as f32) - v.0[0] as f32,
                    (v.0[1] as f32 + d.0[1] as f32) - v.0[1] as f32,
                    (v.0[2] as f32 + d.0[2] as f32) - v.0[2] as f32,
                ];
                // Blender (x,y,z) -> glTF (x,z,-y)
                tp.extend_from_slice(&[q[0], q[2], -q[1]]);
            }
            let p_acc = buf.push_accessor(&f32_bytes(&tp), 5126, "VEC3", n, false, None);
            let mut t = serde_json::Map::new();
            t.insert("POSITION".into(), json!(p_acc));
            if let Some(nd) = &morphs.normal_deltas {
                let d = &nd[ti];
                let mut tn: Vec<f32> = Vec::with_capacity(n * 3);
                for (i, &s) in src_of.iter().enumerate() {
                    let dd = gl(&d[s as usize][fan_of[i] as usize]);
                    tn.extend_from_slice(&dd);
                }
                let n_acc = buf.push_accessor(&f32_bytes(&tn), 5126, "VEC3", n, false, None);
                t.insert("NORMAL".into(), json!(n_acc));
            }
            targets_json.push(Value::Object(t));
        }
    }
    // Primitives
    let use_u32 = n > 65535;
    let mut prims: Vec<Value> = Vec::new();
    for (mi, idxs) in prim_indices.iter().enumerate() {
        if idxs.is_empty() {
            continue;
        }
        let i_acc = if use_u32 {
            buf.push_accessor(&u32_bytes(idxs), 5125, "SCALAR", idxs.len(), false, None)
        } else {
            buf.push_accessor(
                &u16_bytes(&idxs.iter().map(|&i| i as u16).collect::<Vec<_>>()),
                5123,
                "SCALAR",
                idxs.len(),
                false,
                None,
            )
        };
        let mut prim = json!({
            "attributes": Value::Object(attrs.clone()),
            "indices": i_acc,
            "material": reg_map[mi],
            "mode": 4,
        });
        if !targets_json.is_empty() {
            prim["targets"] = json!(targets_json);
        }
        prims.push(prim);
    }
    let mut mesh_json = json!({
        "name": mesh.name,
        "primitives": prims,
    });
    if let Some(morphs) = &mesh.morphs {
        mesh_json["extras"] = json!({ "targetNames": morphs.names });
    }
    ExportedMesh { json: mesh_json }
}

pub fn write_glb(
    path: &std::path::Path,
    meshes: &[MeshIn],
    armature: &ArmatureIn,
    shape: SceneShape,
) -> io::Result<()> {
    let mut buf = Buf::new();
    let mut registry: Vec<Material> = Vec::new();
    // Skin-joint order and the bone-table -> joint-index remap.
    let order = joints_order(&armature.bones);
    let mut joint_remap = vec![0u16; armature.bones.len()];
    for (pos, &bone_idx) in order.iter().enumerate() {
        joint_remap[bone_idx] = pos as u16;
    }
    let mut mesh_jsons = Vec::new();
    for m in meshes {
        mesh_jsons.push(export_mesh(&mut buf, m, &mut registry, &joint_remap).json);
    }
    // IBM accessor
    let ibms = inverse_bind_matrices(&armature.solved, &order);
    let mut ibm_flat: Vec<f32> = Vec::with_capacity(ibms.len() * 16);
    for m in &ibms {
        for x in m {
            ibm_flat.push(*x as f32);
        }
    }
    let ibm_acc = buf.push_accessor(&f32_bytes(&ibm_flat), 5126, "MAT4", ibms.len(), false, None);
    // Nodes: bones first (bone-table order), then meshes, then armature.
    let nb = armature.bones.len();
    let mut nodes: Vec<Value> = Vec::new();
    let mut children_of: Vec<Vec<usize>> = vec![Vec::new(); nb];
    let mut roots: Vec<usize> = Vec::new();
    for (i, b) in armature.bones.iter().enumerate() {
        match b.parent {
            Some(p) => children_of[p].push(i),
            None => roots.push(i),
        }
    }
    for v in children_of.iter_mut() {
        v.sort_by(|&a, &b| armature.bones[a].name.cmp(&armature.bones[b].name));
    }
    roots.sort_by(|&a, &b| armature.bones[a].name.cmp(&armature.bones[b].name));
    for (i, b) in armature.bones.iter().enumerate() {
        let (t, r) = armature.solved.local_trs[i];
        let mut node = json!({
            "name": b.name,
            "rotation": [r.x, r.y, r.z, r.w],
            "translation": [t.x(), t.y(), t.z()],
        });
        if !children_of[i].is_empty() {
            node["children"] = json!(children_of[i]);
        }
        nodes.push(node);
    }
    let mut mesh_node_idx: Vec<usize> = Vec::new();
    for (mi, m) in meshes.iter().enumerate() {
        let idx = nodes.len();
        mesh_node_idx.push(idx);
        nodes.push(json!({
            "mesh": mi,
            "name": m.name,
            "skin": 0,
        }));
    }
    let arm_node_idx = nodes.len();
    let mut arm_node = json!({ "name": armature.name });
    match shape {
        SceneShape::MeshesUnderArmature => {
            let mut ch: Vec<usize> = mesh_node_idx.clone();
            ch.extend(roots.iter().copied());
            arm_node["children"] = json!(ch);
            nodes.push(arm_node);
        }
        SceneShape::MeshesAtRoot => {
            arm_node["children"] = json!(roots);
            nodes.push(arm_node);
        }
    }
    let joint_nodes: Vec<usize> = order.clone();
    let skin = json!({
        "inverseBindMatrices": ibm_acc,
        "joints": joint_nodes,
        "name": armature.name,
    });
    let scene_nodes: Vec<usize> = match shape {
        SceneShape::MeshesUnderArmature => vec![arm_node_idx],
        SceneShape::MeshesAtRoot => {
            let mut v = mesh_node_idx.clone();
            v.push(arm_node_idx);
            v
        }
    };
    let materials: Vec<Value> = registry
        .iter()
        .map(|mat| {
            let mut mj = json!({
                "name": mat.name,
                "pbrMetallicRoughness": {
                    "baseColorFactor": mat.base_color,
                    "metallicFactor": mat.metallic,
                    "roughnessFactor": mat.roughness,
                },
            });
            if mat.double_sided {
                mj["doubleSided"] = json!(true);
            }
            mj
        })
        .collect();
    let doc = json!({
        "accessors": buf.accessors,
        "asset": { "generator": "torogao-foundry", "version": "2.0" },
        "bufferViews": buf.views,
        "buffers": [{ "byteLength": buf.data.len() }],
        "materials": materials,
        "meshes": mesh_jsons,
        "nodes": nodes,
        "scene": 0,
        "scenes": [{ "name": "Scene", "nodes": scene_nodes }],
        "skins": [skin],
    });
    let json_bytes = serde_json::to_vec(&doc).map_err(io::Error::other)?;
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    let json_padded = json_bytes.len().div_ceil(4) * 4;
    let bin_padded = buf.data.len().div_ceil(4) * 4;
    let total = 12 + 8 + json_padded + 8 + bin_padded;
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_padded as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.resize(12 + 8 + json_padded, b' ');
    out.extend_from_slice(&(bin_padded as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&buf.data);
    out.resize(total, 0);
    std::fs::write(path, out)
}
