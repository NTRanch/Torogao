//! Geometry primitives: closed, outward-wound solids built
//! from scratch (clean-room formulations of the documented
//! Sculta primitive set).
//!
//! Every constructor validates its parameters against the
//! documented ranges and refuses by name (`OpError::Refused`
//! naming the offending parameter) instead of panicking or
//! silently clamping. Every result is watertight, outward
//! wound, and passes `mesh::check_invariants`.
//!
//! Axes: right-handed, Z-up, metres. Solids are centred at the
//! origin unless a doc comment says otherwise.

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use crate::document::OpError;
use crate::mesh::{Face, Mesh};

/// A coordinate axis, used to orient primitives and transforms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

// ----------------------------------------------------------------
// Small vector helpers (mesh.rs keeps its own private copies).
// ----------------------------------------------------------------

type V3 = [f64; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// Unit vector in the direction of `a`; `None` when `a` is
/// (near-)zero or non-finite.
fn unit(a: V3) -> Option<V3> {
    let n = norm(a);
    if n.is_finite() && n > 1e-300 {
        Some(scale(a, 1.0 / n))
    } else {
        None
    }
}

fn refused(why: String) -> OpError {
    OpError::Refused(why)
}

/// Refuse unless `v` is finite and strictly positive; the
/// refusal names the parameter.
fn check_pos(name: &str, v: f64) -> Result<(), OpError> {
    if !v.is_finite() || v <= 0.0 {
        return Err(refused(format!(
            "{name} must be positive and finite, got {v}"
        )));
    }
    Ok(())
}

/// Refuse unless `v` is finite and non-negative.
fn check_nonneg(name: &str, v: f64) -> Result<(), OpError> {
    if !v.is_finite() || v < 0.0 {
        return Err(refused(format!(
            "{name} must be non-negative and finite, got {v}"
        )));
    }
    Ok(())
}

/// Refuse unless `v` is finite.
fn check_finite(name: &str, v: f64) -> Result<(), OpError> {
    if !v.is_finite() {
        return Err(refused(format!("{name} must be finite, got {v}")));
    }
    Ok(())
}

/// Refuse unless `segs` lies in `lo..=hi`; the refusal names
/// the parameter and the documented range.
fn check_segs(name: &str, segs: u32, lo: u32, hi: u32) -> Result<(), OpError> {
    if segs < lo || segs > hi {
        return Err(refused(format!(
            "{name} must be in {lo}..={hi}, got {segs}"
        )));
    }
    Ok(())
}

// ----------------------------------------------------------------
// Mesh builder: appends vertices and triangles, then seals.
// ----------------------------------------------------------------

struct Builder {
    verts: Vec<V3>,
    faces: Vec<Face>,
}

impl Builder {
    fn new() -> Builder {
        Builder {
            verts: Vec::new(),
            faces: Vec::new(),
        }
    }

    fn vert(&mut self, p: V3) -> u32 {
        let idx = self.verts.len() as u32;
        self.verts.push(p);
        idx
    }

    fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.faces.push(Face::new([a, b, c]));
    }

    fn tri_tagged(&mut self, a: u32, b: u32, c: u32, tag: &str) {
        self.faces.push(Face::new([a, b, c]).with_tag(tag));
    }

    fn build(self) -> Mesh {
        Mesh {
            verts: self.verts,
            faces: self.faces,
            materials: Vec::new(),
            uvs: None,
            uvs1: None,
            targets: Vec::new(),
            weights: Vec::new(),
            skin: None,
            joints: None,
            skin_weights: None,
        }
    }
}

/// One ring of `segs` vertices at height `z`, radius `r`,
/// starting at angle 0 on +X and running counter-clockwise
/// seen from +Z. Returns the vertex indices in angle order.
fn ring(b: &mut Builder, r: f64, z: f64, segs: u32) -> Vec<u32> {
    let mut out = Vec::with_capacity(segs as usize);
    for i in 0..segs {
        let a = TAU * (i as f64) / (segs as f64);
        out.push(b.vert([r * a.cos(), r * a.sin(), z]));
    }
    out
}

/// Side wall between a lower ring and an upper ring of equal
/// length, outward wound (the cylinder-side orientation).
fn side_wall(b: &mut Builder, lower: &[u32], upper: &[u32]) {
    let n = lower.len();
    for i in 0..n {
        let j = (i + 1) % n;
        b.tri(lower[i], lower[j], upper[j]);
        b.tri(lower[i], upper[j], upper[i]);
    }
}

/// Re-orient a Z-built mesh so its length lies along `axis`.
/// The maps are cyclic coordinate permutations (determinant
/// +1), so winding and signed volume are preserved.
fn orient(mut mesh: Mesh, axis: Axis) -> Mesh {
    if axis == Axis::Z {
        return mesh;
    }
    for v in &mut mesh.verts {
        *v = match axis {
            Axis::X => [v[2], v[0], v[1]],
            Axis::Y => [v[1], v[2], v[0]],
            Axis::Z => *v,
        };
    }
    mesh
}

// ----------------------------------------------------------------
// Primitives
// ----------------------------------------------------------------

/// A capped cylinder of radius `r` and height `h`, centred at
/// the origin, its length along `axis`. Caps are fans around a
/// centre vertex on each end.
///
/// Refusals: `r` or `h` not positive and finite; `segs`
/// outside 3..=512.
pub fn cyl(r: f64, h: f64, segs: u32, axis: Axis) -> Result<Mesh, OpError> {
    check_pos("cyl r", r)?;
    check_pos("cyl h", h)?;
    check_segs("cyl segs", segs, 3, 512)?;
    let hz = h / 2.0;
    let mut b = Builder::new();
    let lo = ring(&mut b, r, -hz, segs);
    let hi = ring(&mut b, r, hz, segs);
    let cb = b.vert([0.0, 0.0, -hz]);
    let ct = b.vert([0.0, 0.0, hz]);
    side_wall(&mut b, &lo, &hi);
    let n = segs as usize;
    for i in 0..n {
        let j = (i + 1) % n;
        b.tri(cb, lo[j], lo[i]); // bottom cap, facing -Z
        b.tri(ct, hi[i], hi[j]); // top cap, facing +Z
    }
    Ok(orient(b.build(), axis))
}

