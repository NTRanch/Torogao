//! run_gparts: the G-PARTS part-preservation gate. Ports the Python
//! harness exactly: GLB soup reading, canon1 normalisation,
//! area-weighted surface sampling on the numpy stream (see rng.rs),
//! exact BVH point-to-triangle distances with the vectorised Ericson
//! distance as the fast path and the exhaustive scalar implementation
//! as the self-test oracle, quantised vertex-set comparison on the
//! parts grid, census/ledger cross-checks, and the negative +
//! sentinel controls.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::manifest::sha256_file;
use crate::rng::Generator;
use crate::runners::run_capture;
use crate::value::{
    parse_json, py_format_e, py_json_dumps_compact, py_repr, py_str, tail_chars, PResult, Value,
};

const TOL_CHAMFER: f64 = 2e-4;
const N_SAMPLES: usize = 8192;

// ---------------------------------------------------------------------
// GLB reading
// ---------------------------------------------------------------------

type V3 = [f64; 3];

fn chunks(buf: &[u8]) -> PResult<(Value, Vec<u8>)> {
    if buf.len() < 12 || &buf[0..4] != b"glTF" {
        return Err("not a GLB 2.0 file".to_string());
    }
    let version = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if version != 2 {
        return Err("not a GLB 2.0 file".to_string());
    }
    let mut off = 12usize;
    let mut js: Option<Value> = None;
    let mut bin: Vec<u8> = Vec::new();
    while off < buf.len() {
        if off + 8 > buf.len() {
            break;
        }
        let n = u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]) as usize;
        let kind = u32::from_le_bytes([buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7]]);
        let body = &buf[off + 8..(off + 8 + n).min(buf.len())];
        if kind == 0x4E4F_534A {
            js = Some(parse_json(&String::from_utf8_lossy(body))?);
        } else if kind == 0x004E_4942 {
            bin = body.to_vec();
        }
        off += 8 + n;
    }
    Ok((js.ok_or("GLB has no JSON chunk")?, bin))
}

fn comp_size(ct: i64) -> PResult<(usize, usize)> {
    // (component byte size, marker) keyed like the Python _CT table;
    // the marker selects the decoder in read_comp.
    match ct {
        5120 => Ok((1, 0)),
        5121 => Ok((1, 1)),
        5122 => Ok((2, 2)),
        5123 => Ok((2, 3)),
        5125 => Ok((4, 4)),
        5126 => Ok((4, 5)),
        _ => Err(format!("unsupported componentType {ct}")),
    }
}

fn read_comp(bin: &[u8], off: usize, marker: usize) -> f64 {
    match marker {
        0 => bin[off] as i8 as f64,
        1 => bin[off] as f64,
        2 => i16::from_le_bytes([bin[off], bin[off + 1]]) as f64,
        3 => u16::from_le_bytes([bin[off], bin[off + 1]]) as f64,
        4 => u32::from_le_bytes([bin[off], bin[off + 1], bin[off + 2], bin[off + 3]]) as f64,
        _ => f32::from_le_bytes([bin[off], bin[off + 1], bin[off + 2], bin[off + 3]]) as f64,
    }
}

fn read_comp_int(bin: &[u8], off: usize, marker: usize) -> i64 {
    match marker {
        0 => bin[off] as i8 as i64,
        1 => bin[off] as i64,
        2 => i16::from_le_bytes([bin[off], bin[off + 1]]) as i64,
        3 => u16::from_le_bytes([bin[off], bin[off + 1]]) as i64,
        4 => u32::from_le_bytes([bin[off], bin[off + 1], bin[off + 2], bin[off + 3]]) as i64,
        _ => f32::from_le_bytes([bin[off], bin[off + 1], bin[off + 2], bin[off + 3]]) as i64,
    }
}

/// _accessor: rows of component values as f64 (float accessors stay
/// float; integer accessors become int-valued floats, with the
/// `normalized` division applied for non-float types).
fn accessor_values(doc: &Value, bin: &[u8], idx: usize) -> PResult<Vec<Vec<f64>>> {
    let accessors = doc.dict_get_str("accessors").ok_or("no accessors")?;
    let acc = match accessors {
        Value::List(l) => l.get(idx).ok_or("accessor index")?.clone(),
        _ => return Err("accessors not a list".to_string()),
    };
    let bvs = doc.dict_get_str("bufferViews").ok_or("no bufferViews")?;
    let bv_idx = acc
        .dict_get_str("bufferView")
        .and_then(|v| v.as_i64())
        .ok_or("accessor has no bufferView")?;
    let bv = match bvs {
        Value::List(l) => l.get(bv_idx as usize).ok_or("bufferView index")?.clone(),
        _ => return Err("bufferViews not a list".to_string()),
    };
    let ct = acc
        .dict_get_str("componentType")
        .and_then(|v| v.as_i64())
        .ok_or("componentType")?;
    let (size, marker) = comp_size(ct)?;
    let ty = acc.dict_get_str("type").and_then(|v| v.as_str()).unwrap_or("");
    let nc = match ty {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        other => return Err(format!("unsupported accessor type {other}")),
    };
    let count = acc
        .dict_get_str("count")
        .and_then(|v| v.as_i64())
        .ok_or("count")? as usize;
    let start = bv
        .dict_get_str("byteOffset")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as usize
        + acc
            .dict_get_str("byteOffset")
            .and_then(|v| v.as_i64())
            .unwrap_or(0) as usize;
    let packed = size * nc;
    let stride = match bv.dict_get_str("byteStride").and_then(|v| v.as_i64()) {
        Some(s) if s != 0 => s as usize,
        _ => packed,
    };
    let normalized = acc
        .dict_get_str("normalized")
        .map(|v| v.truthy())
        .unwrap_or(false);
    let norm_div = match marker {
        1 => 255.0,
        3 => 65535.0,
        0 => 127.0,
        2 => 32767.0,
        _ => 1.0,
    };
    let mut out = Vec::with_capacity(count);
    for r in 0..count {
        let mut row = Vec::with_capacity(nc);
        for c in 0..nc {
            let off = start + r * stride + c * size;
            let mut v = read_comp(bin, off, marker);
            if normalized && marker != 5 {
                v /= norm_div;
            }
            row.push(v);
        }
        out.push(row);
    }
    Ok(out)
}

