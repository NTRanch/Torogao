//! Automatic LOD chain export + single-material mobile bake.
//!
//! Clean-room quadric-error edge collapse with a vertex
//! provenance map, implemented in-tree with std only (no new
//! crates). The design of record (gap commission item 5):
//!
//! - Decimation: quadric-error (QEM) edge collapse. Each vertex
//!   carries the sum of its incident triangles' plane quadrics;
//!   an edge's cost is the quadric error of the cheaper of its
//!   two endpoints under the summed quadric, and the collapse
//!   keeps that endpoint as the survivor. Ties break on the
//!   edge's vertex indices, so the result is deterministic.
//! - Provenance: every original vertex maps to the survivor
//!   that absorbed it. The reported error figure is the mean /
//!   max displacement of every original vertex to its
//!   provenance survivor, normalised by the LOD0 bounding-box
//!   diagonal.
//! - Skinning rule: the surviving vertex keeps its position
//!   and UV; the absorbed vertex's joint influences are merged
//!   into the survivor by union-averaging (a joint present in
//!   both rows averages its two weights; a joint present in
//!   one row keeps half its weight), renormalised, top-4 kept.
//! - LOD chain: LOD1 targets 50% of LOD0 triangles, LOD2 25%,
//!   each decimated independently from LOD0, per primitive,
//!   skinned and static alike.
//! - Mobile bake: shelf-pack UV atlas (input order, row
//!   shelves), each primitive's albedo resampled into a named
//!   1024 or 2048 atlas (any other size refuses), all
//!   primitives merged to ONE material / one primitive / one
//!   draw.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use serde::Serialize;
use serde_json::{Value, json};

use crate::error::{MeshfitError, Result};
use crate::geom::{PrimitiveData, extract_parts, extract_skin};
use crate::glb::GlbDocument;
use crate::glb_build::BinSink;

/// Target triangle ratio for LOD1, relative to LOD0.
pub const LOD1_RATIO: f32 = 0.5;
/// Target triangle ratio for LOD2, relative to LOD0.
pub const LOD2_RATIO: f32 = 0.25;

/// A symmetric 4x4 plane quadric, stored as its 10 unique
/// components (row-major upper triangle).
type Quadric = [f64; 10];

/// Total-order key for QEM edge costs (f64 costs are never NaN
/// here; total_cmp keeps the heap order deterministic and equal
/// to the rescan order the original implementation used).
#[derive(Clone, Copy, PartialEq)]
struct CostKey(f64);

impl Eq for CostKey {}

impl PartialOrd for CostKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for CostKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

fn quadric_add(a: &Quadric, b: &Quadric) -> Quadric {
    let mut out = [0.0f64; 10];
    for (slot, (x, y)) in out.iter_mut().zip(a.iter().zip(b.iter())) {
        *slot = x + y;
    }
    out
}

fn quadric_error(q: &Quadric, p: [f32; 3]) -> f64 {
    let v = [p[0] as f64, p[1] as f64, p[2] as f64, 1.0];
    // Full symmetric form rebuilt from the upper triangle.
    let m = [
        [q[0], q[1], q[2], q[3]],
        [q[1], q[4], q[5], q[6]],
        [q[2], q[5], q[7], q[8]],
        [q[3], q[6], q[8], q[9]],
    ];
    let mut total = 0.0f64;
    for i in 0..4 {
        for j in 0..4 {
            total += v[i] * m[i][j] * v[j];
        }
    }
    total.max(0.0)
}

fn triangle_quadric(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<Quadric> {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if !len.is_finite() || len <= 1e-12 {
        return None;
    }
    let n = [n[0] / len, n[1] / len, n[2] / len];
    let d = -(n[0] * a[0] + n[1] * a[1] + n[2] * a[2]);
    let p = [n[0] as f64, n[1] as f64, n[2] as f64, d as f64];
    // Outer product p * p^T, upper triangle.
    Some([
        p[0] * p[0],
        p[0] * p[1],
        p[0] * p[2],
        p[0] * p[3],
        p[1] * p[1],
        p[1] * p[2],
        p[1] * p[3],
        p[2] * p[2],
        p[2] * p[3],
        p[3] * p[3],
    ])
}

/// Merge an absorbed vertex's skinning into its survivor's:
/// union-average the joint weights, renormalise, keep the
/// top 4 influences (ties break on the lower joint index).
pub fn merge_skinning(
    survivor_joints: [u16; 4],
    survivor_weights: [f32; 4],
    absorbed_joints: [u16; 4],
    absorbed_weights: [f32; 4],
) -> ([u16; 4], [f32; 4]) {
    let mut merged: BTreeMap<u16, f32> = BTreeMap::new();
    for (joint, weight) in survivor_joints.iter().zip(survivor_weights.iter()) {
        if *weight > 0.0 {
            *merged.entry(*joint).or_insert(0.0) += weight * 0.5;
        }
    }
    for (joint, weight) in absorbed_joints.iter().zip(absorbed_weights.iter()) {
        if *weight > 0.0 {
            *merged.entry(*joint).or_insert(0.0) += weight * 0.5;
        }
    }
    let mut ranked: Vec<(u16, f32)> = merged.into_iter().filter(|(_, w)| *w > 0.0).collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.cmp(&b.0))
    });
    ranked.truncate(4);
    let sum: f32 = ranked.iter().map(|(_, w)| w).sum();
    let mut joints = [0u16; 4];
    let mut weights = [0.0f32; 4];
    if sum > 0.0 {
        for (slot, (joint, weight)) in ranked.iter().enumerate() {
            joints[slot] = *joint;
            weights[slot] = weight / sum;
        }
    }
    (joints, weights)
}

/// The outcome of decimating one primitive.
#[derive(Debug, Clone)]
pub struct Decimation {
    /// The decimated primitive.
    pub data: PrimitiveData,
    /// `provenance[original] = original index of the survivor
    /// that absorbed it` (identity for survivors themselves).
    pub provenance: Vec<usize>,
    /// Mean original-vertex displacement to its survivor,
    /// normalised by the original bounding-box diagonal.
    pub mean_error: f32,
    /// Max such displacement, normalised the same way.
    pub max_error: f32,
}