/// A frustum along Z, centred at the origin: bottom radius
/// `r0` at z = -h/2, top radius `r1` at z = +h/2. `r1 = 0`
/// gives a cone with a single apex vertex (no degenerate
/// triangles); `r0 = 0` gives the inverted cone.
///
/// Refusals: `h` not positive; `r0`/`r1` negative, non-finite,
/// or both zero; `segs` outside 3..=512.
pub fn cone(r0: f64, r1: f64, h: f64, segs: u32) -> Result<Mesh, OpError> {
    check_nonneg("cone r0", r0)?;
    check_nonneg("cone r1", r1)?;
    if r0 == 0.0 && r1 == 0.0 {
        return Err(refused("cone r0 and r1 must not both be zero".to_string()));
    }
    check_pos("cone h", h)?;
    check_segs("cone segs", segs, 3, 512)?;
    let hz = h / 2.0;
    let n = segs as usize;
    let mut b = Builder::new();
    if r0 > 0.0 && r1 > 0.0 {
        let lo = ring(&mut b, r0, -hz, segs);
        let hi = ring(&mut b, r1, hz, segs);
        let cb = b.vert([0.0, 0.0, -hz]);
        let ct = b.vert([0.0, 0.0, hz]);
        side_wall(&mut b, &lo, &hi);
        for i in 0..n {
            let j = (i + 1) % n;
            b.tri(cb, lo[j], lo[i]);
            b.tri(ct, hi[i], hi[j]);
        }
    } else if r1 == 0.0 {
        // Apex on top.
        let lo = ring(&mut b, r0, -hz, segs);
        let cb = b.vert([0.0, 0.0, -hz]);
        let apex = b.vert([0.0, 0.0, hz]);
        for i in 0..n {
            let j = (i + 1) % n;
            b.tri(lo[i], lo[j], apex);
            b.tri(cb, lo[j], lo[i]);
        }
    } else {
        // Apex on the bottom, ring on top.
        let hi = ring(&mut b, r1, hz, segs);
        let ct = b.vert([0.0, 0.0, hz]);
        let apex = b.vert([0.0, 0.0, -hz]);
        for i in 0..n {
            let j = (i + 1) % n;
            b.tri(apex, hi[j], hi[i]);
            b.tri(ct, hi[i], hi[j]);
        }
    }
    Ok(b.build())
}

/// A UV sphere of radius `r` centred at the origin: `segs`
/// longitude sectors, `rings` latitude bands, with a single
/// vertex at each pole.
///
/// Refusals: `r` not positive; `segs` outside 3..=512;
/// `rings` outside the documented 3..=48.
pub fn sphere(r: f64, segs: u32, rings: u32) -> Result<Mesh, OpError> {
    check_pos("sphere r", r)?;
    check_segs("sphere segs", segs, 3, 512)?;
    check_segs("sphere rings", rings, 3, 48)?;
    let n = segs as usize;
    let mut b = Builder::new();
    let bottom = b.vert([0.0, 0.0, -r]);
    // Interior rings j = 1..rings-1, phi measured from -Z.
    let mut ring_idx: Vec<Vec<u32>> = Vec::new();
    for j in 1..rings {
        let phi = std::f64::consts::PI * (j as f64) / (rings as f64);
        let (s, c) = phi.sin_cos();
        ring_idx.push(ring(&mut b, r * s, -r * c, segs));
    }
    let top = b.vert([0.0, 0.0, r]);
    let first = &ring_idx[0];
    for i in 0..n {
        let j = (i + 1) % n;
        b.tri(bottom, first[j], first[i]);
    }
    for band in 0..ring_idx.len() - 1 {
        let (lo, hi) = (&ring_idx[band], &ring_idx[band + 1]);
        side_wall(&mut b, lo, hi);
    }
    let last = &ring_idx[ring_idx.len() - 1];
    for i in 0..n {
        let j = (i + 1) % n;
        b.tri(last[i], last[j], top);
    }
    Ok(b.build())
}

/// An icosphere of radius `r`: an icosahedron whose triangles
/// are split into four per subdivision level, new vertices
/// projected back onto the sphere. Midpoints are welded
/// through an index cache, so the result is watertight with
/// `20 * 4^subdiv` triangles and no poles.
///
/// Refusals: `r` not positive; `subdiv` above the documented
/// maximum of 5.
pub fn icosphere(r: f64, subdiv: u32) -> Result<Mesh, OpError> {
    check_pos("icosphere r", r)?;
    if subdiv > 5 {
        return Err(refused(format!(
            "icosphere subdiv must be in 0..=5, got {subdiv}"
        )));
    }
    let t = (1.0 + 5.0_f64.sqrt()) / 2.0;
    let raw: [V3; 12] = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ];
    // Standard outward-wound icosahedron face list.
    let mut tris: Vec<[u32; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    let mut verts: Vec<V3> = raw
        .iter()
        .map(|p| scale(unit(*p).unwrap_or([0.0, 0.0, 1.0]), r))
        .collect();
    for _ in 0..subdiv {
        let mut cache: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        let mut next: Vec<[u32; 3]> = Vec::with_capacity(tris.len() * 4);
        for tri in &tris {
            let (a, bq, c) = (tri[0], tri[1], tri[2]);
            let ab = midpoint(&mut verts, &mut cache, a, bq, r);
            let bc = midpoint(&mut verts, &mut cache, bq, c, r);
            let ca = midpoint(&mut verts, &mut cache, c, a, r);
            next.push([a, ab, ca]);
            next.push([bq, bc, ab]);
            next.push([c, ca, bc]);
            next.push([ab, bc, ca]);
        }
        tris = next;
    }
    let mut b = Builder::new();
    b.verts = verts;
    for tri in &tris {
        b.tri(tri[0], tri[1], tri[2]);
    }
    Ok(b.build())
}

