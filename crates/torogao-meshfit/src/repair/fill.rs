//! Hole filling: `fill_mesh`, `fill_shape`, and their
//! selection-scoped variants.
//!
//! Both operators walk the mesh's boundary loops and fill each
//! loop independently. `fill_mesh` triangulates the loop cycle
//! directly; `fill_shape` first creates the loop polygon and then
//! Laplacian-smooths the loop's vertices (factor 1.0) over their
//! edge-neighbourhood in the post-fill mesh — the smoothing runs
//! even for a loop whose fill produced nothing, as in the
//! original.
//!
//! Fill orientation: the loop's vertex cycle is derived from the
//! adjacent faces' winding (each boundary edge is traversed by
//! its single adjacent face in one direction; the fill traverses
//! it in the other), so fills close a manifold consistently and
//! signed-volume parity is meaningful. Where no face constraint
//! exists (wire-edge loops), the cycle falls back to a
//! deterministic adjacency walk.
//!
//! Scope: parity is claimed for simple-cycle loops. A loop that
//! is not a simple cycle (junction networks) is refused per-loop
//! and reported in the outcome list; the remaining loops still
//! process, mirroring the original's count-and-continue shape.

use super::{
    BoundaryLoop, PolyMesh, RepairError, Topology, angle_between, boundary_loops, chain_loops,
    newell_normal, vec_add, vec_scale, vec_sub,
};
use std::collections::HashMap;

/// Why one loop was not filled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalReason {
    /// The chained loop is not a simple cycle (a vertex with
    /// loop-degree other than 2, or a chain shorter than 3 edges).
    NotSimpleCycle,
}

/// Per-loop fill outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopOutcome {
    /// The loop was filled; this many faces were added.
    Filled {
        /// Faces added for this loop.
        added_faces: usize,
    },
    /// The loop was refused; no faces were added for it.
    Refused {
        /// Why the loop was refused.
        reason: RefusalReason,
    },
}

/// Fill report shared by the four fill operators.
#[derive(Debug, Clone, PartialEq)]
pub struct FillReport {
    /// Loops the operator walked (filled or refused).
    pub loops_processed: usize,
    /// One outcome per processed loop, in module loop order.
    pub outcomes: Vec<LoopOutcome>,
}

/// `fill_shape`-family report: the fill report plus smoothing.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeReport {
    /// The fill outcomes.
    pub fill: FillReport,
    /// Distinct vertices moved by the smoothing pass.
    pub smoothed_vertices: usize,
}

/// Which fill strategy a pass applies per loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FillKind {
    /// Triangulate the loop cycle directly.
    TriangleFirst,
    /// Create the loop polygon, then triangulate it.
    HolesFirst,
}

/// Fill every boundary loop by triangulation.
pub fn fill_mesh(mesh: &mut PolyMesh) -> FillReport {
    let loops = boundary_loops(mesh);
    let (outcomes, _) = fill_loops(mesh, &loops, FillKind::TriangleFirst, false);
    FillReport {
        loops_processed: loops.len(),
        outcomes,
    }
}

/// Fill every boundary loop (polygon + triangulation), then
/// Laplacian-smooth each loop's vertices at factor 1.0.
pub fn fill_shape(mesh: &mut PolyMesh) -> ShapeReport {
    let loops = boundary_loops(mesh);
    let (outcomes, smoothed) = fill_loops(mesh, &loops, FillKind::HolesFirst, true);
    ShapeReport {
        fill: FillReport {
            loops_processed: loops.len(),
            outcomes,
        },
        smoothed_vertices: smoothed,
    }
}

/// `fill_mesh` restricted to loops chained from boundary edges
/// whose both endpoints are selected. Partial selection chains
/// partial chains, as in the original.
pub fn fill_mesh_select(
    mesh: &mut PolyMesh,
    selected_verts: &[u32],
) -> Result<FillReport, RepairError> {
    let loops = selected_loops(mesh, selected_verts)?;
    let (outcomes, _) = fill_loops(mesh, &loops, FillKind::TriangleFirst, false);
    Ok(FillReport {
        loops_processed: loops.len(),
        outcomes,
    })
}

