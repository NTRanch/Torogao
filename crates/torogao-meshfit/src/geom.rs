//! Geometry extraction from a parsed GLB: per-primitive mesh
//! data, node world transforms, and skin structure.
//!
//! Matrices are `[f32; 16]` in glTF column-major order throughout
//! the crate. All extraction is fail-closed: a primitive without
//! POSITION or indices, or with a draw mode other than triangles,
//! is refused by name rather than partially decoded.

use serde_json::Value;

use crate::error::{MeshfitError, Result};
use crate::glb::GlbDocument;

/// One decoded mesh primitive (a pipeline "part").
#[derive(Debug, Clone)]
pub struct PrimitiveData {
    /// Vertex positions, model space.
    pub positions: Vec<[f32; 3]>,
    /// Vertex normals, when the primitive carries NORMAL.
    pub normals: Option<Vec<[f32; 3]>>,
    /// First UV set, when the primitive carries TEXCOORD_0.
    pub uvs: Option<Vec<[f32; 2]>>,
    /// Triangle indices into the position array.
    pub indices: Vec<u32>,
    /// JOINTS_0 rows, when skinned.
    pub joints: Option<Vec<[u16; 4]>>,
    /// WEIGHTS_0 rows (normalized), when skinned.
    pub weights: Option<Vec<[f32; 4]>>,
    /// Morph target names (mesh extras.targetNames), in order.
    pub morph_names: Vec<String>,
    /// Morph target POSITION deltas, parallel to `morph_names`.
    pub morph_positions: Vec<Vec<[f32; 3]>>,
}

/// A named part: one primitive of one mesh, with its stable part
/// name (the disposition plan and manifest refer to parts by it).
#[derive(Debug, Clone)]
pub struct MeshPart {
    /// `<mesh name>[#<primitive index>]` — mesh name when the GLB
    /// names the mesh, else `mesh<index>`.
    pub name: String,
    /// Index into the document's meshes array.
    pub mesh_index: usize,
    /// Index into that mesh's primitives array.
    pub primitive_index: usize,
    /// Decoded geometry.
    pub data: PrimitiveData,
}

fn accessor_index(attributes: &Value, key: &str) -> Option<usize> {
    attributes
        .get(key)
        .and_then(Value::as_u64)
        .map(|value| value as usize)
}

fn decode_primitive(doc: &GlbDocument, primitive: &Value) -> Result<PrimitiveData> {
    let mode = primitive.get("mode").and_then(Value::as_u64).unwrap_or(4);
    if mode != 4 {
        return Err(MeshfitError::UnsupportedPrimitiveMode { mode });
    }
    let attributes = primitive
        .get("attributes")
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "primitive has no attributes".to_string(),
        })?;
    let position_index =
        accessor_index(attributes, "POSITION").ok_or_else(|| MeshfitError::GlbStructure {
            detail: "primitive has no POSITION".to_string(),
        })?;
    let positions = doc.accessor_vec3(position_index)?;
    let normals = match accessor_index(attributes, "NORMAL") {
        Some(index) => Some(doc.accessor_vec3(index)?),
        None => None,
    };
    let uvs = match accessor_index(attributes, "TEXCOORD_0") {
        Some(index) => {
            let flat = doc.accessor_f32(index)?;
            if flat.len() % 2 != 0 {
                return Err(MeshfitError::GlbStructure {
                    detail: "TEXCOORD_0 component count is odd".to_string(),
                });
            }
            Some(flat.chunks_exact(2).map(|c| [c[0], c[1]]).collect())
        }
        None => None,
    };
    let index_accessor = primitive
        .get("indices")
        .and_then(Value::as_u64)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "primitive has no index accessor (non-indexed geometry is refused)".to_string(),
        })? as usize;
    let indices = doc.accessor_indices(index_accessor)?;
    let joints = match accessor_index(attributes, "JOINTS_0") {
        Some(index) => Some(doc.accessor_joints(index)?),
        None => None,
    };
    let weights = match accessor_index(attributes, "WEIGHTS_0") {
        Some(index) => Some(doc.accessor_weights(index)?),
        None => None,
    };
    let mut morph_positions = Vec::new();
    if let Some(targets) = primitive.get("targets").and_then(Value::as_array) {
        for target in targets {
            let target_index =
                accessor_index(target, "POSITION").ok_or_else(|| MeshfitError::GlbStructure {
                    detail: "morph target without POSITION".to_string(),
                })?;
            morph_positions.push(doc.accessor_vec3(target_index)?);
        }
    }
    Ok(PrimitiveData {
        positions,
        normals,
        uvs,
        indices,
        joints,
        weights,
        morph_names: Vec::new(),
        morph_positions,
    })
}

