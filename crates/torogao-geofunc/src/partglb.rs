//! The named-parts GLB writer — the native route for the
//! artefact-producing half of the bridge's parts runner
//! (`bridge/gf_bridge_parts_run.py`, Class 5 Python walk,
//! 2026-12-28).
//!
//! The Python runner's `write_glb` was a pure function of
//! triangle soups: positions quantised to 16 bits over the
//! file's bounding box under a root node carrying the
//! de-quantisation transform (`KHR_mesh_quantization`),
//! vertices welded by quantisation equality per node,
//! degenerate triangles dropped and counted, indices 16 or 32
//! bits by welded vertex count, no normals, no materials. That
//! function is ported here line-for-line in behaviour —
//! including numpy's round-half-to-even quantisation and its
//! lexicographic unique-row welding — so a parts GLB written
//! natively is the artefact the publisher's layout (DESIGN
//! section 10.2) defines, and [`crate::ledger::glb_node_faces`]
//! reads it back identically.
//!
//! What is NOT here: the runner's other half — executing a
//! GeoFunc programme in the publisher's Blender-hosted
//! Geometry Nodes runtime (`geofunc_rt`) and decomposing the
//! result from its provenance records. That half has no estate
//! equivalent: the geometry kernel is not ported (see the
//! crate doc), and Blender's evaluated Geometry Nodes graph
//! is the execution semantics. It is the named capability gap
//! in the Class 5 account, scoped there as its own commission;
//! this module removes everything *around* that kernel from
//! the Python column.

use std::collections::BTreeMap;

/// One named part's triangle soup, in the glTF frame: vertex
/// positions (f64, as the Python runner's evaluated soup) and
/// triangle indices (three per face).
pub struct PartSoup {
    /// Part name (the GLB node and mesh carry it).
    pub name: String,
    /// Vertex positions.
    pub vertices: Vec<[f64; 3]>,
    /// Triangle indices into `vertices`.
    pub faces: Vec<[i64; 3]>,
}

/// The outcome of a parts-GLB write: the GLB bytes and, per
/// part name, how many degenerate triangles quantisation
/// welding dropped (the Python runner's `dropped` map — parts
/// whose every triangle dropped are absent from the GLB but
/// present here).
pub struct PartsGlb {
    /// The complete GLB file bytes.
    pub bytes: Vec<u8>,
    /// Degenerate triangles dropped, per part name.
    pub dropped: BTreeMap<String, u64>,
}

fn pad4(bytes: &mut Vec<u8>, fill: u8) {
    while bytes.len() % 4 != 0 {
        bytes.push(fill);
    }
}

/// Quantise one coordinate the way `numpy.rint` does: round
/// half to even, then clamp to the u16 range.
fn quantise(value: f64) -> u16 {
    // Round half to even, spelt out: `f64::round_ties_even`
    // is stable only since Rust 1.87 and the workspace MSRV
    // is 1.85.
    let floor = value.floor();
    let fraction = value - floor;
    let rounded = if fraction < 0.5 {
        floor
    } else if fraction > 0.5 {
        floor + 1.0
    } else if (floor as i64) % 2 == 0 {
        floor
    } else {
        floor + 1.0
    };
    if rounded <= 0.0 {
        0
    } else if rounded >= 65535.0 {
        65535
    } else {
        rounded as u16
    }
}

