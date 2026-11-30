//! S0 — intake & freeze.
//!
//! A generated or captured GLB enters the pipeline here and
//! nowhere else. Intake hashes the file, decodes every part, and
//! censuses it (vertex/face counts, watertightness, boundary and
//! non-manifold edges, degenerate faces — the measurement shape
//! the Hi3D probe established). Intake is fail-closed: non-finite
//! geometry, unreadable containers, and non-triangle primitives
//! are refused by name. What survives is frozen: the returned
//! [`FrozenInput`] is the run's named input, and every later
//! stage keys its records to the freeze hash.

use std::collections::HashMap;

use serde::Serialize;

use crate::error::{MeshfitError, Result};
use crate::geom::{self, MeshPart};
use crate::glb::GlbDocument;
use crate::hash::{geometry_hash, sha256_hex};

/// A triangle whose squared area falls below this is degenerate.
/// Units: donor units squared; the value sits far below any real
/// face on a character-scale mesh and far above f32 noise.
pub const DEGENERATE_AREA2_EPS: f32 = 1e-12;

/// Census of one part.
#[derive(Debug, Clone, Serialize)]
pub struct PartCensus {
    /// Part name (see [`MeshPart::name`]).
    pub name: String,
    /// Vertex count.
    pub vertex_count: usize,
    /// Triangle count.
    pub face_count: usize,
    /// Edges with exactly one incident face.
    pub boundary_edges: usize,
    /// Edges with more than two incident faces.
    pub nonmanifold_edges: usize,
    /// Faces with a repeated index or near-zero area.
    pub degenerate_faces: usize,
    /// W-5 geometry hash of this part's positions + indices.
    pub geometry_hash: String,
}

/// Census of a whole intake document.
#[derive(Debug, Clone, Serialize)]
pub struct IntakeCensus {
    /// Per-part census rows, in document order.
    pub parts: Vec<PartCensus>,
    /// Total vertices across parts.
    pub vertex_count: usize,
    /// Total triangles across parts.
    pub face_count: usize,
    /// Total boundary edges across parts.
    pub boundary_edges: usize,
    /// Total non-manifold edges across parts.
    pub nonmanifold_edges: usize,
    /// Total degenerate faces across parts.
    pub degenerate_faces: usize,
    /// True when every part has no boundary and no non-manifold
    /// edges. Generator output is normally NOT watertight; the
    /// census records it, S1 dispositions decide what it means.
    pub watertight: bool,
    /// True when any part carries JOINTS_0/WEIGHTS_0.
    pub skinned: bool,
    /// Joint count of the first skin, 0 when unskinned.
    pub joint_count: usize,
    /// Total morph targets across parts.
    pub morph_target_count: usize,
}

/// The S0 freeze record: the serializable identity of an intake.
/// Carries no wall-clock fields — the freeze is a pure function
/// of the input bytes, so twin runs produce identical records.
#[derive(Debug, Clone, Serialize)]
pub struct FreezeRecord {
    /// Stage identifier, always "S0".
    pub stage: &'static str,
    /// Caller-supplied source label (file name or generator run).
    pub source_name: String,
    /// SHA-256 of the exact input bytes.
    pub sha256: String,
    /// Input length in bytes.
    pub bytes: usize,
    /// The intake census.
    pub census: IntakeCensus,
    /// Generator variance note (design §3): neural proposers are
    /// seed-fixed but not bit-deterministic; the variance is
    /// measured per generator version and recorded, never hidden.
    /// Non-generator inputs record "not a generator output".
    pub generator_variance_note: String,
}

/// A frozen intake: parsed document, decoded parts, and the
/// freeze record. Later stages borrow from this, never re-read
/// the file.
pub struct FrozenInput {
    /// The freeze record (identity + census).
    pub record: FreezeRecord,
    /// The parsed document.
    pub doc: GlbDocument,
    /// Decoded parts, parallel to `record.census.parts`.
    pub parts: Vec<MeshPart>,
}

fn census_part(part: &MeshPart) -> PartCensus {
    census_primitive(&part.name, &part.data)
}