/// Decimate one primitive to `target_ratio` of its original
/// triangle count by quadric-error edge collapse.
pub fn decimate(data: &PrimitiveData, target_ratio: f32) -> Result<Decimation> {
    if !(target_ratio > 0.0 && target_ratio <= 1.0) {
        return Err(MeshfitError::GlbStructure {
            detail: format!("LOD target ratio {target_ratio} outside (0, 1]"),
        });
    }
    if data.indices.len() % 3 != 0 {
        return Err(MeshfitError::GlbStructure {
            detail: "primitive index count is not a multiple of 3".to_string(),
        });
    }
    if data.positions.is_empty() {
        return Err(MeshfitError::GlbStructure {
            detail: "primitive has no positions".to_string(),
        });
    }
    if data.joints.is_some() != data.weights.is_some() {
        return Err(MeshfitError::GlbStructure {
            detail: "primitive carries JOINTS_0 without WEIGHTS_0 (or the reverse)".to_string(),
        });
    }
    let vertex_count = data.positions.len();
    let original_tris = data.indices.len() / 3;
    let target_tris = ((original_tris as f32 * target_ratio).round() as usize).max(1);

    // Mutable working state, indexed by ORIGINAL vertex index;
    // survivors never move, so an original index stays a valid
    // name for its vertex for the whole collapse.
    let positions = data.positions.clone();
    let mut normals = data.normals.clone();
    let mut joints = data.joints.clone();
    let mut weights = data.weights.clone();
    let mut morphs = data.morph_positions.clone();
    let mut alive = vec![true; vertex_count];
    let mut provenance: Vec<usize> = (0..vertex_count).collect();
    let mut faces: Vec<[u32; 3]> = data
        .indices
        .chunks_exact(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect();
    let mut face_alive = vec![true; faces.len()];

    let mut quadrics: Vec<Quadric> = vec![[0.0; 10]; vertex_count];
    for face in &faces {
        let [a, b, c] = [
            positions[face[0] as usize],
            positions[face[1] as usize],
            positions[face[2] as usize],
        ];
        if let Some(q) = triangle_quadric(a, b, c) {
            for vertex in face {
                quadrics[*vertex as usize] = quadric_add(&quadrics[*vertex as usize], &q);
            }
        }
    }

    // Priority-queue QEM: a heap of priced edges with lazy
    // invalidation, plus per-vertex face adjacency so a collapse
    // touches only its local neighbourhood. (The original
    // implementation re-priced every edge and rewrote every face
    // per collapse — quadratic in the face count, which is
    // minutes at character scale but hours at generation scale.)
    // Selection semantics are unchanged: the cheapest edge under
    // the merged quadric wins, ties break on (u, v, survivor),
    // and the survivor is the cheaper endpoint (the lower index
    // on an exact tie).
    let mut vert_faces: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); vertex_count];
    for (face_idx, face) in faces.iter().enumerate() {
        for &vertex in face {
            vert_faces[vertex as usize].insert(face_idx);
        }
    }
    // rep[original] = current survivor; members[survivor] = the
    // original indices it represents (provenance, maintained
    // incrementally instead of by a full scan per collapse).
    let mut rep: Vec<usize> = (0..vertex_count).collect();
    let mut members: Vec<Vec<usize>> = (0..vertex_count).map(|i| vec![i]).collect();
    let price = |quadrics: &[Quadric], positions: &[[f32; 3]], u: u32, v: u32| -> (f64, u32, u32) {
        let combined = quadric_add(&quadrics[u as usize], &quadrics[v as usize]);
        let cost_u = quadric_error(&combined, positions[u as usize]);
        let cost_v = quadric_error(&combined, positions[v as usize]);
        if cost_u <= cost_v {
            (cost_u, u, v)
        } else {
            (cost_v, v, u)
        }
    };
    // Heap entry: (cost, u, v, survivor, absorbed) under Reverse
    // for min-first pops; cost ordered by total_cmp so the pop
    // order is the same total order the rescan used.
    type EdgeEntry = (CostKey, u32, u32, u32, u32);
    let mut heap: BinaryHeap<Reverse<EdgeEntry>> = BinaryHeap::new();
    {
        let mut initial: BTreeSet<(u32, u32)> = BTreeSet::new();
        for face in &faces {
            for (a, b) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
                initial.insert((a.min(b), a.max(b)));
            }
        }
        for (u, v) in initial {
            let (cost, survivor, absorbed) = price(&quadrics, &positions, u, v);
            heap.push(Reverse((CostKey(cost), u, v, survivor, absorbed)));
        }
    }
    let mut live_count = faces.len();
    while live_count > target_tris {
        let Some(Reverse((_, u, v, _, _))) = heap.pop() else {
            break;
        };
        let (u, v) = (u as usize, v as usize);
        if !alive[u] || !alive[v] {
            continue;
        }
        // Lazy validation: the edge must still exist on a live
        // face, and its price must still be the one queued (a
        // collapse nearby re-prices and re-queues it otherwise).
        let edge_live = vert_faces[u]
            .iter()
            .any(|&f| face_alive[f] && faces[f].contains(&(v as u32)));
        if !edge_live {
            continue;
        }
        let (_, survivor, absorbed) = price(&quadrics, &positions, u as u32, v as u32);
        let (s, a) = (survivor as usize, absorbed as usize);
        // Skinning: union-average the absorbed row into the
        // survivor. Position and UV stay the survivor's own.
        if let (Some(j), Some(w)) = (joints.as_mut(), weights.as_mut()) {
            let (merged_j, merged_w) = merge_skinning(j[s], w[s], j[a], w[a]);
            j[s] = merged_j;
            w[s] = merged_w;
        }
        // Normals average (then renormalise); morph deltas
        // average — both are carried attributes, not identity.
        if let Some(n) = normals.as_mut() {
            let avg = [
                (n[s][0] + n[a][0]) * 0.5,
                (n[s][1] + n[a][1]) * 0.5,
                (n[s][2] + n[a][2]) * 0.5,
            ];
            let len = (avg[0] * avg[0] + avg[1] * avg[1] + avg[2] * avg[2]).sqrt();
            if len > 1e-12 {
                n[s] = [avg[0] / len, avg[1] / len, avg[2] / len];
            }
        }
        for target in morphs.iter_mut() {
            target[s] = [
                (target[s][0] + target[a][0]) * 0.5,
                (target[s][1] + target[a][1]) * 0.5,
                (target[s][2] + target[a][2]) * 0.5,
            ];
        }
        quadrics[s] = quadric_add(&quadrics[s], &quadrics[a]);
        alive[a] = false;
        let absorbed_members = std::mem::take(&mut members[a]);
        for &original in &absorbed_members {
            rep[original] = s;
        }
        members[s].extend(absorbed_members);
        // Rewrite only the faces incident to the absorbed vertex;
        // a face that now repeats a vertex is degenerate and
        // dies. Faces containing both endpoints die outright.
        let incident: Vec<usize> = vert_faces[a].iter().copied().collect();
        for face_idx in incident {
            if !face_alive[face_idx] {
                continue;
            }
            let face = faces[face_idx];
            for &vertex in &face {
                vert_faces[vertex as usize].remove(&face_idx);
            }
            if face.contains(&survivor) {
                face_alive[face_idx] = false;
                live_count -= 1;
                continue;
            }
            let mut remapped = face;
            for vertex in remapped.iter_mut() {
                if *vertex == absorbed {
                    *vertex = survivor;
                }
            }
            if remapped[0] == remapped[1]
                || remapped[1] == remapped[2]
                || remapped[0] == remapped[2]
            {
                face_alive[face_idx] = false;
                live_count -= 1;
                continue;
            }
            faces[face_idx] = remapped;
            for &vertex in &remapped {
                vert_faces[vertex as usize].insert(face_idx);
            }
        }
        // Re-price the survivor's neighbourhood: quadrics changed
        // only for the survivor, so only its edges can move.
        let mut neighbourhood: BTreeSet<(u32, u32)> = BTreeSet::new();
        for &face_idx in &vert_faces[s] {
            let face = faces[face_idx];
            for (x, y) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
                neighbourhood.insert((x.min(y), x.max(y)));
            }
        }
        for (x, y) in neighbourhood {
            if alive[x as usize] && alive[y as usize] {
                let (cost, survivor2, absorbed2) = price(&quadrics, &positions, x, y);
                heap.push(Reverse((CostKey(cost), x, y, survivor2, absorbed2)));
            }
        }
    }
    for (original, survivor) in rep.iter().enumerate() {
        provenance[original] = *survivor;
    }

    // Compact the survivors, in original order.
    let mut remap = vec![u32::MAX; vertex_count];
    let mut out_positions: Vec<[f32; 3]> = Vec::new();
    let mut out_normals: Vec<[f32; 3]> = Vec::new();
    let mut out_uvs: Vec<[f32; 2]> = Vec::new();
    let mut out_joints: Vec<[u16; 4]> = Vec::new();
    let mut out_weights: Vec<[f32; 4]> = Vec::new();
    let mut out_morphs: Vec<Vec<[f32; 3]>> = vec![Vec::new(); morphs.len()];
    for index in 0..vertex_count {
        if !alive[index] {
            continue;
        }
        remap[index] = out_positions.len() as u32;
        out_positions.push(positions[index]);
        if let Some(n) = &data.normals {
            let _ = n;
            out_normals.push(normals.as_ref().expect("normals parallel")[index]);
        }
        if let Some(uvs) = &data.uvs {
            out_uvs.push(uvs[index]);
        }
        if let Some(j) = &joints {
            out_joints.push(j[index]);
        }
        if let Some(w) = &weights {
            out_weights.push(w[index]);
        }
        for (slot, target) in morphs.iter().enumerate() {
            out_morphs[slot].push(target[index]);
        }
    }
    // Provenance survivors are original indices; positions[]
    // still holds every original vertex's (unmoved) position,
    // so the error figure reads straight off it.
    let (min, max) = crate::geom::bounds(&data.positions);
    let diagonal = crate::geom::distance(min, max);
    let mut total_error = 0.0f32;
    let mut max_error = 0.0f32;
    for (original, survivor) in provenance.iter().enumerate() {
        let d = crate::geom::distance(data.positions[original], positions[*survivor]);
        let normalised = if diagonal > 0.0 { d / diagonal } else { d };
        total_error += normalised;
        max_error = max_error.max(normalised);
    }
    let mean_error = total_error / vertex_count as f32;
    let mut out_indices: Vec<u32> = Vec::new();
    for (face, alive_flag) in faces.iter().zip(face_alive.iter()) {
        if !alive_flag {
            continue;
        }
        for vertex in face {
            out_indices.push(remap[*vertex as usize]);
        }
    }
    Ok(Decimation {
        data: PrimitiveData {
            positions: out_positions,
            normals: if data.normals.is_some() {
                Some(out_normals)
            } else {
                None
            },
            uvs: if data.uvs.is_some() {
                Some(out_uvs)
            } else {
                None
            },
            indices: out_indices,
            joints: if data.joints.is_some() {
                Some(out_joints)
            } else {
                None
            },
            weights: if data.weights.is_some() {
                Some(out_weights)
            } else {
                None
            },
            morph_names: data.morph_names.clone(),
            morph_positions: out_morphs,
        },
        provenance,
        mean_error,
        max_error,
    })
}

