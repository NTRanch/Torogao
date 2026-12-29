//! The word layer: geofunc words expanded to GN graph IR, following
//! the deployed geofunc 1.0.1 runtime's own lowering (read from the
//! pristine deployed sources on the programme seat: `geofunc_rt/asm.py`,
//! `geofunc_rt/cad.py`, `geofunc_rt/mc.py`, `geofunc_rt/gf_ns.py`).
//!
//! Programme values are float64 (Python floats in the source
//! programmes); node inputs are float32 (Blender node sockets), so
//! every expansion casts at the node boundary, as Blender does.
//!
//! Lowering facts this layer encodes:
//!   * `gf.box/cylinder/cone/sphere` dispatch through `mc._prim` to the
//!     `asm` primitives (Mesh Cube / Cylinder / Cone / UV Sphere), and
//!     `asm.part` places a primitive only when the placement is not the
//!     identity (at/rotation all 0 and scale all 1).
//!   * `gf.cylinder(r, along=(a, b))` is `asm.tube`: Curve Primitive
//!     Line + Curve Primitive Circle + Curve to Mesh, fill caps on.
//!   * `gf.cone(r1, r2, along=(a, b))` is the gf_ns graph: Line +
//!     Spline Parameter -> Mix -> Set Curve Radius + unit Circle +
//!     Curve to Mesh (scale = Input Radius, fill caps on), plus a
//!     Merge by Distance tip step when an end radius is literally 0.
//!   * `place` is `cad.transform` (see `transform` below).
//!   * `assembly` joins with Join Geometry; a single part is returned
//!     as-is and an empty assembly is no geometry at all.
//!   * `array` is Mesh Line -> Instance on Points -> Realize
//!     Instances, whose evaluated form is the instance translated to
//!     each line point in point order; it is expanded here directly
//!     to that evaluated form (Join of Transforms).
//!   * `mirror(keep=False)` is place(scale = plane flip) then Flip
//!     Faces (runtime `_flip_place`); `mirror(keep=True)` is the
//!     MIRROR modifier island, modelled here as the original joined
//!     with its flipped copy (the modifier's output order) — the
//!     island itself is a host surface, and no S1 gate example
//!     exercises mirror; the expansion is the modifier's geometry,
//!     recorded as modelled-not-probed in the stage report.
//!   * `polar` is per-copy Transform by Matrix about the axis through
//!     `center` (words/cad_sweep `polar_v1`), copy 0 untransformed,
//!     joined in angle order; step = angle/count for a full turn,
//!     angle/(count-1) otherwise (`polar_steps`).

use crate::gnir::{Graph, Node, NodeId};

pub type V3 = [f64; 3];

const ZERO: V3 = [0.0, 0.0, 0.0];
const ONE: V3 = [1.0, 1.0, 1.0];

