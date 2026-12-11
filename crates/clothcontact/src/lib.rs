//! `clothcontact` — deterministic collision queries, broad phase, and
//! Divide-and-Truncate (DAT) truncation for cloth simulation.
//!
//! Clean-room implementation, authored from the NeDO mechanism
//! description in the commission evaluation (EVALUATION.md §1.3) and
//! standard computational-geometry knowledge (Ericson's closest-point
//! formulations). No upstream NeDO/Newton source was consulted.
//!
//! Provenance and homing record: see `PROVENANCE.md` in this crate.
//!
//! # Determinism
//!
//! All pair outputs are sorted ascending and deduplicated, broad-phase
//! iteration uses `BTreeMap`/`BTreeSet` (never hash iteration order),
//! and all arithmetic is `f64` in fixed index order. Same inputs give
//! byte-identical outputs.
//!
//! # Input contract
//!
//! The query functions (`point_triangle_closest`, `segment_segment_dist2`,
//! collider methods) are total: degenerate inputs have defined behaviour
//! (a zero-length segment is a point, a degenerate triangle falls back
//! to its edges, a degenerate plane normal yields distance `0.0`).
//! Fallible validation lives on [`Collider::validate`] and
//! [`validate_colliders`]; callers that accept external input should
//! validate first. [`dat_truncate_vertex`] fails closed: invalid input
//! (non-finite values, negative margin, an invalid collider) yields
//! `0.0` — no motion — rather than an unsafe truncation.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// A 3D vector / point with `f64` components.
pub type Vec3 = [f64; 3];

/// Maximum grid cells visited for one broad-phase query. A primitive
/// whose expanded bounding box covers more cells is checked by a
/// brute-force scan instead, so grid work stays bounded.
pub const GRID_CELLS_PER_QUERY_MAX: usize = 1_000_000;

// ---------------------------------------------------------------------------
// Vector helpers
// ---------------------------------------------------------------------------

/// Component-wise sum `a + b`.
pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Component-wise difference `a - b`.
pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Scalar multiple `s * a`.
pub fn scale(a: Vec3, s: f64) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// Dot product `a · b`.
pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Cross product `a × b`.
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Squared Euclidean norm `‖a‖²`.
pub fn norm2(a: Vec3) -> f64 {
    dot(a, a)
}

/// Euclidean norm `‖a‖`.
pub fn norm(a: Vec3) -> f64 {
    norm2(a).sqrt()
}

/// True when every component of `v` is finite.
fn vec3_is_finite(v: Vec3) -> bool {
    v.iter().all(|component| component.is_finite())
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Why a collider (or a collider set) failed validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactError {
    /// A component, radius, or normal component was NaN or infinite.
    NonFiniteValue,
    /// A sphere/capsule radius was negative.
    NegativeRadius,
    /// A plane normal was zero-length (it defines no plane).
    DegeneratePlaneNormal,
}

impl fmt::Display for ContactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            ContactError::NonFiniteValue => "non-finite value in collider",
            ContactError::NegativeRadius => "collider radius is negative",
            ContactError::DegeneratePlaneNormal => "plane normal is zero-length",
        };
        f.write_str(message)
    }
}

impl std::error::Error for ContactError {}

// ---------------------------------------------------------------------------
// Closest-point queries
// ---------------------------------------------------------------------------

/// Closest point on the segment `a`–`b` to `p`, with the segment
/// parameter `t ∈ [0, 1]`. A zero-length segment is treated as the
/// point `a` with `t = 0`.
fn point_segment_closest(p: Vec3, a: Vec3, b: Vec3) -> (Vec3, f64) {
    let ab = sub(b, a);
    let denom = norm2(ab);
    if denom == 0.0 {
        return (a, 0.0);
    }
    let t = (dot(sub(p, a), ab) / denom).clamp(0.0, 1.0);
    (add(a, scale(ab, t)), t)
}