/// The per-part census over raw primitive data (the shape
/// [`census_part`] returns, for callers — part separation —
/// that hold geometry without a document part).
pub fn census_primitive(name: &str, data: &crate::geom::PrimitiveData) -> PartCensus {
    let mut edge_incidents: HashMap<(u32, u32), u32> = HashMap::new();
    let mut degenerate_faces = 0usize;
    for face in data.indices.chunks_exact(3) {
        let (a, b, c) = (face[0], face[1], face[2]);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let key = if u < v { (u, v) } else { (v, u) };
            *edge_incidents.entry(key).or_insert(0) += 1;
        }
        if a == b || b == c || a == c {
            degenerate_faces += 1;
            continue;
        }
        let pa = data.positions[a as usize];
        let pb = data.positions[b as usize];
        let pc = data.positions[c as usize];
        let u = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
        let v = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
        let cross = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let area2 = cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2];
        if area2 < DEGENERATE_AREA2_EPS {
            degenerate_faces += 1;
        }
    }
    let boundary_edges = edge_incidents.values().filter(|count| **count == 1).count();
    let nonmanifold_edges = edge_incidents.values().filter(|count| **count > 2).count();
    PartCensus {
        name: name.to_string(),
        vertex_count: data.positions.len(),
        face_count: data.indices.len() / 3,
        boundary_edges,
        nonmanifold_edges,
        degenerate_faces,
        geometry_hash: geometry_hash(&data.positions, &data.indices),
    }
}

fn check_finite(part: &MeshPart) -> Result<()> {
    for (index, vertex) in part.data.positions.iter().enumerate() {
        if !vertex.iter().all(|component| component.is_finite()) {
            return Err(MeshfitError::NonFiniteGeometry {
                attribute: "POSITION",
                index,
            });
        }
    }
    if let Some(normals) = &part.data.normals {
        for (index, normal) in normals.iter().enumerate() {
            if !normal.iter().all(|component| component.is_finite()) {
                return Err(MeshfitError::NonFiniteGeometry {
                    attribute: "NORMAL",
                    index,
                });
            }
        }
    }
    for (target, deltas) in part.data.morph_positions.iter().enumerate() {
        for (index, delta) in deltas.iter().enumerate() {
            if !delta.iter().all(|component| component.is_finite()) {
                return Err(MeshfitError::NonFiniteGeometry {
                    attribute: "morph target POSITION",
                    index: target * deltas.len() + index,
                });
            }
        }
    }
    Ok(())
}

/// Run S0 intake over raw GLB bytes.
///
/// `generator_variance_note` is recorded verbatim in the freeze
/// record; pass the measured generator variance for generator
/// output, or "not a generator output" for captured/authored
/// inputs.
pub fn intake(
    bytes: &[u8],
    source_name: &str,
    generator_variance_note: &str,
) -> Result<FrozenInput> {
    let doc = GlbDocument::parse(bytes)?;
    let parts = geom::extract_parts(&doc)?;
    if parts.is_empty() {
        return Err(MeshfitError::GlbStructure {
            detail: "document contains no mesh primitives".to_string(),
        });
    }
    for part in &parts {
        check_finite(part)?;
    }
    let part_census: Vec<PartCensus> = parts.iter().map(census_part).collect();
    let census = IntakeCensus {
        vertex_count: part_census.iter().map(|part| part.vertex_count).sum(),
        face_count: part_census.iter().map(|part| part.face_count).sum(),
        boundary_edges: part_census.iter().map(|part| part.boundary_edges).sum(),
        nonmanifold_edges: part_census.iter().map(|part| part.nonmanifold_edges).sum(),
        degenerate_faces: part_census.iter().map(|part| part.degenerate_faces).sum(),
        watertight: part_census
            .iter()
            .all(|part| part.boundary_edges == 0 && part.nonmanifold_edges == 0),
        skinned: parts.iter().any(|part| part.data.joints.is_some()),
        joint_count: doc
            .json
            .get("skins")
            .and_then(serde_json::Value::as_array)
            .and_then(|skins| skins.first())
            .and_then(|skin| skin.get("joints"))
            .and_then(serde_json::Value::as_array)
            .map(|joints| joints.len())
            .unwrap_or(0),
        morph_target_count: parts
            .iter()
            .map(|part| part.data.morph_positions.len())
            .sum(),
        parts: part_census,
    };
    let record = FreezeRecord {
        stage: "S0",
        source_name: source_name.to_string(),
        sha256: sha256_hex(bytes),
        bytes: bytes.len(),
        census,
        generator_variance_note: generator_variance_note.to_string(),
    };
    Ok(FrozenInput { record, doc, parts })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::triangle_glb;

    #[test]
    fn intake_censuses_a_triangle() {
        let frozen =
            intake(&triangle_glb(), "triangle", "not a generator output").expect("intake succeeds");
        assert_eq!(frozen.record.census.vertex_count, 3);
        assert_eq!(frozen.record.census.face_count, 1);
        assert_eq!(frozen.record.census.boundary_edges, 3);
        assert!(!frozen.record.census.watertight);
        assert_eq!(frozen.record.sha256.len(), 64);
    }
}
