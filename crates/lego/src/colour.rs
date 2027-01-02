//! Colour transfer: one flat UV per brick.
//!
//! The rule, as measured against the shipped scene's own evaluated
//! output (see LEGO.md): find the surface triangle nearest the
//! brick's centre (by closest-point distance); the brick's UV is
//! the UV of **that triangle's corner nearest the centre**. The
//! whole brick then renders in the single texel the source texture
//! has at that UV — per-brick flat colour, no palette quantisation
//! anywhere in the chain.
//!
//! This is the behaviour of the source group's Sample Nearest →
//! Sample Index chain. It is *not* the globally nearest corner:
//! the two rules agree on only 58% of the shipped scene's bricks.
//! On bricks whose centre is equidistant from two surface sheets
//! (3,472 of 11,498 in the shipped scene — thin walls and paired
//! shells), the nearest triangle is an exact tie; this crate breaks
//! ties by lowest triangle index, then lowest corner, which agrees
//! with Blender's BVH traversal on 95% of tied bricks and on 100%
//! of untied bricks. BVH traversal order is an implementation
//! artefact, not a rule, so the residual 1.4% is reported in the
//! build record rather than chased.

use crate::mesh::Mesh;

/// The colour UV for a brick centred at `point`, per the rule in
/// the module docs. Brute force over all triangles: the meshes this
/// converter serves are small, the loop is fixed-order `f64`
/// arithmetic, and ties resolve by lowest index because the scan
/// only replaces the incumbent on a strictly smaller distance.
/// Call only on a validated mesh.
pub fn nearest_corner_uv(mesh: &Mesh, point: [f64; 3]) -> [f64; 2] {
    let mut best_dist = f64::INFINITY;
    let mut best_tri = 0usize;
    for (t, tri) in mesh.triangles.iter().enumerate() {
        let a = mesh.positions[tri[0] as usize];
        let b = mesh.positions[tri[1] as usize];
        let c = mesh.positions[tri[2] as usize];
        let closest = closest_point_on_triangle(point, a, b, c);
        let d = dist2(closest, point);
        if d < best_dist {
            best_dist = d;
            best_tri = t;
        }
    }
    let tri = mesh.triangles[best_tri];
    let mut best_corner = 0usize;
    let mut best_corner_dist = f64::INFINITY;
    for (k, &vi) in tri.iter().enumerate() {
        let d = dist2(mesh.positions[vi as usize], point);
        if d < best_corner_dist {
            best_corner_dist = d;
            best_corner = k;
        }
    }
    mesh.corner_uvs[3 * best_tri + best_corner]
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// The closest point on triangle `(a, b, c)` to `p` (Ericson's
/// region tests, *Real-Time Collision Detection* §5.1.5).
fn closest_point_on_triangle(p: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> [f64; 3] {
    fn sub(u: [f64; 3], v: [f64; 3]) -> [f64; 3] {
        [u[0] - v[0], u[1] - v[1], u[2] - v[2]]
    }
    fn dot(u: [f64; 3], v: [f64; 3]) -> f64 {
        u[0] * v[0] + u[1] * v[1] + u[2] * v[2]
    }
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]];
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub(c, b);
        return [b[0] + w * bc[0], b[1] + w * bc[1], b[2] + w * bc[2]];
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ]
}
