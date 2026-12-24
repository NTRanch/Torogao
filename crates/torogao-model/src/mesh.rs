//! A minimal immutable triangle mesh plus the structural
//! invariant check used as the transaction commit gate.
//!
//! Meshes are values: every editing operation produces a new
//! `Mesh` and leaves its input untouched, so a `Document` can
//! hold parts behind `Arc` and snapshot itself in O(1).
//!
//! Grown from the `torogao-model-proto` mechanisms crate: faces
//! gained a material index and meshes a material table (see
//! [`crate::material`]); the type gained the measurement
//! helpers (`bbox`, `surface_area`, `vertex_normal`, `welded`)
//! the full operation set builds on. The invariant gate itself
//! is unchanged — it is the commit predicate of record.

use std::collections::{BTreeMap, BTreeSet};

use crate::material::Material;

/// One triangle. `tags` carries semantic labels propagated by
/// the operations that produced the face (for example `wall`
/// for the side faces an extrusion raises), so later selectors
/// can address faces by the role they were created with.
/// `mat` indexes the owning mesh's material table.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub verts: [u32; 3],
    pub tags: BTreeSet<String>,
    pub mat: Option<u32>,
}

impl Face {
    pub fn new(verts: [u32; 3]) -> Self {
        Face {
            verts,
            tags: BTreeSet::new(),
            mat: None,
        }
    }

    pub fn with_tag(mut self, tag: &str) -> Self {
        self.tags.insert(tag.to_string());
        self
    }

    pub fn with_mat(mut self, mat: u32) -> Self {
        self.mat = Some(mat);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub verts: Vec<[f64; 3]>,
    pub faces: Vec<Face>,
    /// The material table faces index into via `Face::mat`.
    pub materials: Vec<Material>,
    /// Per-vertex UVs (glTF TEXCOORD_0), parallel to `verts`
    /// when present. `None` is a mesh with no UV set at all —
    /// never an empty or short vector (the invariant gate
    /// refuses a present-but-mismatched set by name).
    pub uvs: Option<Vec<[f32; 2]>>,
    /// The second UV set (glTF TEXCOORD_1), parallel to
    /// `verts` when present, with the same discipline as
    /// `uvs`. Material texture slots with `tex_coord == 1`
    /// are lawful exactly when this set is present.
    pub uvs1: Option<Vec<[f32; 2]>>,
    /// Morph targets (glTF morph targets), in target order.
    /// Each target's position deltas parallel `verts`. Only
    /// POSITION deltas are carried in v1 — normal/tangent
    /// deltas are out of scope (see the spec text).
    pub targets: Vec<MorphTarget>,
    /// Default morph weights (glTF `mesh.weights`), parallel
    /// to `targets`. An empty vector means every weight is
    /// zero; a non-empty vector must have exactly
    /// `targets.len()` entries (the invariant gate refuses
    /// a mismatch by name).
    pub weights: Vec<f32>,
    /// Skin binding: an index into the DOCUMENT skeleton
    /// table (see [`crate::skin`]). `None` is an unskinned
    /// mesh. The index is only meaningful where the document
    /// is visible; the document-level check lives in
    /// [`crate::skin::check_skin_binding`].
    pub skin: Option<u32>,
    /// Per-vertex joint indices (glTF JOINTS_0), parallel to
    /// `verts` when present. Present exactly when
    /// `skin_weights` is present.
    pub joints: Option<Vec<[u16; 4]>>,
    /// Per-vertex skin weights (glTF WEIGHTS_0), parallel to
    /// `verts` when present. Each row sums to 1 (within 1e-3)
    /// or is all zero — an unbound vertex is lawful glTF.
    pub skin_weights: Option<Vec<[f32; 4]>>,
}

/// One morph target: dense per-vertex position deltas,
/// parallel to the owning mesh's `verts`.
#[derive(Clone, Debug, PartialEq)]
pub struct MorphTarget {
    pub name: String,
    pub pos_deltas: Vec<[f32; 3]>,
}

type Vec3 = [f64; 3];

/// Weld key for a UV-carrying mesh: position bits plus the
/// UV bits when a UV set is present.
pub(crate) type UvWeldKey = ([u64; 3], Option<(u32, u32)>);

/// Undirected edge key: the two vertex indices, ordered.
pub type EdgeKey = (u32, u32);

/// The half-edges incident to one undirected edge:
/// `(face, from, to)` in each face's winding order.
pub type EdgeMap = BTreeMap<EdgeKey, Vec<(usize, u32, u32)>>;

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

fn normalize(a: Vec3) -> Vec3 {
    let l = norm(a);
    if l < 1e-300 {
        [0.0, 0.0, 0.0]
    } else {
        [a[0] / l, a[1] / l, a[2] / l]
    }
}

impl Mesh {
    pub fn empty() -> Mesh {
        Mesh {
            verts: Vec::new(),
            faces: Vec::new(),
            materials: Vec::new(),
            uvs: None,
            uvs1: None,
            targets: Vec::new(),
            weights: Vec::new(),
            skin: None,
            joints: None,
            skin_weights: None,
        }
    }

