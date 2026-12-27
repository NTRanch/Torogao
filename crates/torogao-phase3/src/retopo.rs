//! Retopo (SPEC §5, Step 3): a session over a source
//! document builds a target document by named
//! commands — patch placement, shrinkwrap projection,
//! patch extension, relaxation — and `commit` closes
//! the session, installing the target as a standalone
//! document if it passes the §8(b) shape checks.
//!
//! Determinism (SPEC §3.3 / §5): the closest-point
//! query is exact — faces are gathered through a
//! uniform grid by an expanding-radius search that
//! provably visits every face that could hold the
//! closest point (see `FaceGrid::candidates`), the
//! gathered faces are evaluated in ascending face
//! order, and a strictly-better distance is required
//! to replace the incumbent, so ties resolve to the
//! lowest face index exactly as SPEC §5 states.
//! Weight transfer is by the stated rule: a projected
//! vertex copies the skin weights of the source
//! vertex closest to its projected point (ties to the
//! lowest vertex index). Every transfer also records
//! provenance (`MeshDoc::donors`): the source vertex
//! each target vertex's weights were copied from, so
//! the committed document carries the transfer's
//! origin record and the A10.1 leak leg can judge the
//! transfer by origin rather than by position.

use crate::doc::{
    MESH_FORMAT, MeshDoc, MeshRefusal, boundary_loops, cross, edge_faces, face_area,
};
use crate::repair::overfull_edges;

/// `mesh.retopo.begin` payload: the source level
/// (default: the active level) and the target's name
/// (default: `<source>-retopo`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Begin {
    #[serde(default)]
    pub source_level: Option<u8>,
    #[serde(default)]
    pub name: Option<String>,
}

/// `mesh.retopo.quad_patch` payload: the patch grid
/// density. Defaults are the gate-(b) head shape:
/// 80 columns × 45 rows = 3,522 vertices, 3,440 quads
/// + 160 fan triangles (quad ratio 0.9556). With
/// `open` set, the patch is an open cols x rows quad
/// sheet (no poles, no wrap) — the shape
/// `quad_extend` grows from a boundary loop.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QuadPatch {
    #[serde(default = "default_cols")]
    pub cols: u32,
    #[serde(default = "default_rows")]
    pub rows: u32,
    #[serde(default)]
    pub open: bool,
}

fn default_cols() -> u32 {
    80
}

fn default_rows() -> u32 {
    45
}

/// `mesh.retopo.quad_extend` payload: rows to add.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QuadExtend {
    #[serde(default = "default_extend_rows")]
    pub rows: u32,
}

fn default_extend_rows() -> u32 {
    1
}

/// `mesh.retopo.relax` payload (§3.5 semantics plus
/// re-projection).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Relax {
    #[serde(default = "default_relax_iterations")]
    pub iterations: u32,
    #[serde(default = "default_relax_strength")]
    pub strength: f32,
}

fn default_relax_iterations() -> u32 {
    1
}

fn default_relax_strength() -> f32 {
    1.0
}

/// `mesh.retopo.commit` payload: the §8(b) shape
/// budgets. Defaults are the SPEC's head budgets:
/// at most 8,000 vertices, at least 0.95 quad ratio.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Commit {
    #[serde(default)]
    pub max_verts: Option<usize>,
    #[serde(default)]
    pub min_quad_ratio: Option<f32>,
}

/// The §8(b) head budgets of record (SPEC §5).
pub const HEAD_MAX_VERTS: usize = 8_000;
pub const HEAD_MIN_QUAD_RATIO: f32 = 0.95;

/// The patch vertex bound (bounded work).
pub const MAX_PATCH_VERTICES: usize = 100_000;

/// One retopo session: the source document (a clone
/// taken at `begin`; the session is insulated from
/// later stack edits) and the target under
/// construction. The target starts empty (zero
/// vertices); it is not a valid standalone document
/// until `commit`'s checks pass.
#[derive(Debug, Clone)]
pub struct RetopoSession {
    pub source: MeshDoc,
    pub target: MeshDoc,
}

/// The empty target a session starts with.
pub fn empty_target(name: &str) -> MeshDoc {
    MeshDoc {
        format: MESH_FORMAT.to_string(),
        name: name.to_string(),
        level: 0,
        positions: Vec::new(),
        faces: Vec::new(),
        uv: Vec::new(),
        uv_atlas: Vec::new(),
        mask: Vec::new(),
        weights: Vec::new(),
        seams: Vec::new(),
        donors: Vec::new(),
    }
}

// ----------------------------------------------------------------
// Closest point: exact, deterministic (SPEC §5).