/// Cached, sphere-projected midpoint of edge `(a, b)`.
fn midpoint(
    verts: &mut Vec<V3>,
    cache: &mut BTreeMap<(u32, u32), u32>,
    a: u32,
    b: u32,
    r: f64,
) -> u32 {
    let key = if a < b { (a, b) } else { (b, a) };
    if let Some(&idx) = cache.get(&key) {
        return idx;
    }
    let mid = scale(add(verts[a as usize], verts[b as usize]), 0.5);
    let p = scale(unit(mid).unwrap_or([0.0, 0.0, 1.0]), r);
    let idx = verts.len() as u32;
    verts.push(p);
    cache.insert(key, idx);
    idx
}

/// A torus around Z, centred at the origin: centreline radius
/// `major`, tube radius `minor`; `segs` segments around the
/// ring, `rings` segments around the tube.
///
/// Refusals: `major`/`minor` not positive; `minor >= major`
/// (self-intersecting spindle torus); `segs` outside the
/// documented 3..=96; `rings` outside 3..=48.
pub fn torus(major: f64, minor: f64, segs: u32, rings: u32) -> Result<Mesh, OpError> {
    check_pos("torus major", major)?;
    check_pos("torus minor", minor)?;
    if minor >= major {
        return Err(refused(format!(
            "torus minor ({minor}) must be smaller than major ({major})"
        )));
    }
    check_segs("torus segs", segs, 3, 96)?;
    check_segs("torus rings", rings, 3, 48)?;
    let mut b = Builder::new();
    let mut grid: Vec<Vec<u32>> = Vec::new();
    for i in 0..segs {
        let u = TAU * (i as f64) / (segs as f64);
        let (cu, su) = u.sin_cos();
        let mut row = Vec::with_capacity(rings as usize);
        for j in 0..rings {
            let v = TAU * (j as f64) / (rings as f64);
            let (cv, sv) = v.sin_cos();
            let rad = major + minor * cv;
            row.push(b.vert([rad * cu, rad * su, minor * sv]));
        }
        grid.push(row);
    }
    for i in 0..segs as usize {
        let i2 = (i + 1) % segs as usize;
        for j in 0..rings as usize {
            let j2 = (j + 1) % rings as usize;
            let (a, bq, c, d) = (grid[i][j], grid[i2][j], grid[i2][j2], grid[i][j2]);
            b.tri(a, bq, c);
            b.tri(a, c, d);
        }
    }
    Ok(b.build())
}

/// A hollow cylinder (pipe) along Z, centred at the origin:
/// outer radius `ro`, inner radius `ri`, height `h`. Outer
/// wall, reversed inner wall (tagged `inner`), and an annulus
/// rim at each end make it a single closed solid.
///
/// Refusals: `ro`/`ri`/`h` not positive; `ri >= ro`; `segs`
/// outside the documented 3..=128.
pub fn pipe(ro: f64, ri: f64, h: f64, segs: u32) -> Result<Mesh, OpError> {
    check_pos("pipe ro", ro)?;
    check_pos("pipe ri", ri)?;
    if ri >= ro {
        return Err(refused(format!(
            "pipe ri ({ri}) must be smaller than ro ({ro})"
        )));
    }
    check_pos("pipe h", h)?;
    check_segs("pipe segs", segs, 3, 128)?;
    let hz = h / 2.0;
    let n = segs as usize;
    let mut b = Builder::new();
    let ob = ring(&mut b, ro, -hz, segs);
    let ot = ring(&mut b, ro, hz, segs);
    let ib = ring(&mut b, ri, -hz, segs);
    let it = ring(&mut b, ri, hz, segs);
    side_wall(&mut b, &ob, &ot); // outer wall
    for i in 0..n {
        let j = (i + 1) % n;
        // Inner wall, reversed so its normals point at the axis.
        b.tri_tagged(ib[i], it[i], it[j], "inner");
        b.tri_tagged(ib[i], it[j], ib[j], "inner");
        // Top annulus rim (+Z) and bottom annulus rim (-Z).
        b.tri(ot[i], ot[j], it[j]);
        b.tri(ot[i], it[j], it[i]);
        b.tri(ob[i], ib[i], ib[j]);
        b.tri(ob[i], ib[j], ob[j]);
    }
    Ok(b.build())
}

// ----------------------------------------------------------------
// revolve
// ----------------------------------------------------------------