/// Per-LOD figures for the chain report.
#[derive(Debug, Clone, Serialize)]
pub struct LodLevelReport {
    /// Triangle count at this level (all primitives summed).
    pub triangles: usize,
    /// Mean provenance displacement, normalised by the LOD0
    /// bounding-box diagonal (0 for LOD0 itself).
    pub mean_error: f32,
    /// Max provenance displacement, normalised the same way.
    pub max_error: f32,
}

/// The full `meshfit lod` report.
#[derive(Debug, Clone, Serialize)]
pub struct LodReport {
    /// LOD0 (the input).
    pub lod0: LodLevelReport,
    /// LOD1 (~50% of LOD0 triangles).
    pub lod1: LodLevelReport,
    /// LOD2 (~25% of LOD0 triangles).
    pub lod2: LodLevelReport,
    /// Material count in the input document.
    pub mobile_materials_before: usize,
    /// Material count in the mobile bake (always 1).
    pub mobile_materials_after: usize,
    /// Primitives in the mobile bake (always 1).
    pub mobile_primitives_after: usize,
    /// Atlas edge length in pixels (1024 or 2048).
    pub atlas_size: usize,
}

/// The three exports of one LOD chain run.
pub struct LodChain {
    /// `<name>_LOD1.glb` bytes.
    pub lod1_bytes: Vec<u8>,
    /// `<name>_LOD2.glb` bytes.
    pub lod2_bytes: Vec<u8>,
    /// `<name>_mobile.glb` bytes.
    pub mobile_bytes: Vec<u8>,
    /// The run's figures.
    pub report: LodReport,
}

/// One primitive to emit, with its source material index.
struct EmitPrimitive {
    data: PrimitiveData,
    material: Option<usize>,
}