/// `fill_shape` restricted to loops chained from boundary edges
/// whose both endpoints are selected.
pub fn fill_shape_select(
    mesh: &mut PolyMesh,
    selected_verts: &[u32],
) -> Result<ShapeReport, RepairError> {
    let loops = selected_loops(mesh, selected_verts)?;
    let (outcomes, smoothed) = fill_loops(mesh, &loops, FillKind::HolesFirst, true);
    Ok(ShapeReport {
        fill: FillReport {
            loops_processed: loops.len(),
            outcomes,
        },
        smoothed_vertices: smoothed,
    })
}

/// Loops chained from the boundary edges fully inside the
/// selection (the select variants' loop source).
fn selected_loops(
    mesh: &PolyMesh,
    selected_verts: &[u32],
) -> Result<Vec<BoundaryLoop>, RepairError> {
    let mut selected: Vec<u32> = selected_verts.to_vec();
    selected.sort_unstable();
    selected.dedup();
    for &v in &selected {
        if v as usize >= mesh.vertex_count() {
            return Err(RepairError::UnknownVertex { vertex: v });
        }
    }
    let in_selection = |v: u32| selected.binary_search(&v).is_ok();
    let topo = Topology::build(mesh);
    let boundary: Vec<u32> = (0..mesh.edge_count() as u32)
        .filter(|&e| {
            if topo.face_use(e) == 2 {
                return false;
            }
            let [a, b] = mesh.edge_ends(e);
            in_selection(a) && in_selection(b)
        })
        .collect();
    Ok(chain_loops(mesh, &boundary))
}

/// The shared fill pass. Returns per-loop outcomes and the count
/// of distinct smoothed vertices (0 unless `smooth`).
fn fill_loops(
    mesh: &mut PolyMesh,
    loops: &[BoundaryLoop],
    kind: FillKind,
    smooth: bool,
) -> (Vec<LoopOutcome>, usize) {
    let mut outcomes: Vec<LoopOutcome> = Vec::with_capacity(loops.len());
    let mut smoothed: Vec<u32> = Vec::new();
    for lp in loops {
        let outcome = match oriented_cycle(mesh, lp) {
            None => LoopOutcome::Refused {
                reason: RefusalReason::NotSimpleCycle,
            },
            Some(cycle) => {
                let added = match kind {
                    FillKind::TriangleFirst => {
                        let tris = triangulate_cycle(mesh, &cycle);
                        let mut added = 0usize;
                        for tri in tris {
                            mesh.add_face(tri.to_vec());
                            added += 1;
                        }
                        added
                    }
                    FillKind::HolesFirst => {
                        let ngon = mesh.add_face(cycle.clone());
                        triangulate_face(mesh, ngon)
                    }
                };
                LoopOutcome::Filled { added_faces: added }
            }
        };
        outcomes.push(outcome);
        if smooth {
            // The original smooths the loop's vertices whether or
            // not the fill produced faces.
            let verts = lp.vertices(mesh);
            smooth_vertex_set(mesh, &verts, 1.0);
            for v in verts {
                if !smoothed.contains(&v) {
                    smoothed.push(v);
                }
            }
        }
    }
    (outcomes, smoothed.len())
}

/// Derive a loop's vertex cycle (winding order) for filling.
///
/// Returns `None` when the chain is not a simple cycle. When
/// every loop edge has exactly one adjacent face, the cycle is
/// built from the faces' winding constraints (the fill traverses
/// each boundary edge opposite to its adjacent face); any
/// inconsistency falls back to a deterministic adjacency walk.
pub(in crate::repair) fn oriented_cycle(mesh: &PolyMesh, lp: &BoundaryLoop) -> Option<Vec<u32>> {
    if lp.edges.len() < 3 {
        return None;
    }
    // Loop-degree check: every touched vertex must be incident to
    // exactly 2 loop edges, and the vertex count must equal the
    // edge count.
    let mut degree: HashMap<u32, u32> = HashMap::new();
    for &e in &lp.edges {
        let [a, b] = mesh.edge_ends(e);
        *degree.entry(a).or_insert(0) += 1;
        *degree.entry(b).or_insert(0) += 1;
    }
    if degree.len() != lp.edges.len() || degree.values().any(|&d| d != 2) {
        return None;
    }
    let topo = Topology::build(mesh);
    let constrained = lp.edges.iter().all(|&e| topo.edge_faces(e).len() == 1);
    if constrained {
        if let Some(cycle) = cycle_from_face_winding(mesh, &topo, lp) {
            return Some(cycle);
        }
    }
    cycle_from_adjacency(mesh, lp)
}

