//! GLB structure reader for uecheck.
//!
//! Reads the glTF JSON document through the crate's fail-closed
//! [`crate::glb::GlbDocument`] parser and normalises it into the
//! engine's [`AssetModel`]: node names/kinds/parents, root
//! translations, per-primitive material presence, and world-space
//! geometry bounds (accessor min/max composed through the node
//! hierarchy's TRS/matrix transforms). No BIN data is
//! dereferenced — every fact here lives in the JSON chunk.

use serde_json::Value;

use super::{AssetFormat, AssetModel, AssetNode, Bounds, NodeKind};

/// Node-count budget for a checked GLB.
const NODES_MAX: usize = 1_000_000;
/// Hierarchy depth budget for the bounds walk.
const DEPTH_MAX: usize = 512;

/// A 4x4 matrix in column-major order (the glTF layout).
type Mat4 = [f64; 16];

const MAT_IDENTITY: Mat4 = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[k * 4 + row] * b[col * 4 + k];
            }
            out[col * 4 + row] = sum;
        }
    }
    out
}

fn mat_from_trs(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> Mat4 {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    // Rotation columns, scaled per axis, translation in column 3.
    [
        (1.0 - 2.0 * (yy + zz)) * s[0],
        2.0 * (xy + wz) * s[0],
        2.0 * (xz - wy) * s[0],
        0.0,
        2.0 * (xy - wz) * s[1],
        (1.0 - 2.0 * (xx + zz)) * s[1],
        2.0 * (yz + wx) * s[1],
        0.0,
        2.0 * (xz + wy) * s[2],
        2.0 * (yz - wx) * s[2],
        (1.0 - 2.0 * (xx + yy)) * s[2],
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

fn transform_point(m: &Mat4, p: [f64; 3]) -> [f64; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

fn transform_bounds(m: &Mat4, bounds: Bounds) -> Bounds {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for i in 0..8 {
        let corner = [
            if i & 1 == 0 {
                bounds.min[0]
            } else {
                bounds.max[0]
            },
            if i & 2 == 0 {
                bounds.min[1]
            } else {
                bounds.max[1]
            },
            if i & 4 == 0 {
                bounds.min[2]
            } else {
                bounds.max[2]
            },
        ];
        let p = transform_point(m, corner);
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    Bounds { min, max }
}

fn json_vec3(value: Option<&Value>) -> Option<[f64; 3]> {
    let items = value?.as_array()?;
    if items.len() != 3 {
        return None;
    }
    Some([items[0].as_f64()?, items[1].as_f64()?, items[2].as_f64()?])
}

fn json_index(value: Option<&Value>, what: &str) -> Result<Option<usize>, String> {
    match value {
        None => Ok(None),
        Some(v) => {
            let raw = v
                .as_u64()
                .ok_or_else(|| format!("{what} index is not an unsigned integer"))?;
            usize::try_from(raw)
                .map(Some)
                .map_err(|_| format!("{what} index overflows usize"))
        }
    }
}

fn node_local_matrix(node: &Value) -> Mat4 {
    if let Some(items) = node.get("matrix").and_then(Value::as_array) {
        if items.len() == 16 {
            let mut m = [0.0; 16];
            let mut ok = true;
            for (slot, item) in m.iter_mut().zip(items) {
                match item.as_f64() {
                    Some(v) => *slot = v,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                return m;
            }
        }
        return MAT_IDENTITY;
    }
    let t = json_vec3(node.get("translation")).unwrap_or([0.0, 0.0, 0.0]);
    let s = json_vec3(node.get("scale")).unwrap_or([1.0, 1.0, 1.0]);
    let q = node
        .get("rotation")
        .and_then(Value::as_array)
        .filter(|items| items.len() == 4)
        .map(|items| {
            [
                items[0].as_f64().unwrap_or(0.0),
                items[1].as_f64().unwrap_or(0.0),
                items[2].as_f64().unwrap_or(0.0),
                items[3].as_f64().unwrap_or(1.0),
            ]
        })
        .unwrap_or([0.0, 0.0, 0.0, 1.0]);
    mat_from_trs(t, q, s)
}

/// Read GLB bytes into the normalised model.
pub fn read(bytes: &[u8]) -> Result<AssetModel, String> {
    let doc = crate::glb::GlbDocument::parse(bytes).map_err(|e| e.to_string())?;
    let json = &doc.json;

    let nodes_json = json
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or("glTF document has no nodes array")?;
    if nodes_json.len() > NODES_MAX {
        return Err(format!(
            "node count {} over the {NODES_MAX} budget",
            nodes_json.len()
        ));
    }
    let meshes = json.get("meshes").and_then(Value::as_array);
    let accessors = json.get("accessors").and_then(Value::as_array);

    // Scene roots from the active scene.
    let scenes = json
        .get("scenes")
        .and_then(Value::as_array)
        .ok_or("glTF document has no scenes array")?;
    let scene_index = json_index(json.get("scene"), "scene")?.unwrap_or(0);
    let scene = scenes
        .get(scene_index)
        .ok_or("active scene index out of range")?;
    let mut roots: Vec<usize> = Vec::new();
    if let Some(list) = scene.get("nodes").and_then(Value::as_array) {
        for item in list {
            let raw = item
                .as_u64()
                .ok_or("scene root is not an unsigned integer")?;
            let idx = usize::try_from(raw).map_err(|_| "scene root overflows usize")?;
            if idx >= nodes_json.len() {
                return Err("scene root index out of range".to_string());
            }
            roots.push(idx);
        }
    }

    // Pass 1: parents from children lists (a node with two
    // parents is a structural error in glTF and refused) and the
    // local matrices.
    let mut parents: Vec<Option<usize>> = vec![None; nodes_json.len()];
    let mut locals: Vec<Mat4> = Vec::with_capacity(nodes_json.len());
    for (index, node) in nodes_json.iter().enumerate() {
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for child in children {
                let raw = child
                    .as_u64()
                    .ok_or("child index is not an unsigned integer")?;
                let child = usize::try_from(raw).map_err(|_| "child index overflows usize")?;
                if child >= nodes_json.len() {
                    return Err("child index out of range".to_string());
                }
                if parents[child].is_some() {
                    return Err(format!("node {child} has two parents"));
                }
                parents[child] = Some(index);
            }
        }
        locals.push(node_local_matrix(node));
    }

    // Pass 2: the normalised nodes, with mesh-local bounds.
    let mut nodes: Vec<AssetNode> = Vec::with_capacity(nodes_json.len());
    for (index, node) in nodes_json.iter().enumerate() {
        let mesh_index = json_index(node.get("mesh"), "mesh")?;
        let kind = if mesh_index.is_some() {
            NodeKind::Mesh
        } else if node.get("camera").is_some() {
            NodeKind::Other
        } else {
            NodeKind::Empty
        };
        let translation = json_vec3(node.get("translation")).unwrap_or([0.0; 3]);
        let translation = if node.get("matrix").is_some() {
            let m = locals[index];
            [m[12], m[13], m[14]]
        } else {
            translation
        };

        // Mesh-local bounds + material presence from primitives.
        let mut local_bounds: Option<Bounds> = None;
        let mut has_material = false;
        if let (Some(mi), Some(meshes), Some(accessors)) = (mesh_index, meshes, accessors) {
            let mesh = meshes.get(mi).ok_or("mesh index out of range")?;
            if let Some(prims) = mesh.get("primitives").and_then(Value::as_array) {
                for prim in prims {
                    if prim.get("material").is_some() {
                        has_material = true;
                    }
                    let pos = prim
                        .get("attributes")
                        .and_then(|attrs| attrs.get("POSITION"));
                    let Some(ai) = json_index(pos, "POSITION accessor")? else {
                        continue;
                    };
                    let accessor = accessors
                        .get(ai)
                        .ok_or("POSITION accessor index out of range")?;
                    let min = json_vec3(accessor.get("min"));
                    let max = json_vec3(accessor.get("max"));
                    if let (Some(min), Some(max)) = (min, max) {
                        let b = Bounds { min, max };
                        local_bounds = Some(match local_bounds {
                            None => b,
                            Some(prev) => prev.union(b),
                        });
                    }
                }
            }
        }

        nodes.push(AssetNode {
            name: node
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            kind,
            parent: parents[index],
            translation,
            has_material,
            // Mesh-local for now; composed to world space below.
            bounds: local_bounds,
            bounds_note: None,
        });
    }

    // World bounds: explicit-stack walk from the roots, so an
    // adversarial hierarchy cannot overflow the call stack.
    let mut world: Vec<Option<Bounds>> = vec![None; nodes.len()];
    let mut stack: Vec<(usize, Mat4, usize)> = roots
        .iter()
        .map(|&root| (root, locals[root], 0usize))
        .collect();
    while let Some((index, matrix, depth)) = stack.pop() {
        if depth > DEPTH_MAX {
            return Err(format!("node hierarchy deeper than {DEPTH_MAX}"));
        }
        if let Some(local) = nodes[index].bounds {
            world[index] = Some(transform_bounds(&matrix, local));
        }
        if let Some(children) = nodes_json[index].get("children").and_then(Value::as_array) {
            for child in children {
                // Indices were range-validated in pass 1.
                let Some(raw) = child.as_u64() else { continue };
                let Ok(child) = usize::try_from(raw) else {
                    continue;
                };
                if child < nodes.len() {
                    let child_matrix = mat_mul(&matrix, &locals[child]);
                    stack.push((child, child_matrix, depth + 1));
                }
            }
        }
    }
    for (index, node) in nodes.iter_mut().enumerate() {
        node.bounds = world[index];
        if node.kind == NodeKind::Mesh && node.bounds.is_none() {
            node.bounds_note = Some("mesh carries no POSITION accessor min/max".to_string());
        }
    }

    Ok(AssetModel {
        format: AssetFormat::Glb,
        nodes,
        roots,
        fbx_globals: None,
    })
}