/// Closest point on a triangle to `p`, with its
/// squared distance (Ericson's region algorithm;
/// arithmetic in f32, in the stated order).
fn closest_on_triangle(
    p: [f32; 3],
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
) -> ([f32; 3], f32) {
    let sub = |x: [f32; 3], y: [f32; 3]| [x[0] - y[0], x[1] - y[1], x[2] - y[2]];
    let dot = |x: [f32; 3], y: [f32; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, dot(ap, ap));
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, dot(bp, bp));
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = [
            a[0] + ab[0] * v,
            a[1] + ab[1] * v,
            a[2] + ab[2] * v,
        ];
        let d = sub(p, q);
        return (q, dot(d, d));
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, dot(cp, cp));
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = [
            a[0] + ac[0] * w,
            a[1] + ac[1] * w,
            a[2] + ac[2] * w,
        ];
        let d = sub(p, q);
        return (q, dot(d, d));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub(c, b);
        let q = [
            b[0] + bc[0] * w,
            b[1] + bc[1] * w,
            b[2] + bc[2] * w,
        ];
        let d = sub(p, q);
        return (q, dot(d, d));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    let d = sub(p, q);
    (q, dot(d, d))
}

/// A uniform grid over a source document's face AABBs.
/// Faces whose AABB spans too many cells are held in
/// an oversize list that every query evaluates.
struct FaceGrid {
    cell: f32,
    origin: [f32; 3],
    dims: [i32; 3],
    cells: Vec<Vec<u32>>,
    oversize: Vec<u32>,
}

impl FaceGrid {
    fn build(doc: &MeshDoc) -> FaceGrid {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &doc.positions {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        let diag = crate::doc::dist(min, max);
        let cell = if diag > 0.0 { diag / 64.0 } else { 1.0 };
        let dims = [
            (((max[0] - min[0]) / cell).ceil() as i32 + 1).max(1),
            (((max[1] - min[1]) / cell).ceil() as i32 + 1).max(1),
            (((max[2] - min[2]) / cell).ceil() as i32 + 1).max(1),
        ];
        let total = (dims[0] * dims[1] * dims[2]).max(1) as usize;
        let mut grid = FaceGrid {
            cell,
            origin: min,
            dims,
            cells: vec![Vec::new(); total],
            oversize: Vec::new(),
        };
        for (fi, face) in doc.faces.iter().enumerate() {
            let mut lo = [i32::MAX; 3];
            let mut hi = [i32::MIN; 3];
            for &idx in face {
                let c = grid.cell_of(doc.positions[idx as usize]);
                for i in 0..3 {
                    lo[i] = lo[i].min(c[i]);
                    hi[i] = hi[i].max(c[i]);
                }
            }
            let span = (hi[0] - lo[0] + 1) * (hi[1] - lo[1] + 1) * (hi[2] - lo[2] + 1);
            if span > 4096 {
                grid.oversize.push(fi as u32);
                continue;
            }
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        let idx = grid.index(x, y, z);
                        grid.cells[idx].push(fi as u32);
                    }
                }
            }
        }
        grid
    }

    fn cell_of(&self, p: [f32; 3]) -> [i32; 3] {
        [
            ((p[0] - self.origin[0]) / self.cell).floor() as i32,
            ((p[1] - self.origin[1]) / self.cell).floor() as i32,
            ((p[2] - self.origin[2]) / self.cell).floor() as i32,
        ]
    }

    fn index(&self, x: i32, y: i32, z: i32) -> usize {
        let x = x.clamp(0, self.dims[0] - 1) as usize;
        let y = y.clamp(0, self.dims[1] - 1) as usize;
        let z = z.clamp(0, self.dims[2] - 1) as usize;
        (x * self.dims[1] as usize + y) * self.dims[2] as usize + z
    }

    /// The candidate faces for a closest-point query
    /// at `p`, sorted into ascending face order. The
    /// search radius doubles from one cell until it
    /// reaches a found best distance; at that point
    /// every face whose AABB intersects the sphere of
    /// that radius around `p` has been gathered — and
    /// any face holding a point closer than the best
    /// has such an AABB (its closest point lies in
    /// both the face's AABB and the sphere), so no
    /// ungathered face can beat the incumbent. The
    /// query is therefore exact, not approximate.
    fn candidates(&self, doc: &MeshDoc, p: [f32; 3], out: &mut Vec<u32>) {
        out.clear();
        out.extend_from_slice(&self.oversize);
        let mut radius = self.cell;
        let mut best_d2 = f32::INFINITY;
        loop {
            let lo = self.cell_of([p[0] - radius, p[1] - radius, p[2] - radius]);
            let hi = self.cell_of([p[0] + radius, p[1] + radius, p[2] + radius]);
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        if x < 0 || y < 0 || z < 0
                            || x >= self.dims[0] || y >= self.dims[1] || z >= self.dims[2]
                        {
                            continue;
                        }
                        out.extend_from_slice(&self.cells[self.index(x, y, z)]);
                    }
                }
            }
            out.sort_unstable();
            out.dedup();
            // Evaluate what this radius gathered; if
            // the radius covers the best distance, the
            // exactness argument above closes the
            // search.
            let mut local_best = best_d2;
            for &fi in out.iter() {
                let face = &doc.faces[fi as usize];
                for k in 1..face.len() - 1 {
                    let (_, d2) = closest_on_triangle(
                        p,
                        doc.positions[face[0] as usize],
                        doc.positions[face[k] as usize],
                        doc.positions[face[k + 1] as usize],
                    );
                    if d2 < local_best {
                        local_best = d2;
                    }
                }
            }
            best_d2 = local_best;
            if best_d2.is_finite() && radius * radius >= best_d2 {
                return;
            }
            if lo[0] <= 0 && lo[1] <= 0 && lo[2] <= 0
                && hi[0] >= self.dims[0] - 1
                && hi[1] >= self.dims[1] - 1
                && hi[2] >= self.dims[2] - 1
            {
                return; // the whole grid has been gathered
            }
            radius *= 2.0;
        }
    }
}

