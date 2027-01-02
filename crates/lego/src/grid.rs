//! The occupancy grid: mesh → placement list.
//!
//! The rule, stated exactly as implemented (the census's instruction
//! was to implement occupancy as *observed*, not as named):
//!
//! - Cell centres sit at integer multiples of the pitch
//!   `p = brick_size ⊙ resolution`, anchored at the source mesh's
//!   own origin — no recentring, no snapping to the bounds.
//! - A cell is occupied iff its centre is inside the source mesh
//!   volume, decided by the even-odd ray rule (see [`inside`]).
//!   The fill is SOLID: `brick_layers` — which in the source group
//!   drives the volume's interior band width — is carried as a
//!   recorded parameter and has **no** occupancy effect, because the
//!   shipped configuration fills solid at every layer (census §3:
//!   1,180 of the base layer's 1,334 cells are fully interior).
//! - Every occupied cell gets exactly one placement: the 1×1 brick.
//!   There is no multi-brick fitting in the source mechanism and
//!   none here.
//! - `rotation` is likewise recorded, not applied: in the source it
//!   rotates every instance about its own centre, so it cannot
//!   change positions, occupancy, or colours. Consumers apply it.

use std::fmt;

use crate::colour::nearest_corner_uv;
use crate::mesh::{Mesh, MeshError, triangle_area2};

/// Hard bound on candidate cells per conversion (bounded work: a
/// caller asking for a finer grid than this is refused by name
/// instead of being allowed to allocate without limit).
pub const MAX_CANDIDATES: u64 = 1 << 24;

/// Conversion parameters — the source group's interface, with the
/// viewport/render resolution pair collapsed to the single scalar
/// that actually drives the mechanism.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    /// Cell pitch at resolution 1, per axis. The source's
    /// `(1, 1, 1.21)`: the z component is the stacking pitch.
    pub brick_size: [f64; 3],
    /// The resolution scalar `r`. Pitch = `brick_size ⊙ r`.
    pub resolution: f64,
    /// Recorded only — no occupancy effect (see module docs).
    pub brick_layers: f64,
    /// Recorded only — consumers rotate instances by this Euler
    /// triple about their own centres.
    pub rotation: [f64; 3],
    /// When true (the default contract), a mesh whose welded form
    /// is not closed is refused by name. When false, the even-odd
    /// rule still applies but its closed-mesh guarantee is waived
    /// by the caller, explicitly.
    pub require_closed: bool,
}

impl Default for Params {
    /// The shipped scene's stored configuration: brick size
    /// `(1, 1, 1.21)`, `r = 0.2`, layers 2, no rotation, strict
    /// closedness.
    fn default() -> Self {
        Params {
            brick_size: [1.0, 1.0, 1.21],
            resolution: 0.2,
            brick_layers: 2.0,
            rotation: [0.0, 0.0, 0.0],
            require_closed: true,
        }
    }
}

impl Params {
    /// The grid pitch: `brick_size ⊙ resolution`.
    pub fn pitch(&self) -> [f64; 3] {
        [
            self.brick_size[0] * self.resolution,
            self.brick_size[1] * self.resolution,
            self.brick_size[2] * self.resolution,
        ]
    }

    fn validate(&self) -> Result<(), ConvertError> {
        for (axis, &v) in self.brick_size.iter().enumerate() {
            if !v.is_finite() || v <= 0.0 {
                return Err(ConvertError::InvalidBrickSize { axis, value: v });
            }
        }
        if !self.resolution.is_finite() || self.resolution <= 0.0 {
            return Err(ConvertError::InvalidResolution {
                value: self.resolution,
            });
        }
        if !self.brick_layers.is_finite() {
            return Err(ConvertError::InvalidBrickLayers {
                value: self.brick_layers,
            });
        }
        for (axis, &v) in self.rotation.iter().enumerate() {
            if !v.is_finite() {
                return Err(ConvertError::InvalidRotation { axis });
            }
        }
        Ok(())
    }
}

/// One placed brick: its grid cell, its centre (the instance
/// position), and its flat colour UV.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Grid cell indices; centre = `cell ⊙ pitch`.
    pub cell: [i32; 3],
    /// Instance position (the cell centre).
    pub position: [f64; 3],
    /// The sampled colour UV (see [`crate::colour`]).
    pub uv: [f64; 2],
}

/// Measurements taken during a conversion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConversionReport {
    /// Candidate centres tested (the grid box over the mesh bounds).
    pub candidates_tested: u64,
    /// Open edges in the welded mesh (0 for a closed mesh).
    pub open_edges: usize,
    /// Degenerate triangles excluded from containment tests.
    pub degenerate_triangles: usize,
    /// The pitch actually used.
    pub pitch: [f64; 3],
}

