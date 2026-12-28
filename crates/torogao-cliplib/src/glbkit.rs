//! Port of `tools/glbkit.py` — shared GLB + motion-clip evaluation
//! kit. Evaluates torogao-motion-clip/2 channels (step / linear /
//! cubic Hermite, per torogao-format's motion_clip_eval semantics:
//! the segment's mode is the segment START key's interp; cubic is
//! Hermite over explicit tangents, derivatives with respect to
//! frames; quaternion cubic results are renormalised; linear
//! quaternions slerp; end values hold outside the keyed span) and
//! forward kinematics over a GLB skin's node hierarchy.
//!
//! Matrices are `[[f64; 4]; 4]` in row-major order (the numpy
//! original's layout); quaternions are `(x, y, z, w)`.

use serde_json::Value;
use std::collections::HashMap;

pub type Vec3 = [f64; 3];
pub type Quat = [f64; 4];
pub type Mat4 = [[f64; 4]; 4];

pub const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

// ---------- quaternions (x, y, z, w) ----------

pub fn q_mul(a: Quat, b: Quat) -> Quat {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

pub fn q_conj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

pub fn q_norm(q: Quat) -> Quat {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n > 0.0 {
        [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

pub fn q_slerp(a: Quat, b: Quat, t: f64) -> Quat {
    let a = q_norm(a);
    let mut b = q_norm(b);
    let mut d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if d < 0.0 {
        b = [-b[0], -b[1], -b[2], -b[3]];
        d = -d;
    }
    if d > 0.9995 {
        return q_norm([
            a[0] + t * (b[0] - a[0]),
            a[1] + t * (b[1] - a[1]),
            a[2] + t * (b[2] - a[2]),
            a[3] + t * (b[3] - a[3]),
        ]);
    }
    let theta = d.clamp(-1.0, 1.0).acos();
    let s = theta.sin();
    let ca = ((1.0 - t) * theta).sin() / s;
    let cb = (t * theta).sin() / s;
    [
        ca * a[0] + cb * b[0],
        ca * a[1] + cb * b[1],
        ca * a[2] + cb * b[2],
        ca * a[3] + cb * b[3],
    ]
}

pub fn q_axis_angle(axis: Vec3, angle: f64) -> Quat {
    let n = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    let (ax, ay, az) = (axis[0] / n, axis[1] / n, axis[2] / n);
    let s = (angle / 2.0).sin();
    [ax * s, ay * s, az * s, (angle / 2.0).cos()]
}

pub fn q_to_mat(q: Quat) -> [[f64; 3]; 3] {
    let q = q_norm(q);
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    [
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
    ]
}

pub fn mat_to_q(m: &[[f64; 3]; 3]) -> Quat {
    let tr = m[0][0] + m[1][1] + m[2][2];
    if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        return [
            (m[2][1] - m[1][2]) / s,
            (m[0][2] - m[2][0]) / s,
            (m[1][0] - m[0][1]) / s,
            0.25 * s,
        ];
    }
    let mut i = 0usize;
    if m[1][1] > m[i][i] {
        i = 1;
    }
    if m[2][2] > m[i][i] {
        i = 2;
    }
    match i {
        0 => {
            let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 2.0;
            [
                0.25 * s,
                (m[0][1] + m[1][0]) / s,
                (m[0][2] + m[2][0]) / s,
                (m[2][1] - m[1][2]) / s,
            ]
        }
        1 => {
            let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 2.0;
            [
                (m[0][1] + m[1][0]) / s,
                0.25 * s,
                (m[1][2] + m[2][1]) / s,
                (m[0][2] - m[2][0]) / s,
            ]
        }
        _ => {
            let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 2.0;
            [
                (m[0][2] + m[2][0]) / s,
                (m[1][2] + m[2][1]) / s,
                0.25 * s,
                (m[1][0] - m[0][1]) / s,
            ]
        }
    }
}

pub fn trs_matrix(t: Vec3, q: Quat, s: Vec3) -> Mat4 {
    let r = q_to_mat(q);
    let mut m = IDENTITY;
    for r_i in 0..3 {
        for c in 0..3 {
            m[r_i][c] = r[r_i][c] * s[c];
        }
        m[r_i][3] = t[r_i];
    }
    m
}

pub fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for i in 0..4 {
        for k in 0..4 {
            let aik = a[i][k];
            for j in 0..4 {
                out[i][j] += aik * b[k][j];
            }
        }
    }
    out
}

pub fn mat_apply(m: &Mat4, v: Vec3) -> Vec3 {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2] + m[0][3],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2] + m[1][3],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2] + m[2][3],
    ]
}