/// Closest point on a degenerate (zero-area) triangle: the closest of
/// its three edges. Ties resolve in edge order AB, BC, CA so the
/// result is deterministic.
fn degenerate_triangle_closest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f64; 3]) {
    let (point_ab, t_ab) = point_segment_closest(p, a, b);
    let (point_bc, t_bc) = point_segment_closest(p, b, c);
    let (point_ca, t_ca) = point_segment_closest(p, c, a);
    let mut best = (point_ab, [1.0 - t_ab, t_ab, 0.0]);
    let mut best_dist2 = norm2(sub(p, point_ab));
    let dist2_bc = norm2(sub(p, point_bc));
    if dist2_bc < best_dist2 {
        best = (point_bc, [0.0, 1.0 - t_bc, t_bc]);
        best_dist2 = dist2_bc;
    }
    let dist2_ca = norm2(sub(p, point_ca));
    if dist2_ca < best_dist2 {
        best = (point_ca, [t_ca, 0.0, 1.0 - t_ca]);
    }
    best
}

/// Closest point on triangle `a`–`b`–`c` to point `p`, returned with
/// the barycentric weights of `(a, b, c)` at that point (weights are
/// non-negative and sum to 1).
///
/// Total function: a degenerate (collinear or coincident) triangle
/// falls back to the closest point on its edges.
pub fn point_triangle_closest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f64; 3]) {
    let ab = sub(b, a);
    let ac = sub(c, a);
    if norm2(cross(ab, ac)) == 0.0 {
        return degenerate_triangle_closest(p, a, b, c);
    }
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]); // vertex region of a
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]); // vertex region of b
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3); // edge region of ab
        return (add(a, scale(ab, v)), [1.0 - v, v, 0.0]);
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]); // vertex region of c
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6); // edge region of ac
        return (add(a, scale(ac, w)), [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)); // edge region of bc
        return (add(b, scale(sub(c, b), w)), [0.0, 1.0 - w, w]);
    }
    // Face region: barycentric coordinates from the signed sub-areas.
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (add(a, add(scale(ab, v), scale(ac, w))), [1.0 - v - w, v, w])
}