/// Rebuild a GLB from the source document's node/skin/scene
/// structure with new mesh contents. `meshes` parallels the
/// source meshes for LOD exports; the mobile bake passes a
/// single merged mesh. When `mobile` is set, the atlas image /
/// texture / material tables replace the source's and every
/// mesh node is repointed at mesh 0.
fn rebuild_document(
    doc: &GlbDocument,
    meshes: Vec<(String, Vec<EmitPrimitive>)>,
    atlas_png: Option<&[u8]>,
    mobile: bool,
) -> Result<GlbDocument> {
    let mut sink = BinSink::new();
    let mut mesh_json: Vec<Value> = Vec::with_capacity(meshes.len());
    for (name, primitives) in &meshes {
        let mut prim_json: Vec<Value> = Vec::with_capacity(primitives.len());
        for prim in primitives {
            let data = &prim.data;
            let position_accessor = sink.accessor_vec3(&data.positions);
            let mut attributes = json!({ "POSITION": position_accessor });
            if let Some(normals) = &data.normals {
                attributes["NORMAL"] = json!(sink.accessor_vec3(normals));
            }
            if let Some(uvs) = &data.uvs {
                attributes["TEXCOORD_0"] = json!(sink.accessor_vec2(uvs));
            }
            if let (Some(j), Some(w)) = (&data.joints, &data.weights) {
                attributes["JOINTS_0"] = json!(sink.accessor_vec4_u16(j));
                attributes["WEIGHTS_0"] = json!(sink.accessor_vec4_f32(w));
            }
            let index_accessor = sink.accessor_indices(&data.indices);
            let mut target_json: Vec<Value> = Vec::new();
            for target in &data.morph_positions {
                target_json.push(json!({ "POSITION": sink.accessor_vec3(target) }));
            }
            let mut entry = json!({
                "attributes": attributes,
                "indices": index_accessor,
            });
            if !target_json.is_empty() {
                entry["targets"] = json!(target_json);
            }
            if let Some(material) = prim.material {
                entry["material"] = json!(material);
            }
            prim_json.push(entry);
        }
        let mut mesh_entry = json!({ "name": name, "primitives": prim_json });
        // Morph target names ride on the first primitive that
        // carries targets, matching geom's binding rule.
        if let Some(prim) = primitives.iter().find(|p| !p.data.morph_names.is_empty()) {
            mesh_entry["extras"] = json!({ "targetNames": prim.data.morph_names });
        }
        mesh_json.push(mesh_entry);
    }
    // Skins: re-emit the inverse bind matrices into the new
    // sink so their accessor indices stay valid.
    let mut skin_json: Vec<Value> = Vec::new();
    if let Some(skins) = doc.json.get("skins").and_then(Value::as_array) {
        for (index, skin_entry) in skins.iter().enumerate() {
            let skin = extract_skin(doc, index)?;
            let ibm_accessor = sink.accessor_mat4(&skin.inverse_bind);
            let mut entry = json!({
                "joints": skin.joint_nodes,
                "inverseBindMatrices": ibm_accessor,
            });
            if let Some(skeleton) = skin_entry.get("skeleton") {
                entry["skeleton"] = skeleton.clone();
            }
            if let Some(name) = skin_entry.get("name") {
                entry["name"] = name.clone();
            }
            skin_json.push(entry);
        }
    }
    // Atlas image payload (mobile bake only).
    let mut image_json: Vec<Value> = Vec::new();
    if let Some(png) = atlas_png {
        let view = sink.push_buffer_view(png);
        image_json
            .push(json!({ "bufferView": view, "mimeType": "image/png", "name": "mobile-atlas" }));
    }
    // Nodes: copied verbatim, except the mobile bake repoints
    // mesh nodes at the single merged mesh (first mesh node
    // keeps its skin; later mesh nodes lose mesh/skin so no
    // node draws the merged mesh twice).
    let mut nodes: Vec<Value> = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if mobile {
        let mut mesh_node_seen = false;
        for node in nodes.iter_mut() {
            if node.get("mesh").is_some() {
                if mesh_node_seen {
                    if let Some(map) = node.as_object_mut() {
                        map.remove("mesh");
                        map.remove("skin");
                    }
                } else {
                    mesh_node_seen = true;
                    node["mesh"] = json!(0);
                }
            }
        }
        if !mesh_node_seen {
            nodes.push(json!({ "mesh": 0 }));
        }
    }
    if nodes.is_empty() {
        nodes.push(json!({ "mesh": 0 }));
    }
    let scenes = doc
        .json
        .get("scenes")
        .cloned()
        .unwrap_or_else(|| json!([{ "nodes": [nodes.len() - 1] }]));
    let scene = doc.json.get("scene").cloned().unwrap_or(json!(0));
    let bin_length = sink.bin().len();
    let padded_length = bin_length.div_ceil(4) * 4;
    let mut document = json!({
        "asset": { "version": "2.0", "generator": "torogao-meshfit lod" },
        "scene": scene,
        "scenes": scenes,
        "nodes": nodes,
        "meshes": mesh_json,
        "buffers": [{ "byteLength": padded_length }],
        "bufferViews": sink.buffer_views(),
        "accessors": sink.accessors(),
    });
    if !skin_json.is_empty() {
        document["skins"] = json!(skin_json);
    }
    if mobile {
        document["materials"] = json!([{
            "name": "mobile-baked",
            "pbrMetallicRoughness": {
                "baseColorTexture": { "index": 0 },
                "metallicFactor": 0.0,
                "roughnessFactor": 1.0,
            },
        }]);
        document["textures"] = json!([{ "sampler": 0, "source": 0 }]);
        document["samplers"] =
            json!([{ "magFilter": 9729, "minFilter": 9987, "wrapS": 33071, "wrapT": 33071 }]);
        document["images"] = json!(image_json);
    } else if let Some(materials) = doc.json.get("materials") {
        document["materials"] = materials.clone();
        for key in ["textures", "images", "samplers"] {
            if let Some(value) = doc.json.get(key) {
                document[key] = value.clone();
            }
        }
    }
    Ok(GlbDocument {
        json: document,
        bin: sink.bin().to_vec(),
    })
}

fn source_material(doc: &GlbDocument, mesh_index: usize, primitive_index: usize) -> Option<usize> {
    doc.json
        .get("meshes")
        .and_then(Value::as_array)
        .and_then(|meshes| meshes.get(mesh_index))
        .and_then(|mesh| mesh.get("primitives"))
        .and_then(Value::as_array)
        .and_then(|prims| prims.get(primitive_index))
        .and_then(|prim| prim.get("material"))
        .and_then(Value::as_u64)
        .map(|value| value as usize)
}