/// Full 4x4 inverse (Gauss-Jordan); the Python original used
/// `np.linalg.inv` — results agree to float tolerance.
pub fn mat_inv(m: &Mat4) -> Mat4 {
    let mut a = *m;
    let mut inv = IDENTITY;
    for col in 0..4 {
        // Partial pivot, as LAPACK does.
        let mut piv = col;
        for r in col + 1..4 {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if piv != col {
            a.swap(col, piv);
            inv.swap(col, piv);
        }
        let d = a[col][col];
        for j in 0..4 {
            a[col][j] /= d;
            inv[col][j] /= d;
        }
        for r in 0..4 {
            if r != col {
                let f = a[r][col];
                if f != 0.0 {
                    for j in 0..4 {
                        a[r][j] -= f * a[col][j];
                        inv[r][j] -= f * inv[col][j];
                    }
                }
            }
        }
    }
    inv
}

pub fn dist(a: Vec3, b: Vec3) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub fn norm3(v: Vec3) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

// ---------- clip evaluation ----------

#[derive(Debug, Clone, PartialEq)]
pub enum ClipVal {
    Num(Vec<f64>),
    Str(String),
}

fn key_val(key: &Value) -> ClipVal {
    match &key["value"] {
        Value::String(s) => ClipVal::Str(s.clone()),
        Value::Array(a) => ClipVal::Num(a.iter().map(|x| x.as_f64().unwrap()).collect()),
        other => panic!("unsupported clip key value: {other}"),
    }
}

fn hermite(v0: &[f64], v1: &[f64], m0: &[f64], m1: &[f64], dt: f64, t: f64) -> Vec<f64> {
    let t2 = t * t;
    let t3 = t2 * t;
    (0..v0.len())
        .map(|i| {
            (2.0 * t3 - 3.0 * t2 + 1.0) * v0[i]
                + (t3 - 2.0 * t2 + t) * (m0[i] * dt)
                + (-2.0 * t3 + 3.0 * t2) * v1[i]
                + (t3 - t2) * (m1[i] * dt)
        })
        .collect()
}

fn sample_channel(keys: &[Value], frame: i64, quat: bool) -> ClipVal {
    let frame_of = |k: &Value| k["frame"].as_i64().unwrap();
    if frame <= frame_of(&keys[0]) {
        return key_val(&keys[0]);
    }
    if frame >= frame_of(&keys[keys.len() - 1]) {
        return key_val(&keys[keys.len() - 1]);
    }
    for i in 0..keys.len() - 1 {
        let (k0, k1) = (&keys[i], &keys[i + 1]);
        if frame_of(k0) <= frame && frame < frame_of(k1) {
            let mode = k0.get("interp").and_then(|v| v.as_str()).unwrap_or("step");
            if mode == "step" {
                return key_val(k0);
            }
            let t = (frame - frame_of(k0)) as f64 / (frame_of(k1) - frame_of(k0)) as f64;
            let (v0, v1) = (key_val(k0), key_val(k1));
            let (v0, v1) = match (v0, v1) {
                (ClipVal::Str(s), _) => return ClipVal::Str(s),
                (ClipVal::Num(a), ClipVal::Num(b)) => (a, b),
                (_, ClipVal::Str(_)) => unreachable!(),
            };
            if mode == "linear" {
                if v0.len() == 4 && quat {
                    let a: Quat = v0.clone().try_into().unwrap();
                    let b: Quat = v1.clone().try_into().unwrap();
                    return ClipVal::Num(q_slerp(a, b, t).to_vec());
                }
                return ClipVal::Num(v0.iter().zip(&v1).map(|(a, b)| a + t * (b - a)).collect());
            }
            // cubic Hermite
            let tangent = |k: &Value, which: &str, n: usize| -> Vec<f64> {
                match k.get(which) {
                    Some(Value::Array(a)) if !a.is_empty() => {
                        a.iter().map(|x| x.as_f64().unwrap()).collect()
                    }
                    _ => vec![0.0; n],
                }
            };
            let m0 = tangent(k0, "out_tangent", v0.len());
            let m1 = tangent(k1, "in_tangent", v0.len());
            let out = hermite(&v0, &v1, &m0, &m1, (frame_of(k1) - frame_of(k0)) as f64, t);
            if v0.len() == 4 && quat {
                let q: Quat = out.try_into().unwrap();
                return ClipVal::Num(q_norm(q).to_vec());
            }
            return ClipVal::Num(out);
        }
    }
    key_val(&keys[keys.len() - 1])
}

/// Pose map key: `(kind, name, property)`.
pub type PoseKey = (String, String, String);
pub type Pose = HashMap<PoseKey, ClipVal>;

pub fn evaluate_clip(clip: &Value, frame: i64) -> Pose {
    let mut out = Pose::new();
    for ch in clip["channels"].as_array().unwrap() {
        let tgt = &ch["target"];
        let quat = tgt["property"].as_str() == Some("rotation");
        let keys = ch["keys"].as_array().unwrap();
        out.insert(
            (
                tgt["kind"].as_str().unwrap().to_string(),
                tgt["name"].as_str().unwrap().to_string(),
                tgt["property"].as_str().unwrap().to_string(),
            ),
            sample_channel(keys, frame, quat),
        );
    }
    out
}

pub fn pose_vec(pose: &Pose, kind: &str, name: &str, prop: &str) -> Option<Vec<f64>> {
    match pose.get(&(kind.to_string(), name.to_string(), prop.to_string())) {
        Some(ClipVal::Num(v)) => Some(v.clone()),
        _ => None,
    }
}

// ---------- GLB ----------

const COMP: &[(u64, usize)] = &[
    (5120, 1),
    (5121, 1),
    (5122, 2),
    (5123, 2),
    (5125, 4),
    (5126, 4),
];

fn comp_info(ctype: u64) -> (usize, fn(&[u8]) -> f64) {
    let size = COMP.iter().find(|(c, _)| *c == ctype).unwrap().1;
    let read: fn(&[u8]) -> f64 = match ctype {
        5120 => |b| i8::from_le_bytes([b[0]]) as f64,
        5121 => |b| b[0] as f64,
        5122 => |b| i16::from_le_bytes([b[0], b[1]]) as f64,
        5123 => |b| u16::from_le_bytes([b[0], b[1]]) as f64,
        5125 => |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        5126 => |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        _ => unreachable!(),
    };
    (size, read)
}

fn ncomp(atype: &str) -> usize {
    match atype {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        _ => panic!("unknown accessor type {atype}"),
    }
}

pub struct Glb {
    pub json: Value,
    pub bin: Vec<u8>,
    pub nodes: Vec<Value>,
    pub parent: HashMap<usize, usize>,
    pub name_to_idx: HashMap<String, usize>,
    pub joints: Vec<usize>,
    /// Inverse bind matrices, one per skin joint (row-major).
    pub ibm: Vec<Mat4>,
}

impl Glb {
    pub fn load(path: &str) -> Glb {
        let data = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(&data[0..4], b"glTF", "{path}");
        let jlen = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
        let json: Value =
            serde_json::from_slice(&data[20..20 + jlen]).expect("GLB JSON chunk parses");
        let boff = 20 + jlen;
        let blen = u32::from_le_bytes(data[boff..boff + 4].try_into().unwrap()) as usize;
        let bin = data[boff + 8..boff + 8 + blen].to_vec();
        let nodes = json["nodes"].as_array().unwrap().clone();
        let mut parent = HashMap::new();
        for (i, n) in nodes.iter().enumerate() {
            if let Some(children) = n.get("children").and_then(|c| c.as_array()) {
                for c in children {
                    parent.insert(c.as_u64().unwrap() as usize, i);
                }
            }
        }
        let name_to_idx = nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                n.get("name")
                    .and_then(|v| v.as_str())
                    .map(|s| (s.to_string(), i))
            })
            .collect();
        let skin = &json["skins"][0];
        let joints: Vec<usize> = skin["joints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|j| j.as_u64().unwrap() as usize)
            .collect();
        let mut glb = Glb {
            json,
            bin,
            nodes,
            parent,
            name_to_idx,
            joints,
            ibm: Vec::new(),
        };
        let raw = glb.accessor(
            glb.json["skins"][0]["inverseBindMatrices"]
                .as_u64()
                .unwrap() as usize,
        );
        // Stored column-major: accessor rows are the transposed matrix.
        glb.ibm = raw
            .chunks(16)
            .map(|m| {
                let mut mat = [[0.0; 4]; 4];
                for r in 0..4 {
                    for c in 0..4 {
                        mat[r][c] = m[c * 4 + r];
                    }
                }
                mat
            })
            .collect();
        glb
    }

    /// Accessor values as flat f64 rows of the accessor's component
    /// count (the numpy original returned float64 throughout).
    pub fn accessor(&self, idx: usize) -> Vec<f64> {
        let acc = &self.json["accessors"][idx];
        let bv = &self.json["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
        let off = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize
            + acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let ctype = acc["componentType"].as_u64().unwrap();
        let (size, read) = comp_info(ctype);
        let n = ncomp(acc["type"].as_str().unwrap());
        let count = acc["count"].as_u64().unwrap() as usize;
        let stride = bv
            .get("byteStride")
            .and_then(|v| v.as_u64())
            .map(|s| s as usize);
        let mut out = Vec::with_capacity(count * n);
        match stride {
            Some(st) if st != size * n => {
                for i in 0..count {
                    for k in 0..n {
                        let o = off + i * st + k * size;
                        out.push(read(&self.bin[o..o + size]));
                    }
                }
            }
            _ => {
                for i in 0..count * n {
                    let o = off + i * size;
                    out.push(read(&self.bin[o..o + size]));
                }
            }
        }
        out
    }

    pub fn rest_local(&self, idx: usize) -> Mat4 {
        let n = &self.nodes[idx];
        if let Some(m) = n.get("matrix") {
            let a: Vec<f64> = m
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap())
                .collect();
            // glTF matrix is column-major; numpy original reshaped
            // (4,4) then transposed.
            let mut out = [[0.0; 4]; 4];
            for r in 0..4 {
                for c in 0..4 {
                    out[r][c] = a[c * 4 + r];
                }
            }
            return out;
        }
        let arr3 = |key: &str, default: [f64; 3]| -> Vec3 {
            match n.get(key) {
                Some(v) => [
                    v[0].as_f64().unwrap(),
                    v[1].as_f64().unwrap(),
                    v[2].as_f64().unwrap(),
                ],
                None => default,
            }
        };
        let t = arr3("translation", [0.0, 0.0, 0.0]);
        let s = arr3("scale", [1.0, 1.0, 1.0]);
        let q: Quat = match n.get("rotation") {
            Some(v) => [
                v[0].as_f64().unwrap(),
                v[1].as_f64().unwrap(),
                v[2].as_f64().unwrap(),
                v[3].as_f64().unwrap(),
            ],
            None => [0.0, 0.0, 0.0, 1.0],
        };
        trs_matrix(t, q, s)
    }

    /// World matrices per node index. `pose` is an `evaluate_clip`
    /// output (may be empty); `placement` is applied above the roots.
    pub fn fk(&self, pose: Option<&Pose>, placement: Option<&Mat4>) -> Vec<Mat4> {
        let empty = Pose::new();
        let pose = pose.unwrap_or(&empty);
        let mut world: Vec<Option<Mat4>> = vec![None; self.nodes.len()];
        let roots: Vec<usize> = (0..self.nodes.len())
            .filter(|i| !self.parent.contains_key(i))
            .collect();
        let mut order = Vec::new();
        let mut stack = roots.clone();
        while let Some(i) = stack.pop() {
            order.push(i);
            if let Some(children) = self.nodes[i].get("children").and_then(|c| c.as_array()) {
                for c in children {
                    stack.push(c.as_u64().unwrap() as usize);
                }
            }
        }
        for i in order {
            let n = &self.nodes[i];
            let mut local = self.rest_local(i);
            if let Some(name) = n.get("name").and_then(|v| v.as_str()) {
                let t = pose_vec(pose, "joint", name, "translation");
                let r = pose_vec(pose, "joint", name, "rotation");
                let s = pose_vec(pose, "joint", name, "scale");
                if t.is_some() || r.is_some() || s.is_some() {
                    let get = |key: &str, default: Vec<f64>| -> Vec<f64> {
                        match n.get(key) {
                            Some(v) => v
                                .as_array()
                                .unwrap()
                                .iter()
                                .map(|x| x.as_f64().unwrap())
                                .collect(),
                            None => default,
                        }
                    };
                    let lt = t.unwrap_or_else(|| get("translation", vec![0.0, 0.0, 0.0]));
                    let lr = r.unwrap_or_else(|| get("rotation", vec![0.0, 0.0, 0.0, 1.0]));
                    let ls = s.unwrap_or_else(|| get("scale", vec![1.0, 1.0, 1.0]));
                    local = trs_matrix(
                        lt.try_into().unwrap(),
                        lr.try_into().unwrap(),
                        ls.try_into().unwrap(),
                    );
                }
            }
            world[i] = Some(match self.parent.get(&i) {
                Some(p) => mat_mul(&world[*p].unwrap(), &local),
                None => match placement {
                    Some(pl) => mat_mul(pl, &local),
                    None => local,
                },
            });
        }
        world.into_iter().map(|w| w.unwrap()).collect()
    }

    pub fn joint_world_pos(&self, world: &[Mat4], name: &str) -> Vec3 {
        let idx = self.name_to_idx[name];
        [world[idx][0][3], world[idx][1][3], world[idx][2][3]]
    }

    /// Sampled skinned vertex positions (world space) over the mesh
    /// prims whose node name passes `prim_filter`, plus triangles
    /// over the sampled verts. Mirrors the numpy original, including
    /// its stride sampling and triangle remap.
    pub fn skinned_vertices(
        &self,
        world: &[Mat4],
        prim_filter: &dyn Fn(&str) -> bool,
        max_samples: usize,
    ) -> (Vec<Vec3>, Vec<[usize; 3]>) {
        let mut pts: Vec<Vec3> = Vec::new();
        let mut tris: Vec<[usize; 3]> = Vec::new();
        let mut base = 0usize;
        for (ni, n) in self.nodes.iter().enumerate() {
            let Some(mesh_idx) = n.get("mesh").and_then(|v| v.as_u64()) else {
                continue;
            };
            if !prim_filter(n.get("name").and_then(|v| v.as_str()).unwrap_or("")) {
                continue;
            }
            let mesh = &self.json["meshes"][mesh_idx as usize];
            let node_world = world[ni];
            for prim in mesh["primitives"].as_array().unwrap() {
                let attrs = &prim["attributes"];
                let pos = self.accessor(attrs["POSITION"].as_u64().unwrap() as usize);
                let nverts = pos.len() / 3;
                let world_pos: Vec<Vec3> =
                    if attrs.get("JOINTS_0").is_some() && attrs.get("WEIGHTS_0").is_some() {
                        let jts = self.accessor(attrs["JOINTS_0"].as_u64().unwrap() as usize);
                        let wts = self.accessor(attrs["WEIGHTS_0"].as_u64().unwrap() as usize);
                        let skin_mats: Vec<Mat4> = self
                            .joints
                            .iter()
                            .enumerate()
                            .map(|(j, joint_node)| mat_mul(&world[*joint_node], &self.ibm[j]))
                            .collect();
                        (0..nverts)
                            .map(|v| {
                                let p = [pos[v * 3], pos[v * 3 + 1], pos[v * 3 + 2]];
                                let mut acc = [0.0; 3];
                                for k in 0..4 {
                                    let m = &skin_mats[jts[v * 4 + k] as usize];
                                    let sk = mat_apply(m, p);
                                    for c in 0..3 {
                                        acc[c] += wts[v * 4 + k] * sk[c];
                                    }
                                }
                                acc
                            })
                            .collect()
                    } else {
                        (0..nverts)
                            .map(|v| {
                                mat_apply(&node_world, [pos[v * 3], pos[v * 3 + 1], pos[v * 3 + 2]])
                            })
                            .collect()
                    };
                if let Some(idx_acc) = prim.get("indices") {
                    let idx = self.accessor(idx_acc.as_u64().unwrap() as usize);
                    for t in idx.chunks(3) {
                        tris.push([
                            t[0] as usize + base,
                            t[1] as usize + base,
                            t[2] as usize + base,
                        ]);
                    }
                }
                base += world_pos.len();
                pts.extend(world_pos);
            }
        }
        if pts.len() > max_samples {
            let step = (pts.len() as f64 / max_samples as f64).ceil() as usize;
            let keep: Vec<usize> = (0..pts.len()).step_by(step).collect();
            let mut remap = vec![-1i64; pts.len()];
            for (new, old) in keep.iter().enumerate() {
                remap[*old] = new as i64;
            }
            tris.retain(|t| t.iter().all(|v| remap[*v] >= 0));
            tris = tris
                .iter()
                .map(|t| {
                    [
                        remap[t[0]] as usize,
                        remap[t[1]] as usize,
                        remap[t[2]] as usize,
                    ]
                })
                .collect();
            pts = keep.iter().map(|i| pts[*i]).collect();
        }
        (pts, tris)
    }
}
