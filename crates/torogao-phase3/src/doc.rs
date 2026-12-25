//! The mesh document model (SPEC §2.3): an ordered
//! vertex buffer, an ordered face buffer (quads
//! preserved), per-vertex UV, per-vertex mask, and
//! per-vertex skin weights — carried by every command
//! and never invalidated by a sculpt command (fixed
//! topology: a sculpt command changes positions and
//! mask only, so a weight's vertex correspondence can
//! never be orphaned, SPIKE §3).
//!
//! Sections for the incremental digest (SPEC §2.2.3):
//! header (format/name/level), positions, topology
//! (faces), UV, mask, weights. The digest definition is
//! torogao's Phase 2 rule: SHA-256 over the document's
//! canonical bytes; the incremental path recomputes
//! only dirtied sections' canonical fragments and
//! recomposes — the recomposition is the canonical
//! bytes, byte for byte.

use crate::sha256_hex;

/// The mesh document format tag.
pub const MESH_FORMAT: &str = "torogao-mesh-doc/1";

/// Bounded work (SPEC §2.2.4): the vertex bound a
/// `mesh.new` document may carry.
pub const MAX_VERTICES: usize = 2_000_000;

/// Section bits for dirty tracking.
pub type DirtySections = u32;
pub const SECTION_HEADER: DirtySections = 1 << 0;
pub const SECTION_POSITIONS: DirtySections = 1 << 1;
pub const SECTION_TOPOLOGY: DirtySections = 1 << 2;
pub const SECTION_UV: DirtySections = 1 << 3;
pub const SECTION_MASK: DirtySections = 1 << 4;
pub const SECTION_WEIGHTS: DirtySections = 1 << 5;
pub const SECTION_ALL: DirtySections = SECTION_HEADER
    | SECTION_POSITIONS
    | SECTION_TOPOLOGY
    | SECTION_UV
    | SECTION_MASK
    | SECTION_WEIGHTS;

/// One skin-weight entry: a bone index and its weight.
/// Weights are data carried by the document; no Phase 3
/// Step 1 command authors them.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkinWeight {
    pub bone: u32,
    pub weight: f32,
}

/// A named refusal: every bounded-work and validation
/// failure is refused by name (Tiger Style).
#[derive(Debug, Clone, PartialEq)]
pub struct MeshRefusal {
    pub code: &'static str,
    pub message: String,
}

impl MeshRefusal {
    pub fn new(code: &'static str, message: String) -> Self {
        MeshRefusal { code, message }
    }
}

impl std::fmt::Display for MeshRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for MeshRefusal {}

/// The mesh document (SPEC §2.3). `level` is the single
/// multiresolution level this Step 1 core operates at;
/// the level stack itself is Step 2.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MeshDoc {
    pub format: String,
    pub name: String,
    pub level: u8,
    pub positions: Vec<[f32; 3]>,
    /// Face index tuples; quads are preserved as
    /// 4-tuples, triangles as 3-tuples. No other arity
    /// is admitted.
    pub faces: Vec<Vec<u32>>,
    pub uv: Vec<[f32; 2]>,
    pub mask: Vec<f32>,
    pub weights: Vec<Vec<SkinWeight>>,
}

