//! The Geometry Nodes graph IR and its evaluator (GN evaluation
//! programme, stage S1).
//!
//! A `Graph` is a flat list of nodes in construction order; edges are
//! node ids stored in the consuming node (the geofunc runtime's
//! procfunc layer builds the same shape imperatively — a node value
//! IS its output socket). Evaluation is demand-driven from a root id
//! with memoisation, mirroring `asm.lower`'s demand-driven walk.
//!
//! Node set, per the census (§4.3 of the programme account) as
//! exercised by the S1 examples: Mesh Cube / Cylinder / Cone / UV
//! Sphere, Curve Primitive Line / Circle, Curve Quadratic Bezier
//! (S2b, for the sweep word), Set Curve Radius (the
//! two-endpoint field form the cone(along=) graph uses), Curve to
//! Mesh, Transform Geometry in both of Blender's routes (Components
//! and the exact quarter-turn Combine Matrix route — the choice is
//! made by the word layer, `words::transform`, exactly as
//! `cad.transform` makes it), Join Geometry, and Flip Faces (the
//! mirror word's second half).
//!
//! Primitive generation is float32 throughout, matching Blender's
//! evaluated arrays bit-for-bit where the gate can measure it:
//!   * mesh-primitive circle points (cylinder / cone rings)
//!     accumulate their angle in float32 (`angle += step`,
//!     step = float32(2π)/n) — fitted bit-exact against Blender
//!     5.0.1 probes on this programme's seat;
//!   * the Curve Primitive Circle and the UV sphere recompute the
//!     angle per point (`angle = i * step`); the sphere's azimuth
//!     starts one step in (first ring point at azimuth = step, last
//!     at 2π) and its polar angle is `ring * step` — both fitted
//!     bit-exact against the same probes, at the indices where the
//!     two forms diverge.

use crate::mesh::{Curve, Mesh};

pub type NodeId = u32;

#[derive(Clone, Debug)]
pub enum Node {
    MeshCube {
        size: [f32; 3],
    },
    MeshCylinder {
        vertices: u32,
        radius: f32,
        depth: f32,
    },
    MeshCone {
        vertices: u32,
        radius_top: f32,
        radius_bottom: f32,
        depth: f32,
    },
    MeshUvSphere {
        segments: u32,
        rings: u32,
        radius: f32,
    },
    CurveLine {
        start: [f32; 3],
        end: [f32; 3],
    },
    /// GeometryNodeCurveQuadraticBezier: a single quadratic Bezier
    /// segment through `start` / `middle` / `end`, evaluated at
    /// `resolution` steps (resolution + 1 evaluated points).
    CurveQuadraticBezier {
        start: [f32; 3],
        middle: [f32; 3],
        end: [f32; 3],
        resolution: u32,
    },
    CurveCircle {
        resolution: u32,
        radius: f32,
    },
    /// Set Curve Radius with a field that is linear in Spline
    /// Parameter: `radius_start` at factor 0, `radius_end` at factor 1.
    SetCurveRadius {
        curve: NodeId,
        radius_start: f32,
        radius_end: f32,
    },
    CurveToMesh {
        curve: NodeId,
        profile: NodeId,
        fill_caps: bool,
    },
    /// GeometryNodeTransform, Components mode.
    Transform {
        input: NodeId,
        translation: [f32; 3],
        rotation: [f32; 3],
        scale: [f32; 3],
    },
    /// GeometryNodeTransform in Matrix mode (FunctionNodeCombineMatrix
    /// feeding Transform Geometry): rows of the 4x4 matrix.
    TransformByMatrix {
        input: NodeId,
        matrix: [[f32; 4]; 4],
    },
    JoinGeometry {
        inputs: Vec<NodeId>,
    },
    FlipFaces {
        input: NodeId,
    },
}

#[derive(Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
}

impl Graph {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add(&mut self, node: Node) -> NodeId {
        let id = self.nodes.len() as NodeId;
        self.nodes.push(node);
        id
    }
}

enum Value {
    Mesh(Mesh),
    Curve(Curve),
}

/// Evaluate the graph at `root` to a mesh (the graph's geometry
/// output). Panics on a type error — graphs are built by the word
/// layer, which only wires geometry into geometry sockets.
pub fn evaluate(graph: &Graph, root: NodeId) -> Mesh {
    let mut memo: Vec<Option<Value>> = graph.nodes.iter().map(|_| None).collect();
    match eval(graph, root, &mut memo) {
        Value::Mesh(m) => m,
        Value::Curve(_) => panic!("gnir: root node is a curve, not geometry"),
    }
}

