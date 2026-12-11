//! Mesh repair operators — the FillMesh operator set re-implemented
//! as deterministic polygon-mesh operations (Owner ruling
//! 2026-12-10, `gumroad-t3-fillmesh` ADAPT; build record
//! `T3-FILLMESH-PORT-RECORD-20261210.md`).
//!
//! The original artefact is a Blender add-on (GPL-3.0-or-later per
//! its manifest). This module is an original re-implementation from
//! the behavioural spec: the Python source was read as spec and run
//! as a parity oracle only; no source text is carried over.
//!
//! The operators work on [`PolyMesh`], a polygon mesh whose edge
//! table is built in face order — the same creation order bmesh
//! assigns when a mesh is built face by face — because the
//! operators' observable behaviour (loop chaining order, growth
//! candidate order, tie-breaking) is defined over that order.
//! Determinism contract (D-1397): every iteration that can affect
//! output runs over index-ordered tables; hash maps are used for
//! lookup only, never iterated.
//!
//! Operator surface:
//! - [`detect_hole`] — boundary-loop detection and targeting.
//! - [`fill::fill_mesh`] / [`fill::fill_shape`] and their
//!   selection-scoped variants — hole filling.
//! - [`quad::simple_quad_fill`] / [`quad::repair_notches`] —
//!   boundary quad propagation ("OpenQuad").
//! - [`snap_vertex`] — pairwise midpoint snapping of selected
//!   vertices (no merging).

pub mod fill;
pub mod quad;

use std::collections::HashMap;
use std::fmt;

/// Default snap threshold for [`snap_vertex`], scene units
/// (the original operator's default).
pub const SNAP_THRESHOLD_DEFAULT: f64 = 0.05;

/// Every way a repair operation can refuse its input.
///
/// Operator-level non-results (a loop that cannot be filled, a
/// propagation that finds no growth edge) are *not* errors: they
/// are reported in the operators' report types, mirroring the
/// original's count-and-continue shape. This enum carries only
/// invalid-input refusals.
#[derive(Debug, Clone, PartialEq)]
pub enum RepairError {
    /// A face named a vertex index outside the mesh.
    VertexOutOfRange {
        /// Face position in the constructor's face list.
        face: usize,
        /// The offending vertex index.
        vertex: u32,
        /// Vertex count of the mesh under construction.
        vertex_count: usize,
    },
    /// A vertex position carried a NaN or infinite component.
    NonFinitePosition {
        /// Index of the offending vertex.
        vertex: usize,
    },
    /// A face had fewer than 3 vertices or repeated a vertex.
    DegenerateFace {
        /// Face position in the constructor's face list.
        face: usize,
    },
    /// An element count exceeded the `u32` index space.
    TooManyElements {
        /// Which table overflowed ("vertices" / "faces").
        what: &'static str,
        /// The offending count.
        actual: usize,
    },
    /// `detect_hole` was asked for a loop index that does not exist.
    HoleIndexOutOfRange {
        /// The requested index.
        index: usize,
        /// Number of detected loops.
        loop_count: usize,
    },
    /// A selected vertex index does not exist in the mesh.
    UnknownVertex {
        /// The offending vertex index.
        vertex: u32,
    },
    /// A selected edge (endpoint pair) does not exist in the mesh.
    UnknownEdge {
        /// First endpoint as given by the caller.
        a: u32,
        /// Second endpoint as given by the caller.
        b: u32,
    },
    /// `simple_quad_fill` repeat count outside `1..=128`.
    RepeatOutOfRange {
        /// The offending repeat count.
        repeat: u32,
    },
    /// `repair_notches` pass cap outside `1..=1024`.
    MaxPassesOutOfRange {
        /// The offending pass cap.
        max_passes: u32,
    },
}

