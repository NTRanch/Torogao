//! BSP-tree constructive solid geometry: union, difference and
//! intersection of two closed triangle meshes.
//!
//! # Algorithm
//!
//! This is the classic published BSP boolean scheme (the
//! clip-and-flip method popularised by BSP-based CSG libraries):
//! each input mesh becomes a list of polygons — here the input
//! triangles themselves, each carrying a payload of its face's
//! tags and material index — and a binary space partition tree
//! is built from each list. A polygon list is *clipped* against
//! a tree by walking every polygon down the tree, splitting it
//! with Sutherland–Hodgman clipping at each node plane it
//! straddles, and discarding the fragments that end up on the
//! back side of a node that has no back subtree: for a tree
//! built from a closed, outward-wound solid those fragments are
//! exactly the ones inside the solid, so clipping a polygon
//! list against a tree keeps the parts of the list *outside*
//! that solid.
//!
//! Inverting a tree (negating every plane, flipping every
//! polygon, swapping front/back children) turns it into a BSP
//! for the solid's complement, so clipping against an inverted
//! tree keeps the parts *inside* the original solid. The three
//! operations are then just choices of which fragments to keep:
//!
//! - union: A's fragments outside B, plus B's fragments
//!   outside A, both with their original winding;
//! - difference (A − B): A's fragments outside B, plus B's
//!   fragments inside A with their winding flipped (they become
//!   the walls of the cut, facing into the removed volume);
//! - intersection: A's fragments inside B, plus B's fragments
//!   inside A, both with their original winding.
//!
//! Kept fragments are generally n-gons (a clipped triangle is
//! convex, so fan triangulation is exact); the output vertices
//! are welded on a quantised grid and the assembled mesh must
//! pass [`check_invariants`] or the operation refuses by name.
//!
//! One assembly step deserves its own paragraph, because its
//! absence was this module's original defect: clipping splits
//! a fragment only by the planes on its own path through the
//! other tree, so fragments that end up adjacent on the same
//! surface routinely disagree about the subdivision of their
//! shared edge — one carries a vertex in the middle of the
//! other's edge (a T-junction). Fan triangulation alone then
//! leaves that vertex's edges unmatched: the mesh is
//! geometrically closed (its volume is already exact) but
//! fails the edge-pairing invariant, for *every* input pair,
//! disjoint boxes included. Assembly therefore resolves
//! T-junctions before the gate: any vertex lying in the
//! interior of a triangle's edge splits that triangle in two,
//! repeated until no edge carries a foreign vertex (see
//! [`resolve_t_junctions`]).
//!
//! # Epsilon
//!
//! Plane classification uses a distance tolerance derived from
//! the input: `eps = 1e-9 * D`, where `D` is the diagonal of
//! the two inputs' combined bounding box. The tolerance is
//! therefore relative to the size of the solids being combined
//! (a 1 m part gets a 1e-9 m classification band), which keeps
//! split interpolation well conditioned at any scene scale.
//! Output welding is on the fixed grid mandated by the crate
//! design: a vertex key is `(coord / 1e-7).round() as i64` per
//! axis, and the first vertex seen at a key supplies the stored
//! coordinates.
//!
//! # Known limit
//!
//! Exactly coincident *solids* — every face of each input
//! coincident-overlap-covered by faces of the other, the
//! classic example being the difference of a solid with an
//! identical copy of itself — are ambiguous to any
//! plane-classification scheme, and worse than ambiguous: for
//! the identical difference the outside clip keeps every face
//! (each is coplanar-front at its own node, whose front
//! subtree is empty) while the inside clip against the
//! inverted tree drops every face, so the result would be
//! the left solid returned untouched and invariant-clean — a
//! silently wrong success. That configuration is therefore
//! detected before clipping (see [`fully_coincident`]) and a
//! difference returns `OpError::Refused` naming the
//! coincidence, rather than emitting a wrong mesh.
//! *Partial* coincidence — one face of a cutter flush with
//! one face of the target, like a door box whose bottom sits
//! on the same plane as the walls it cuts — is not ambiguous:
//! the classic clip resolves it (coplanar fragments are
//! classified by orientation against each node plane and keep
//! descending, so the side planes of the cutter still discard
//! the covered part), and it is accepted. Coincident faces of
//! *opposite* orientation — two solids merely touching face
//! to face — are likewise accepted.
//!
//! # Determinism and bounds
//!
//! Faces are processed in index order, split fragments keep a
//! fixed front-then-back order, and welding iterates a
//! `BTreeMap`, so identical inputs always produce identical
//! outputs. Work is bounded: each side is refused past
//! [`MAX_FACES_PER_SIDE`] faces and the combined working set
//! past [`MAX_WORKING_POLYGONS`] fragments.

use std::collections::{BTreeMap, BTreeSet};

use crate::document::OpError;
use crate::material::Material;
use crate::mesh::{Face, Mesh, check_invariants};

/// Per-side input budget, in faces.
const MAX_FACES_PER_SIDE: usize = 200_000;

/// Budget on the kept-fragment list of one boolean, in
/// polygons. Splitting can multiply fragments, so the result
/// of the clip stages is checked against this before assembly.
const MAX_WORKING_POLYGONS: usize = 4_000_000;

/// Plane-classification tolerance, relative to the combined
/// bounding-box diagonal (see the module docs).
const EPS_REL: f64 = 1e-9;

/// Weld grid for output vertices, in scene units (see the
/// module docs).
const WELD_EPS: f64 = 1e-7;

/// Which boolean combination [`boolean`] performs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolOp {
    /// Everything in either solid.
    Union,
    /// The left solid with the right solid removed.
    Difference,
    /// Only the volume common to both solids.
    Intersection,
}