/// Cycle from adjacent-face winding: for a boundary edge stored
/// `(a, b)` whose single adjacent face traverses it `x -> y`, the
/// fill cycle traverses it `y -> x`. The successor map must form
/// one cycle over all loop vertices.
fn cycle_from_face_winding(
    mesh: &PolyMesh,
    topo: &Topology,
    lp: &BoundaryLoop,
) -> Option<Vec<u32>> {
    let mut succ: HashMap<u32, u32> = HashMap::new();
    for &e in &lp.edges {
        let face_id = topo.edge_faces(e)[0];
        let face = &mesh.faces()[face_id as usize];
        let [a, b] = mesh.edge_ends(e);
        // The face's traversal direction over this edge.
        let n = face.len();
        let mut traversal: Option<(u32, u32)> = None;
        for i in 0..n {
            let (x, y) = (face[i], face[(i + 1) % n]);
            if (x == a && y == b) || (x == b && y == a) {
                traversal = Some((x, y));
                break;
            }
        }
        let (x, y) = traversal?;
        // Fill traverses opposite: y's successor is x. A second,
        // different successor for y means the adjacent faces
        // disagree on orientation — refuse the constraint build.
        match succ.insert(y, x) {
            Some(old) if old != x => return None,
            _ => {}
        }
    }
    // Walk the successor map from the smallest vertex id.
    let start = *succ.keys().min()?;
    let mut cycle: Vec<u32> = Vec::with_capacity(lp.edges.len());
    let mut cur = start;
    loop {
        cycle.push(cur);
        cur = *succ.get(&cur)?;
        if cur == start {
            break;
        }
        if cycle.len() > lp.edges.len() {
            return None;
        }
    }
    if cycle.len() == lp.edges.len() {
        Some(cycle)
    } else {
        None
    }
}

/// Cycle by adjacency walk: start from the first edge's stored
/// first endpoint and keep taking the other loop edge at each
/// vertex. Deterministic; used where face winding cannot orient
/// the loop.
fn cycle_from_adjacency(mesh: &PolyMesh, lp: &BoundaryLoop) -> Option<Vec<u32>> {
    let mut at_vertex: HashMap<u32, Vec<u32>> = HashMap::new();
    for &e in &lp.edges {
        let [a, b] = mesh.edge_ends(e);
        at_vertex.entry(a).or_default().push(e);
        at_vertex.entry(b).or_default().push(e);
    }
    let first = lp.edges[0];
    let start = mesh.edge_ends(first)[0];
    let mut cycle: Vec<u32> = vec![start];
    let mut prev_edge = first;
    let mut cur = mesh.edge_ends(first)[1];
    cycle.push(cur);
    while cur != start {
        let cands = at_vertex.get(&cur)?;
        let next_edge = cands.iter().copied().find(|&e| e != prev_edge)?;
        let [a, b] = mesh.edge_ends(next_edge);
        let next_vert = if a == cur { b } else { a };
        prev_edge = next_edge;
        cur = next_vert;
        if cur != start {
            cycle.push(cur);
        }
        if cycle.len() > lp.edges.len() {
            return None;
        }
    }
    if cycle.len() == lp.edges.len() {
        Some(cycle)
    } else {
        None
    }
}

/// Triangulate one face in place: the face slot takes the first
/// triangle, the rest append. Returns the triangle count.
///
/// The scan starts at the face's last vertex: the original's
/// holes-fill creates the polygon from the loop's edge walk, and
/// its triangulation scans from that walk's end — the rotation
/// is what makes the diagonal set (and therefore the smoothing
/// neighbourhoods downstream of it) match.
fn triangulate_face(mesh: &mut PolyMesh, face_id: u32) -> usize {
    let cycle = mesh.faces()[face_id as usize].clone();
    if cycle.len() < 3 {
        return 0;
    }
    if cycle.len() == 3 {
        return 1;
    }
    let tris = triangulate_cycle_scan(mesh, &cycle, cycle.len() - 1);
    if tris.is_empty() {
        return 0;
    }
    mesh.replace_face(face_id, tris[0].to_vec());
    for tri in &tris[1..] {
        mesh.add_face(tri.to_vec());
    }
    tris.len()
}

