//! Construction ops — the mesh-op layer's editing surface:
//! [`array`], [`solidify`] (shell), and [`bevel`] here; boolean
//! CSG lives in [`crate::csg`] under the same contracts.
//!
//! Shared contracts (this module and `csg`):
//!
//! - **Welded input.** Every op welds coincident vertices
//!   first ([`weld`], on a 1e-6 m grid — the Forma bench
//!   checker's weld), because the topology these ops reason
//!   about (edge adjacency) is invisible on GLB-split
//!   vertices. The weld is deterministic: first-appearance
//!   order over a sorted key map.
//! - **Certified output.** An op returns its output only
//!   after the output passes B1 certification
//!   ([`crate::cert::certify`]). An output that fails its
//!   certificate is a failed op — the certification refusal
//!   propagates — never a silent ship.
//! - **Determinism.** All iteration that can affect output
//!   order runs over sorted or insertion-ordered structures
//!   (`BTreeMap`, index order), never hash-map order; the
//!   same input produces byte-identical output (the M5
//!   twin-run discipline, proven per op in the tests).
//! - **Attributes.** Ops rebuild geometry: normals, UVs,
//!   skin, and morph attributes are dropped. Outputs carry
//!   positions and triangle indices only; downstream stages
//!   re-derive what they need.
//! - **Budgets.** Inputs and outputs are bounded by
//!   [`OP_VERTICES_MAX`] / [`OP_TRIANGLES_MAX`], aligned
//!   with the certificate budget in [`crate::cert`].

use std::collections::{BTreeMap, BTreeSet};

use crate::cert;
use crate::error::{MeshfitError, Result};
use crate::geom::PrimitiveData;
use crate::selector::{ElementKind, Selector, derived_edges};

/// Vertex budget for any op input or output (the B1
/// certificate budget).
pub const OP_VERTICES_MAX: usize = 500_000;
/// Triangle budget for any op input or output.
pub const OP_TRIANGLES_MAX: usize = 500_000;
/// Weld grid, in metres: vertices closer than this are one
/// vertex. Matches the Forma bench checker's weld distance.
pub const WELD_GRID_M: f64 = 1e-6;
/// Largest array replication count one op call may build.
pub const ARRAY_COUNT_MAX: u32 = 4096;
/// Largest bevel profile segment count.
pub const BEVEL_SEGMENTS_MAX: u32 = 16;

/// An op refusal, named for the op that refused.
fn refused(op: &'static str, detail: impl Into<String>) -> MeshfitError {
    MeshfitError::OpRefused {
        op,
        detail: detail.into(),
    }
}

/// The ops' working mesh: f64 positions (converted exactly
/// from the f32 source) and triangle indices. All op
/// geometry is computed here; [`finish`] converts back and
/// certifies.
#[derive(Debug, Clone)]
pub struct WorkMesh {
    /// Vertex positions, model space, metres.
    pub positions: Vec<[f64; 3]>,
    /// Triangle indices into `positions`.
    pub indices: Vec<u32>,
}

/// Validate the structural preconditions every op relies
/// on: non-empty, a triangle index list, in-range indices,
/// finite positions, inside the op budgets.
pub(crate) fn validate(data: &PrimitiveData, op: &'static str) -> Result<()> {
    if data.positions.is_empty() || data.indices.is_empty() {
        return Err(refused(op, "mesh is empty"));
    }
    if data.indices.len() % 3 != 0 {
        return Err(refused(
            op,
            format!(
                "index list length {} is not a triangle count",
                data.indices.len()
            ),
        ));
    }
    if data.positions.len() > OP_VERTICES_MAX {
        return Err(MeshfitError::TooLarge {
            what: "op input vertices",
            limit: OP_VERTICES_MAX,
            actual: data.positions.len(),
        });
    }
    if data.indices.len() / 3 > OP_TRIANGLES_MAX {
        return Err(MeshfitError::TooLarge {
            what: "op input triangles",
            limit: OP_TRIANGLES_MAX,
            actual: data.indices.len() / 3,
        });
    }
    for (index, position) in data.positions.iter().enumerate() {
        if position.iter().any(|component| !component.is_finite()) {
            return Err(MeshfitError::NonFiniteGeometry {
                attribute: "positions",
                index,
            });
        }
    }
    let vertex_count = data.positions.len() as u64;
    for &index in &data.indices {
        if u64::from(index) >= vertex_count {
            return Err(refused(
                op,
                format!("index {index} out of range for {vertex_count} vertices"),
            ));
        }
    }
    Ok(())
}

/// Weld coincident vertices on the [`WELD_GRID_M`] grid.
/// The surviving position is the first occurrence's exact
/// f32 value; triangles the weld collapses (a repeated
/// corner, or exactly zero area) are dropped. Deterministic:
/// keys are ordered in a `BTreeMap`, survivors in
/// first-appearance order.
pub fn weld(data: &PrimitiveData) -> Result<PrimitiveData> {
    validate(data, "weld")?;
    let mut ids: BTreeMap<[i64; 3], u32> = BTreeMap::new();
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut remap: Vec<u32> = Vec::with_capacity(data.positions.len());
    for position in &data.positions {
        let key = [
            (f64::from(position[0]) / WELD_GRID_M).round() as i64,
            (f64::from(position[1]) / WELD_GRID_M).round() as i64,
            (f64::from(position[2]) / WELD_GRID_M).round() as i64,
        ];
        let id = *ids.entry(key).or_insert_with(|| {
            positions.push(*position);
            (positions.len() - 1) as u32
        });
        remap.push(id);
    }
    let mut indices: Vec<u32> = Vec::with_capacity(data.indices.len());
    for triangle in data.indices.chunks_exact(3) {
        let corners = [
            remap[triangle[0] as usize],
            remap[triangle[1] as usize],
            remap[triangle[2] as usize],
        ];
        if corners[0] == corners[1] || corners[1] == corners[2] || corners[0] == corners[2] {
            continue;
        }
        let a = positions[corners[0] as usize];
        let b = positions[corners[1] as usize];
        let c = positions[corners[2] as usize];
        let ab = [
            f64::from(b[0]) - f64::from(a[0]),
            f64::from(b[1]) - f64::from(a[1]),
            f64::from(b[2]) - f64::from(a[2]),
        ];
        let ac = [
            f64::from(c[0]) - f64::from(a[0]),
            f64::from(c[1]) - f64::from(a[1]),
            f64::from(c[2]) - f64::from(a[2]),
        ];
        if cross(ab, ac) == [0.0, 0.0, 0.0] {
            continue;
        }
        indices.extend_from_slice(&corners);
    }
    if indices.is_empty() {
        return Err(refused("weld", "weld collapsed the mesh to no faces"));
    }
    Ok(PrimitiveData {
        positions,
        normals: None,
        uvs: None,
        indices,
        joints: None,
        weights: None,
        morph_names: Vec::new(),
        morph_positions: Vec::new(),
    })
}

/// Convert validated f32 geometry to the f64 working form
/// (an exact conversion — every f32 is an f64).
pub(crate) fn to_work(data: &PrimitiveData) -> WorkMesh {
    WorkMesh {
        positions: data
            .positions
            .iter()
            .map(|p| [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])])
            .collect(),
        indices: data.indices.clone(),
    }
}

/// Convert a working mesh back to [`PrimitiveData`]
/// (positions only; see the module's attribute contract).
pub(crate) fn from_work(work: &WorkMesh) -> PrimitiveData {
    PrimitiveData {
        positions: work
            .positions
            .iter()
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
            .collect(),
        normals: None,
        uvs: None,
        indices: work.indices.clone(),
        joints: None,
        weights: None,
        morph_names: Vec::new(),
        morph_positions: Vec::new(),
    }
}

/// The ops' exit gate: budget-check the working mesh,
/// convert it, and return it only if B1 certification
/// issues a certificate for it. A certification refusal is
/// the op's failure, propagated unchanged.
pub(crate) fn finish(work: WorkMesh) -> Result<PrimitiveData> {
    if work.positions.len() > OP_VERTICES_MAX {
        return Err(MeshfitError::TooLarge {
            what: "op output vertices",
            limit: OP_VERTICES_MAX,
            actual: work.positions.len(),
        });
    }
    if work.indices.len() / 3 > OP_TRIANGLES_MAX {
        return Err(MeshfitError::TooLarge {
            what: "op output triangles",
            limit: OP_TRIANGLES_MAX,
            actual: work.indices.len() / 3,
        });
    }
    let data = from_work(&work);
    cert::certify(&data)?;
    Ok(data)
}

/// Signed volume of a triangle mesh (positive for outward
/// winding). Used by the ops to normalise winding and by
/// the tests as the analytic-truth readout.
pub fn signed_volume(positions: &[[f64; 3]], indices: &[u32]) -> f64 {
    let mut volume = 0.0;
    for triangle in indices.chunks_exact(3) {
        let a = positions[triangle[0] as usize];
        let b = positions[triangle[1] as usize];
        let c = positions[triangle[2] as usize];
        volume += dot(a, cross(b, c)) / 6.0;
    }
    volume
}