impl BoolOp {
    fn name(self) -> &'static str {
        match self {
            BoolOp::Union => "union",
            BoolOp::Difference => "difference",
            BoolOp::Intersection => "intersection",
        }
    }
}

type Vec3 = [f64; 3];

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

/// A plane `normal · p = d` with a unit normal. The front side
/// is the half-space `normal · p > d`.
#[derive(Clone, Copy, Debug)]
struct Plane {
    normal: Vec3,
    d: f64,
}

impl Plane {
    /// The plane through three points, oriented by their
    /// winding; `None` when they are collinear or non-finite.
    fn from_points(a: Vec3, b: Vec3, c: Vec3) -> Option<Plane> {
        let n = cross(sub(b, a), sub(c, a));
        let len = norm(n);
        if len <= 0.0 || !len.is_finite() {
            return None;
        }
        let normal = [n[0] / len, n[1] / len, n[2] / len];
        Some(Plane {
            normal,
            d: dot(normal, a),
        })
    }

    fn flipped(&self) -> Plane {
        Plane {
            normal: [-self.normal[0], -self.normal[1], -self.normal[2]],
            d: -self.d,
        }
    }

    /// Signed distance of `p` from the plane; positive in front.
    fn dist(&self, p: Vec3) -> f64 {
        dot(self.normal, p) - self.d
    }
}

/// One polygon in flight: a convex fragment of an input
/// triangle, with the source face's payload. Fragments of one
/// input triangle all share that triangle's plane.
#[derive(Clone, Debug)]
struct Polygon {
    points: Vec<Vec3>,
    plane: Plane,
    tags: BTreeSet<String>,
    mat: Option<u32>,
}

impl Polygon {
    /// Reverse the winding and the plane, turning an outward
    /// surface fragment into an inward one.
    fn flip(&mut self) {
        self.points.reverse();
        self.plane = self.plane.flipped();
    }

    /// A fragment of `self` over new points; plane and payload
    /// are inherited unchanged.
    fn fragment(&self, points: Vec<Vec3>) -> Polygon {
        Polygon {
            points,
            plane: self.plane,
            tags: self.tags.clone(),
            mat: self.mat,
        }
    }
}

// Vertex classification bits against a plane. `SPANNING` is
// deliberately `FRONT | BACK`: a polygon (or an edge) whose
// vertex classes OR to `SPANNING` straddles the plane.
const COPLANAR: u8 = 0;
const FRONT: u8 = 1;
const BACK: u8 = 2;
const SPANNING: u8 = 3;

/// The outcome of splitting one polygon by a plane.
enum Split {
    CoplanarFront(Polygon),
    CoplanarBack(Polygon),
    Front(Polygon),
    Back(Polygon),
    Spanning(Polygon, Polygon),
}

/// Classify `poly` against `plane`, splitting it if it
/// straddles. The split is Sutherland–Hodgman clipping against
/// both half-spaces in a single walk: every vertex is emitted
/// to the front fragment unless it is strictly behind, to the
/// back fragment unless it is strictly in front, and an edge
/// that crosses the plane contributes its interpolated crossing
/// point to both fragments.
fn split_polygon(plane: &Plane, poly: &Polygon, eps: f64) -> Split {
    let mut types: Vec<u8> = Vec::with_capacity(poly.points.len());
    let mut poly_type: u8 = COPLANAR;
    for p in &poly.points {
        let dist = plane.dist(*p);
        let t = if dist > eps {
            FRONT
        } else if dist < -eps {
            BACK
        } else {
            COPLANAR
        };
        types.push(t);
        poly_type |= t;
    }
    match poly_type {
        COPLANAR => {
            // The polygon lies in the plane; which side it
            // belongs to is decided by its orientation: a
            // coplanar polygon facing the same way as the node
            // plane is a front fragment, the opposite way a
            // back fragment.
            if dot(plane.normal, poly.plane.normal) > 0.0 {
                Split::CoplanarFront(poly.clone())
            } else {
                Split::CoplanarBack(poly.clone())
            }
        }
        FRONT => Split::Front(poly.clone()),
        BACK => Split::Back(poly.clone()),
        _ => {
            let n = poly.points.len();
            let mut front_pts: Vec<Vec3> = Vec::with_capacity(n + 1);
            let mut back_pts: Vec<Vec3> = Vec::with_capacity(n + 1);
            for i in 0..n {
                let j = (i + 1) % n;
                let (ti, tj) = (types[i], types[j]);
                let (pi, pj) = (poly.points[i], poly.points[j]);
                if ti != BACK {
                    front_pts.push(pi);
                }
                if ti != FRONT {
                    back_pts.push(pi);
                }
                if (ti | tj) == SPANNING {
                    // Strictly opposite classes, so the edge
                    // genuinely crosses and the interpolation
                    // denominator is bounded away from zero.
                    let denom = dot(plane.normal, sub(pj, pi));
                    let t = (plane.d - dot(plane.normal, pi)) / denom;
                    let p = [
                        pi[0] + (pj[0] - pi[0]) * t,
                        pi[1] + (pj[1] - pi[1]) * t,
                        pi[2] + (pj[2] - pi[2]) * t,
                    ];
                    front_pts.push(p);
                    back_pts.push(p);
                }
            }
            let front_ok = front_pts.len() >= 3;
            let back_ok = back_pts.len() >= 3;
            if front_ok && back_ok {
                Split::Spanning(poly.fragment(front_pts), poly.fragment(back_pts))
            } else if front_ok {
                Split::Front(poly.fragment(front_pts))
            } else {
                // A spanning polygon always has a valid back
                // fragment if its front one collapsed.
                Split::Back(poly.fragment(back_pts))
            }
        }
    }
}