/// Above this polygon size the beauty scan (quadratic per clip)
/// gives way to first-ear clipping, bounding the total work.
const BEAUTY_SCAN_MAX: usize = 256;

/// Deterministic beauty ear-clipping triangulation of a simple
/// polygon cycle, preserving the cycle's winding — the shape of
/// Blender's `polyfill_2d_beauty`, which both fill paths use
/// (triangle_fill with beauty on, and the triangulate op's
/// beauty ngon method). The polygon is projected onto the plane
/// of its Newell normal (dropping the dominant axis, cyclic axis
/// order). Each round clips the valid ear whose created diagonal
/// is shortest (projected length); ties go to the earliest ear
/// in scan order, and the scan restarts after every clip. A
/// corner is a valid ear when it is convex (collinear corners
/// clip only when no remaining vertex lies strictly inside the
/// corner's segment) and no other remaining vertex lies inside
/// the ear triangle.
pub(in crate::repair) fn triangulate_cycle(mesh: &PolyMesh, cycle: &[u32]) -> Vec<[u32; 3]> {
    triangulate_cycle_scan(mesh, cycle, 0)
}

/// [`triangulate_cycle`] with the scan rotated to start at
/// `cycle[scan_start]` (the geometry is unchanged).
fn triangulate_cycle_scan(mesh: &PolyMesh, cycle: &[u32], scan_start: usize) -> Vec<[u32; 3]> {
    let n = cycle.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[cycle[0], cycle[1], cycle[2]]];
    }
    let ring: Vec<u32> = (0..n).map(|i| cycle[(scan_start + i) % n]).collect();
    let positions = mesh.positions();
    let normal = newell_normal(positions, &ring);
    let drop = dominant_axis(normal);
    let pts: Vec<(f64, f64)> = ring
        .iter()
        .map(|&v| project(positions[v as usize], drop))
        .collect();
    let area2 = signed_area2(&pts);
    if area2 == 0.0 {
        // Degenerate projection (zero-area polygon): fall back to
        // a fan so callers still get full coverage.
        return (1..n - 1)
            .map(|i| [ring[0], ring[i], ring[i + 1]])
            .collect();
    }
    let sign = area2.signum();
    let beauty = n <= BEAUTY_SCAN_MAX;
    let mut remaining: Vec<usize> = (0..n).collect();
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(n - 2);
    while remaining.len() > 3 {
        let m = remaining.len();
        let mut best: Option<(f64, usize)> = None;
        for idx in 0..m {
            let ia = remaining[(idx + m - 1) % m];
            let ib = remaining[idx];
            let ic = remaining[(idx + 1) % m];
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            let cross = cross2(sub2(b, a), sub2(c, b));
            if cross * sign < 0.0 {
                continue; // reflex corner
            }
            if cross == 0.0 {
                // Collinear corner: clip only if no remaining
                // vertex lies strictly between a and c.
                let blocked = remaining
                    .iter()
                    .any(|&r| r != ia && r != ib && r != ic && on_segment_open(pts[r], a, c));
                if blocked {
                    continue;
                }
            } else {
                // Strictly convex: no other remaining vertex may
                // lie inside the ear triangle.
                let blocked = remaining.iter().any(|&r| {
                    r != ia && r != ib && r != ic && point_in_triangle(pts[r], a, b, c, sign)
                });
                if blocked {
                    continue;
                }
            }
            if !beauty {
                best = Some((0.0, idx));
                break;
            }
            let d = sub2(c, a);
            let diag2 = d.0 * d.0 + d.1 * d.1;
            if best.is_none_or(|(bd, _)| diag2 < bd) {
                best = Some((diag2, idx));
            }
        }
        match best {
            Some((_, idx)) => {
                let ia = remaining[(idx + m - 1) % m];
                let ib = remaining[idx];
                let ic = remaining[(idx + 1) % m];
                tris.push([ring[ia], ring[ib], ring[ic]]);
                remaining.remove(idx);
            }
            None => {
                // No valid ear in a full scan (numeric edge
                // case): fail safe with a fan over what remains
                // rather than spinning.
                for i in 1..remaining.len() - 1 {
                    tris.push([
                        ring[remaining[0]],
                        ring[remaining[i]],
                        ring[remaining[i + 1]],
                    ]);
                }
                return tris;
            }
        }
    }
    if remaining.len() == 3 {
        tris.push([ring[remaining[0]], ring[remaining[1]], ring[remaining[2]]]);
    }
    tris
}