/// Flip every triangle if the mesh's signed volume is
/// negative, so downstream op math may assume outward
/// winding. A zero-volume (open or degenerate) mesh is
/// left as authored.
pub(crate) fn ensure_outward(work: &mut WorkMesh) {
    if signed_volume(&work.positions, &work.indices) < 0.0 {
        for triangle in work.indices.chunks_exact_mut(3) {
            triangle.swap(1, 2);
        }
    }
}

// --- f64 vector helpers (private machinery) ---

pub(crate) fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn scale(a: [f64; 3], factor: f64) -> [f64; 3] {
    [a[0] * factor, a[1] * factor, a[2] * factor]
}

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Unit vector in the direction of `a`, or `None` when
/// `a` is too short to have a direction (length ≤ 1e-12).
pub(crate) fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let length = dot(a, a).sqrt();
    if length <= 1e-12 {
        None
    } else {
        Some(scale(a, 1.0 / length))
    }
}

/// Unit normal of a triangle, or `None` when it is
/// degenerate (zero area).
pub(crate) fn face_normal(positions: &[[f64; 3]], triangle: &[u32]) -> Option<[f64; 3]> {
    let a = positions[triangle[0] as usize];
    let b = positions[triangle[1] as usize];
    let c = positions[triangle[2] as usize];
    unit(cross(sub(b, a), sub(c, a)))
}

// --- array ---

/// Parameters for [`array`].
#[derive(Debug, Clone, Copy)]
pub struct ArraySpec {
    /// Number of copies in the output, including the
    /// original (1 = the welded input, unchanged in shape).
    pub count: u32,
    /// Constant offset between consecutive copies, metres.
    pub offset: [f32; 3],
}

/// Replicate the mesh `spec.count` times at a constant
/// offset (the bench's W2 array shape: a linear array).
/// Copies appear in order along the offset; the output is
/// the disjoint union of the copies, certified as one mesh.
pub fn array(data: &PrimitiveData, spec: &ArraySpec) -> Result<PrimitiveData> {
    if spec.count == 0 || spec.count > ARRAY_COUNT_MAX {
        return Err(refused(
            "array",
            format!("count {} is outside 1..={ARRAY_COUNT_MAX}", spec.count),
        ));
    }
    if spec.offset.iter().any(|component| !component.is_finite()) {
        return Err(refused("array", "offset carries a non-finite component"));
    }
    let welded = weld(data)?;
    let work = to_work(&welded);
    let copies = spec.count as usize;
    let total_vertices = work.positions.len() * copies;
    if total_vertices > OP_VERTICES_MAX {
        return Err(MeshfitError::TooLarge {
            what: "op output vertices",
            limit: OP_VERTICES_MAX,
            actual: total_vertices,
        });
    }
    let offset = [
        f64::from(spec.offset[0]),
        f64::from(spec.offset[1]),
        f64::from(spec.offset[2]),
    ];
    let mut positions: Vec<[f64; 3]> = Vec::with_capacity(total_vertices);
    let mut indices: Vec<u32> = Vec::with_capacity(work.indices.len() * copies);
    for copy in 0..copies {
        let shift = scale(offset, copy as f64);
        let base = positions.len() as u32;
        positions.extend(work.positions.iter().map(|p| add(*p, shift)));
        indices.extend(work.indices.iter().map(|index| index + base));
    }
    finish(WorkMesh { positions, indices })
}

// --- solidify (shell) ---

/// Parameters for [`solidify`].
#[derive(Debug, Clone, Copy)]
pub struct SolidifySpec {
    /// Wall thickness, metres. The shell grows inward
    /// from the authored surface (the bench's W2 shape:
    /// Blender solidify at offset −1 with even-offset /
    /// quality-normals behaviour): the outer surface is
    /// the input surface, the inner surface is offset one
    /// thickness along the inward normal field.
    pub thickness_m: f32,
}

/// Give a surface a wall of `spec.thickness_m`: outer
/// surface = the input, inner surface = each vertex moved
/// to the intersection of its incident faces' offset
/// planes (exact for the valence-3 corners of authored
/// meshes; a least-squares solve elsewhere, with an
/// average-normal fallback for flat regions), wound
/// reversed. Open boundaries are stitched with a rim wall,
/// so an open sheet solidifies to a closed solid.
pub fn solidify(data: &PrimitiveData, spec: &SolidifySpec) -> Result<PrimitiveData> {
    let thickness = f64::from(spec.thickness_m);
    if !spec.thickness_m.is_finite() || thickness <= 0.0 {
        return Err(refused(
            "solidify",
            format!(
                "thickness {} is not a positive finite length",
                spec.thickness_m
            ),
        ));
    }
    let welded = weld(data)?;
    let mut work = to_work(&welded);
    ensure_outward(&mut work);
    let face_count = work.indices.len() / 3;
    let mut planes: Vec<([f64; 3], f64)> = Vec::with_capacity(face_count);
    for face in 0..face_count {
        let triangle = &work.indices[3 * face..3 * face + 3];
        let Some(normal) = face_normal(&work.positions, triangle) else {
            return Err(refused(
                "solidify",
                format!("face {face} is degenerate (zero area)"),
            ));
        };
        let d = dot(normal, work.positions[triangle[0] as usize]);
        planes.push((normal, d));
    }
    let mut incident: Vec<Vec<u32>> = vec![Vec::new(); work.positions.len()];
    for face in 0..face_count {
        for corner in 0..3 {
            incident[work.indices[3 * face + corner] as usize].push(face as u32);
        }
    }
    let mut inner: Vec<[f64; 3]> = Vec::with_capacity(work.positions.len());
    for (vertex, faces) in incident.iter().enumerate() {
        if faces.is_empty() {
            return Err(refused(
                "solidify",
                format!("vertex {vertex} has no incident face"),
            ));
        }
        inner.push(inner_vertex(
            work.positions[vertex],
            faces,
            &planes,
            thickness,
        ));
    }
    // The inner shell must lie inside the solid: every
    // inner vertex at least `thickness` from every face
    // plane (equality on its own faces, by construction).
    // A thickness that reaches across a thin feature — or
    // clear across the part — violates this and refuses,
    // rather than emitting an inverted shell the
    // certificate alone would pass (two disjoint closed
    // shells are a valid manifold; they are not a
    // solidify). The check is O(vertices x faces); above
    // the stated product the coarse bounding-box gate
    // stands in for it.
    if work.positions.len() * face_count <= 25_000_000 {
        for (vertex, point) in inner.iter().enumerate() {
            for (normal, d) in &planes {
                if d - dot(*normal, *point) < thickness - 1e-7 {
                    return Err(refused(
                        "solidify",
                        format!(
                            "thickness {thickness} reaches across the part at vertex {vertex}: the inner shell would leave the solid"
                        ),
                    ));
                }
            }
        }
    } else {
        let (min, max) = crate::geom::bounds(&welded.positions);
        let smallest = (0..3)
            .map(|axis| f64::from(max[axis] - min[axis]))
            .fold(f64::INFINITY, f64::min);
        if thickness >= 0.5 * smallest {
            return Err(refused(
                "solidify",
                format!(
                    "thickness {thickness} reaches half the part's smallest extent ({smallest})"
                ),
            ));
        }
    }
    let vertex_count = work.positions.len();
    let mut positions = work.positions.clone();
    positions.extend(inner);
    let mut indices = work.indices.clone();
    for face in 0..face_count {
        let triangle = &work.indices[3 * face..3 * face + 3];
        indices.push(triangle[0] + vertex_count as u32);
        indices.push(triangle[2] + vertex_count as u32);
        indices.push(triangle[1] + vertex_count as u32);
    }
    stitch_boundary(&work, vertex_count as u32, &mut indices);
    finish(WorkMesh { positions, indices })
}

/// One inner-shell vertex: the least-squares intersection
/// of the incident faces' planes offset inward by
/// `thickness`. Falls back to an average-normal offset
/// when the system is singular (a flat region, where every
/// offset plane is parallel and the intersection is a
/// line/plane, not a point — the normal offset is the
/// canonical point of it).
fn inner_vertex(
    vertex: [f64; 3],
    faces: &[u32],
    planes: &[([f64; 3], f64)],
    thickness: f64,
) -> [f64; 3] {
    // Normal equations A x = b for min Σ (nᵢ·x − (dᵢ − t))².
    let mut a = [[0.0; 3]; 3];
    let mut b = [0.0; 3];
    let mut normal_sum = [0.0; 3];
    for &face in faces {
        let (normal, d) = planes[face as usize];
        normal_sum = add(normal_sum, normal);
        let rhs = d - thickness;
        for row in 0..3 {
            for col in 0..3 {
                a[row][col] += normal[row] * normal[col];
            }
            b[row] += normal[row] * rhs;
        }
    }
    if let Some(point) = solve3(a, b) {
        return point;
    }
    let direction = unit(normal_sum).unwrap_or(planes[faces[0] as usize].0);
    sub(vertex, scale(direction, thickness))
}

