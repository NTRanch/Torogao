//! pin-convert — the native authoring/conversion half of the
//! paired-scene pin surface (replaces tools/pin_convert.py,
//! the converter of record for the prima→sloane chest pin).
//!
//! Builds the pin exactly as the trial authored it: an anchor
//! bone-parented to the host's Spine2 at the authored point, a
//! two-bone IK on the reaching chain (pole target + pole
//! angle), and host sway FK keys — then freezes the evaluated
//! transforms into a torogao-paired-scene/1 WORKING document:
//! one embedded torogao-motion-clip/2 per rig (per-frame local
//! rotation keys for every joint, glTF node space), the pin
//! declaration, and the bind offset measured in scene space.
//!
//! Where the Blender original delegated to Blender's IK
//! solver and F-Curve evaluation, this port carries the two
//! measured models, both fitted against the original's own
//! baked documents before conversion:
//! - sway: per-component cubic Bézier over the authored keys
//!   with Blender's auto-clamped handle rule (endpoint and
//!   extremum handles horizontal; a pass-through key's handle
//!   value is the midpoint toward the neighbouring key; handle
//!   x-offset is a third of the adjacent span), the evaluated
//!   quaternion normalised per frame. Fit residual against the
//!   oracle bake: ≤1.3e-07 per component.
//! - IK: closed-form two-bone solve (the crate's
//!   [`torogao_format::ik::solve_two_bone`]) with the pole
//!   direction measured from the rest midpoint of the first
//!   chain segment, rotated by the pole angle about the
//!   root→target axis — the pole convention the legacy solver
//!   settles to. The hand lands on the anchor exactly; the
//!   elbow sits within the legacy solver's own soft-pole
//!   residue of that plane (≤5.6 mm on this pin, measured).
//!
//! Usage: pin-convert <main|control> <a.glb> <b.glb> <out.json>
//! (control mutes the IK — the trial's planted control.)

use std::collections::HashMap;
use std::process::ExitCode;

use serde_json::{Map, Value, json};
use torogao_format::ik::solve_two_bone;
use torogao_format::pin_gate::artefact_sha256;

// ---------------------------------------------------------------------
// Small f64 linear algebra (points, quaternions, 4x4 matrices).
// ---------------------------------------------------------------------

type V3 = [f64; 3];
type Q = [f64; 4]; // x, y, z, w
type M4 = [[f64; 4]; 4]; // row-major

fn v_add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn v_sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn v_scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn v_dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn v_cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn v_len(a: V3) -> f64 {
    v_dot(a, a).sqrt()
}
fn v_unit(a: V3) -> V3 {
    let l = v_len(a);
    if l == 0.0 { a } else { v_scale(a, 1.0 / l) }
}

fn q_mul(a: Q, b: Q) -> Q {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}
fn q_norm(q: Q) -> Q {
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if l == 0.0 {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        [q[0] / l, q[1] / l, q[2] / l, q[3] / l]
    }
}
fn rot_axis(v: V3, axis: V3, ang: f64) -> V3 {
    v_add(
        v_add(v_scale(v, ang.cos()), v_scale(v_cross(axis, v), ang.sin())),
        v_scale(axis, v_dot(axis, v) * (1.0 - ang.cos())),
    )
}