/// One BSP node: a split plane, the polygons coplanar with it,
/// and the subtrees in front of and behind it. A missing child
/// means no input polygon reached that side — for a tree built
/// from a closed solid, fragments clipped into a missing *back*
/// child are inside the solid and are discarded (see
/// [`Node::clip_polygons`]).
#[derive(Clone, Debug, Default)]
struct Node {
    plane: Option<Plane>,
    front: Option<Box<Node>>,
    back: Option<Box<Node>>,
    polys: Vec<Polygon>,
}

impl Node {
    /// Insert every polygon, splitting straddlers against each
    /// node's plane on the way down. The first polygon's plane
    /// becomes a fresh node's plane; coplanar polygons stay at
    /// the node.
    fn build(&mut self, polys: Vec<Polygon>, eps: f64) {
        if polys.is_empty() {
            return;
        }
        if self.plane.is_none() {
            self.plane = Some(polys[0].plane);
        }
        let plane = self.plane.expect("plane set above");
        let mut front: Vec<Polygon> = Vec::new();
        let mut back: Vec<Polygon> = Vec::new();
        for poly in &polys {
            match split_polygon(&plane, poly, eps) {
                Split::CoplanarFront(p) | Split::CoplanarBack(p) => self.polys.push(p),
                Split::Front(p) => front.push(p),
                Split::Back(p) => back.push(p),
                Split::Spanning(f, b) => {
                    front.push(f);
                    back.push(b);
                }
            }
        }
        if !front.is_empty() {
            self.front
                .get_or_insert_with(|| Box::new(Node::default()))
                .build(front, eps);
        }
        if !back.is_empty() {
            self.back
                .get_or_insert_with(|| Box::new(Node::default()))
                .build(back, eps);
        }
    }

    /// Keep the fragments of `polys` that lie outside the solid
    /// this tree was built from. Fragments are split at every
    /// node plane they straddle; a fragment that reaches the
    /// back side of a node with no back subtree is inside the
    /// solid and dropped, and a fragment on the front side of a
    /// node with no front subtree is outside and kept as-is.
    /// `cf_inside` selects the classification of fragments
    /// coplanar with a node plane and facing the same way as
    /// the node's polygons: `true` treats them as
    /// infinitesimally inside the solid (clipped against the
    /// back subtree, dropped where covered), `false` treats
    /// them as infinitesimally outside (the canonical front
    /// routing, kept where not covered from the front side).
    /// A union runs its two clips with opposite settings so a
    /// coincident surface patch is dropped by one side and
    /// kept by the other — never both, never neither.
    fn clip_polygons(&self, polys: &[Polygon], eps: f64, cf_inside: bool) -> Vec<Polygon> {
        let Some(plane) = self.plane else {
            return polys.to_vec();
        };
        let mut front: Vec<Polygon> = Vec::new();
        let mut back: Vec<Polygon> = Vec::new();
        let mut coplanar_front: Vec<Polygon> = Vec::new();
        for poly in polys {
            match split_polygon(&plane, poly, eps) {
                Split::Front(p) => front.push(p),
                Split::CoplanarBack(p) | Split::Back(p) => back.push(p),
                Split::CoplanarFront(p) => coplanar_front.push(p),
                Split::Spanning(f, b) => {
                    front.push(f);
                    back.push(b);
                }
            }
        }
        if !cf_inside {
            // Canonical routing: same-orientation coplanar
            // fragments join the front list and are clipped by
            // the front subtree (kept wholesale when there is
            // none — a supporting plane's front is empty).
            front.extend(coplanar_front);
            coplanar_front = Vec::new();
        }
        if let Some(child) = &self.front {
            front = child.clip_polygons(&front, eps, cf_inside);
        }
        if let Some(child) = &self.back {
            back = child.clip_polygons(&back, eps, cf_inside);
            // A fragment coplanar with this node's plane and
            // facing the same way as the node's own polygons
            // lies on the solid's surface at this patch, which
            // makes it infinitesimally *inside* the solid for
            // classification purposes: whether each part of it
            // is covered is decided by the solid's other faces,
            // and those live in the back subtree (the interior
            // side of an outward-facing patch). Routing it to
            // the front instead would keep it wholesale
            // whenever the front side is empty — the root plane
            // of a box cutter is its bottom face, whose front
            // subtree is always empty — so a flush-bottomed
            // cutter's footprint would survive on the target's
            // bottom face, unsplit by the cutter's side planes.
            // Clip it against the back subtree; with no back
            // subtree there is no interior to cover it, and it
            // is kept as the canonical scheme keeps it.
            if !coplanar_front.is_empty() {
                front.extend(child.clip_polygons(&coplanar_front, eps, cf_inside));
            }
        } else {
            back = Vec::new();
            front.extend(coplanar_front);
        }
        front.extend(back);
        front
    }

    /// Turn this tree into the BSP of the complement solid:
    /// negate every plane, flip every stored polygon, and swap
    /// the children, recursively.
    fn invert(&mut self) {
        for poly in &mut self.polys {
            poly.flip();
        }
        if let Some(plane) = &mut self.plane {
            *plane = plane.flipped();
        }
        if let Some(front) = &mut self.front {
            front.invert();
        }
        if let Some(back) = &mut self.back {
            back.invert();
        }
        std::mem::swap(&mut self.front, &mut self.back);
    }
}