fn eval(graph: &Graph, id: NodeId, memo: &mut Vec<Option<Value>>) -> Value {
    if let Some(v) = &memo[id as usize] {
        return match v {
            Value::Mesh(m) => Value::Mesh(m.clone()),
            Value::Curve(c) => Value::Curve(c.clone()),
        };
    }
    let node = graph.nodes[id as usize].clone();
    let v = match node {
        Node::MeshCube { size } => Value::Mesh(mesh_cube(size)),
        Node::MeshCylinder {
            vertices,
            radius,
            depth,
        } => Value::Mesh(mesh_cylinder(vertices, radius, depth)),
        Node::MeshCone {
            vertices,
            radius_top,
            radius_bottom,
            depth,
        } => Value::Mesh(mesh_cone(vertices, radius_top, radius_bottom, depth)),
        Node::MeshUvSphere {
            segments,
            rings,
            radius,
        } => Value::Mesh(mesh_uv_sphere(segments, rings, radius)),
        Node::CurveLine { start, end } => Value::Curve(Curve::line(start, end)),
        Node::CurveQuadraticBezier {
            start,
            middle,
            end,
            resolution,
        } => Value::Curve(Curve {
            points: quadratic_bezier_points(start, middle, end, resolution),
            cyclic: false,
            radius: None,
        }),
        Node::CurveCircle { resolution, radius } => {
            let pts = circle_points_indexed(resolution, radius)
                .into_iter()
                .map(|p| [p[0], p[1], 0.0])
                .collect();
            Value::Curve(Curve::circle(pts))
        }
        Node::SetCurveRadius {
            curve,
            radius_start,
            radius_end,
        } => match eval(graph, curve, memo) {
            Value::Curve(mut c) => {
                c.radius = Some((radius_start, radius_end));
                Value::Curve(c)
            }
            _ => panic!("gnir: Set Curve Radius on a non-curve"),
        },
        Node::CurveToMesh {
            curve,
            profile,
            fill_caps,
        } => {
            let c = match eval(graph, curve, memo) {
                Value::Curve(c) => c,
                _ => panic!("gnir: Curve to Mesh curve input is not a curve"),
            };
            let p = match eval(graph, profile, memo) {
                Value::Curve(p) => p,
                _ => panic!("gnir: Curve to Mesh profile input is not a curve"),
            };
            Value::Mesh(curve_to_mesh(&c, &p, fill_caps))
        }
        Node::Transform {
            input,
            translation,
            rotation,
            scale,
        } => {
            let m = mesh_input(graph, input, memo);
            Value::Mesh(transform_components(&m, translation, rotation, scale))
        }
        Node::TransformByMatrix { input, matrix } => {
            let m = mesh_input(graph, input, memo);
            Value::Mesh(transform_matrix(&m, &matrix))
        }
        Node::JoinGeometry { inputs } => {
            let mut out = Mesh::new();
            for i in inputs {
                let m = mesh_input(graph, i, memo);
                out.join_append(&m);
            }
            Value::Mesh(out)
        }
        Node::FlipFaces { input } => {
            let mut m = mesh_input(graph, input, memo);
            flip_faces(&mut m);
            Value::Mesh(m)
        }
    };
    memo[id as usize] = Some(match &v {
        Value::Mesh(m) => Value::Mesh(m.clone()),
        Value::Curve(c) => Value::Curve(c.clone()),
    });
    v
}

fn mesh_input(graph: &Graph, id: NodeId, memo: &mut Vec<Option<Value>>) -> Mesh {
    match eval(graph, id, memo) {
        Value::Mesh(m) => m,
        Value::Curve(_) => panic!("gnir: curve wired into a geometry socket"),
    }
}

// ------------------------------------------------------------- circles

/// Circle points in the XY plane, Blender's evaluated order and
/// float32 arithmetic: the angle accumulates (`angle += step`) rather
/// than being recomputed per point — fitted bit-exact against the
/// Blender 5.0.1 cylinder/curve-circle probes (12 points, radius 0.5:
/// 12/12 points identical, including the accumulated-error points at
/// indices 6..11 that a per-point angle gets wrong).
pub fn circle_points(n: u32, radius: f32) -> Vec<[f32; 2]> {
    let step = (2.0 * std::f32::consts::PI) / n as f32;
    let mut angle = 0.0f32;
    let mut out = Vec::with_capacity(n as usize);
    for _ in 0..n {
        out.push([radius * angle.cos(), radius * angle.sin()]);
        angle += step;
    }
    out
}

