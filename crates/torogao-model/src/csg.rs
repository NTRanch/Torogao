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
//! Exactly coincident faces — two input faces that are coplanar,
//! oriented the same way, and overlapping, the classic example
//! being the difference of a solid with an identical copy of
//! itself — are ambiguous to any plane-classification scheme,
//! and worse than ambiguous: for the identical difference the
//! outside clip keeps every face (each is coplanar-front at
//! its own node, whose front subtree is empty) while the
//! inside clip against the inverted tree drops every face, so
//! the result would be the left solid returned untouched and
//! invariant-clean — a silently wrong success. Such inputs are
//! therefore detected before clipping (see
//! [`has_coincident_overlap`]) and the operation returns
//! `OpError::Refused` naming the coincidence, rather than
//! emitting a corrupt or wrong mesh. Perturbing one input by
//! more than `eps` removes the ambiguity. Coincident faces of
//! *opposite* orientation — two solids merely touching face
//! to face — are not ambiguous in this scheme (the back-side
//! classification resolves them) and are accepted.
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
    fn clip_polygons(&self, polys: &[Polygon], eps: f64) -> Vec<Polygon> {
        let Some(plane) = self.plane else {
            return polys.to_vec();
        };
        let mut front: Vec<Polygon> = Vec::new();
        let mut back: Vec<Polygon> = Vec::new();
        for poly in polys {
            match split_polygon(&plane, poly, eps) {
                Split::CoplanarFront(p) | Split::Front(p) => front.push(p),
                Split::CoplanarBack(p) | Split::Back(p) => back.push(p),
                Split::Spanning(f, b) => {
                    front.push(f);
                    back.push(b);
                }
            }
        }
        if let Some(child) = &self.front {
            front = child.clip_polygons(&front, eps);
        }
        if let Some(child) = &self.back {
            back = child.clip_polygons(&back, eps);
        } else {
            back = Vec::new();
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
/// split the triangle into the two triangles that use that
/// vertex, and repeat until no edge carries a foreign vertex.
/// Each split strictly increases the triangle count and is
/// bounded by the number of (triangle, vertex) incidences, so
/// the loop terminates; the pass cap is a belt-and-braces bound
/// after which the invariant gate refuses by name as before.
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
    // A vertex that geometrically lies on an edge agrees with
    // the edge's line to within split-interpolation error,
    // which is far below the weld grid; the tolerance is the
    // classification epsilon's scale (1e-9 of the diagonal).
    let tol = norm(sub(hi, lo)) * 1e-9;
    if tol <= 0.0 || tol.is_nan() {
        return faces;
    }
    const MAX_PASSES: usize = 128;
    for _ in 0..MAX_PASSES {
        let mut changed = false;
        let mut i = 0;
        while i < faces.len() {
            let f = faces[i].clone();
            let mut split: Option<(usize, u32)> = None; // (edge index, vertex)
            'edges: for e in 0..3 {
                let a = f.verts[e];
                let b = f.verts[(e + 1) % 3];
                let pa = verts[a as usize];
                let pb = verts[b as usize];
                let ab = sub(pb, pa);
                let len2 = dot(ab, ab);
                if len2 <= 0.0 || len2.is_nan() {
                    continue;
                }
                for (vi, p) in verts.iter().enumerate() {
                    let vi = vi as u32;
                    if vi == a || vi == b || vi == f.verts[(e + 2) % 3] {
                        continue;
                    }
                    // Cheap reject: outside the edge's
                    // tolerance-expanded bounding box.
                    let mut inside = true;
                    for k in 0..3 {
                        let (mn, mx) = if pa[k] <= pb[k] {
                            (pa[k], pb[k])
                        } else {
                            (pb[k], pa[k])
                        };
                        if p[k] < mn - tol || p[k] > mx + tol {
                            inside = false;
                            break;
                        }
                    }
                    if !inside {
                        continue;
                    }
                    let t = dot(sub(*p, pa), ab) / len2;
                    if t <= 1e-9 || t >= 1.0 - 1e-9 {
                        continue;
                    }
                    let closest = [pa[0] + ab[0] * t, pa[1] + ab[1] * t, pa[2] + ab[2] * t];
                    if norm(sub(*p, closest)) < tol {
                        split = Some((e, vi));
                        break 'edges;
                    }
                }
            }
            if let Some((e, v)) = split {
                let a = f.verts[e];
                let b = f.verts[(e + 1) % 3];
                let c = f.verts[(e + 2) % 3];
                let mut f1 = Face::new([a, v, c]);
                f1.tags.clone_from(&f.tags);
                f1.mat = f.mat;
                let mut f2 = Face::new([v, b, c]);
                f2.tags.clone_from(&f.tags);
                f2.mat = f.mat;
                faces[i] = f1;
                faces.push(f2);
                changed = true;
            }
            i += 1;
        }
        if !changed {
            break;
        }
    }
    faces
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
    let mesh = Mesh {
        verts,
        faces,
        materials,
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

/// Whether any face of `a` is coplanar with, oriented the
/// same way as, and overlapping a face of `b`.
///
/// This is the coincident-face ambiguity of the module docs,
/// and it is worse than the docs' duplicate-face failure mode:
/// for the difference of a solid with an identical copy, the
/// outside clip keeps every face (each is coplanar-front at
/// its own node, whose front subtree is empty) while the
/// inside clip against the inverted tree drops every face
/// (coplanar-back at the swapped childless side), so assembly
/// returns the left solid untouched and invariant-clean — a
/// silently wrong success. Detecting the configuration and
/// refusing by name is the only honest outcome a
/// plane-classification scheme can give. Opposite-orientation
/// coincident faces (two solids merely touching face to face)
/// are *not* ambiguous in this scheme — the back-side
/// classification resolves them — and are not flagged.
///
/// Faces are bucketed by dominant normal axis, orientation and
/// quantised plane offset so the pairwise overlap test only
/// runs for candidate pairs; the overlap itself is the area of
/// the two triangles' intersection in their common plane,
/// computed by Sutherland–Hodgman clipping in the projection
/// that drops the dominant axis.
fn has_coincident_overlap(a: &[Polygon], b: &[Polygon], diag: f64) -> bool {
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
    let mut buckets: BTreeMap<(usize, i8, i64), Vec<usize>> = BTreeMap::new();
    for (i, p) in b.iter().enumerate() {
        buckets.entry(bucket_of(p)).or_default().push(i);
    }
    for pa in a {
        let (axis, sign, cell) = bucket_of(pa);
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
                if triangles_overlap_in_plane(pa, pb, axis) > area_tol {
                    return true;
                }
            }
        }
    }
    false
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
/// coincident overlapping faces between the inputs (see the
/// module docs), a working set over budget, an empty result,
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

    if has_coincident_overlap(&a_polys, &b_polys, diag) {
        return Err(OpError::Refused(format!(
            "boolean {op_name}: inputs have coincident overlapping faces \
             (coplanar, same orientation), which plane classification \
             cannot resolve; perturb one input to remove the coincidence"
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
            let mut out = tree_b.clip_polygons(&a_polys, eps);
            out.extend(tree_a.clip_polygons(&b_polys, eps));
            out
        }
        BoolOp::Difference => {
            let mut out = tree_b.clip_polygons(&a_polys, eps);
            let mut inv_a = tree_a.clone();
            inv_a.invert();
            let mut inner = inv_a.clip_polygons(&b_polys, eps);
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
            let mut out = inv_b.clip_polygons(&a_polys, eps);
            let mut inv_a = tree_a.clone();
            inv_a.invert();
            out.extend(inv_a.clip_polygons(&b_polys, eps));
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