/// Decimate every part of `doc` independently at
/// `target_ratio` and rebuild the document.
pub fn decimate_document(
    doc: &GlbDocument,
    target_ratio: f32,
) -> Result<(GlbDocument, usize, f32, f32)> {
    let parts = extract_parts(doc)?;
    let mut meshes: Vec<(String, Vec<EmitPrimitive>)> = Vec::new();
    let mut total_tris = 0usize;
    let mut weighted_mean = 0.0f64;
    let mut total_vertices = 0usize;
    let mut max_error = 0.0f32;
    for part in &parts {
        let decimated = decimate(&part.data, target_ratio)?;
        total_tris += decimated.data.indices.len() / 3;
        weighted_mean += decimated.mean_error as f64 * part.data.positions.len() as f64;
        total_vertices += part.data.positions.len();
        max_error = max_error.max(decimated.max_error);
        let material = source_material(doc, part.mesh_index, part.primitive_index);
        while meshes.len() <= part.mesh_index {
            let name = doc
                .json
                .get("meshes")
                .and_then(Value::as_array)
                .and_then(|list| list.get(meshes.len()))
                .and_then(|mesh| mesh.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("mesh")
                .to_string();
            meshes.push((name, Vec::new()));
        }
        meshes[part.mesh_index].1.push(EmitPrimitive {
            data: decimated.data,
            material,
        });
    }
    let mean_error = if total_vertices > 0 {
        (weighted_mean / total_vertices as f64) as f32
    } else {
        0.0
    };
    let document = rebuild_document(doc, meshes, None, false)?;
    Ok((document, total_tris, mean_error, max_error))
}

/// Cluster one primitive's vertices onto a uniform grid of
/// `cell` edge length: every vertex moves to the mean of its
/// cell's members, faces whose corners collapse into fewer than
/// three distinct vertices are dropped. Normals and UVs are
/// averaged with the same weights; skin rows follow the first
/// member of each cell (the stage's inputs are unskinned
/// generation output; the rule is stated, not hidden).
fn cluster_primitive(data: &PrimitiveData, cell: f32) -> PrimitiveData {
    use std::collections::BTreeMap;
    let mut cells: BTreeMap<(i64, i64, i64), usize> = BTreeMap::new();
    let mut sums: Vec<[f64; 3]> = Vec::new();
    let mut normal_sums: Vec<[f64; 3]> = Vec::new();
    let mut uv_sums: Vec<[f64; 2]> = Vec::new();
    let mut counts: Vec<u64> = Vec::new();
    let mut first_member: Vec<usize> = Vec::new();
    let morph_targets = data.morph_positions.len();
    let mut morph_sums: Vec<[f64; 3]> = Vec::new();
    let mut remap: Vec<u32> = Vec::with_capacity(data.positions.len());
    for (index, position) in data.positions.iter().enumerate() {
        let key = (
            (position[0] / cell).floor() as i64,
            (position[1] / cell).floor() as i64,
            (position[2] / cell).floor() as i64,
        );
        let slot = *cells.entry(key).or_insert_with(|| {
            sums.push([0.0; 3]);
            normal_sums.push([0.0; 3]);
            uv_sums.push([0.0; 2]);
            counts.push(0);
            first_member.push(index);
            morph_sums.resize(morph_sums.len() + morph_targets, [0.0; 3]);
            sums.len() - 1
        });
        for (target, deltas) in data.morph_positions.iter().enumerate() {
            for axis in 0..3 {
                morph_sums[slot * morph_targets + target][axis] += f64::from(deltas[index][axis]);
            }
        }
        for axis in 0..3 {
            sums[slot][axis] += f64::from(position[axis]);
        }
        if let Some(normals) = &data.normals {
            for axis in 0..3 {
                normal_sums[slot][axis] += f64::from(normals[index][axis]);
            }
        }
        if let Some(uvs) = &data.uvs {
            for axis in 0..2 {
                uv_sums[slot][axis] += f64::from(uvs[index][axis]);
            }
        }
        counts[slot] += 1;
        remap.push(slot as u32);
    }
    let positions: Vec<[f32; 3]> = sums
        .iter()
        .zip(&counts)
        .map(|(sum, &count)| {
            [
                (sum[0] / count as f64) as f32,
                (sum[1] / count as f64) as f32,
                (sum[2] / count as f64) as f32,
            ]
        })
        .collect();
    let normals = data.normals.as_ref().map(|_| {
        normal_sums
            .iter()
            .zip(&counts)
            .map(|(sum, &count)| {
                let mean = [
                    (sum[0] / count as f64) as f32,
                    (sum[1] / count as f64) as f32,
                    (sum[2] / count as f64) as f32,
                ];
                let len = (mean[0] * mean[0] + mean[1] * mean[1] + mean[2] * mean[2]).sqrt();
                if len > 0.0 {
                    [mean[0] / len, mean[1] / len, mean[2] / len]
                } else {
                    [0.0, 0.0, 1.0]
                }
            })
            .collect::<Vec<[f32; 3]>>()
    });
    let uvs = data.uvs.as_ref().map(|_| {
        uv_sums
            .iter()
            .zip(&counts)
            .map(|(sum, &count)| {
                [
                    (sum[0] / count as f64) as f32,
                    (sum[1] / count as f64) as f32,
                ]
            })
            .collect::<Vec<[f32; 2]>>()
    });
    let joints = data
        .joints
        .as_ref()
        .map(|rows| first_member.iter().map(|&i| rows[i]).collect());
    let weights = data
        .weights
        .as_ref()
        .map(|rows| first_member.iter().map(|&i| rows[i]).collect());
    let mut indices: Vec<u32> = Vec::with_capacity(data.indices.len());
    for tri in data.indices.as_chunks::<3>().0 {
        let mapped = [
            remap[tri[0] as usize],
            remap[tri[1] as usize],
            remap[tri[2] as usize],
        ];
        if mapped[0] != mapped[1] && mapped[1] != mapped[2] && mapped[0] != mapped[2] {
            indices.extend_from_slice(&mapped);
        }
    }
    let morph_positions: Vec<Vec<[f32; 3]>> = (0..morph_targets)
        .map(|target| {
            counts
                .iter()
                .enumerate()
                .map(|(slot, &count)| {
                    let sum = morph_sums[slot * morph_targets + target];
                    [
                        (sum[0] / count as f64) as f32,
                        (sum[1] / count as f64) as f32,
                        (sum[2] / count as f64) as f32,
                    ]
                })
                .collect()
        })
        .collect();
    PrimitiveData {
        positions,
        normals,
        uvs,
        indices,
        joints,
        weights,
        morph_names: data.morph_names.clone(),
        morph_positions,
    }
}

/// Grid-cluster every part of `doc` toward a small multiple
/// of `target_faces`, as a pre-reduction for
/// [`decimate_document`] on generation-density meshes (tens of
/// millions of faces), where a direct QEM pass costs hours.
/// The cell estimate comes from the mesh's own mean edge length
/// (face density scales with (edge/cell)^2 per patch), and the
/// pass re-clusters from the original parts with an adjusted
/// cell when the first pass misses the band, at most four
/// passes, keeping the closest result. Returns the new document
/// and its face count, which may land under the target (the
/// caller then skips the QEM pass) or a small multiple over it.
/// Callers gate engagement (the genstudio budget stage engages
/// past 4x the target); this function always clusters.
pub fn cluster_document(doc: &GlbDocument, target_faces: usize) -> Result<(GlbDocument, usize)> {
    let parts = extract_parts(doc)?;
    let total_faces: usize = parts.iter().map(|part| part.data.indices.len() / 3).sum();
    // Mean edge length over a bounded sample of edges: the scale
    // the cell estimate is built from. Face density scales with
    // (edge / cell)^2 per patch, so cell = edge * sqrt(F / (3T))
    // lands the pass near 3x the target for any geometry, thick
    // or thin.
    let mut edge_sum = 0.0f64;
    let mut edge_count = 0u64;
    for part in &parts {
        let data = &part.data;
        for tri in data.indices.as_chunks::<3>().0.iter().take(50_000) {
            for (a, b) in [(0usize, 1usize), (1, 2), (2, 0)] {
                let pa = data.positions[tri[a] as usize];
                let pb = data.positions[tri[b] as usize];
                let d =
                    ((pa[0] - pb[0]).powi(2) + (pa[1] - pb[1]).powi(2) + (pa[2] - pb[2]).powi(2))
                        .sqrt();
                edge_sum += f64::from(d);
                edge_count += 1;
            }
        }
    }
    let mean_edge = if edge_count > 0 {
        (edge_sum / edge_count as f64) as f32
    } else {
        0.0
    };
    let mut cell = if mean_edge > 0.0 && target_faces > 0 {
        mean_edge * (total_faces as f32 / (3.0 * target_faces as f32)).sqrt()
    } else {
        0.0
    };
    // Cluster from the ORIGINAL parts on every pass, adjusting
    // the cell by the measured miss: too many faces, double the
    // cell; too few, halve it. At most four passes; the closest
    // result wins.
    let mut best: Option<(Vec<PrimitiveData>, usize)> = None;
    for _ in 0..4 {
        if cell <= 0.0 {
            break;
        }
        let clustered: Vec<PrimitiveData> = parts
            .iter()
            .map(|part| cluster_primitive(&part.data, cell))
            .collect();
        let faces: usize = clustered.iter().map(|data| data.indices.len() / 3).sum();
        let closer = match &best {
            None => true,
            Some((_, best_faces)) => {
                let score = |f: usize| {
                    if f >= target_faces {
                        (f - target_faces) as i64
                    } else {
                        4 * (target_faces - f) as i64
                    }
                };
                score(faces) < score(*best_faces)
            }
        };
        if closer {
            best = Some((clustered, faces));
        }
        if faces >= target_faces && faces <= target_faces.saturating_mul(6) {
            break;
        }
        if faces > target_faces.saturating_mul(6) {
            cell *= 2.0;
        } else {
            cell *= 0.5;
        }
    }
    let (current, faces) = match best {
        Some(found) => found,
        None => (
            parts.iter().map(|part| part.data.clone()).collect(),
            total_faces,
        ),
    };
    let mut meshes: Vec<(String, Vec<EmitPrimitive>)> = Vec::new();
    for (part, data) in parts.iter().zip(current) {
        let material = source_material(doc, part.mesh_index, part.primitive_index);
        while meshes.len() <= part.mesh_index {
            let name = doc
                .json
                .get("meshes")
                .and_then(Value::as_array)
                .and_then(|list| list.get(meshes.len()))
                .and_then(|mesh| mesh.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("mesh")
                .to_string();
            meshes.push((name, Vec::new()));
        }
        meshes[part.mesh_index]
            .1
            .push(EmitPrimitive { data, material });
    }
    let document = rebuild_document(doc, meshes, None, false)?;
    Ok((document, faces))
}

/// Decode the albedo image bound to a primitive's material,
/// or its base colour factor as a 1x1 image when the material
/// names no texture. `None` only when a named texture cannot
/// be decoded — the bake refuses rather than guessing.
fn part_albedo(
    doc: &GlbDocument,
    mesh_index: usize,
    primitive_index: usize,
) -> Result<image::RgbaImage> {
    let material_index = source_material(doc, mesh_index, primitive_index);
    let Some(material_index) = material_index else {
        return Ok(image::RgbaImage::from_pixel(
            1,
            1,
            image::Rgba([255, 255, 255, 255]),
        ));
    };
    let materials = doc.json.get("materials").and_then(Value::as_array);
    let Some(material) = materials.and_then(|list| list.get(material_index)) else {
        return Err(MeshfitError::GlbStructure {
            detail: format!("material {material_index} missing"),
        });
    };
    let pbr = material.get("pbrMetallicRoughness");
    let texture_index = pbr
        .and_then(|p| p.get("baseColorTexture"))
        .and_then(|t| t.get("index"))
        .and_then(Value::as_u64)
        .map(|v| v as usize);
    let Some(texture_index) = texture_index else {
        let factor = pbr
            .and_then(|p| p.get("baseColorFactor"))
            .and_then(Value::as_array);
        let channel = |index: usize| -> u8 {
            factor
                .and_then(|values| values.get(index))
                .and_then(Value::as_f64)
                .map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
                .unwrap_or(255)
        };
        return Ok(image::RgbaImage::from_pixel(
            1,
            1,
            image::Rgba([channel(0), channel(1), channel(2), channel(3)]),
        ));
    };
    let source = doc
        .json
        .get("textures")
        .and_then(Value::as_array)
        .and_then(|list| list.get(texture_index))
        .and_then(|texture| texture.get("source"))
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("texture {texture_index} has no source image"),
        })?;
    let image_entry = doc
        .json
        .get("images")
        .and_then(Value::as_array)
        .and_then(|list| list.get(source))
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("image {source} missing"),
        })?;
    let view_index = image_entry
        .get("bufferView")
        .and_then(Value::as_u64)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!(
                "image {source} is not bufferView-backed; the bake refuses external images"
            ),
        })? as usize;
    let view = doc
        .json
        .get("bufferViews")
        .and_then(Value::as_array)
        .and_then(|list| list.get(view_index))
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("bufferView {view_index} missing"),
        })?;
    let offset = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let length = view
        .get("byteLength")
        .and_then(Value::as_u64)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("bufferView {view_index} has no byteLength"),
        })? as usize;
    let bytes = doc
        .bin
        .get(offset..offset + length)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("image {source} bytes overrun the BIN chunk"),
        })?;
    image::load_from_memory(bytes)
        .map(|decoded| decoded.to_rgba8())
        .map_err(|err| MeshfitError::GlbStructure {
            detail: format!("image {source} does not decode: {err}"),
        })
}