impl fmt::Display for RepairError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RepairError::VertexOutOfRange {
                face,
                vertex,
                vertex_count,
            } => write!(
                f,
                "face {face} names vertex {vertex}, outside 0..{vertex_count}"
            ),
            RepairError::NonFinitePosition { vertex } => {
                write!(f, "vertex {vertex} has a non-finite position")
            }
            RepairError::DegenerateFace { face } => {
                write!(f, "face {face} has fewer than 3 vertices or repeats one")
            }
            RepairError::TooManyElements { what, actual } => {
                write!(f, "{what} count {actual} exceeds the u32 index space")
            }
            RepairError::HoleIndexOutOfRange { index, loop_count } => {
                write!(f, "hole index {index} outside 0..{loop_count}")
            }
            RepairError::UnknownVertex { vertex } => {
                write!(f, "selected vertex {vertex} does not exist")
            }
            RepairError::UnknownEdge { a, b } => {
                write!(f, "selected edge ({a}, {b}) does not exist")
            }
            RepairError::RepeatOutOfRange { repeat } => {
                write!(f, "repeat {repeat} outside 1..=128")
            }
            RepairError::MaxPassesOutOfRange { max_passes } => {
                write!(f, "max_passes {max_passes} outside 1..=1024")
            }
        }
    }
}

impl std::error::Error for RepairError {}

/// A polygon mesh with a bmesh-ordered edge table.
///
/// Vertices and faces keep constructor order. Edges are created
/// lazily in first-encounter order while faces are scanned in
/// order, each face contributing its consecutive vertex pairs
/// (with wraparound) in winding order — the order bmesh assigns
/// edge indices when a mesh is built face by face. An edge stores
/// the endpoint order of its first encounter. Operators defined
/// over bmesh iteration order (this module's whole surface) are
/// only meaningful against this construction, so there is no
/// other constructor.
#[derive(Debug, Clone)]
pub struct PolyMesh {
    verts: Vec<[f64; 3]>,
    faces: Vec<Vec<u32>>,
    edges: Vec<[u32; 2]>,
    edge_index: HashMap<(u32, u32), u32>,
}

impl PolyMesh {
    /// Build a mesh from vertex positions and polygon faces
    /// (vertex indices in winding order), deriving the edge table
    /// in face order.
    ///
    /// Refuses: a vertex index outside the vertex list, a
    /// non-finite position, a face with fewer than 3 vertices or
    /// a repeated vertex, and element counts beyond the `u32`
    /// index space.
    pub fn new(verts: Vec<[f64; 3]>, faces: Vec<Vec<u32>>) -> Result<PolyMesh, RepairError> {
        if verts.len() > u32::MAX as usize {
            return Err(RepairError::TooManyElements {
                what: "vertices",
                actual: verts.len(),
            });
        }
        if faces.len() > u32::MAX as usize {
            return Err(RepairError::TooManyElements {
                what: "faces",
                actual: faces.len(),
            });
        }
        for (index, pos) in verts.iter().enumerate() {
            if !pos.iter().all(|c| c.is_finite()) {
                return Err(RepairError::NonFinitePosition { vertex: index });
            }
        }
        let mut mesh = PolyMesh {
            verts,
            faces: Vec::with_capacity(faces.len()),
            edges: Vec::new(),
            edge_index: HashMap::new(),
        };
        for (face_index, face) in faces.into_iter().enumerate() {
            mesh.check_face(face_index, &face)?;
            mesh.push_face(face);
        }
        Ok(mesh)
    }

    /// Validate one face against the current vertex table.
    fn check_face(&self, face_index: usize, face: &[u32]) -> Result<(), RepairError> {
        if face.len() < 3 {
            return Err(RepairError::DegenerateFace { face: face_index });
        }
        for (i, &v) in face.iter().enumerate() {
            if v as usize >= self.verts.len() {
                return Err(RepairError::VertexOutOfRange {
                    face: face_index,
                    vertex: v,
                    vertex_count: self.verts.len(),
                });
            }
            if face[..i].contains(&v) {
                return Err(RepairError::DegenerateFace { face: face_index });
            }
        }
        Ok(())
    }

    /// Append a face, creating its edges in winding-pair order.
    /// The caller has already validated the face.
    fn push_face(&mut self, face: Vec<u32>) -> u32 {
        let n = face.len();
        for i in 0..n {
            self.ensure_edge(face[i], face[(i + 1) % n]);
        }
        let id = self.faces.len();
        assert!(
            id <= u32::MAX as usize,
            "face count exceeds u32 index space"
        );
        self.faces.push(face);
        id as u32
    }

    /// Return the id of the edge between `a` and `b`, creating it
    /// (stored in the given endpoint order) if it does not exist.
    fn ensure_edge(&mut self, a: u32, b: u32) -> u32 {
        let key = edge_key(a, b);
        if let Some(&id) = self.edge_index.get(&key) {
            return id;
        }
        let id = self.edges.len();
        assert!(
            id <= u32::MAX as usize,
            "edge count exceeds u32 index space"
        );
        self.edges.push([a, b]);
        self.edge_index.insert(key, id as u32);
        id as u32
    }