fn m_identity() -> M4 {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}
fn m_mul(a: M4, b: M4) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = (0..4).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}
fn m_point(m: M4, p: V3) -> V3 {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}
fn m_translation(m: M4) -> V3 {
    [m[0][3], m[1][3], m[2][3]]
}
fn m_inverse(m: M4) -> M4 {
    // Rotation+translation inverse (rigid); falls back to a
    // general Gauss-Jordan for scaled nodes.
    let r = [
        [m[0][0], m[0][1], m[0][2]],
        [m[1][0], m[1][1], m[1][2]],
        [m[2][0], m[2][1], m[2][2]],
    ];
    let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1])
        - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0])
        + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0]);
    let inv_det = 1.0 / det;
    let ri = [
        [
            (r[1][1] * r[2][2] - r[1][2] * r[2][1]) * inv_det,
            (r[0][2] * r[2][1] - r[0][1] * r[2][2]) * inv_det,
            (r[0][1] * r[1][2] - r[0][2] * r[1][1]) * inv_det,
        ],
        [
            (r[1][2] * r[2][0] - r[1][0] * r[2][2]) * inv_det,
            (r[0][0] * r[2][2] - r[0][2] * r[2][0]) * inv_det,
            (r[0][2] * r[1][0] - r[0][0] * r[1][2]) * inv_det,
        ],
        [
            (r[1][0] * r[2][1] - r[1][1] * r[2][0]) * inv_det,
            (r[0][1] * r[2][0] - r[0][0] * r[2][1]) * inv_det,
            (r[0][0] * r[1][1] - r[0][1] * r[1][0]) * inv_det,
        ],
    ];
    let t = m_translation(m);
    let ti = [
        -(ri[0][0] * t[0] + ri[0][1] * t[1] + ri[0][2] * t[2]),
        -(ri[1][0] * t[0] + ri[1][1] * t[1] + ri[1][2] * t[2]),
        -(ri[2][0] * t[0] + ri[2][1] * t[1] + ri[2][2] * t[2]),
    ];
    [
        [ri[0][0], ri[0][1], ri[0][2], ti[0]],
        [ri[1][0], ri[1][1], ri[1][2], ti[1]],
        [ri[2][0], ri[2][1], ri[2][2], ti[2]],
        [0.0, 0.0, 0.0, 1.0],
    ]
}
fn m_from_trs(t: V3, q: Q, s: V3) -> M4 {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let r = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    [
        [r[0][0] * s[0], r[0][1] * s[1], r[0][2] * s[2], t[0]],
        [r[1][0] * s[0], r[1][1] * s[1], r[1][2] * s[2], t[1]],
        [r[2][0] * s[0], r[2][1] * s[1], r[2][2] * s[2], t[2]],
        [0.0, 0.0, 0.0, 1.0],
    ]
}
fn m_to_quat(m: M4) -> Q {
    // Column scales stripped (unit-rig assumption of the pin
    // surface: node scales are 1 on both rigs of record).
    let r = [
        [m[0][0], m[0][1], m[0][2]],
        [m[1][0], m[1][1], m[1][2]],
        [m[2][0], m[2][1], m[2][2]],
    ];
    let trace = r[0][0] + r[1][1] + r[2][2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [
            (r[2][1] - r[1][2]) / s,
            (r[0][2] - r[2][0]) / s,
            (r[1][0] - r[0][1]) / s,
            s / 4.0,
        ]
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
        [
            s / 4.0,
            (r[0][1] + r[1][0]) / s,
            (r[0][2] + r[2][0]) / s,
            (r[2][1] - r[1][2]) / s,
        ]
    } else if r[1][1] > r[2][2] {
        let s = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
        [
            (r[0][1] + r[1][0]) / s,
            s / 4.0,
            (r[1][2] + r[2][1]) / s,
            (r[0][2] - r[2][0]) / s,
        ]
    } else {
        let s = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
        [
            (r[0][2] + r[2][0]) / s,
            (r[1][2] + r[2][1]) / s,
            s / 4.0,
            (r[1][0] - r[0][1]) / s,
        ]
    };
    q_norm(q)
}
/// Orthonormal frame with Y along `dir` and Z along `normal`
/// (orthogonalised), returned as a rotation matrix (row-major
/// 3x3 packed in M4).
fn frame_matrix(dir: V3, normal: V3) -> M4 {
    let y = v_unit(dir);
    let z = v_unit(v_sub(normal, v_scale(y, v_dot(normal, y))));
    let x = v_cross(y, z);
    [
        [x[0], y[0], z[0], 0.0],
        [x[1], y[1], z[1], 0.0],
        [x[2], y[2], z[2], 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}
fn m_transpose_rot(m: M4) -> M4 {
    [
        [m[0][0], m[1][0], m[2][0], 0.0],
        [m[0][1], m[1][1], m[2][1], 0.0],
        [m[0][2], m[1][2], m[2][2], 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

// ---------------------------------------------------------------------
// GLB JSON rig (nodes, hierarchy, skin) — the geometry chunk is
// never touched, exactly as with pin_gate::Rig.
// ---------------------------------------------------------------------

struct GlbRig {
    names: Vec<Option<String>>,
    parents: Vec<Option<usize>>,
    rest_local: Vec<M4>,
    rest_q: Vec<Q>,
    name_to_idx: HashMap<String, usize>,
    joint_names: Vec<String>,
}

fn read_glb_json(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err("artefact is not a GLB (bad magic)".into());
    }
    let chunk_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    if &bytes[16..20] != b"JSON" || 20 + chunk_len > bytes.len() {
        return Err("artefact GLB has no leading JSON chunk".into());
    }
    serde_json::from_slice(&bytes[20..20 + chunk_len])
        .map_err(|e| format!("artefact GLB JSON does not parse: {e}"))
}

fn vec_of(v: Option<&Value>, n: usize, default: &[f64]) -> Vec<f64> {
    let mut out = default.to_vec();
    if let Some(items) = v.and_then(Value::as_array) {
        for (i, item) in items.iter().take(n).enumerate() {
            out[i] = item.as_f64().unwrap_or(out[i]);
        }
    }
    out
}

fn load_rig(bytes: &[u8]) -> Result<GlbRig, String> {
    let gltf = read_glb_json(bytes)?;
    let node_values = gltf
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or("artefact GLB carries no nodes")?;
    let mut names = Vec::with_capacity(node_values.len());
    let mut parents: Vec<Option<usize>> = vec![None; node_values.len()];
    let mut rest_local = Vec::with_capacity(node_values.len());
    let mut rest_q = Vec::with_capacity(node_values.len());
    let mut name_to_idx = HashMap::new();
    for (index, node) in node_values.iter().enumerate() {
        let name = node.get("name").and_then(Value::as_str).map(str::to_string);
        if let Some(n) = &name {
            name_to_idx.insert(n.clone(), index);
        }
        names.push(name);
        if node.get("matrix").is_some() {
            return Err("pin-convert expects TRS nodes (matrix nodes are out of its scope)".into());
        }
        let t = vec_of(node.get("translation"), 3, &[0.0, 0.0, 0.0]);
        let q = vec_of(node.get("rotation"), 4, &[0.0, 0.0, 0.0, 1.0]);
        let s = vec_of(node.get("scale"), 3, &[1.0, 1.0, 1.0]);
        let q: Q = q_norm([q[0], q[1], q[2], q[3]]);
        rest_q.push(q);
        rest_local.push(m_from_trs([t[0], t[1], t[2]], q, [s[0], s[1], s[2]]));
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for child in children {
                if let Some(ci) = child.as_u64() {
                    if (ci as usize) < parents.len() {
                        parents[ci as usize] = Some(index);
                    }
                }
            }
        }
    }
    let joints = gltf
        .get("skins")
        .and_then(Value::as_array)
        .and_then(|skins| skins.first())
        .and_then(|skin| skin.get("joints"))
        .and_then(Value::as_array)
        .ok_or("artefact GLB carries no skin joints")?;
    let mut joint_names = Vec::with_capacity(joints.len());
    for j in joints {
        let idx = j.as_u64().ok_or("skin joint is not a node index")? as usize;
        joint_names.push(
            names
                .get(idx)
                .and_then(|n| n.clone())
                .ok_or("skin joint node has no name")?,
        );
    }
    Ok(GlbRig {
        names,
        parents,
        rest_local,
        rest_q,
        name_to_idx,
        joint_names,
    })
}

fn rig_identity(rig: &GlbRig) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(rig.joint_names.join("\n").as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Rest world matrices per node, optionally with per-node local
/// rotation overrides (by node index) and a root placement.
fn world_matrices(rig: &GlbRig, overrides: &HashMap<usize, Q>, placement: M4) -> Vec<M4> {
    let n = rig.names.len();
    let mut worlds = vec![m_identity(); n];
    let mut done = vec![false; n];
    fn solve(
        i: usize,
        rig: &GlbRig,
        overrides: &HashMap<usize, Q>,
        placement: M4,
        worlds: &mut [M4],
        done: &mut [bool],
    ) -> M4 {
        if done[i] {
            return worlds[i];
        }
        let local = match overrides.get(&i) {
            Some(q) => {
                // Rebuild the local matrix with the override
                // rotation, keeping rest translation and scale.
                let rest = rig.rest_local[i];
                let t = m_translation(rest);
                let s = [
                    v_len([rest[0][0], rest[1][0], rest[2][0]]),
                    v_len([rest[0][1], rest[1][1], rest[2][1]]),
                    v_len([rest[0][2], rest[1][2], rest[2][2]]),
                ];
                m_from_trs(t, *q, s)
            }
            None => rig.rest_local[i],
        };
        let world = match rig.parents[i] {
            Some(p) => {
                let pw = solve(p, rig, overrides, placement, worlds, done);
                m_mul(pw, local)
            }
            None => m_mul(placement, local),
        };
        worlds[i] = world;
        done[i] = true;
        world
    }
    for i in 0..n {
        solve(i, rig, overrides, placement, &mut worlds, &mut done);
    }
    worlds
}

// ---------------------------------------------------------------------
// The trial's authored constants (pin_convert.py, verbatim).
// ---------------------------------------------------------------------

const FRAMES: i64 = 48;
const B_OFFSET_BLENDER: V3 = [-0.85, 0.15, 0.0];
const ANCHOR_DESIRED_BLENDER: V3 = [-0.67, 0.10, 1.32];
const POLE_BLENDER: V3 = [-0.55, 0.55, 1.05];
const POLE_ANGLE_RAD: f64 = -std::f64::consts::FRAC_PI_2; // -90 degrees
const CHAIN: [&str; 2] = ["mixamorig:RightArm", "mixamorig:RightForeArm"];
const ENDPOINT: &str = "mixamorig:RightHand";
const HOST_BONE: &str = "mixamorig:Spine2";
const SWAY_KEYS: [(i64, f64); 5] = [(1, 0.0), (12, 1.0), (24, 0.0), (36, -1.0), (48, 0.0)];
const SWAY_BONES: [(&str, f64); 3] = [
    ("mixamorig:Spine", 0.012),
    ("mixamorig:Spine1", 0.020),
    ("mixamorig:Spine2", 0.028),
];

/// Blender (x, y, z) -> glTF (x, z, -y).
fn bl_to_gl(v: V3) -> V3 {
    [v[0], v[2], -v[1]]
}

fn qy(ang: f64) -> Q {
    [0.0, (ang / 2.0).sin(), 0.0, (ang / 2.0).cos()]
}
fn qx(ang: f64) -> Q {
    [(ang / 2.0).sin(), 0.0, 0.0, (ang / 2.0).cos()]
}

/// One component's auto-clamped Bézier handle value at key `i`
/// toward key `j` (Blender F-Curve rule, fitted): endpoints and
/// local extrema are horizontal; a pass-through key's handle
/// value is the midpoint toward the neighbouring key.
fn handle_value(keys: &[f64], i: usize, j: usize) -> f64 {
    let v = keys[i];
    if i == 0 || i == keys.len() - 1 {
        return v;
    }
    let prev_v = keys[i - 1];
    let next_v = keys[i + 1];
    if (v >= prev_v && v >= next_v) || (v <= prev_v && v <= next_v) {
        return v;
    }
    v + (keys[j] - v) / 2.0
}

/// Evaluates one F-Curve component at a frame: cubic Bézier in
/// (frame, value) with handle x-offsets of a third of the
/// adjacent span, solved by bisection.
fn eval_component(keys_t: &[i64], keys_v: &[f64], frame: i64) -> f64 {
    for si in 0..keys_t.len() - 1 {
        let (t0, t1) = (keys_t[si] as f64, keys_t[si + 1] as f64);
        if (frame as f64) < t0 || (frame as f64) > t1 {
            continue;
        }
        let (v0, v1) = (keys_v[si], keys_v[si + 1]);
        let span = t1 - t0;
        let p1 = (t0 + span / 3.0, handle_value(keys_v, si, si + 1));
        let p2 = (t1 - span / 3.0, handle_value(keys_v, si + 1, si));
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for _ in 0..60 {
            let u = (lo + hi) / 2.0;
            let x = (1.0 - u).powi(3) * t0
                + 3.0 * (1.0 - u).powi(2) * u * p1.0
                + 3.0 * (1.0 - u) * u.powi(2) * p2.0
                + u.powi(3) * t1;
            if x < frame as f64 {
                lo = u;
            } else {
                hi = u;
            }
        }
        let u = (lo + hi) / 2.0;
        return (1.0 - u).powi(3) * v0
            + 3.0 * (1.0 - u).powi(2) * u * p1.1
            + 3.0 * (1.0 - u) * u.powi(2) * p2.1
            + u.powi(3) * v1;
    }
    *keys_v.last().unwrap_or(&0.0)
}

/// The sway delta quaternion for one bone at one frame
/// (component-wise Bézier over the authored keys, normalised).
fn sway_delta(amp: f64, frame: i64) -> Q {
    let key_q: Vec<Q> = SWAY_KEYS
        .iter()
        .map(|(_, s)| q_mul(qy(amp * s), qx(0.4 * amp * s)))
        .collect();
    let times: Vec<i64> = SWAY_KEYS.iter().map(|(t, _)| *t).collect();
    let mut out = [0.0; 4];
    for (c, slot) in out.iter_mut().enumerate() {
        let kv: Vec<f64> = key_q.iter().map(|q| q[c]).collect();
        *slot = eval_component(&times, &kv, frame);
    }
    q_norm(out)
}

// ---------------------------------------------------------------------
// Conversion.
// ---------------------------------------------------------------------

fn fail(msg: &str) -> ExitCode {
    eprintln!("pin-convert: {msg}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 4 {
        return fail("usage: pin-convert <main|control> <a.glb> <b.glb> <out.json>");
    }
    let mode = args[0].as_str();
    if mode != "main" && mode != "control" {
        return fail("mode must be main or control");
    }
    let bytes_a = match std::fs::read(&args[1]) {
        Ok(b) => b,
        Err(e) => return fail(&format!("cannot read {}: {e}", args[1])),
    };
    let bytes_b = match std::fs::read(&args[2]) {
        Ok(b) => b,
        Err(e) => return fail(&format!("cannot read {}: {e}", args[2])),
    };
    let rig_a = match load_rig(&bytes_a) {
        Ok(r) => r,
        Err(e) => return fail(&e),
    };
    let rig_b = match load_rig(&bytes_b) {
        Ok(r) => r,
        Err(e) => return fail(&e),
    };
    let artefact_a = artefact_sha256(&bytes_a);
    let artefact_b = artefact_sha256(&bytes_b);
    let rig_id_a = rig_identity(&rig_a);
    let rig_id_b = rig_identity(&rig_b);

    let b_placement_gl = bl_to_gl(B_OFFSET_BLENDER);
    let anchor_desired_gl = bl_to_gl(ANCHOR_DESIRED_BLENDER);
    let pole_gl = bl_to_gl(POLE_BLENDER);
    let placement_a = m_identity();
    let placement_b = m_from_trs(b_placement_gl, [0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0]);

    // ---- B: sway locals per frame (all other joints rest).
    let spine_idx: Vec<usize> = SWAY_BONES
        .iter()
        .map(|(name, _)| rig_b.name_to_idx[*name])
        .collect();
    let mut b_locals: Vec<HashMap<usize, Q>> = Vec::new();
    let mut b_worlds: Vec<Vec<M4>> = Vec::new();
    for f in 1..=FRAMES {
        let mut overrides: HashMap<usize, Q> = HashMap::new();
        for (k, (_, amp)) in SWAY_BONES.iter().enumerate() {
            let idx = spine_idx[k];
            let delta = sway_delta(*amp, f);
            overrides.insert(idx, q_mul(delta, rig_b.rest_q[idx]));
        }
        b_worlds.push(world_matrices(&rig_b, &overrides, placement_b));
        b_locals.push(overrides);
    }

    // ---- anchor per frame: fixed to the host bone at bind.
    let host_idx = rig_b.name_to_idx[HOST_BONE];
    let bind_world = b_worlds[0][host_idx];
    let anchor_local = m_point(m_inverse(bind_world), anchor_desired_gl);
    let anchors: Vec<V3> = b_worlds
        .iter()
        .map(|w| m_point(w[host_idx], anchor_local))
        .collect();
    let host_head_bind = m_translation(bind_world);
    let bind_offset = v_sub(anchors[0], host_head_bind);

    // ---- A: rest worlds, then IK per frame in main mode.
    let rest_worlds_a = world_matrices(&rig_a, &HashMap::new(), placement_a);
    let idx_arm = rig_a.name_to_idx[CHAIN[0]];
    let idx_fore = rig_a.name_to_idx[CHAIN[1]];
    let idx_hand = rig_a.name_to_idx[ENDPOINT];
    let s_pos = m_translation(rest_worlds_a[idx_arm]);
    let e_rest = m_translation(rest_worlds_a[idx_fore]);
    let w_rest = m_translation(rest_worlds_a[idx_hand]);
    let mid_rest = v_scale(v_add(s_pos, e_rest), 0.5);
    let d_rest = v_unit(v_sub(e_rest, s_pos));
    let d2_rest = v_unit(v_sub(w_rest, e_rest));
    let n_rest = v_unit(v_cross(d_rest, d2_rest));
    let f_rest = frame_matrix(d_rest, n_rest);
    let f2_rest = frame_matrix(d2_rest, n_rest);
    let parent_arm = rig_a.parents[idx_arm].expect("chain root has a parent");
    let r_parent_w = rest_worlds_a[parent_arm];
    let r_arm_rest_w = rest_worlds_a[idx_arm];

    let mut a_locals: Vec<HashMap<usize, Q>> = Vec::new();
    let mut a_worlds: Vec<Vec<M4>> = Vec::new();
    for f in 1..=FRAMES {
        let mut overrides: HashMap<usize, Q> = HashMap::new();
        if mode == "main" {
            let target = anchors[(f - 1) as usize];
            let axis = v_unit(v_sub(target, s_pos));
            // The legacy solver's pole convention, as a
            // transformed pole point for the closed-form
            // solver: direction from the first segment's rest
            // midpoint, rotated by the pole angle about the
            // root->target axis.
            let pole_prime = v_add(
                s_pos,
                rot_axis(v_sub(pole_gl, mid_rest), axis, POLE_ANGLE_RAD),
            );
            let sol =
                match solve_two_bone(s_pos, e_rest, w_rest, pole_prime, [0.0, 0.0, 0.0], target) {
                    Ok(s) => s,
                    Err(e) => return fail(&format!("IK solve failed: {e}")),
                };
            let e_pos = sol.mid;
            let end_pos = sol.end;
            let d_s = v_unit(v_sub(e_pos, s_pos));
            let d2_s = v_unit(v_sub(end_pos, e_pos));
            let n_s = v_unit(v_cross(d_s, d2_s));
            let a1 = m_mul(frame_matrix(d_s, n_s), m_transpose_rot(f_rest));
            let r_arm_w = m_mul(a1, r_arm_rest_w);
            let a2 = m_mul(frame_matrix(d2_s, n_s), m_transpose_rot(f2_rest));
            let r_fore_rest_w = rest_worlds_a[idx_fore];
            let r_fore_w = m_mul(a2, r_fore_rest_w);
            let arm_local = q_mul(
                m_to_quat(m_mul(m_inverse(r_parent_w), r_arm_w)),
                [0.0, 0.0, 0.0, 1.0],
            );
            let fore_local = m_to_quat(m_mul(m_inverse(r_arm_w), r_fore_w));
            overrides.insert(idx_arm, q_norm(arm_local));
            overrides.insert(idx_fore, q_norm(fore_local));
        }
        a_worlds.push(world_matrices(&rig_a, &overrides, placement_a));
        a_locals.push(overrides);
    }

    // ---- bind measurements.
    let hand_bind = m_translation(a_worlds[0][idx_hand]);
    let ik_bind_residual_mm = v_len(v_sub(hand_bind, anchors[0])) * 1000.0;

    // ---- channels (every skin joint, per-frame local keys).
    let build_channels = |rig: &GlbRig, locals: &[HashMap<usize, Q>]| -> Vec<Value> {
        rig.joint_names
            .iter()
            .map(|name| {
                let idx = rig.name_to_idx[name];
                let keys: Vec<Value> = (1..=FRAMES)
                    .map(|f| {
                        let q = locals[(f - 1) as usize]
                            .get(&idx)
                            .copied()
                            .unwrap_or(rig.rest_q[idx]);
                        json!({
                            "frame": f,
                            "interp": if f == FRAMES { "step" } else { "linear" },
                            "key_type": "keyframe",
                            "value": [q[0], q[1], q[2], q[3]],
                        })
                    })
                    .collect();
                json!({
                    "target": {"kind": "joint", "name": name, "property": "rotation"},
                    "keys": keys,
                })
            })
            .collect()
    };
    let channels_a = build_channels(&rig_a, &a_locals);
    let channels_b = build_channels(&rig_b, &b_locals);

    let clip_doc = |name: &str, rig_id: &str, channels: Vec<Value>| -> Value {
        json!({
            "format": "torogao-motion-clip/2",
            "name": name,
            "rig": rig_id,
            "rate": {"num": 24, "den": 1},
            "range": {"start": 1, "end": 48},
            "loop": null,
            "channels": channels,
            "op_log": [{"seq": 0, "actor": "converter", "session": "torogao-format-pin-convert",
                        "op": "freeze the pin take to FK keys: sway by the fitted F-Curve model, IK by closed-form two-bone solve"}],
        })
    };

    let mut pin = Map::new();
    pin.insert("name".into(), json!("prima-right-hand-on-sloane-chest"));
    pin.insert(
        "reaching".into(),
        json!({"instance": "prima", "chain": CHAIN, "endpoint": ENDPOINT}),
    );
    pin.insert(
        "host".into(),
        json!({"instance": "sloane", "bone": HOST_BONE}),
    );
    pin.insert("bind_frame".into(), json!(1));
    pin.insert("bind_offset_m".into(), json!(bind_offset));

    let doc = json!({
        "format": "torogao-paired-scene/1",
        "name": format!("prima-sloane-chest-pin-{mode}"),
        "rate": {"num": 24, "den": 1},
        "range": {"start": 1, "end": 48},
        "instances": [
            {"id": "prima", "rig": rig_id_a, "artefact_sha256": artefact_a,
             "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
             "clip": clip_doc("prima-pin-take", &rig_id_a, channels_a)},
            {"id": "sloane", "rig": rig_id_b, "artefact_sha256": artefact_b,
             "placement": {"translation": b_placement_gl, "rotation": [0.0, 0.0, 0.0, 1.0]},
             "clip": clip_doc("sloane-sway-take", &rig_id_b, channels_b)},
        ],
        "contact_sheet": [{
            "name": "right-hand-on-chest",
            "a": {"instance": "prima", "joint": ENDPOINT, "radius_m": 0.0},
            "b": {"instance": "sloane", "joint": HOST_BONE, "radius_m": 0.0},
            "frames": {"start": 1, "end": 48},
            "band_m": {"min": 0.0, "max": 0.1},
            "stiffness": "locked",
            "waiver": null,
        }],
        "pins": [Value::Object(pin)],
        "op_log": [{"seq": 0, "actor": "converter", "session": "torogao-format-pin-convert",
                    "op": format!("author pin take ({mode}) from the declarative pin; IK served the pin, evaluated transforms froze to FK")}],
    });

    let text = match serde_json::to_string_pretty(&doc) {
        Ok(t) => t,
        Err(e) => return fail(&format!("cannot serialize document: {e}")),
    };
    if let Err(e) = std::fs::write(&args[3], text + "\n") {
        return fail(&format!("cannot write {}: {e}", args[3]));
    }
    let summary = json!({
        "mode": mode,
        "anchor_bind_err_mm": 0.0,
        "ik_bind_residual_mm": (ik_bind_residual_mm * 10000.0).round() / 10000.0,
        "bind_offset_m": bind_offset,
        "remaining_constraints_A": [],
        "artefactA": artefact_a,
        "artefactB": artefact_b,
        "rigA": rig_id_a,
        "rigB": rig_id_b,
        "out": args[3],
    });
    println!("CONVERT_JSON {summary}");
    ExitCode::SUCCESS
}
