//! Boolean CSG (union / cut / intersect) over closed
//! triangle meshes, by BSP-tree clipping — the classical
//! construction (Thibault & Naylor's BSP solid modelling,
//! as standardised in the literature since): each solid's
//! triangles partition space in a BSP tree; clipping one
//! tree's polygons against the other, with orientation
//! inversions, composes the three ops. Implemented here
//! clean-room from that published algorithm, in f64, over
//! the ops module's welded/certified contracts.
//!
//! Contracts (in addition to [`crate::ops`]' shared ones):
//!
//! - **Certified inputs.** Both operands must pass B1
//!   certification after welding — a boolean over an open
//!   or self-intersecting solid is undefined, so it is
//!   refused, not approximated. Input winding is normalised
//!   to outward (signed-volume rule) before the trees are
//!   built.
//! - **Coplanarity is exact, not tolerated.** Operand
//!   coordinates are f32 values converted exactly to f64;
//!   faces that share a plane in the source share it here
//!   bit-for-bit, and the plane classifier's epsilon
//!   ([`PLANE_EPSILON_M`]) sits far below the smallest
//!   feature distance in authored geometry. A polygon whose
//!   plane coincides with a node's splits by orientation:
//!   same direction forward, opposite backward — the rule
//!   that makes coincident-face booleans (the bench's
//!   offset boxes share four planes) well-defined.
//! - **Budgets.** Polygon count and tree depth are capped
//!   ([`CSG_POLYGONS_MAX`], [`CSG_DEPTH_MAX`]); a run that
//!   would exceed either refuses rather than growing
//!   without bound.

use crate::error::{MeshfitError, Result};
use crate::geom::PrimitiveData;
use crate::ops::{
    add, cross, dot, ensure_outward, finish, scale, sub, to_work, unit, validate, weld, WorkMesh,
};

/// Plane-classification epsilon, metres of signed
/// distance. Far below any authored feature distance;
/// coplanar faces of f32-sourced geometry classify at
/// exactly zero.
pub const PLANE_EPSILON_M: f64 = 1e-9;
/// Largest polygon population a boolean may carry.
pub const CSG_POLYGONS_MAX: usize = 1_000_000;
/// Deepest BSP tree a boolean may build.
pub const CSG_DEPTH_MAX: usize = 256;
/// Output vertex snap grid, metres: split points computed
/// along different edges agree to ~1e-12, so a 1e-7 snap
/// reunites them before the exact weld.
const SNAP_GRID_M: f64 = 1e-7;

/// The three boolean operations. `Cut` is `a − b` (the
/// bench's W1 difference row: plate cut by cylinder).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BooleanOp {
    /// Everything in either solid.
    Union,
    /// Everything in the first solid and not the second.
    Cut,
    /// Everything in both solids.
    Intersect,
}

/// Run a boolean over two meshes. Both are welded,
/// certified, and outward-normalised first (see the
/// module contracts); the result is certified by
/// [`crate::ops::finish`] like every op output.
pub fn boolean(a: &PrimitiveData, b: &PrimitiveData, op: BooleanOp) -> Result<PrimitiveData> {
    let mut tree_a = Tree::from_primitive(a)?;
    let mut tree_b = Tree::from_primitive(b)?;
    // The classical clip/invert composition. `clip_to`
    // discards the parts of a tree's polygons that lie
    // inside the other tree; `invert` swaps inside and
    // outside. Each op is a fixed sequence of the two.
    match op {
        BooleanOp::Union => {
            tree_a.clip_to(&tree_b);
            tree_b.clip_to(&tree_a);
            tree_b.invert();
            tree_b.clip_to(&tree_a);
            tree_b.invert();
            tree_a.build(tree_b.all_polygons())?;
        }
        BooleanOp::Cut => {
            tree_a.invert();
            tree_a.clip_to(&tree_b);
            tree_b.clip_to(&tree_a);
            tree_b.invert();
            tree_b.clip_to(&tree_a);
            tree_b.invert();
            tree_a.build(tree_b.all_polygons())?;
            tree_a.invert();
        }
        BooleanOp::Intersect => {
            tree_a.invert();
            tree_b.clip_to(&tree_a);
            tree_b.invert();
            tree_a.clip_to(&tree_b);
            tree_b.clip_to(&tree_a);
            tree_a.build(tree_b.all_polygons())?;
            tree_a.invert();
        }
    }
    finish_polygons(tree_a.all_polygons())
}

/// A point in the BSP construction: a plane in
/// normal/distance form (`normal · x = distance`), unit
/// normal.
#[derive(Debug, Clone, Copy)]
struct Plane {
    normal: [f64; 3],
    distance: f64,
}

impl Plane {
    fn from_points(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> Option<Plane> {
        let normal = unit(cross(sub(b, a), sub(c, a)))?;
        Some(Plane {
            normal,
            distance: dot(normal, a),
        })
    }

    fn flip(&mut self) {
        self.normal = scale(self.normal, -1.0);
        self.distance = -self.distance;
    }

    fn signed_distance(&self, point: [f64; 3]) -> f64 {
        dot(self.normal, point) - self.distance
    }
}

/// A convex polygon fragment (a triangle, or a piece of
/// one after splits), wound consistently with its plane.
#[derive(Debug, Clone)]
struct Polygon {
    vertices: Vec<[f64; 3]>,
    plane: Plane,
}

impl Polygon {
    fn flip(&mut self) {
        self.vertices.reverse();
        self.plane.flip();
    }
}

const COPLANAR: u8 = 0;
const FRONT: u8 = 1;
const BACK: u8 = 2;
const SPANNING: u8 = 3;

/// A BSP tree over one solid's polygons.
#[derive(Debug, Clone)]
struct Tree {
    plane: Option<Plane>,
    front: Option<Box<Tree>>,
    back: Option<Box<Tree>>,
    polygons: Vec<Polygon>,
}

impl Tree {
    fn new() -> Tree {
        Tree {
            plane: None,
            front: None,
            back: None,
            polygons: Vec::new(),
        }
    }

