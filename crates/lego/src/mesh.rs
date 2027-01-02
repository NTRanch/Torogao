//! The mesh type and its audits.
//!
//! A [`Mesh`] is a triangle soup with one UV per corner: positions are
//! shared per vertex, triangles index them, and `corner_uvs` carries
//! exactly three UVs per triangle in loop order (the order the source
//! format listed the face's corners). Nothing here knows about any
//! file format; [`crate::obj`] produces meshes, [`crate::brick`]
//! authors them.

use std::collections::HashMap;
use std::fmt;

/// A triangle soup with per-corner UVs.
///
/// Invariants (enforced by [`Mesh::validate`]): at least one vertex
/// and one triangle, every coordinate finite, every triangle index in
/// range, `corner_uvs.len() == 3 * triangles.len()`.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    /// Vertex positions, in the source mesh's own units and frame.
    pub positions: Vec<[f64; 3]>,
    /// Triangles as index triples into `positions`.
    pub triangles: Vec<[u32; 3]>,
    /// One UV per triangle corner, in triangle order.
    pub corner_uvs: Vec<[f64; 2]>,
}

/// Facts established by [`Mesh::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshReport {
    /// Triangles whose area is zero (or below `1e-14` squared length).
    /// They take no part in containment tests but their corners remain
    /// valid colour-sample points.
    pub degenerate_triangles: usize,
}

/// Result of the closedness audit ([`Mesh::audit_closed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClosedAudit {
    /// Vertices after welding exactly coincident positions.
    pub welded_vertices: usize,
    /// Edges (on the welded mesh) whose incident-triangle count is
    /// not exactly two. Zero means the welded mesh is a closed
    /// 2-manifold (by edge count).
    pub open_edges: usize,
}

/// A mesh contract violation, named.
#[derive(Debug, Clone, PartialEq)]
pub enum MeshError {
    /// The mesh has no vertices.
    Empty,
    /// The mesh has no triangles.
    NoFaces,
    /// A vertex coordinate is NaN or infinite.
    NonFiniteVertex {
        /// Index of the offending vertex.
        index: usize,
    },
    /// A UV coordinate is NaN or infinite.
    NonFiniteUv {
        /// Corner ordinal of the offending UV.
        corner: usize,
    },
    /// A triangle indexes a vertex that does not exist.
    IndexOutOfRange {
        /// Index of the offending triangle.
        triangle: usize,
    },
    /// `corner_uvs` does not hold exactly three UVs per triangle.
    CornerUvCountMismatch {
        /// UVs actually present.
        uvs: usize,
        /// Triangles present.
        triangles: usize,
    },
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MeshError::Empty => write!(f, "mesh has no vertices"),
            MeshError::NoFaces => write!(f, "mesh has no triangles"),
            MeshError::NonFiniteVertex { index } => {
                write!(f, "vertex {index} has a non-finite coordinate")
            }
            MeshError::NonFiniteUv { corner } => {
                write!(f, "corner {corner} has a non-finite UV")
            }
            MeshError::IndexOutOfRange { triangle } => {
                write!(f, "triangle {triangle} indexes a missing vertex")
            }
            MeshError::CornerUvCountMismatch { uvs, triangles } => {
                write!(
                    f,
                    "{uvs} corner UVs for {triangles} triangles (need exactly 3 per triangle)"
                )
            }
        }
    }
}

impl std::error::Error for MeshError {}

impl Mesh {
    /// Check the mesh invariants and measure its degenerate triangles.
    ///
    /// # Errors
    /// Returns the named [`MeshError`] for the first violation found.
    pub fn validate(&self) -> Result<MeshReport, MeshError> {
        if self.positions.is_empty() {
            return Err(MeshError::Empty);
        }
        if self.triangles.is_empty() {
            return Err(MeshError::NoFaces);
        }
        if self.corner_uvs.len() != 3 * self.triangles.len() {
            return Err(MeshError::CornerUvCountMismatch {
                uvs: self.corner_uvs.len(),
                triangles: self.triangles.len(),
            });
        }
        for (index, p) in self.positions.iter().enumerate() {
            if !p.iter().all(|c| c.is_finite()) {
                return Err(MeshError::NonFiniteVertex { index });
            }
        }
        for (corner, uv) in self.corner_uvs.iter().enumerate() {
            if !uv.iter().all(|c| c.is_finite()) {
                return Err(MeshError::NonFiniteUv { corner });
            }
        }
        let n = self.positions.len() as u32;
        let mut degenerate = 0;
        for (index, t) in self.triangles.iter().enumerate() {
            if t.iter().any(|&i| i >= n) {
                return Err(MeshError::IndexOutOfRange { triangle: index });
            }
            if triangle_area2(self, t) <= 1e-14 {
                degenerate += 1;
            }
        }
        Ok(MeshReport {
            degenerate_triangles: degenerate,
        })
    }

    /// Axis-aligned bounds: `(min, max)` over all vertex positions.
    /// Call only on a validated mesh.
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for p in &self.positions {
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        (min, max)
    }

    /// Audit closedness: weld exactly coincident vertex positions,
    /// then count edges whose incident-triangle count is not two.
    ///
    /// The weld is by exact `f64` bit pattern, so two vertices merge
    /// only if their parsed coordinates are bit-identical — the weld
    /// never moves geometry, it only recognises the duplicates a
    /// polygon-soup export writes. The count itself is independent of
    /// iteration order.
    pub fn audit_closed(&self) -> ClosedAudit {
        let mut weld: HashMap<[u64; 3], u32> = HashMap::with_capacity(self.positions.len());
        let mut remap: Vec<u32> = Vec::with_capacity(self.positions.len());
        for p in &self.positions {
            let key = [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
            let next = weld.len() as u32;
            remap.push(*weld.entry(key).or_insert(next));
        }
        let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
        for t in &self.triangles {
            let w = [
                remap[t[0] as usize],
                remap[t[1] as usize],
                remap[t[2] as usize],
            ];
            for (a, b) in [(w[0], w[1]), (w[1], w[2]), (w[2], w[0])] {
                let key = if a < b { (a, b) } else { (b, a) };
                *edges.entry(key).or_insert(0) += 1;
            }
        }
        let open_edges = edges.values().filter(|&&count| count != 2).count();
        ClosedAudit {
            welded_vertices: weld.len(),
            open_edges,
        }
    }
}

/// The squared cross-product magnitude of triangle `t` — that is,
/// `(2 · area)²`. Callers compare it against a squared threshold to
/// recognise degenerate (zero-area) triangles.
pub(crate) fn triangle_area2(mesh: &Mesh, t: &[u32; 3]) -> f64 {
    let a = mesh.positions[t[0] as usize];
    let b = mesh.positions[t[1] as usize];
    let c = mesh.positions[t[2] as usize];
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let cross = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]
}