/// Write the named-parts GLB for `parts`, in the publisher's
/// layout. Parts with no faces are skipped on input; a write
/// with no geometry at all is refused (`"no geometry"`, the
/// Python runner's `ValueError`).
pub fn write_parts_glb(parts: &[PartSoup]) -> Result<PartsGlb, String> {
    let live: Vec<&PartSoup> = parts.iter().filter(|part| !part.faces.is_empty()).collect();
    if live.is_empty() {
        return Err("no geometry".to_string());
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for part in &live {
        for vertex in &part.vertices {
            for axis in 0..3 {
                lo[axis] = lo[axis].min(vertex[axis]);
                hi[axis] = hi[axis].max(vertex[axis]);
            }
        }
    }
    let span: [f64; 3] = std::array::from_fn(|axis| {
        let span = hi[axis] - lo[axis];
        if span > 1e-12 { span } else { 1.0 }
    });

    let mut blob: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<serde_json::Value> = Vec::new();
    let mut accessors: Vec<serde_json::Value> = Vec::new();
    let mut meshes: Vec<serde_json::Value> = Vec::new();
    let mut nodes: Vec<serde_json::Value> = vec![serde_json::json!({
        "name": "root",
        "translation": lo,
        "scale": span,
        "children": [],
    })];
    let mut dropped: BTreeMap<String, u64> = BTreeMap::new();

    for part in &live {
        let face_count_in = part.faces.len();
        // Quantise, then weld by quantisation equality:
        // numpy.unique(axis=0) returns rows in lexicographic
        // order with an inverse index per original vertex.
        let quantised: Vec<[u16; 3]> = part
            .vertices
            .iter()
            .map(|vertex| {
                std::array::from_fn(|axis| quantise((vertex[axis] - lo[axis]) / span[axis] * 65535.0))
            })
            .collect();
        let mut unique: Vec<[u16; 3]> = quantised.clone();
        unique.sort();
        unique.dedup();
        let inverse: Vec<u32> = quantised
            .iter()
            .map(|row| unique.binary_search(row).expect("row is in the unique set") as u32)
            .collect();
        let mut faces: Vec<[u32; 3]> = part
            .faces
            .iter()
            .map(|face| face.map(|index| inverse[index as usize]))
            .filter(|face| face[0] != face[1] && face[1] != face[2] && face[0] != face[2])
            .collect();
        dropped.insert(part.name.clone(), (face_count_in - faces.len()) as u64);
        if faces.is_empty() {
            continue;
        }
        // Compact to the vertices the surviving faces use
        // (numpy.unique over the flattened index set, sorted).
        let mut used: Vec<u32> = faces.iter().flatten().copied().collect();
        used.sort_unstable();
        used.dedup();
        let welded: Vec<[u16; 3]> = used.iter().map(|index| unique[*index as usize]).collect();
        for face in faces.iter_mut() {
            for index in face.iter_mut() {
                *index = used.binary_search(index).expect("index is in the used set") as u32;
            }
        }
        let wide = welded.len() > 65535;
        // Positions payload, then indices payload, each
        // zero-padded to 4-byte alignment.
        let position_offset = blob.len();
        for vertex in &welded {
            for component in vertex {
                blob.extend_from_slice(&component.to_le_bytes());
            }
        }
        let position_length = blob.len() - position_offset;
        pad4(&mut blob, 0);
        let index_offset = blob.len();
        if wide {
            for index in faces.iter().flatten() {
                blob.extend_from_slice(&index.to_le_bytes());
            }
        } else {
            for index in faces.iter().flatten() {
                blob.extend_from_slice(&(*index as u16).to_le_bytes());
            }
        }
        let index_length = blob.len() - index_offset;
        pad4(&mut blob, 0);
        buffer_views.push(serde_json::json!({
            "buffer": 0, "byteOffset": position_offset, "byteLength": position_length, "target": 34962,
        }));
        buffer_views.push(serde_json::json!({
            "buffer": 0, "byteOffset": index_offset, "byteLength": index_length, "target": 34963,
        }));
        let view_base = buffer_views.len();
        let mut min = [u16::MAX; 3];
        let mut max = [0u16; 3];
        for vertex in &welded {
            for axis in 0..3 {
                min[axis] = min[axis].min(vertex[axis]);
                max[axis] = max[axis].max(vertex[axis]);
            }
        }
        accessors.push(serde_json::json!({
            "bufferView": view_base - 2, "componentType": 5123, "normalized": true,
            "count": welded.len(), "type": "VEC3", "min": min, "max": max,
        }));
        accessors.push(serde_json::json!({
            "bufferView": view_base - 1, "componentType": if wide { 5125 } else { 5123 },
            "count": faces.len() * 3, "type": "SCALAR",
        }));
        let accessor_base = accessors.len();
        meshes.push(serde_json::json!({
            "name": part.name,
            "primitives": [{ "attributes": { "POSITION": accessor_base - 2 }, "indices": accessor_base - 1, "mode": 4 }],
        }));
        nodes.push(serde_json::json!({ "name": part.name, "mesh": meshes.len() - 1 }));
        let child = nodes.len() - 1;
        nodes[0]["children"]
            .as_array_mut()
            .expect("root children array")
            .push(serde_json::json!(child));
    }

    let document = serde_json::json!({
        "asset": { "version": "2.0", "generator": "geofunc parts export (glbtool layout)" },
        "extensionsUsed": ["KHR_mesh_quantization"],
        "extensionsRequired": ["KHR_mesh_quantization"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": nodes,
        "meshes": meshes,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": blob.len() }],
    });
    let mut json_bytes = serde_json::to_vec(&document).map_err(|err| err.to_string())?;
    pad4(&mut json_bytes, b' ');
    let total = 12 + 8 + json_bytes.len() + 8 + blob.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&blob);
    Ok(PartsGlb { bytes: out, dropped })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn soup(name: &str, vertices: &[[f64; 3]], faces: &[[i64; 3]]) -> PartSoup {
        PartSoup {
            name: name.to_string(),
            vertices: vertices.to_vec(),
            faces: faces.to_vec(),
        }
    }

    #[test]
    fn empty_write_is_refused() {
        assert_eq!(write_parts_glb(&[]).err().as_deref(), Some("no geometry"));
        let part = soup("p", &[[0.0, 0.0, 0.0]], &[]);
        assert_eq!(write_parts_glb(&[part]).err().as_deref(), Some("no geometry"));
    }

    #[test]
    fn welding_drops_degenerates_and_counts_them() {
        // Two triangles sharing an edge, plus one triangle
        // whose vertices quantise onto a line's endpoints
        // (the middle vertex is a duplicate of the first).
        let part = soup(
            "part",
            &[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 0.0, 0.0],
            ],
            &[[0, 1, 2], [2, 1, 3], [0, 4, 1]],
        );
        let out = write_parts_glb(&[part]).expect("write succeeds");
        assert_eq!(out.dropped.get("part"), Some(&1));
        // The GLB parses and the ledger's own reader counts
        // one node's faces: 2 surviving triangles.
        let dir = std::env::temp_dir().join(format!("partglb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("parts.glb");
        std::fs::write(&path, &out.bytes).expect("write GLB");
        let nodes = crate::ledger::glb_node_faces(&path).expect("ledger reads the GLB");
        let total_faces: u64 = nodes.iter().map(|node| node.faces).sum();
        assert_eq!(total_faces, 2, "nodes: {nodes:?}");
        assert!(nodes.iter().any(|node| node.name == "part"));
    }

    #[test]
    fn quantisation_is_round_half_to_even() {
        // numpy.rint(0.5) == 0, rint(1.5) == 2, rint(2.5) == 2.
        assert_eq!(quantise(0.5), 0);
        assert_eq!(quantise(1.5), 2);
        assert_eq!(quantise(2.5), 2);
        assert_eq!(quantise(-3.0), 0);
        assert_eq!(quantise(70000.0), 65535);
    }
}