    /// Weld, certify, outward-normalise, and build a tree
    /// from a primitive — the module's input contract.
    fn from_primitive(data: &PrimitiveData) -> Result<Tree> {
        validate(data, "boolean")?;
        let welded = weld(data)?;
        crate::cert::certify(&welded)?;
        let mut work = to_work(&welded);
        ensure_outward(&mut work);
        let mut polygons = Vec::with_capacity(work.indices.len() / 3);
        for face in 0..work.indices.len() / 3 {
            let triangle = &work.indices[3 * face..3 * face + 3];
            let points = [
                work.positions[triangle[0] as usize],
                work.positions[triangle[1] as usize],
                work.positions[triangle[2] as usize],
            ];
            let Some(plane) = Plane::from_points(points[0], points[1], points[2]) else {
                return Err(MeshfitError::OpRefused {
                    op: "boolean",
                    detail: format!("face {face} is degenerate (zero area)"),
                });
            };
            polygons.push(Polygon {
                vertices: points.to_vec(),
                plane,
            });
        }
        let mut tree = Tree::new();
        tree.build(polygons)?;
        Ok(tree)
    }

    fn invert(&mut self) {
        for polygon in &mut self.polygons {
            polygon.flip();
        }
        if let Some(plane) = &mut self.plane {
            plane.flip();
        }
        if let Some(front) = &mut self.front {
            front.invert();
        }
        if let Some(back) = &mut self.back {
            back.invert();
        }
        std::mem::swap(&mut self.front, &mut self.back);
    }

    /// Add polygons to the tree, partitioning them
    /// against each node's plane.
    fn build(&mut self, polygons: Vec<Polygon>) -> Result<()> {
        self.build_at(polygons, 0)
    }