/// Circle points the way the Curve Primitive Circle and the UV
/// Sphere generate them: the angle is recomputed per point
/// (`angle = i * step`, float32) rather than accumulated — the two
/// Blender generators genuinely differ here, and both forms are
/// fitted bit-exact against the 5.0.1 probes (curve circle at
/// indices 6..11, where the forms diverge; sphere rings likewise).
pub fn circle_points_indexed(n: u32, radius: f32) -> Vec<[f32; 2]> {
    let step = (2.0 * std::f32::consts::PI) / n as f32;
    (0..n)
        .map(|i| {
            let angle = i as f32 * step;
            [radius * angle.cos(), radius * angle.sin()]
        })
        .collect()
}

// ------------------------------------------------------------- primitives

/// GeometryNodeMeshCube: centred on the origin, `size` the full
/// extents. Vertex order is x-fastest binary order; the face list is
/// Blender's evaluated order (probed).
pub fn mesh_cube(size: [f32; 3]) -> Mesh {
    let h = [size[0] * 0.5, size[1] * 0.5, size[2] * 0.5];
    let mut m = Mesh::new();
    for i in 0..8u32 {
        m.verts.push([
            if i & 1 == 0 { -h[0] } else { h[0] },
            if i & 2 == 0 { -h[1] } else { h[1] },
            if i & 4 == 0 { -h[2] } else { h[2] },
        ]);
    }
    for ring in [
        [0, 2, 3, 1],
        [0, 1, 5, 4],
        [4, 5, 7, 6],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ] {
        m.push_poly(&ring, false);
    }
    m
}

/// GeometryNodeMeshCylinder (Fill Type NGON, one side / fill segment):
/// the top ring (z = +depth/2) first, then the bottom ring; the top
/// cap, the side quads, then the bottom cap in reverse ring order.
pub fn mesh_cylinder(vertices: u32, radius: f32, depth: f32) -> Mesh {
    let n = vertices;
    let pts = circle_points(n, radius);
    let hz = depth * 0.5;
    let mut m = Mesh::new();
    for p in &pts {
        m.verts.push([p[0], p[1], hz]);
    }
    for p in &pts {
        m.verts.push([p[0], p[1], -hz]);
    }
    ring_mesh_caps_sides(&mut m, n);
    m
}

/// GeometryNodeMeshCone (Fill Type NGON): the top ring sits at
/// z = depth, the bottom ring at z = 0 (Blender's cone is base-at-
/// origin, unlike the centred cylinder). A zero top radius collapses
/// to the probed apex form: one apex vertex, side triangles, bottom
/// cap. A zero bottom radius is the same form flipped (not exercised
/// by the corpus; modelled by symmetry).
pub fn mesh_cone(vertices: u32, radius_top: f32, radius_bottom: f32, depth: f32) -> Mesh {
    let n = vertices;
    let mut m = Mesh::new();
    if radius_top == 0.0 && radius_bottom != 0.0 {
        m.verts.push([0.0, 0.0, depth]);
        for p in circle_points(n, radius_bottom) {
            m.verts.push([p[0], p[1], 0.0]);
        }
        for i in 0..n {
            let a = 1 + i;
            let b = 1 + (i + 1) % n;
            m.push_poly(&[a, b, 0], false);
        }
        let cap: Vec<u32> = (0..n).map(|i| 1 + n - 1 - i).collect();
        m.push_poly(&cap, false);
        return m;
    }
    if radius_bottom == 0.0 && radius_top != 0.0 {
        m.verts.push([0.0, 0.0, 0.0]);
        for p in circle_points(n, radius_top) {
            m.verts.push([p[0], p[1], depth]);
        }
        let cap: Vec<u32> = (0..n).map(|i| 1 + i).collect();
        m.push_poly(&cap, false);
        for i in 0..n {
            let a = 1 + i;
            let b = 1 + (i + 1) % n;
            m.push_poly(&[0, a, b], false);
        }
        return m;
    }
    for p in circle_points(n, radius_top) {
        m.verts.push([p[0], p[1], depth]);
    }
    for p in circle_points(n, radius_bottom) {
        m.verts.push([p[0], p[1], 0.0]);
    }
    ring_mesh_caps_sides(&mut m, n);
    m
}

/// Shared cylinder/cone layout over two rings of `n` verts already in
/// the mesh (ring 0 = top): top cap forward, side quads, bottom cap
/// reversed.
fn ring_mesh_caps_sides(m: &mut Mesh, n: u32) {
    let top: Vec<u32> = (0..n).collect();
    m.push_poly(&top, false);
    for i in 0..n {
        let j = (i + 1) % n;
        m.push_poly(&[i, n + i, n + j, j], false);
    }
    let bottom: Vec<u32> = (0..n).map(|i| 2 * n - 1 - i).collect();
    m.push_poly(&bottom, false);
}