/// A lathe solid: `profile` points `(r, z)` revolved around
/// the Z axis with `segs` sectors. The profile is traversed
/// counter-clockwise in the (r, z) plane (outward surface
/// first when read bottom-to-top); a profile whose first and
/// last points coincide is a closed loop and is revolved
/// as-is. An open profile closes to the axis: when the first
/// or last radius is positive, an axis point at that z is
/// added, producing a fan cap.
///
/// Refusals: fewer than 2 profile points; any `r < 0` or
/// non-finite coordinate; consecutive duplicate points;
/// `segs` outside the documented 3..=128.
pub fn revolve(profile: &[(f64, f64)], segs: u32) -> Result<Mesh, OpError> {
    check_segs("revolve segs", segs, 3, 128)?;
    if profile.len() < 2 {
        return Err(refused(format!(
            "revolve profile needs at least 2 points, got {}",
            profile.len()
        )));
    }
    for (i, &(r, z)) in profile.iter().enumerate() {
        if !r.is_finite() || !z.is_finite() {
            return Err(refused(format!(
                "revolve profile point {i} is not finite: ({r}, {z})"
            )));
        }
        if r < 0.0 {
            return Err(refused(format!(
                "revolve profile point {i} has negative r ({r})"
            )));
        }
    }
    let closed = profile.len() > 2 && profile.first() == profile.last();
    let mut pts: Vec<(f64, f64)> = Vec::new();
    if closed {
        pts.extend_from_slice(&profile[..profile.len() - 1]);
    } else {
        if profile[0].0 > 0.0 {
            pts.push((0.0, profile[0].1));
        }
        pts.extend_from_slice(profile);
        if profile[profile.len() - 1].0 > 0.0 {
            pts.push((0.0, profile[profile.len() - 1].1));
        }
    }
    for w in pts.windows(2) {
        if w[0] == w[1] {
            return Err(refused(format!(
                "revolve profile has consecutive duplicate point ({}, {})",
                w[0].0, w[0].1
            )));
        }
    }
    // One node per profile point: an axis vertex, or a ring.
    enum Node {
        Axis(u32),
        Ring(Vec<u32>),
    }
    let mut b = Builder::new();
    let mut nodes: Vec<Node> = Vec::new();
    for &(r, z) in &pts {
        if r == 0.0 {
            let v = b.vert([0.0, 0.0, z]);
            nodes.push(Node::Axis(v));
        } else {
            nodes.push(Node::Ring(ring(&mut b, r, z, segs)));
        }
    }
    let nseg = if closed { nodes.len() } else { nodes.len() - 1 };
    let n = segs as usize;
    for s in 0..nseg {
        let na = &nodes[s];
        let nb = &nodes[(s + 1) % nodes.len()];
        match (na, nb) {
            (Node::Ring(ra), Node::Ring(rb)) => side_wall(&mut b, ra, rb),
            (Node::Axis(ax), Node::Ring(rb)) => {
                for i in 0..n {
                    let j = (i + 1) % n;
                    b.tri(*ax, rb[j], rb[i]);
                }
            }
            (Node::Ring(ra), Node::Axis(ax)) => {
                for i in 0..n {
                    let j = (i + 1) % n;
                    b.tri(ra[i], ra[j], *ax);
                }
            }
            (Node::Axis(_), Node::Axis(_)) => {
                // A segment lying on the axis contributes no surface.
            }
        }
    }
    Ok(b.build())
}

// ----------------------------------------------------------------
// 2D polygon triangulation (ear clipping, with hole bridging)
// ----------------------------------------------------------------

/// Signed area of a 2D loop (positive when counter-clockwise).
fn signed_area(loop_pts: &[(f64, f64)]) -> f64 {
    let mut a = 0.0;
    for i in 0..loop_pts.len() {
        let (x0, y0) = loop_pts[i];
        let (x1, y1) = loop_pts[(i + 1) % loop_pts.len()];
        a += x0 * y1 - x1 * y0;
    }
    a / 2.0
}