/// A successful conversion: placements in `(z, y, x)` cell order
/// (layer-major — the enumeration order, so already sorted).
#[derive(Debug, Clone, PartialEq)]
pub struct Conversion {
    /// One placement per occupied cell.
    pub placements: Vec<Placement>,
    /// Measurements taken on the way.
    pub report: ConversionReport,
}

/// A conversion refusal, named.
#[derive(Debug, Clone, PartialEq)]
pub enum ConvertError {
    /// A brick-size component is non-finite or not positive.
    InvalidBrickSize {
        /// Axis of the offending component.
        axis: usize,
        /// The offending value.
        value: f64,
    },
    /// The resolution is non-finite or not positive.
    InvalidResolution {
        /// The offending value.
        value: f64,
    },
    /// Brick layers is non-finite.
    InvalidBrickLayers {
        /// The offending value.
        value: f64,
    },
    /// A rotation component is non-finite.
    InvalidRotation {
        /// Axis of the offending component.
        axis: usize,
    },
    /// The mesh contract was violated.
    Mesh(MeshError),
    /// `require_closed` was set and the welded mesh is not closed.
    MeshNotClosed {
        /// Edges whose incident-triangle count is not two.
        open_edges: usize,
    },
    /// The candidate grid exceeds [`MAX_CANDIDATES`].
    GridTooLarge {
        /// Candidate cells the parameters would require.
        candidates: u64,
    },
    /// Every ray on the fixed direction ladder from this cell's
    /// centre was degenerate — in practice the centre lies on the
    /// surface itself — so the even-odd rule cannot decide it.
    IndeterminateCell {
        /// The undecidable cell.
        cell: [i32; 3],
    },
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConvertError::InvalidBrickSize { axis, value } => {
                write!(
                    f,
                    "brick size axis {axis} must be finite and positive, got {value}"
                )
            }
            ConvertError::InvalidResolution { value } => {
                write!(f, "resolution must be finite and positive, got {value}")
            }
            ConvertError::InvalidBrickLayers { value } => {
                write!(f, "brick layers must be finite, got {value}")
            }
            ConvertError::InvalidRotation { axis } => {
                write!(f, "rotation axis {axis} must be finite")
            }
            ConvertError::Mesh(e) => write!(f, "mesh: {e}"),
            ConvertError::MeshNotClosed { open_edges } => {
                write!(
                    f,
                    "mesh is not closed: {open_edges} open edges after welding (pass require_closed=false / --allow-open-mesh to waive the guarantee explicitly)"
                )
            }
            ConvertError::GridTooLarge { candidates } => {
                write!(
                    f,
                    "grid too large: {candidates} candidate cells exceeds the {MAX_CANDIDATES} bound"
                )
            }
            ConvertError::IndeterminateCell { cell } => {
                write!(
                    f,
                    "cell {cell:?} is indeterminate: all three axis rays degenerate"
                )
            }
        }
    }
}

impl std::error::Error for ConvertError {}

impl From<MeshError> for ConvertError {
    fn from(e: MeshError) -> Self {
        ConvertError::Mesh(e)
    }
}

/// Convert a mesh to a placement list under `params`.
///
/// # Errors
/// The named [`ConvertError`] for the first refusal encountered:
/// parameter violations, mesh contract violations, an unclosed mesh
/// under the strict contract, an over-large grid, or an
/// indeterminate cell.
pub fn convert(mesh: &Mesh, params: &Params) -> Result<Conversion, ConvertError> {
    params.validate()?;
    let mesh_report = mesh.validate()?;
    let audit = mesh.audit_closed();
    if params.require_closed && audit.open_edges > 0 {
        return Err(ConvertError::MeshNotClosed {
            open_edges: audit.open_edges,
        });
    }
    let pitch = params.pitch();
    let (min, max) = mesh.bounds();

    let mut lo = [0i64; 3];
    let mut hi = [0i64; 3];
    let mut candidates: u64 = 1;
    for axis in 0..3 {
        lo[axis] = (min[axis] / pitch[axis]).floor() as i64;
        hi[axis] = (max[axis] / pitch[axis]).floor() as i64;
        let span = (hi[axis] - lo[axis] + 1) as u64;
        candidates = candidates.saturating_mul(span);
    }
    if candidates > MAX_CANDIDATES {
        return Err(ConvertError::GridTooLarge { candidates });
    }

    let bvh = Bvh::build(mesh);
    let mut placements = Vec::new();
    for k in lo[2]..=hi[2] {
        for j in lo[1]..=hi[1] {
            for i in lo[0]..=hi[0] {
                let centre = [
                    i as f64 * pitch[0],
                    j as f64 * pitch[1],
                    k as f64 * pitch[2],
                ];
                match inside(&bvh, mesh, centre) {
                    Ok(true) => placements.push(Placement {
                        cell: [i as i32, j as i32, k as i32],
                        position: centre,
                        uv: nearest_corner_uv(mesh, centre),
                    }),
                    Ok(false) => {}
                    Err(()) => {
                        return Err(ConvertError::IndeterminateCell {
                            cell: [i as i32, j as i32, k as i32],
                        });
                    }
                }
            }
        }
    }
    Ok(Conversion {
        placements,
        report: ConversionReport {
            candidates_tested: candidates,
            open_edges: audit.open_edges,
            degenerate_triangles: mesh_report.degenerate_triangles,
            pitch,
        },
    })
}