fn accessor_indices(doc: &Value, bin: &[u8], idx: usize) -> PResult<Vec<i64>> {
    let accessors = doc.dict_get_str("accessors").ok_or("no accessors")?;
    let acc = match accessors {
        Value::List(l) => l.get(idx).ok_or("accessor index")?.clone(),
        _ => return Err("accessors not a list".to_string()),
    };
    let bvs = doc.dict_get_str("bufferViews").ok_or("no bufferViews")?;
    let bv_idx = acc
        .dict_get_str("bufferView")
        .and_then(|v| v.as_i64())
        .ok_or("accessor has no bufferView")?;
    let bv = match bvs {
        Value::List(l) => l.get(bv_idx as usize).ok_or("bufferView index")?.clone(),
        _ => return Err("bufferViews not a list".to_string()),
    };
    let ct = acc
        .dict_get_str("componentType")
        .and_then(|v| v.as_i64())
        .ok_or("componentType")?;
    let (size, marker) = comp_size(ct)?;
    let count = acc
        .dict_get_str("count")
        .and_then(|v| v.as_i64())
        .ok_or("count")? as usize;
    let start = bv
        .dict_get_str("byteOffset")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as usize
        + acc
            .dict_get_str("byteOffset")
            .and_then(|v| v.as_i64())
            .unwrap_or(0) as usize;
    let stride = match bv.dict_get_str("byteStride").and_then(|v| v.as_i64()) {
        Some(s) if s != 0 => s as usize,
        _ => size,
    };
    let mut out = Vec::with_capacity(count);
    for r in 0..count {
        out.push(read_comp_int(bin, start + r * stride, marker));
    }
    Ok(out)
}

type Mat4 = [[f64; 4]; 4];

/// One node's triangle soup: (node name, world-space vertices, faces).
type SoupEntry = (String, Vec<V3>, Vec<[i64; 3]>);

const IDENT: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0f64; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

/// read_glb's local(): matrix (column-major) or T·R·S composition.
fn local_matrix(node: &Value) -> Mat4 {
    if let Some(Value::List(items)) = node.dict_get_str("matrix") {
        let v: Vec<f64> = items.iter().filter_map(|x| x.as_f64()).collect();
        if v.len() == 16 {
            return [
                [v[0], v[4], v[8], v[12]],
                [v[1], v[5], v[9], v[13]],
                [v[2], v[6], v[10], v[14]],
                [v[3], v[7], v[11], v[15]],
            ];
        }
    }
    let mut m = IDENT;
    if let Some(Value::List(items)) = node.dict_get_str("scale") {
        let v: Vec<f64> = items.iter().filter_map(|x| x.as_f64()).collect();
        if v.len() == 3 {
            let d: Mat4 = [
                [v[0], 0.0, 0.0, 0.0],
                [0.0, v[1], 0.0, 0.0],
                [0.0, 0.0, v[2], 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ];
            m = mat_mul(&m, &d);
        }
    }
    if let Some(Value::List(items)) = node.dict_get_str("rotation") {
        let v: Vec<f64> = items.iter().filter_map(|x| x.as_f64()).collect();
        if v.len() == 4 {
            let (x, y, z, w) = (v[0], v[1], v[2], v[3]);
            let rm: Mat4 = [
                [
                    1.0 - 2.0 * (y * y + z * z),
                    2.0 * (x * y - z * w),
                    2.0 * (x * z + y * w),
                    0.0,
                ],
                [
                    2.0 * (x * y + z * w),
                    1.0 - 2.0 * (x * x + z * z),
                    2.0 * (y * z - x * w),
                    0.0,
                ],
                [
                    2.0 * (x * z - y * w),
                    2.0 * (y * z + x * w),
                    1.0 - 2.0 * (x * x + y * y),
                    0.0,
                ],
                [0.0, 0.0, 0.0, 1.0],
            ];
            m = mat_mul(&rm, &m);
        }
    }
    if let Some(Value::List(items)) = node.dict_get_str("translation") {
        let v: Vec<f64> = items.iter().filter_map(|x| x.as_f64()).collect();
        if v.len() == 3 {
            let mut tm = IDENT;
            tm[0][3] = v[0];
            tm[1][3] = v[1];
            tm[2][3] = v[2];
            m = mat_mul(&tm, &m);
        }
    }
    m
}

/// [(node_name, V, F)] with world transforms applied, one entry per
/// triangle-mode primitive.
pub fn read_glb(path: &Path) -> PResult<Vec<SoupEntry>> {
    let buf = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let (doc, bin) = chunks(&buf)?;
    let nodes = match doc.dict_get_str("nodes") {
        Some(Value::List(l)) => l.clone(),
        _ => Vec::new(),
    };
    let meshes = match doc.dict_get_str("meshes") {
        Some(Value::List(l)) => l.clone(),
        _ => Vec::new(),
    };
    let mut out: Vec<SoupEntry> = Vec::new();
    fn walk(
        idx: usize,
        parent: &Mat4,
        nodes: &[Value],
        meshes: &[Value],
        doc: &Value,
        bin: &[u8],
        out: &mut Vec<SoupEntry>,
    ) -> PResult<()> {
        let node = &nodes[idx];
        let world = mat_mul(parent, &local_matrix(node));
        if let Some(mesh_idx) = node.dict_get_str("mesh").and_then(|v| v.as_i64()) {
            if let Some(mesh) = meshes.get(mesh_idx as usize) {
                if let Some(Value::List(prims)) = mesh.dict_get_str("primitives") {
                    for prim in prims {
                        let mode = prim
                            .dict_get_str("mode")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(4);
                        if mode != 4 {
                            continue;
                        }
                        let pos_idx = prim
                            .dict_get_str("attributes")
                            .and_then(|a| a.dict_get_str("POSITION"))
                            .and_then(|v| v.as_i64())
                            .ok_or("primitive has no POSITION")?;
                        let pos = accessor_values(doc, bin, pos_idx as usize)?;
                        let mut verts: Vec<V3> = Vec::with_capacity(pos.len());
                        for row in &pos {
                            let p = [row[0], row[1], row[2]];
                            verts.push([
                                world[0][0] * p[0] + world[0][1] * p[1] + world[0][2] * p[2]
                                    + world[0][3],
                                world[1][0] * p[0] + world[1][1] * p[1] + world[1][2] * p[2]
                                    + world[1][3],
                                world[2][0] * p[0] + world[2][1] * p[1] + world[2][2] * p[2]
                                    + world[2][3],
                            ]);
                        }
                        let faces: Vec<[i64; 3]> = if let Some(ii) =
                            prim.dict_get_str("indices").and_then(|v| v.as_i64())
                        {
                            let flat = accessor_indices(doc, bin, ii as usize)?;
                            flat.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect()
                        } else {
                            (0..verts.len() as i64)
                                .collect::<Vec<_>>()
                                .chunks_exact(3)
                                .map(|c| [c[0], c[1], c[2]])
                                .collect()
                        };
                        let name = node
                            .dict_get_str("name")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| format!("node{idx}"));
                        out.push((name, verts, faces));
                    }
                }
            }
        }
        if let Some(Value::List(children)) = node.dict_get_str("children") {
            for c in children {
                if let Some(ci) = c.as_i64() {
                    walk(ci as usize, &world, nodes, meshes, doc, bin, out)?;
                }
            }
        }
        Ok(())
    }
    let mut roots: Vec<usize> = Vec::new();
    match doc.dict_get_str("scenes") {
        Some(Value::List(scenes)) if !scenes.is_empty() => {
            let si = doc.dict_get_str("scene").and_then(|v| v.as_i64()).unwrap_or(0) as usize;
            if let Some(scene) = scenes.get(si) {
                if let Some(Value::List(ns)) = scene.dict_get_str("nodes") {
                    for n in ns {
                        if let Some(i) = n.as_i64() {
                            roots.push(i as usize);
                        }
                    }
                }
            }
        }
        _ => roots = (0..nodes.len()).collect(),
    }
    for r in roots {
        walk(r, &IDENT, &nodes, &meshes, &doc, &bin, &mut out)?;
    }
    Ok(out)
}

