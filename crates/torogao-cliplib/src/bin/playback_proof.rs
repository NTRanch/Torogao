//! Port of `tools/cliplib/playback_proof.py` (T13 playback proof):
//! sample a GLB's in-GLB animations directly (glTF animation
//! semantics: LINEAR slerp/lerp between keys), skin the vertices
//! with LBS from the GLB's own joints/weights/IBMs, and measure
//! displacement vs the rest pose. Also verifies loop closure
//! (pose at t=0 vs t=duration).
//! Usage: playback-proof <glb> <anim_name> <t1> [<t2> ...]
//!
//! Like the Python original, this is a standalone reader (it does
//! not share glbkit's accessor code — the original duplicated it,
//! including sparse-accessor support).

use serde_json::{Map, Value, json};
use std::collections::HashMap;
use torogao_cliplib::pyjson::{dumps_pretty, repr_f64};

fn load(path: &str) -> (Value, Vec<u8>) {
    let d = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let ln = u32::from_le_bytes(d[12..16].try_into().unwrap()) as usize;
    let j: Value = serde_json::from_slice(&d[20..20 + ln]).unwrap();
    let off = 20 + ln;
    let bln = u32::from_le_bytes(d[off..off + 4].try_into().unwrap()) as usize;
    (j, d[off + 8..off + 8 + bln].to_vec())
}

fn ncomp(atype: &str) -> usize {
    match atype {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        _ => panic!("unknown type {atype}"),
    }
}

fn fmt_of(ctype: u64) -> (usize, fn(&[u8]) -> f64) {
    match ctype {
        5126 => (4, |b: &[u8]| {
            f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64
        }),
        5123 => (2, |b: &[u8]| u16::from_le_bytes([b[0], b[1]]) as f64),
        5125 => (4, |b: &[u8]| {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64
        }),
        5121 => (1, |b: &[u8]| b[0] as f64),
        _ => panic!("unsupported componentType {ctype}"),
    }
}

/// Accessor values, flat, `count * ncomp` long (the Python original
/// returned an (count, ncomp) float64 array; callers here index it
/// flat).
fn acc(j: &Value, b: &[u8], ai: usize) -> Vec<f64> {
    let a = &j["accessors"][ai];
    let count = a["count"].as_u64().unwrap() as usize;
    let nc = ncomp(a["type"].as_str().unwrap());
    if let Some(sp) = a.get("sparse") {
        let mut out = vec![0.0; count * nc];
        let raw = |accv: &Value, count: usize, nc: usize, ctype_default: Option<u64>| -> Vec<f64> {
            let bv = &j["bufferViews"][accv["bufferView"].as_u64().unwrap() as usize];
            let o = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize
                + accv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let ct = accv
                .get("componentType")
                .and_then(|v| v.as_u64())
                .or(ctype_default)
                .unwrap();
            let (size, read) = fmt_of(ct);
            (0..count * nc)
                .map(|i| read(&b[o + i * size..o + (i + 1) * size]))
                .collect()
        };
        let scount = sp["count"].as_u64().unwrap() as usize;
        let idx = raw(&sp["indices"], scount, 1, None);
        let vals = raw(&sp["values"], scount, nc, a["componentType"].as_u64());
        for (r, ix) in idx.iter().enumerate() {
            for k in 0..nc {
                out[*ix as usize * nc + k] = vals[r * nc + k];
            }
        }
        return out;
    }
    let bv = &j["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
    let o = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize
        + a.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let (size, read) = fmt_of(a["componentType"].as_u64().unwrap());
    (0..count * nc)
        .map(|i| read(&b[o + i * size..o + (i + 1) * size]))
        .collect()
}

fn qmat(q: [f64; 4]) -> [[f64; 3]; 3] {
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

fn slerp(a: [f64; 4], bq: [f64; 4], t: f64) -> [f64; 4] {
    let mut bq = bq;
    let mut d = a[0] * bq[0] + a[1] * bq[1] + a[2] * bq[2] + a[3] * bq[3];
    if d < 0.0 {
        bq = [-bq[0], -bq[1], -bq[2], -bq[3]];
        d = -d;
    }
    if d > 0.9995 {
        let r = [
            a[0] + t * (bq[0] - a[0]),
            a[1] + t * (bq[1] - a[1]),
            a[2] + t * (bq[2] - a[2]),
            a[3] + t * (bq[3] - a[3]),
        ];
        let n = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2] + r[3] * r[3]).sqrt();
        return [r[0] / n, r[1] / n, r[2] / n, r[3] / n];
    }
    let th = d.min(1.0).acos();
    let s = th.sin();
    let ca = ((1.0 - t) * th).sin() / s;
    let cb = (t * th).sin() / s;
    [
        ca * a[0] + cb * bq[0],
        ca * a[1] + cb * bq[1],
        ca * a[2] + cb * bq[2],
        ca * a[3] + cb * bq[3],
    ]
}