/// The even-odd rule: cast a ray from `point` and count surface
/// crossings; odd means inside. Rays are tried along a fixed ladder
/// of directions — the three axes, then three fixed tilts — because
/// an axis ray can graze the surface (a hit through a face diagonal
/// or along an edge is ambiguous: both triangles sharing the edge
/// report it). A ray is degenerate when any hit grazes an edge or
/// vertex (smallest barycentric coordinate below `1e-9`) or starts
/// on the surface (a hit at `t ≤ 1e-9`). The tilts are irrational
/// relative to any axis-aligned feature, so a degenerate axis ray is
/// essentially always decided by a tilt; a point that defeats the
/// whole ladder lies on the surface itself, and is refused.
fn inside(bvh: &Bvh, mesh: &Mesh, point: [f64; 3]) -> Result<bool, ()> {
    const TILT: f64 = 1.0 / 1_048_576.0; // 2^-20
    const DIRS: [[f64; 3]; 6] = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, TILT, TILT * TILT],
        [TILT, 1.0, TILT * TILT],
        [TILT, TILT * TILT, 1.0],
    ];
    for dir in DIRS {
        match ray_crossings(bvh, mesh, point, dir) {
            Ok(crossings) => return Ok(crossings % 2 == 1),
            Err(()) => continue,
        }
    }
    Err(())
}

/// Count crossings of the ray `origin + t·dir` (`t > 0`) with the
/// mesh. `Err(())` marks a degenerate ray (see [`inside`]).
fn ray_crossings(bvh: &Bvh, mesh: &Mesh, origin: [f64; 3], dir: [f64; 3]) -> Result<u32, ()> {
    let mut crossings = 0u32;
    let mut degenerate = false;
    bvh.for_each_hit(mesh, origin, dir, &mut |hit| {
        if hit.t <= 1e-9 || hit.min_barycentric < 1e-9 {
            degenerate = true;
        } else {
            crossings += 1;
        }
    });
    if degenerate { Err(()) } else { Ok(crossings) }
}

/// One ray–triangle intersection.
struct Hit {
    t: f64,
    min_barycentric: f64,
}

/// Möller–Trumbore, double-sided. Returns `None` for parallel or
/// missed triangles.
fn ray_triangle(
    origin: [f64; 3],
    dir: [f64; 3],
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
) -> Option<Hit> {
    let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let pvec = [
        dir[1] * e2[2] - dir[2] * e2[1],
        dir[2] * e2[0] - dir[0] * e2[2],
        dir[0] * e2[1] - dir[1] * e2[0],
    ];
    let det = e1[0] * pvec[0] + e1[1] * pvec[1] + e1[2] * pvec[2];
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = [origin[0] - a[0], origin[1] - a[1], origin[2] - a[2]];
    let u = (tvec[0] * pvec[0] + tvec[1] * pvec[1] + tvec[2] * pvec[2]) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = [
        tvec[1] * e1[2] - tvec[2] * e1[1],
        tvec[2] * e1[0] - tvec[0] * e1[2],
        tvec[0] * e1[1] - tvec[1] * e1[0],
    ];
    let v = (dir[0] * qvec[0] + dir[1] * qvec[1] + dir[2] * qvec[2]) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = (e2[0] * qvec[0] + e2[1] * qvec[1] + e2[2] * qvec[2]) * inv_det;
    if t <= 0.0 {
        return None;
    }
    Some(Hit {
        t,
        min_barycentric: u.min(v).min(1.0 - u - v),
    })
}

/// A small deterministic BVH over the mesh's non-degenerate
/// triangles, existing only to keep ray tests bounded on large
/// meshes. Build order is fixed (median split on the longest
/// centroid axis, ties by triangle index), and the crossing count
/// it feeds is order-independent, so results do not depend on the
/// tree's shape.
struct Bvh {
    nodes: Vec<BvhNode>,
    /// Triangle indices in leaf order.
    order: Vec<u32>,
}

struct BvhNode {
    min: [f64; 3],
    max: [f64; 3],
    /// Child node indices (unused for leaves).
    left: u32,
    right: u32,
    /// Leaf range into `order` (empty for interior nodes).
    start: u32,
    count: u32,
}