fn orient2(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

/// True when segments `p1p2` and `p3p4` cross at a point
/// interior to both (touching at endpoints does not count).
fn segments_properly_cross(p1: (f64, f64), p2: (f64, f64), p3: (f64, f64), p4: (f64, f64)) -> bool {
    let d1 = orient2(p3, p4, p1);
    let d2 = orient2(p3, p4, p2);
    let d3 = orient2(p1, p2, p3);
    let d4 = orient2(p1, p2, p4);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

/// True when `p` lies on segment `ab` (collinear and between),
/// within a small absolute tolerance.
fn point_on_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> bool {
    if orient2(a, b, p).abs() > 1e-12 {
        return false;
    }
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = if dx.abs() > dy.abs() {
        (p.0 - a.0) / dx
    } else if dy != 0.0 {
        (p.1 - a.1) / dy
    } else {
        return false;
    };
    (-1e-12..=1.0 + 1e-12).contains(&t)
}

/// Ray-cast point-in-polygon; boundary counts as inside only
/// when `inclusive` is set.
fn point_in_loop(p: (f64, f64), loop_pts: &[(f64, f64)], inclusive: bool) -> bool {
    let n = loop_pts.len();
    for i in 0..n {
        if point_on_segment(p, loop_pts[i], loop_pts[(i + 1) % n]) {
            return inclusive;
        }
    }
    let mut inside = false;
    for i in 0..n {
        let (x0, y0) = loop_pts[i];
        let (x1, y1) = loop_pts[(i + 1) % n];
        if (y0 > p.1) != (y1 > p.1) {
            let xint = x0 + (p.1 - y0) * (x1 - x0) / (y1 - y0);
            if xint > p.0 {
                inside = !inside;
            }
        }
    }
    inside
}

/// Ear-clipping triangulation of a counter-clockwise loop.
/// `coords` is the point table; `order` is the loop as indices
/// into it (the loop may repeat indices, as bridged hole loops
/// do). Returns triangles as index triples into `coords`, or
/// `None` when no ear can be found (self-intersecting input).
/// Work is bounded: each clip restarts a scan, and a scan that
/// finds no ear fails instead of looping.
fn ear_clip(coords: &[(f64, f64)], order: &[usize]) -> Option<Vec<[usize; 3]>> {
    let mut work: Vec<usize> = order.to_vec();
    let mut tris: Vec<[usize; 3]> = Vec::new();
    while work.len() > 3 {
        let m = work.len();
        let mut clipped = false;
        for i in 0..m {
            let ip = work[(i + m - 1) % m];
            let ic = work[i];
            let inx = work[(i + 1) % m];
            let (p, c, nx) = (coords[ip], coords[ic], coords[inx]);
            if orient2(p, c, nx) <= 0.0 {
                continue; // reflex or collinear corner: not an ear
            }
            let mut blocked = false;
            for &other in &work {
                if other == ip || other == ic || other == inx {
                    continue;
                }
                let q = coords[other];
                if q == p || q == c || q == nx {
                    continue; // coincident with a corner of the ear
                }
                // Strictly inside the ear triangle?
                if orient2(p, c, q) > 0.0 && orient2(c, nx, q) > 0.0 && orient2(nx, p, q) > 0.0 {
                    blocked = true;
                    break;
                }
            }
            if !blocked {
                tris.push([ip, ic, inx]);
                work.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            return None;
        }
    }
    if work.len() == 3 {
        let (a, b, c) = (coords[work[0]], coords[work[1]], coords[work[2]]);
        if orient2(a, b, c) <= 0.0 {
            return None;
        }
        tris.push([work[0], work[1], work[2]]);
    }
    Some(tris)
}

/// Bridge one hole loop into the working polygon. `current` is
/// the merged loop so far (indices into `coords`); `hole` is
/// the hole loop in clockwise order. The bridge joins the
/// hole's rightmost vertex to the nearest visible polygon
/// vertex; the splice walks the hole and returns, so the
/// merged loop stays a single (weakly simple) loop.
fn bridge_hole(
    coords: &[(f64, f64)],
    current: &[usize],
    hole: &[usize],
    holes: &[Vec<usize>],
    outer: &[usize],
) -> Option<Vec<usize>> {
    // Hole attachment point: maximum x, ties broken by maximum y.
    let mut h = hole[0];
    for &idx in hole {
        let p = coords[idx];
        let q = coords[h];
        if p.0 > q.0 || (p.0 == q.0 && p.1 > q.1) {
            h = idx;
        }
    }
    let hp = coords[h];
    // Candidate targets: current polygon vertices, nearest first.
    let mut cands: Vec<usize> = current.to_vec();
    cands.sort_by(|&a, &b| {
        let da = (coords[a].0 - hp.0).powi(2) + (coords[a].1 - hp.1).powi(2);
        let db = (coords[b].0 - hp.0).powi(2) + (coords[b].1 - hp.1).powi(2);
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    });
    cands.dedup();
    let outer_pts: Vec<(f64, f64)> = outer.iter().map(|&i| coords[i]).collect();
    let hole_pts: Vec<Vec<(f64, f64)>> = holes
        .iter()
        .map(|hl| hl.iter().map(|&i| coords[i]).collect())
        .collect();
    'candidate: for v in cands {
        let vp = coords[v];
        if vp == hp {
            continue;
        }
        // The bridge segment must not cross the current polygon.
        for i in 0..current.len() {
            let (a, b) = (current[i], current[(i + 1) % current.len()]);
            if a == v || b == v {
                continue;
            }
            if segments_properly_cross(hp, vp, coords[a], coords[b]) {
                continue 'candidate;
            }
        }
        // Nor any hole loop (its own included, bar edges at H).
        for hl in holes {
            for i in 0..hl.len() {
                let (a, b) = (hl[i], hl[(i + 1) % hl.len()]);
                if a == h || b == h {
                    continue;
                }
                if segments_properly_cross(hp, vp, coords[a], coords[b]) {
                    continue 'candidate;
                }
            }
        }
        // Nor run through another vertex of the current polygon.
        for &w in current {
            if w != v && point_on_segment(coords[w], hp, vp) {
                continue 'candidate;
            }
        }
        // Midpoint must sit in solid material: inside the outer
        // loop and outside (and not on) every hole.
        let mid = ((hp.0 + vp.0) / 2.0, (hp.1 + vp.1) / 2.0);
        if !point_in_loop(mid, &outer_pts, false) {
            continue;
        }
        if hole_pts.iter().any(|hl| point_in_loop(mid, hl, true)) {
            continue;
        }
        // Splice: ... V, hole loop from H around back to H, V, ...
        let pos = current.iter().position(|&x| x == v)?;
        let hpos = hole.iter().position(|&x| x == h)?;
        let mut merged: Vec<usize> = Vec::with_capacity(current.len() + hole.len() + 2);
        merged.extend_from_slice(&current[..=pos]);
        for k in 0..hole.len() {
            merged.push(hole[(hpos + k) % hole.len()]);
        }
        merged.push(h);
        merged.push(v);
        merged.extend_from_slice(&current[pos + 1..]);
        return Some(merged);
    }
    None
}

/// Extrude a 2D polygon (with optional hole loops) between
/// planes `z0` and `z1`. Winding is normalised from signed
/// area (outer counter-clockwise, holes clockwise; either
/// input winding is accepted). Caps are triangulated by ear
/// clipping with holes bridged into the outer loop; walls are
/// built per loop edge and tagged `wall`.
///
/// Refusals: fewer than 3 polygon points; a hole with fewer
/// than 3 points; non-finite coordinates; `z1 <= z0`; a hole
/// that cannot be bridged or a cap that cannot be
/// triangulated (self-intersecting input).
pub fn extrude2d(
    poly: &[(f64, f64)],
    holes: &[Vec<(f64, f64)>],
    z0: f64,
    z1: f64,
) -> Result<Mesh, OpError> {
    if poly.len() < 3 {
        return Err(refused(format!(
            "extrude2d polygon needs at least 3 points, got {}",
            poly.len()
        )));
    }
    for (i, &(x, y)) in poly.iter().enumerate() {
        if !x.is_finite() || !y.is_finite() {
            return Err(refused(format!(
                "extrude2d polygon point {i} is not finite: ({x}, {y})"
            )));
        }
    }
    for (hi, hole) in holes.iter().enumerate() {
        if hole.len() < 3 {
            return Err(refused(format!(
                "extrude2d hole {hi} needs at least 3 points, got {}",
                hole.len()
            )));
        }
        for (i, &(x, y)) in hole.iter().enumerate() {
            if !x.is_finite() || !y.is_finite() {
                return Err(refused(format!(
                    "extrude2d hole {hi} point {i} is not finite: ({x}, {y})"
                )));
            }
        }
    }
    check_finite("extrude2d z0", z0)?;
    check_finite("extrude2d z1", z1)?;
    if z1 <= z0 {
        return Err(refused(format!(
            "extrude2d z1 ({z1}) must be greater than z0 ({z0})"
        )));
    }
    // Normalise windings: outer CCW, holes CW.
    let mut outer_pts: Vec<(f64, f64)> = poly.to_vec();
    if signed_area(&outer_pts) < 0.0 {
        outer_pts.reverse();
    }
    if signed_area(&outer_pts) == 0.0 {
        return Err(refused("extrude2d polygon has zero area".to_string()));
    }
    let mut hole_pts: Vec<Vec<(f64, f64)>> = Vec::new();
    for hole in holes {
        let mut hp = hole.clone();
        if signed_area(&hp) > 0.0 {
            hp.reverse();
        }
        if signed_area(&hp) == 0.0 {
            return Err(refused("extrude2d hole has zero area".to_string()));
        }
        hole_pts.push(hp);
    }
    // Point table: outer points first, then each hole's points.
    let mut coords: Vec<(f64, f64)> = outer_pts.clone();
    let outer_idx: Vec<usize> = (0..outer_pts.len()).collect();
    let mut hole_idx: Vec<Vec<usize>> = Vec::new();
    for hp in &hole_pts {
        let start = coords.len();
        coords.extend_from_slice(hp);
        hole_idx.push((start..start + hp.len()).collect());
    }
    // Merge holes into one loop, then triangulate the caps.
    let mut merged: Vec<usize> = outer_idx.clone();
    for hl in &hole_idx {
        merged = bridge_hole(&coords, &merged, hl, &hole_idx, &outer_idx).ok_or_else(|| {
            refused("extrude2d: could not bridge a hole into the outer polygon".to_string())
        })?;
    }
    let cap_tris = ear_clip(&coords, &merged).ok_or_else(|| {
        refused("extrude2d: cap triangulation failed (self-intersecting polygon?)".to_string())
    })?;
    // Vertices: a bottom and a top copy of every point.
    let mut b = Builder::new();
    let bot: Vec<u32> = coords.iter().map(|&(x, y)| b.vert([x, y, z0])).collect();
    let top: Vec<u32> = coords.iter().map(|&(x, y)| b.vert([x, y, z1])).collect();
    for t in &cap_tris {
        b.tri(top[t[0]], top[t[1]], top[t[2]]); // top cap, +Z
        b.tri(bot[t[0]], bot[t[2]], bot[t[1]]); // bottom cap, -Z
    }
    // Walls along every loop edge (outer CCW, holes CW — the
    // same quad orientation serves both, as the hole's outward
    // direction is into its void).
    let wall = |b: &mut Builder, loop_idx: &[usize]| {
        for i in 0..loop_idx.len() {
            let (a, c) = (loop_idx[i], loop_idx[(i + 1) % loop_idx.len()]);
            b.tri_tagged(bot[a], bot[c], top[c], "wall");
            b.tri_tagged(bot[a], top[c], top[a], "wall");
        }
    };
    wall(&mut b, &outer_idx);
    for hl in &hole_idx {
        wall(&mut b, hl);
    }
    Ok(b.build())
}

// ----------------------------------------------------------------
// loft
// ----------------------------------------------------------------

/// Resample a closed ring to `n` points spaced by perimeter
/// arc length, starting at the ring's first point.
fn resample_ring(ring: &[(f64, f64)], n: usize) -> Vec<(f64, f64)> {
    let m = ring.len();
    let mut cum: Vec<f64> = vec![0.0; m + 1];
    for i in 0..m {
        let (x0, y0) = ring[i];
        let (x1, y1) = ring[(i + 1) % m];
        cum[i + 1] = cum[i] + ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
    }
    let total = cum[m];
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(n);
    let mut seg = 0usize;
    for k in 0..n {
        let target = total * (k as f64) / (n as f64);
        while seg + 1 < m && cum[seg + 1] < target {
            seg += 1;
        }
        let (x0, y0) = ring[seg % m];
        let (x1, y1) = ring[(seg + 1) % m];
        let span = cum[seg + 1] - cum[seg];
        let t = if span > 0.0 {
            (target - cum[seg]) / span
        } else {
            0.0
        };
        out.push((x0 + (x1 - x0) * t, y0 + (y1 - y0) * t));
    }
    out
}

/// Loft a solid through `sections`, each a `(z, ring)` pair
/// with the ring a list of `(x, y)` points. Rings are
/// normalised to counter-clockwise. Equal-size rings connect
/// corner-to-corner directly; unequal rings are resampled to
/// `segs` points by perimeter arc length — unless `exact` is
/// set, in which case unequal counts refuse. Both ends are
/// capped with a fan to the ring centroid.
///
/// Refusals: fewer than 2 sections; a ring with fewer than 3
/// points or zero area; non-finite coordinates; `exact` with
/// mismatched ring sizes; `segs` outside the documented
/// 8..=128 when resampling is needed.
pub fn loft(sections: &[(f64, Vec<(f64, f64)>)], segs: u32, exact: bool) -> Result<Mesh, OpError> {
    if sections.len() < 2 {
        return Err(refused(format!(
            "loft needs at least 2 sections, got {}",
            sections.len()
        )));
    }
    let mut rings: Vec<(f64, Vec<(f64, f64)>)> = Vec::new();
    for (si, (z, ring)) in sections.iter().enumerate() {
        check_finite("loft section z", *z)?;
        if ring.len() < 3 {
            return Err(refused(format!(
                "loft section {si} ring needs at least 3 points, got {}",
                ring.len()
            )));
        }
        for (i, &(x, y)) in ring.iter().enumerate() {
            if !x.is_finite() || !y.is_finite() {
                return Err(refused(format!(
                    "loft section {si} point {i} is not finite: ({x}, {y})"
                )));
            }
        }
        let mut r = ring.clone();
        let area = signed_area(&r);
        if area == 0.0 {
            return Err(refused(format!("loft section {si} ring has zero area")));
        }
        if area < 0.0 {
            r.reverse();
        }
        rings.push((*z, r));
    }
    let counts_differ = rings.iter().any(|(_, r)| r.len() != rings[0].1.len());
    if counts_differ {
        if exact {
            return Err(refused(
                "loft exact=true but section rings have different point counts".to_string(),
            ));
        }
        check_segs("loft segs", segs, 8, 128)?;
        for (_, r) in &mut rings {
            *r = resample_ring(r, segs as usize);
        }
    }
    let mut b = Builder::new();
    let mut grids: Vec<Vec<u32>> = Vec::new();
    for (z, r) in &rings {
        let mut row = Vec::with_capacity(r.len());
        for &(x, y) in r {
            row.push(b.vert([x, y, *z]));
        }
        grids.push(row);
    }
    for s in 0..grids.len() - 1 {
        let (lo, hi) = (&grids[s], &grids[s + 1]);
        side_wall(&mut b, lo, hi);
    }
    // End caps: fans to each end ring's centroid.
    let cap = |b: &mut Builder, si: usize, top: bool| {
        let (z, r) = &rings[si];
        let (mut cx, mut cy) = (0.0, 0.0);
        for &(x, y) in r {
            cx += x / r.len() as f64;
            cy += y / r.len() as f64;
        }
        let centre = b.vert([cx, cy, *z]);
        let row = &grids[si];
        for i in 0..row.len() {
            let j = (i + 1) % row.len();
            if top {
                b.tri(centre, row[i], row[j]);
            } else {
                b.tri(centre, row[j], row[i]);
            }
        }
    };
    cap(&mut b, 0, false);
    let last = rings.len() - 1;
    cap(&mut b, last, true);
    Ok(b.build())
}

// ----------------------------------------------------------------
// Parallel-transport frames, tube, arc_tube, sweep
// ----------------------------------------------------------------

/// Parallel-transport frames for a polyline: one `(normal,
/// binormal)` pair per segment, propagated by projecting the
/// previous normal onto the plane perpendicular to the next
/// tangent (stable for any bend short of an exact reversal,
/// where a fresh perpendicular is chosen). Straight paths keep
/// a constant frame — no twist blowups.
fn pt_frames(path: &[V3]) -> Result<Vec<(V3, V3)>, OpError> {
    let nseg = path.len() - 1;
    let mut tangents: Vec<V3> = Vec::with_capacity(nseg);
    for i in 0..nseg {
        let d = sub(path[i + 1], path[i]);
        let t = unit(d).ok_or_else(|| {
            refused(format!(
                "path points {i} and {} coincide; no tangent",
                i + 1
            ))
        })?;
        tangents.push(t);
    }
    // Initial normal: perpendicular to the first tangent,
    // built from the tangent's smallest component axis.
    let t0 = tangents[0];
    let mut axis = [1.0, 0.0, 0.0];
    if t0[1].abs() < t0[0].abs() {
        axis = [0.0, 1.0, 0.0];
    }
    if t0[2].abs() < t0[axis_index(axis)].abs() {
        axis = [0.0, 0.0, 1.0];
    }
    let mut normal = unit(cross(t0, axis))
        .ok_or_else(|| refused("path: could not build an initial frame".to_string()))?;
    let mut frames: Vec<(V3, V3)> = Vec::with_capacity(nseg);
    for t in &tangents {
        // Parallel transport: remove the tangential component.
        let projected = sub(normal, scale(*t, dot(normal, *t)));
        // Degeneracy guard: when the new tangent is (near-)
        // parallel or antiparallel to the carried normal, the
        // projection cancels down to floating-point noise
        // (norm ~1e-16, far above `unit`'s 1e-300 threshold).
        // Normalising that noise resurrects a "normal" that
        // is parallel to the tangent, so the binormal
        // cross(t, n) collapses to zero and every second
        // profile point of the ring lands on its neighbour —
        // the degenerate-face pattern seen at closed-sweep
        // seams whose path turns back against the frame.
        // Treat a projection below 1e-9 (both vectors are
        // unit, so this is a sine threshold) as degenerate
        // and take the perpendicular fallback instead.
        normal = if norm(projected) > 1e-9 {
            unit(projected).ok_or_else(|| refused("path: could not build a frame".to_string()))?
        } else {
            // Tangent (anti-)parallel to the frame: pick any
            // perpendicular and continue.
            let a = if t[0].abs() < 0.9 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            unit(cross(*t, a))
                .ok_or_else(|| refused("path: could not build a frame".to_string()))?
        };
        frames.push((normal, cross(*t, normal)));
    }
    Ok(frames)
}

fn axis_index(axis: V3) -> usize {
    if axis[0] == 1.0 {
        0
    } else if axis[1] == 1.0 {
        1
    } else {
        2
    }
}

/// A circular tube of radius `r` swept along the polyline
/// `path`, using parallel-transport frames, with fan caps at
/// both ends. `segs` is the number of sides around the tube.
///
/// Refusals: path shorter than 2 points; consecutive path
/// points that coincide; non-finite path points; `r` not
/// positive; `segs` outside 3..=512.
pub fn tube(path: &[V3], r: f64, segs: u32) -> Result<Mesh, OpError> {
    check_pos("tube r", r)?;
    check_segs("tube segs", segs, 3, 512)?;
    if path.len() < 2 {
        return Err(refused(format!(
            "tube path needs at least 2 points, got {}",
            path.len()
        )));
    }
    for (i, p) in path.iter().enumerate() {
        for (k, c) in p.iter().enumerate() {
            check_finite(&format!("tube path point {i} component {k}"), *c)?;
        }
    }
    let frames = pt_frames(path)?;
    let n = segs as usize;
    let mut b = Builder::new();
    // Ring i sits at path point i and uses segment i's frame
    // (the last ring reuses the final segment's frame).
    let mut rings: Vec<Vec<u32>> = Vec::new();
    for (i, p) in path.iter().enumerate() {
        let (nrm, bin) = frames[usize::min(i, frames.len() - 1)];
        let mut row = Vec::with_capacity(n);
        for k in 0..n {
            let a = TAU * (k as f64) / (segs as f64);
            let (s, c) = a.sin_cos();
            let off = add(scale(nrm, c * r), scale(bin, s * r));
            row.push(b.vert(add(*p, off)));
        }
        rings.push(row);
    }
    for s in 0..rings.len() - 1 {
        let (lo, hi) = (&rings[s], &rings[s + 1]);
        side_wall(&mut b, lo, hi);
    }
    let c0 = b.vert(path[0]);
    let c1 = b.vert(path[path.len() - 1]);
    for i in 0..n {
        let j = (i + 1) % n;
        b.tri(c0, rings[0][j], rings[0][i]);
        let last = &rings[rings.len() - 1];
        b.tri(c1, last[i], last[j]);
    }
    Ok(b.build())
}

/// A tube of radius `r` swept along an elliptical arc in the
/// XZ plane: centre `center`, radii `rx` (x) and `rz` (z),
/// from `start_deg` to `end_deg` (degrees). The arc is sampled
/// with `segs` segments and built through [`tube`], which also
/// supplies the cross-section resolution.
///
/// Refusals: `rx`, `rz` or `r` not positive; non-finite
/// centre or angles; `end_deg <= start_deg`; an arc span over
/// 360 degrees; `segs` outside 3..=512.
pub fn arc_tube(
    center: V3,
    rx: f64,
    rz: f64,
    start_deg: f64,
    end_deg: f64,
    r: f64,
    segs: u32,
) -> Result<Mesh, OpError> {
    check_pos("arc_tube rx", rx)?;
    check_pos("arc_tube rz", rz)?;
    check_pos("arc_tube r", r)?;
    check_segs("arc_tube segs", segs, 3, 512)?;
    for (k, c) in center.iter().enumerate() {
        check_finite(&format!("arc_tube center component {k}"), *c)?;
    }
    check_finite("arc_tube start_deg", start_deg)?;
    check_finite("arc_tube end_deg", end_deg)?;
    if end_deg <= start_deg {
        return Err(refused(format!(
            "arc_tube end_deg ({end_deg}) must be greater than start_deg ({start_deg})"
        )));
    }
    if end_deg - start_deg > 360.0 {
        return Err(refused(format!(
            "arc_tube arc span must be at most 360 degrees, got {}",
            end_deg - start_deg
        )));
    }
    let mut path: Vec<V3> = Vec::with_capacity(segs as usize + 1);
    for i in 0..=segs {
        let a = (start_deg + (end_deg - start_deg) * (i as f64) / (segs as f64)).to_radians();
        let (s, c) = a.sin_cos();
        path.push([center[0] + rx * c, center[1], center[2] + rz * s]);
    }
    tube(&path, r, segs)
}

/// Sweep a 2D `profile` polygon along a 3D `path` with
/// parallel-transport frames. The profile is placed in the
/// frame's (normal, binormal) plane, scaled linearly from 1
/// at the start to `scale_end` at the end, and twisted by a
/// total of `twist_deg` degrees along the path. Caps are
/// added at both ends unless `closed` is set, in which case
/// the last ring connects back to the first and there are no
/// caps (the closing ring keeps scale 1 / twist 0, so a
/// non-unity `scale_end` or non-multiple-of-360 `twist_deg`
/// shows as a seam step).
///
/// Refusals: profile with fewer than 3 points or zero area;
/// path shorter than 2 points (3 when `closed`); consecutive
/// path points that coincide; non-finite inputs;
/// `scale_end` not positive.
pub fn sweep(
    profile: &[(f64, f64)],
    path: &[V3],
    scale_end: f64,
    twist_deg: f64,
    closed: bool,
) -> Result<Mesh, OpError> {
    if profile.len() < 3 {
        return Err(refused(format!(
            "sweep profile needs at least 3 points, got {}",
            profile.len()
        )));
    }
    for (i, &(x, y)) in profile.iter().enumerate() {
        if !x.is_finite() || !y.is_finite() {
            return Err(refused(format!(
                "sweep profile point {i} is not finite: ({x}, {y})"
            )));
        }
    }
    let mut prof: Vec<(f64, f64)> = profile.to_vec();
    let area = signed_area(&prof);
    if area == 0.0 {
        return Err(refused("sweep profile has zero area".to_string()));
    }
    if area < 0.0 {
        prof.reverse();
    }
    let min_path = if closed { 3 } else { 2 };
    if path.len() < min_path {
        return Err(refused(format!(
            "sweep path needs at least {min_path} points, got {}",
            path.len()
        )));
    }
    for (i, p) in path.iter().enumerate() {
        for (k, c) in p.iter().enumerate() {
            check_finite(&format!("sweep path point {i} component {k}"), *c)?;
        }
    }
    if !scale_end.is_finite() || scale_end <= 0.0 {
        return Err(refused(format!(
            "sweep scale_end must be positive and finite, got {scale_end}"
        )));
    }
    check_finite("sweep twist_deg", twist_deg)?;
    // Frames: for a closed path, append the wrap segment.
    let mut frame_path: Vec<V3> = path.to_vec();
    if closed {
        frame_path.push(path[0]);
    }
    let frames = pt_frames(&frame_path)?;
    let npts = path.len();
    let denom = if closed {
        npts as f64
    } else {
        (npts - 1) as f64
    };
    let mut b = Builder::new();
    let mut rings: Vec<Vec<u32>> = Vec::new();
    for (i, p) in path.iter().enumerate() {
        let s = (i as f64) / denom;
        let sc = 1.0 + (scale_end - 1.0) * s;
        let tw = (twist_deg * s).to_radians();
        let (ct, st) = tw.sin_cos();
        let (nrm, bin) = frames[usize::min(i, frames.len() - 1)];
        let mut row = Vec::with_capacity(prof.len());
        for &(x, y) in &prof {
            let (rx, ry) = ((x * ct - y * st) * sc, (x * st + y * ct) * sc);
            let off = add(scale(nrm, rx), scale(bin, ry));
            row.push(b.vert(add(*p, off)));
        }
        rings.push(row);
    }
    let nseg = if closed { npts } else { npts - 1 };
    for s in 0..nseg {
        let lo = &rings[s];
        let hi = &rings[(s + 1) % npts];
        side_wall(&mut b, lo, hi);
    }
    if !closed {
        // Caps from an ear-clipped triangulation of the profile.
        let order: Vec<usize> = (0..prof.len()).collect();
        let tris = ear_clip(&prof, &order).ok_or_else(|| {
            refused("sweep: profile triangulation failed (self-intersecting profile?)".to_string())
        })?;
        for t in &tris {
            b.tri(rings[0][t[0]], rings[0][t[2]], rings[0][t[1]]);
            let last = &rings[npts - 1];
            b.tri(last[t[0]], last[t[1]], last[t[2]]);
        }
    }
    Ok(b.build())
}