    fn build_at(&mut self, polygons: Vec<Polygon>, depth: usize) -> Result<()> {
        if polygons.is_empty() {
            return Ok(());
        }
        if depth > CSG_DEPTH_MAX {
            return Err(MeshfitError::OpRefused {
                op: "boolean",
                detail: format!("BSP tree exceeds the depth budget ({CSG_DEPTH_MAX})"),
            });
        }
        if polygons.len() > CSG_POLYGONS_MAX {
            return Err(MeshfitError::TooLarge {
                what: "boolean polygons",
                limit: CSG_POLYGONS_MAX,
                actual: polygons.len(),
            });
        }
        if self.plane.is_none() {
            self.plane = Some(polygons[0].plane);
        }
        let plane = self.plane.expect("plane set above");
        let mut front = Vec::new();
        let mut back = Vec::new();
        for polygon in &polygons {
            let (mut coplanar_front, mut coplanar_back, mut f, mut b) =
                (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            plane.split_polygon(
                polygon,
                &mut coplanar_front,
                &mut coplanar_back,
                &mut f,
                &mut b,
            );
            self.polygons.extend(coplanar_front);
            self.polygons.extend(coplanar_back);
            front.append(&mut f);
            back.append(&mut b);
        }
        if !front.is_empty() {
            let child = self.front.get_or_insert_with(|| Box::new(Tree::new()));
            child.build_at(front, depth + 1)?;
        }
        if !back.is_empty() {
            let child = self.back.get_or_insert_with(|| Box::new(Tree::new()));
            child.build_at(back, depth + 1)?;
        }
        Ok(())
    }

    /// Clip this tree's polygons against another tree,
    /// discarding the parts inside it.
    fn clip_to(&mut self, other: &Tree) {
        self.polygons = other.clip_polygons(&self.polygons);
        if let Some(front) = &mut self.front {
            front.clip_to(other);
        }
        if let Some(back) = &mut self.back {
            back.clip_to(other);
        }
    }

    /// The subset of `polygons` lying outside this tree.
    fn clip_polygons(&self, polygons: &[Polygon]) -> Vec<Polygon> {
        let Some(plane) = self.plane else {
            return polygons.to_vec();
        };
        let mut front: Vec<Polygon> = Vec::new();
        let mut back: Vec<Polygon> = Vec::new();
        for polygon in polygons {
            // Coplanar fragments join their orientation's
            // side (split_polygon's contract), so the four
            // lists merge pairwise.
            let (mut cf, mut cb, mut f, mut b) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            plane.split_polygon(polygon, &mut cf, &mut cb, &mut f, &mut b);
            front.extend(cf);
            front.append(&mut f);
            back.extend(cb);
            back.append(&mut b);
        }
        let mut out = match &self.front {
            Some(child) => child.clip_polygons(&front),
            None => front,
        };
        if let Some(child) = &self.back {
            out.extend(child.clip_polygons(&back));
        }
        out
    }

    fn all_polygons(&self) -> Vec<Polygon> {
        let mut out = self.polygons.clone();
        if let Some(front) = &self.front {
            out.extend(front.all_polygons());
        }
        if let Some(back) = &self.back {
            out.extend(back.all_polygons());
        }
        out
    }
}

impl Plane {
    /// Split a polygon by this plane into coplanar-front,
    /// coplanar-back, front, and back fragments.
    /// Coplanar fragments are classified by orientation:
    /// a polygon sharing this plane and its direction is
    /// "front", the opposite direction "back" — the rule
    /// the clip composition relies on.
    fn split_polygon(
        &self,
        polygon: &Polygon,
        coplanar_front: &mut Vec<Polygon>,
        coplanar_back: &mut Vec<Polygon>,
        front: &mut Vec<Polygon>,
        back: &mut Vec<Polygon>,
    ) {
        let mut kind = COPLANAR;
        let mut kinds = Vec::with_capacity(polygon.vertices.len());
        for vertex in &polygon.vertices {
            let distance = self.signed_distance(*vertex);
            let vertex_kind = if distance > PLANE_EPSILON_M {
                FRONT
            } else if distance < -PLANE_EPSILON_M {
                BACK
            } else {
                COPLANAR
            };
            kinds.push(vertex_kind);
            kind |= vertex_kind;
        }
        match kind {
            COPLANAR => {
                if dot(self.normal, polygon.plane.normal) > 0.0 {
                    coplanar_front.push(polygon.clone());
                } else {
                    coplanar_back.push(polygon.clone());
                }
            }
            FRONT => front.push(polygon.clone()),
            BACK => back.push(polygon.clone()),
            _ => {
                // SPANNING: walk the boundary, emitting
                // each side's fragment with split points
                // interpolated on crossing edges.
                let mut front_vertices: Vec<[f64; 3]> = Vec::new();
                let mut back_vertices: Vec<[f64; 3]> = Vec::new();
                let count = polygon.vertices.len();
                for index in 0..count {
                    let next = (index + 1) % count;
                    let (vertex, next_vertex) = (polygon.vertices[index], polygon.vertices[next]);
                    let (vertex_kind, next_kind) = (kinds[index], kinds[next]);
                    if vertex_kind != BACK {
                        front_vertices.push(vertex);
                    }
                    if vertex_kind != FRONT {
                        back_vertices.push(vertex);
                    }
                    if (vertex_kind | next_kind) == SPANNING {
                        let from = self.signed_distance(vertex);
                        let to = self.signed_distance(next_vertex);
                        let t = from / (from - to);
                        let split = add(vertex, scale(sub(next_vertex, vertex), t));
                        front_vertices.push(split);
                        back_vertices.push(split);
                    }
                }
                if front_vertices.len() >= 3 {
                    front.push(Polygon {
                        vertices: front_vertices,
                        plane: polygon.plane,
                    });
                }
                if back_vertices.len() >= 3 {
                    back.push(Polygon {
                        vertices: back_vertices,
                        plane: polygon.plane,
                    });
                }
            }
        }
    }
}

/// Triangulate the composed polygons into a certified
/// primitive: fan triangulation (fragments are convex),
/// coordinates snapped to the [`SNAP_GRID_M`] grid so
/// split points computed along different edges reunite,
/// exact-bit weld, degenerate fragments dropped.
fn finish_polygons(polygons: Vec<Polygon>) -> Result<PrimitiveData> {
    if polygons.len() > CSG_POLYGONS_MAX {
        return Err(MeshfitError::TooLarge {
            what: "boolean polygons",
            limit: CSG_POLYGONS_MAX,
            actual: polygons.len(),
        });
    }
    let mut pool = SnapPool::new();
    let mut indices: Vec<u32> = Vec::new();
    for polygon in &polygons {
        if polygon.vertices.len() < 3 {
            continue;
        }
        let ids: Vec<u32> = polygon
            .vertices
            .iter()
            .map(|point| pool.intern(*point))
            .collect();
        for step in 1..ids.len() - 1 {
            let triangle = [ids[0], ids[step], ids[step + 1]];
            if triangle[0] == triangle[1]
                || triangle[1] == triangle[2]
                || triangle[0] == triangle[2]
            {
                continue;
            }
            let a = pool.positions[triangle[0] as usize];
            let b = pool.positions[triangle[1] as usize];
            let c = pool.positions[triangle[2] as usize];
            if cross(sub(b, a), sub(c, a)) == [0.0, 0.0, 0.0] {
                continue;
            }
            indices.extend_from_slice(&triangle);
        }
    }
    if indices.is_empty() {
        return Err(MeshfitError::OpRefused {
            op: "boolean",
            detail: "the boolean produced no geometry".to_string(),
        });
    }
    let mut work = WorkMesh {
        positions: pool.positions,
        indices,
    };
    stitch_t_junctions(&mut work, &pool.raw)?;
    finish(work)
}

/// The most (vertex, edge) incidence checks the
/// T-junction stitch performs before refusing: the
/// fail-closed budget for pathological inputs.
const STITCH_CHECKS_MAX: usize = 1_000_000_000;

/// Resolve T-junctions. BSP clipping splits the faces
/// it crosses and leaves their neighbours whole, so a
/// fragment vertex can land in the middle of another
/// polygon's edge: geometrically the surface is closed,
/// but in index topology the long edge and the two
/// half-edges are three boundary edges. Split every
/// triangle at the vertices lying on its edges — a fan
/// over the subdivided boundary loop (a triangle is
/// convex, so the fan covers it exactly), with both
/// sides of a shared edge subdividing identically
/// because they find the same vertices on it.
///
/// The stitch ends with a sliver refinement
/// ([`refine_slivers`]): the needle triangles the BSP
/// construction leaves behind are removed by collapsing
/// their short edges before the mesh goes to
/// certification.
fn stitch_t_junctions(work: &mut WorkMesh, raw: &[[f64; 3]]) -> Result<()> {
    debug_assert_eq!(raw.len(), work.positions.len());
    let mut positions = std::mem::take(&mut work.positions);
    let indices = std::mem::take(&mut work.indices);
    // Candidate vertices for an edge come from an
    // x-slab: ids sorted by x, binary-searched to the
    // edge's x-range. Every geometric test in this
    // function reads `raw` (the unsnapped coordinates);
    // only the emitted centre is snapped, like every
    // other output vertex.
    let mut by_x: Vec<u32> = (0..raw.len() as u32).collect();
    by_x.sort_by(|&a, &b| raw[a as usize][0].total_cmp(&raw[b as usize][0]));
    let xs: Vec<f64> = by_x.iter().map(|&id| raw[id as usize][0]).collect();
    let mut checks = 0usize;
    let mut out: Vec<u32> = Vec::with_capacity(indices.len());
    for triangle in indices.chunks_exact(3) {
        let corners = [triangle[0], triangle[1], triangle[2]];
        let mut loop_ids: Vec<u32> = Vec::new();
        for k in 0..3 {
            let (a, b) = (corners[k], corners[(k + 1) % 3]);
            loop_ids.push(a);
            let pa = raw[a as usize];
            let pb = raw[b as usize];
            let axis = sub(pb, pa);
            let len2 = dot(axis, axis);
            if len2 == 0.0 {
                continue;
            }
            let (lo, hi) = if pa[0] <= pb[0] {
                (pa[0], pb[0])
            } else {
                (pb[0], pa[0])
            };
            let start = xs.partition_point(|&x| x < lo - 1e-9);
            let end = xs.partition_point(|&x| x <= hi + 1e-9);
            let mut on: Vec<(f64, u32)> = Vec::new();
            for &id in &by_x[start..end] {
                if id == a || id == b {
                    continue;
                }
                checks += 1;
                if checks > STITCH_CHECKS_MAX {
                    return Err(MeshfitError::OpRefused {
                        op: "boolean",
                        detail: "T-junction stitch exceeds its incidence budget".to_string(),
                    });
                }
                let rel = sub(raw[id as usize], pa);
                let crossed = cross(axis, rel);
                if dot(crossed, crossed) > 1e-18 * len2 {
                    continue;
                }
                let t = dot(rel, axis) / len2;
                if t > 1e-9 && t < 1.0 - 1e-9 {
                    on.push((t, id));
                }
            }
            on.sort_by(|x, y| x.0.total_cmp(&y.0));
            loop_ids.extend(on.iter().map(|&(_, id)| id));
        }
        if loop_ids.len() == 3 {
            out.extend_from_slice(&corners);
        } else {
            // Fan from the corner average, which lies
            // strictly inside the (non-degenerate)
            // triangle: every fan triangle spans real
            // area — a fan from a boundary vertex would
            // run a diagonal through the vertices
            // inserted on the opposite edge and emit
            // exactly degenerate triangles — while the
            // loop's sub-edges are the same from both
            // sides of a shared edge. The centre lies in
            // the triangle's plane, so the surface is
            // unchanged.
            let a = raw[corners[0] as usize];
            let b = raw[corners[1] as usize];
            let c = raw[corners[2] as usize];
            let centre = [
                (a[0] + b[0] + c[0]) / 3.0,
                (a[1] + b[1] + c[1]) / 3.0,
                (a[2] + b[2] + c[2]) / 3.0,
            ];
            let centre_id = positions.len() as u32;
            // The centre is pushed UNSNAPPED, as the
            // stitch has always emitted it: it is an
            // interior Steiner point, not a surface
            // vertex, and snapping it can push it across
            // the edge of a sliver fragment whose inradius
            // is below the grid — folding the fan over its
            // neighbour. The fan is exact in raw space;
            // the centre keeps the raw value.
            positions.push(centre);
            for i in 0..loop_ids.len() {
                let next = (i + 1) % loop_ids.len();
                out.extend_from_slice(&[centre_id, loop_ids[i], loop_ids[next]]);
            }
        }
    }
    work.positions = positions;
    work.indices = out;
    refine_slivers(work);
    Ok(())
}

/// The shape test's squared bound, mirrored from the
/// certifier (`cert::triangle_is_degenerate`, itself a
/// mirror of the census shape test): a triangle is a
/// sliver when its squared doubled area falls under
/// this fraction of its longest edge's fourth power —
/// altitude/longest-edge under 1e-3. The constant must
/// agree with the certifier's, or the refinement would
/// chase a different bar than the gate applies; the
/// predicate's home modules are outside this module's
/// edit surface, which is why it is mirrored here.
const SLIVER_SHAPE_EPS: f64 = 1e-6;

/// Whether one triangle fails the shape test (see
/// [`SLIVER_SHAPE_EPS`]). Repeated indices are the
/// caller's concern, as in the certifier's predicate.
fn triangle_is_sliver(pa: [f64; 3], pb: [f64; 3], pc: [f64; 3]) -> bool {
    let u = sub(pb, pa);
    let v = sub(pc, pa);
    let w = sub(pc, pb);
    let crossed = cross(u, v);
    let area2 = dot(crossed, crossed);
    let longest2 = dot(u, u).max(dot(v, v)).max(dot(w, w));
    longest2 <= 0.0 || area2 < SLIVER_SHAPE_EPS * longest2 * longest2
}

/// A sliver's shortest edge is collapsible only when
/// it is at most this fraction of the sliver's longest
/// edge: the needle rule. A sliver is a wedge — two of
/// its vertices lie in nearly the same direction from
/// the third — and every retriangulation of a wedge
/// (fan, ear clip, longest-edge bisection) contains a
/// triangle as thin as the wedge itself, so the only
/// cure is to close the wedge: collapse its short
/// edge. The fraction bounds the distortion a collapse
/// may cause: a vertex moves at most half the
/// collapsed edge, here at most a fortieth of the
/// local feature the sliver leans on.
const SLIVER_COLLAPSE_FRACTION: f64 = 0.05;

/// The most edge collapses the sliver refinement
/// performs before it stops and lets certification
/// judge what remains. Each collapse strictly reduces
/// the vertex count, so the pass terminates on its
/// own; the budget is the fail-closed bound for
/// pathological inputs.
const SLIVER_COLLAPSES_MAX: usize = 4096;

/// Remove sliver triangles from the stitched mesh by
/// collapsing their short edges. The slivers arise
/// where a BSP split plane passes within microns of
/// an existing vertex or a rim crossing: the split
/// point and the feature it nearly missed end up a
/// hair apart, and the fragments between them are
/// wedges (see [`SLIVER_COLLAPSE_FRACTION`]). The two
/// endpoints of such an edge lie on the same surface
/// feature — the same rim arc, the same straight
/// edge — so merging them at their midpoint moves
/// the surface by at most half the edge length,
/// usually far less (the sagitta of the arc between
/// them). A collapse is admitted only when the edge
/// is carried by exactly two triangles and no
/// neighbouring triangle flips or degenerates under
/// the merge; a sliver whose short edge fails those
/// checks is left in place, and certification remains
/// the judge. Deterministic: slivers are taken in
/// index order, and unreferenced vertices are
/// compacted away in original order at the end.
fn refine_slivers(work: &mut WorkMesh) {
    let mut collapses = 0usize;
    let mut refused: Vec<(u32, u32)> = Vec::new();
    while collapses < SLIVER_COLLAPSES_MAX {
        let Some((ea, eb)) = next_collapse_candidate(work, &refused) else {
            break;
        };
        if try_collapse_edge(work, ea, eb) {
            collapses += 1;
            refused.clear();
        } else {
            refused.push((ea, eb));
        }
    }
    compact_positions(work);
}

/// Find the first sliver, in index order, whose
/// shortest edge passes the needle rule and was not
/// already refused in this refinement, and return that
/// edge. Soundness of the merge itself is
/// [`try_collapse_edge`]'s to judge.
fn next_collapse_candidate(work: &WorkMesh, refused: &[(u32, u32)]) -> Option<(u32, u32)> {
    for triangle in work.indices.chunks_exact(3) {
        let (ia, ib, ic) = (triangle[0], triangle[1], triangle[2]);
        let pa = work.positions[ia as usize];
        let pb = work.positions[ib as usize];
        let pc = work.positions[ic as usize];
        if !triangle_is_sliver(pa, pb, pc) {
            continue;
        }
        let edges = [(ia, ib, pa, pb), (ib, ic, pb, pc), (ic, ia, pc, pa)];
        let mut shortest = (ia, ib);
        let mut shortest2 = f64::INFINITY;
        let mut longest2 = 0.0f64;
        for &(u, v, pu, pv) in &edges {
            let d = sub(pv, pu);
            let len2 = dot(d, d);
            if len2 < shortest2 {
                shortest2 = len2;
                shortest = (u, v);
            }
            if len2 > longest2 {
                longest2 = len2;
            }
        }
        if shortest2 > SLIVER_COLLAPSE_FRACTION * SLIVER_COLLAPSE_FRACTION * longest2 {
            continue;
        }
        let key = if shortest.0 <= shortest.1 {
            shortest
        } else {
            (shortest.1, shortest.0)
        };
        if refused.contains(&key) {
            continue;
        }
        return Some(key);
    }
    None
}

/// Collapse the edge `(ea, eb)` onto its midpoint,
/// if the merge is locally sound: the edge is carried
/// by exactly two triangles (the closed-mesh case),
/// and every other triangle touching either endpoint
/// keeps its orientation and its area under the
/// merge. The triangles carrying the edge itself drop
/// out (they are the wedge being closed). Returns
/// whether the collapse was performed.
fn try_collapse_edge(work: &mut WorkMesh, ea: u32, eb: u32) -> bool {
    let pa = work.positions[ea as usize];
    let pb = work.positions[eb as usize];
    let mid = [
        (pa[0] + pb[0]) / 2.0,
        (pa[1] + pb[1]) / 2.0,
        (pa[2] + pb[2]) / 2.0,
    ];
    let mut carriers = 0usize;
    for triangle in work.indices.chunks_exact(3) {
        let has_a = triangle.contains(&ea);
        let has_b = triangle.contains(&eb);
        if has_a && has_b {
            carriers += 1;
            continue;
        }
        if !has_a && !has_b {
            continue;
        }
        let old: Vec<[f64; 3]> = triangle
            .iter()
            .map(|&id| work.positions[id as usize])
            .collect();
        let new: Vec<[f64; 3]> = triangle
            .iter()
            .map(|&id| {
                if id == ea || id == eb {
                    mid
                } else {
                    work.positions[id as usize]
                }
            })
            .collect();
        let old_cross = cross(sub(old[1], old[0]), sub(old[2], old[0]));
        let new_cross = cross(sub(new[1], new[0]), sub(new[2], new[0]));
        if dot(new_cross, new_cross) == 0.0 || dot(new_cross, old_cross) <= 0.0 {
            return false;
        }
    }
    if carriers != 2 {
        return false;
    }
    work.positions[ea as usize] = mid;
    let mut out: Vec<u32> = Vec::with_capacity(work.indices.len());
    for triangle in work.indices.chunks_exact(3) {
        let mapped = [
            if triangle[0] == eb { ea } else { triangle[0] },
            if triangle[1] == eb { ea } else { triangle[1] },
            if triangle[2] == eb { ea } else { triangle[2] },
        ];
        if mapped[0] == mapped[1] || mapped[1] == mapped[2] || mapped[0] == mapped[2] {
            continue;
        }
        out.extend_from_slice(&mapped);
    }
    work.indices = out;
    true
}

/// Drop vertices no triangle references (the far
/// endpoints of collapsed edges), remapping indices.
/// Original order is preserved, so the compaction is
/// deterministic and moves nothing else.
fn compact_positions(work: &mut WorkMesh) {
    let mut referenced = vec![false; work.positions.len()];
    for &index in work.indices.iter() {
        referenced[index as usize] = true;
    }
    let mut remap = vec![u32::MAX; work.positions.len()];
    let mut positions: Vec<[f64; 3]> = Vec::with_capacity(work.positions.len());
    for (old, &point) in work.positions.iter().enumerate() {
        if referenced[old] {
            remap[old] = positions.len() as u32;
            positions.push(point);
        }
    }
    for index in work.indices.iter_mut() {
        *index = remap[*index as usize];
    }
    work.positions = positions;
}

/// A vertex pool keyed on snapped coordinates (see
/// [`SNAP_GRID_M`]). Each id also keeps the first-seen
/// UNSNAPPED point: the T-junction stitch judges
/// collinearity on the raw coordinates, because snapping
/// perturbs a point by up to ~0.9e-7 m — two orders of
/// magnitude more than the split-point agreement
/// (~1e-12 m) the stitch's tolerance is calibrated for.
/// In snapped coordinates a split point computed along
/// one polygon's edge is measurably OFF the neighbour's
/// snapped edge, and the stitch goes blind; in raw
/// coordinates it lies on it.
struct SnapPool {
    positions: Vec<[f64; 3]>,
    raw: Vec<[f64; 3]>,
    ids: std::collections::BTreeMap<[i64; 3], u32>,
}

impl SnapPool {
    fn new() -> SnapPool {
        SnapPool {
            positions: Vec::new(),
            raw: Vec::new(),
            ids: std::collections::BTreeMap::new(),
        }
    }