type Mat4 = [[f64; 4]; 4];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for i in 0..4 {
        for k in 0..4 {
            for jj in 0..4 {
                out[i][jj] += a[i][k] * b[k][jj];
            }
        }
    }
    out
}

fn sample_anim(j: &Value, b: &[u8], anim: &Value, t: f64) -> HashMap<usize, (String, Vec<f64>)> {
    let mut out = HashMap::new();
    for ch in anim["channels"].as_array().unwrap() {
        let s = &anim["samplers"][ch["sampler"].as_u64().unwrap() as usize];
        let times = acc(j, b, s["input"].as_u64().unwrap() as usize);
        let vals = acc(j, b, s["output"].as_u64().unwrap() as usize);
        let nc = vals.len() / times.len();
        let row = |i: usize| vals[i * nc..(i + 1) * nc].to_vec();
        let v = if t <= times[0] {
            row(0)
        } else if t >= times[times.len() - 1] {
            row(times.len() - 1)
        } else {
            let i = match times.binary_search_by(|x| x.partial_cmp(&t).unwrap()) {
                Ok(ix) => ix,
                Err(ix) => ix,
            } - 1;
            let f = (t - times[i]) / (times[i + 1] - times[i]);
            if s.get("interpolation").and_then(|v| v.as_str()) == Some("STEP") {
                row(i)
            } else if ch["target"]["path"].as_str() == Some("rotation") {
                let a: [f64; 4] = row(i).try_into().unwrap();
                let bq: [f64; 4] = row(i + 1).try_into().unwrap();
                slerp(a, bq, f).to_vec()
            } else {
                let (a, bq) = (row(i), row(i + 1));
                a.iter()
                    .zip(&bq)
                    .map(|(x, y)| x * (1.0 - f) + y * f)
                    .collect()
            }
        };
        out.insert(
            ch["target"]["node"].as_u64().unwrap() as usize,
            (ch["target"]["path"].as_str().unwrap().to_string(), v),
        );
    }
    out
}

