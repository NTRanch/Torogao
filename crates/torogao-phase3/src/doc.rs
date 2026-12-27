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
/// Step 3: the UV seam list (SPEC §6) is document data
/// with its own digest section, so a seam command
/// dirties only it.
pub const SECTION_SEAMS: DirtySections = 1 << 6;
/// A10 provenance (2026-12-26): the per-vertex donor
/// list is document data with its own digest section,
/// a whole-list fragment like the seams section.
pub const SECTION_DONORS: DirtySections = 1 << 7;
pub const SECTION_ALL: DirtySections = SECTION_HEADER
    | SECTION_POSITIONS
    | SECTION_TOPOLOGY
    | SECTION_UV
    | SECTION_MASK
    | SECTION_WEIGHTS
    | SECTION_SEAMS
    | SECTION_DONORS;

/// The provenance sentinel: a vertex with no single
/// donor — minted by a mixing rule (subdivision
/// midpoints and centres, hole-fill centroids) or
/// never produced by a weight transfer at all. A
/// donor entry of `NO_DONOR` claims nothing about
/// where the vertex's weights came from, and the
/// provenance leak leg treats its paint as
/// unexplained by any donor.
pub const NO_DONOR: u32 = u32::MAX;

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
    /// UV seam edges (SPEC §6, Step 3): unordered
    /// vertex pairs, each stored as `[min, max]`, the
    /// list sorted, no duplicates — the normal form
    /// the seam commands maintain. Seams are document
    /// data: marking one changes no geometry and is
    /// undoable like any command. Documents written
    /// before Step 3 carry no `seams` key; the field
    /// defaults to empty and serialises only when
    /// non-empty, so every pre-Step-3 payload, op-log
    /// and hash is unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seams: Vec<[u32; 2]>,
    /// Per-vertex weight-transfer provenance (A10
    /// provenance machinery, Owner ruling 2026-12-26):
    /// when non-empty, one entry per vertex — the
    /// index, in the retopo session's source document,
    /// of the source vertex this vertex's skin weights
    /// were copied from by the transfer rule, or
    /// `NO_DONOR` where the vertex has no single donor
    /// (minted by a mixing rule after the transfer, or
    /// never transferred). The record is what lets the
    /// A10.1 leak leg judge the transfer by origin
    /// rather than by position: paint copied verbatim
    /// from its recorded donor is source-carried,
    /// whatever the sculpt did to the donor's position.
    /// Documents that never passed through a transfer
    /// carry no list; the field serialises only when
    /// non-empty, so every pre-provenance payload,
    /// op-log and hash is unchanged (the `seams` rule).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub donors: Vec<u32>,
    /// Per-region packing (Owner ruling 2026-12-26, gate
    /// (c)): atlas index per vertex, written by
    /// `pack_regions` — each region's charts homed to
    /// that region's own atlas. Documents the
    /// single-atlas pack produced carry no `uv_atlas`
    /// key; the field defaults to empty and serialises
    /// only when non-empty, so every pre-existing
    /// payload, op-log and hash is unchanged (the
    /// `seams` discipline above). Readers treat a
    /// missing entry as atlas 0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uv_atlas: Vec<u32>,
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
        if !self.donors.is_empty() && self.donors.len() != n {
            return Err(MeshRefusal::new(
                "SectionLengthMismatch",
                format!(
                    "the provenance list is empty or matches the vertex count {n}: donors {}",
                    self.donors.len()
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
        for (si, seam) in self.seams.iter().enumerate() {
            let (a, b) = (seam[0], seam[1]);
            if a == b {
                return Err(MeshRefusal::new(
                    "SeamSelfEdge",
                    format!("seam {si} joins vertex {a} to itself"),
                ));
            }
            if a as usize >= n || b as usize >= n {
                return Err(MeshRefusal::new(
                    "SeamIndexOutOfRange",
                    format!("seam {si} ({a}, {b}) is outside the vertex count {n}"),
                ));
            }
            let key = if a < b { [a, b] } else { [b, a] };
            if self.seams[..si]
                .iter()
                .any(|s| [s[0].min(s[1]), s[0].max(s[1])] == key)
            {
                return Err(MeshRefusal::new(
                    "SeamDuplicate",
                    format!("seam ({}, {}) is recorded twice", key[0], key[1]),
                ));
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
        // Sorted-key order; the Step 3 `seams` key
        // sorts between `positions` and `uv` and the
        // A10 `donors` key sorts before `faces`; both
        // are emitted only when non-empty (the serde
        // skip rule), so a document carrying neither
        // list keeps the Step 1–2 canonical bytes —
        // and therefore every Step 1–2 hash — unchanged.
        const BASE_KEYS: [&str; 8] = [
            "faces", "format", "level", "mask", "name", "positions", "uv", "weights",
        ];
        let mut out = Vec::new();
        out.push(b'{');
        let mut first = true;
        if !self.donors.is_empty() {
            out.extend_from_slice(&self.section_fragment("donors"));
            first = false;
        }
        for key in BASE_KEYS {
            if !first {
                out.push(b',');
            }
            first = false;
            out.extend_from_slice(&self.section_fragment(key));
            if key == "positions" && !self.seams.is_empty() {
                out.push(b',');
                out.extend_from_slice(&self.section_fragment("seams"));
            }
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
            "donors" => serde_json::to_writer(&mut out, &self.donors),
            "faces" => serde_json::to_writer(&mut out, &self.faces),
            "format" => serde_json::to_writer(&mut out, &self.format),
            "level" => serde_json::to_writer(&mut out, &self.level),
            "mask" => serde_json::to_writer(&mut out, &self.mask),
            "name" => serde_json::to_writer(&mut out, &self.name),
            "positions" => serde_json::to_writer(&mut out, &self.positions),
            "seams" => serde_json::to_writer(&mut out, &self.seams),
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

/// Skin weights averaged over `parents` (Step 2
/// attribute propagation): bones are collected in
/// first-appearance order across the parent lists (in
/// parent order), each bone's averaged weight is the
/// sum of its weights over the parents (a parent not
/// carrying the bone contributes 0) divided by the
/// parent count. Bones whose averaged weight is 0 are
/// dropped, except that a vertex whose parents carry
/// any weight entry never ends up with an empty list:
/// the first parent's first bone is retained at 0.0.
/// No vertex is ever orphaned by subdivision. Step 3
/// reuses the same rule wherever a new vertex inherits
/// weights from existing ones (hole-fill centroids,
/// retopo patch vertices), so the rule exists once.
pub(crate) fn averaged_weights(parents: &[&Vec<SkinWeight>]) -> Vec<SkinWeight> {
    let mut bones: Vec<u32> = Vec::new();
    let mut sums: Vec<f32> = Vec::new();
    for list in parents {
        for w in list.iter() {
            match bones.iter().position(|&b| b == w.bone) {
                Some(i) => sums[i] += w.weight,
                None => {
                    bones.push(w.bone);
                    sums.push(w.weight);
                }
            }
        }
    }
    let inv = 1.0 / parents.len() as f32;
    let mut out: Vec<SkinWeight> = bones
        .iter()
        .zip(sums.iter())
        .filter(|pair| *pair.1 > 0.0)
        .map(|(bone, s)| SkinWeight {
            bone: *bone,
            weight: s * inv,
        })
        .collect();
    if out.is_empty() {
        if let Some(first) = parents.iter().find_map(|l| l.first()) {
            out.push(SkinWeight {
                bone: first.bone,
                weight: 0.0,
            });
        }
    }
    out
}

fn mean3(values: &[[f32; 3]]) -> [f32; 3] {
    let mut acc = [0.0f32; 3];
    for v in values {
        acc[0] += v[0];
        acc[1] += v[1];
        acc[2] += v[2];
    }
    let inv = 1.0 / values.len() as f32;
    [acc[0] * inv, acc[1] * inv, acc[2] * inv]
}

fn mean2(values: &[[f32; 2]]) -> [f32; 2] {
    let mut acc = [0.0f32; 2];
    for v in values {
        acc[0] += v[0];
        acc[1] += v[1];
    }
    let inv = 1.0 / values.len() as f32;
    [acc[0] * inv, acc[1] * inv]
}

impl MeshDoc {
    /// The deterministic 1-to-4 subdivision that builds
    /// the next multiresolution level (SPEC §4, Step 2).
    /// The split rule is a pure function of this (lower)
    /// level, stated here as this tree's rule of record:
    ///
    /// - Original vertices keep their index and their
    ///   exact lower-level position/UV/mask/weights
    ///   (linear split).
    /// - Edge midpoints are appended next, in
    ///   edge-discovery order: faces are scanned in
    ///   index order, each face's edges in recorded
    ///   order (quad a-b, b-c, c-d, d-a; triangle a-b,
    ///   b-c, c-a); the first encounter of an undirected
    ///   edge assigns its midpoint index. A midpoint's
    ///   position/UV/mask is the component-wise mean of
    ///   its two endpoints; its skin weights are the
    ///   per-bone mean of the endpoints' weights
    ///   (`averaged_weights`).
    /// - Face centres are appended last, in face-index
    ///   order; a centre's attributes are the
    ///   component-wise / per-bone means of the face's
    ///   corners.
    /// - Child faces are emitted in parent face-index
    ///   order. A quad (a,b,c,d) with edge midpoints
    ///   ab,bc,cd,da and centre m becomes the four quads
    ///   (a,ab,m,da), (ab,b,bc,m), (m,bc,c,cd),
    ///   (da,m,cd,d). A triangle (a,b,c) with midpoints
    ///   ab,bc,ca becomes the four triangles (a,ab,ca),
    ///   (ab,b,bc), (ca,bc,c), (ab,bc,ca).
    ///
    /// Every new vertex's UV/mask/weights are defined by
    /// construction from its parents, so the upper level
    /// has zero attribute orphans. Ordering uses a
    /// `BTreeMap` keyed by the undirected edge — index
    /// assignment never depends on hash iteration
    /// (SPEC §3.3).
    pub fn subdivided(&self) -> Result<MeshDoc, MeshRefusal> {
        let n = self.positions.len();
        // Edge midpoints in discovery order.
        let mut edge_mid: std::collections::BTreeMap<(u32, u32), u32> =
            std::collections::BTreeMap::new();
        let mut mid_endpoints: Vec<(u32, u32)> = Vec::new();
        for face in &self.faces {
            for k in 0..face.len() {
                let a = face[k];
                let b = face[(k + 1) % face.len()];
                let key = if a < b { (a, b) } else { (b, a) };
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    edge_mid.entry(key)
                {
                    let idx = (n + mid_endpoints.len()) as u32;
                    slot.insert(idx);
                    mid_endpoints.push((a, b));
                }
            }
        }
        let mid_count = mid_endpoints.len();
        let centre_base = n + mid_count;
        let total = centre_base + self.faces.len();
        if total > MAX_VERTICES {
            return Err(MeshRefusal::new(
                "SubdivisionTooLarge",
                format!(
                    "subdividing {n} vertices would produce {total}, exceeding the bound of {MAX_VERTICES}"
                ),
            ));
        }
        let mut positions: Vec<[f32; 3]> = self.positions.clone();
        let mut uv: Vec<[f32; 2]> = self.uv.clone();
        let mut mask: Vec<f32> = self.mask.clone();
        let mut weights: Vec<Vec<SkinWeight>> = self.weights.clone();
        for &(a, b) in &mid_endpoints {
            let (a, b) = (a as usize, b as usize);
            positions.push(mean3(&[self.positions[a], self.positions[b]]));
            uv.push(mean2(&[self.uv[a], self.uv[b]]));
            mask.push((self.mask[a] + self.mask[b]) * 0.5);
            weights.push(averaged_weights(&[&self.weights[a], &self.weights[b]]));
        }
        for face in &self.faces {
            let corners: Vec<usize> = face.iter().map(|&i| i as usize).collect();
            positions.push(mean3(
                &corners
                    .iter()
                    .map(|&i| self.positions[i])
                    .collect::<Vec<_>>(),
            ));
            uv.push(mean2(
                &corners.iter().map(|&i| self.uv[i]).collect::<Vec<_>>(),
            ));
            let msum: f32 = corners.iter().map(|&i| self.mask[i]).sum();
            mask.push(msum / corners.len() as f32);
            weights.push(averaged_weights(
                &corners
                    .iter()
                    .map(|&i| &self.weights[i])
                    .collect::<Vec<_>>(),
            ));
        }
        let mid = |a: u32, b: u32| -> u32 {
            let key = if a < b { (a, b) } else { (b, a) };
            edge_mid[&key]
        };
        let mut faces: Vec<Vec<u32>> = Vec::with_capacity(self.faces.len() * 4);
        for (fi, face) in self.faces.iter().enumerate() {
            let m = (centre_base + fi) as u32;
            if face.len() == 4 {
                let (a, b, c, d) = (face[0], face[1], face[2], face[3]);
                let (ab, bc, cd, da) = (mid(a, b), mid(b, c), mid(c, d), mid(d, a));
                faces.push(vec![a, ab, m, da]);
                faces.push(vec![ab, b, bc, m]);
                faces.push(vec![m, bc, c, cd]);
                faces.push(vec![da, m, cd, d]);
            } else {
                let (a, b, c) = (face[0], face[1], face[2]);
                let (ab, bc, ca) = (mid(a, b), mid(b, c), mid(c, a));
                faces.push(vec![a, ab, ca]);
                faces.push(vec![ab, b, bc]);
                faces.push(vec![ca, bc, c]);
                faces.push(vec![ab, bc, ca]);
            }
        }
        // Step 3: a seam edge (a, b) maps onto the two
        // half-edges through its midpoint, (a, mid) and
        // (mid, b) — a cut line survives subdivision
        // as a cut line. Stored in the seam normal form
        // (each pair [min, max], list sorted, deduped).
        let mut seams: Vec<[u32; 2]> = Vec::with_capacity(self.seams.len() * 2);
        for seam in &self.seams {
            let (a, b) = (seam[0], seam[1]);
            let m = mid(a, b);
            seams.push([a.min(m), a.max(m)]);
            seams.push([m.min(b), m.max(b)]);
        }
        seams.sort_unstable();
        seams.dedup();
        // Provenance through subdivision: original
        // vertices keep their donor (their weights are
        // carried across unchanged, so the claim stays
        // true); midpoints and centres average two or
        // more parents' weights and have no single
        // donor — they record NO_DONOR. A document with
        // no provenance list keeps none.
        let donors: Vec<u32> = if self.donors.is_empty() {
            Vec::new()
        } else {
            let mut d = self.donors.clone();
            d.resize(total, NO_DONOR);
            d
        };
        let doc = MeshDoc {
            format: self.format.clone(),
            name: self.name.clone(),
            level: self.level + 1,
            positions,
            faces,
            uv,
            uv_atlas: Vec::new(),
            mask,
            weights,
            seams,
            donors,
        };
        doc.validate()?;
        Ok(doc)
    }
}

/// The edge census of a document (Step 3): every
/// undirected edge, in sorted order, with the indices
/// of the faces containing it in ascending face order.
/// Built by scanning faces in index order into a
/// `BTreeMap`, so no hash-map iteration can influence
/// any consumer (SPEC §3.3). Repair, retopo and UV all
/// read topology through this one census.
pub fn edge_faces(doc: &MeshDoc) -> std::collections::BTreeMap<(u32, u32), Vec<u32>> {
    let mut map: std::collections::BTreeMap<(u32, u32), Vec<u32>> =
        std::collections::BTreeMap::new();
    for (fi, face) in doc.faces.iter().enumerate() {
        for k in 0..face.len() {
            let a = face[k];
            let b = face[(k + 1) % face.len()];
            let key = if a < b { (a, b) } else { (b, a) };
            map.entry(key).or_default().push(fi as u32);
        }
    }
    map
}

/// Whether `(a, b)` is an edge of the document,
/// answered from `a`'s adjacent faces (degree-bounded,
/// no whole-document scan): the edge exists iff some
/// face containing `a` also contains `b`.
pub fn is_edge(doc: &MeshDoc, vertex_faces: &[Vec<u32>], a: u32, b: u32) -> bool {
    if (a as usize) >= vertex_faces.len() {
        return false;
    }
    // An edge is a CYCLICALLY ADJACENT pair in some
    // face — sharing a face is not enough (a quad's
    // diagonal shares the face but is not an edge;
    // the first implementation accepted diagonals,
    // caught by the Step 3 seam refusal leg).
    vertex_faces[a as usize].iter().any(|&fi| {
        let face = &doc.faces[fi as usize];
        let n = face.len();
        (0..n).any(|k| {
            face[k] == a && (face[(k + 1) % n] == b || face[(k + n - 1) % n] == b)
        })
    })
}

/// A face's surface area: the sum of its fan
/// triangles' areas, in recorded order.
pub fn face_area(doc: &MeshDoc, face: &[u32]) -> f32 {
    let p0 = doc.positions[face[0] as usize];
    let mut area = 0.0f32;
    for k in 1..face.len() - 1 {
        let pa = doc.positions[face[k] as usize];
        let pb = doc.positions[face[k + 1] as usize];
        let u = [pa[0] - p0[0], pa[1] - p0[1], pa[2] - p0[2]];
        let v = [pb[0] - p0[0], pb[1] - p0[1], pb[2] - p0[2]];
        let c = cross(u, v);
        area += 0.5 * (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    }
    area
}

/// Boundary loops of a document: chains of edges with
/// exactly one adjacent face, walked deterministically
/// (loops are discovered from the lowest unvisited
/// boundary vertex; each loop is walked in the
/// direction its first edge is traversed by its one
/// face, so a fill fan wound against the loop closes
/// the surface consistently). Each loop is returned as
/// its vertex list in walk order (no repeated closing
/// vertex). A boundary vertex whose boundary degree is
/// not 2 makes the chaining ambiguous; such vertices
/// are reported in the second return value and their
/// loops are not walked.
pub fn boundary_loops(doc: &MeshDoc) -> (Vec<Vec<u32>>, Vec<u32>) {
    let edges = edge_faces(doc);
    // Directed boundary half-edges, in the direction
    // the single adjacent face traverses them.
    let mut next: std::collections::BTreeMap<u32, u32> = std::collections::BTreeMap::new();
    let mut boundary_vertices: Vec<u32> = Vec::new();
    let mut degree: std::collections::BTreeMap<u32, usize> = std::collections::BTreeMap::new();
    for (&(a, b), faces) in &edges {
        if faces.len() == 1 {
            let face = &doc.faces[faces[0] as usize];
            let (from, to) = if face
                .windows(2)
                .any(|w| w[0] == a && w[1] == b)
                || (face[face.len() - 1] == a && face[0] == b)
            {
                (a, b)
            } else {
                (b, a)
            };
            *degree.entry(from).or_insert(0) += 1;
            *degree.entry(to).or_insert(0) += 1;
            next.insert(from, to);
            boundary_vertices.push(from);
            boundary_vertices.push(to);
        }
    }
    boundary_vertices.sort_unstable();
    boundary_vertices.dedup();
    let is_ambiguous =
        |v: u32| degree.get(&v).copied().unwrap_or(0) != 2;
    let ambiguous: Vec<u32> = boundary_vertices
        .iter()
        .copied()
        .filter(|&v| is_ambiguous(v))
        .collect();
    let mut visited: Vec<bool> = vec![false; doc.positions.len()];
    let mut loops: Vec<Vec<u32>> = Vec::new();
    for &start in &boundary_vertices {
        if visited[start as usize] || is_ambiguous(start) {
            continue;
        }
        // Walk the directed boundary half-edges. Only
        // a walk that returns to its start is a loop;
        // a walk that runs into a visited or ambiguous
        // vertex is not closed and is not returned.
        let mut loop_vertices = vec![start];
        visited[start as usize] = true;
        let mut cur = start;
        let mut closed = false;
        loop {
            let Some(&nx) = next.get(&cur) else { break };
            if nx == start {
                closed = true;
                break;
            }
            if visited[nx as usize] || is_ambiguous(nx) {
                break;
            }
            visited[nx as usize] = true;
            loop_vertices.push(nx);
            cur = nx;
        }
        if closed && loop_vertices.len() >= 3 {
            loops.push(loop_vertices);
        }
    }
    (loops, ambiguous)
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