/// Decode every mesh primitive in the document into named parts.
pub fn extract_parts(doc: &GlbDocument) -> Result<Vec<MeshPart>> {
    let meshes = doc
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "document has no meshes array".to_string(),
        })?;
    let mut parts = Vec::new();
    for (mesh_index, mesh) in meshes.iter().enumerate() {
        let mesh_name = mesh
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("mesh{mesh_index}"));
        let target_names: Vec<String> = mesh
            .get("extras")
            .and_then(|extras| extras.get("targetNames"))
            .and_then(Value::as_array)
            .map(|names| {
                names
                    .iter()
                    .filter_map(|name| name.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let primitives = mesh
            .get("primitives")
            .and_then(Value::as_array)
            .ok_or_else(|| MeshfitError::GlbStructure {
                detail: format!("mesh {mesh_index} has no primitives"),
            })?;
        // Mesh-level targetNames name the mesh's morph targets
        // as a whole. In a multi-primitive mesh the targets may
        // live on one primitive only (the canonical base's
        // encoding: 9 primitives, targets on the last), so the
        // names bind to the primitives that actually carry
        // targets; a primitive without targets takes no names.
        // Fail-closed is preserved: a target-carrying primitive
        // whose count disagrees with the names refuses, and
        // names that no primitive's targets answer to refuse.
        let mut names_bound = false;
        for (primitive_index, primitive) in primitives.iter().enumerate() {
            let mut data = decode_primitive(doc, primitive)?;
            if !target_names.is_empty() && !data.morph_positions.is_empty() {
                if target_names.len() != data.morph_positions.len() {
                    return Err(MeshfitError::GlbStructure {
                        detail: format!(
                            "mesh {mesh_name}: {} targetNames for {} morph targets",
                            target_names.len(),
                            data.morph_positions.len()
                        ),
                    });
                }
                data.morph_names = target_names.clone();
                names_bound = true;
            }
            parts.push(MeshPart {
                name: format!("{mesh_name}#{primitive_index}"),
                mesh_index,
                primitive_index,
                data,
            });
        }
        if !target_names.is_empty() && !names_bound {
            return Err(MeshfitError::GlbStructure {
                detail: format!(
                    "mesh {mesh_name}: {} targetNames for 0 morph targets",
                    target_names.len()
                ),
            });
        }
    }
    Ok(parts)
}

/// A node's world transform and attachments.
#[derive(Debug, Clone)]
pub struct NodeInfo {
    /// Node name, when the document names it.
    pub name: Option<String>,
    /// World transform, column-major.
    pub world: [f32; 16],
    /// Mesh index, when the node carries one.
    pub mesh: Option<usize>,
    /// Skin index, when the node is skinned.
    pub skin: Option<usize>,
}

/// Identity matrix, column-major.
pub const MAT4_IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

/// Column-major 4x4 product `a * b`.
pub fn mat4_mul(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    let mut out = [0.0f32; 16];
    for column in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0f32;
            for k in 0..4 {
                sum += a[k * 4 + row] * b[column * 4 + k];
            }
            out[column * 4 + row] = sum;
        }
    }
    out
}

/// Apply a column-major matrix to a point (w = 1, no perspective
/// divide — glTF node transforms are affine).
pub fn transform_point(matrix: &[f32; 16], point: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = point;
    [
        matrix[0] * x + matrix[4] * y + matrix[8] * z + matrix[12],
        matrix[1] * x + matrix[5] * y + matrix[9] * z + matrix[13],
        matrix[2] * x + matrix[6] * y + matrix[10] * z + matrix[14],
    ]
}

pub fn node_local_matrix(node: &Value) -> Result<[f32; 16]> {
    if let Some(matrix) = node.get("matrix").and_then(Value::as_array) {
        if matrix.len() != 16 {
            return Err(MeshfitError::GlbStructure {
                detail: "node matrix does not have 16 elements".to_string(),
            });
        }
        let mut out = [0.0f32; 16];
        for (slot, value) in out.iter_mut().zip(matrix.iter()) {
            *slot = value.as_f64().ok_or_else(|| MeshfitError::GlbStructure {
                detail: "node matrix element is not a number".to_string(),
            })? as f32;
        }
        return Ok(out);
    }
    let t = read_vec(node, "translation", [0.0, 0.0, 0.0]);
    let q = read_vec4(node, "rotation", [0.0, 0.0, 0.0, 1.0]);
    let s = read_vec(node, "scale", [1.0, 1.0, 1.0]);
    let [qx, qy, qz, qw] = q;
    // Rotation matrix from a unit quaternion (glTF quaternions are
    // stored x, y, z, w), written directly in column-major order.
    let r = [
        1.0 - 2.0 * (qy * qy + qz * qz),
        2.0 * (qx * qy + qz * qw),
        2.0 * (qx * qz - qy * qw),
        0.0,
        2.0 * (qx * qy - qz * qw),
        1.0 - 2.0 * (qx * qx + qz * qz),
        2.0 * (qy * qz + qx * qw),
        0.0,
        2.0 * (qx * qz + qy * qw),
        2.0 * (qy * qz - qx * qw),
        1.0 - 2.0 * (qx * qx + qy * qy),
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ];
    let scaled = [
        r[0] * s[0],
        r[1] * s[0],
        r[2] * s[0],
        r[3], //
        r[4] * s[1],
        r[5] * s[1],
        r[6] * s[1],
        r[7], //
        r[8] * s[2],
        r[9] * s[2],
        r[10] * s[2],
        r[11], //
        t[0],
        t[1],
        t[2],
        1.0,
    ];
    Ok(scaled)
}