/// Solve a 3×3 linear system by Cramer's rule; `None`
/// when the determinant is too small to trust (≤ 1e-12).
fn solve3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if det.abs() <= 1e-12 {
        return None;
    }
    let replace = |col: usize| {
        let mut m = a;
        for row in 0..3 {
            m[row][col] = b[row];
        }
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    Some([replace(0) / det, replace(1) / det, replace(2) / det])
}

/// Append rim walls over the work mesh's boundary edges
/// (edges with exactly one incident face), joining outer
/// vertex `v` to inner vertex `v + inner_base`. Winding
/// continues the outer surface's orientation, so the
/// stitched shell is consistently oriented.
fn stitch_boundary(work: &WorkMesh, inner_base: u32, indices: &mut Vec<u32>) {
    let mut edge_faces: BTreeMap<[u32; 2], Vec<(u32, u32)>> = BTreeMap::new();
    for face in 0..work.indices.len() / 3 {
        let triangle = &work.indices[3 * face..3 * face + 3];
        for corner in 0..3 {
            let from = triangle[corner];
            let to = triangle[(corner + 1) % 3];
            let key = if from < to { [from, to] } else { [to, from] };
            edge_faces.entry(key).or_default().push((from, to));
        }
    }
    for occurrences in edge_faces.values() {
        if occurrences.len() != 1 {
            continue;
        }
        let (a, b) = occurrences[0];
        let (a_in, b_in) = (a + inner_base, b + inner_base);
        indices.extend_from_slice(&[b, a, a_in, b, a_in, b_in]);
    }
}

// --- bevel ---

/// How [`bevel`] chooses its edges.
#[derive(Debug, Clone)]
pub enum EdgeTarget {
    /// Every edge whose adjacent faces meet at a dihedral
    /// angle of at least `min_angle_deg` degrees (the
    /// angle between the face normals). Boundary edges and
    /// edges of a flat region are never sharp.
    Sharp {
        /// Minimum dihedral angle, degrees, in (0, 180].
        min_angle_deg: f32,
    },
    /// A B2 semantic selector ([`Selector`]) of edge kind,
    /// evaluated on the welded, outward-normalised mesh —
    /// e.g. `rim(top)` bevels a region's boundary loop.
    Selector(Selector),
    /// Explicit undirected vertex pairs; each must be an
    /// edge of the welded mesh.
    Explicit {
        /// Undirected vertex pairs (order within a pair is
        /// irrelevant).
        edges: Vec<[u32; 2]>,
    },
}

/// Parameters for [`bevel`].
#[derive(Debug, Clone)]
pub struct BevelSpec {
    /// Bevel width, metres: the distance from the edge at
    /// which the profile meets each adjacent face.
    pub width_m: f32,
    /// Profile segments (1 = a flat chamfer).
    pub segments: u32,
    /// Which edges to bevel.
    pub target: EdgeTarget,
}

/// Bevel the targeted edges: each beveled edge is replaced
/// by a rounded profile strip (an arc of `spec.segments`
/// facets at distance `spec.width_m` around the edge axis),
/// each adjacent face shrinks to its bevel points, and
/// each corner where beveled edges meet is closed by a
/// fan patch over the bevel points around the vertex.
///
/// Contracts beyond the module's: input winding is
/// normalised to outward (the signed-volume rule, as in
/// [`solidify`]); every beveled edge must have exactly two
/// incident faces and a non-degenerate dihedral (a flat or
/// folded edge has no profile); the width must be under
/// half the shortest beveled edge, so strips cannot cross.
pub fn bevel(data: &PrimitiveData, spec: &BevelSpec) -> Result<PrimitiveData> {
    let width = f64::from(spec.width_m);
    if !spec.width_m.is_finite() || width <= 0.0 {
        return Err(refused(
            "bevel",
            format!("width {} is not a positive finite length", spec.width_m),
        ));
    }
    if spec.segments == 0 || spec.segments > BEVEL_SEGMENTS_MAX {
        return Err(refused(
            "bevel",
            format!(
                "segments {} is outside 1..={BEVEL_SEGMENTS_MAX}",
                spec.segments
            ),
        ));
    }
    let mut welded = weld(data)?;
    flip_to_outward(&mut welded);
    let target = resolve_target(&welded, &spec.target)?;
    let work = to_work(&welded);
    let edges = derived_edges(&welded);
    let layout = BevelLayout::build(&work, &edges, &target, width, spec.segments as usize)?;
    let mut pool = Pool::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    layout.emit_faces(&work, &mut pool, &mut triangles);
    layout.emit_strips(&mut pool, &mut triangles);
    layout.emit_corners(&work, &mut pool, &mut triangles)?;
    let indices: Vec<u32> = triangles.iter().flatten().copied().collect();
    finish(WorkMesh {
        positions: pool.positions,
        indices,
    })
}

/// Flip a primitive's triangles in place when its signed
/// volume is negative (see [`ensure_outward`]).
pub(crate) fn flip_to_outward(data: &mut PrimitiveData) {
    let work = to_work(data);
    if signed_volume(&work.positions, &work.indices) < 0.0 {
        for triangle in data.indices.chunks_exact_mut(3) {
            triangle.swap(1, 2);
        }
    }
}

/// Resolve a bevel target to derived-edge indices of the
/// welded mesh.
fn resolve_target(welded: &PrimitiveData, target: &EdgeTarget) -> Result<BTreeSet<usize>> {
    let edges = derived_edges(welded);
    match target {
        EdgeTarget::Sharp { min_angle_deg } => {
            if !min_angle_deg.is_finite() || *min_angle_deg <= 0.0 || *min_angle_deg > 180.0 {
                return Err(refused(
                    "bevel",
                    format!("sharp angle {min_angle_deg} is outside (0, 180]"),
                ));
            }
            let work = to_work(welded);
            let mut normals: Vec<[f64; 3]> = Vec::with_capacity(work.indices.len() / 3);
            for face in 0..work.indices.len() / 3 {
                let triangle = &work.indices[3 * face..3 * face + 3];
                let Some(normal) = face_normal(&work.positions, triangle) else {
                    return Err(refused("bevel", format!("face {face} is degenerate")));
                };
                normals.push(normal);
            }
            let edge_faces = edge_face_map(&work, &edges);
            let mut selected = BTreeSet::new();
            for (edge, faces) in edge_faces.iter().enumerate() {
                if faces.len() != 2 {
                    continue;
                }
                let cosine =
                    dot(normals[faces[0] as usize], normals[faces[1] as usize]).clamp(-1.0, 1.0);
                if cosine.acos().to_degrees() >= f64::from(*min_angle_deg) {
                    selected.insert(edge);
                }
            }
            if selected.is_empty() {
                return Err(refused(
                    "bevel",
                    format!("no edge meets the {min_angle_deg}-degree sharp threshold"),
                ));
            }
            Ok(selected)
        }
        EdgeTarget::Selector(selector) => {
            if selector.kind() != ElementKind::Edge {
                return Err(refused(
                    "bevel",
                    format!(
                        "selector `{selector}` addresses {:?} elements; bevel needs an edge selector",
                        selector.kind()
                    ),
                ));
            }
            let selection = selector
                .evaluate(welded)
                .map_err(|err| refused("bevel", err.to_string()))?;
            if selection.is_empty() {
                return Err(refused("bevel", "selector matched no edges"));
            }
            Ok(selection.indices.into_iter().collect())
        }
        EdgeTarget::Explicit { edges: wanted } => {
            if wanted.is_empty() {
                return Err(refused("bevel", "explicit edge list is empty"));
            }
            let by_pair: BTreeMap<[u32; 2], usize> = edges
                .iter()
                .enumerate()
                .map(|(index, pair)| (*pair, index))
                .collect();
            let mut selected = BTreeSet::new();
            for pair in wanted {
                let key = ordered_pair(pair[0], pair[1]);
                let Some(&index) = by_pair.get(&key) else {
                    return Err(refused(
                        "bevel",
                        format!(
                            "vertices {} and {} are not an edge of the mesh",
                            key[0], key[1]
                        ),
                    ));
                };
                selected.insert(index);
            }
            Ok(selected)
        }
    }
}

/// Incident faces per derived edge, in face order.
fn edge_face_map(work: &WorkMesh, edges: &[[u32; 2]]) -> Vec<Vec<u32>> {
    let by_pair: BTreeMap<[u32; 2], usize> = edges
        .iter()
        .enumerate()
        .map(|(index, pair)| (*pair, index))
        .collect();
    let mut map: Vec<Vec<u32>> = vec![Vec::new(); edges.len()];
    for face in 0..work.indices.len() / 3 {
        let triangle = &work.indices[3 * face..3 * face + 3];
        for corner in 0..3 {
            let from = triangle[corner];
            let to = triangle[(corner + 1) % 3];
            map[by_pair[&ordered_pair(from, to)]].push(face as u32);
        }
    }
    map
}