/// Index of the largest-magnitude component of `v`.
fn dominant_axis(v: [f64; 3]) -> usize {
    let mut best = 0usize;
    for i in 1..3 {
        if v[i].abs() > v[best].abs() {
            best = i;
        }
    }
    best
}

/// Project a point by dropping `axis`, keeping the remaining two
/// axes in cyclic order (orientation-preserving).
fn project(p: [f64; 3], axis: usize) -> (f64, f64) {
    match axis {
        0 => (p[1], p[2]),
        1 => (p[2], p[0]),
        _ => (p[0], p[1]),
    }
}

fn sub2(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 - b.0, a.1 - b.1)
}

fn cross2(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

fn signed_area2(pts: &[(f64, f64)]) -> f64 {
    let mut sum = 0.0;
    for i in 0..pts.len() {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % pts.len()];
        sum += x1 * y2 - x2 * y1;
    }
    sum
}

/// Is `p` strictly between `a` and `c` on the segment (collinear
/// and strictly interior)?
fn on_segment_open(p: (f64, f64), a: (f64, f64), c: (f64, f64)) -> bool {
    if cross2(sub2(c, a), sub2(p, a)) != 0.0 {
        return false;
    }
    let d = sub2(c, a);
    let t = sub2(p, a);
    let along = d.0 * t.0 + d.1 * t.1;
    let len2 = d.0 * d.0 + d.1 * d.1;
    along > 0.0 && along < len2
}

/// Is `p` inside (or on) triangle `a b c`, given the polygon's
/// orientation `sign`?
fn point_in_triangle(
    p: (f64, f64),
    a: (f64, f64),
    b: (f64, f64),
    c: (f64, f64),
    sign: f64,
) -> bool {
    let d1 = cross2(sub2(b, a), sub2(p, a)) * sign;
    let d2 = cross2(sub2(c, b), sub2(p, b)) * sign;
    let d3 = cross2(sub2(a, c), sub2(p, c)) * sign;
    d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0
}

/// Laplacian smoothing of a vertex set at `factor`: every vertex
/// in the set moves toward the average of its edge-neighbours'
/// positions. The pass is simultaneous (all targets computed from
/// pre-pass positions, then applied), over the mesh's *current*
/// topology.
fn smooth_vertex_set(mesh: &mut PolyMesh, verts: &[u32], factor: f64) {
    let topo = Topology::build(mesh);
    let mut targets: Vec<(u32, [f64; 3])> = Vec::with_capacity(verts.len());
    for &v in verts {
        let mut neighbours: Vec<u32> = Vec::new();
        for &e in topo.vert_edges(v) {
            let [a, b] = mesh.edge_ends(e);
            neighbours.push(if a == v { b } else { a });
        }
        if neighbours.is_empty() {
            continue;
        }
        let mut sum = [0.0; 3];
        for &nb in &neighbours {
            sum = vec_add(sum, mesh.positions()[nb as usize]);
        }
        let avg = vec_scale(sum, 1.0 / neighbours.len() as f64);
        let cur = mesh.positions()[v as usize];
        let next = vec_add(cur, vec_scale(vec_sub(avg, cur), factor));
        targets.push((v, next));
    }
    for (v, pos) in targets {
        mesh.set_position(v, pos);
    }
}

/// Whether two direction vectors are collinear within tolerance
/// (used by quad propagation's convexity probe; re-exported here
/// for the sibling module).
pub(in crate::repair) fn directions_collinear(a: [f64; 3], b: [f64; 3]) -> bool {
    match angle_between(a, b) {
        None => false,
        Some(angle) => angle < 1e-6 || (std::f64::consts::PI - angle) < 1e-6,
    }
}