    /// An axis-aligned box centred at `center`, outward winding,
    /// 8 vertices and 12 triangles. Face order is fixed:
    /// bottom, top, front, back, left, right (two triangles
    /// each) — tests rely on the geometry, not this order.
    pub fn box_at(size: [f64; 3], center: Vec3) -> Mesh {
        let hx = size[0] / 2.0;
        let hy = size[1] / 2.0;
        let hz = size[2] / 2.0;
        let (cx, cy, cz) = (center[0], center[1], center[2]);
        let verts = vec![
            [cx - hx, cy - hy, cz - hz],
            [cx + hx, cy - hy, cz - hz],
            [cx + hx, cy + hy, cz - hz],
            [cx - hx, cy + hy, cz - hz],
            [cx - hx, cy - hy, cz + hz],
            [cx + hx, cy - hy, cz + hz],
            [cx + hx, cy + hy, cz + hz],
            [cx - hx, cy + hy, cz + hz],
        ];
        let tris: [[u32; 3]; 12] = [
            [0, 2, 1],
            [0, 3, 2], // bottom (-z)
            [4, 5, 6],
            [4, 6, 7], // top (+z)
            [0, 1, 5],
            [0, 5, 4], // front (-y)
            [2, 3, 7],
            [2, 7, 6], // back (+y)
            [0, 4, 7],
            [0, 7, 3], // left (-x)
            [1, 2, 6],
            [1, 6, 5], // right (+x)
        ];
        Mesh {
            verts,
            faces: tris.iter().map(|t| Face::new(*t)).collect(),
            materials: Vec::new(),
            uvs: None,
            uvs1: None,
            targets: Vec::new(),
            weights: Vec::new(),
            skin: None,
            joints: None,
            skin_weights: None,
        }
    }

    /// Unnormalised face normal (cross product of two edges);
    /// its length is twice the face area.
    pub fn face_normal(&self, face: usize) -> Vec3 {
        let f = &self.faces[face];
        let a = self.verts[f.verts[0] as usize];
        let b = self.verts[f.verts[1] as usize];
        let c = self.verts[f.verts[2] as usize];
        cross(sub(b, a), sub(c, a))
    }

    pub fn face_centroid(&self, face: usize) -> Vec3 {
        let f = &self.faces[face];
        let mut out = [0.0; 3];
        for v in f.verts {
            let p = self.verts[v as usize];
            out[0] += p[0] / 3.0;
            out[1] += p[1] / 3.0;
            out[2] += p[2] / 3.0;
        }
        out
    }

    /// Angle-weighted vertex normal: adjacent face normals,
    /// each weighted by the face's corner angle at the vertex.
    pub fn vertex_normal(&self, v: usize) -> Vec3 {
        let p = self.verts[v];
        let mut acc = [0.0; 3];
        for (fi, f) in self.faces.iter().enumerate() {
            let Some(pos) = f.verts.iter().position(|&x| x as usize == v) else {
                continue;
            };
            let others: Vec<Vec3> = f
                .verts
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != pos)
                .map(|(_, &x)| self.verts[x as usize])
                .collect();
            let e1 = normalize(sub(others[0], p));
            let e2 = normalize(sub(others[1], p));
            let angle = dot(e1, e2).clamp(-1.0, 1.0).acos();
            let n = normalize(self.face_normal(fi));
            acc = add(acc, [n[0] * angle, n[1] * angle, n[2] * angle]);
        }
        normalize(acc)
    }

    /// Axis-aligned bounding box `(min, max)`; an empty mesh
    /// reports the degenerate origin box.
    pub fn bbox(&self) -> (Vec3, Vec3) {
        if self.verts.is_empty() {
            return ([0.0; 3], [0.0; 3]);
        }
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for v in &self.verts {
            for i in 0..3 {
                if v[i] < min[i] {
                    min[i] = v[i];
                }
                if v[i] > max[i] {
                    max[i] = v[i];
                }
            }
        }
        (min, max)
    }

