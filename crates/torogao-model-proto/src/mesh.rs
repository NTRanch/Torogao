//! A minimal immutable triangle mesh plus the structural
//! invariant check used as the transaction commit gate.
//!
//! Meshes are values: every editing operation produces a new
//! `Mesh` and leaves its input untouched, so a `Document` can
//! hold parts behind `Arc` and snapshot itself in O(1).

use std::collections::{BTreeMap, BTreeSet};

/// One triangle. `tags` carries semantic labels propagated by
/// the operations that produced the face (for example `wall`
/// for the side faces an extrusion raises), so later selectors
/// can address faces by the role they were created with.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub verts: [u32; 3],
    pub tags: BTreeSet<String>,
}

impl Face {
    pub fn new(verts: [u32; 3]) -> Self {
        Face {
            verts,
            tags: BTreeSet::new(),
        }
    }

    pub fn with_tag(mut self, tag: &str) -> Self {
        self.tags.insert(tag.to_string());
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub verts: Vec<[f64; 3]>,
    pub faces: Vec<Face>,
}

type Vec3 = [f64; 3];

/// Undirected edge key: the two vertex indices, ordered.
pub type EdgeKey = (u32, u32);

/// The half-edges incident to one undirected edge:
/// `(face, from, to)` in each face's winding order.
pub type EdgeMap = BTreeMap<EdgeKey, Vec<(usize, u32, u32)>>;

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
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

impl Mesh {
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
        Mesh {
            verts: self
                .verts
                .iter()
                .map(|v| [v[0] + delta[0], v[1] + delta[1], v[2] + delta[2]])
                .collect(),
            faces: self.faces.clone(),
        }
    }

    pub fn scaled(&self, factor: Vec3) -> Mesh {
        Mesh {
            verts: self
                .verts
                .iter()
                .map(|v| [v[0] * factor[0], v[1] * factor[1], v[2] * factor[2]])
                .collect(),
            faces: self.faces.clone(),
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