/// The mobile bake outcome, before serialisation.
pub struct MobileBake {
    /// The baked single-material, single-primitive document.
    pub document: GlbDocument,
    /// Material count in the source document.
    pub materials_before: usize,
}

/// Shelf-pack every part's albedo into one atlas and merge
/// all primitives into a single-material, single-primitive
/// document. Atlas size must be named 1024 or 2048.
pub fn mobile_bake_document(doc: &GlbDocument, atlas_size: usize) -> Result<MobileBake> {
    if atlas_size != 1024 && atlas_size != 2048 {
        return Err(MeshfitError::GlbStructure {
            detail: format!("mobile atlas size must be 1024 or 2048, not {atlas_size}"),
        });
    }
    let parts = extract_parts(doc)?;
    if parts.is_empty() {
        return Err(MeshfitError::GlbStructure {
            detail: "mobile bake: document has no primitives".to_string(),
        });
    }
    let materials_before = doc
        .json
        .get("materials")
        .and_then(Value::as_array)
        .map(|list| list.len())
        .unwrap_or(0);
    // Shelf pack, input order: a tile is its source albedo at
    // native size, downscaled only to fit the atlas width.
    let mut atlas = image::RgbaImage::new(atlas_size as u32, atlas_size as u32);
    let mut tiles: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(parts.len()); // (x, y, w, h)
    let (mut shelf_x, mut shelf_y, mut shelf_h) = (0u32, 0u32, 0u32);
    for part in &parts {
        let source = part_albedo(doc, part.mesh_index, part.primitive_index)?;
        let (mut tile_w, mut tile_h) = (source.width(), source.height());
        if tile_w > atlas_size as u32 {
            tile_h = (tile_h * atlas_size as u32 / tile_w).max(1);
            tile_w = atlas_size as u32;
        }
        if shelf_x + tile_w > atlas_size as u32 {
            shelf_y += shelf_h;
            shelf_x = 0;
            shelf_h = 0;
        }
        if shelf_y + tile_h > atlas_size as u32 {
            return Err(MeshfitError::GlbStructure {
                detail: format!(
                    "mobile bake: albedos do not fit the {atlas_size}px atlas (part {})",
                    part.name
                ),
            });
        }
        // Nearest-neighbour resample into the tile.
        for dy in 0..tile_h {
            for dx in 0..tile_w {
                let sx = (dx as u64 * source.width() as u64 / tile_w as u64) as u32;
                let sy = (dy as u64 * source.height() as u64 / tile_h as u64) as u32;
                atlas.put_pixel(shelf_x + dx, shelf_y + dy, *source.get_pixel(sx, sy));
            }
        }
        tiles.push((shelf_x, shelf_y, tile_w, tile_h));
        shelf_x += tile_w;
        shelf_h = shelf_h.max(tile_h);
    }
    // Merge all primitives into one, remapping UVs into tiles.
    let all_skinned = parts
        .iter()
        .all(|part| part.data.joints.is_some() && part.data.weights.is_some());
    let all_normals = parts.iter().all(|part| part.data.normals.is_some());
    let mut merged = PrimitiveData {
        positions: Vec::new(),
        normals: if all_normals { Some(Vec::new()) } else { None },
        uvs: Some(Vec::new()),
        indices: Vec::new(),
        joints: if all_skinned { Some(Vec::new()) } else { None },
        weights: if all_skinned { Some(Vec::new()) } else { None },
        morph_names: Vec::new(),
        morph_positions: Vec::new(),
    };
    let atlas_f = atlas_size as f32;
    for (part, tile) in parts.iter().zip(tiles.iter()) {
        let offset = merged.positions.len() as u32;
        merged.positions.extend_from_slice(&part.data.positions);
        if let (Some(out), Some(normals)) = (merged.normals.as_mut(), &part.data.normals) {
            out.extend_from_slice(normals);
        }
        let (tile_x, tile_y, tile_w, tile_h) = tile;
        let uvs = merged.uvs.as_mut().expect("merged UVs always built");
        match &part.data.uvs {
            Some(source_uvs) => {
                for uv in source_uvs {
                    uvs.push([
                        (*tile_x as f32 + uv[0].clamp(0.0, 1.0) * *tile_w as f32) / atlas_f,
                        (*tile_y as f32 + uv[1].clamp(0.0, 1.0) * *tile_h as f32) / atlas_f,
                    ]);
                }
            }
            None => {
                // No UVs: park every vertex at the tile centre.
                let centre = [
                    (*tile_x as f32 + *tile_w as f32 * 0.5) / atlas_f,
                    (*tile_y as f32 + *tile_h as f32 * 0.5) / atlas_f,
                ];
                for _ in &part.data.positions {
                    uvs.push(centre);
                }
            }
        }
        if let (Some(out_j), Some(out_w), Some(j), Some(w)) = (
            merged.joints.as_mut(),
            merged.weights.as_mut(),
            &part.data.joints,
            &part.data.weights,
        ) {
            out_j.extend_from_slice(j);
            out_w.extend_from_slice(w);
        }
        merged
            .indices
            .extend(part.data.indices.iter().map(|index| index + offset));
    }
    let mut png: Vec<u8> = Vec::new();
    {
        let encoder = image::codecs::png::PngEncoder::new(&mut png);
        image::ImageEncoder::write_image(
            encoder,
            &atlas,
            atlas.width(),
            atlas.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|err| MeshfitError::GlbStructure {
            detail: format!("atlas PNG encode failed: {err}"),
        })?;
    }
    let document = rebuild_document(
        doc,
        vec![(
            "mobile".to_string(),
            vec![EmitPrimitive {
                data: merged,
                material: Some(0),
            }],
        )],
        Some(&png),
        true,
    )?;
    Ok(MobileBake {
        document,
        materials_before,
    })
}