    fn intern(&mut self, point: [f64; 3]) -> u32 {
        let key = [
            (point[0] / SNAP_GRID_M).round() as i64,
            (point[1] / SNAP_GRID_M).round() as i64,
            (point[2] / SNAP_GRID_M).round() as i64,
        ];
        *self.ids.entry(key).or_insert_with(|| {
            let snapped = [
                key[0] as f64 * SNAP_GRID_M,
                key[1] as f64 * SNAP_GRID_M,
                key[2] as f64 * SNAP_GRID_M,
            ];
            self.positions.push(snapped);
            self.raw.push(point);
            (self.positions.len() - 1) as u32
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::geometry_hash;
    use crate::ops::signed_volume;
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

    /// A centred box of the given size, as a primitive.
    fn centred_box(size: [f32; 3], centre: [f32; 3]) -> PrimitiveData {
        let (positions, indices) = box_mesh(size);
        let delta = [
            centre[0] - size[0] / 2.0,
            centre[1] - size[1] / 2.0,
            centre[2] - size[2] / 2.0,
        ];
        prim(translate(&positions, delta), indices)
    }

    /// A 32-gon prism (the bench cylinder's polygonal
    /// truth), radius r, height h, axis Z, centred.
    fn prism(radius: f32, height: f32, sides: usize) -> PrimitiveData {
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let ring = |z: f32, positions: &mut Vec<[f32; 3]>| -> u32 {
            let base = positions.len() as u32;
            for step in 0..sides {
                let angle = std::f32::consts::TAU * step as f32 / sides as f32;
                positions.push([radius * angle.cos(), radius * angle.sin(), z]);
            }
            base
        };
        let bottom = ring(-height / 2.0, &mut positions);
        let top = ring(height / 2.0, &mut positions);
        for step in 0..sides {
            let next = (step + 1) % sides;
            let (b0, b1) = (bottom + step as u32, bottom + next as u32);
            let (t0, t1) = (top + step as u32, top + next as u32);
            indices.extend_from_slice(&[b0, b1, t1, b0, t1, t0]);
        }
        let bottom_centre = positions.len() as u32;
        positions.push([0.0, 0.0, -height / 2.0]);
        let top_centre = positions.len() as u32;
        positions.push([0.0, 0.0, height / 2.0]);
        for step in 0..sides {
            let next = (step + 1) % sides;
            indices.extend_from_slice(&[bottom_centre, bottom + next as u32, bottom + step as u32]);
            indices.extend_from_slice(&[top_centre, top + step as u32, top + next as u32]);
        }
        prim(positions, indices)
    }

    fn volume_of(data: &PrimitiveData) -> f64 {
        let work = to_work(data);
        signed_volume(&work.positions, &work.indices).abs()
    }

    // --- validation ---

    #[test]
    fn zz_diag_plate_cut() {
        let plate = centred_box([4.0, 2.0, 0.4], [0.0, 0.0, 0.0]);
        let cyl = prism(0.5, 3.0, 32);
        let mut tree_a = Tree::from_primitive(&plate).expect("tree a");
        let mut tree_b = Tree::from_primitive(&cyl).expect("tree b");
        tree_a.invert();
        tree_a.clip_to(&tree_b);
        tree_b.clip_to(&tree_a);
        tree_b.invert();
        tree_b.clip_to(&tree_a);
        tree_b.invert();
        tree_a.build(tree_b.all_polygons()).expect("build");
        tree_a.invert();
        let polygons = tree_a.all_polygons();
        println!("cut polygons: {}", polygons.len());
        // SnapPool fan, no stitch: census the raw topology.
        let mut pool = SnapPool::new();
        let mut indices: Vec<u32> = Vec::new();
        for polygon in &polygons {
            if polygon.vertices.len() < 3 {
                continue;
            }
            let ids: Vec<u32> = polygon
                .vertices
                .iter()
                .map(|point| pool.intern(*point))
                .collect();
            for step in 1..ids.len() - 1 {
                let triangle = [ids[0], ids[step], ids[step + 1]];
                if triangle[0] == triangle[1]
                    || triangle[1] == triangle[2]
                    || triangle[0] == triangle[2]
                {
                    continue;
                }
                let a = pool.positions[triangle[0] as usize];
                let b = pool.positions[triangle[1] as usize];
                let c = pool.positions[triangle[2] as usize];
                if cross(sub(b, a), sub(c, a)) == [0.0, 0.0, 0.0] {
                    continue;
                }
                indices.extend_from_slice(&triangle);
            }
        }
        println!("pool verts: {}", pool.positions.len());
        // Near-duplicate vertex pairs (distinct ids, close points):
        // the signature of two sides computing the same rim point
        // differently.
        let mut near = 0usize;
        for i in 0..pool.positions.len() {
            for j in i + 1..pool.positions.len() {
                let d = sub(pool.positions[i], pool.positions[j]);
                let dist = dot(d, d).sqrt();
                if dist > 0.0 && dist < 1e-4 {
                    near += 1;
                    if near <= 15 {
                        println!(
                            "near pair {i} {j}: {:?} vs {:?} dist {dist:.3e}",
                            pool.positions[i], pool.positions[j]
                        );
                    }
                }
            }
        }
        println!("near-duplicate pairs (<1e-4): {near}");
        let census = |indices: &[u32], positions: &[[f64; 3]]| -> usize {
            let mut emap: std::collections::BTreeMap<(u32, u32), usize> =
                std::collections::BTreeMap::new();
            for t in indices.chunks_exact(3) {
                for k in 0..3 {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    let key = if a < b { (a, b) } else { (b, a) };
                    *emap.entry(key).or_insert(0) += 1;
                }
            }
            let boundary: Vec<&(u32, u32)> = emap
                .iter()
                .filter(|(_, n)| **n == 1)
                .map(|(k, _)| k)
                .collect();
            println!("boundary edges: {}", boundary.len());
            for key in boundary.iter().take(25) {
                println!(
                    "  boundary {:?} -> {:?}",
                    positions[key.0 as usize], positions[key.1 as usize]
                );
            }
            boundary.len()
        };
        let before = census(&indices, &pool.positions);
        let mut work = WorkMesh {
            positions: pool.positions.clone(),
            indices: indices.clone(),
        };
        stitch_t_junctions(&mut work, &pool.raw).expect("stitch");
        let after = census(&work.indices, &work.positions);
        // The diagnostic, cured into a gate: the raw
        // census is open (BSP fragments tile the surface;
        // they do not stitch themselves), the stitch must
        // close it entirely, and the two sides must never
        // disagree about a rim point's position (the
        // near-duplicate census above).
        assert_eq!(near, 0, "near-duplicate rim points");
        assert!(
            before > 0,
            "the raw census is open before the stitch (construction invariant)"
        );
        assert_eq!(after, 0, "the stitch closes the plate cut");
    }

    #[test]
    fn zz_diag_union_dump() {
        let a = centred_box([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
        let b = centred_box([2.0, 2.0, 2.0], [1.0, 0.0, 0.0]);
        let mut tree_a = Tree::from_primitive(&a).expect("tree a");
        let mut tree_b = Tree::from_primitive(&b).expect("tree b");
        tree_a.clip_to(&tree_b);
        tree_b.clip_to(&tree_a);
        tree_b.invert();
        tree_b.clip_to(&tree_a);
        tree_b.invert();
        tree_a.build(tree_b.all_polygons()).expect("build");
        let polygons = tree_a.all_polygons();
        println!("union polygons: {}", polygons.len());
        for (i, polygon) in polygons.iter().enumerate() {
            let verts: Vec<String> = polygon
                .vertices
                .iter()
                .map(|v| format!("({:.3},{:.3},{:.3})", v[0], v[1], v[2]))
                .collect();
            println!("poly {i}: [{}]", verts.join(" "));
        }
        // The diagnostic, cured into a gate: the
        // composition census is stable, and the dumped
        // polygons finish into a certified solid.
        assert_eq!(polygons.len(), 24, "union polygon census");
        assert!(
            finish_polygons(polygons).is_ok(),
            "the dumped union polygons certify"
        );
    }

    #[test]
    fn zz_diag_plate_intersect() {
        // Gate (cure lane, 2026-12-12): replicate
        // finish_polygons by hand — pool, fan, stitch —
        // convert, and certify. This is the path whose
        // self-intersection verdict the cure lane chased:
        // the stitch's fan triangles lie in the wall
        // fragments' planes, and certification of this
        // fixture is the regression gate for both the
        // stitch's raw-incidence fix and the certifier's
        // normalised plane distances.
        let plate = centred_box([4.0, 2.0, 0.4], [0.0, 0.0, 0.0]);
        let cyl = prism(0.5, 3.0, 32);
        let mut tree_a = Tree::from_primitive(&plate).expect("tree a");
        let mut tree_b = Tree::from_primitive(&cyl).expect("tree b");
        tree_a.invert();
        tree_a.clip_to(&tree_b);
        tree_b.clip_to(&tree_a);
        tree_b.invert();
        tree_b.clip_to(&tree_a);
        tree_b.invert();
        tree_a.build(tree_b.all_polygons()).expect("build");
        tree_a.invert();
        let polygons = tree_a.all_polygons();
        let mut pool = SnapPool::new();
        let mut indices: Vec<u32> = Vec::new();
        for polygon in &polygons {
            if polygon.vertices.len() < 3 {
                continue;
            }
            let ids: Vec<u32> = polygon
                .vertices
                .iter()
                .map(|point| pool.intern(*point))
                .collect();
            for step in 1..ids.len() - 1 {
                let triangle = [ids[0], ids[step], ids[step + 1]];
                if triangle[0] == triangle[1]
                    || triangle[1] == triangle[2]
                    || triangle[0] == triangle[2]
                {
                    continue;
                }
                let a = pool.positions[triangle[0] as usize];
                let b = pool.positions[triangle[1] as usize];
                let c = pool.positions[triangle[2] as usize];
                if cross(sub(b, a), sub(c, a)) == [0.0, 0.0, 0.0] {
                    continue;
                }
                indices.extend_from_slice(&triangle);
            }
        }
        let mut work = WorkMesh {
            positions: pool.positions.clone(),
            indices,
        };
        stitch_t_junctions(&mut work, &pool.raw).expect("stitch");
        println!("stitched triangles: {}", work.indices.len() / 3);
        let prim = crate::ops::from_work(&work);
        assert!(
            crate::cert::certify(&prim).is_ok(),
            "the replicated finish path certifies the plate cut"
        );
    }

    #[test]
    fn union_of_offset_boxes_is_exact() {
        // The bench's W1(i): two 2×2×2 boxes offset 0.5 on
        // X; analytic union volume 10.0, area 28.0.
        let a = centred_box([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
        let b = centred_box([2.0, 2.0, 2.0], [0.5, 0.0, 0.0]);
        let out = boolean(&a, &b, BooleanOp::Union).expect("union certifies");
        assert!(
            (volume_of(&out) - 10.0).abs() < 1e-4,
            "volume {}",
            volume_of(&out)
        );
        let again = boolean(&a, &b, BooleanOp::Union).expect("union repeats");
        assert_eq!(
            geometry_hash(&out.positions, &out.indices),
            geometry_hash(&again.positions, &again.indices),
            "twin-run determinism"
        );
    }

    #[test]
    fn intersect_of_offset_boxes_is_exact() {
        let a = centred_box([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
        let b = centred_box([2.0, 2.0, 2.0], [0.5, 0.0, 0.0]);
        let out = boolean(&a, &b, BooleanOp::Intersect).expect("intersect certifies");
        assert!((volume_of(&out) - 6.0).abs() < 1e-4);
    }

    #[test]
    fn cut_of_offset_boxes_is_exact() {
        let a = centred_box([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
        let b = centred_box([2.0, 2.0, 2.0], [0.5, 0.0, 0.0]);
        let out = boolean(&a, &b, BooleanOp::Cut).expect("cut certifies");
        assert!((volume_of(&out) - 2.0).abs() < 1e-4);
    }

    #[test]
    fn plate_cut_by_cylinder_matches_the_polygonal_truth() {
        // The bench's W1(ii): 4×2×0.4 plate minus the
        // 32-gon cylinder (r 0.5, h 3) through it.
        // Polygonal expectation 2.887854 m³ (BENCH-RECORD).
        let plate = centred_box([4.0, 2.0, 0.4], [0.0, 0.0, 0.0]);
        let cyl = prism(0.5, 3.0, 32);
        let out = boolean(&plate, &cyl, BooleanOp::Cut).expect("plate cut certifies");
        let volume = volume_of(&out);
        assert!(
            (volume - 2.887854).abs() < 5e-4,
            "cut volume {volume} vs polygonal expectation 2.887854"
        );
    }

    #[test]
    fn union_of_disjoint_boxes_is_the_sum() {
        let a = centred_box([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
        let b = centred_box([2.0, 2.0, 2.0], [10.0, 0.0, 0.0]);
        let out = boolean(&a, &b, BooleanOp::Union).expect("disjoint union certifies");
        assert!((volume_of(&out) - 16.0).abs() < 1e-4);
    }

    #[test]
    fn union_with_itself_is_itself() {
        // Every face coplanar with itself: the hardest
        // coplanar case the classifier has.
        let a = centred_box([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
        let out = boolean(&a, &a, BooleanOp::Union).expect("self-union certifies");
        assert!((volume_of(&out) - 8.0).abs() < 1e-4);
    }

    // --- adversarial ---

    #[test]
    fn boolean_refuses_an_open_operand() {
        let a = centred_box([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
        let open = prim(
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            vec![0, 1, 2],
        );
        assert!(boolean(&a, &open, BooleanOp::Union).is_err());
        assert!(boolean(&open, &a, BooleanOp::Union).is_err());
    }

    #[test]
    fn boolean_refuses_an_empty_operand() {
        let a = centred_box([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
        let empty = prim(Vec::new(), Vec::new());
        assert!(boolean(&a, &empty, BooleanOp::Union).is_err());
    }

    #[test]
    fn intersect_of_disjoint_boxes_refuses() {
        // The intersection is empty: no geometry is a
        // refusal, not an empty mesh.
        let a = centred_box([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
        let b = centred_box([2.0, 2.0, 2.0], [10.0, 0.0, 0.0]);
        assert!(boolean(&a, &b, BooleanOp::Intersect).is_err());
    }
}