/// Merge the two inputs' material tables: `a`'s materials in
/// order, then any of `b`'s whose name is not already present.
/// Returns the merged table plus, per input, a remap from that
/// input's material indices to merged indices.
fn merge_materials(a: &Mesh, b: &Mesh) -> (Vec<Material>, Vec<Option<u32>>, Vec<Option<u32>>) {
    fn remap_into(src: &[Material], merged: &mut Vec<Material>) -> Vec<Option<u32>> {
        src.iter()
            .map(|m| {
                let idx = match merged.iter().position(|x| x.name == m.name) {
                    Some(i) => i,
                    None => {
                        merged.push(m.clone());
                        merged.len() - 1
                    }
                };
                Some(idx as u32)
            })
            .collect()
    }
    let mut merged: Vec<Material> = Vec::with_capacity(a.materials.len() + b.materials.len());
    let remap_a = remap_into(&a.materials, &mut merged);
    let remap_b = remap_into(&b.materials, &mut merged);
    (merged, remap_a, remap_b)
}

/// Convert a mesh's faces, in index order, to payload polygons
/// with material indices already remapped into the merged
/// table. Degenerate faces and out-of-range references refuse
/// by name rather than being silently dropped.
fn mesh_polygons(
    mesh: &Mesh,
    remap: &[Option<u32>],
    op_name: &str,
) -> Result<Vec<Polygon>, OpError> {
    let mut out: Vec<Polygon> = Vec::with_capacity(mesh.faces.len());
    for (fi, face) in mesh.faces.iter().enumerate() {
        let mut points: Vec<Vec3> = Vec::with_capacity(3);
        for &vi in &face.verts {
            let Some(p) = mesh.verts.get(vi as usize) else {
                return Err(OpError::Refused(format!(
                    "boolean {op_name}: face {fi} references vertex {vi}, out of range"
                )));
            };
            points.push(*p);
        }
        let Some(plane) = Plane::from_points(points[0], points[1], points[2]) else {
            return Err(OpError::Refused(format!(
                "boolean {op_name}: face {fi} is degenerate (zero area)"
            )));
        };
        let mat = match face.mat {
            None => None,
            Some(i) => match remap.get(i as usize) {
                Some(m) => *m,
                None => {
                    return Err(OpError::Refused(format!(
                        "boolean {op_name}: face {fi} material index {i} is out of range"
                    )));
                }
            },
        };
        out.push(Polygon {
            points,
            plane,
            tags: face.tags.clone(),
            mat,
        });
    }
    Ok(out)
}