pub fn merged(nodes: &[SoupEntry]) -> (Vec<V3>, Vec<[usize; 3]>) {
    let mut vs: Vec<V3> = Vec::new();
    let mut fs: Vec<[usize; 3]> = Vec::new();
    let mut off = 0usize;
    for (_name, v, f) in nodes {
        vs.extend(v.iter().copied());
        for t in f {
            fs.push([
                (t[0] as usize) + off,
                (t[1] as usize) + off,
                (t[2] as usize) + off,
            ]);
        }
        off += v.len();
    }
    (vs, fs)
}

// ---------------------------------------------------------------------
// Surface equivalence
// ---------------------------------------------------------------------

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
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
fn add_scaled(a: V3, b: V3, s: f64) -> V3 {
    [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
}

pub fn canon1(v: &[V3]) -> Vec<V3> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in v {
        for i in 0..3 {
            if p[i] < lo[i] {
                lo[i] = p[i];
            }
            if p[i] > hi[i] {
                hi[i] = p[i];
            }
        }
    }
    let center = [
        (lo[0] + hi[0]) / 2.0,
        (lo[1] + hi[1]) / 2.0,
        (lo[2] + hi[2]) / 2.0,
    ];
    let mut scale = 0.0f64;
    for i in 0..3 {
        scale = scale.max(hi[i] - lo[i]);
    }
    if scale == 0.0 {
        scale = 1.0;
    }
    v.iter()
        .map(|p| {
            [
                (p[0] - center[0]) / scale,
                (p[1] - center[1]) / scale,
                (p[2] - center[2]) / scale,
            ]
        })
        .collect()
}

pub fn sample_surface(v: &[V3], f: &[[usize; 3]], n: usize, seed: u64) -> Vec<V3> {
    let mut rng = Generator::new(seed);
    let mut areas: Vec<f64> = Vec::with_capacity(f.len());
    let mut total = 0.0f64;
    for t in f {
        let (a, b, c) = (v[t[0]], v[t[1]], v[t[2]]);
        let ar = 0.5 * norm(cross(sub(b, a), sub(c, a)));
        areas.push(ar);
        total += ar;
    }
    if total <= 0.0 {
        return vec![v[0]];
    }
    let p: Vec<f64> = areas.iter().map(|a| a / total).collect();
    let pick = rng.choice_p(&p, n);
    let r1 = rng.random(n);
    let r2 = rng.random(n);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = f[pick[i]];
        let (a, b, c) = (v[t[0]], v[t[1]], v[t[2]]);
        let sr1 = r1[i].sqrt();
        let wa = 1.0 - sr1;
        let wb = sr1 * (1.0 - r2[i]);
        let wc = sr1 * r2[i];
        out.push([
            wa * a[0] + wb * b[0] + wc * c[0],
            wa * a[1] + wb * b[1] + wc * c[1],
            wa * a[2] + wb * b[2] + wc * c[2],
        ]);
    }
    out
}

fn safe_div(num: f64, den: f64) -> f64 {
    if den != 0.0 {
        num / den
    } else {
        0.0
    }
}

fn seg_dist(p: V3, a: V3, b: V3) -> f64 {
    let e = sub(b, a);
    let ee = dot(e, e);
    let t = if ee == 0.0 {
        0.0
    } else {
        (dot(sub(p, a), e) / ee).clamp(0.0, 1.0)
    };
    norm(sub(p, add_scaled(a, e, t)))
}

/// The vectorised Ericson distance (_tri_dist_vec) for one pair.
fn tri_dist_vec(p: V3, a: V3, b: V3, c: V3) -> f64 {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    let vc = d1 * d4 - d3 * d2;
    let vb = d5 * d2 - d1 * d6;
    let va = d3 * d6 - d5 * d4;
    let t_ab = safe_div(d1, d1 - d3);
    let t_ac = safe_div(d2, d2 - d6);
    let t_bc = safe_div(d4 - d3, (d4 - d3) + (d5 - d6));
    let q_ab = add_scaled(a, ab, t_ab);
    let q_ac = add_scaled(a, ac, t_ac);
    let q_bc = add_scaled(b, sub(c, b), t_bc);
    let n = cross(ab, ac);
    let nn2 = dot(n, n);
    if nn2 == 0.0 {
        return seg_dist(p, a, b).min(seg_dist(p, b, c)).min(seg_dist(p, c, a));
    }
    let proj = sub(ap, [n[0] * safe_div(dot(ap, n), nn2), n[1] * safe_div(dot(ap, n), nn2), n[2] * safe_div(dot(ap, n), nn2)]);
    let q_face = [a[0] + proj[0], a[1] + proj[1], a[2] + proj[2]];
    let mut q = q_face;
    // Python applies the conditions in reverse order, so the earliest
    // condition in the list wins; mirror that priority directly.
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        q = q_bc;
    }
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        q = q_ac;
    }
    if d6 >= 0.0 && d5 <= d6 {
        q = c;
    }
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        q = q_ab;
    }
    if d3 >= 0.0 && d4 <= d3 {
        q = b;
    }
    if d1 <= 0.0 && d2 <= 0.0 {
        q = a;
    }
    norm(sub(p, q))
}

/// The scalar exhaustive oracle's per-triangle distance.
fn tri_dist_scalar(p: V3, t: [V3; 3]) -> f64 {
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return norm(ap);
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return norm(bp);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let q = add_scaled(a, ab, d1 / (d1 - d3));
        return norm(sub(p, q));
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return norm(cp);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let q = add_scaled(a, ac, d2 / (d2 - d6));
        return norm(sub(p, q));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let q = add_scaled(b, sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6)));
        return norm(sub(p, q));
    }
    let n = cross(ab, ac);
    let nn = norm(n);
    if nn == 0.0 {
        return seg_dist(p, a, b).min(seg_dist(p, b, c)).min(seg_dist(p, c, a));
    }
    (dot(ap, n) / nn).abs()
}