    /// Total surface area.
    pub fn surface_area(&self) -> f64 {
        let mut area = 0.0;
        for fi in 0..self.faces.len() {
            area += 0.5 * norm(self.face_normal(fi));
        }
        area
    }

    /// A welded copy: vertices with identical bit patterns are
    /// merged (first occurrence wins) and faces that collapse
    /// below three distinct vertices are dropped. Tags,
    /// material indices, and the material table carry over.
    /// When the mesh carries UVs the weld key is
    /// (position, uv), so a UV seam at a shared position
    /// survives as split vertices; without UVs the key is the
    /// position alone, exactly as before. The second UV set
    /// joins the key the same way when present, and a skinned
    /// mesh's key additionally carries the vertex's joint /
    /// weight row, so two corners that differ only in skin
    /// influence stay split — skin data is never silently
    /// merged away. Carried rows are first-occurrence, like
    /// the morph deltas.
    pub fn welded(&self) -> Mesh {
        // (position bits, uv0 bits, uv1 bits, skin row bits).
        type WeldKey = (
            [u64; 3],
            Option<(u32, u32)>,
            Option<(u32, u32)>,
            Option<([u16; 4], [u32; 4])>,
        );
        let mut index: BTreeMap<WeldKey, u32> = BTreeMap::new();
        let mut verts: Vec<Vec3> = Vec::new();
        let mut uvs: Option<Vec<[f32; 2]>> = self.uvs.as_ref().map(|_| Vec::new());
        let mut uvs1: Option<Vec<[f32; 2]>> = self.uvs1.as_ref().map(|_| Vec::new());
        let mut joints: Option<Vec<[u16; 4]>> = self.joints.as_ref().map(|_| Vec::new());
        let mut skin_weights: Option<Vec<[f32; 4]>> =
            self.skin_weights.as_ref().map(|_| Vec::new());
        // Morph deltas weld first-occurrence-wins, like the
        // position itself: a welded vertex keeps the deltas
        // of the first vertex that produced it.
        let mut targets: Vec<MorphTarget> = self
            .targets
            .iter()
            .map(|t| MorphTarget {
                name: t.name.clone(),
                pos_deltas: Vec::new(),
            })
            .collect();
        let mut remap: Vec<u32> = Vec::with_capacity(self.verts.len());
        for (vi, v) in self.verts.iter().enumerate() {
            let uv = self.uvs.as_ref().map(|u| u[vi]);
            let uv1 = self.uvs1.as_ref().map(|u| u[vi]);
            let skin_row = match (&self.joints, &self.skin_weights) {
                (Some(j), Some(w)) => {
                    let wrow = w[vi];
                    Some((
                        j[vi],
                        [
                            wrow[0].to_bits(),
                            wrow[1].to_bits(),
                            wrow[2].to_bits(),
                            wrow[3].to_bits(),
                        ],
                    ))
                }
                _ => None,
            };
            let key = (
                [v[0].to_bits(), v[1].to_bits(), v[2].to_bits()],
                uv.map(|t| (t[0].to_bits(), t[1].to_bits())),
                uv1.map(|t| (t[0].to_bits(), t[1].to_bits())),
                skin_row,
            );
            let id = *index.entry(key).or_insert_with(|| {
                let id = verts.len() as u32;
                verts.push(*v);
                if let (Some(out), Some(t)) = (&mut uvs, uv) {
                    out.push(t);
                }
                if let (Some(out), Some(t)) = (&mut uvs1, uv1) {
                    out.push(t);
                }
                if let (Some(out), Some(src)) = (&mut joints, &self.joints) {
                    out.push(src[vi]);
                }
                if let (Some(out), Some(src)) = (&mut skin_weights, &self.skin_weights) {
                    out.push(src[vi]);
                }
                for (ti, t) in self.targets.iter().enumerate() {
                    targets[ti].pos_deltas.push(t.pos_deltas[vi]);
                }
                id
            });
            remap.push(id);
        }
        let mut faces = Vec::with_capacity(self.faces.len());
        for f in &self.faces {
            let nv = [
                remap[f.verts[0] as usize],
                remap[f.verts[1] as usize],
                remap[f.verts[2] as usize],
            ];
            if nv[0] == nv[1] || nv[1] == nv[2] || nv[0] == nv[2] {
                continue;
            }
            faces.push(Face {
                verts: nv,
                tags: f.tags.clone(),
                mat: f.mat,
            });
        }
        Mesh {
            verts,
            faces,
            materials: self.materials.clone(),
            uvs,
            uvs1,
            targets,
            weights: self.weights.clone(),
            skin: self.skin,
            joints,
            skin_weights,
        }
    }