/// The closest point on the source's surface to `p`:
/// (point, face index). Faces are evaluated in
/// ascending order over their fan triangles in
/// recorded order; a strictly smaller squared
/// distance replaces the incumbent, so ties keep the
/// lowest face index (SPEC §5).
pub fn closest_point(
    doc: &MeshDoc,
    grid: &FaceGrid,
    scratch: &mut Vec<u32>,
    p: [f32; 3],
) -> ([f32; 3], u32) {
    grid.candidates(doc, p, scratch);
    let mut best: Option<([f32; 3], u32, f32)> = None;
    for &fi in scratch.iter() {
        let face = &doc.faces[fi as usize];
        for k in 1..face.len() - 1 {
            let (q, d2) = closest_on_triangle(
                p,
                doc.positions[face[0] as usize],
                doc.positions[face[k] as usize],
                doc.positions[face[k + 1] as usize],
            );
            let better = match &best {
                None => true,
                Some((_, _, bd2)) => d2 < *bd2,
            };
            if better {
                best = Some((q, fi, d2));
            }
        }
    }
    // The grid always gathers every face eventually,
    // so a source with at least one face always yields
    // a point. A faceless source is refused by the
    // caller before projecting.
    best.map(|(q, fi, _)| (q, fi))
        .unwrap_or((p, u32::MAX))
}

/// A uniform grid over the source's vertices, for the
/// weight-transfer closest-vertex query. Same
/// expanding-radius exactness argument as `FaceGrid`.
struct VertexGrid {
    cell: f32,
    origin: [f32; 3],
    cells: std::collections::HashMap<(i32, i32, i32), Vec<u32>>,
}

impl VertexGrid {
    fn build(doc: &MeshDoc) -> VertexGrid {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &doc.positions {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        let diag = crate::doc::dist(min, max);
        let cell = if diag > 0.0 { diag / 64.0 } else { 1.0 };
        let mut grid = VertexGrid {
            cell,
            origin: min,
            cells: std::collections::HashMap::new(),
        };
        for (i, p) in doc.positions.iter().enumerate() {
            let c = grid.cell_of(*p);
            grid.cells.entry(c).or_default().push(i as u32);
        }
        grid
    }

    fn cell_of(&self, p: [f32; 3]) -> (i32, i32, i32) {
        (
            ((p[0] - self.origin[0]) / self.cell).floor() as i32,
            ((p[1] - self.origin[1]) / self.cell).floor() as i32,
            ((p[2] - self.origin[2]) / self.cell).floor() as i32,
        )
    }

    /// The source vertex closest to `p`; ties resolve
    /// to the lowest vertex index (candidates are
    /// evaluated in ascending order, strictly-better
    /// replacement).
    fn closest(&self, doc: &MeshDoc, p: [f32; 3]) -> u32 {
        let mut candidates: Vec<u32> = Vec::new();
        let mut radius = self.cell;
        let mut best: Option<(u32, f32)> = None;
        loop {
            candidates.clear();
            let lo = self.cell_of([p[0] - radius, p[1] - radius, p[2] - radius]);
            let hi = self.cell_of([p[0] + radius, p[1] + radius, p[2] + radius]);
            for x in lo.0..=hi.0 {
                for y in lo.1..=hi.1 {
                    for z in lo.2..=hi.2 {
                        if let Some(list) = self.cells.get(&(x, y, z)) {
                            candidates.extend_from_slice(list);
                        }
                    }
                }
            }
            candidates.sort_unstable();
            candidates.dedup();
            for &vi in &candidates {
                let d = crate::doc::dist(doc.positions[vi as usize], p);
                let better = match &best {
                    None => true,
                    Some((_, bd)) => d < *bd,
                };
                if better {
                    best = Some((vi, d));
                }
            }
            if let Some((_, bd)) = best {
                if radius >= bd {
                    return best.unwrap().0;
                }
            }
            radius *= 2.0;
            if radius > self.cell * 1_000_000.0 {
                // Unreachable for a non-empty source:
                // the expanding sphere eventually covers
                // every vertex. Return the incumbent.
                return best.map(|(v, _)| v).unwrap_or(0);
            }
        }
    }
}

/// The projection context over one source document:
/// the face grid and vertex grid, built once per
/// command that projects.
pub struct Projector {
    faces: FaceGrid,
    vertices: VertexGrid,
    scratch: Vec<u32>,
}

impl Projector {
    pub fn new(source: &MeshDoc) -> Result<Projector, MeshRefusal> {
        if source.faces.is_empty() {
            return Err(MeshRefusal::new(
                "SourceHasNoFaces",
                "the retopo source carries no faces to project onto".to_string(),
            ));
        }
        Ok(Projector {
            faces: FaceGrid::build(source),
            vertices: VertexGrid::build(source),
            scratch: Vec::new(),
        })
    }