fn skinned_positions(
    j: &Value,
    b: &[u8],
    overrides: &HashMap<usize, (String, Vec<f64>)>,
) -> Vec<(String, Vec<[f64; 3]>)> {
    let nodes = j["nodes"].as_array().unwrap();
    let mut parent: HashMap<usize, usize> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if let Some(children) = n.get("children").and_then(|c| c.as_array()) {
            for c in children {
                parent.insert(c.as_u64().unwrap() as usize, i);
            }
        }
    }
    fn local(nodes: &[Value], overrides: &HashMap<usize, (String, Vec<f64>)>, i: usize) -> Mat4 {
        let n = &nodes[i];
        let arr = |key: &str, default: [f64; 3]| -> [f64; 3] {
            match n.get(key) {
                Some(v) => [
                    v[0].as_f64().unwrap(),
                    v[1].as_f64().unwrap(),
                    v[2].as_f64().unwrap(),
                ],
                None => default,
            }
        };
        let mut t = arr("translation", [0.0, 0.0, 0.0]);
        let mut q = match n.get("rotation") {
            Some(v) => [
                v[0].as_f64().unwrap(),
                v[1].as_f64().unwrap(),
                v[2].as_f64().unwrap(),
                v[3].as_f64().unwrap(),
            ],
            None => [0.0, 0.0, 0.0, 1.0],
        };
        let s = arr("scale", [1.0, 1.0, 1.0]);
        if let Some((path, v)) = overrides.get(&i) {
            if path == "rotation" {
                q = [v[0], v[1], v[2], v[3]];
            } else if path == "translation" {
                t = [v[0], v[1], v[2]];
            }
        }
        let r = qmat(q);
        let mut m = [[0.0; 4]; 4];
        for ri in 0..3 {
            for c in 0..3 {
                m[ri][c] = r[ri][c] * s[c];
            }
            m[ri][3] = t[ri];
        }
        m[3][3] = 1.0;
        m
    }
    fn comp(
        nodes: &[Value],
        parent: &HashMap<usize, usize>,
        overrides: &HashMap<usize, (String, Vec<f64>)>,
        g: &mut Vec<Option<Mat4>>,
        i: usize,
    ) -> Mat4 {
        if let Some(m) = g[i] {
            return m;
        }
        let mut m = local(nodes, overrides, i);
        if let Some(p) = parent.get(&i) {
            let pm = comp(nodes, parent, overrides, g, *p);
            m = mat_mul(&pm, &m);
        }
        g[i] = Some(m);
        m
    }
    let mut g: Vec<Option<Mat4>> = vec![None; nodes.len()];
    for i in 0..nodes.len() {
        comp(nodes, &parent, overrides, &mut g, i);
    }
    let skin = &j["skins"][0];
    let joints: Vec<usize> = skin["joints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_u64().unwrap() as usize)
        .collect();
    let ibm_flat = acc(j, b, skin["inverseBindMatrices"].as_u64().unwrap() as usize);
    let ibms: Vec<Mat4> = ibm_flat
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
    let smats: Vec<Mat4> = joints
        .iter()
        .enumerate()
        .map(|(k, ji)| mat_mul(&g[*ji].unwrap(), &ibms[k]))
        .collect();
    let mut result = Vec::new();
    for (mi, m) in j["meshes"].as_array().unwrap().iter().enumerate() {
        for pr in m["primitives"].as_array().unwrap() {
            let at = &pr["attributes"];
            if at.get("JOINTS_0").is_none() {
                continue;
            }
            let pos = acc(j, b, at["POSITION"].as_u64().unwrap() as usize);
            let jj = acc(j, b, at["JOINTS_0"].as_u64().unwrap() as usize);
            let ww = acc(j, b, at["WEIGHTS_0"].as_u64().unwrap() as usize);
            let nv = pos.len() / 3;
            let mut out = vec![[0.0; 3]; nv];
            let mut uniq: Vec<usize> = jj.iter().map(|x| *x as usize).collect();
            uniq.sort_unstable();
            uniq.dedup();
            for ji in uniq {
                for v in 0..nv {
                    let mut wsel = 0.0;
                    for k in 0..4 {
                        if jj[v * 4 + k] as usize == ji {
                            wsel += ww[v * 4 + k];
                        }
                    }
                    if wsel > 0.0 {
                        let p = [pos[v * 3], pos[v * 3 + 1], pos[v * 3 + 2]];
                        let sm = &smats[ji];
                        for c in 0..3 {
                            out[v][c] += wsel
                                * (sm[c][0] * p[0] + sm[c][1] * p[1] + sm[c][2] * p[2] + sm[c][3]);
                        }
                    }
                }
            }
            result.push((
                m.get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&mi.to_string())
                    .to_string(),
                out,
            ));
        }
    }
    result
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = &args[0];
    let anim_name = &args[1];
    let times: Vec<f64> = args[2..].iter().map(|x| x.parse().unwrap()).collect();
    let (j, b) = load(path);
    let anim = j["animations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"].as_str() == Some(anim_name))
        .expect("animation not found")
        .clone();
    let dur = anim["samplers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            acc(&j, &b, s["input"].as_u64().unwrap() as usize)
                .iter()
                .cloned()
                .fold(f64::NEG_INFINITY, f64::max)
        })
        .fold(f64::NEG_INFINITY, f64::max);
    let rest = skinned_positions(&j, &b, &HashMap::new());
    let rest_map: HashMap<&str, &Vec<[f64; 3]>> =
        rest.iter().map(|(n, a)| (n.as_str(), a)).collect();
    let mut samples = Map::new();
    for t in &times {
        let posed = skinned_positions(&j, &b, &sample_anim(&j, &b, &anim, *t));
        let (mut mx, mut tot, mut cnt) = (0.0f64, 0.0f64, 0usize);
        for (name, arr) in &posed {
            let r = rest_map[name.as_str()];
            for (v, rv) in arr.iter().zip(r.iter()) {
                let d = ((v[0] - rv[0]).powi(2) + (v[1] - rv[1]).powi(2) + (v[2] - rv[2]).powi(2))
                    .sqrt();
                mx = mx.max(d);
                tot += d;
                cnt += 1;
            }
        }
        samples.insert(
            repr_f64(*t),
            json!({"max_disp_m": mx, "mean_disp_m": tot / cnt as f64}),
        );
    }
    let p0 = skinned_positions(&j, &b, &sample_anim(&j, &b, &anim, 0.0));
    let p1 = skinned_positions(&j, &b, &sample_anim(&j, &b, &anim, dur));
    let p0_map: HashMap<&str, &Vec<[f64; 3]>> = p0.iter().map(|(n, a)| (n.as_str(), a)).collect();
    let mut closure = 0.0f64;
    for (n, arr) in &p1 {
        let a0 = p0_map[n.as_str()];
        for (v, w) in arr.iter().zip(a0.iter()) {
            for c in 0..3 {
                closure = closure.max((v[c] - w[c]).abs());
            }
        }
    }
    let report = json!({"anim": anim_name, "duration_s": dur,
                        "samples": Value::Object(samples),
                        "closure_max_abs_m": closure});
    println!("{}", dumps_pretty(&report, 1));
}