    /// Every undirected edge, mapped to its incident
    /// `(face, from, to)` half-edges in winding order.
    pub fn edge_map(&self) -> EdgeMap {
        let mut map: EdgeMap = BTreeMap::new();
        for (fi, f) in self.faces.iter().enumerate() {
            for i in 0..3 {
                let a = f.verts[i];
                let b = f.verts[(i + 1) % 3];
                let key = if a < b { (a, b) } else { (b, a) };
                map.entry(key).or_default().push((fi, a, b));
            }
        }
        map
    }

    /// Signed volume under the divergence theorem; positive for
    /// a closed, outward-wound mesh.
    pub fn signed_volume(&self) -> f64 {
        let mut vol = 0.0;
        for f in &self.faces {
            let a = self.verts[f.verts[0] as usize];
            let b = self.verts[f.verts[1] as usize];
            let c = self.verts[f.verts[2] as usize];
            vol += dot(a, cross(b, c)) / 6.0;
        }
        vol
    }

    pub fn translated(&self, delta: Vec3) -> Mesh {
        // Translation moves positions only: morph deltas are
        // directions and carry unchanged. Skin data is
        // bind-space independent and carries unchanged.
        Mesh {
            verts: self
                .verts
                .iter()
                .map(|v| [v[0] + delta[0], v[1] + delta[1], v[2] + delta[2]])
                .collect(),
            faces: self.faces.clone(),
            materials: self.materials.clone(),
            uvs: self.uvs.clone(),
            uvs1: self.uvs1.clone(),
            targets: self.targets.clone(),
            weights: self.weights.clone(),
            skin: self.skin,
            joints: self.joints.clone(),
            skin_weights: self.skin_weights.clone(),
        }
    }

    pub fn scaled(&self, factor: Vec3) -> Mesh {
        // Morph deltas are vectors: they scale per axis with
        // the positions.
        Mesh {
            verts: self
                .verts
                .iter()
                .map(|v| [v[0] * factor[0], v[1] * factor[1], v[2] * factor[2]])
                .collect(),
            faces: self.faces.clone(),
            materials: self.materials.clone(),
            uvs: self.uvs.clone(),
            uvs1: self.uvs1.clone(),
            targets: self
                .targets
                .iter()
                .map(|t| MorphTarget {
                    name: t.name.clone(),
                    pos_deltas: t
                        .pos_deltas
                        .iter()
                        .map(|d| {
                            [
                                d[0] * factor[0] as f32,
                                d[1] * factor[1] as f32,
                                d[2] * factor[2] as f32,
                            ]
                        })
                        .collect(),
                })
                .collect(),
            weights: self.weights.clone(),
            skin: self.skin,
            joints: self.joints.clone(),
            skin_weights: self.skin_weights.clone(),
        }
    }
}

/// The result of running the invariant gate over a mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct InvariantReport {
    pub failures: Vec<String>,
}

impl InvariantReport {
    pub fn ok(&self) -> bool {
        self.failures.is_empty()
    }
}