/// GeometryNodeMeshUVSphere: one top pole vertex, `rings - 1` rings of
/// `segments` points (polar angle = ring · step, azimuth = (i+1) ·
/// step, both float32 per-point products), one bottom pole. Faces:
/// top fan, quad bands, bottom fan (reversed).
pub fn mesh_uv_sphere(segments: u32, rings: u32, radius: f32) -> Mesh {
    let s = segments;
    let step_t = (2.0 * std::f32::consts::PI) / s as f32;
    let step_p = std::f32::consts::PI / rings as f32;
    let mut m = Mesh::new();
    m.verts.push([0.0, 0.0, radius]);
    for ring in 1..rings {
        let phi = ring as f32 * step_p;
        let (sp, cp) = (phi.sin(), phi.cos());
        for i in 0..s {
            let theta = (i + 1) as f32 * step_t;
            m.verts.push([
                radius * (sp * theta.cos()),
                radius * (sp * theta.sin()),
                radius * cp,
            ]);
        }
    }
    let bottom = m.verts.len() as u32;
    m.verts.push([0.0, 0.0, -radius]);
    let ring_start = |j: u32| 1 + (j - 1) * s; // j in 1..rings
    for i in 0..s {
        let a = ring_start(1) + i;
        let b = ring_start(1) + (i + 1) % s;
        m.push_poly(&[0, a, b], false);
    }
    for band in 1..rings - 1 {
        let (ra, rb) = (ring_start(band), ring_start(band + 1));
        for i in 0..s {
            let j = (i + 1) % s;
            m.push_poly(&[ra + i, rb + i, rb + j, ra + j], false);
        }
    }
    let rl = ring_start(rings - 1);
    for i in 0..s {
        let j = (i + 1) % s;
        m.push_poly(&[bottom, rl + j, rl + i], false);
    }
    m
}

// ------------------------------------------------------------- curve to mesh

/// Evaluated points of a quadratic Bezier segment (Blender's
/// GeometryNodeCurveQuadraticBezier): Bernstein weights in float32,
/// `t = i / resolution`. Fitted against Blender 5.0.1 probes: max
/// deviation 1.2e-7 over the three probe segments (the gate tolerance
/// is ~1e-5; the residual is float32 rounding in Blender's own
/// evaluated-position arithmetic, not modelled further).
pub fn quadratic_bezier_points(
    start: [f32; 3],
    middle: [f32; 3],
    end: [f32; 3],
    resolution: u32,
) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(resolution as usize + 1);
    for i in 0..=resolution {
        let t = i as f32 / resolution as f32;
        let u = 1.0 - t;
        let (w0, w1, w2) = (u * u, 2.0 * u * t, t * t);
        out.push([
            w0 * start[0] + w1 * middle[0] + w2 * end[0],
            w0 * start[1] + w1 * middle[1] + w2 * end[1],
            w0 * start[2] + w1 * middle[2] + w2 * end[2],
        ]);
    }
    out
}

fn vsub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn vcross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// float3 normalisation with the FMA-contracted dot product S1 fitted
/// for Blender's curve arithmetic.
fn vnormalize(v: [f32; 3]) -> [f32; 3] {
    let len = v[0].mul_add(v[0], v[1].mul_add(v[1], v[2] * v[2])).sqrt();
    [v[0] / len, v[1] / len, v[2] / len]
}