    /// Number of vertices.
    pub fn vertex_count(&self) -> usize {
        self.verts.len()
    }

    /// Number of faces.
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    /// Number of edges in the derived edge table.
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    /// Vertex positions, index order.
    pub fn positions(&self) -> &[[f64; 3]] {
        &self.verts
    }

    /// Faces (vertex indices in winding order), index order.
    pub fn faces(&self) -> &[Vec<u32>] {
        &self.faces
    }

    /// Stored endpoint order of an edge (its first-encounter
    /// order). Panics if `edge` is outside the edge table — an
    /// internal invariant, established by construction.
    pub fn edge_ends(&self, edge: u32) -> [u32; 2] {
        self.edges[edge as usize]
    }

    /// The id of the edge between two vertices, if it exists.
    pub fn edge_between(&self, a: u32, b: u32) -> Option<u32> {
        self.edge_index.get(&edge_key(a, b)).copied()
    }

    /// Boundary edges — edges whose face-use count is not exactly
    /// 2 (this includes wire edges and 3+-shared edges) — in edge
    /// index order.
    pub fn boundary_edges(&self) -> Vec<u32> {
        let topo = Topology::build(self);
        (0..self.edges.len() as u32)
            .filter(|&e| topo.face_use(e) != 2)
            .collect()
    }

    /// Number of faces using an edge.
    pub fn face_use_count(&self, edge: u32) -> usize {
        let topo = Topology::build(self);
        topo.face_use(edge)
    }

    /// Append a vertex at `pos`; returns its index. Repair-module
    /// machinery (quad propagation's parallelogram corner).
    pub(in crate::repair) fn add_vertex(&mut self, pos: [f64; 3]) -> u32 {
        let id = self.verts.len();
        assert!(
            id <= u32::MAX as usize,
            "vertex count exceeds u32 index space"
        );
        self.verts.push(pos);
        id as u32
    }

    /// Overwrite a vertex position. Repair-module machinery.
    pub(in crate::repair) fn set_position(&mut self, vertex: u32, pos: [f64; 3]) {
        self.verts[vertex as usize] = pos;
    }

    /// Append a face over existing vertices, creating edges in
    /// winding-pair order; returns the face id. The caller
    /// guarantees the face is non-degenerate (operator-internal
    /// invariant).
    pub(in crate::repair) fn add_face(&mut self, face: Vec<u32>) -> u32 {
        debug_assert!(face.len() >= 3, "operator-built face has < 3 vertices");
        self.push_face(face)
    }

    /// Replace a face's vertex list in place (fill triangulation
    /// substitutes a triangle for the ngon it consumed, keeping
    /// the face id stable). New edges are created in pair order.
    pub(in crate::repair) fn replace_face(&mut self, face_id: u32, face: Vec<u32>) {
        let n = face.len();
        for i in 0..n {
            self.ensure_edge(face[i], face[(i + 1) % n]);
        }
        self.faces[face_id as usize] = face;
    }

    /// Reverse a face's winding order (quad propagation's
    /// orientation step).
    pub(in crate::repair) fn flip_face(&mut self, face_id: u32) {
        self.faces[face_id as usize].reverse();
    }

    /// Triangulating conversion to the pipeline's triangle mesh
    /// (`segmentation::Mesh`): each polygon face is fan-triangulated
    /// in winding order; positions narrow to `f32`.
    pub fn to_segmentation_mesh(&self) -> crate::segmentation::Mesh {
        let positions: Vec<[f32; 3]> = self
            .verts
            .iter()
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
            .collect();
        let mut faces: Vec<[u32; 3]> = Vec::new();
        for face in &self.faces {
            for i in 1..face.len() - 1 {
                faces.push([face[0], face[i], face[i + 1]]);
            }
        }
        crate::segmentation::Mesh { positions, faces }
    }
}

/// Canonical undirected edge key.
pub(in crate::repair) fn edge_key(a: u32, b: u32) -> (u32, u32) {
    if a <= b { (a, b) } else { (b, a) }
}