/// An undirected vertex pair in derived-edge order.
fn ordered_pair(a: u32, b: u32) -> [u32; 2] {
    if a < b { [a, b] } else { [b, a] }
}

/// A vertex pool for op output: positions interned by
/// exact f64 bit pattern, in first-appearance order.
struct Pool {
    positions: Vec<[f64; 3]>,
    ids: BTreeMap<[u64; 3], u32>,
}

impl Pool {
    fn new() -> Self {
        Pool {
            positions: Vec::new(),
            ids: BTreeMap::new(),
        }
    }

    fn intern(&mut self, point: [f64; 3]) -> u32 {
        let key = [point[0].to_bits(), point[1].to_bits(), point[2].to_bits()];
        *self.ids.entry(key).or_insert_with(|| {
            self.positions.push(point);
            (self.positions.len() - 1) as u32
        })
    }
}

/// Append a triangle to an op's output, dropping it when
/// it repeats a corner. Winding is the caller's contract:
/// each pass constructs its triangles in the output's
/// outward orientation directly (faces keep the
/// normalised input winding; strips follow the profile
/// rotation's sign; corner fans follow the station
/// walk's order). No geometric re-orientation happens
/// here — a chord triangle's centroid sags inside its
/// surface, so a centroid-based flip test reverses
/// correctly wound strip triangles (the failure this
/// note replaces).
fn push_triangle(triangles: &mut Vec<[u32; 3]>, triangle: [u32; 3]) {
    if triangle[0] == triangle[1] || triangle[1] == triangle[2] || triangle[0] == triangle[2] {
        return;
    }
    triangles.push(triangle);
}

/// Precomputed bevel geometry: per-(vertex, edge, face)
/// bevel points, and per-(edge, endpoint) profile
/// polylines. Built once, then emitted by the three
/// passes (faces, strips, corners).
struct BevelLayout {
    /// Face group per work triangle: maximal sets of
    /// triangles joined across coplanar (diagonal)
    /// edges — the mesh's true faces, as opposed to its
    /// triangulation.
    face_group: Vec<u32>,
    /// Boundary vertex loop per face group, in the
    /// group's winding order.
    group_loops: Vec<Vec<u32>>,
    /// Offset corner point per (vertex, face group):
    /// the intersection, in the group's plane, of the
    /// two boundary edges' offset lines (a beveled
    /// edge's line is inset by the width; an unbeveled
    /// edge keeps its own line). The shrunk face's true
    /// corner — a polygon through the per-vertex bevel
    /// points instead crosses itself inside every
    /// corner square.
    corner_points: BTreeMap<(u32, u32), [f64; 3]>,
    /// Corner centre per touched vertex: the meeting
    /// point of the vertex's offset planes. Every
    /// corner point of the vertex lies at distance
    /// `width` from it, so the corner patch is a
    /// spherical patch around it and each strip is the
    /// ruled surface between two arcs on those spheres
    /// — the strips of adjacent edges then meet only
    /// at the patch, never through each other.
    corner_centres: BTreeMap<u32, [f64; 3]>,
    /// Patch centre per touched vertex: the point on
    /// the corner sphere toward the original vertex —
    /// the corner fan's apex.
    patch_centres: BTreeMap<u32, [f64; 3]>,
    /// Profile arc per (edge, endpoint vertex):
    /// `segments + 1` points on the endpoint's corner
    /// sphere, running from one adjacent group's
    /// corner point to the other's.
    profiles: BTreeMap<(usize, u32), Vec<[f64; 3]>>,
    /// Beveled derived-edge indices, ascending.
    target: BTreeSet<usize>,
    /// Incident faces per derived edge.
    edge_faces: Vec<Vec<u32>>,
    /// The derived edge list (vertex pairs).
    edges: Vec<[u32; 2]>,
    /// Profile segment count.
    segments: usize,
    /// Per beveled edge: whether the strip's natural
    /// winding must be flipped to face outward (the
    /// profile rotation's sign rule; see
    /// [`BevelLayout::build`]).
    strip_flip: BTreeMap<usize, bool>,
}