    /// Project one point: (surface point, source
    /// vertex whose weights the point inherits).
    pub fn project(&mut self, source: &MeshDoc, p: [f32; 3]) -> ([f32; 3], u32) {
        let (q, _) = closest_point(source, &self.faces, &mut self.scratch, p);
        let v = self.vertices.closest(source, q);
        (q, v)
    }
}

/// `mesh.retopo.project` (SPEC §5): every target
/// vertex moves to the closest point on the source
/// surface and copies the weights of the source
/// vertex closest to that point. Mask and UV are the
/// target's own and are not touched. Provenance: the
/// donor list is (re)built whole by this command —
/// projection defines the weight correspondence for
/// every target vertex, so every entry is the vertex
/// its weights were just copied from.
pub fn project_target(source: &MeshDoc, target: &MeshDoc) -> Result<MeshDoc, MeshRefusal> {
    let mut projector = Projector::new(source)?;
    let mut out = target.clone();
    out.donors = vec![crate::doc::NO_DONOR; out.positions.len()];
    for i in 0..out.positions.len() {
        let (q, v) = projector.project(source, out.positions[i]);
        out.positions[i] = q;
        out.weights[i] = source.weights[v as usize].clone();
        out.donors[i] = v;
    }
    collapse_degenerates(&mut out)?;
    Ok(out)
}

/// Merge vertex `drop` into vertex `keep`: faces are
/// re-indexed, a face's repeated indices dedupe in
/// order, faces falling below 3 indices drop, and the
/// dropped vertex leaves every per-vertex buffer.
fn collapse_edge(doc: &mut MeshDoc, keep: u32, drop: u32) {
    let mut faces: Vec<Vec<u32>> = Vec::with_capacity(doc.faces.len());
    for f in &doc.faces {
        let mut nf: Vec<u32> = Vec::with_capacity(f.len());
        for &v in f {
            let m = if v == drop { keep } else { v };
            if !nf.contains(&m) { nf.push(m); }
        }
        if nf.len() >= 3 { faces.push(nf); }
    }
    let remap = |v: u32| if v < drop { v } else { v - 1 };
    for f in &mut faces { for v in f.iter_mut() { *v = remap(*v); } }
    doc.positions.remove(drop as usize);
    doc.uv.remove(drop as usize);
    doc.mask.remove(drop as usize);
    doc.weights.remove(drop as usize);
    if !doc.donors.is_empty() {
        doc.donors.remove(drop as usize);
    }
    doc.faces = faces;
}

/// Post-projection cleanup. The closest-point
/// projection is many-to-one wherever a patch cell
/// covers a source feature smaller than the cell — a
/// convex vertex, a fingertip — so whole cells land on
/// one point and read as zero-area faces at commit
/// (180 of 20,480 on the full-body form). Contract
/// those faces away: take the first zero-area face in
/// index order and collapse one of its edges into the
/// lower vertex index — cluster-internal edges first,
/// then the shortest — until no zero-area face
/// remains. The collapses are
/// index-topological: two sheets that merely share a
/// position never merge — a position weld does merge
/// them and manufactures non-manifold edges instead
/// (measured: 627 on this body). Fails closed if a
/// zero-area face has no collapsible edge.
fn collapse_degenerates(doc: &mut MeshDoc) -> Result<(), MeshRefusal> {
    let dist = |a: [f32; 3], b: [f32; 3]| -> f32 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    };
    let mut collapses = 0usize;
    let max_collapses = doc.positions.len();
    loop {
        // Rebuilt every round: a collapse re-indexes
        // the whole document.
        let ef = edge_faces(doc);
        let degen: Vec<bool> = doc.faces.iter().map(|f| face_area(doc, f) == 0.0).collect();
        if !degen.iter().any(|&d| d) { break; }
        // Vertex neighbours (share a face), for the
        // link condition; and vertex -> incident faces,
        // for the cascade check.
        let mut nb: Vec<std::collections::BTreeSet<u32>> =
            (0..doc.positions.len()).map(|_| std::collections::BTreeSet::new()).collect();
        let mut vf: Vec<Vec<usize>> = vec![Vec::new(); doc.positions.len()];
        for (fi, f) in doc.faces.iter().enumerate() {
            for &v in f {
                vf[v as usize].push(fi);
                for &u in f {
                    if u != v { nb[v as usize].insert(u); }
                }
            }
        }
        // First zero-area face (index order) with an
        // edge that passes the link condition; the
        // face's edges are tried in preference order —
        // cluster-internal first, then shortest, ties
        // by the lowest vertex pair.
        let mut target: Option<(u32, u32)> = None;
        'faces: for (fi, f) in doc.faces.iter().enumerate() {
            if !degen[fi] { continue; }
            let mut cands: Vec<(bool, bool, u32, u32, u32)> = Vec::new();
            for k in 0..f.len() {
                let (a, b) = (f[k], f[(k + 1) % f.len()]);
                if a == b { continue; }
                let (lo, hi) = if a < b { (a, b) } else { (b, a) };
                let internal = ef.get(&(lo, hi)).map_or(false, |fs| {
                    fs.iter().any(|&g| (g as usize) != fi && degen[g as usize])
                });
                // Cascade check: would merging hi into
                // lo make any OTHER face of hi zero-area
                // (or drop it)? Prefer collapses that do
                // not — each cascade costs another vertex.
                let cascades = vf[hi as usize].iter().any(|&g| {
                    if g == fi || degen[g] { return false; }
                    let gf = &doc.faces[g];
                    let mut nf: Vec<u32> = Vec::with_capacity(gf.len());
                    for &v in gf {
                        let m = if v == hi { lo } else { v };
                        if !nf.contains(&m) { nf.push(m); }
                    }
                    if nf.len() < 3 { return true; }
                    face_area(doc, &nf) == 0.0
                });
                let d = dist(doc.positions[lo as usize], doc.positions[hi as usize]);
                cands.push((!internal, cascades, d.to_bits(), lo, hi));
            }
            cands.sort_unstable();
            cands.dedup();
            for &(_, _, _, lo, hi) in &cands {
                // Link condition: every common neighbour
                // of the endpoints must already share a
                // face with the edge itself; collapsing
                // past an outside common neighbour welds
                // two distinct edges into one and
                // manufactures a non-manifold edge.
                let mut mates: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
                if let Some(fs) = ef.get(&(lo, hi)) {
                    for &g in fs {
                        for &v in &doc.faces[g as usize] {
                            if v != lo && v != hi { mates.insert(v); }
                        }
                    }
                }
                let common = &nb[lo as usize] & &nb[hi as usize];
                if common.is_subset(&mates) {
                    target = Some((lo, hi));
                    break 'faces;
                }
            }
        }
        let Some((keep, drop)) = target else {
            return Err(MeshRefusal::new(
                "ProjectionUnclean",
                "no zero-area face has a link-safe collapsible edge".to_string(),
            ));
        };
        collapse_edge(doc, keep, drop);
        collapses += 1;
        if collapses > max_collapses {
            return Err(MeshRefusal::new(
                "ProjectionUnclean",
                "zero-area cleanup did not converge".to_string(),
            ));
        }
    }
    if collapses > 0 {
        doc.seams.clear();
        // Fail closed rather than emit a target with a
        // manufactured non-manifold edge.
        let ef = edge_faces(doc);
        let nonmanifold = ef.values().filter(|fs| fs.len() > 2).count();
        let degen = doc.faces.iter().filter(|f| face_area(doc, f) == 0.0).count();
        if degen > 0 || nonmanifold > 0 {
            return Err(MeshRefusal::new(
                "ProjectionUnclean",
                format!("cleanup left {degen} zero-area faces / {nonmanifold} non-manifold edges"),
            ));
        }
    }
    Ok(())
}