/// Derived adjacency over a [`PolyMesh`], rebuilt on demand:
/// operators that mutate the mesh rebuild it rather than track
/// incremental updates, so the tables are correct by construction
/// at every read. All lists are in ascending index order, which
/// is the mesh's creation order — the order the original
/// operators' iteration semantics are defined over.
pub(in crate::repair) struct Topology {
    /// Per vertex: incident edge ids, ascending.
    vert_edges: Vec<Vec<u32>>,
    /// Per edge: incident face ids, ascending.
    edge_faces: Vec<Vec<u32>>,
}

impl Topology {
    pub(in crate::repair) fn build(mesh: &PolyMesh) -> Topology {
        let mut vert_edges: Vec<Vec<u32>> = vec![Vec::new(); mesh.verts.len()];
        for (id, ends) in mesh.edges.iter().enumerate() {
            vert_edges[ends[0] as usize].push(id as u32);
            vert_edges[ends[1] as usize].push(id as u32);
        }
        let mut edge_faces: Vec<Vec<u32>> = vec![Vec::new(); mesh.edges.len()];
        for (face_id, face) in mesh.faces.iter().enumerate() {
            let n = face.len();
            for i in 0..n {
                let key = edge_key(face[i], face[(i + 1) % n]);
                let edge = mesh.edge_index[&key];
                edge_faces[edge as usize].push(face_id as u32);
            }
        }
        Topology {
            vert_edges,
            edge_faces,
        }
    }

    /// Incident edge ids of a vertex, ascending (creation order).
    pub(in crate::repair) fn vert_edges(&self, vertex: u32) -> &[u32] {
        &self.vert_edges[vertex as usize]
    }

    /// Incident face ids of an edge, ascending.
    pub(in crate::repair) fn edge_faces(&self, edge: u32) -> &[u32] {
        &self.edge_faces[edge as usize]
    }

    /// Number of faces using an edge.
    pub(in crate::repair) fn face_use(&self, edge: u32) -> usize {
        self.edge_faces[edge as usize].len()
    }
}

/// One boundary loop: boundary edges chained by the greedy walk
/// (see [`boundary_loops`]), in chain order.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundaryLoop {
    /// Edge ids in chain order.
    pub edges: Vec<u32>,
}

impl BoundaryLoop {
    /// The loop's edges as undirected endpoint pairs `(min, max)`,
    /// in chain order.
    pub fn edge_pairs(&self, mesh: &PolyMesh) -> Vec<(u32, u32)> {
        self.edges
            .iter()
            .map(|&e| {
                let [a, b] = mesh.edge_ends(e);
                edge_key(a, b)
            })
            .collect()
    }

    /// The loop's distinct vertices, ascending.
    pub fn vertices(&self, mesh: &PolyMesh) -> Vec<u32> {
        let mut verts: Vec<u32> = Vec::new();
        for &e in &self.edges {
            let [a, b] = mesh.edge_ends(e);
            verts.push(a);
            verts.push(b);
        }
        verts.sort_unstable();
        verts.dedup();
        verts
    }
}

/// Chain a mesh's boundary edges into loops.
///
/// The walk is the original's, step for step: incidence lists are
/// built by scanning the boundary edges in edge index order; each
/// unvisited boundary edge starts a loop; from the current edge,
/// the walk repeatedly takes the first unvisited boundary edge
/// sharing either endpoint — endpoints scanned in the current
/// edge's stored order, candidates in incidence-list order — and
/// stops when no candidate remains. A "loop" is therefore a chain:
/// on junction networks (a vertex incident to more than two
/// boundary edges) chains need not be cycles, and the fill
/// operators refuse them per-loop.
pub fn boundary_loops(mesh: &PolyMesh) -> Vec<BoundaryLoop> {
    let topo = Topology::build(mesh);
    let boundary: Vec<u32> = (0..mesh.edges.len() as u32)
        .filter(|&e| topo.face_use(e) != 2)
        .collect();
    chain_loops(mesh, &boundary)
}