impl BevelLayout {
    fn build(
        work: &WorkMesh,
        edges: &[[u32; 2]],
        target: &BTreeSet<usize>,
        width: f64,
        segments: usize,
    ) -> Result<BevelLayout> {
        let edge_faces = edge_face_map(work, edges);
        // Face groups: union the triangles across every
        // coplanar edge. The bevel's face-level geometry
        // (shrunk faces, corner arcs) is defined on
        // these groups, never on single triangles: a
        // per-triangle shrink cuts along the diagonals
        // and produces self-touching polygons at the
        // corners where a chord, a diagonal, and an
        // inset line meet.
        let face_count = work.indices.len() / 3;
        let mut tri_normals: Vec<Option<[f64; 3]>> = Vec::with_capacity(face_count);
        for face in 0..face_count {
            let triangle = &work.indices[3 * face..3 * face + 3];
            tri_normals.push(face_normal(&work.positions, triangle));
        }
        let mut parent: Vec<u32> = (0..face_count as u32).collect();
        fn find(parent: &mut [u32], mut x: u32) -> u32 {
            while parent[x as usize] != x {
                let next = parent[parent[x as usize] as usize];
                parent[x as usize] = next;
                x = next;
            }
            x
        }
        for faces in edge_faces.iter() {
            if faces.len() == 2 {
                let (Some(n0), Some(n1)) = (
                    tri_normals[faces[0] as usize],
                    tri_normals[faces[1] as usize],
                ) else {
                    continue;
                };
                if dot(n0, n1) > 1.0 - 1e-9 {
                    let (r0, r1) = (find(&mut parent, faces[0]), find(&mut parent, faces[1]));
                    if r0 != r1 {
                        let (lo, hi) = if r0 < r1 { (r0, r1) } else { (r1, r0) };
                        parent[hi as usize] = lo;
                    }
                }
            }
        }
        let mut group_of_root: BTreeMap<u32, u32> = BTreeMap::new();
        let mut face_group: Vec<u32> = Vec::with_capacity(face_count);
        let mut group_normal: Vec<[f64; 3]> = Vec::new();
        for face in 0..face_count {
            let root = find(&mut parent, face as u32);
            let group = *group_of_root.entry(root).or_insert_with(|| {
                group_normal.push(tri_normals[root as usize].unwrap_or([0.0, 0.0, 0.0]));
                group_normal.len() as u32 - 1
            });
            face_group.push(group);
        }
        // Boundary loop per group: the directed edges
        // whose other side belongs to another group,
        // chained head-to-tail.
        let by_pair_build: BTreeMap<[u32; 2], usize> = edges
            .iter()
            .enumerate()
            .map(|(index, pair)| (*pair, index))
            .collect();
        let mut group_loops: Vec<Vec<u32>> = Vec::new();
        for group in 0..group_normal.len() as u32 {
            let mut directed: Vec<(u32, u32)> = Vec::new();
            for face in 0..face_count {
                if face_group[face] != group {
                    continue;
                }
                let triangle = &work.indices[3 * face..3 * face + 3];
                for k in 0..3 {
                    let (a, b) = (triangle[k], triangle[(k + 1) % 3]);
                    let edge = by_pair_build[&ordered_pair(a, b)];
                    let other = edge_faces[edge]
                        .iter()
                        .find(|&&f| f as usize != face)
                        .map(|&f| face_group[f as usize]);
                    if other != Some(group) {
                        directed.push((a, b));
                    }
                }
            }
            if directed.is_empty() {
                return Err(refused(
                    "bevel",
                    "a face group has no boundary (closed inside-out face set)",
                ));
            }
            let next_of: BTreeMap<u32, u32> = directed.iter().copied().collect();
            if next_of.len() != directed.len() {
                return Err(refused(
                    "bevel",
                    "a face group's boundary branches; it is not one loop",
                ));
            }
            let mut loop_vertices: Vec<u32> = Vec::with_capacity(directed.len());
            let start = directed[0].0;
            let mut at = start;
            loop {
                loop_vertices.push(at);
                at = next_of[&at];
                if at == start {
                    break;
                }
                if loop_vertices.len() > directed.len() {
                    return Err(refused("bevel", "a face group's boundary does not close"));
                }
            }
            if loop_vertices.len() != directed.len() {
                return Err(refused("bevel", "a face group's boundary is not one loop"));
            }
            group_loops.push(loop_vertices);
        }
        // Guards over the target edges, and the shortest
        // target length (the width must stay well clear
        // of half of it, or strips cross).
        let mut shortest = f64::INFINITY;
        for &edge in target {
            let [v0, v1] = edges[edge];
            let delta = sub(work.positions[v1 as usize], work.positions[v0 as usize]);
            shortest = shortest.min(dot(delta, delta).sqrt());
            let faces = &edge_faces[edge];
            if faces.len() != 2 {
                return Err(refused(
                    "bevel",
                    format!(
                        "edge {v0}-{v1} has {} incident faces; bevel needs exactly two",
                        faces.len()
                    ),
                ));
            }
            let mut normals = [None, None];
            for (slot, &face) in normals.iter_mut().zip(faces.iter()) {
                let triangle = &work.indices[3 * face as usize..3 * face as usize + 3];
                *slot = face_normal(&work.positions, triangle);
            }
            let (Some(n0), Some(n1)) = (normals[0], normals[1]) else {
                return Err(refused(
                    "bevel",
                    "a face beside a beveled edge is degenerate",
                ));
            };
            if dot(n0, n1).abs() > 1.0 - 1e-9 {
                return Err(refused(
                    "bevel",
                    format!("edge {v0}-{v1} is flat or folded; it has no bevel profile"),
                ));
            }
        }
        if width >= 0.5 * shortest {
            return Err(refused(
                "bevel",
                format!(
                    "width {width} reaches half the shortest beveled edge ({shortest}); strips would cross"
                ),
            ));
        }
        // Stations: at vertex v, for beveled edge e and
        // adjacent group g, the point on e's inset line
        // in g at v — v moved by the width along the
        // in-group direction perpendicular to e (from
        // the group's plane, so every member triangle
        // of the group agrees bit-for-bit). The stations
        // define the inset lines; they are not output
        // vertices.
        let mut stations: BTreeMap<(u32, usize, u32), [f64; 3]> = BTreeMap::new();
        for &edge in target {
            let pair = edges[edge];
            for &vertex in &pair {
                let other = if vertex == pair[0] { pair[1] } else { pair[0] };
                let axis = unit(sub(
                    work.positions[other as usize],
                    work.positions[vertex as usize],
                ))
                .expect("edge endpoints differ");
                for &face in &edge_faces[edge] {
                    let triangle = &work.indices[3 * face as usize..3 * face as usize + 3];
                    let third = triangle
                        .iter()
                        .copied()
                        .find(|corner| *corner != pair[0] && *corner != pair[1])
                        .expect("triangle has a third vertex");
                    let to_third = sub(
                        work.positions[third as usize],
                        work.positions[vertex as usize],
                    );
                    let group = face_group[face as usize];
                    let mut raw = cross(group_normal[group as usize], axis);
                    if dot(raw, to_third) < 0.0 {
                        raw = scale(raw, -1.0);
                    }
                    let Some(direction) = unit(raw) else {
                        return Err(refused(
                            "bevel",
                            "a face beside a beveled edge is degenerate (needle face)",
                        ));
                    };
                    stations.insert(
                        (vertex, edge, group),
                        add(work.positions[vertex as usize], scale(direction, width)),
                    );
                }
            }
        }
        // Offset corner points: intersect consecutive
        // boundary edges' offset lines in the group
        // plane (projected onto its dominant axes).
        let mut corner_points: BTreeMap<(u32, u32), [f64; 3]> = BTreeMap::new();
        for (group, loop_vertices) in group_loops.iter().enumerate() {
            let group_id = group as u32;
            let n = group_normal[group];
            let (ai, aj) = if n[0].abs() >= n[1].abs() && n[0].abs() >= n[2].abs() {
                (1, 2)
            } else if n[1].abs() >= n[2].abs() {
                (0, 2)
            } else {
                (0, 1)
            };
            let count = loop_vertices.len();
            for i in 0..count {
                let vertex = loop_vertices[i];
                let e_in =
                    by_pair_build[&ordered_pair(loop_vertices[(i + count - 1) % count], vertex)];
                let e_out = by_pair_build[&ordered_pair(vertex, loop_vertices[(i + 1) % count])];
                let line = |edge: usize| -> ([f64; 3], [f64; 3]) {
                    let pair = edges[edge];
                    let point = if target.contains(&edge) {
                        stations[&(pair[0], edge, group_id)]
                    } else {
                        work.positions[pair[0] as usize]
                    };
                    let direction = sub(
                        work.positions[pair[1] as usize],
                        work.positions[pair[0] as usize],
                    );
                    (point, direction)
                };
                let (p1, d1) = line(e_in);
                let (p2, d2) = line(e_out);
                let denom = d1[ai] * d2[aj] - d1[aj] * d2[ai];
                let corner = if denom.abs() < 1e-12 {
                    // Parallel offset lines (a straight
                    // vertex): the station on the
                    // incoming edge, or the vertex itself.
                    if target.contains(&e_in) {
                        stations[&(vertex, e_in, group_id)]
                    } else {
                        work.positions[vertex as usize]
                    }
                } else {
                    let w = sub(p2, p1);
                    let s = (w[ai] * d2[aj] - w[aj] * d2[ai]) / denom;
                    add(p1, scale(d1, s))
                };
                corner_points.insert((vertex, group_id), corner);
            }
        }
        // Corner centres and patch centres, per touched
        // vertex. With exactly three relevant groups the
        // centre is the three offset planes' meeting
        // point; otherwise it falls back to the corner
        // points' centroid pushed inward along the
        // summed anti-normal.
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        for &edge in target {
            touched.extend(edges[edge]);
        }
        let mut corner_centres: BTreeMap<u32, [f64; 3]> = BTreeMap::new();
        let mut patch_centres: BTreeMap<u32, [f64; 3]> = BTreeMap::new();
        for &vertex in &touched {
            let mut relevant: Vec<u32> = Vec::new();
            for &edge in target {
                if edges[edge].contains(&vertex) {
                    for &face in &edge_faces[edge] {
                        let group = face_group[face as usize];
                        if !relevant.contains(&group) {
                            relevant.push(group);
                        }
                    }
                }
            }
            relevant.sort_unstable();
            let centre = if relevant.len() == 3 {
                let rows = [
                    group_normal[relevant[0] as usize],
                    group_normal[relevant[1] as usize],
                    group_normal[relevant[2] as usize],
                ];
                // The offset planes: each group's own
                // plane (through its corner point) moved
                // inward by the width.
                let rhs = [
                    dot(rows[0], corner_points[&(vertex, relevant[0])]) - width,
                    dot(rows[1], corner_points[&(vertex, relevant[1])]) - width,
                    dot(rows[2], corner_points[&(vertex, relevant[2])]) - width,
                ];
                solve3(rows, rhs)
            } else {
                None
            };
            let centre = match centre {
                Some(centre) => centre,
                None => {
                    let mut centroid = [0.0; 3];
                    for &group in &relevant {
                        centroid = add(centroid, corner_points[&(vertex, group)]);
                    }
                    centroid = scale(centroid, 1.0 / relevant.len() as f64);
                    let mut push = [0.0; 3];
                    for &group in &relevant {
                        push = add(push, scale(group_normal[group as usize], -1.0));
                    }
                    let push = unit(push).unwrap_or([0.0, 0.0, 0.0]);
                    add(centroid, scale(push, width / 3.0f64.sqrt()))
                }
            };
            corner_centres.insert(vertex, centre);
            let apex =
                unit(sub(work.positions[vertex as usize], centre)).unwrap_or([0.0, 0.0, 0.0]);
            patch_centres.insert(vertex, add(centre, scale(apex, width)));
        }
        // Profile arcs: on the endpoint's corner sphere,
        // from one adjacent group's corner point to the
        // other's (normalised lerp between the two
        // radius vectors; the endpoints are the corner
        // points exactly, so strips, faces, and patches
        // share vertices bit-for-bit).
        let mut profiles: BTreeMap<(usize, u32), Vec<[f64; 3]>> = BTreeMap::new();
        for &edge in target {
            let faces = &edge_faces[edge];
            let g0 = face_group[faces[0] as usize];
            let g1 = face_group[faces[1] as usize];
            for &vertex in &edges[edge] {
                let centre = corner_centres[&vertex];
                let a = corner_points[&(vertex, g0)];
                let b = corner_points[&(vertex, g1)];
                let da = sub(a, centre);
                let db = sub(b, centre);
                let mut profile = Vec::with_capacity(segments + 1);
                for step in 0..=segments {
                    if step == 0 {
                        profile.push(a);
                    } else if step == segments {
                        profile.push(b);
                    } else {
                        let t = step as f64 / segments as f64;
                        let Some(direction) = unit(add(scale(da, 1.0 - t), scale(db, t))) else {
                            return Err(refused(
                                "bevel",
                                "a corner arc degenerates (opposed corner points)",
                            ));
                        };
                        profile.push(add(centre, scale(direction, width)));
                    }
                }
                profiles.insert((edge, vertex), profile);
            }
        }
        // Strip winding: decide it geometrically, from
        // the first quad of the built profiles — the
        // quad's (a, b, c) normal must point away from
        // the edge's own midpoint (the strip surface
        // lies outside the edge's core). A rotation-sign
        // rule tied to a particular centre construction
        // is not trusted here: it inverted when the
        // corner centre moved from the vertex to the
        // offset planes' meeting point.
        let mut strip_flip: BTreeMap<usize, bool> = BTreeMap::new();
        for &edge in target {
            let pair = edges[edge];
            let start = &profiles[&(edge, pair[0])];
            let end = &profiles[&(edge, pair[1])];
            let (a, b, c, d) = (start[0], start[1], end[1], end[0]);
            let normal = cross(sub(b, a), sub(c, a));
            let quad_centre = scale(add(add(a, b), add(c, d)), 0.25);
            let edge_mid = scale(
                add(
                    work.positions[pair[0] as usize],
                    work.positions[pair[1] as usize],
                ),
                0.5,
            );
            strip_flip.insert(edge, dot(normal, sub(quad_centre, edge_mid)) > 0.0);
        }
        Ok(BevelLayout {
            face_group,
            group_loops,
            corner_points,
            corner_centres,
            patch_centres,
            profiles,
            target: target.clone(),
            edge_faces,
            edges: edges.to_vec(),
            segments,
            strip_flip,
        })
    }