fn f3(v: V3) -> [f32; 3] {
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

fn is_identity(at: V3, rotation: V3, scale: V3) -> bool {
    at == ZERO && rotation == ZERO && scale == ONE
}

// ------------------------------------------------------------- transform

/// `cad.quarter_turns`: (kx, ky, kz) mod 4 when every Euler angle is
/// within 1e-6 rad of a whole number of quarter turns, else None.
pub fn quarter_turns(rotation: V3) -> Option<[i32; 3]> {
    let q = std::f64::consts::FRAC_PI_2;
    let mut out = [0i32; 3];
    for (i, &v) in rotation.iter().enumerate() {
        let k = (v / q).round() as i32;
        if (v - k as f64 * q).abs() > 1e-6 {
            return None;
        }
        out[i] = k.rem_euclid(4);
    }
    Some(out)
}

const COS4: [i32; 4] = [1, 0, -1, 0];
const SIN4: [i32; 4] = [0, 1, 0, -1];

/// `cad.quarter_turn_matrix`: the XYZ Euler matrix of quarter turns,
/// in integers (R = Rz · Ry · Rx).
pub fn quarter_turn_matrix(ks: [i32; 3]) -> [[i32; 3]; 3] {
    let mul = |a: [[i32; 3]; 3], b: [[i32; 3]; 3]| {
        let mut out = [[0i32; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                out[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
            }
        }
        out
    };
    let (cx, sx) = (COS4[ks[0] as usize], SIN4[ks[0] as usize]);
    let (cy, sy) = (COS4[ks[1] as usize], SIN4[ks[1] as usize]);
    let (cz, sz) = (COS4[ks[2] as usize], SIN4[ks[2] as usize]);
    let rx = [[1, 0, 0], [0, cx, -sx], [0, sx, cx]];
    let ry = [[cy, 0, sy], [0, 1, 0], [-sy, 0, cy]];
    let rz = [[cz, -sz, 0], [sz, cz, 0], [0, 0, 1]];
    mul(rz, mul(ry, rx))
}

/// `cad.transform` / `gf.place`: Transform Geometry — the exact
/// quarter-turn Combine Matrix route when the rotation is a non-zero
/// quarter-turn triple, Components mode otherwise.
pub fn transform(g: &mut Graph, input: NodeId, translation: V3, rotation: V3, scale: V3) -> NodeId {
    if let Some(ks) = quarter_turns(rotation) {
        if ks != [0, 0, 0] {
            let r = quarter_turn_matrix(ks);
            let mut matrix = [[0.0f32; 4]; 4];
            for i in 0..3 {
                for j in 0..3 {
                    matrix[i][j] = (r[i][j] as f64 * scale[j]) as f32;
                }
                matrix[i][3] = translation[i] as f32;
            }
            matrix[3] = [0.0, 0.0, 0.0, 1.0];
            return g.add(Node::TransformByMatrix { input, matrix });
        }
    }
    g.add(Node::Transform {
        input,
        translation: f3(translation),
        rotation: f3(rotation),
        scale: f3(scale),
    })
}

/// `gf.place(x, at=, rotation=, scale=)`.
pub fn place(g: &mut Graph, input: NodeId, at: V3, rotation: V3, scale: V3) -> NodeId {
    transform(g, input, at, rotation, scale)
}

/// `asm.part`'s placement: no Transform node at the identity.
fn part_place(g: &mut Graph, prim: NodeId, at: V3, rotation: V3, scale: V3) -> NodeId {
    if is_identity(at, rotation, scale) {
        prim
    } else {
        transform(g, prim, at, rotation, scale)
    }
}

// ------------------------------------------------------------- primitives

/// The `at` argument of a primitive word: one point, or a list of
/// points (one placed copy per point, assembled).
pub enum At {
    One(V3),
    Many(Vec<V3>),
}

fn placed(
    g: &mut Graph,
    make: &dyn Fn(&mut Graph) -> NodeId,
    at: At,
    rotation: V3,
    scale: V3,
) -> Option<NodeId> {
    match at {
        At::One(a) => {
            let p = make(g);
            Some(part_place(g, p, a, rotation, scale))
        }
        At::Many(points) => {
            let parts: Vec<NodeId> = points
                .into_iter()
                .map(|a| {
                    let p = make(g);
                    part_place(g, p, a, rotation, scale)
                })
                .collect();
            assembly(g, parts)
        }
    }
}

/// `gf.box(size, at=, rotation=, scale=)`.
pub fn box_word(g: &mut Graph, size: V3, at: At, rotation: V3, scale: V3) -> Option<NodeId> {
    placed(
        g,
        &|g| g.add(Node::MeshCube { size: f3(size) }),
        at,
        rotation,
        scale,
    )
}

/// `gf.cylinder(r, depth, at=, rotation=, scale=, segments=)`
/// (asm default vertices = 64 when the programme omits segments).
pub fn cylinder(
    g: &mut Graph,
    radius: f64,
    depth: f64,
    at: At,
    rotation: V3,
    scale: V3,
    segments: Option<u32>,
) -> Option<NodeId> {
    placed(
        g,
        &|g| {
            g.add(Node::MeshCylinder {
                vertices: segments.unwrap_or(64),
                radius: radius as f32,
                depth: depth as f32,
            })
        },
        at,
        rotation,
        scale,
    )
}

/// `gf.cylinder(r, along=(a, b), segments=)`: the tube graph.
pub fn cylinder_along(g: &mut Graph, radius: f64, a: V3, b: V3, segments: Option<u32>) -> NodeId {
    let line = g.add(Node::CurveLine {
        start: f3(a),
        end: f3(b),
    });
    let profile = g.add(Node::CurveCircle {
        resolution: segments.unwrap_or(64),
        radius: radius as f32,
    });
    g.add(Node::CurveToMesh {
        curve: line,
        profile: Some(profile),
        fill_caps: true,
    })
}

/// Dimensions of a placed `gf.cone` (the word takes two radii and a
/// depth, one more scalar than `gf.cylinder`).
#[derive(Debug, Clone, Copy)]
pub struct ConeDims {
    pub radius_bottom: f64,
    pub radius_top: f64,
    pub depth: f64,
}

/// `gf.cone(r_bottom, r_top, depth, at=, rotation=, scale=, segments=)`.
pub fn cone(
    g: &mut Graph,
    dims: ConeDims,
    at: At,
    rotation: V3,
    scale: V3,
    segments: Option<u32>,
) -> Option<NodeId> {
    placed(
        g,
        &|g| {
            g.add(Node::MeshCone {
                vertices: segments.unwrap_or(64),
                radius_top: dims.radius_top as f32,
                radius_bottom: dims.radius_bottom as f32,
                depth: dims.depth as f32,
            })
        },
        at,
        rotation,
        scale,
    )
}

/// `gf.cone(r_a, r_b, along=(a, b), segments=)`: the radius-field
/// Curve to Mesh graph (see the module header).
pub fn cone_along(
    g: &mut Graph,
    radius_a: f64,
    radius_b: f64,
    a: V3,
    b: V3,
    segments: Option<u32>,
) -> NodeId {
    let line = g.add(Node::CurveLine {
        start: f3(a),
        end: f3(b),
    });
    let with_radius = g.add(Node::SetCurveRadius {
        curve: line,
        radius_start: radius_a as f32,
        radius_end: radius_b as f32,
    });
    let profile = g.add(Node::CurveCircle {
        resolution: segments.unwrap_or(64),
        radius: 1.0,
    });
    g.add(Node::CurveToMesh {
        curve: with_radius,
        profile: Some(profile),
        fill_caps: true,
    })
}

/// `gf.qbezier(p0, p1, p2, segments=12)`: the Quadratic Bezier node
/// with an explicit resolution (gf_ns.qbezier).
pub fn qbezier(g: &mut Graph, p0: V3, p1: V3, p2: V3, segments: Option<u32>) -> NodeId {
    g.add(Node::CurveQuadraticBezier {
        start: f3(p0),
        middle: f3(p1),
        end: f3(p2),
        resolution: segments.unwrap_or(12),
    })
}

/// `gf.circle(r, segments=)`: the Curve Primitive Circle the sketch
/// layer and sweep profiles use (resolution 64 when omitted, the
/// census's circle default).
pub fn circle_curve(g: &mut Graph, radius: f64, segments: Option<u32>) -> NodeId {
    g.add(Node::CurveCircle {
        resolution: segments.unwrap_or(64),
        radius: radius as f32,
    })
}

/// `gf.sweep(path, profile, caps=)`: plain Curve to Mesh over the
/// path and profile curve values (gf_ns.sweep's no-radius route).
pub fn sweep(g: &mut Graph, path: NodeId, profile: NodeId, caps: bool) -> NodeId {
    g.add(Node::CurveToMesh {
        curve: path,
        profile: Some(profile),
        fill_caps: caps,
    })
}

/// `gf.sphere(r, at=, rotation=, scale=, segments=, rings=)`
/// (asm defaults: 32 segments, 16 rings).
pub fn sphere(
    g: &mut Graph,
    radius: f64,
    at: At,
    rotation: V3,
    scale: V3,
    segments: Option<u32>,
    rings: Option<u32>,
) -> Option<NodeId> {
    placed(
        g,
        &|g| {
            g.add(Node::MeshUvSphere {
                segments: segments.unwrap_or(32),
                rings: rings.unwrap_or(16),
                radius: radius as f32,
            })
        },
        at,
        rotation,
        scale,
    )
}

// ------------------------------------------------------------- assembly words

/// `gf.assembly(parts)`: Join Geometry over the non-empty parts; one
/// part passes through; zero parts is no geometry (None), exactly as
/// the runtime's assembly returns None and callers filter it.
pub fn assembly(g: &mut Graph, parts: Vec<NodeId>) -> Option<NodeId> {
    match parts.len() {
        0 => None,
        1 => Some(parts[0]),
        _ => Some(g.add(Node::JoinGeometry { inputs: parts })),
    }
}

/// `gf.array(x, count, step)`: copies of the (already placed) instance
/// at 0, step, 2·step, … joined in that order — the evaluated form of
/// the Mesh Line -> Instance on Points -> Realize chain.
pub fn array(g: &mut Graph, instance: NodeId, count: u32, step: V3) -> NodeId {
    let mut parts = Vec::with_capacity(count as usize);
    for i in 0..count {
        if i == 0 {
            parts.push(instance);
        } else {
            let t = [
                step[0] * i as f64,
                step[1] * i as f64,
                step[2] * i as f64,
            ];
            parts.push(transform(g, instance, t, ZERO, ONE));
        }
    }
    assembly(g, parts).expect("array of count >= 1")
}

/// The mirror planes' flip scales (runtime `_MIRROR_SCALE`).
#[derive(Clone, Copy, Debug)]
pub enum Plane {
    X,
    Y,
    Z,
}

impl Plane {
    fn scale(&self) -> V3 {
        match self {
            Plane::X => [-1.0, 1.0, 1.0],
            Plane::Y => [1.0, -1.0, 1.0],
            Plane::Z => [1.0, 1.0, -1.0],
        }
    }
}

/// `gf.mirror(x, plane, keep=)`: see the module header for the two
/// routes and their provenance.
pub fn mirror(g: &mut Graph, input: NodeId, plane: Plane, keep: bool) -> NodeId {
    let flipped = |g: &mut Graph| {
        let t = transform(g, input, ZERO, ZERO, plane.scale());
        g.add(Node::FlipFaces { input: t })
    };
    if keep {
        let f = flipped(g);
        g.add(Node::JoinGeometry {
            inputs: vec![input, f],
        })
    } else {
        flipped(g)
    }
}

// ------------------------------------------------------------- sketch / solid (S2c)

/// The registry's one weld distance (`cad.WELD` = registry WELD).
pub const WELD: f32 = 2.0e-4;

/// A 2-D sketch point as a graph value (programme points are
/// float64; node inputs are float32).
pub type P2 = [f64; 2];

/// `gf.line(p0, p1)` / `cad.line`: a Curve Primitive Line in the
/// sketch plane (z = 0).
pub fn line2(g: &mut Graph, p0: P2, p1: P2) -> NodeId {
    g.add(Node::CurveLine {
        start: [p0[0] as f32, p0[1] as f32, 0.0],
        end: [p1[0] as f32, p1[1] as f32, 0.0],
    })
}

/// `cad.polygon(points)`: the closed line-only profile through the
/// corners, as its line nodes in order.
pub fn polygon(g: &mut Graph, points: &[P2]) -> Vec<NodeId> {
    let n = points.len();
    (0..n).map(|i| line2(g, points[i], points[(i + 1) % n])).collect()
}

/// `gf.spline(points, closed=)`: the cad_curve spline_v1 word, as
/// its evaluated-polyline node (the runtime's GN lowering is one
/// Bezier Segment node per piece; the evaluator carries the
/// evaluated points directly, per `crate::spline`).
pub fn spline(g: &mut Graph, points: &[P2], closed: bool) -> NodeId {
    g.add(Node::CurveSplineEval {
        points: points.to_vec(),
        closed,
    })
}

/// `cad.superellipse(width, height, exponent, segments=48)`: the
/// closed polygon of the superellipse corners (float64 programme
/// arithmetic, cast at the node boundary like every sketch point).
pub fn superellipse(
    g: &mut Graph,
    width: f64,
    height: f64,
    exponent: f64,
    segments: usize,
) -> Vec<NodeId> {
    let (a, b) = (width / 2.0, height / 2.0);
    let pts: Vec<P2> = (0..segments)
        .map(|i| {
            let t = 2.0 * std::f64::consts::PI * i as f64 / segments as f64;
            let (c, s) = (t.cos(), t.sin());
            [
                a * c.abs().powf(2.0 / exponent).copysign(c),
                b * s.abs().powf(2.0 / exponent).copysign(s),
            ]
        })
        .collect();
    polygon(g, &pts)
}

/// Join Geometry over curve values (Join of the sketch segments in
/// `cad.loops` order).
fn join_curves(g: &mut Graph, segments: Vec<NodeId>) -> NodeId {
    match segments.len() {
        1 => segments[0],
        _ => g.add(Node::JoinGeometry { inputs: segments }),
    }
}

/// `cad.face(segments)`: join -> curve to mesh (no profile) -> weld
/// -> mesh to curve -> fill curve (N-gons).
fn face(g: &mut Graph, segments: Vec<NodeId>) -> NodeId {
    let joined = join_curves(g, segments);
    let wire = g.add(Node::CurveToMesh {
        curve: joined,
        profile: None,
        fill_caps: false,
    });
    let welded = g.add(Node::MergeByDistance {
        input: wire,
        distance: WELD,
    });
    let curve = g.add(Node::MeshToCurve { input: welded });
    g.add(Node::FillCurve { curve })
}

/// `cad.solid(segments, depth, base=, at=, rotation=)`: face -> the
/// prism (flip the cap, extrude it, join, weld) -> placed when the
/// placement is not the identity. The base offset is a plain
/// Components transform, exactly as cad.solid writes it; the final
/// placement is `cad.transform` (the quarter-turn route).
pub fn solid(
    g: &mut Graph,
    segments: Vec<NodeId>,
    depth: f64,
    base: f64,
    at: V3,
    rotation: V3,
) -> NodeId {
    let mut cap = face(g, segments);
    if base.abs() > 1e-9 {
        cap = transform(g, cap, [0.0, 0.0, base], ZERO, ONE);
    }
    let extruded = g.add(Node::ExtrudeMesh {
        input: cap,
        offset: [0.0, 0.0, depth as f32],
    });
    let flipped = g.add(Node::FlipFaces { input: cap });
    let joined = g.add(Node::JoinGeometry {
        inputs: vec![flipped, extruded],
    });
    let body = g.add(Node::MergeByDistance {
        input: joined,
        distance: WELD,
    });
    if at.iter().chain(rotation.iter()).any(|v| v.abs() > 1e-9) {
        transform(g, body, at, rotation, ONE)
    } else {
        body
    }
}

/// `gf.lathe` of CAD pieces (the pieces route, `_lathe_of_pieces` ->
/// `cad.revolve`): every polygon line of the (r, z) profile is
/// re-drawn in the sweep frame as (r - R, -z) in float64, joined,
/// welded, taken as the profile curve, and swept over the full-turn
/// circle path of radius R; the lathe_v1 outward group follows.
/// `radius` is the programme's R (required on this route).
pub fn lathe_pieces(g: &mut Graph, profile: &[P2], radius: f64, segments: u32) -> NodeId {
    let r = radius;
    let n = profile.len();
    let lines: Vec<NodeId> = (0..n)
        .map(|i| {
            let (a, b) = (profile[i], profile[(i + 1) % n]);
            line2(g, [a[0] - r, -a[1]], [b[0] - r, -b[1]])
        })
        .collect();
    let joined = join_curves(g, lines);
    let wire = g.add(Node::CurveToMesh {
        curve: joined,
        profile: None,
        fill_caps: false,
    });
    let welded = g.add(Node::MergeByDistance {
        input: wire,
        distance: WELD,
    });
    let profile_curve = g.add(Node::MeshToCurve { input: welded });
    let path = g.add(Node::CurveCircle {
        resolution: segments,
        radius: radius as f32,
    });
    let swept = g.add(Node::CurveToMesh {
        curve: path,
        profile: Some(profile_curve),
        fill_caps: false,
    });
    let body = g.add(Node::MergeByDistance {
        input: swept,
        distance: WELD,
    });
    g.add(Node::LatheOutward { input: body })
}

/// `gf.loft(sections, caps=)`: the resampling route's Loft node
/// over the placed section curves.
pub fn loft(g: &mut Graph, sections: Vec<NodeId>, caps: bool) -> NodeId {
    g.add(Node::Loft { sections, caps })
}

/// `polar_steps` (words/cad_sweep): the rotation angle of every copy.
pub fn polar_steps(count: u32, angle: f64) -> Vec<f64> {
    assert!(count >= 1, "gf.polar: count >= 1");
    if count == 1 {
        return vec![0.0];
    }
    let full = (angle.abs() - 2.0 * std::f64::consts::PI).abs() <= 1e-9;
    let step = if full {
        angle / count as f64
    } else {
        angle / (count - 1) as f64
    };
    (0..count).map(|i| step * i as f64).collect()
}

/// `gf.polar(x, count, axis=, angle=, center=)`: copies rotated about
/// the axis through `center`, joined in angle order; copy 0 is the
/// input itself. Rotation matrices are the source's float64 Rodrigues
/// matrices, cast to float32 at the Combine Matrix boundary.
pub fn polar(
    g: &mut Graph,
    input: NodeId,
    count: u32,
    axis: V3,
    angle: f64,
    center: V3,
) -> NodeId {
    let len = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    let ax = [axis[0] / len, axis[1] / len, axis[2] / len];
    let mut parts = Vec::with_capacity(count as usize);
    for a in polar_steps(count, angle) {
        if a == 0.0 {
            parts.push(input);
            continue;
        }
        let (s, c) = (a.sin(), a.cos());
        let k = [
            [0.0, -ax[2], ax[1]],
            [ax[2], 0.0, -ax[0]],
            [-ax[1], ax[0], 0.0],
        ];
        let mut matrix = [[0.0f32; 4]; 4];
        for i in 0..3 {
            for j in 0..3 {
                let r = (if i == j { c } else { 0.0 }) + s * k[i][j]
                    + (1.0 - c) * ax[i] * ax[j];
                matrix[i][j] = r as f32;
            }
            // t = center - R · center
            let rc: f64 = (0..3)
                .map(|j| {
                    let r = (if i == j { c } else { 0.0 }) + s * k[i][j]
                        + (1.0 - c) * ax[i] * ax[j];
                    r * center[j]
                })
                .sum();
            matrix[i][3] = (center[i] - rc) as f32;
        }
        matrix[3] = [0.0, 0.0, 0.0, 1.0];
        parts.push(g.add(Node::TransformByMatrix { input, matrix }));
    }
    assembly(g, parts).expect("polar of count >= 1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turn_detection() {
        assert_eq!(quarter_turns([0.0, 0.0, std::f64::consts::PI]), Some([0, 0, 2]));
        assert_eq!(quarter_turns([0.0, 0.0, 0.3]), None);
        assert_eq!(
            quarter_turns([std::f64::consts::FRAC_PI_2, 0.0, 0.0]),
            Some([1, 0, 0])
        );
    }

    #[test]
    fn quarter_turn_matrix_z_half() {
        let m = quarter_turn_matrix([0, 0, 2]);
        assert_eq!(m, [[-1, 0, 0], [0, -1, 0], [0, 0, 1]]);
    }

    #[test]
    fn polar_steps_full_turn() {
        let s = polar_steps(4, 2.0 * std::f64::consts::PI);
        assert_eq!(s.len(), 4);
        assert!((s[1] - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        let s2 = polar_steps(3, std::f64::consts::PI);
        assert!((s2[1] - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    }
}