/// The greedy chain walk over an explicit boundary-edge set
/// (shared by the fill operators' selection-scoped variants).
pub(in crate::repair) fn chain_loops(mesh: &PolyMesh, boundary: &[u32]) -> Vec<BoundaryLoop> {
    // Incidence: vertex -> boundary edges, in boundary scan order.
    let mut vert_to_edges: HashMap<u32, Vec<u32>> = HashMap::new();
    for &e in boundary {
        let [a, b] = mesh.edge_ends(e);
        vert_to_edges.entry(a).or_default().push(e);
        vert_to_edges.entry(b).or_default().push(e);
    }
    let mut visited: Vec<bool> = vec![false; mesh.edges.len()];
    let mut loops: Vec<BoundaryLoop> = Vec::new();
    for &start in boundary {
        if visited[start as usize] {
            continue;
        }
        let mut chain: Vec<u32> = vec![start];
        visited[start as usize] = true;
        let mut current = start;
        loop {
            let [a, b] = mesh.edge_ends(current);
            let mut next: Option<u32> = None;
            for v in [a, b] {
                if let Some(cands) = vert_to_edges.get(&v) {
                    for &cand in cands {
                        if cand != current && !visited[cand as usize] {
                            next = Some(cand);
                            break;
                        }
                    }
                }
                if next.is_some() {
                    break;
                }
            }
            match next {
                Some(e) => {
                    chain.push(e);
                    visited[e as usize] = true;
                    current = e;
                }
                None => break,
            }
        }
        loops.push(BoundaryLoop { edges: chain });
    }
    loops
}

/// Which loops `detect_hole` targets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HoleTarget {
    /// All loops, subject to the radius / single-hole filters.
    All,
    /// Only the loop at this index in the size-descending order.
    Index(usize),
}

/// `detect_hole` parameters (the original operator's properties).
#[derive(Debug, Clone, Copy)]
pub struct DetectRequest {
    /// Target mode.
    pub target: HoleTarget,
    /// `All` mode only: number of holes to keep (`0` disables the
    /// filter, keeping every loop); ignored in single-hole mode
    /// beyond choosing the index, and in `Index` mode entirely.
    pub radius: u32,
    /// `All` mode only: keep only the single loop at
    /// `clamp(radius - 1)` in the size-descending order.
    pub single_hole_mode: bool,
}

impl Default for DetectRequest {
    fn default() -> Self {
        DetectRequest {
            target: HoleTarget::All,
            radius: 1,
            single_hole_mode: false,
        }
    }
}

/// `detect_hole` result.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectReport {
    /// All detected loops in module (chain) order; each loop is
    /// its undirected edge pairs in chain order.
    pub loops: Vec<Vec<(u32, u32)>>,
    /// The loops sorted by edge count descending (stable: module
    /// order breaks ties).
    pub sorted_loops: Vec<Vec<(u32, u32)>>,
    /// The targeted loops' edges as undirected pairs, sorted —
    /// the selection the original operator would leave behind.
    pub selected: Vec<(u32, u32)>,
}

/// Detect boundary loops and compute the targeted selection.
///
/// Loops are sorted by edge count descending (stable). In `All`
/// mode with `radius > 0`: single-hole mode keeps only loop
/// `clamp(radius - 1)`; otherwise the first `min(radius, count)`
/// loops are kept. In `Index` mode the radius filter does not
/// apply; an out-of-range index is a typed refusal. A mesh with
/// no boundary edges yields an empty report, not an error.
pub fn detect_hole(mesh: &PolyMesh, request: &DetectRequest) -> Result<DetectReport, RepairError> {
    let loops = boundary_loops(mesh);
    let mut sorted: Vec<&BoundaryLoop> = loops.iter().collect();
    sorted.sort_by_key(|lp| std::cmp::Reverse(lp.edges.len()));
    let chosen: Vec<&BoundaryLoop> = match request.target {
        HoleTarget::All => {
            if request.radius > 0 && !sorted.is_empty() {
                if request.single_hole_mode {
                    let idx = (request.radius as usize - 1).min(sorted.len() - 1);
                    vec![sorted[idx]]
                } else {
                    let keep = (request.radius as usize).min(sorted.len());
                    sorted[..keep].to_vec()
                }
            } else {
                sorted.clone()
            }
        }
        HoleTarget::Index(index) => {
            if index >= sorted.len() {
                return Err(RepairError::HoleIndexOutOfRange {
                    index,
                    loop_count: sorted.len(),
                });
            }
            vec![sorted[index]]
        }
    };
    let mut selected: Vec<(u32, u32)> = Vec::new();
    for lp in &chosen {
        selected.extend(lp.edge_pairs(mesh));
    }
    selected.sort_unstable();
    selected.dedup();
    Ok(DetectReport {
        loops: loops.iter().map(|lp| lp.edge_pairs(mesh)).collect(),
        sorted_loops: sorted.iter().map(|lp| lp.edge_pairs(mesh)).collect(),
        selected,
    })
}