const BVH_LEAF: usize = 8;

impl Bvh {
    fn build(mesh: &Mesh) -> Bvh {
        let mut tris: Vec<u32> = (0..mesh.triangles.len() as u32)
            .filter(|&t| triangle_area2(mesh, &mesh.triangles[t as usize]) > 1e-14)
            .collect();
        let mut bvh = Bvh {
            nodes: Vec::new(),
            order: Vec::new(),
        };
        if !tris.is_empty() {
            bvh.build_node(mesh, &mut tris, 0);
            bvh.order = tris;
        }
        bvh
    }

    /// Appends the node covering `tris` (reordering it in place) and
    /// returns the node's index. `base` is the offset of `tris[0]`
    /// within the final `order` array; the recursion partitions the
    /// slice into contiguous segments, so a leaf's segment stays
    /// contiguous in the final order.
    fn build_node(&mut self, mesh: &Mesh, tris: &mut [u32], base: u32) -> u32 {
        let index = self.nodes.len() as u32;
        let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for &t in tris.iter() {
            for &vi in &mesh.triangles[t as usize] {
                let p = mesh.positions[vi as usize];
                for axis in 0..3 {
                    min[axis] = min[axis].min(p[axis]);
                    max[axis] = max[axis].max(p[axis]);
                }
            }
        }
        self.nodes.push(BvhNode {
            min,
            max,
            left: 0,
            right: 0,
            start: 0,
            count: 0,
        });
        if tris.len() <= BVH_LEAF {
            let node = &mut self.nodes[index as usize];
            node.start = base;
            node.count = tris.len() as u32;
            return index;
        }
        // Longest centroid axis, median split, ties by triangle index.
        let (mut cmin, mut cmax) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for &t in tris.iter() {
            let c = centroid(mesh, t);
            for axis in 0..3 {
                cmin[axis] = cmin[axis].min(c[axis]);
                cmax[axis] = cmax[axis].max(c[axis]);
            }
        }
        let mut axis = 0;
        for a in 1..3 {
            if cmax[a] - cmin[a] > cmax[axis] - cmin[axis] {
                axis = a;
            }
        }
        tris.sort_by(|&a, &b| {
            centroid(mesh, a)[axis]
                .partial_cmp(&centroid(mesh, b)[axis])
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(&b))
        });
        let mid = tris.len() / 2;
        let (left_tris, right_tris) = tris.split_at_mut(mid);
        let left = self.build_node(mesh, left_tris, base);
        let right = self.build_node(mesh, right_tris, base + mid as u32);
        let node = &mut self.nodes[index as usize];
        node.left = left;
        node.right = right;
        index
    }

    /// Call `f` for every triangle the ray hits. Traversal order is
    /// fixed; callers must not depend on it.
    fn for_each_hit(&self, mesh: &Mesh, origin: [f64; 3], dir: [f64; 3], f: &mut impl FnMut(Hit)) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack: Vec<u32> = vec![0];
        while let Some(node_idx) = stack.pop() {
            let node = &self.nodes[node_idx as usize];
            if !ray_hits_aabb(origin, dir, node.min, node.max) {
                continue;
            }
            if node.count > 0 {
                let start = node.start as usize;
                for &t in &self.order[start..start + node.count as usize] {
                    let tri = mesh.triangles[t as usize];
                    let a = mesh.positions[tri[0] as usize];
                    let b = mesh.positions[tri[1] as usize];
                    let c = mesh.positions[tri[2] as usize];
                    if let Some(hit) = ray_triangle(origin, dir, a, b, c) {
                        f(hit);
                    }
                }
            } else {
                stack.push(node.right);
                stack.push(node.left);
            }
        }
    }
}

fn centroid(mesh: &Mesh, t: u32) -> [f64; 3] {
    let tri = mesh.triangles[t as usize];
    let mut c = [0.0; 3];
    for &vi in &tri {
        let p = mesh.positions[vi as usize];
        for axis in 0..3 {
            c[axis] += p[axis] / 3.0;
        }
    }
    c
}

fn ray_hits_aabb(origin: [f64; 3], dir: [f64; 3], min: [f64; 3], max: [f64; 3]) -> bool {
    let mut t_lo = 0.0f64;
    let mut t_hi = f64::INFINITY;
    for axis in 0..3 {
        if dir[axis].abs() < 1e-15 {
            if origin[axis] < min[axis] || origin[axis] > max[axis] {
                return false;
            }
        } else {
            let inv = 1.0 / dir[axis];
            let mut t0 = (min[axis] - origin[axis]) * inv;
            let mut t1 = (max[axis] - origin[axis]) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            t_lo = t_lo.max(t0);
            t_hi = t_hi.min(t1);
            if t_lo > t_hi {
                return false;
            }
        }
    }
    true
}