fn read_vec(node: &Value, key: &str, default: [f32; 3]) -> [f32; 3] {
    match node.get(key).and_then(Value::as_array) {
        Some(values) if values.len() == 3 => [
            values[0].as_f64().unwrap_or(0.0) as f32,
            values[1].as_f64().unwrap_or(0.0) as f32,
            values[2].as_f64().unwrap_or(0.0) as f32,
        ],
        _ => default,
    }
}

fn read_vec4(node: &Value, key: &str, default: [f32; 4]) -> [f32; 4] {
    match node.get(key).and_then(Value::as_array) {
        Some(values) if values.len() == 4 => [
            values[0].as_f64().unwrap_or(0.0) as f32,
            values[1].as_f64().unwrap_or(0.0) as f32,
            values[2].as_f64().unwrap_or(0.0) as f32,
            values[3].as_f64().unwrap_or(1.0) as f32,
        ],
        _ => default,
    }
}

/// World transforms for every node, walking the scene graph from
/// the default scene's roots. Nodes unreachable from the scene
/// keep identity transforms and are still reported.
pub fn node_world_transforms(doc: &GlbDocument) -> Result<Vec<NodeInfo>> {
    let nodes = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "document has no nodes array".to_string(),
        })?;
    let mut infos: Vec<NodeInfo> = nodes
        .iter()
        .map(|node| NodeInfo {
            name: node.get("name").and_then(Value::as_str).map(str::to_string),
            world: MAT4_IDENTITY,
            mesh: node.get("mesh").and_then(Value::as_u64).map(|v| v as usize),
            skin: node.get("skin").and_then(Value::as_u64).map(|v| v as usize),
        })
        .collect();
    let scene_index = doc.json.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
    let roots: Vec<usize> = doc
        .json
        .get("scenes")
        .and_then(Value::as_array)
        .and_then(|scenes| scenes.get(scene_index))
        .and_then(|scene| scene.get("nodes"))
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_u64)
                .map(|v| v as usize)
                .collect()
        })
        .unwrap_or_default();
    // Iterative DFS with an explicit stack (no recursion over
    // document-controlled depth) and a visited bound.
    let mut stack: Vec<(usize, [f32; 16])> =
        roots.iter().map(|root| (*root, MAT4_IDENTITY)).collect();
    let mut visited = 0usize;
    while let Some((index, parent_world)) = stack.pop() {
        visited += 1;
        if visited > nodes.len() {
            return Err(MeshfitError::GlbStructure {
                detail: "node graph has a cycle or duplicate parenting".to_string(),
            });
        }
        let node = &nodes[index];
        let world = mat4_mul(&parent_world, &node_local_matrix(node)?);
        infos[index].world = world;
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for child in children.iter().filter_map(Value::as_u64) {
                stack.push((child as usize, world));
            }
        }
    }
    Ok(infos)
}

/// A decoded skin: joint names in skin order, their node indices,
/// and inverse bind matrices.
#[derive(Debug, Clone)]
pub struct SkinInfo {
    /// Joint names parallel to `joint_nodes` (empty string when a
    /// joint node is unnamed).
    pub joint_names: Vec<String>,
    /// Node index per joint.
    pub joint_nodes: Vec<usize>,
    /// Inverse bind matrices, column-major, parallel to joints.
    pub inverse_bind: Vec<[f32; 16]>,
}

/// Decode one skin from the document.
pub fn extract_skin(doc: &GlbDocument, skin_index: usize) -> Result<SkinInfo> {
    let skin = doc
        .json
        .get("skins")
        .and_then(Value::as_array)
        .and_then(|list| list.get(skin_index))
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("skin {skin_index} missing"),
        })?;
    let nodes = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let joint_nodes: Vec<usize> = skin
        .get("joints")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_u64)
                .map(|v| v as usize)
                .collect()
        })
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("skin {skin_index} has no joints"),
        })?;
    let joint_names = joint_nodes
        .iter()
        .map(|node| {
            nodes
                .get(*node)
                .and_then(|node| node.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        })
        .collect();
    let ibm_index = skin
        .get("inverseBindMatrices")
        .and_then(Value::as_u64)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: format!("skin {skin_index} has no inverseBindMatrices"),
        })? as usize;
    let flat = doc.accessor_f32(ibm_index)?;
    if flat.len() != joint_nodes.len() * 16 {
        return Err(MeshfitError::GlbStructure {
            detail: "inverseBindMatrices count does not match joint count".to_string(),
        });
    }
    let inverse_bind = flat
        .chunks_exact(16)
        .map(|chunk| {
            let mut matrix = [0.0f32; 16];
            matrix.copy_from_slice(chunk);
            matrix
        })
        .collect();
    Ok(SkinInfo {
        joint_names,
        joint_nodes,
        inverse_bind,
    })
}

/// Axis-aligned bounds of a position set: (min, max).
pub fn bounds(positions: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    assert!(!positions.is_empty(), "bounds of an empty position set");
    let mut min = positions[0];
    let mut max = positions[0];
    for point in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    (min, max)
}

/// Euclidean distance between two points.
pub fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}