/// Blender's `direction_bisect` (curves poly tangents): the normalised
/// sum of the two normalised segment directions at a point; a zero
/// sum (a perfect reversal) yields +Z.
fn direction_bisect(prev: [f32; 3], mid: [f32; 3], next: [f32; 3]) -> [f32; 3] {
    let a = vnormalize(vsub(mid, prev));
    let b = vnormalize(vsub(next, mid));
    let s = [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
    if s == [0.0, 0.0, 0.0] {
        return [0.0, 0.0, 1.0];
    }
    vnormalize(s)
}

/// Evaluated tangents of a point path, Blender's poly form: bisect at
/// interior points, one-sided chords at the ends of an open path,
/// wraparound bisects on a cyclic path. (The GN Curve to Mesh
/// pipeline uses these uncorrected — Blender 5.0.1 probes of the
/// quadratic-Bezier sweep show the chord end tangents in the output
/// frames, NOT the Bezier-handle-corrected tangents that
/// `CurvesGeometry::evaluated_tangents` applies elsewhere; fitted
/// max frame error 2.4e-7 across three probe segments.)
fn curve_tangents(points: &[[f32; 3]], cyclic: bool) -> Vec<[f32; 3]> {
    let n = points.len();
    let mut out = vec![[0.0f32, 0.0, 1.0]; n];
    if n < 2 {
        return out;
    }
    for i in 1..n - 1 {
        out[i] = direction_bisect(points[i - 1], points[i], points[i + 1]);
    }
    if cyclic {
        out[0] = direction_bisect(points[n - 1], points[0], points[1]);
        out[n - 1] = direction_bisect(points[n - 2], points[n - 1], points[0]);
    } else {
        out[0] = vnormalize(vsub(points[1], points[0]));
        out[n - 1] = vnormalize(vsub(points[n - 1], points[n - 2]));
    }
    out
}

/// Blender's `rotate_direction_around_axis` (Rodrigues form, no
/// renormalisation of the result).
fn rotate_around_axis(dir: [f32; 3], axis: [f32; 3], angle: f32) -> [f32; 3] {
    let d = dir[0] * axis[0] + dir[1] * axis[1] + dir[2] * axis[2];
    let axis_scaled = [axis[0] * d, axis[1] * d, axis[2] * d];
    let diff = vsub(dir, axis_scaled);
    let cr = vcross(axis, diff);
    let (s, c) = (angle.sin(), angle.cos());
    [
        axis_scaled[0] + diff[0] * c + cr[0] * s,
        axis_scaled[1] + diff[1] * c + cr[1] * s,
        axis_scaled[2] + diff[2] * c + cr[2] * s,
    ]
}

/// `calculate_next_normal`: rotate the previous normal by the
/// rotation that takes the previous tangent to the current one.
fn next_normal(last_n: [f32; 3], last_t: [f32; 3], cur_t: [f32; 3]) -> [f32; 3] {
    if last_t == [0.0; 3] || cur_t == [0.0; 3] {
        return last_n;
    }
    let dot = (last_t[0] * cur_t[0] + last_t[1] * cur_t[1] + last_t[2] * cur_t[2]).clamp(-1.0, 1.0);
    let angle = dot.acos();
    if angle != 0.0 {
        let axis = vnormalize(vcross(last_t, cur_t));
        return rotate_around_axis(last_n, axis, angle);
    }
    last_n
}

/// Minimum-twist evaluated normals (`calculate_normals_minimum`):
/// the first normal is +X for a near-vertical first tangent, else
/// the normalised (t.y, -t.x, 0); each later normal is the previous
/// one rotated with its tangent. A cyclic path additionally gets
/// the source's gradual correction so the forwarded last normal
/// meets the first.
fn curve_normals_minimum(tangents: &[[f32; 3]], cyclic: bool) -> Vec<[f32; 3]> {
    let n = tangents.len();
    let mut out = vec![[0.0f32; 3]; n];
    if n == 0 {
        return out;
    }
    let t0 = tangents[0];
    out[0] = if t0[0].abs() + t0[1].abs() < 1e-4 {
        [1.0, 0.0, 0.0]
    } else {
        vnormalize([t0[1], -t0[0], 0.0])
    };
    for i in 1..n {
        out[i] = next_normal(out[i - 1], tangents[i - 1], tangents[i]);
    }
    if cyclic && n > 1 {
        let uncorrected = next_normal(out[n - 1], tangents[n - 1], tangents[0]);
        // angle_signed_on_axis_v3v3_v3(out[0], uncorrected, tangents[0])
        let cr = vcross(out[0], uncorrected);
        let signed = (cr[0] * tangents[0][0] + cr[1] * tangents[0][1] + cr[2] * tangents[0][2])
            .atan2(out[0][0] * uncorrected[0] + out[0][1] * uncorrected[1] + out[0][2] * uncorrected[2]);
        let mut correction = signed;
        if correction > std::f32::consts::PI {
            correction -= 2.0 * std::f32::consts::PI;
        }
        let step = correction / n as f32;
        for (i, o) in out.iter_mut().enumerate() {
            *o = rotate_around_axis(*o, tangents[i], step * i as f32);
        }
    }
    out
}

/// Curve to Mesh, general form (stage S2b): a multi-point path swept
/// with a profile curve. Rings sit at the path's evaluated points in
/// the minimum-twist frames (`curve_tangents` /
/// `curve_normals_minimum`); the profile point (x, y, z) lands at
/// centre + normal*x + binormal*y + tangent*z, binormal =
/// cross(tangent, normal), all scaled by the path's radius field
/// (the two-end Set Curve Radius form, interpolated linearly over
/// the evaluated points — exact for the single-segment paths the
/// corpus exercises). Side faces are smooth quads in ring order;
/// fill caps (cyclic profile, open path) are the start ring reversed
/// and the end ring forward, appended after the sides — Blender's
/// evaluated order, probed on the candlestick sweep.
fn curve_to_mesh_general(curve: &Curve, profile: &Curve, fill_caps: bool) -> Mesh {
    let pts = &curve.points;
    let n = pts.len();
    assert!(n >= 2, "curve_to_mesh: path needs at least 2 points");
    let pn = profile.points.len();
    assert!(pn >= 2, "curve_to_mesh: profile needs at least 2 points");
    let tangents = curve_tangents(pts, curve.cyclic);
    let normals = curve_normals_minimum(&tangents, curve.cyclic);
    let scale_at = |i: usize| -> f32 {
        match curve.radius {
            Some((r0, r1)) => {
                let f = i as f32 / (n - 1) as f32;
                r0 + (r1 - r0) * f
            }
            None => 1.0,
        }
    };
    let mut m = Mesh::new();
    for (i, c) in pts.iter().enumerate() {
        let (x_axis, t) = (normals[i], tangents[i]);
        let y_axis = vcross(t, x_axis);
        let s = scale_at(i);
        for p in &profile.points {
            let (px, py, pz) = (p[0] * s, p[1] * s, p[2] * s);
            m.verts.push([
                c[0] + (x_axis[0] * px + y_axis[0] * py + t[0] * pz),
                c[1] + (x_axis[1] * px + y_axis[1] * py + t[1] * pz),
                c[2] + (x_axis[2] * px + y_axis[2] * py + t[2] * pz),
            ]);
        }
    }
    let pn32 = pn as u32;
    let path_segs = if curve.cyclic { n } else { n - 1 };
    let prof_segs = if profile.cyclic { pn } else { pn - 1 };
    for i in 0..path_segs {
        let i2 = (i + 1) % n;
        for k in 0..prof_segs {
            let k2 = (k + 1) % pn;
            let (a, b) = ((i * pn + k) as u32, (i * pn + k2) as u32);
            let (c2, d) = ((i2 * pn + k2) as u32, (i2 * pn + k) as u32);
            m.push_poly(&[a, b, c2, d], true);
        }
    }
    if fill_caps && profile.cyclic && !curve.cyclic {
        let start_cap: Vec<u32> = (0..pn32).map(|i| pn32 - 1 - i).collect();
        m.push_poly(&start_cap, false);
        let base = ((n - 1) * pn) as u32;
        let end_cap: Vec<u32> = (0..pn32).map(|i| base + i).collect();
        m.push_poly(&end_cap, false);
    }
    m
}

/// Curve to Mesh dispatch: the two-point line form below is S1's
/// fitted form (its zero-radius tip handling is the cone(along=)
/// graph's own merge step, not a general path behaviour); every
/// longer path takes the general form.
pub fn curve_to_mesh(curve: &Curve, profile: &Curve, fill_caps: bool) -> Mesh {
    if curve.points.len() == 2 {
        return curve_to_mesh_line(curve, profile, fill_caps);
    }
    curve_to_mesh_general(curve, profile, fill_caps)
}

/// Curve to Mesh for the S1 curve shapes: a two-point line path and a
/// cyclic circle profile. The profile frame at a path point is
/// Blender's evaluated curve frame, fitted against probes on six
/// segment orientations (axis-aligned, diagonal, and the degenerate
/// tangent-parallel-to-Z cases):
///   X' = normalize(cross(tangent, +Z))   (+X when degenerate)
///   Y' = cross(tangent, X')
///   Z' = tangent
/// Rings sit at the two path endpoints; a Set Curve Radius field
/// scales the profile per ring (the cone(along=) route: radius 1
/// profile, scale = the field). A zero end radius collapses that ring
/// to its centre point and drops its cap — the evaluated result of
/// the graph's Merge by Distance tip step (CONE_TIP_MERGE = 1e-6 over
/// exactly coincident points; the surviving form is the apex form
/// below, not the raw merged array — see the stage report).
fn curve_to_mesh_line(curve: &Curve, profile: &Curve, fill_caps: bool) -> Mesh {
    assert_eq!(curve.points.len(), 2, "S1 curve_to_mesh: line paths only");
    assert!(profile.cyclic, "S1 curve_to_mesh: cyclic profile only");
    let (a, b) = (curve.points[0], curve.points[1]);
    let t = {
        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let len = d[0].mul_add(d[0], d[1].mul_add(d[1], d[2] * d[2])).sqrt();
        [d[0] / len, d[1] / len, d[2] / len]
    };
    let cx = [t[1], -t[0], 0.0]; // cross(t, +Z)
    let clen = (cx[0] * cx[0] + cx[1] * cx[1]).sqrt();
    let x_axis = if clen > 1e-6 {
        [cx[0] / clen, cx[1] / clen, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let y_axis = [
        t[1] * x_axis[2] - t[2] * x_axis[1],
        t[2] * x_axis[0] - t[0] * x_axis[2],
        t[0] * x_axis[1] - t[1] * x_axis[0],
    ];
    let (ra, rb) = match curve.radius {
        Some((r0, r1)) => (r0, r1),
        None => (1.0, 1.0),
    };
    let n = profile.points.len() as u32;
    let ring = |centre: [f32; 3], scale: f32, m: &mut Mesh| {
        for p in &profile.points {
            let (px, py) = (p[0] * scale, p[1] * scale);
            m.verts.push([
                centre[0] + (x_axis[0] * px + y_axis[0] * py),
                centre[1] + (x_axis[1] * px + y_axis[1] * py),
                centre[2] + (x_axis[2] * px + y_axis[2] * py),
            ]);
        }
    };
    let mut m = Mesh::new();
    if ra == 0.0 || rb == 0.0 {
        // Tip form: the zero-radius end is one apex vertex.
        if ra == 0.0 && rb != 0.0 {
            m.verts.push(a);
            ring(b, rb, &mut m);
            for i in 0..n {
                let j = (i + 1) % n;
                m.push_poly(&[1 + i, 1 + j, 0], true);
            }
            if fill_caps {
                let cap: Vec<u32> = (0..n).map(|i| 1 + i).collect();
                m.push_poly(&cap, false);
            }
            return m;
        }
        if rb == 0.0 && ra != 0.0 {
            ring(a, ra, &mut m);
            let apex = m.verts.len() as u32;
            m.verts.push(b);
            for i in 0..n {
                let j = (i + 1) % n;
                m.push_poly(&[i, j, apex], true);
            }
            if fill_caps {
                let cap: Vec<u32> = (0..n).map(|i| n - 1 - i).collect();
                m.push_poly(&cap, false);
            }
            return m;
        }
        // Both zero: a line, no surface. Not exercised; empty mesh.
        return m;
    }
    ring(a, ra, &mut m);
    ring(b, rb, &mut m);
    for i in 0..n {
        let j = (i + 1) % n;
        m.push_poly(&[i, j, n + j, n + i], true);
    }
    if fill_caps {
        let start_cap: Vec<u32> = (0..n).map(|i| n - 1 - i).collect();
        m.push_poly(&start_cap, false);
        let end_cap: Vec<u32> = (0..n).map(|i| n + i).collect();
        m.push_poly(&end_cap, false);
    }
    m
}

// ------------------------------------------------------------- transforms

/// XYZ Euler rotation matrix (R = Rz · Ry · Rx, float32 sin/cos), the
/// Components-mode Transform Geometry rotation.
fn euler_matrix(rotation: [f32; 3]) -> [[f32; 3]; 3] {
    let (sx, cx) = (rotation[0].sin(), rotation[0].cos());
    let (sy, cy) = (rotation[1].sin(), rotation[1].cos());
    let (sz, cz) = (rotation[2].sin(), rotation[2].cos());
    [
        [cy * cz, cz * sx * sy - cx * sz, cx * cz * sy + sx * sz],
        [cy * sz, cx * cz + sx * sy * sz, cx * sy * sz - cz * sx],
        [-sy, cy * sx, cx * cy],
    ]
}

/// Transform Geometry, Components mode: scale, then rotate, then
/// translate (per-vertex float32).
pub fn transform_components(
    mesh: &Mesh,
    translation: [f32; 3],
    rotation: [f32; 3],
    scale: [f32; 3],
) -> Mesh {
    let r = euler_matrix(rotation);
    let mut out = mesh.clone();
    for v in out.verts.iter_mut() {
        let s = [v[0] * scale[0], v[1] * scale[1], v[2] * scale[2]];
        *v = [
            (r[0][0] * s[0] + r[0][1] * s[1] + r[0][2] * s[2]) + translation[0],
            (r[1][0] * s[0] + r[1][1] * s[1] + r[1][2] * s[2]) + translation[1],
            (r[2][0] * s[0] + r[2][1] * s[1] + r[2][2] * s[2]) + translation[2],
        ];
    }
    out
}

/// Transform Geometry, Matrix mode (float32 rows).
pub fn transform_matrix(mesh: &Mesh, matrix: &[[f32; 4]; 4]) -> Mesh {
    let mut out = mesh.clone();
    for v in out.verts.iter_mut() {
        let p = *v;
        *v = [
            (matrix[0][0] * p[0] + matrix[0][1] * p[1] + matrix[0][2] * p[2]) + matrix[0][3],
            (matrix[1][0] * p[0] + matrix[1][1] * p[1] + matrix[1][2] * p[2]) + matrix[1][3],
            (matrix[2][0] * p[0] + matrix[2][1] * p[1] + matrix[2][2] * p[2]) + matrix[2][3],
        ];
    }
    out
}

/// Flip Faces: reverse every ring (Blender keeps the ring's starting
/// loop position under reversal of the remaining order — evaluated
/// rings come back fully reversed in the meshes this stage flips,
/// which are single primitives under mirror).
pub fn flip_faces(mesh: &mut Mesh) {
    for p in mesh.polys.clone() {
        let s = p.loop_start as usize;
        mesh.loops[s..s + p.loop_total as usize].reverse();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_layout_matches_probe() {
        let m = mesh_cube([2.0, 3.0, 4.0]);
        assert_eq!(m.verts.len(), 8);
        assert_eq!(m.verts[0], [-1.0, -1.5, -2.0]);
        assert_eq!(m.verts[7], [1.0, 1.5, 2.0]);
        assert_eq!(m.ring(0), &[0, 2, 3, 1]);
        assert_eq!(m.ring(5), &[1, 3, 7, 5]);
    }

    #[test]
    fn circle_points_match_blender_probe() {
        // Blender 5.0.1 Mesh Cylinder, 12 vertices, radius 0.5 (probe1).
        let pts = circle_points(12, 0.5);
        let want: [[f32; 2]; 12] = [
            [0.5, 0.0],
            [0.4330127, 0.25],
            [0.24999999, 0.43301272],
            [-2.1855694e-8, 0.5],
            [-0.25000003, 0.4330127],
            [-0.4330127, 0.25000003],
            [-0.5, 7.54979e-8],
            [-0.43301275, -0.2499999],
            [-0.25000015, -0.4330126],
            [-2.3245615e-7, -0.5],
            [0.24999975, -0.43301285],
            [0.43301255, -0.2500003],
        ];
        for (got, w) in pts.iter().zip(want.iter()) {
            assert_eq!(got[0].to_bits(), w[0].to_bits(), "x of {got:?}");
            assert_eq!(got[1].to_bits(), w[1].to_bits(), "y of {got:?}");
        }
    }

    #[test]
    fn cylinder_layout_matches_probe() {
        let m = mesh_cylinder(12, 0.5, 2.0);
        assert_eq!(m.verts.len(), 24);
        assert_eq!(m.polys.len(), 14);
        assert_eq!(m.verts[0], [0.5, 0.0, 1.0]);
        assert_eq!(m.verts[12], [0.5, 0.0, -1.0]);
        assert_eq!(m.ring(0), &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        assert_eq!(m.ring(1), &[0, 12, 13, 1]);
        assert_eq!(m.ring(13), &[23, 22, 21, 20, 19, 18, 17, 16, 15, 14, 13, 12]);
    }

    #[test]
    fn cone_tip_layout_matches_probe() {
        let m = mesh_cone(12, 0.0, 0.5, 2.0);
        assert_eq!(m.verts.len(), 13);
        assert_eq!(m.verts[0], [0.0, 0.0, 2.0]);
        assert_eq!(m.ring(0), &[1, 2, 0]);
        assert_eq!(m.ring(12), &[12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn qbezier_sweep_counts_match_candlestick_arm() {
        // The candlestick arm (probe2 on the S2b seat): a resolution-12
        // quadratic Bezier swept with a 12-point circle profile, caps
        // on: 13 rings x 12 = 156 verts, 144 side quads + 2 caps.
        let path = Curve {
            points: quadratic_bezier_points(
                [0.011, 0.011, 0.367],
                [0.159, 0.159, 0.406],
                [0.188, 0.188, 0.519],
                12,
            ),
            cyclic: false,
            radius: None,
        };
        assert_eq!(path.points.len(), 13);
        assert_eq!(path.points[0], [0.011, 0.011, 0.367]);
        assert_eq!(path.points[12], [0.188, 0.188, 0.519]);
        let profile = Curve::circle(
            circle_points_indexed(12, 0.023)
                .into_iter()
                .map(|p| [p[0], p[1], 0.0])
                .collect(),
        );
        let m = curve_to_mesh(&path, &profile, true);
        assert_eq!(m.verts.len(), 156);
        assert_eq!(m.polys.len(), 146);
        assert_eq!(m.ring(0), &[0, 1, 13, 12]);
        assert_eq!(m.ring(144), &[11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0]);
        assert_eq!(
            m.ring(145),
            &[144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155]
        );
        assert!(m.polys[0].smooth && !m.polys[144].smooth);
    }

    #[test]
    fn sphere_counts_and_first_ring() {
        let m = mesh_uv_sphere(48, 24, 1.0);
        assert_eq!(m.verts.len(), 1106);
        assert_eq!(m.polys.len(), 1152);
        assert_eq!(m.verts[0], [0.0, 0.0, 1.0]);
        // probe1: first ring point (azimuth one step in)
        assert_eq!(m.verts[1], [0.12940954, 0.017037088, 0.9914449]);
        assert_eq!(m.ring(0), &[0, 1, 2]);
    }
}