/// `mesh.retopo.quad_patch` (SPEC §5): a lat-long
/// quad grid fitted to the source's bounds — poles on
/// the bounds' Y axis, `rows` latitude bands, `cols`
/// columns — projected onto the source. UVs are the
/// grid's own (u = column fraction, v = band
/// fraction). Weights arrive by projection; the mask
/// starts at zero. The `open` form is a cols x rows
/// quad sheet laid across the bounds' front (the +Z
/// face of the bounds box), projected the same way.
pub fn quad_patch(
    source: &MeshDoc,
    name: &str,
    payload: &QuadPatch,
) -> Result<MeshDoc, MeshRefusal> {
    let (cols, rows) = (payload.cols, payload.rows);
    if payload.open {
        if cols < 2 || rows < 2 {
            return Err(MeshRefusal::new(
                "PatchTooSmall",
                format!("an open patch needs at least 2x2 vertices; {cols}x{rows} recorded"),
            ));
        }
        let total = cols as usize * rows as usize;
        if total > MAX_PATCH_VERTICES {
            return Err(MeshRefusal::new(
                "PatchTooLarge",
                format!(
                    "an open {cols}x{rows} patch has {total} vertices, above the bound of {MAX_PATCH_VERTICES}"
                ),
            ));
        }
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &source.positions {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        let mut positions: Vec<[f32; 3]> = Vec::with_capacity(total);
        let mut uv: Vec<[f32; 2]> = Vec::with_capacity(total);
        for r in 0..rows {
            let t = r as f32 / (rows - 1) as f32;
            for c in 0..cols {
                let s = c as f32 / (cols - 1) as f32;
                positions.push([
                    min[0] + (max[0] - min[0]) * s,
                    max[1] - (max[1] - min[1]) * t,
                    max[2],
                ]);
                uv.push([s, t]);
            }
        }
        let at = |r: u32, c: u32| -> u32 { r * cols + c };
        let mut faces: Vec<Vec<u32>> = Vec::new();
        for r in 0..rows - 1 {
            for c in 0..cols - 1 {
                faces.push(vec![
                    at(r, c),
                    at(r + 1, c),
                    at(r + 1, c + 1),
                    at(r, c + 1),
                ]);
            }
        }
        let n = positions.len();
        let doc = MeshDoc {
            format: MESH_FORMAT.to_string(),
            name: name.to_string(),
            level: 0,
            positions,
            faces,
            uv,
            uv_atlas: Vec::new(),
            mask: vec![0.0; n],
            weights: vec![Vec::new(); n],
            seams: Vec::new(),
            donors: Vec::new(),
        };
        return project_target(source, &doc);
    }
    if cols < 3 {
        return Err(MeshRefusal::new(
            "PatchTooNarrow",
            format!("a quad patch needs at least 3 columns; {cols} recorded"),
        ));
    }
    if rows < 2 {
        return Err(MeshRefusal::new(
            "PatchTooShort",
            format!("a quad patch needs at least 2 rows; {rows} recorded"),
        ));
    }
    let total = 2 + (rows as usize - 1) * cols as usize;
    if total > MAX_PATCH_VERTICES {
        return Err(MeshRefusal::new(
            "PatchTooLarge",
            format!(
                "a {cols}x{rows} patch has {total} vertices, above the bound of {MAX_PATCH_VERTICES}"
            ),
        ));
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in &source.positions {
        for i in 0..3 {
            min[i] = min[i].min(p[i]);
            max[i] = max[i].max(p[i]);
        }
    }
    let centre = [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
    ];
    let radii = [
        ((max[0] - min[0]) * 0.5).max(1e-6),
        ((max[1] - min[1]) * 0.5).max(1e-6),
        ((max[2] - min[2]) * 0.5).max(1e-6),
    ];
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(total);
    let mut uv: Vec<[f32; 2]> = Vec::with_capacity(total);
    // Top pole (index 0), then rings j = 1..rows-1,
    // then the bottom pole.
    positions.push([centre[0], centre[1] + radii[1], centre[2]]);
    uv.push([0.5, 0.0]);
    for j in 1..rows {
        let phi = std::f32::consts::PI * j as f32 / rows as f32;
        for i in 0..cols {
            let th = 2.0 * std::f32::consts::PI * i as f32 / cols as f32;
            positions.push([
                centre[0] + radii[0] * phi.sin() * th.cos(),
                centre[1] + radii[1] * phi.cos(),
                centre[2] + radii[2] * phi.sin() * th.sin(),
            ]);
            uv.push([i as f32 / cols as f32, j as f32 / rows as f32]);
        }
    }
    let bottom = positions.len() as u32;
    positions.push([centre[0], centre[1] - radii[1], centre[2]]);
    uv.push([0.5, 1.0]);
    let ring = |j: u32, i: u32| -> u32 { 1 + (j - 1) * cols + (i % cols) };
    let mut faces: Vec<Vec<u32>> = Vec::new();
    // Top fan: (pole, ring1[i+1], ring1[i]) — wound so
    // the fan normal points outward (verified against
    // the signed volume in the Step 3 tests).
    for i in 0..cols {
        faces.push(vec![0, ring(1, i + 1), ring(1, i)]);
    }
    // Quad bands between ring j and ring j+1:
    // (U_i, U_{i+1}, L_{i+1}, L_i).
    for j in 1..rows - 1 {
        for i in 0..cols {
            faces.push(vec![
                ring(j, i),
                ring(j, i + 1),
                ring(j + 1, i + 1),
                ring(j + 1, i),
            ]);
        }
    }
    // Bottom fan: (pole, ringLast[i], ringLast[i+1]).
    for i in 0..cols {
        faces.push(vec![bottom, ring(rows - 1, i), ring(rows - 1, i + 1)]);
    }
    let n = positions.len();
    let doc = MeshDoc {
        format: MESH_FORMAT.to_string(),
        name: name.to_string(),
        level: 0,
        positions,
        faces,
        uv,
        uv_atlas: Vec::new(),
        mask: vec![0.0; n],
        weights: vec![Vec::new(); n],
        seams: Vec::new(),
        donors: Vec::new(),
    };
    project_target(source, &doc)
}

/// `mesh.retopo.quad_extend` (SPEC §5): extend the
/// target's boundary loop — the loop containing the
/// lowest boundary vertex — by `rows` rows of quads.
/// The step direction at a boundary vertex `v` is
/// this tree's stated formula: with `t(v)` the
/// normalised sum of `v`'s two boundary-edge
/// directions (equivalently `next − prev` along the
/// loop) and `N(v)` the vertex normal, the outward
/// step is `e(v) = normalise(cross(N(v), t(v)))`,
/// flipped when it points back toward the loop
/// centroid (`e · (v − centroid) < 0`). The row's
/// step length is the loop's mean edge length; new
/// vertices are projected onto the source (and take
/// weights by the projection rule). New UVs
/// extrapolate the loop's UV step.
pub fn quad_extend(
    source: &MeshDoc,
    target: &MeshDoc,
    payload: &QuadExtend,
) -> Result<MeshDoc, MeshRefusal> {
    if payload.rows == 0 || payload.rows > 1024 {
        return Err(MeshRefusal::new(
            "InvalidExtendRows",
            format!(
                "quad_extend rows {} is outside 1..=1024",
                payload.rows
            ),
        ));
    }
    let mut projector = Projector::new(source)?;
    let mut out = target.clone();
    for _row in 0..payload.rows {
        let (loops, ambiguous) = boundary_loops(&out);
        if let Some(&v) = ambiguous.first() {
            return Err(MeshRefusal::new(
                "AmbiguousBoundary",
                format!(
                    "boundary vertex {v} does not have exactly two boundary edges; its loop cannot be chained deterministically"
                ),
            ));
        }
        let Some(lp) = loops.into_iter().next() else {
            return Err(MeshRefusal::new(
                "NoBoundaryLoop",
                "the retopo target has no boundary loop to extend".to_string(),
            ));
        };
        if out.positions.len() + lp.len() > crate::doc::MAX_VERTICES {
            return Err(MeshRefusal::new(
                "MeshTooLarge",
                "quad_extend would exceed the vertex bound".to_string(),
            ));
        }
        let normals = out.vertex_normals();
        let mut centroid = [0.0f32; 3];
        for &v in &lp {
            let p = out.positions[v as usize];
            centroid[0] += p[0];
            centroid[1] += p[1];
            centroid[2] += p[2];
        }
        let inv = 1.0 / lp.len() as f32;
        centroid = [centroid[0] * inv, centroid[1] * inv, centroid[2] * inv];
        let mut step = 0.0f32;
        for k in 0..lp.len() {
            let a = out.positions[lp[k] as usize];
            let b = out.positions[lp[(k + 1) % lp.len()] as usize];
            step += crate::doc::dist(a, b);
        }
        step *= inv;
        let base = out.positions.len() as u32;
        for (k, &v) in lp.iter().enumerate() {
            let prev = lp[(k + lp.len() - 1) % lp.len()];
            let next = lp[(k + 1) % lp.len()];
            let p = out.positions[v as usize];
            let pp = out.positions[prev as usize];
            let pn = out.positions[next as usize];
            let t = [pn[0] - pp[0], pn[1] - pp[1], pn[2] - pp[2]];
            let tl = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
            if tl == 0.0 {
                return Err(MeshRefusal::new(
                    "DegenerateBoundaryLoop",
                    format!("boundary vertex {v} has coincident loop neighbours"),
                ));
            }
            let t = [t[0] / tl, t[1] / tl, t[2] / tl];
            let n = normals[v as usize];
            if n == [0.0, 0.0, 0.0] {
                return Err(MeshRefusal::new(
                    "DegenerateBoundaryLoop",
                    format!("boundary vertex {v} has a zero normal"),
                ));
            }
            let mut e = cross(n, t);
            let el = (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
            if el == 0.0 {
                return Err(MeshRefusal::new(
                    "DegenerateBoundaryLoop",
                    format!("boundary vertex {v} has a normal parallel to its loop tangent"),
                ));
            }
            e = [e[0] / el, e[1] / el, e[2] / el];
            let outward = [
                p[0] - centroid[0],
                p[1] - centroid[1],
                p[2] - centroid[2],
            ];
            if e[0] * outward[0] + e[1] * outward[1] + e[2] * outward[2] < 0.0 {
                e = [-e[0], -e[1], -e[2]];
            }
            let raw = [
                p[0] + e[0] * step,
                p[1] + e[1] * step,
                p[2] + e[2] * step,
            ];
            let (q, sv) = projector.project(source, raw);
            out.positions.push(q);
            out.weights.push(source.weights[sv as usize].clone());
            if !out.donors.is_empty() {
                out.donors.push(sv);
            }
            out.mask.push(out.mask[v as usize]);
            let uv_prev = out.uv[prev as usize];
            let uv_here = out.uv[v as usize];
            out.uv.push([
                uv_here[0] + (uv_here[0] - uv_prev[0]),
                uv_here[1] + (uv_here[1] - uv_prev[1]),
            ]);
        }
        for k in 0..lp.len() {
            let a = lp[k];
            let b = lp[(k + 1) % lp.len()];
            let na = base + k as u32;
            let nb = base + ((k + 1) % lp.len()) as u32;
            // The existing face traverses the boundary
            // edge as (a -> b) (the loop's walk order);
            // the new quad traverses it oppositely.
            out.faces.push(vec![b, a, na, nb]);
        }
    }
    out.validate()?;
    Ok(out)
}

/// `mesh.retopo.relax` (SPEC §5): each iteration
/// moves every interior vertex toward its topological
/// neighbours' centroid by strength · 0.5 ·
/// (centroid − pos) (the §3.5 form at w = 1, read
/// from the pre-iteration state), then re-projects
/// every vertex's POSITION onto the source surface.
/// Boundary vertices are pinned during the centroid
/// step (they define the patch's extent) and still
/// re-projected.
///
/// Weights and donors are CARRIED through relax, not
/// re-derived: the weight correspondence is defined by
/// the projection commands (quad_patch, quad_extend,
/// project), and smoothing only redistributes vertices
/// on the surface. (Cure, 2026-12-26: re-deriving the
/// donor of every vertex from its drifted position at
/// every iteration churned the correspondence — around
/// a fast-varying weight band the closest-vertex rule
/// re-rolled its quantisation per iteration and the
/// transferred set's composition drifted off the
/// source's, which the source-relative A10.1
/// articulation leg charged at the spine (excess
/// +2.844 deg at -15 deg on the full-body chain; the
/// same chain with donors carried reads the patch
/// projection's own composition). A caller who wants
/// the correspondence re-derived after relaxing
/// issues `mesh.retopo.project`, which does exactly
/// that.
pub fn relax_target(
    source: &MeshDoc,
    target: &MeshDoc,
    payload: &Relax,
) -> Result<MeshDoc, MeshRefusal> {
    if payload.iterations == 0 || payload.iterations > 1000 {
        return Err(MeshRefusal::new(
            "InvalidRelaxIterations",
            format!(
                "relax iterations {} is outside 1..=1000",
                payload.iterations
            ),
        ));
    }
    if !payload.strength.is_finite() || !(0.0..=2.0).contains(&payload.strength) {
        return Err(MeshRefusal::new(
            "InvalidRelaxStrength",
            format!(
                "relax strength {} is outside [0, 2]",
                payload.strength
            ),
        ));
    }
    let mut out = target.clone();
    for _ in 0..payload.iterations {
        let (neighbours, _) = out.adjacency();
        let boundary: Vec<bool> = {
            let mut flags = vec![false; out.positions.len()];
            for ((a, b), faces) in edge_faces(&out) {
                if faces.len() == 1 {
                    flags[a as usize] = true;
                    flags[b as usize] = true;
                }
            }
            flags
        };
        let pre = out.positions.clone();
        for v in 0..out.positions.len() {
            if boundary[v] || neighbours[v].is_empty() {
                continue;
            }
            let mut centroid = [0.0f32; 3];
            for &nb in &neighbours[v] {
                let p = pre[nb as usize];
                centroid[0] += p[0];
                centroid[1] += p[1];
                centroid[2] += p[2];
            }
            let inv = 1.0 / neighbours[v].len() as f32;
            let p = pre[v];
            out.positions[v] = [
                p[0] + payload.strength * 0.5 * (centroid[0] * inv - p[0]),
                p[1] + payload.strength * 0.5 * (centroid[1] * inv - p[1]),
                p[2] + payload.strength * 0.5 * (centroid[2] * inv - p[2]),
            ];
        }
        // Re-project positions only; weights and
        // donors are carried (see the doc comment).
        let mut projector = Projector::new(source)?;
        for i in 0..out.positions.len() {
            let (q, _) = projector.project(source, out.positions[i]);
            out.positions[i] = q;
        }
    }
    // The inline re-projection above can land cells on
    // sub-cell features exactly as project_target's
    // can; the bench chain runs relax last before
    // commit, so the cleanup runs here too.
    collapse_degenerates(&mut out)?;
    Ok(out)
}

/// The §8(b) shape checks for `mesh.retopo.commit`,
/// as a list of failing checks (empty = the target
/// passes). Each entry names the check and the
/// measured value, so the commit refusal lists every
/// failing check (SPEC §5).
pub fn commit_checks(target: &MeshDoc, payload: &Commit) -> Vec<String> {
    let max_verts = payload.max_verts.unwrap_or(HEAD_MAX_VERTS);
    let min_quad = payload.min_quad_ratio.unwrap_or(HEAD_MIN_QUAD_RATIO);
    let mut failing: Vec<String> = Vec::new();
    if target.positions.is_empty() {
        failing.push("EmptyTarget: the retopo target has no vertices".to_string());
        return failing;
    }
    if let Err(r) = target.validate() {
        failing.push(format!("InvalidDocument: {r}"));
    }
    let overfull = overfull_edges(target);
    if !overfull.is_empty() {
        failing.push(format!(
            "NonManifoldEdges: {} edges carry more than two faces",
            overfull.len()
        ));
    }
    let degenerate = target
        .faces
        .iter()
        .filter(|f| face_area(target, f) == 0.0)
        .count();
    if degenerate > 0 {
        failing.push(format!(
            "DegenerateFaces: {degenerate} faces have zero area"
        ));
    }
    if target.positions.len() > max_verts {
        failing.push(format!(
            "VertexCountAbove: {} vertices exceed the budget of {max_verts}",
            target.positions.len()
        ));
    }
    let quads = target.faces.iter().filter(|f| f.len() == 4).count();
    let ratio = if target.faces.is_empty() {
        0.0
    } else {
        quads as f32 / target.faces.len() as f32
    };
    if ratio < min_quad {
        failing.push(format!(
            "QuadRatioBelow: quad ratio {ratio:.4} is below the budget of {min_quad}"
        ));
    }
    failing
}