/// Squared distance from point `p` to triangle `a`–`b`–`c`.
pub fn point_triangle_dist2(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f64 {
    let (closest, _) = point_triangle_closest(p, a, b, c);
    norm2(sub(p, closest))
}

/// Squared distance between segments `p1`–`q1` and `p2`–`q2`,
/// returned as `(dist2, s, t)` where `s` and `t` are the parameters
/// in `[0, 1]` of the closest points on the first and second segment.
///
/// Total function: a zero-length segment is treated as a point.
pub fn segment_segment_dist2(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (f64, f64, f64) {
    let d1 = sub(q1, p1);
    let d2 = sub(q2, p2);
    let r = sub(p1, p2);
    let a = dot(d1, d1);
    let e = dot(d2, d2);
    let f = dot(d2, r);
    let (s, t);
    if a == 0.0 && e == 0.0 {
        s = 0.0;
        t = 0.0;
    } else if a == 0.0 {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = dot(d1, r);
        if e == 0.0 {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = dot(d1, d2);
            let denom = a * e - b * b;
            let mut s_candidate = 0.0;
            if denom != 0.0 {
                s_candidate = ((b * f - c * e) / denom).clamp(0.0, 1.0);
            }
            let mut t_candidate = (b * s_candidate + f) / e;
            if t_candidate < 0.0 {
                t_candidate = 0.0;
                s_candidate = (-c / a).clamp(0.0, 1.0);
            } else if t_candidate > 1.0 {
                t_candidate = 1.0;
                s_candidate = ((b - c) / a).clamp(0.0, 1.0);
            }
            s = s_candidate;
            t = t_candidate;
        }
    }
    let closest1 = add(p1, scale(d1, s));
    let closest2 = add(p2, scale(d2, t));
    (norm2(sub(closest1, closest2)), s, t)
}

// ---------------------------------------------------------------------------
// Colliders
// ---------------------------------------------------------------------------

/// An analytic collider. The solid is the set of points with
/// non-positive signed distance; [`Collider::signed_distance`] is
/// positive outside, zero on the surface, negative inside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Collider {
    /// Half-space solid below the plane through `point` with the
    /// given (not necessarily unit) `normal` pointing outward.
    Plane {
        /// A point on the plane.
        point: Vec3,
        /// Outward normal; must be finite and non-zero (see
        /// [`Collider::validate`]).
        normal: Vec3,
    },
    /// Ball of `radius` around `center`.
    Sphere {
        /// Centre of the ball.
        center: Vec3,
        /// Radius; must be finite and non-negative.
        radius: f64,
    },
    /// Capsule: all points within `radius` of the segment `a`–`b`.
    Capsule {
        /// Segment start.
        a: Vec3,
        /// Segment end (may equal `a`; the capsule is then a sphere).
        b: Vec3,
        /// Radius; must be finite and non-negative.
        radius: f64,
    },
}

/// Unit normal of a plane, or `None` when the stored normal is
/// zero-length or non-finite.
fn plane_unit_normal(normal: Vec3) -> Option<Vec3> {
    let length = norm(normal);
    if length == 0.0 || !length.is_finite() {
        return None;
    }
    Some(scale(normal, 1.0 / length))
}

impl Collider {
    /// Validate this collider for use as simulation input: all
    /// components finite, radius non-negative, plane normal non-zero.
    pub fn validate(&self) -> Result<(), ContactError> {
        match *self {
            Collider::Plane { point, normal } => {
                if !vec3_is_finite(point) || !vec3_is_finite(normal) {
                    return Err(ContactError::NonFiniteValue);
                }
                if norm2(normal) == 0.0 {
                    return Err(ContactError::DegeneratePlaneNormal);
                }
                Ok(())
            }
            Collider::Sphere { center, radius } => {
                if !vec3_is_finite(center) || !radius.is_finite() {
                    return Err(ContactError::NonFiniteValue);
                }
                if radius < 0.0 {
                    return Err(ContactError::NegativeRadius);
                }
                Ok(())
            }
            Collider::Capsule { a, b, radius } => {
                if !vec3_is_finite(a) || !vec3_is_finite(b) || !radius.is_finite() {
                    return Err(ContactError::NonFiniteValue);
                }
                if radius < 0.0 {
                    return Err(ContactError::NegativeRadius);
                }
                Ok(())
            }
        }
    }

    /// Signed distance from `p` to the collider surface: positive
    /// outside, zero on the surface, negative inside.
    ///
    /// Total function. For a plane with a degenerate normal (rejected
    /// by [`Collider::validate`]) the distance is defined as `0.0`.
    pub fn signed_distance(&self, p: Vec3) -> f64 {
        match *self {
            Collider::Plane { point, normal } => match plane_unit_normal(normal) {
                Some(unit) => dot(sub(p, point), unit),
                None => 0.0,
            },
            Collider::Sphere { center, radius } => norm(sub(p, center)) - radius,
            Collider::Capsule { a, b, radius } => {
                let (closest, _) = point_segment_closest(p, a, b);
                norm(sub(p, closest)) - radius
            }
        }
    }

    /// Closest point on the collider surface to `p`. For a point at a
    /// sphere centre (or exactly on a capsule axis) the direction is
    /// undefined; the `+x` direction is used, deterministically. For a
    /// plane with a degenerate normal the point `p` itself is
    /// returned.
    pub fn closest_point(&self, p: Vec3) -> Vec3 {
        match *self {
            Collider::Plane { point, normal } => match plane_unit_normal(normal) {
                Some(unit) => sub(p, scale(unit, dot(sub(p, point), unit))),
                None => p,
            },
            Collider::Sphere { center, radius } => {
                let offset = sub(p, center);
                let distance = norm(offset);
                if distance == 0.0 {
                    return [center[0] + radius, center[1], center[2]];
                }
                add(center, scale(offset, radius / distance))
            }
            Collider::Capsule { a, b, radius } => {
                let (axis_point, _) = point_segment_closest(p, a, b);
                let offset = sub(p, axis_point);
                let distance = norm(offset);
                if distance == 0.0 {
                    return [axis_point[0] + radius, axis_point[1], axis_point[2]];
                }
                add(axis_point, scale(offset, radius / distance))
            }
        }
    }
}

/// Validate every collider in `colliders`, returning the first error.
pub fn validate_colliders(colliders: &[Collider]) -> Result<(), ContactError> {
    for collider in colliders {
        collider.validate()?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Broad phase (uniform grid)
// ---------------------------------------------------------------------------

/// A uniform-grid cell index.
type Cell = (i64, i64, i64);

/// Grid cell index on one axis. Non-finite coordinates collapse to 0;
/// their primitives never pass the narrow-phase distance test.
fn axis_cell(coordinate: f64, cell_size: f64) -> i64 {
    (coordinate / cell_size).floor() as i64
}

/// Cell containing point `p`.
fn cell_of(p: Vec3, cell_size: f64) -> Cell {
    (
        axis_cell(p[0], cell_size),
        axis_cell(p[1], cell_size),
        axis_cell(p[2], cell_size),
    )
}

/// Axis-aligned bounding box of a point set.
fn aabb_of(points: &[Vec3]) -> (Vec3, Vec3) {
    let mut min = points[0];
    let mut max = points[0];
    for point in &points[1..] {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    (min, max)
}

/// Cell range covering the box `min`–`max`, or `None` when the range
/// exceeds [`GRID_CELLS_PER_QUERY_MAX`] cells (caller falls back to a
/// brute-force scan, keeping grid work bounded).
fn cell_range(min: Vec3, max: Vec3, cell_size: f64) -> Option<(Cell, Cell)> {
    let lo = cell_of(min, cell_size);
    let hi = cell_of(max, cell_size);
    let mut cells: i128 = 1;
    for axis in 0..3 {
        let (lo_axis, hi_axis) = match axis {
            0 => (lo.0, hi.0),
            1 => (lo.1, hi.1),
            _ => (lo.2, hi.2),
        };
        cells *= i128::from(hi_axis) - i128::from(lo_axis) + 1;
        if cells > GRID_CELLS_PER_QUERY_MAX as i128 {
            return None;
        }
    }
    Some((lo, hi))
}

/// Candidate `(vertex, triangle)` pairs whose exact point–triangle
/// distance is at most `thickness`, sorted ascending and deduplicated.
///
/// Pairs where the vertex is a corner of the triangle are excluded.
/// Internally a uniform grid (cell size `thickness`, or 1 when
/// `thickness` is 0) prunes candidates; the emitted set is exactly
/// the narrow-phase result, independent of the grid.
///
/// Total function: triangles with out-of-range indices are skipped,
/// and a negative or non-finite `thickness` yields an empty vector
/// (validate external input with the same checks if a typed error is
/// needed).
pub fn vertex_triangle_pairs(
    positions: &[Vec3],
    triangles: &[[usize; 3]],
    thickness: f64,
) -> Vec<(usize, usize)> {
    if positions.is_empty() || triangles.is_empty() || !thickness.is_finite() || thickness < 0.0 {
        return Vec::new();
    }
    let cell_size = if thickness > 0.0 { thickness } else { 1.0 };
    let mut grid: BTreeMap<Cell, Vec<usize>> = BTreeMap::new();
    for (index, position) in positions.iter().enumerate() {
        grid.entry(cell_of(*position, cell_size))
            .or_default()
            .push(index);
    }
    let thickness2 = thickness * thickness;
    let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (triangle_index, triangle) in triangles.iter().enumerate() {
        if triangle.iter().any(|&corner| corner >= positions.len()) {
            continue;
        }
        let corners = [
            positions[triangle[0]],
            positions[triangle[1]],
            positions[triangle[2]],
        ];
        let (min, max) = aabb_of(&corners);
        let expanded_min = sub(min, [thickness, thickness, thickness]);
        let expanded_max = add(max, [thickness, thickness, thickness]);
        match cell_range(expanded_min, expanded_max, cell_size) {
            Some((lo, hi)) => {
                for cx in lo.0..=hi.0 {
                    for cy in lo.1..=hi.1 {
                        for cz in lo.2..=hi.2 {
                            if let Some(vertices) = grid.get(&(cx, cy, cz)) {
                                for &vertex in vertices {
                                    check_vertex_triangle(
                                        positions,
                                        vertex,
                                        triangle,
                                        &corners,
                                        thickness2,
                                        triangle_index,
                                        &mut pairs,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            None => {
                for vertex in 0..positions.len() {
                    check_vertex_triangle(
                        positions,
                        vertex,
                        triangle,
                        &corners,
                        thickness2,
                        triangle_index,
                        &mut pairs,
                    );
                }
            }
        }
    }
    pairs.into_iter().collect()
}

/// Narrow-phase test for one `(vertex, triangle)` candidate.
fn check_vertex_triangle(
    positions: &[Vec3],
    vertex: usize,
    triangle: &[usize; 3],
    corners: &[Vec3; 3],
    thickness2: f64,
    triangle_index: usize,
    pairs: &mut BTreeSet<(usize, usize)>,
) {
    if triangle.contains(&vertex) {
        return;
    }
    let dist2 = point_triangle_dist2(positions[vertex], corners[0], corners[1], corners[2]);
    if dist2 <= thickness2 {
        pairs.insert((vertex, triangle_index));
    }
}

/// Candidate `(edge, edge)` index pairs whose exact segment–segment
/// distance is at most `thickness`, sorted ascending, deduplicated,
/// and with `first < second` in every pair.
///
/// Pairs of edges sharing a vertex index are excluded. Internally a
/// uniform grid (cell size `thickness`, or 1 when `thickness` is 0)
/// prunes candidates; the emitted set is exactly the narrow-phase
/// result, independent of the grid.
///
/// Total function: edges with out-of-range indices are skipped, and a
/// negative or non-finite `thickness` yields an empty vector.
pub fn edge_edge_pairs(
    positions: &[Vec3],
    edges: &[[usize; 2]],
    thickness: f64,
) -> Vec<(usize, usize)> {
    if positions.is_empty() || edges.is_empty() || !thickness.is_finite() || thickness < 0.0 {
        return Vec::new();
    }
    let cell_size = if thickness > 0.0 { thickness } else { 1.0 };
    // Insert each edge into every cell its thickness-expanded box
    // touches; edges too large for the grid go to an overflow list
    // that is candidate-checked against every other edge.
    let mut grid: BTreeMap<Cell, Vec<usize>> = BTreeMap::new();
    let mut overflow: Vec<usize> = Vec::new();
    for (edge_index, edge) in edges.iter().enumerate() {
        if edge.iter().any(|&endpoint| endpoint >= positions.len()) {
            continue;
        }
        let endpoints = [positions[edge[0]], positions[edge[1]]];
        let (min, max) = aabb_of(&endpoints);
        let expanded_min = sub(min, [thickness, thickness, thickness]);
        let expanded_max = add(max, [thickness, thickness, thickness]);
        match cell_range(expanded_min, expanded_max, cell_size) {
            Some((lo, hi)) => {
                for cx in lo.0..=hi.0 {
                    for cy in lo.1..=hi.1 {
                        for cz in lo.2..=hi.2 {
                            grid.entry((cx, cy, cz)).or_default().push(edge_index);
                        }
                    }
                }
            }
            None => overflow.push(edge_index),
        }
    }
    let thickness2 = thickness * thickness;
    let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (edge_index, edge) in edges.iter().enumerate() {
        if edge.iter().any(|&endpoint| endpoint >= positions.len()) {
            continue;
        }
        let endpoints = [positions[edge[0]], positions[edge[1]]];
        let (min, max) = aabb_of(&endpoints);
        let mut candidates: BTreeSet<usize> = overflow.iter().copied().collect();
        match cell_range(min, max, cell_size) {
            Some((lo, hi)) => {
                for cx in lo.0..=hi.0 {
                    for cy in lo.1..=hi.1 {
                        for cz in lo.2..=hi.2 {
                            if let Some(cell_edges) = grid.get(&(cx, cy, cz)) {
                                candidates.extend(cell_edges.iter().copied());
                            }
                        }
                    }
                }
            }
            None => candidates.extend(0..edges.len()),
        }
        for other in candidates {
            if other < edge_index {
                check_edge_edge(positions, edges, other, edge_index, thickness2, &mut pairs);
            }
        }
    }
    pairs.into_iter().collect()
}

/// Narrow-phase test for one `(edge, edge)` candidate pair.
fn check_edge_edge(
    positions: &[Vec3],
    edges: &[[usize; 2]],
    first: usize,
    second: usize,
    thickness2: f64,
    pairs: &mut BTreeSet<(usize, usize)>,
) {
    let edge_a = edges[first];
    let edge_b = edges[second];
    if edge_a.contains(&edge_b[0]) || edge_a.contains(&edge_b[1]) {
        return; // shares a vertex
    }
    let (dist2, _, _) = segment_segment_dist2(
        positions[edge_a[0]],
        positions[edge_a[1]],
        positions[edge_b[0]],
        positions[edge_b[1]],
    );
    if dist2 <= thickness2 {
        pairs.insert((first, second));
    }
}

// ---------------------------------------------------------------------------
// Divide-and-Truncate (DAT)
// ---------------------------------------------------------------------------

/// First entry of the convex quadratic `f(t) = a·t² + b·t + c` (with
/// `a ≥ 0`, as all distance-squared quadratics here are) into the
/// negative half-line, within `[lo, hi]`. `f` is a squared distance
/// minus a squared radius, so entry is where the moving point first
/// reaches the collider shell. A tangent touch (`f` reaches 0 but
/// never goes negative) is not an entry.
fn quadratic_entry(a: f64, b: f64, c: f64, lo: f64, hi: f64) -> Option<f64> {
    let value = |t: f64| (a * t + b) * t + c;
    if value(lo) < 0.0 {
        return Some(lo);
    }
    if a == 0.0 {
        if b >= 0.0 {
            return None;
        }
        let root = -c / b;
        if root >= lo && root < hi && value(hi) < 0.0 {
            return Some(root);
        }
        return None;
    }
    let discriminant = b * b - 4.0 * a * c;
    if discriminant <= 0.0 {
        return None;
    }
    let sqrt_discriminant = discriminant.sqrt();
    let root_entry = (-b - sqrt_discriminant) / (2.0 * a);
    if !(lo..=hi).contains(&root_entry) {
        return None;
    }
    let root_exit = (-b + sqrt_discriminant) / (2.0 * a);
    let sample = (root_entry + root_exit) * 0.5;
    if sample <= hi && value(sample) < 0.0 {
        return Some(root_entry);
    }
    if value(hi) < 0.0 {
        return Some(root_entry);
    }
    None
}

/// Entry fraction for a point moving `start + α·delta` into the ball
/// of `radius` around `center`. Exact (one quadratic). Returns 0 when
/// the start is already inside, 1 when the segment never enters.
fn sphere_entry(start: Vec3, delta: Vec3, center: Vec3, radius: f64) -> f64 {
    if radius < 0.0 {
        return 0.0;
    }
    let offset = sub(start, center);
    if norm2(offset) < radius * radius {
        return 0.0; // start already inside the expanded ball
    }
    let a = norm2(delta);
    let b = 2.0 * dot(delta, offset);
    let c = norm2(offset) - radius * radius;
    quadratic_entry(a, b, c, 0.0, 1.0).unwrap_or(1.0)
}

/// Entry fraction for a point moving into the capsule of `radius`
/// around the axis segment `a`–`b`. Exact: the squared distance to
/// the axis segment is piecewise quadratic in `α` (sphere cap at `a`,
/// cylindrical side, sphere cap at `b`); the pieces are split where
/// the moving point's axis projection crosses the segment ends, and
/// each piece is solved with [`quadratic_entry`] in order.
fn capsule_entry(start: Vec3, delta: Vec3, a: Vec3, b: Vec3, radius: f64) -> f64 {
    if radius < 0.0 {
        return 0.0;
    }
    let axis = sub(b, a);
    let axis_len2 = norm2(axis);
    if axis_len2 == 0.0 {
        return sphere_entry(start, delta, a, radius);
    }
    let (axis_closest, _) = point_segment_closest(start, a, b);
    if norm2(sub(start, axis_closest)) < radius * radius {
        return 0.0; // start already inside the expanded capsule
    }
    let proj_start = dot(sub(start, a), axis);
    let proj_delta = dot(delta, axis);
    let mut bounds = vec![0.0, 1.0];
    if proj_delta != 0.0 {
        for target in [0.0, axis_len2] {
            let split = (target - proj_start) / proj_delta;
            if split > 0.0 && split < 1.0 {
                bounds.push(split);
            }
        }
    }
    bounds.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
    for window in bounds.windows(2) {
        let (lo, hi) = (window[0], window[1]);
        if hi <= lo {
            continue;
        }
        let mid = (lo + hi) * 0.5;
        let mid_point = add(start, scale(delta, mid));
        let mid_proj = dot(sub(mid_point, a), axis);
        let (qa, qb, qc) = if mid_proj < 0.0 {
            cap_quadratic(start, delta, a, radius)
        } else if mid_proj > axis_len2 {
            cap_quadratic(start, delta, b, radius)
        } else {
            cylinder_quadratic(start, delta, a, axis, axis_len2, radius)
        };
        if let Some(entry) = quadratic_entry(qa, qb, qc, lo, hi) {
            return entry;
        }
    }
    1.0
}

/// Squared-distance-minus-radius² quadratic for a sphere cap centred
/// at `center`, along the motion `start + α·delta`.
fn cap_quadratic(start: Vec3, delta: Vec3, center: Vec3, radius: f64) -> (f64, f64, f64) {
    let offset = sub(start, center);
    (
        norm2(delta),
        2.0 * dot(delta, offset),
        norm2(offset) - radius * radius,
    )
}

/// Squared-distance-minus-radius² quadratic for the cylindrical side
/// of a capsule: distance to the axis *line*, valid while the moving
/// point's projection stays within the axis segment.
fn cylinder_quadratic(
    start: Vec3,
    delta: Vec3,
    a: Vec3,
    axis: Vec3,
    axis_len2: f64,
    radius: f64,
) -> (f64, f64, f64) {
    let offset = sub(start, a);
    let s0 = dot(offset, axis);
    let s1 = dot(delta, axis);
    let qa = (norm2(delta) - s1 * s1 / axis_len2).max(0.0);
    let qb = 2.0 * (dot(delta, offset) - s0 * s1 / axis_len2);
    let qc = norm2(offset) - s0 * s0 / axis_len2 - radius * radius;
    (qa, qb, qc)
}

/// DAT truncation against one plane collider.
fn plane_truncate(start: Vec3, delta: Vec3, point: Vec3, normal: Vec3, margin: f64) -> f64 {
    let Some(unit) = plane_unit_normal(normal) else {
        return 0.0; // invalid collider: fail closed
    };
    let distance_start = dot(sub(start, point), unit);
    if distance_start < margin {
        return 0.0; // start already inside the margin shell
    }
    let rate = dot(delta, unit);
    if rate >= 0.0 {
        return 1.0; // moving away from (or parallel to) the plane
    }
    ((margin - distance_start) / rate).clamp(0.0, 1.0)
}

/// Divide-and-Truncate: the largest fraction `α ∈ [0, 1]` such that
/// the swept segment `start + t·delta` for `t ∈ [0, α]` keeps
/// signed distance at least `margin` from every collider — the
/// vertex moves as far as it safely can and no further.
///
/// Exact for planes and spheres (closed-form quadratic entry) and
/// for capsules (piecewise-quadratic entry over the cap/cylinder
/// regions of the axis segment; see [`capsule_entry`]). No
/// approximation is used.
///
/// Total and fail-closed: if the start already violates the margin
/// for any collider, or any input is invalid (non-finite start/delta,
/// negative or non-finite margin, a collider failing
/// [`Collider::validate`]), the result is `0.0`.
pub fn dat_truncate_vertex(start: Vec3, delta: Vec3, colliders: &[Collider], margin: f64) -> f64 {
    if !vec3_is_finite(start) || !vec3_is_finite(delta) || !margin.is_finite() || margin < 0.0 {
        return 0.0;
    }
    let mut alpha = 1.0_f64;
    for collider in colliders {
        if collider.validate().is_err() {
            return 0.0;
        }
        let collider_alpha = match *collider {
            Collider::Plane { point, normal } => {
                plane_truncate(start, delta, point, normal, margin)
            }
            Collider::Sphere { center, radius } => {
                sphere_entry(start, delta, center, radius + margin)
            }
            Collider::Capsule { a, b, radius } => {
                capsule_entry(start, delta, a, b, radius + margin)
            }
        };
        alpha = alpha.min(collider_alpha);
        if alpha == 0.0 {
            break;
        }
    }
    alpha.clamp(0.0, 1.0)
}

/// [`dat_truncate_vertex`] applied per vertex: `positions[i]` moves
/// by `deltas[i]`, and the returned vector holds each vertex's safe
/// fraction, in index order.
///
/// # Panics
///
/// Panics if `positions` and `deltas` have different lengths — a
/// caller-side invariant, asserted per Tiger Style.
pub fn dat_truncate_all(
    positions: &[Vec3],
    deltas: &[Vec3],
    colliders: &[Collider],
    margin: f64,
) -> Vec<f64> {
    assert_eq!(
        positions.len(),
        deltas.len(),
        "positions and deltas must have equal length"
    );
    positions
        .iter()
        .zip(deltas.iter())
        .map(|(start, delta)| dat_truncate_vertex(*start, *delta, colliders, margin))
        .collect()
}