    /// Pass 1: every face group, shrunk to its offset
    /// polygon (one corner point per boundary vertex).
    fn emit_faces(&self, work: &WorkMesh, pool: &mut Pool, triangles: &mut Vec<[u32; 3]>) {
        let _ = work;
        for (group, loop_vertices) in self.group_loops.iter().enumerate() {
            let group = group as u32;
            let polygon: Vec<u32> = loop_vertices
                .iter()
                .map(|&vertex| pool.intern(self.corner_points[&(vertex, group)]))
                .collect();
            for step in 1..polygon.len().saturating_sub(1) {
                push_triangle(triangles, [polygon[0], polygon[step], polygon[step + 1]]);
            }
        }
    }

    /// Pass 2: the strip along every beveled edge —
    /// ruled quads between the two end arcs.
    fn emit_strips(&self, pool: &mut Pool, triangles: &mut Vec<[u32; 3]>) {
        for &edge in &self.target {
            let [v0, v1] = self.edges[edge];
            let start = &self.profiles[&(edge, v0)];
            let end = &self.profiles[&(edge, v1)];
            let flip = self.strip_flip[&edge];
            for step in 0..self.segments {
                let a = pool.intern(start[step]);
                let b = pool.intern(start[step + 1]);
                let c = pool.intern(end[step + 1]);
                let d = pool.intern(end[step]);
                if flip {
                    push_triangle(triangles, [a, c, b]);
                    push_triangle(triangles, [a, d, c]);
                } else {
                    push_triangle(triangles, [a, b, c]);
                    push_triangle(triangles, [a, c, d]);
                }
            }
        }
    }

    /// Pass 3: a fan patch at every touched vertex,
    /// over the vertex's ring ([`BevelLayout::corner_loop`])
    /// from the patch centre on its corner sphere.
    fn emit_corners(
        &self,
        work: &WorkMesh,
        pool: &mut Pool,
        triangles: &mut Vec<[u32; 3]>,
    ) -> Result<()> {
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        for &edge in &self.target {
            touched.extend(self.edges[edge]);
        }
        for vertex in touched {
            let (ring_points, strips_close) = self.corner_loop(work, vertex)?;
            if strips_close || ring_points.len() < 3 {
                continue;
            }
            let centre = pool.intern(self.patch_centres[&vertex]);
            let ring: Vec<u32> = ring_points
                .iter()
                .map(|point| pool.intern(*point))
                .collect();
            // A ring can revisit a point (a partial
            // bevel whose two side groups share one
            // corner point on an unbeveled edge is the
            // common case): the walk then closes a
            // sub-loop early, and fanning the whole
            // self-touching walk from one centre would
            // cover the shared region twice. Fan each
            // sub-loop separately from the patch centre.
            let mut walk: Vec<u32> = ring.clone();
            walk.push(ring[0]);
            let mut subloops: Vec<Vec<u32>> = Vec::new();
            let mut current: Vec<u32> = Vec::new();
            for point in walk {
                if let Some(j) = current.iter().position(|&x| x == point) {
                    let sub: Vec<u32> = current[j..].to_vec();
                    if sub.len() >= 3 {
                        subloops.push(sub);
                    }
                    current.truncate(j + 1);
                } else {
                    current.push(point);
                }
            }
            if subloops.is_empty() {
                subloops.push(ring);
            }
            for sub in subloops {
                for step in 0..sub.len() {
                    let next = (step + 1) % sub.len();
                    push_triangle(triangles, [centre, sub[next], sub[step]]);
                }
            }
        }
        Ok(())
    }