/// Structural invariants, all decidable from the mesh itself:
/// non-empty, finite coordinates, in-range indices, no
/// degenerate faces, every edge shared by exactly two faces
/// with opposite winding (closed and consistently wound), and
/// positive signed volume. This is the commit predicate for
/// strict transactions.
pub fn check_invariants(mesh: &Mesh) -> InvariantReport {
    let mut failures: Vec<String> = Vec::new();
    if mesh.faces.is_empty() {
        failures.push("mesh has no faces".to_string());
        return InvariantReport { failures };
    }
    for (i, v) in mesh.verts.iter().enumerate() {
        if !v.iter().all(|c| c.is_finite()) {
            failures.push(format!("vertex {i} has a non-finite coordinate"));
        }
    }
    if let Some(uvs) = &mesh.uvs {
        if uvs.len() != mesh.verts.len() {
            failures.push(format!(
                "uv set has {} entries for {} vertices (uvs must parallel verts)",
                uvs.len(),
                mesh.verts.len()
            ));
        }
        for (i, t) in uvs.iter().enumerate() {
            if !t.iter().all(|c| c.is_finite()) {
                failures.push(format!("uv {i} has a non-finite coordinate"));
            }
        }
    }
    if let Some(uvs1) = &mesh.uvs1 {
        if uvs1.len() != mesh.verts.len() {
            failures.push(format!(
                "uv set 1 has {} entries for {} vertices (uvs1 must parallel verts)",
                uvs1.len(),
                mesh.verts.len()
            ));
        }
        for (i, t) in uvs1.iter().enumerate() {
            if !t.iter().all(|c| c.is_finite()) {
                failures.push(format!("uv1 {i} has a non-finite coordinate"));
            }
        }
    }
    // Skin arrays: joints and weights are present together
    // or not at all, parallel to verts; every weight is
    // finite and non-negative, and each row sums to 1
    /// (within 1e-3) or is all zero (an unbound vertex).
    match (&mesh.joints, &mesh.skin_weights) {
        (Some(_), None) => failures.push(
            "skin joints are present without skin weights (the two arrays are carried together)"
                .to_string(),
        ),
        (None, Some(_)) => failures.push(
            "skin weights are present without skin joints (the two arrays are carried together)"
                .to_string(),
        ),
        (Some(joints), Some(skin_weights)) => {
            if joints.len() != mesh.verts.len() {
                failures.push(format!(
                    "skin joints has {} entries for {} vertices (joints must parallel verts)",
                    joints.len(),
                    mesh.verts.len()
                ));
            }
            if skin_weights.len() != mesh.verts.len() {
                failures.push(format!(
                    "skin weights has {} entries for {} vertices (weights must parallel verts)",
                    skin_weights.len(),
                    mesh.verts.len()
                ));
            }
            for (i, row) in skin_weights.iter().enumerate() {
                if !row.iter().all(|c| c.is_finite()) {
                    failures.push(format!("skin weight row {i} has a non-finite weight"));
                    continue;
                }
                if row.iter().any(|c| *c < 0.0) {
                    failures.push(format!(
                        "skin weight row {i} has a negative weight (skin weights are never negative)"
                    ));
                    continue;
                }
                let sum: f32 = row.iter().sum();
                if sum != 0.0 && (sum - 1.0).abs() > 1e-3 {
                    failures.push(format!(
                        "skin weight row {i} sums to {sum}, not 1 (rows must be normalised, or all zero for an unbound vertex)"
                    ));
                }
            }
        }
        (None, None) => {}
    }
    if !mesh.weights.is_empty() && mesh.weights.len() != mesh.targets.len() {
        failures.push(format!(
            "morph weights has {} entries for {} targets (weights must parallel targets, or be empty for all-zero)",
            mesh.weights.len(),
            mesh.targets.len()
        ));
    }
    for (i, w) in mesh.weights.iter().enumerate() {
        if !w.is_finite() {
            failures.push(format!("morph weight {i} is not finite"));
        }
    }
    {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for t in &mesh.targets {
            if !seen.insert(t.name.as_str()) {
                failures.push(format!("duplicate morph target name '{}'", t.name));
            }
            if t.pos_deltas.len() != mesh.verts.len() {
                failures.push(format!(
                    "morph target '{}' has {} position deltas for {} vertices (deltas must parallel verts)",
                    t.name,
                    t.pos_deltas.len(),
                    mesh.verts.len()
                ));
            }
            for (i, d) in t.pos_deltas.iter().enumerate() {
                if !d.iter().all(|c| c.is_finite()) {
                    failures.push(format!(
                        "morph target '{}' delta {i} has a non-finite coordinate",
                        t.name
                    ));
                }
            }
        }
    }
    let nverts = mesh.verts.len() as u32;
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.verts.iter().any(|&v| v >= nverts) {
            failures.push(format!("face {fi} references a vertex out of range"));
            continue;
        }
        if norm(mesh.face_normal(fi)) < 1e-24 {
            failures.push(format!("face {fi} is degenerate (zero area)"));
        }
    }
    for ((a, b), half) in mesh.edge_map() {
        if half.len() != 2 {
            failures.push(format!(
                "edge ({a},{b}) is shared by {} faces, not 2 (open or non-manifold)",
                half.len()
            ));
        } else if half[0].1 == half[1].1 {
            failures.push(format!(
                "edge ({a},{b}) is wound the same way by both faces (inconsistent winding)"
            ));
        }
    }
    if mesh.signed_volume() <= 0.0 {
        failures.push("signed volume is not positive".to_string());
    }
    InvariantReport { failures }
}