impl MeshDoc {
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Validate the document's shape and bounds. Every
    /// check runs before any command touches the
    /// document, so a refused `mesh.new` leaves the
    /// stack unchanged.
    pub fn validate(&self) -> Result<(), MeshRefusal> {
        if self.format != MESH_FORMAT {
            return Err(MeshRefusal::new(
                "FormatMismatch",
                format!("format {:?} is not {MESH_FORMAT:?}", self.format),
            ));
        }
        let n = self.positions.len();
        if n == 0 {
            return Err(MeshRefusal::new(
                "EmptyMesh",
                "a mesh document carries at least one vertex".to_string(),
            ));
        }
        if n > MAX_VERTICES {
            return Err(MeshRefusal::new(
                "MeshTooLarge",
                format!("vertex count {n} exceeds the bound of {MAX_VERTICES}"),
            ));
        }
        for (i, p) in self.positions.iter().enumerate() {
            if !p.iter().all(|c| c.is_finite()) {
                return Err(MeshRefusal::new(
                    "NonFinitePosition",
                    format!("vertex {i} has a non-finite position"),
                ));
            }
        }
        if self.uv.len() != n || self.mask.len() != n || self.weights.len() != n {
            return Err(MeshRefusal::new(
                "SectionLengthMismatch",
                format!(
                    "per-vertex sections must match the vertex count {n}: uv {}, mask {}, weights {}",
                    self.uv.len(),
                    self.mask.len(),
                    self.weights.len()
                ),
            ));
        }
        for (i, m) in self.mask.iter().enumerate() {
            if !m.is_finite() || !(0.0..=1.0).contains(m) {
                return Err(MeshRefusal::new(
                    "MaskOutOfRange",
                    format!("mask[{i}] = {m} is outside [0, 1]"),
                ));
            }
        }
        for (i, ws) in self.weights.iter().enumerate() {
            for w in ws {
                if !w.weight.is_finite() || w.weight < 0.0 {
                    return Err(MeshRefusal::new(
                        "InvalidSkinWeight",
                        format!("vertex {i} carries a non-finite or negative skin weight"),
                    ));
                }
            }
        }
        for (fi, face) in self.faces.iter().enumerate() {
            if face.len() < 3 || face.len() > 4 {
                return Err(MeshRefusal::new(
                    "FaceArity",
                    format!(
                        "face {fi} has {} indices; only triangles and quads are admitted",
                        face.len()
                    ),
                ));
            }
            for (k, &idx) in face.iter().enumerate() {
                if idx as usize >= n {
                    return Err(MeshRefusal::new(
                        "FaceIndexOutOfRange",
                        format!("face {fi} index {idx} is outside the vertex count {n}"),
                    ));
                }
                if face[..k].contains(&idx) {
                    return Err(MeshRefusal::new(
                        "DegenerateFace",
                        format!("face {fi} repeats vertex index {idx}"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// The document's canonical bytes (the cold digest
    /// definition): the eight section fragments in
    /// sorted-key order, joined as one JSON object.
    /// Sections serialise directly with serde_json's
    /// writer (f32 in shortest round-trip form) — a
    /// mesh document's canonical form is DEFINED as
    /// these bytes, and the stack's incremental digest
    /// recomposes exactly them from cached fragments,
    /// so incremental == cold by construction and the
    /// digest-equality gate pins it after every
    /// command. (Routing f32 sections through a
    /// `Value` tree would widen every float to f64
    /// text — a different, slower definition; this
    /// tree's definition is the direct-writer form,
    /// stated here as the definition of record.)
    pub fn canonical_bytes(&self) -> Vec<u8> {
        const KEYS: [&str; 8] = [
            "faces", "format", "level", "mask", "name", "positions", "uv", "weights",
        ];
        let mut out = Vec::new();
        out.push(b'{');
        for (i, key) in KEYS.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            out.extend_from_slice(&self.section_fragment(key));
        }
        out.push(b'}');
        out
    }

    /// The document hash under the cold definition:
    /// SHA-256 over the canonical bytes. The stack's
    /// incremental digest must equal this at every
    /// point (definition-preserving, Phase 2 C-1).
    pub fn hash(&self) -> String {
        sha256_hex(&self.canonical_bytes())
    }

    /// Canonical fragment bytes for one top-level key,
    /// as they appear in the canonical document bytes:
    /// `"key":<canonical value>`. Recomposition joins
    /// the fragments in sorted-key order.
    pub(crate) fn section_fragment(&self, key: &str) -> Vec<u8> {
        // Serialised directly with serde_json's writer —
        // NOT through a `Value` tree (a 34k-vertex section
        // as a Value tree costs more than the rest of the
        // command combined; measured in the Step 1 rate
        // leg). The bytes are the canonical fragment by
        // construction: arrays keep their order, numbers
        // use serde_json's own formatting, and the one
        // object type inside a section (SkinWeight)
        // declares its fields in sorted-key order. The
        // digest-equality gate pins fragment ==
        // canonical bytes after every command.
        let mut out = Vec::new();
        out.extend_from_slice(format!("\"{key}\":").as_bytes());
        let written = match key {
            "faces" => serde_json::to_writer(&mut out, &self.faces),
            "format" => serde_json::to_writer(&mut out, &self.format),
            "level" => serde_json::to_writer(&mut out, &self.level),
            "mask" => serde_json::to_writer(&mut out, &self.mask),
            "name" => serde_json::to_writer(&mut out, &self.name),
            "positions" => serde_json::to_writer(&mut out, &self.positions),
            "uv" => serde_json::to_writer(&mut out, &self.uv),
            "weights" => serde_json::to_writer(&mut out, &self.weights),
            _ => serde_json::to_writer(&mut out, &serde_json::Value::Null),
        };
        debug_assert!(written.is_ok());
        out
    }

    /// Per-vertex normals: the area-weighted sum of
    /// adjacent face normals accumulated in face-index
    /// order, normalised. A vertex with no adjacent
    /// face (or a zero sum) gets the zero normal, which
    /// every brush reads as "no displacement along the
    /// normal" — never a NaN.
    pub fn vertex_normals(&self) -> Vec<[f32; 3]> {
        let mut normals = vec![[0.0f32; 3]; self.positions.len()];
        for face in &self.faces {
            let p0 = self.positions[face[0] as usize];
            // Fan triangulation in recorded order: the
            // face normal accumulates each fan triangle's
            // unnormalised cross product (area-weighted).
            for k in 1..face.len() - 1 {
                let pa = self.positions[face[k] as usize];
                let pb = self.positions[face[k + 1] as usize];
                let u = [pa[0] - p0[0], pa[1] - p0[1], pa[2] - p0[2]];
                let v = [pb[0] - p0[0], pb[1] - p0[1], pb[2] - p0[2]];
                let c = cross(u, v);
                for &idx in &[face[0], face[k], face[k + 1]] {
                    let n = &mut normals[idx as usize];
                    n[0] += c[0];
                    n[1] += c[1];
                    n[2] += c[2];
                }
            }
        }
        for n in normals.iter_mut() {
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if len > 0.0 {
                n[0] /= len;
                n[1] /= len;
                n[2] /= len;
            }
        }
        normals
    }

    /// Adjacency built once per topology (topology is
    /// fixed under sculpt commands, so the stack caches
    /// this): per-vertex topological neighbours (sorted,
    /// deduplicated) and per-vertex adjacent face
    /// indices (ascending face order).
    pub fn adjacency(&self) -> (Vec<Vec<u32>>, Vec<Vec<u32>>) {
        let mut vertex_faces: Vec<Vec<u32>> = vec![Vec::new(); self.positions.len()];
        for (fi, face) in self.faces.iter().enumerate() {
            for &idx in face {
                vertex_faces[idx as usize].push(fi as u32);
            }
        }
        (self.neighbours(), vertex_faces)
    }

    /// One vertex's normal from its adjacent faces,
    /// accumulated in ascending face order over each
    /// face's fan triangles in recorded order — the
    /// same arithmetic and order as `vertex_normals`,
    /// so an incrementally refreshed normal is
    /// byte-identical to the cold computation.
    pub fn normal_for(&self, vertex_faces: &[Vec<u32>], v: usize) -> [f32; 3] {
        let mut n = [0.0f32; 3];
        for &fi in &vertex_faces[v] {
            let face = &self.faces[fi as usize];
            let p0 = self.positions[face[0] as usize];
            for k in 1..face.len() - 1 {
                let tri = [face[0], face[k], face[k + 1]];
                if !tri.contains(&(v as u32)) {
                    continue;
                }
                let pa = self.positions[face[k] as usize];
                let pb = self.positions[face[k + 1] as usize];
                let u = [pa[0] - p0[0], pa[1] - p0[1], pa[2] - p0[2]];
                let w = [pb[0] - p0[0], pb[1] - p0[1], pb[2] - p0[2]];
                let c = cross(u, w);
                n[0] += c[0];
                n[1] += c[1];
                n[2] += c[2];
            }
        }
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 0.0 {
            n[0] /= len;
            n[1] /= len;
            n[2] /= len;
        }
        n
    }

    /// Topological neighbours per vertex: the sorted,
    /// deduplicated union of face-adjacent vertices.
    /// Built by scanning faces in index order; the
    /// result is in index order by construction, so no
    /// hash-map iteration can influence Smooth.
    pub fn neighbours(&self) -> Vec<Vec<u32>> {
        let mut sets: Vec<Vec<u32>> = vec![Vec::new(); self.positions.len()];
        for face in &self.faces {
            for (k, &a) in face.iter().enumerate() {
                for (j, &b) in face.iter().enumerate() {
                    if k != j {
                        sets[a as usize].push(b);
                    }
                }
            }
        }
        for set in sets.iter_mut() {
            set.sort_unstable();
            set.dedup();
        }
        sets
    }
}

pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}