    /// The ring around one vertex: the closed loop the
    /// corner patch spans, in cyclic order — the end
    /// arcs of the beveled edges at the vertex (each
    /// running from one adjacent group's corner point
    /// to the next's), joined across unbeveled edges
    /// through the vertex itself, which the unbeveled
    /// part of the corner keeps. The cyclic order comes
    /// from chaining the vertex's face groups by their
    /// shared edges. A vertex whose groups do not form
    /// one closed fan refuses.
    fn corner_loop(&self, work: &WorkMesh, vertex: u32) -> Result<(Vec<[f64; 3]>, bool)> {
        // The face groups incident at the vertex, in
        // first-appearance order.
        let mut groups: Vec<u32> = Vec::new();
        for (face, &group) in self.face_group.iter().enumerate() {
            let triangle = &work.indices[3 * face..3 * face + 3];
            if triangle.contains(&vertex) && !groups.contains(&group) {
                groups.push(group);
            }
        }
        // The vertices before and after `vertex` in a
        // group's boundary loop.
        let around = |group: u32| -> (u32, u32) {
            let loop_vertices = &self.group_loops[group as usize];
            let at = loop_vertices
                .iter()
                .position(|&v| v == vertex)
                .expect("an incident group's loop contains the vertex");
            let count = loop_vertices.len();
            (
                loop_vertices[(at + count - 1) % count],
                loop_vertices[(at + 1) % count],
            )
        };
        let by_pair: BTreeMap<[u32; 2], usize> = self
            .edges
            .iter()
            .enumerate()
            .map(|(index, pair)| (*pair, index))
            .collect();
        // Chain the groups: the next group is the one on
        // the other side of this group's exit edge.
        let mut order: Vec<u32> = vec![groups[0]];
        loop {
            let current = *order.last().expect("order is non-empty");
            let exit_edge = by_pair[&ordered_pair(vertex, around(current).1)];
            let across = self.edge_faces[exit_edge]
                .iter()
                .map(|&face| self.face_group[face as usize])
                .find(|&group| group != current);
            if order.len() == groups.len() {
                if across == Some(order[0]) {
                    break;
                }
                return Err(refused(
                    "bevel",
                    format!("vertex {vertex}'s face-group fan does not close"),
                ));
            }
            let Some(next_group) =
                across.filter(|group| groups.contains(group) && !order.contains(group))
            else {
                return Err(refused(
                    "bevel",
                    format!("vertex {vertex}'s face-group fan does not chain"),
                ));
            };
            order.push(next_group);
        }
        // Steps between consecutive groups, rotated to
        // start at a beveled step when one exists.
        let count = order.len();
        let mut steps: Vec<(u32, u32, usize)> = Vec::with_capacity(count);
        for i in 0..count {
            let group = order[i];
            let next_group = order[(i + 1) % count];
            let exit_edge = by_pair[&ordered_pair(vertex, around(group).1)];
            steps.push((group, next_group, exit_edge));
        }
        if let Some(first) = steps.iter().position(|&(_, _, e)| self.target.contains(&e)) {
            steps.rotate_left(first);
        }
        let mut ring: Vec<[f64; 3]> = Vec::new();
        let mut prev_beveled = false;
        let mut last_arc: Option<([f64; 3], [f64; 3])> = None;
        let mut beveled_steps = 0usize;
        let mut distinct_arcs = 0usize;
        for &(group, next_group, exit_edge) in &steps {
            if self.target.contains(&exit_edge) {
                beveled_steps += 1;
                // The strip's end arc, from this group's
                // corner point to the next group's (the
                // arc's final point is the next arc's
                // first, so it is left to that arc).
                let start = self.corner_points[&(vertex, group)];
                let end = self.corner_points[&(vertex, next_group)];
                if last_arc == Some((start, end)) || last_arc == Some((end, start)) {
                    // A partial bevel whose two side
                    // groups share one corner point on the
                    // unbeveled edge between them gives
                    // both beveled edges the same arc:
                    // the strips already meet along it, so
                    // the ring traces it once — but the
                    // shared start point still belongs to
                    // the ring.
                    if ring.last() != Some(&start) {
                        ring.push(start);
                    }
                    prev_beveled = true;
                    continue;
                }
                let profile = &self.profiles[&(exit_edge, vertex)];
                if profile[0] == start {
                    ring.extend(profile[..self.segments].iter().copied());
                } else if profile[self.segments] == start {
                    ring.extend(profile[1..].iter().rev().copied());
                } else {
                    return Err(refused(
                        "bevel",
                        "corner walk met an arc that does not start at its corner point",
                    ));
                }
                last_arc = Some((start, end));
                distinct_arcs += 1;
                prev_beveled = true;
            } else if prev_beveled {
                // Close the previous arc at its end
                // corner point (unless the ring already
                // starts or ends there), then pass
                // through the vertex itself.
                let corner = self.corner_points[&(vertex, group)];
                if ring.last() != Some(&corner) && ring.first() != Some(&corner) {
                    ring.push(corner);
                }
                ring.push(work.positions[vertex as usize]);
                prev_beveled = false;
            }
        }
        ring.dedup();
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        // When every beveled step at the vertex traces
        // the one shared arc, the strips already meet
        // along it and close the corner themselves; a
        // fan over the ring would double-cover the arc.
        let strips_close = beveled_steps >= 2 && distinct_arcs == 1;
        Ok((ring, strips_close))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::geometry_hash;
    use crate::selector::Selector;
    use crate::test_fixtures::{box_mesh, translate};

    fn prim(positions: Vec<[f32; 3]>, indices: Vec<u32>) -> PrimitiveData {
        PrimitiveData {
            positions,
            normals: None,
            uvs: None,
            indices,
            joints: None,
            weights: None,
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        }
    }

    /// The crate fixture box (0..size), as a primitive.
    fn cube(size: f32) -> PrimitiveData {
        let (positions, indices) = box_mesh([size, size, size]);
        prim(positions, indices)
    }

    fn volume_of(data: &PrimitiveData) -> f64 {
        let work = to_work(data);
        signed_volume(&work.positions, &work.indices).abs()
    }

    fn hash_of(data: &PrimitiveData) -> String {
        geometry_hash(&data.positions, &data.indices)
    }

    // --- validation ---

    #[test]
    fn array_replicates_a_cube() {
        let out = array(
            &cube(1.0),
            &ArraySpec {
                count: 5,
                offset: [1.2, 0.0, 0.0],
            },
        )
        .expect("array of a cube certifies");
        assert_eq!(out.positions.len(), 40);
        assert_eq!(out.indices.len(), 180); // 60 triangles
        assert!((volume_of(&out) - 5.0).abs() < 1e-4);
        let again = array(
            &cube(1.0),
            &ArraySpec {
                count: 5,
                offset: [1.2, 0.0, 0.0],
            },
        )
        .expect("array is repeatable");
        assert_eq!(hash_of(&out), hash_of(&again), "twin-run determinism");
    }

    #[test]
    fn solidify_cube_shell_matches_the_bench_volume() {
        let out = solidify(&cube(1.0), &SolidifySpec { thickness_m: 0.05 })
            .expect("solidified cube certifies");
        assert_eq!(out.positions.len(), 16);
        // Outer 1.0 cube minus inner 0.9 cube.
        assert!((volume_of(&out) - 0.271).abs() < 1e-3);
        let (min, max) = crate::geom::bounds(&out.positions);
        assert_eq!(min, [0.0, 0.0, 0.0]);
        assert_eq!(max, [1.0, 1.0, 1.0]);
        let again = solidify(&cube(1.0), &SolidifySpec { thickness_m: 0.05 })
            .expect("solidify is repeatable");
        assert_eq!(hash_of(&out), hash_of(&again), "twin-run determinism");
    }

    #[test]
    fn solidify_open_sheet_stitches_to_a_solid() {
        let sheet = prim(
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
            vec![0, 1, 2, 0, 2, 3],
        );
        let out = solidify(&sheet, &SolidifySpec { thickness_m: 0.05 })
            .expect("stitched sheet certifies as a closed solid");
        assert!((volume_of(&out) - 0.05).abs() < 1e-4);
    }

    #[test]
    fn zz_diag_rim() {
        let data = cube(1.0);
        let mut welded = weld(&data).expect("weld");
        flip_to_outward(&mut welded);
        let spec = BevelSpec {
            width_m: 0.05,
            segments: 3,
            target: EdgeTarget::Selector(Selector::parse("rim(top)").expect("grammar")),
        };
        let target = resolve_target(&welded, &spec.target).expect("target");
        println!("rim target edges: {target:?}");
        let work = to_work(&welded);
        let edges = derived_edges(&welded);
        let layout = BevelLayout::build(&work, &edges, &target, 0.05, 3).expect("layout");
        for v in [2u32, 3, 6, 7] {
            println!("rim corner loop at {v}: {:?}", layout.corner_loop(&work, v));
        }
        let mut pool = Pool::new();
        let mut faces: Vec<[u32; 3]> = Vec::new();
        layout.emit_faces(&work, &mut pool, &mut faces);
        let mut strips: Vec<[u32; 3]> = Vec::new();
        layout.emit_strips(&mut pool, &mut strips);
        let mut corners: Vec<[u32; 3]> = Vec::new();
        layout
            .emit_corners(&work, &mut pool, &mut corners)
            .expect("corners");
        println!(
            "rim pass counts: faces {} strips {} corners {}",
            faces.len(),
            strips.len(),
            corners.len()
        );
        let passes: [(&str, &[[u32; 3]]); 3] = [
            ("faces", &faces),
            ("strips", &strips),
            ("corners", &corners),
        ];
        let mut emap: std::collections::BTreeMap<(u32, u32), Vec<(&str, bool)>> =
            std::collections::BTreeMap::new();
        for (name, tris) in passes {
            for t in tris {
                for k in 0..3 {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    let key = if a < b { (a, b) } else { (b, a) };
                    emap.entry(key).or_default().push((name, a < b));
                }
            }
        }
        let mut bad = 0usize;
        for (key, hits) in &emap {
            if hits.len() != 2 || (hits.len() == 2 && hits[0].1 == hits[1].1) {
                bad += 1;
                let a = pool.positions[key.0 as usize];
                let b = pool.positions[key.1 as usize];
                println!("bad edge {a:?} -> {b:?}: {} hits {hits:?}", hits.len());
            }
        }
        // The diagnostic, cured into a gate: every edge
        // of the rim assembly is shared by exactly two
        // triangles traversing it in opposite directions.
        assert_eq!(bad, 0, "rim assembly edges all shared, opposed");
    }

    #[test]
    fn zz_diag_bevel_pass_conflicts() {
        let data = cube(1.0);
        let mut welded = weld(&data).expect("weld");
        flip_to_outward(&mut welded);
        let spec = BevelSpec {
            width_m: 0.05,
            segments: 3,
            target: EdgeTarget::Sharp {
                min_angle_deg: 30.0,
            },
        };
        let target = resolve_target(&welded, &spec.target).expect("target");
        let work = to_work(&welded);
        let edges = derived_edges(&welded);
        let layout = BevelLayout::build(&work, &edges, &target, 0.05, 3).expect("layout");
        println!("strip_flip: {:?}", layout.strip_flip);
        println!("face_group: {:?}", layout.face_group);
        println!("group_loops: {:?}", layout.group_loops);
        println!("corner loop at 6: {:?}", layout.corner_loop(&work, 6));
        println!("corner loop at 0: {:?}", layout.corner_loop(&work, 0));
        let mut pool = Pool::new();
        let mut faces: Vec<[u32; 3]> = Vec::new();
        layout.emit_faces(&work, &mut pool, &mut faces);
        let mut strips: Vec<[u32; 3]> = Vec::new();
        layout.emit_strips(&mut pool, &mut strips);
        let mut corners: Vec<[u32; 3]> = Vec::new();
        layout
            .emit_corners(&work, &mut pool, &mut corners)
            .expect("corners");
        println!(
            "pass counts: faces {} strips {} corners {}",
            faces.len(),
            strips.len(),
            corners.len()
        );
        // Signed volume per pass (meaningful only summed,
        // but a pass whose triangles are inverted relative
        // to the others shows up in the cross census).
        let vol = |tris: &[[u32; 3]]| -> f64 {
            tris.iter()
                .map(|t| {
                    signed_volume(
                        &[
                            pool.positions[t[0] as usize],
                            pool.positions[t[1] as usize],
                            pool.positions[t[2] as usize],
                        ],
                        &[0, 1, 2],
                    )
                })
                .sum()
        };
        println!(
            "pass volumes: faces {:.6} strips {:.6} corners {:.6}",
            vol(&faces),
            vol(&strips),
            vol(&corners)
        );
        // Cross-pass orientation census: for every shared
        // undirected edge, count traversals per direction.
        let passes: [(&str, &[[u32; 3]]); 3] = [
            ("faces", &faces),
            ("strips", &strips),
            ("corners", &corners),
        ];
        let mut edges: std::collections::BTreeMap<(u32, u32), Vec<(&str, bool)>> =
            std::collections::BTreeMap::new();
        for (name, tris) in passes {
            for t in tris {
                for k in 0..3 {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    let key = if a < b { (a, b) } else { (b, a) };
                    edges.entry(key).or_default().push((name, a < b));
                }
            }
        }
        let mut conflicts: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        let mut nonmanifold = 0usize;
        for hits in edges.values() {
            if hits.len() > 2 {
                nonmanifold += 1;
            }
            if hits.len() == 2 && hits[0].1 == hits[1].1 {
                let key = format!("{} x {}", hits[0].0, hits[1].0);
                *conflicts.entry(key).or_insert(0) += 1;
            }
        }
        println!("conflicts by pass pair: {conflicts:?}");
        println!("nonmanifold edges: {nonmanifold}");
        // Replicate the bevel() exit path: assemble one
        // triangle list, convert, certify, and localise
        // any self-intersection pair.
        let mut all: Vec<[u32; 3]> = Vec::new();
        all.extend(faces.iter().copied());
        all.extend(strips.iter().copied());
        all.extend(corners.iter().copied());
        let assembled = WorkMesh {
            positions: pool.positions.clone(),
            indices: all.iter().flatten().copied().collect(),
        };
        let prim = from_work(&assembled);
        let certified = match crate::cert::certify(&prim) {
            Ok(_) => {
                println!("assembled output certifies");
                true
            }
            Err(e) => {
                println!("assembled certify error: {e:?}");
                if let MeshfitError::CertificationRefused { detail, .. } = &e {
                    println!("detail: {detail}");
                }
                false
            }
        };
        for t in [12usize, 22] {
            let tri = all[t];
            println!(
                "triangle {t}: indices {tri:?} points {:?} {:?} {:?}",
                pool.positions[tri[0] as usize],
                pool.positions[tri[1] as usize],
                pool.positions[tri[2] as usize]
            );
        }
        let _ = &all;
        let mut unshared = 0usize;
        for (key, hits) in &edges {
            if hits.len() != 2 {
                unshared += 1;
                let a = pool.positions[key.0 as usize];
                let b = pool.positions[key.1 as usize];
                println!(
                    "edge {:?} -> {:?}: {} incident, passes {:?}",
                    a,
                    b,
                    hits.len(),
                    hits.iter().map(|h| h.0).collect::<Vec<_>>()
                );
            }
        }
        // The diagnostic, cured into a gate: the three
        // passes (faces, strips, corners) meet with no
        // orientation conflicts, no non-manifold edges,
        // every edge shared by two triangles, and the
        // assembled output certifies.
        assert!(
            conflicts.is_empty(),
            "no cross-pass orientation conflicts: {conflicts:?}"
        );
        assert_eq!(nonmanifold, 0, "no non-manifold edges across the passes");
        assert_eq!(
            unshared, 0,
            "every assembled edge is shared by two triangles"
        );
        assert!(certified, "the assembled bevel output certifies");
    }

    #[test]
    fn bevel_cube_sharp_edges_lands_in_the_oracle_band() {
        let spec = BevelSpec {
            width_m: 0.05,
            segments: 3,
            target: EdgeTarget::Sharp {
                min_angle_deg: 30.0,
            },
        };
        let out = bevel(&cube(1.0), &spec).expect("beveled cube certifies");
        let volume = volume_of(&out);
        // The bench's two oracles: Sculta 0.991887, Blender
        // 0.992478. The estate band allows its own corner
        // construction a margin around both.
        assert!(
            (0.988..=0.995).contains(&volume),
            "bevel volume {volume} outside the oracle band"
        );
        let (min, max) = crate::geom::bounds(&out.positions);
        assert_eq!(min, [0.0, 0.0, 0.0]);
        assert_eq!(max, [1.0, 1.0, 1.0]);
        let out_work = to_work(&out);
        assert!(
            signed_volume(&out_work.positions, &out_work.indices) > 0.0,
            "bevel output keeps the outward winding"
        );
        let again = bevel(&cube(1.0), &spec).expect("bevel is repeatable");
        assert_eq!(hash_of(&out), hash_of(&again), "twin-run determinism");
    }

    #[test]
    fn bevel_selector_rim_bevels_only_the_loop() {
        let full = bevel(
            &cube(1.0),
            &BevelSpec {
                width_m: 0.05,
                segments: 3,
                target: EdgeTarget::Sharp {
                    min_angle_deg: 30.0,
                },
            },
        )
        .expect("full bevel certifies");
        let rim = bevel(
            &cube(1.0),
            &BevelSpec {
                width_m: 0.05,
                segments: 3,
                target: EdgeTarget::Selector(Selector::parse("rim(top)").expect("grammar")),
            },
        )
        .expect("rim bevel certifies");
        let (full_v, rim_v) = (volume_of(&full), volume_of(&rim));
        assert!(
            rim_v > full_v,
            "rim bevel removes less ({rim_v} > {full_v})"
        );
        assert!(rim_v < 1.0, "rim bevel removes something ({rim_v} < 1)");
    }

    #[test]
    fn bevel_single_segment_chamfer_certifies() {
        let out = bevel(
            &cube(1.0),
            &BevelSpec {
                width_m: 0.05,
                segments: 1,
                target: EdgeTarget::Sharp {
                    min_angle_deg: 30.0,
                },
            },
        )
        .expect("chamfered cube certifies");
        let volume = volume_of(&out);
        assert!((0.98..=0.995).contains(&volume), "chamfer volume {volume}");
    }

    // --- adversarial ---

    #[test]
    fn array_refuses_zero_and_huge_counts() {
        assert!(
            array(
                &cube(1.0),
                &ArraySpec {
                    count: 0,
                    offset: [1.2, 0.0, 0.0],
                },
            )
            .is_err()
        );
        assert!(
            array(
                &cube(1.0),
                &ArraySpec {
                    count: ARRAY_COUNT_MAX + 1,
                    offset: [1.2, 0.0, 0.0],
                },
            )
            .is_err()
        );
    }

    #[test]
    fn solidify_refuses_nonpositive_and_engulfing_thickness() {
        assert!(solidify(&cube(1.0), &SolidifySpec { thickness_m: 0.0 }).is_err());
        assert!(solidify(&cube(1.0), &SolidifySpec { thickness_m: -0.05 }).is_err());
        // A 5 m wall inside a 1 m cube inverts the inner
        // shell through itself: certification must refuse
        // the output, so the op refuses.
        assert!(solidify(&cube(1.0), &SolidifySpec { thickness_m: 5.0 }).is_err());
    }

    #[test]
    fn bevel_refuses_bad_parameters() {
        let sharp = EdgeTarget::Sharp {
            min_angle_deg: 30.0,
        };
        assert!(
            bevel(
                &cube(1.0),
                &BevelSpec {
                    width_m: 0.0,
                    segments: 3,
                    target: sharp.clone(),
                },
            )
            .is_err()
        );
        assert!(
            bevel(
                &cube(1.0),
                &BevelSpec {
                    width_m: 0.05,
                    segments: 0,
                    target: sharp.clone(),
                },
            )
            .is_err()
        );
        // Width reaching half the (unit) edge length.
        assert!(
            bevel(
                &cube(1.0),
                &BevelSpec {
                    width_m: 0.5,
                    segments: 3,
                    target: sharp,
                },
            )
            .is_err()
        );
    }

    #[test]
    fn bevel_refuses_a_face_kind_selector() {
        let result = bevel(
            &cube(1.0),
            &BevelSpec {
                width_m: 0.05,
                segments: 3,
                target: EdgeTarget::Selector(Selector::Top),
            },
        );
        assert!(result.is_err(), "a face selector is not an edge target");
    }

    #[test]
    fn bevel_refuses_a_non_edge_pair() {
        // Vertices 0 and 6 of the fixture box are a body
        // diagonal, not an edge.
        let result = bevel(
            &cube(1.0),
            &BevelSpec {
                width_m: 0.05,
                segments: 3,
                target: EdgeTarget::Explicit {
                    edges: vec![[0, 6]],
                },
            },
        );
        assert!(result.is_err());
    }

    #[test]
    fn weld_refuses_a_mesh_that_collapses() {
        let collapsed = prim(vec![[0.0, 0.0, 0.0]; 3], vec![0, 1, 2]);
        assert!(weld(&collapsed).is_err());
        let empty = prim(Vec::new(), Vec::new());
        assert!(weld(&empty).is_err());
    }

    #[test]
    fn translate_fixture_is_used() {
        // Keep the shared fixture import exercised: a
        // translated cube welds to the same counts.
        let (positions, indices) = box_mesh([1.0, 1.0, 1.0]);
        let moved = prim(translate(&positions, [2.0, 0.0, 0.0]), indices);
        let welded = weld(&moved).expect("translated cube welds");
        assert_eq!(welded.positions.len(), 8);
        assert_eq!(welded.indices.len(), 36);
    }
}