// ---- BVH over triangles (median split, leaf 24) ----

struct TriBvh {
    tri: Vec<[V3; 3]>,
    nmin: Vec<V3>,
    nmax: Vec<V3>,
    left: Vec<i64>,
    right: Vec<i64>,
    start: Vec<usize>,
    count: Vec<usize>,
    perm: Vec<usize>,
}

impl TriBvh {
    fn new(v: &[V3], f: &[[usize; 3]]) -> TriBvh {
        let tri: Vec<[V3; 3]> = f.iter().map(|t| [v[t[0]], v[t[1]], v[t[2]]]).collect();
        let mut bmin: Vec<V3> = Vec::with_capacity(tri.len());
        let mut bmax: Vec<V3> = Vec::with_capacity(tri.len());
        let mut cent: Vec<V3> = Vec::with_capacity(tri.len());
        for t in &tri {
            let mut mn = [f64::INFINITY; 3];
            let mut mx = [f64::NEG_INFINITY; 3];
            for p in t {
                for i in 0..3 {
                    mn[i] = mn[i].min(p[i]);
                    mx[i] = mx[i].max(p[i]);
                }
            }
            bmin.push(mn);
            bmax.push(mx);
            cent.push([
                (t[0][0] + t[1][0] + t[2][0]) / 3.0,
                (t[0][1] + t[1][1] + t[2][1]) / 3.0,
                (t[0][2] + t[1][2] + t[2][2]) / 3.0,
            ]);
        }
        let mut bvh = TriBvh {
            tri,
            nmin: Vec::new(),
            nmax: Vec::new(),
            left: Vec::new(),
            right: Vec::new(),
            start: Vec::new(),
            count: Vec::new(),
            perm: Vec::new(),
        };
        let idx: Vec<usize> = (0..f.len()).collect();
        if !idx.is_empty() {
            bvh.build(idx, &bmin, &bmax, &cent);
        }
        bvh
    }

    fn build(&mut self, mut idx: Vec<usize>, bmin: &[V3], bmax: &[V3], cent: &[V3]) -> usize {
        let nid = self.nmin.len();
        let mut mn = [f64::INFINITY; 3];
        let mut mx = [f64::NEG_INFINITY; 3];
        for &i in &idx {
            for k in 0..3 {
                mn[k] = mn[k].min(bmin[i][k]);
                mx[k] = mx[k].max(bmax[i][k]);
            }
        }
        self.nmin.push(mn);
        self.nmax.push(mx);
        self.left.push(-1);
        self.right.push(-1);
        self.start.push(0);
        self.count.push(idx.len());
        if idx.len() <= 24 {
            self.start[nid] = self.perm.len();
            self.perm.extend(idx.iter().copied());
        } else {
            let mut cmin = [f64::INFINITY; 3];
            let mut cmax = [f64::NEG_INFINITY; 3];
            for &i in &idx {
                for k in 0..3 {
                    cmin[k] = cmin[k].min(cent[i][k]);
                    cmax[k] = cmax[k].max(cent[i][k]);
                }
            }
            let mut ax = 0usize;
            let mut best_spread = f64::NEG_INFINITY;
            for k in 0..3 {
                let spread = cmax[k] - cmin[k];
                if spread > best_spread {
                    best_spread = spread;
                    ax = k;
                }
            }
            idx.sort_by(|&a, &b| {
                cent[a][ax].partial_cmp(&cent[b][ax]).unwrap_or(std::cmp::Ordering::Equal)
            });
            let mid = idx.len() / 2;
            let right_idx = idx.split_off(mid);
            let l = self.build(idx, bmin, bmax, cent);
            let r = self.build(right_idx, bmin, bmax, cent);
            self.left[nid] = l as i64;
            self.right[nid] = r as i64;
        }
        nid
    }
}

// ---- BVH over vertices for exact nearest / k-nearest queries ----

struct PointBvh {
    pts: Vec<V3>,
    nmin: Vec<V3>,
    nmax: Vec<V3>,
    left: Vec<i64>,
    right: Vec<i64>,
    start: Vec<usize>,
    count: Vec<usize>,
    perm: Vec<usize>,
}

impl PointBvh {
    fn new(pts: &[V3]) -> PointBvh {
        let mut bvh = PointBvh {
            pts: pts.to_vec(),
            nmin: Vec::new(),
            nmax: Vec::new(),
            left: Vec::new(),
            right: Vec::new(),
            start: Vec::new(),
            count: Vec::new(),
            perm: Vec::new(),
        };
        let idx: Vec<usize> = (0..pts.len()).collect();
        if !idx.is_empty() {
            bvh.build(idx);
        }
        bvh
    }