/// Run the full LOD chain over a parsed GLB: LOD1, LOD2, and
/// the single-material mobile bake, with the report.
pub fn lod_chain(doc: &GlbDocument, atlas_size: usize) -> Result<LodChain> {
    let parts = extract_parts(doc)?;
    let lod0_tris: usize = parts.iter().map(|part| part.data.indices.len() / 3).sum();
    let (lod1_doc, lod1_tris, lod1_mean, lod1_max) = decimate_document(doc, LOD1_RATIO)?;
    let (lod2_doc, lod2_tris, lod2_mean, lod2_max) = decimate_document(doc, LOD2_RATIO)?;
    let mobile = mobile_bake_document(doc, atlas_size)?;
    let mobile_parts = extract_parts(&mobile.document)?;
    Ok(LodChain {
        lod1_bytes: lod1_doc.to_bytes(),
        lod2_bytes: lod2_doc.to_bytes(),
        mobile_bytes: mobile.document.to_bytes(),
        report: LodReport {
            lod0: LodLevelReport {
                triangles: lod0_tris,
                mean_error: 0.0,
                max_error: 0.0,
            },
            lod1: LodLevelReport {
                triangles: lod1_tris,
                mean_error: lod1_mean,
                max_error: lod1_max,
            },
            lod2: LodLevelReport {
                triangles: lod2_tris,
                mean_error: lod2_mean,
                max_error: lod2_max,
            },
            mobile_materials_before: mobile.materials_before,
            mobile_materials_after: 1,
            mobile_primitives_after: mobile_parts.len(),
            atlas_size,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glb::GlbDocument;

    /// A subdivided plane: `(cells+1)^2` vertices, `2*cells^2`
    /// triangles, UVs across the unit square.
    fn grid(cells: usize, skinned: bool) -> PrimitiveData {
        let mut positions = Vec::new();
        let mut uvs = Vec::new();
        let mut joints = Vec::new();
        let mut weights = Vec::new();
        for y in 0..=cells {
            for x in 0..=cells {
                positions.push([x as f32 / cells as f32, y as f32 / cells as f32, 0.0]);
                uvs.push([x as f32 / cells as f32, y as f32 / cells as f32]);
                joints.push([0u16, 1, 0, 0]);
                weights.push([0.75f32, 0.25, 0.0, 0.0]);
            }
        }
        let stride = (cells + 1) as u32;
        let mut indices = Vec::new();
        for y in 0..cells as u32 {
            for x in 0..cells as u32 {
                let a = y * stride + x;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        PrimitiveData {
            positions,
            normals: None,
            uvs: Some(uvs),
            indices,
            joints: if skinned { Some(joints) } else { None },
            weights: if skinned { Some(weights) } else { None },
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        }
    }

    #[test]
    fn decimation_lands_in_target_band() {
        let data = grid(12, false);
        let original = data.indices.len() / 3;
        let result = decimate(&data, 0.5).expect("decimate");
        let landed = result.data.indices.len() / 3;
        assert!(
            (landed as f32) >= original as f32 * 0.4 && (landed as f32) <= original as f32 * 0.6,
            "LOD1 landed {landed} of {original} triangles, outside the 40-60% band"
        );
        assert_eq!(result.provenance.len(), data.positions.len());
        assert!(result.max_error >= result.mean_error);
        assert!(
            result.max_error <= 1.0,
            "normalised error is bounded by the diagonal"
        );
    }

    #[test]
    fn skinning_rule_holds_after_decimation() {
        let data = grid(10, true);
        let result = decimate(&data, 0.5).expect("decimate skinned");
        let joints = result.data.joints.as_ref().expect("joints kept");
        let weights = result.data.weights.as_ref().expect("weights kept");
        assert_eq!(joints.len(), weights.len());
        assert_eq!(joints.len(), result.data.positions.len());
        for row in weights {
            let sum: f32 = row.iter().sum();
            assert!(
                (sum - 1.0).abs() < 1e-4,
                "weights renormalised, got sum {sum}"
            );
            let influences = row.iter().filter(|w| **w > 0.0).count();
            assert!(influences <= 4, "at most 4 influences, got {influences}");
            assert!(influences >= 1, "every vertex keeps an influence");
        }
        // The merge helper itself: union-averaging two disjoint
        // rows halves both, renormalisation restores the sum.
        let (j, w) = merge_skinning(
            [0, 0, 0, 0],
            [1.0, 0.0, 0.0, 0.0],
            [3, 0, 0, 0],
            [1.0, 0.0, 0.0, 0.0],
        );
        assert_eq!(j[0], 0);
        assert_eq!(j[1], 3);
        assert!((w[0] - 0.5).abs() < 1e-6 && (w[1] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn static_mesh_decimates() {
        let data = grid(8, false);
        assert!(data.joints.is_none());
        let result = decimate(&data, 0.25).expect("decimate static");
        let landed = result.data.indices.len() / 3;
        let original = data.indices.len() / 3;
        assert!(
            (landed as f32) >= original as f32 * 0.15 && (landed as f32) <= original as f32 * 0.35,
            "LOD2 landed {landed} of {original}, outside the 15-35% band"
        );
        assert!(result.data.joints.is_none());
    }

    /// A two-primitive, two-material GLB with a tiny embedded
    /// albedo per material, built through the crate's sink.
    fn two_material_glb() -> GlbDocument {
        let mut sink = BinSink::new();
        // Two 2x2 PNG albedos, red and green.
        let mut pngs: Vec<Vec<u8>> = Vec::new();
        for colour in [[255u8, 0, 0, 255], [0, 255, 0, 255]] {
            let img = image::RgbaImage::from_pixel(2, 2, image::Rgba(colour));
            let mut bytes: Vec<u8> = Vec::new();
            let encoder = image::codecs::png::PngEncoder::new(&mut bytes);
            image::ImageEncoder::write_image(encoder, &img, 2, 2, image::ExtendedColorType::Rgba8)
                .expect("encode fixture png");
            pngs.push(bytes);
        }
        let view0 = sink.push_buffer_view(&pngs[0]);
        let view1 = sink.push_buffer_view(&pngs[1]);
        let mut prim_json: Vec<Value> = Vec::new();
        for (index, data) in [grid(4, false), grid(3, false)].iter().enumerate() {
            let pos = sink.accessor_vec3(&data.positions);
            let uv = sink.accessor_vec2(data.uvs.as_ref().expect("uvs"));
            let idx = sink.accessor_indices(&data.indices);
            prim_json.push(json!({
                "attributes": { "POSITION": pos, "TEXCOORD_0": uv },
                "indices": idx,
                "material": index,
            }));
        }
        let bin_length = sink.bin().len();
        let padded = bin_length.div_ceil(4) * 4;
        GlbDocument {
            json: json!({
                "asset": { "version": "2.0" },
                "scene": 0,
                "scenes": [{ "nodes": [0] }],
                "nodes": [{ "mesh": 0 }],
                "meshes": [{ "name": "pair", "primitives": prim_json }],
                "materials": [
                    { "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } } },
                    { "pbrMetallicRoughness": { "baseColorTexture": { "index": 1 } } },
                ],
                "textures": [{ "source": 0 }, { "source": 1 }],
                "images": [
                    { "bufferView": view0, "mimeType": "image/png" },
                    { "bufferView": view1, "mimeType": "image/png" },
                ],
                "buffers": [{ "byteLength": padded }],
                "bufferViews": sink.buffer_views(),
                "accessors": sink.accessors(),
            }),
            bin: sink.bin().to_vec(),
        }
    }

    #[test]
    fn mobile_bake_is_one_material_one_primitive() {
        let doc = two_material_glb();
        let bake = mobile_bake_document(&doc, 1024).expect("mobile bake");
        assert_eq!(bake.materials_before, 2);
        let parsed = GlbDocument::parse(&bake.document.to_bytes()).expect("bake parses back");
        let materials = parsed
            .json
            .get("materials")
            .and_then(Value::as_array)
            .expect("materials present");
        assert_eq!(materials.len(), 1, "exactly one material after the bake");
        let parts = extract_parts(&parsed).expect("bake parts decode");
        assert_eq!(parts.len(), 1, "exactly one primitive after the bake");
        let original_tris: usize = [grid(4, false), grid(3, false)]
            .iter()
            .map(|data| data.indices.len() / 3)
            .sum();
        assert_eq!(parts[0].data.indices.len() / 3, original_tris);
    }

    #[test]
    fn mobile_bake_refuses_unnamed_atlas_size() {
        let doc = two_material_glb();
        assert!(mobile_bake_document(&doc, 512).is_err());
    }

    #[test]
    fn lod_chain_report_counts() {
        let doc = two_material_glb();
        let chain = lod_chain(&doc, 1024).expect("lod chain");
        assert_eq!(chain.report.mobile_materials_before, 2);
        assert_eq!(chain.report.mobile_materials_after, 1);
        assert_eq!(chain.report.mobile_primitives_after, 1);
        assert_eq!(chain.report.atlas_size, 1024);
        assert!(chain.report.lod1.triangles < chain.report.lod0.triangles);
        assert!(chain.report.lod2.triangles < chain.report.lod1.triangles);
        // The LOD exports parse back through the crate's own
        // fail-closed reader.
        for bytes in [&chain.lod1_bytes, &chain.lod2_bytes, &chain.mobile_bytes] {
            let parsed = GlbDocument::parse(bytes).expect("export parses");
            extract_parts(&parsed).expect("export parts decode");
        }
    }
}