/// Split triangles at T-junction vertices: vertices of other
/// fragments that lie in the interior of a triangle edge.
///
/// BSP clipping splits a fragment only by the planes on its
/// own path through the other tree, so two fragments that end
/// up adjacent on the same surface routinely disagree about
/// the subdivision of their shared edge: one carries a vertex
/// in the middle of the other's edge (every intersection point
/// with a third plane is such a vertex). Fan triangulation
/// alone then leaves that vertex's incident edges unmatched —
/// the assembled mesh is geometrically closed (its volume is
/// already exact) but fails the edge-pairing invariant. The
/// cure is local: whenever a vertex lies on a triangle's edge,
/// split the triangle into the triangles that use that
/// vertex, and repeat until no edge carries a foreign vertex.
///
/// Splits are computed per *edge*, not per face: the split
/// decision for a vertex on an edge depends only on the
/// vertex and the edge's endpoints, so every face sharing the
/// edge applies the same split set and the pairing is
/// preserved by construction. Candidate vertices for an edge
/// come from a uniform grid over the vertices (cell size a
/// sixty-fourth of the bounding-box diagonal), never from an
/// all-vertices rescan: a pass costs roughly a lookup per
/// edge instead of a vertex scan per face edge, and all split
/// vertices on one edge are applied in a single pass, so the
/// pass count stays in single digits where the naive
/// one-split-per-face fixpoint needed dozens of full rescans.
///
/// The on-edge tolerance starts at the classification scale
/// (1e-9 of the diagonal). Where two solids meet nearly
/// tangentially (a small cylinder piercing a sphere near the
/// sphere's equator-on cross-section, say), the two sides'
/// intersection chains are computed through different plane
/// sequences and can diverge by far more than that — measured
/// up to ~2e-5 on a 0.21-diagonal part — leaving a handful of
/// edges no strict pass can stitch. So when a strict fixpoint
/// still leaves open edges, the tolerance widens by 32x per
/// round (capped at 3e-4 of the diagonal, far below any
/// feature the weld grid represents at these scales) and
/// stitching resumes; a round that closes the pairing stops
/// the widening, and a mesh that no round can close still
/// meets the invariant gate and refuses by name as before.
fn resolve_t_junctions(verts: &[Vec3], mut faces: Vec<Face>) -> Vec<Face> {
    if verts.is_empty() || faces.is_empty() {
        return faces;
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in verts {
        for k in 0..3 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let diag = norm(sub(hi, lo));
    if diag <= 0.0 || diag.is_nan() {
        return faces;
    }
    // Uniform vertex grid, built once: the vertices never
    // change during resolution, only the faces do.
    let cell = diag / 64.0;
    let mut grid: std::collections::HashMap<(i64, i64, i64), Vec<u32>> =
        std::collections::HashMap::new();
    for (i, p) in verts.iter().enumerate() {
        grid.entry(grid_cell(p, cell)).or_default().push(i as u32);
    }
    const MAX_PASSES: usize = 128;
    // Runaway guard: resolution only ever needs a modest
    // multiple of the assembled face count; past this the
    // invariant gate's refusal is the honest outcome.
    let face_cap = faces.len() * 8 + 4096;
    let tol_cap = diag * 3e-4;
    let mut tol = diag * 1e-9;
    loop {
        // Strict rounds scan every edge. Widened rounds scan
        // only the edges that are currently open: a split can
        // only stitch an edge that is failing to pair, and
        // scanning every edge at a widened tolerance would let
        // the dense vertex clusters around a near-tangential
        // contact refine each other's diagonals without bound.
        let widened = tol > diag * 1e-9 * 1.5;
        for _ in 0..MAX_PASSES {
            let only = if widened {
                Some(open_edge_set(&faces))
            } else {
                None
            };
            if widened && only.as_ref().is_some_and(|set| set.is_empty()) {
                break;
            }
            let splits = find_edge_splits(verts, &faces, tol, &grid, cell, only.as_ref());
            if splits.is_empty() {
                break;
            }
            let before = faces.len();
            faces = apply_edge_splits(faces, &splits);
            if faces.len() == before || faces.len() > face_cap {
                break;
            }
        }
        if count_open_edges(&faces) == 0 || tol >= tol_cap || faces.len() > face_cap {
            break;
        }
        tol = (tol * 32.0).min(tol_cap);
    }
    faces
}

/// The grid cell of a point for the resolver's vertex index.
fn grid_cell(p: &Vec3, cell: f64) -> (i64, i64, i64) {
    (
        (p[0] / cell).floor() as i64,
        (p[1] / cell).floor() as i64,
        (p[2] / cell).floor() as i64,
    )
}

/// For every undirected edge of the assembled faces, the
/// vertices lying in its interior (within `tol` of the
/// segment, parameter strictly between the endpoints), sorted
/// along the edge from its lower-indexed endpoint. Candidate
/// vertices come from the grid cells overlapped by the
/// edge's tolerance-expanded bounding box; an edge whose box
/// spans an unreasonable number of cells (a rare long
/// diagonal) falls back to scanning every vertex, so the
/// result is the same either way — only the cost differs.
fn find_edge_splits(
    verts: &[Vec3],
    faces: &[Face],
    tol: f64,
    grid: &std::collections::HashMap<(i64, i64, i64), Vec<u32>>,
    cell: f64,
    only_edges: Option<&BTreeSet<(u32, u32)>>,
) -> BTreeMap<(u32, u32), Vec<u32>> {
    let mut edges: BTreeSet<(u32, u32)> = BTreeSet::new();
    for f in faces {
        for e in 0..3 {
            let (a, b) = (f.verts[e], f.verts[(e + 1) % 3]);
            edges.insert(if a < b { (a, b) } else { (b, a) });
        }
    }
    if let Some(only) = only_edges {
        edges.retain(|e| only.contains(e));
    }
    let mut out: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
    for &(a, b) in &edges {
        let pa = verts[a as usize];
        let pb = verts[b as usize];
        let ab = sub(pb, pa);
        let len2 = dot(ab, ab);
        if len2 <= 0.0 || len2.is_nan() {
            continue;
        }
        let mut mn = [0i64; 3];
        let mut mx = [0i64; 3];
        let mut cells: i64 = 1;
        for k in 0..3 {
            mn[k] = ((pa[k].min(pb[k]) - tol) / cell).floor() as i64;
            mx[k] = ((pa[k].max(pb[k]) + tol) / cell).floor() as i64;
            cells = cells.saturating_mul(mx[k] - mn[k] + 1);
        }
        let mut cand: Vec<u32> = Vec::new();
        if cells > 8192 {
            cand.extend(0..verts.len() as u32);
        } else {
            for cx in mn[0]..=mx[0] {
                for cy in mn[1]..=mx[1] {
                    for cz in mn[2]..=mx[2] {
                        if let Some(vs) = grid.get(&(cx, cy, cz)) {
                            cand.extend_from_slice(vs);
                        }
                    }
                }
            }
        }
        let mut hits: Vec<(f64, u32)> = Vec::new();
        for vi in cand {
            if vi == a || vi == b {
                continue;
            }
            let p = verts[vi as usize];
            // Cheap reject: outside the edge's
            // tolerance-expanded bounding box.
            let mut inside = true;
            for k in 0..3 {
                let (mn_k, mx_k) = if pa[k] <= pb[k] {
                    (pa[k], pb[k])
                } else {
                    (pb[k], pa[k])
                };
                if p[k] < mn_k - tol || p[k] > mx_k + tol {
                    inside = false;
                    break;
                }
            }
            if !inside {
                continue;
            }
            let t = dot(sub(p, pa), ab) / len2;
            if t <= 1e-9 || t >= 1.0 - 1e-9 {
                continue;
            }
            let closest = [pa[0] + ab[0] * t, pa[1] + ab[1] * t, pa[2] + ab[2] * t];
            if norm(sub(p, closest)) < tol {
                hits.push((t, vi));
            }
        }
        if !hits.is_empty() {
            hits.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
            hits.dedup_by(|x, y| x.1 == y.1);
            out.insert((a, b), hits.into_iter().map(|h| h.1).collect());
        }
    }
    out
}

/// Apply per-edge split sets to every face: a face whose edge
/// `(x, y)` carries split vertices `v1..vk` (in `x`-to-`y`
/// order) is replaced by the chain of triangles
/// `(x, v1, w), (v1, v2, w), ..., (vk, y, w)`, where `w` is
/// the face's third vertex — the fan the single-vertex split
/// produced, generalised to the whole chain at once. A split
/// vertex equal to the face's own third vertex is skipped for
/// that face (it is that face's corner, not a foreign vertex;
/// the degenerate configuration is left for the gate).
fn apply_edge_splits(faces: Vec<Face>, splits: &BTreeMap<(u32, u32), Vec<u32>>) -> Vec<Face> {
    let mut out: Vec<Face> = Vec::with_capacity(faces.len() + splits.len());
    for f in &faces {
        let mut tris: Vec<[u32; 3]> = vec![f.verts];
        for e in 0..3 {
            let (x, y) = (f.verts[e], f.verts[(e + 1) % 3]);
            let key = if x < y { (x, y) } else { (y, x) };
            let Some(vs) = splits.get(&key) else {
                continue;
            };
            // `vs` is sorted from the key's first endpoint;
            // re-orient it along this face's direction.
            let ordered: Vec<u32> = if x < y {
                vs.clone()
            } else {
                vs.iter().rev().copied().collect()
            };
            let mut next: Vec<[u32; 3]> = Vec::with_capacity(tris.len() + ordered.len());
            for t in tris {
                let Some(i) = (0..3).find(|&i| t[i] == x && t[(i + 1) % 3] == y) else {
                    next.push(t);
                    continue;
                };
                let w = t[(i + 2) % 3];
                let usable: Vec<u32> = ordered
                    .iter()
                    .copied()
                    .filter(|&v| v != w && v != x && v != y)
                    .collect();
                if usable.is_empty() {
                    next.push(t);
                    continue;
                }
                let mut prev = x;
                for v in usable {
                    next.push([prev, v, w]);
                    prev = v;
                }
                next.push([prev, y, w]);
            }
            tris = next;
        }
        for t in tris {
            let mut nf = Face::new(t);
            nf.tags.clone_from(&f.tags);
            nf.mat = f.mat;
            out.push(nf);
        }
    }
    out
}

/// How many undirected edges of `faces` are not shared by
/// exactly two faces — the resolver's own progress measure,
/// mirroring the edge-pairing half of [`check_invariants`].
fn count_open_edges(faces: &[Face]) -> usize {
    open_edge_set(faces).len()
}

/// The set of undirected edges of `faces` not shared by
/// exactly two faces.
fn open_edge_set(faces: &[Face]) -> BTreeSet<(u32, u32)> {
    let mut counts: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for f in faces {
        for e in 0..3 {
            let (a, b) = (f.verts[e], f.verts[(e + 1) % 3]);
            let key = if a < b { (a, b) } else { (b, a) };
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .filter(|(_, c)| *c != 2)
        .map(|(k, _)| k)
        .collect()
}

/// Fan-triangulate the kept fragments, weld their vertices on
/// the quantised grid, resolve T-junctions between adjacent
/// fragments (see [`resolve_t_junctions`]), and gate the
/// assembled mesh on the crate invariants. Fragments whose
/// corners weld onto each other are degenerate slivers left
/// by a split and are dropped; an empty or invariant-failing
/// result refuses.
fn assemble(polys: Vec<Polygon>, materials: Vec<Material>, op_name: &str) -> Result<Mesh, OpError> {
    let mut weld: BTreeMap<[i64; 3], u32> = BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut faces: Vec<Face> = Vec::new();
    for poly in &polys {
        if poly.points.len() < 3 {
            continue;
        }
        // Fragments are convex (plane splits of a triangle), so
        // a fan around the first point triangulates exactly.
        for i in 1..poly.points.len() - 1 {
            let tri = [poly.points[0], poly.points[i], poly.points[i + 1]];
            let mut idx = [0u32; 3];
            for (k, p) in tri.iter().enumerate() {
                let key = [
                    (p[0] / WELD_EPS).round() as i64,
                    (p[1] / WELD_EPS).round() as i64,
                    (p[2] / WELD_EPS).round() as i64,
                ];
                idx[k] = *weld.entry(key).or_insert_with(|| {
                    let id = verts.len() as u32;
                    verts.push(*p);
                    id
                });
            }
            if idx[0] == idx[1] || idx[1] == idx[2] || idx[0] == idx[2] {
                continue;
            }
            let mut face = Face::new(idx);
            face.tags.clone_from(&poly.tags);
            face.mat = poly.mat;
            faces.push(face);
        }
    }
    if faces.is_empty() {
        return Err(OpError::Refused(format!(
            "boolean {op_name} produced an empty solid"
        )));
    }
    let faces = resolve_t_junctions(&verts, faces);
    // UV behaviour: booleans CLEAR the UV set — split
    // fragments carry no UV provenance. The DSL stage layer
    // reports the clear in its observation lines.
    // Morph behaviour: booleans CLEAR morph targets — split
    // fragments carry no delta provenance. The DSL stage
    // layer reports the clear in its observation lines.
    // Skin behaviour: booleans CLEAR the skin binding and
    // arrays, for the same reason; the stage layer reports it.
    let mesh = Mesh {
        verts,
        faces,
        materials,
        uvs: None,
        uvs1: None,
        targets: Vec::new(),
        weights: Vec::new(),
        skin: None,
        joints: None,
        skin_weights: None,
    };
    let report = check_invariants(&mesh);
    if !report.ok() {
        return Err(OpError::Refused(format!(
            "boolean {op_name} produced a mesh failing invariants: {}",
            report.failures[0]
        )));
    }
    Ok(mesh)
}

/// Whether the two solids coincide: every face of `a` is
/// fully covered by coincident overlapping faces of `b`, and
/// every face of `b` is fully covered by coincident
/// overlapping faces of `a`.
///
/// This is the coincident-solid ambiguity of the module docs:
/// for the difference of a solid with an identical copy, the
/// outside clip keeps every face (each is coplanar-front at
/// its own node, whose front subtree is empty) while the
/// inside clip against the inverted tree drops every face
/// (coplanar-back at the swapped childless side), so assembly
/// would return the left solid untouched and invariant-clean
/// — a silently wrong success. Detecting the configuration
/// and refusing by name is the only honest outcome a
/// plane-classification scheme can give. *Partial* coincidence
/// (a cutter face flush with part of a target face) is not
/// flagged: coverage is measured per face, so a face counts
/// only when coincident partners cover its whole area.
///
/// Opposite-orientation coincident faces (two solids merely
/// touching face to face) are *not* ambiguous in this scheme
/// — the back-side classification resolves them — and never
/// count as coverage.
///
/// Faces are bucketed by dominant normal axis, orientation and
/// quantised plane offset so the pairwise overlap test only
/// runs for candidate pairs; a pair's overlap is the area of
/// the two triangles' intersection in their common plane,
/// computed by Sutherland–Hodgman clipping in the projection
/// that drops the dominant axis. Faces of one closed solid
/// that share a plane and orientation are interior-disjoint,
/// so a face's coverage is the sum of its pairwise overlaps,
/// compared against its own (projected) area.
fn fully_coincident(a: &[Polygon], b: &[Polygon], diag: f64) -> bool {
    // Plane-offset bucket width and distance tolerance: the
    // weld grid's scale, far above split-interpolation error
    // and far below any feature the weld grid can represent.
    let width = diag * 1e-6;
    let tol_d = diag * 1e-7;
    let area_tol = tol_d * tol_d;
    let bucket_of = |p: &Polygon| -> (usize, i8, i64) {
        let n = p.plane.normal;
        let axis = if n[0].abs() >= n[1].abs() && n[0].abs() >= n[2].abs() {
            0
        } else if n[1].abs() >= n[2].abs() {
            1
        } else {
            2
        };
        let sign: i8 = if n[axis] >= 0.0 { 1 } else { -1 };
        (axis, sign, (p.plane.d / width).floor() as i64)
    };
    // Projected area of one face in its dominant-axis
    // projection. Coverage and face area are compared in the
    // same projection, so the projection's foreshortening
    // factor cancels.
    let proj_area = |p: &Polygon, axis: usize| -> f64 {
        let (u, v) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let t = [
            [p.points[0][u], p.points[0][v]],
            [p.points[1][u], p.points[1][v]],
            [p.points[2][u], p.points[2][v]],
        ];
        0.5 * ((t[0][0] * t[1][1] - t[1][0] * t[0][1])
            + (t[1][0] * t[2][1] - t[2][0] * t[1][1])
            + (t[2][0] * t[0][1] - t[0][0] * t[2][1]))
            .abs()
    };
    let covered = |sum: f64, area: f64| -> bool {
        // Fully covered, allowing interpolation-scale slack.
        sum + area_tol >= area * (1.0 - 1e-9)
    };
    let mut buckets: BTreeMap<(usize, i8, i64), Vec<usize>> = BTreeMap::new();
    for (i, p) in b.iter().enumerate() {
        buckets.entry(bucket_of(p)).or_default().push(i);
    }
    let mut covered_b: Vec<f64> = vec![0.0; b.len()];
    for pa in a.iter() {
        let (axis, sign, cell) = bucket_of(pa);
        let mut sum = 0.0;
        for dc in -1..=1i64 {
            let Some(idxs) = buckets.get(&(axis, sign, cell + dc)) else {
                continue;
            };
            for &j in idxs {
                let pb = &b[j];
                // Same orientation and genuinely parallel.
                if dot(pa.plane.normal, pb.plane.normal) <= 0.0 {
                    continue;
                }
                if norm(cross(pa.plane.normal, pb.plane.normal)) > 1e-9 {
                    continue;
                }
                if (pa.plane.d - pb.plane.d).abs() > tol_d {
                    continue;
                }
                let overlap = triangles_overlap_in_plane(pa, pb, axis);
                if overlap > 0.0 {
                    sum += overlap;
                    covered_b[j] += overlap;
                }
            }
        }
        if !covered(sum, proj_area(pa, axis)) {
            return false;
        }
    }
    for (j, pb) in b.iter().enumerate() {
        let (axis, _, _) = bucket_of(pb);
        if !covered(covered_b[j], proj_area(pb, axis)) {
            return false;
        }
    }
    true
}

/// The area of the intersection of two coplanar triangles,
/// projected onto the coordinate plane perpendicular to
/// `axis` (the dominant axis of their shared normal, so the
/// projection is well conditioned).
fn triangles_overlap_in_plane(a: &Polygon, b: &Polygon, axis: usize) -> f64 {
    let (u, v) = match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let proj = |p: &Polygon| -> [[f64; 2]; 3] {
        [
            [p.points[0][u], p.points[0][v]],
            [p.points[1][u], p.points[1][v]],
            [p.points[2][u], p.points[2][v]],
        ]
    };
    let ta = proj(a);
    let tb = proj(b);
    // Sutherland–Hodgman: clip `tb` by the three half-planes
    // of `ta`, keeping the side `ta`'s winding calls inside.
    let signed = |t: &[[f64; 2]; 3]| -> f64 {
        0.5 * ((t[0][0] * t[1][1] - t[1][0] * t[0][1])
            + (t[1][0] * t[2][1] - t[2][0] * t[1][1])
            + (t[2][0] * t[0][1] - t[0][0] * t[2][1]))
    };
    let orient = if signed(&ta) >= 0.0 { 1.0 } else { -1.0 };
    let mut poly: Vec<[f64; 2]> = tb.to_vec();
    for e in 0..3 {
        if poly.is_empty() {
            break;
        }
        let p0 = ta[e];
        let p1 = ta[(e + 1) % 3];
        let edge = [p1[0] - p0[0], p1[1] - p0[1]];
        let side =
            |p: [f64; 2]| -> f64 { orient * (edge[0] * (p[1] - p0[1]) - edge[1] * (p[0] - p0[0])) };
        let mut next: Vec<[f64; 2]> = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let cur = poly[i];
            let prev = poly[(i + poly.len() - 1) % poly.len()];
            let (sc, sp) = (side(cur), side(prev));
            if sc >= 0.0 {
                if sp < 0.0 {
                    let t = sp / (sp - sc);
                    next.push([
                        prev[0] + (cur[0] - prev[0]) * t,
                        prev[1] + (cur[1] - prev[1]) * t,
                    ]);
                }
                next.push(cur);
            } else if sp >= 0.0 {
                let t = sp / (sp - sc);
                next.push([
                    prev[0] + (cur[0] - prev[0]) * t,
                    prev[1] + (cur[1] - prev[1]) * t,
                ]);
            }
        }
        poly = next;
    }
    if poly.len() < 3 {
        return 0.0;
    }
    let mut area = 0.0;
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        area += p[0] * q[1] - q[0] * p[1];
    }
    0.5 * area.abs()
}

/// Combine two closed, outward-wound solids with a BSP-tree
/// boolean (see the module docs for the algorithm, the epsilon
/// choice, and the coincident-face limit).
///
/// Face tags and materials are preserved: the output material
/// table is the merge of the inputs' tables (the left input's
/// materials first, the right input's appended unless a
/// material of the same name is already present), and every
/// output face carries the payload of the input face it was
/// clipped from.
///
/// Refuses by name on: an input over the per-side face budget,
/// an empty input, non-finite coordinates, a degenerate input
/// face, an out-of-range vertex or material reference,
/// a difference of coincident solids (see the module docs),
/// a working set over budget, an empty result,
/// or a result that fails [`check_invariants`].
pub fn boolean(a: &Mesh, b: &Mesh, op: BoolOp) -> Result<Mesh, OpError> {
    let op_name = op.name();

    if a.faces.len() > MAX_FACES_PER_SIDE {
        return Err(OpError::Refused(format!(
            "boolean {op_name}: left input has {} faces, over the {MAX_FACES_PER_SIDE} budget",
            a.faces.len()
        )));
    }
    if b.faces.len() > MAX_FACES_PER_SIDE {
        return Err(OpError::Refused(format!(
            "boolean {op_name}: right input has {} faces, over the {MAX_FACES_PER_SIDE} budget",
            b.faces.len()
        )));
    }
    if a.faces.is_empty() || b.faces.is_empty() {
        return Err(OpError::Refused(format!(
            "boolean {op_name}: empty input solid"
        )));
    }
    if a.verts.is_empty() || b.verts.is_empty() {
        return Err(OpError::Refused(format!(
            "boolean {op_name}: input solid has no vertices"
        )));
    }

    // Combined bounding box: the source of the classification
    // epsilon, and the finiteness check on the inputs.
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for mesh in [a, b] {
        for v in &mesh.verts {
            if !v.iter().all(|c| c.is_finite()) {
                return Err(OpError::Refused(format!(
                    "boolean {op_name}: input has a non-finite vertex coordinate"
                )));
            }
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
    }
    let diag = norm(sub(hi, lo));
    if diag <= 0.0 || diag.is_nan() {
        return Err(OpError::Refused(format!(
            "boolean {op_name}: inputs have zero combined extent"
        )));
    }
    let eps = EPS_REL * diag;

    let (materials, remap_a, remap_b) = merge_materials(a, b);
    let a_polys = mesh_polygons(a, &remap_a, op_name)?;
    let b_polys = mesh_polygons(b, &remap_b, op_name)?;

    if op == BoolOp::Difference && fully_coincident(&a_polys, &b_polys, diag) {
        return Err(OpError::Refused(format!(
            "boolean {op_name}: inputs are coincident solids (every face \
             of each is covered by a coincident face of the other), which \
             plane classification cannot resolve; perturb one input to \
             remove the coincidence"
        )));
    }

    let mut tree_a = Node::default();
    tree_a.build(a_polys.clone(), eps);
    let mut tree_b = Node::default();
    tree_b.build(b_polys.clone(), eps);

    // The clip-and-flip combination: clipping against a tree
    // keeps outside fragments, clipping against an inverted
    // tree keeps inside fragments.
    let out: Vec<Polygon> = match op {
        BoolOp::Union => {
            let mut out = tree_b.clip_polygons(&a_polys, eps, true);
            out.extend(tree_a.clip_polygons(&b_polys, eps, false));
            out
        }
        BoolOp::Difference => {
            let mut out = tree_b.clip_polygons(&a_polys, eps, true);
            let mut inv_a = tree_a.clone();
            inv_a.invert();
            let mut inner = inv_a.clip_polygons(&b_polys, eps, true);
            // B's surface inside A bounds the removed volume;
            // flipped, it faces into that volume and closes
            // the result.
            for poly in &mut inner {
                poly.flip();
            }
            out.extend(inner);
            out
        }
        BoolOp::Intersection => {
            let mut inv_b = tree_b.clone();
            inv_b.invert();
            let mut out = inv_b.clip_polygons(&a_polys, eps, true);
            let mut inv_a = tree_a.clone();
            inv_a.invert();
            out.extend(inv_a.clip_polygons(&b_polys, eps, true));
            out
        }
    };
    if out.len() > MAX_WORKING_POLYGONS {
        return Err(OpError::Refused(format!(
            "boolean {op_name}: working set of {} fragments is over the {MAX_WORKING_POLYGONS} budget",
            out.len()
        )));
    }

    assemble(out, materials, op_name)
}