    fn build(&mut self, mut idx: Vec<usize>) -> usize {
        let nid = self.nmin.len();
        let mut mn = [f64::INFINITY; 3];
        let mut mx = [f64::NEG_INFINITY; 3];
        for &i in &idx {
            for k in 0..3 {
                mn[k] = mn[k].min(self.pts[i][k]);
                mx[k] = mx[k].max(self.pts[i][k]);
            }
        }
        self.nmin.push(mn);
        self.nmax.push(mx);
        self.left.push(-1);
        self.right.push(-1);
        self.start.push(0);
        self.count.push(idx.len());
        if idx.len() <= 24 {
            self.start[nid] = self.perm.len();
            self.perm.extend(idx.iter().copied());
        } else {
            let mut ax = 0usize;
            let mut best_spread = f64::NEG_INFINITY;
            for k in 0..3 {
                let spread = mx[k] - mn[k];
                if spread > best_spread {
                    best_spread = spread;
                    ax = k;
                }
            }
            idx.sort_by(|&a, &b| {
                self.pts[a][ax]
                    .partial_cmp(&self.pts[b][ax])
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let mid = idx.len() / 2;
            let right_idx = idx.split_off(mid);
            let l = self.build(idx);
            let r = self.build(right_idx);
            self.left[nid] = l as i64;
            self.right[nid] = r as i64;
        }
        nid
    }

    fn aabb_d2(&self, nid: usize, p: V3) -> f64 {
        let mut d2 = 0.0;
        for k in 0..3 {
            let d = (self.nmin[nid][k] - p[k]).max(p[k] - self.nmax[nid][k]).max(0.0);
            d2 += d * d;
        }
        d2
    }

    fn nearest_d2(&self, p: V3) -> f64 {
        let mut best = f64::INFINITY;
        let mut stack = vec![0usize];
        while let Some(nid) = stack.pop() {
            if self.aabb_d2(nid, p) > best {
                continue;
            }
            if self.left[nid] < 0 {
                for s in 0..self.count[nid] {
                    let vi = self.perm[self.start[nid] + s];
                    let d2 = dot(sub(p, self.pts[vi]), sub(p, self.pts[vi]));
                    if d2 < best {
                        best = d2;
                    }
                }
            } else {
                stack.push(self.left[nid] as usize);
                stack.push(self.right[nid] as usize);
            }
        }
        best
    }

    /// Exact k nearest vertices: (distance, index) sorted ascending.
    fn knn(&self, p: V3, k: usize) -> Vec<(f64, usize)> {
        let mut heap: std::collections::BinaryHeap<(u64, usize)> = std::collections::BinaryHeap::new();
        let mut bound = f64::INFINITY;
        let mut stack = vec![0usize];
        while let Some(nid) = stack.pop() {
            if self.aabb_d2(nid, p) > bound {
                continue;
            }
            if self.left[nid] < 0 {
                for s in 0..self.count[nid] {
                    let vi = self.perm[self.start[nid] + s];
                    let d = norm(sub(p, self.pts[vi]));
                    if heap.len() < k {
                        heap.push((d.to_bits(), vi));
                    } else if let Some(&(top, _)) = heap.peek() {
                        if d < f64::from_bits(top) {
                            heap.pop();
                            heap.push((d.to_bits(), vi));
                        }
                    }
                    if heap.len() == k {
                        if let Some(&(top, _)) = heap.peek() {
                            bound = f64::from_bits(top) * f64::from_bits(top);
                        }
                    }
                }
            } else {
                stack.push(self.left[nid] as usize);
                stack.push(self.right[nid] as usize);
            }
        }
        let mut out: Vec<(f64, usize)> = heap
            .into_iter()
            .map(|(bits, vi)| (f64::from_bits(bits), vi))
            .collect();
        out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        out
    }
}

pub fn point_triangle_distances(pts: &[V3], v: &[V3], f: &[[usize; 3]]) -> Vec<f64> {
    let bvh = TriBvh::new(v, f);
    let vbvh = PointBvh::new(v);
    let mut out = Vec::with_capacity(pts.len());
    for &p in pts {
        let mut best2 = vbvh.nearest_d2(p);
        if bvh.tri.is_empty() {
            out.push(best2.sqrt());
            continue;
        }
        let mut stack = vec![0usize];
        while let Some(nid) = stack.pop() {
            let mut d2 = 0.0;
            for k in 0..3 {
                let d = (bvh.nmin[nid][k] - p[k]).max(p[k] - bvh.nmax[nid][k]).max(0.0);
                d2 += d * d;
            }
            if d2 <= best2 * (1.0 + 1e-9) + 1e-15 {
                if bvh.left[nid] < 0 {
                    for s in 0..bvh.count[nid] {
                        let ti = bvh.perm[bvh.start[nid] + s];
                        let t = bvh.tri[ti];
                        let d = tri_dist_vec(p, t[0], t[1], t[2]);
                        if d * d < best2 {
                            best2 = d * d;
                        }
                    }
                } else {
                    stack.push(bvh.left[nid] as usize);
                    stack.push(bvh.right[nid] as usize);
                }
            }
        }
        out.push(best2.sqrt());
    }
    out
}

pub fn point_triangle_distances_scalar(pts: &[V3], v: &[V3], f: &[[usize; 3]]) -> Vec<f64> {
    let vbvh = PointBvh::new(v);
    let mut incident: Vec<Vec<usize>> = vec![Vec::new(); v.len()];
    for (ti, t) in f.iter().enumerate() {
        for &vi in t {
            incident[vi].push(ti);
        }
    }
    let tris: Vec<[V3; 3]> = f.iter().map(|t| [v[t[0]], v[t[1]], v[t[2]]]).collect();
    let mut max_edge = 0.0f64;
    if !f.is_empty() {
        for t in &tris {
            for (a, b) in [(t[1], t[0]), (t[2], t[1]), (t[0], t[2])] {
                max_edge = max_edge.max(norm(sub(a, b)));
            }
        }
    }
    let mut out = Vec::with_capacity(pts.len());
    for &p in pts {
        let mut k = 8usize;
        let best = loop {
            let kk = k.min(v.len());
            let near = vbvh.knn(p, kk);
            let mut cand: HashSet<usize> = HashSet::new();
            for &(_, vi) in &near {
                for &ti in &incident[vi] {
                    cand.insert(ti);
                }
            }
            let mut best = f64::INFINITY;
            for &ti in &cand {
                let d = tri_dist_scalar(p, tris[ti]);
                if d < best {
                    best = d;
                }
            }
            let kth = near.last().map(|&(d, _)| d).unwrap_or(f64::INFINITY);
            if kth > best + max_edge || k >= v.len() {
                break best;
            }
            k *= 4;
        };
        out.push(best);
    }
    out
}

pub fn chamfer(va: &[V3], fa: &[[usize; 3]], vb: &[V3], fb: &[[usize; 3]]) -> PResult<f64> {
    let a = canon1(va);
    let b = canon1(vb);
    if std::env::var("GF_PARTS_SELFTEST")
        .map(|s| !s.is_empty())
        .unwrap_or(false)
    {
        let mut rng = Generator::new(7);
        let n = 256.min(a.len());
        let idx = rng.integers(0, a.len() as i64, n);
        let probe_pts: Vec<V3> = idx.iter().map(|&i| a[i as usize]).collect();
        let fast = point_triangle_distances(&probe_pts, &b, fb);
        let slow = point_triangle_distances_scalar(&probe_pts, &b, fb);
        let mut dev = 0.0f64;
        for (x, y) in fast.iter().zip(slow.iter()) {
            dev = dev.max((x - y).abs());
        }
        if dev > 1e-9 {
            return Err(format!(
                "BVH self-test: max deviation {} from the exhaustive oracle",
                py_format_e(dev, 3)
            ));
        }
    }
    let qa = sample_surface(&a, fa, N_SAMPLES, 0);
    let qb = sample_surface(&b, fb, N_SAMPLES, 1);
    let d_ab = point_triangle_distances(&qa, &b, fb);
    let d_ba = point_triangle_distances(&qb, &a, fa);
    let mean = |xs: &[f64]| xs.iter().sum::<f64>() / xs.len() as f64;
    Ok((mean(&d_ab) + mean(&d_ba)) / 2.0)
}

pub fn vertex_set_diff(parts_path: &Path, fused_v: &[V3]) -> PResult<(usize, usize)> {
    let buf = std::fs::read(parts_path).map_err(|e| e.to_string())?;
    let (doc, _bin) = chunks(&buf)?;
    let nodes = doc.dict_get_str("nodes").ok_or("no nodes")?.clone();
    let scenes = doc.dict_get_str("scenes").ok_or("no scenes")?.clone();
    let root_idx = match &scenes {
        Value::List(s) => match s.first() {
            Some(scene) => match scene.dict_get_str("nodes") {
                Some(Value::List(ns)) => ns
                    .first()
                    .and_then(|v| v.as_i64())
                    .ok_or("scene has no root node")?,
                _ => return Err("scene nodes".to_string()),
            },
            None => return Err("no scenes".to_string()),
        },
        _ => return Err("scenes not a list".to_string()),
    };
    let root = match &nodes {
        Value::List(ns) => ns.get(root_idx as usize).ok_or("root node")?.clone(),
        _ => return Err("nodes not a list".to_string()),
    };
    let get3 = |key: &str| -> PResult<V3> {
        match root.dict_get_str(key) {
            Some(Value::List(items)) if items.len() == 3 => {
                let v: Vec<f64> = items.iter().filter_map(|x| x.as_f64()).collect();
                if v.len() == 3 {
                    return Ok([v[0], v[1], v[2]]);
                }
                Err(format!("root {key} malformed"))
            }
            _ => Err(format!("root node has no {key}")),
        }
    };
    let lo = get3("translation")?;
    let span = get3("scale")?;
    let (parts_v, _f) = merged(&read_glb(parts_path)?);
    let grid = |vs: &[V3]| -> HashSet<[i64; 3]> {
        let mut set = HashSet::new();
        for p in vs {
            let mut q = [0i64; 3];
            for i in 0..3 {
                let x = ((p[i] - lo[i]) / span[i] * 65535.0)
                    .round_ties_even()
                    .clamp(0.0, 65535.0);
                q[i] = x as i64;
            }
            set.insert(q);
        }
        set
    };
    let sp = grid(&parts_v);
    let sf = grid(fused_v);
    Ok((sp.difference(&sf).count(), sf.difference(&sp).count()))
}

// ---------------------------------------------------------------------
// Probe plumbing + expectation comparison
// ---------------------------------------------------------------------

fn run_probe(probe: &str, args: &[String]) -> PResult<Value> {
    let mut argv = vec![probe.to_string()];
    argv.extend(args.iter().cloned());
    let (_rc, stdout, stderr) = run_capture(&argv, 1200)?;
    match parse_json(&stdout) {
        Ok(v) => Ok(v),
        Err(_) => {
            let tail_src = if !stderr.is_empty() { &stderr } else { &stdout };
            Ok(Value::Dict(vec![
                (Value::Str("class".to_string()), Value::Str("PROBE-ERROR".to_string())),
                (
                    Value::Str("error".to_string()),
                    Value::Str(tail_chars(tail_src, 400)),
                ),
            ]))
        }
    }
}

fn tally(census: &Value) -> [i64; 4] {
    let mut t = [0i64; 4];
    if let Some(Value::List(parts)) = census.dict_get_str("parts") {
        for p in parts {
            let s = p
                .dict_get_str("status")
                .and_then(|st| st.dict_get_str("status"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            match s {
                "preserved" => t[0] += 1,
                "consumed-by-boolean" => t[1] += 1,
                "merged-into" => t[2] += 1,
                "single-mesh" => t[3] += 1,
                _ => {}
            }
        }
    }
    t
}

fn compare_expectation(census: &Value, want: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let got_shape = census.dict_get_str("shape").cloned().unwrap_or(Value::None);
    let want_shape = want.dict_get_str("shape").cloned().unwrap_or(Value::None);
    if !crate::value::py_eq(&got_shape, &want_shape) {
        problems.push(format!(
            "shape {} != expected {}",
            py_str(&got_shape),
            py_str(&want_shape)
        ));
    }
    let got = tally(census);
    for (i, k) in ["preserved", "consumed", "merged", "single_mesh"]
        .iter()
        .enumerate()
    {
        let w = want.dict_get_str(k).and_then(|v| v.as_i64()).unwrap_or(0);
        if got[i] != w {
            problems.push(format!("{k} tally {} != expected {w}", got[i]));
        }
    }
    let n_parts = match census.dict_get_str("parts") {
        Some(Value::List(l)) => l.len() as i64,
        _ => 0,
    };
    let want_parts = want.dict_get_str("parts").and_then(|v| v.as_i64()).unwrap_or(0);
    if n_parts != want_parts {
        problems.push(format!("part count {n_parts} != expected {want_parts}"));
    }
    problems
}

fn fixture_path(fixtures: &Path, slug: &str) -> PathBuf {
    let gf = fixtures.join(format!("{slug}.gf"));
    if gf.exists() {
        gf
    } else {
        fixtures.join(format!("{slug}.py"))
    }
}

fn sum_ints(v: &Value) -> i64 {
    match v {
        Value::List(items) => items.iter().filter_map(|x| x.as_i64()).sum(),
        _ => 0,
    }
}

pub fn gparts_main(
    examples: &Path,
    fixtures: &Path,
    probe: &str,
    exp_path: &Path,
    args: &[String],
) -> i32 {
    match gparts_run(examples, fixtures, probe, exp_path, args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("run_gparts: {e}");
            1
        }
    }
}

fn gparts_run(
    examples: &Path,
    fixtures: &Path,
    probe: &str,
    exp_path: &Path,
    args: &[String],
) -> PResult<i32> {
    let exp_src = std::fs::read_to_string(exp_path).map_err(|e| e.to_string())?;
    let expectations = parse_json(&exp_src)?;
    let flags = crate::runners::flag_value(args, "--bridge-flags")
        .map(|s| crate::runners::split_flags(&s))
        .unwrap_or_default();
    let programmes = expectations
        .dict_get_str("programmes")
        .cloned()
        .unwrap_or(Value::Dict(Vec::new()));
    let mut slugs: Vec<(String, Value)> = Vec::new();
    if let Value::Dict(d) = &programmes {
        for (k, v) in d {
            if let Value::Str(s) = k {
                slugs.push((s.clone(), v.clone()));
            }
        }
    }
    slugs.sort_by(|a, b| a.0.cmp(&b.0));

    let mut problems: Vec<(String, String)> = Vec::new();
    let mut rows: Vec<(String, String, usize, i64, usize, i64, f64)> = Vec::new();
    let mut artefacts: HashMap<String, (PathBuf, Value)> = HashMap::new();

    for (slug, want) in &slugs {
        let source = want
            .dict_get_str("source")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let pred = if source == "example" {
            examples.join(slug).join("pred.py")
        } else {
            fixture_path(fixtures, slug)
        };
        if !pred.exists() {
            problems.push((
                slug.clone(),
                format!("programme file missing: {}", pred.display()),
            ));
            continue;
        }
        let pred_s = pred.to_string_lossy().to_string();
        let census = run_probe(probe, &["census".to_string(), pred_s.clone()])?;
        if census.dict_get_str("parts").is_none() {
            let cause = census
                .dict_get_str("cause")
                .cloned()
                .unwrap_or(Value::None);
            problems.push((slug.clone(), format!("census refused: {}", py_str(&cause))));
            continue;
        }
        for p in compare_expectation(&census, want) {
            problems.push((slug.clone(), format!("census: {p}")));
        }
        let walk = expectations
            .dict_get_str("walk_parts")
            .and_then(|w| w.dict_get_str(slug))
            .cloned();
        if let Some(w) = &walk {
            if !matches!(w, Value::None) {
                let n_parts = match census.dict_get_str("parts") {
                    Some(Value::List(l)) => l.len() as i64,
                    _ => 0,
                };
                if w.as_i64() != Some(n_parts) {
                    let adjudicated = expectations
                        .dict_get_str("adjudicated")
                        .map(|a| a.dict_get_str(slug).is_some())
                        .unwrap_or(false);
                    if !adjudicated {
                        problems.push((
                            slug.clone(),
                            format!(
                                "census {n_parts} != walk count {} with no adjudication recorded",
                                py_str(w)
                            ),
                        ));
                    }
                }
            }
        }
        // Namespace: strict first, permissive fallback (reported via
        // the row's namespace column, as in the Python harness).
        let mut namespace = "strict";
        let v = run_probe(
            probe,
            &[
                "validate".to_string(),
                pred_s.clone(),
                "--namespace".to_string(),
                "strict".to_string(),
            ],
        )?;
        if v.dict_get_str("verdict").and_then(|x| x.as_str()) != Some("VALID") {
            namespace = "permissive";
            let v = run_probe(
                probe,
                &[
                    "validate".to_string(),
                    pred_s.clone(),
                    "--namespace".to_string(),
                    "permissive".to_string(),
                ],
            )?;
            if v.dict_get_str("verdict").and_then(|x| x.as_str()) != Some("VALID") {
                let rendered = v
                    .dict_get_str("rendered")
                    .cloned()
                    .unwrap_or(Value::None);
                problems.push((
                    slug.clone(),
                    format!("invalid under both namespaces: {}", py_str(&rendered)),
                ));
                continue;
            }
        }
        // Two parts runs.
        let mut run_docs: Vec<Value> = Vec::new();
        let mut run_failed = false;
        for _ in 0..2 {
            let mut argv = vec![
                "run".to_string(),
                pred_s.clone(),
                "--seed-key".to_string(),
                slug.clone(),
                "--namespace".to_string(),
                namespace.to_string(),
                "--export".to_string(),
                "parts".to_string(),
            ];
            argv.extend(flags.iter().cloned());
            let doc = run_probe(probe, &argv)?;
            if doc.dict_get_str("class").and_then(|x| x.as_str()) != Some("OK") {
                let cls = doc.dict_get_str("class").cloned().unwrap_or(Value::None);
                let err = doc
                    .dict_get_str("record")
                    .and_then(|r| r.dict_get_str("error"))
                    .cloned()
                    .unwrap_or(Value::Str(String::new()));
                problems.push((
                    slug.clone(),
                    format!(
                        "parts run failed: {} ({})",
                        py_str(&cls),
                        py_str(&err)
                    ),
                ));
                run_failed = true;
                break;
            }
            run_docs.push(doc);
        }
        if run_failed {
            continue;
        }
        let hash_of = |doc: &Value| -> PResult<Value> {
            let mut entries = Vec::new();
            for k in ["glb", "parts_glb", "ledger"] {
                let p = doc
                    .dict_get_str(k)
                    .and_then(|v| v.as_str())
                    .ok_or("run doc missing artefact path")?;
                entries.push((
                    Value::Str(k.to_string()),
                    Value::Str(sha256_file(Path::new(p))?),
                ));
            }
            Ok(Value::Dict(entries))
        };
        let h0 = hash_of(&run_docs[0])?;
        let h1 = hash_of(&run_docs[1])?;
        if h0 != h1 {
            problems.push((
                slug.clone(),
                format!(
                    "twin-run differs: {} vs {}",
                    py_repr(&h0),
                    py_repr(&h1)
                ),
            ));
        }
        let doc = run_docs[0].clone();
        let job = PathBuf::from(
            doc.dict_get_str("job_dir")
                .and_then(|v| v.as_str())
                .ok_or("run doc missing job_dir")?,
        );
        artefacts.insert(slug.clone(), (job.clone(), doc.clone()));
        // Ledger accuracy.
        let chk = run_probe(
            probe,
            &[
                "ledger-check".to_string(),
                "--prog".to_string(),
                pred_s.clone(),
                "--ledger".to_string(),
                py_str(doc.dict_get_str("ledger").unwrap_or(&Value::None)),
                "--parts-json".to_string(),
                job.join("parts.json").to_string_lossy().to_string(),
                "--parts-glb".to_string(),
                py_str(doc.dict_get_str("parts_glb").unwrap_or(&Value::None)),
                "--fused-glb".to_string(),
                py_str(doc.dict_get_str("glb").unwrap_or(&Value::None)),
            ],
        )?;
        if !chk.dict_get_str("ok").map(|v| v.truthy()).unwrap_or(false) {
            let err = chk.dict_get_str("error").cloned().unwrap_or(Value::None);
            problems.push((
                slug.clone(),
                format!("ledger-check failed: {}", py_str(&err)),
            ));
        }
        // Section 10.5 cross-check.
        let report_src =
            std::fs::read_to_string(job.join("parts.json")).map_err(|e| e.to_string())?;
        let report = parse_json(&report_src)?;
        let rec = doc.dict_get_str("record").cloned().unwrap_or(Value::Dict(Vec::new()));
        let fused_faces = rec
            .dict_get_str("glb_faces_counted")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let shape = want.dict_get_str("shape").and_then(|v| v.as_str()).unwrap_or("");
        let extracted = if shape == "assembly" {
            sum_ints(report.dict_get_str("member_faces_extracted").unwrap_or(&Value::None))
        } else {
            report
                .dict_get_str("result_faces_extracted")
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
        };
        if extracted != fused_faces {
            problems.push((
                slug.clone(),
                format!(
                    "face agreement: runtime extracted {extracted}, fused GLB carries {fused_faces}"
                ),
            ));
        }
        let parts_glb_path = py_str(doc.dict_get_str("parts_glb").unwrap_or(&Value::None));
        let fused_glb_path = py_str(doc.dict_get_str("glb").unwrap_or(&Value::None));
        let parts_nodes = read_glb(Path::new(&parts_glb_path))?;
        let parts_faces: usize = parts_nodes.iter().map(|n| n.2.len()).sum();
        let dropped = extracted - parts_faces as i64;
        if dropped < 0 {
            problems.push((
                slug.clone(),
                format!(
                    "parts GLB carries {parts_faces} faces, more than the {extracted} extracted"
                ),
            ));
        }
        let reported_dropped = sum_ints(
            report
                .dict_get_str("member_degenerate_dropped")
                .unwrap_or(&Value::None),
        ) + report
            .dict_get_str("result_degenerate_dropped")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if reported_dropped != dropped {
            problems.push((
                slug.clone(),
                format!(
                    "degenerate accounting: writer reports {reported_dropped} dropped, GLB counts imply {dropped}"
                ),
            ));
        }
        let (fused_v, fused_f) = merged(&read_glb(Path::new(&fused_glb_path))?);
        let (parts_v, parts_f) = merged(&parts_nodes);
        let (only_parts, only_fused) = vertex_set_diff(Path::new(&parts_glb_path), &fused_v)?;
        if only_parts > 0 || only_fused > 0 {
            problems.push((
                slug.clone(),
                format!(
                    "vertex sets differ on the parts grid: {only_parts} parts-only, {only_fused} fused-only"
                ),
            ));
        }
        let ch = chamfer(&parts_v, &parts_f, &fused_v, &fused_f)?;
        if ch > TOL_CHAMFER {
            problems.push((
                slug.clone(),
                format!(
                    "chamfer {} over tolerance {}",
                    py_format_e(ch, 2),
                    py_format_e(TOL_CHAMFER, 0)
                ),
            ));
        }
        let n_parts = match census.dict_get_str("parts") {
            Some(Value::List(l)) => l.len(),
            _ => 0,
        };
        rows.push((
            slug.clone(),
            namespace.to_string(),
            n_parts,
            fused_faces,
            parts_faces,
            dropped,
            ch,
        ));
    }

    // ---- negative control ----
    if let Some((job, doc)) = artefacts.get("parts_positive").cloned() {
        let pred = fixture_path(fixtures, "parts_positive");
        let pred_s = pred.to_string_lossy().to_string();
        let ledger_path = py_str(doc.dict_get_str("ledger").unwrap_or(&Value::None));
        let ledger_src = std::fs::read_to_string(&ledger_path).map_err(|e| e.to_string())?;
        let ledger = parse_json(&ledger_src)?;
        let parts_json = job.join("parts.json").to_string_lossy().to_string();
        let parts_glb = py_str(doc.dict_get_str("parts_glb").unwrap_or(&Value::None));
        let fused_glb = py_str(doc.dict_get_str("glb").unwrap_or(&Value::None));
        let mut corrupt = ledger.clone();
        set_entry_field(&mut corrupt, 0, "status", Value::Str("consumed-by-boolean".to_string()));
        set_entry_field(&mut corrupt, 0, "op", Value::Str("cut".to_string()));
        set_entry_field(&mut corrupt, 0, "faces", Value::None);
        let bad = job.join("ledger_corrupt_status.json");
        std::fs::write(&bad, py_json_dumps_compact(&corrupt, true)).map_err(|e| e.to_string())?;
        let chk = run_probe(
            probe,
            &[
                "ledger-check".to_string(),
                "--prog".to_string(),
                pred_s.clone(),
                "--ledger".to_string(),
                bad.to_string_lossy().to_string(),
                "--parts-json".to_string(),
                parts_json.clone(),
                "--parts-glb".to_string(),
                parts_glb.clone(),
                "--fused-glb".to_string(),
                fused_glb.clone(),
            ],
        )?;
        if chk.dict_get_str("ok").map(|v| v.truthy()).unwrap_or(false) {
            problems.push((
                "control-negative".to_string(),
                "status-corrupted ledger PASSED ledger-check".to_string(),
            ));
        }
        let mut corrupt2 = ledger.clone();
        set_entry_field(&mut corrupt2, 1, "name", Value::Str("not_the_part".to_string()));
        let bad2 = job.join("ledger_corrupt_name.json");
        std::fs::write(&bad2, py_json_dumps_compact(&corrupt2, true)).map_err(|e| e.to_string())?;
        let chk = run_probe(
            probe,
            &[
                "ledger-check".to_string(),
                "--prog".to_string(),
                pred_s,
                "--ledger".to_string(),
                bad2.to_string_lossy().to_string(),
                "--parts-json".to_string(),
                parts_json,
                "--parts-glb".to_string(),
                parts_glb,
                "--fused-glb".to_string(),
                fused_glb,
            ],
        )?;
        if chk.dict_get_str("ok").map(|v| v.truthy()).unwrap_or(false) {
            problems.push((
                "control-negative".to_string(),
                "name-corrupted ledger PASSED ledger-check".to_string(),
            ));
        }
    }

    // ---- sentinel pair ----
    let mut sentinel_ok = true;
    for (slug, flip) in [
        ("parts_sentinel_keep", [("preserved", 0i64), ("consumed", 2)]),
        ("parts_sentinel_consumed", [("preserved", 2), ("consumed", 0)]),
    ] {
        let mut want = programmes
            .dict_get_str(slug)
            .cloned()
            .unwrap_or(Value::Dict(Vec::new()));
        for (k, v) in flip {
            want.dict_insert(Value::Str(k.to_string()), Value::Int(v));
        }
        let pred = fixture_path(fixtures, slug);
        let census = run_probe(
            probe,
            &["census".to_string(), pred.to_string_lossy().to_string()],
        )?;
        if compare_expectation(&census, &want).is_empty() {
            sentinel_ok = false;
            problems.push((
                "sentinel".to_string(),
                format!("flipped expectation for {slug} was NOT detected"),
            ));
        }
    }
    if !sentinel_ok {
        println!("G-PARTS: INVALID (sentinel pair failed)");
    }

    for (slug, namespace, nparts, ff, pf, dropped, ch) in &rows {
        println!(
            "{:<18} {:<10} parts={:>3} fused={:>7} parts_glb={:>7} degenerate_dropped={:>4} chamfer={}",
            slug,
            namespace,
            nparts,
            ff,
            pf,
            dropped,
            py_format_e(*ch, 2)
        );
    }
    if !problems.is_empty() {
        for (slug, p) in &problems {
            println!("PROBLEM {slug}: {p}");
        }
        println!("G-PARTS: FAIL ({} problems)", problems.len());
        return Ok(1);
    }
    let total_parts: usize = rows.iter().map(|r| r.2).sum();
    println!(
        "G-PARTS: PASS ({} programmes, {} parts accounted)",
        rows.len(),
        total_parts
    );
    Ok(0)
}

fn set_entry_field(doc: &mut Value, idx: usize, key: &str, val: Value) {
    if let Some(Value::List(entries)) = doc.dict_get_str("entries").cloned() {
        let mut entries = entries;
        if let Some(entry) = entries.get_mut(idx) {
            entry.dict_insert(Value::Str(key.to_string()), val);
        }
        doc.dict_insert(Value::Str("entries".to_string()), Value::List(entries));
    }
}