/// `snap_vertex` result.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapReport {
    /// Vertices whose position changed, ascending.
    pub adjusted: Vec<u32>,
}

/// Snap selected vertices pairwise to their midpoints, without
/// merging.
///
/// Pairs are taken in ascending index order over the selected
/// set; for each pair `(i, j)` with `i` before `j`, if the
/// *current* distance (after any earlier pair's moves) is
/// strictly below `threshold`, both vertices move to their
/// midpoint. Later pairs see updated positions.
pub fn snap_vertex(
    mesh: &mut PolyMesh,
    selected_verts: &[u32],
    threshold: f64,
) -> Result<SnapReport, RepairError> {
    let mut selected: Vec<u32> = selected_verts.to_vec();
    selected.sort_unstable();
    selected.dedup();
    for &v in &selected {
        if v as usize >= mesh.verts.len() {
            return Err(RepairError::UnknownVertex { vertex: v });
        }
    }
    let mut adjusted: Vec<bool> = vec![false; mesh.verts.len()];
    for i in 0..selected.len() {
        for j in (i + 1)..selected.len() {
            let (a, b) = (selected[i], selected[j]);
            let pa = mesh.verts[a as usize];
            let pb = mesh.verts[b as usize];
            if vec_len(vec_sub(pb, pa)) < threshold {
                let mid = vec_scale(vec_add(pa, pb), 0.5);
                mesh.verts[a as usize] = mid;
                mesh.verts[b as usize] = mid;
                adjusted[a as usize] = true;
                adjusted[b as usize] = true;
            }
        }
    }
    Ok(SnapReport {
        adjusted: (0..mesh.verts.len() as u32)
            .filter(|&v| adjusted[v as usize])
            .collect(),
    })
}

// ---------------------------------------------------------------------------
// Vector helpers (repair-internal). Positions are `[f64; 3]`.
// ---------------------------------------------------------------------------

pub(in crate::repair) fn vec_sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(in crate::repair) fn vec_add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(in crate::repair) fn vec_scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub(in crate::repair) fn vec_dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(in crate::repair) fn vec_cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(in crate::repair) fn vec_len(a: [f64; 3]) -> f64 {
    vec_dot(a, a).sqrt()
}

/// Angle between two vectors in `[0, π]`, mirroring mathutils'
/// `Vector.angle`: `None` when either vector has zero length
/// (mathutils raises there; callers treat it as a skip).
pub(in crate::repair) fn angle_between(a: [f64; 3], b: [f64; 3]) -> Option<f64> {
    let la = vec_len(a);
    let lb = vec_len(b);
    if la == 0.0 || lb == 0.0 {
        return None;
    }
    let cos = (vec_dot(a, b) / (la * lb)).clamp(-1.0, 1.0);
    Some(cos.acos())
}

/// Angle at `vertex` between the rays to `p` and `q`, mirroring
/// bmesh's `angle_v3v3v3` (zero-length rays yield π/2 through the
/// zero-normalize path, never an error).
pub(in crate::repair) fn corner_angle(p: [f64; 3], vertex: [f64; 3], q: [f64; 3]) -> f64 {
    let a = vec_sub(p, vertex);
    let b = vec_sub(q, vertex);
    let la = vec_len(a);
    let lb = vec_len(b);
    if la == 0.0 || lb == 0.0 {
        return std::f64::consts::FRAC_PI_2;
    }
    let cos = (vec_dot(a, b) / (la * lb)).clamp(-1.0, 1.0);
    cos.acos()
}

/// Newell normal of a polygon (not normalized; zero for a
/// degenerate polygon).
pub(in crate::repair) fn newell_normal(positions: &[[f64; 3]], cycle: &[u32]) -> [f64; 3] {
    let mut n = [0.0; 3];
    let m = cycle.len();
    for i in 0..m {
        let p = positions[cycle[i] as usize];
        let q = positions[cycle[(i + 1) % m] as usize];
        n[0] += (p[1] - q[1]) * (p[2] + q[2]);
        n[1] += (p[2] - q[2]) * (p[0] + q[0]);
        n[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    n
}
