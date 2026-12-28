//! Port of `tools/foundry/measure_factory.py`: the factory-route
//! landmark instrument. Reads a build_character GLB (merged body
//! mesh + mixamorig armature) and emits the 27-landmark measurement
//! set in stature fractions. The Python original used numpy; this
//! port is std-only — the one eigenvalue call is a symmetric 2x2
//! (closed form). Float summation orders follow the Python's
//! array-order reductions; `argsort` ties are the one place numpy's
//! unstable quicksort could permute equal keys (cluster statistics
//! are order-insensitive apart from last-bit summation order).

use crate::template_to_spec::ellipse_perimeter;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy)]
pub struct Stations {
    pub bust: f64,
    pub waist: f64,
    pub hip: f64,
    pub neck: f64,
    pub hip_j: f64,
    pub knee_j: f64,
    pub ankle_j: f64,
}

impl Default for Stations {
    fn default() -> Self {
        Stations {
            bust: 0.7624,
            waist: 0.6476,
            hip: 0.5440,
            neck: 0.8617,
            hip_j: 0.5786,
            knee_j: 0.3127,
            ankle_j: 0.0754,
        }
    }
}

impl Stations {
    pub fn from_json(v: &Value) -> Stations {
        let g = |k: &str| v.as_object().unwrap()[k].as_f64().unwrap();
        Stations {
            bust: g("bust"),
            waist: g("waist"),
            hip: g("hip"),
            neck: g("neck"),
            hip_j: g("hip_j"),
            knee_j: g("knee_j"),
            ankle_j: g("ankle_j"),
        }
    }
}

fn read_glb(path: &str) -> Result<(Value, Vec<u8>), String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    if data.len() < 12 {
        return Err("not a GLB".into());
    }
    let u32le =
        |o: usize| -> u32 { u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]) };
    if u32le(0) != 0x46546C67 {
        return Err("not a GLB".into());
    }
    let mut off = 12usize;
    let (mut js, mut bin) = (None, None);
    while off < data.len() {
        let clen = u32le(off) as usize;
        let ctype = u32le(off + 4);
        let chunk = &data[off + 8..off + 8 + clen];
        if ctype == 0x4E4F534A {
            js = Some(serde_json::from_slice(chunk).map_err(|e| e.to_string())?);
        } else if ctype == 0x004E4942 {
            bin = Some(chunk.to_vec());
        }
        off += 8 + clen;
    }
    Ok((js.unwrap(), bin.unwrap()))
}

/// Accessor contents as f64 values (float32/uint conversions are
/// exact), row-major with `ncomp` components per element.
fn accessor(js: &Value, bin: &[u8], idx: usize) -> Vec<f64> {
    let acc = &js["accessors"][idx];
    let bv = &js["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
    let start = bv.get("byteOffset").and_then(|o| o.as_u64()).unwrap_or(0) as usize
        + acc.get("byteOffset").and_then(|o| o.as_u64()).unwrap_or(0) as usize;
    let ncomp = match acc["type"].as_str().unwrap() {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        _ => unreachable!(),
    };
    let count = acc["count"].as_u64().unwrap() as usize * ncomp;
    let ct = acc["componentType"].as_u64().unwrap();
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let v = match ct {
            5126 => f32::from_le_bytes([
                bin[start + 4 * i],
                bin[start + 4 * i + 1],
                bin[start + 4 * i + 2],
                bin[start + 4 * i + 3],
            ]) as f64,
            5123 => u16::from_le_bytes([bin[start + 2 * i], bin[start + 2 * i + 1]]) as f64,
            5125 => u32::from_le_bytes([
                bin[start + 4 * i],
                bin[start + 4 * i + 1],
                bin[start + 4 * i + 2],
                bin[start + 4 * i + 3],
            ]) as f64,
            5121 => bin[start + i] as f64,
            _ => unreachable!(),
        };
        out.push(v);
    }
    out
}

type Mat4 = [[f64; 4]; 4];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for i in 0..4 {
        for k in 0..4 {
            for j in 0..4 {
                out[i][j] += a[i][k] * b[k][j];
            }
        }
    }
    out
}

fn node_world(js: &Value) -> Vec<Mat4> {
    fn local(node: &Value) -> Mat4 {
        let mut m = [[0.0; 4]; 4];
        for (i, row) in m.iter_mut().enumerate() {
            row[i] = 1.0;
        }
        if let Some(mat) = node.get("matrix") {
            let a: Vec<f64> = mat
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap())
                .collect();
            // np.array(...).reshape(4,4).T
            for r in 0..4 {
                for c in 0..4 {
                    m[r][c] = a[c * 4 + r];
                }
            }
            return m;
        }
        let t = node
            .get("translation")
            .map(|v| {
                let a: Vec<f64> = v
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_f64().unwrap())
                    .collect();
                [a[0], a[1], a[2]]
            })
            .unwrap_or([0.0, 0.0, 0.0]);
        let rotv = node
            .get("rotation")
            .map(|v| {
                let a: Vec<f64> = v
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_f64().unwrap())
                    .collect();
                [a[0], a[1], a[2], a[3]]
            })
            .unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let (x, y, z, w) = (rotv[0], rotv[1], rotv[2], rotv[3]);
        let s = node
            .get("scale")
            .map(|v| {
                let a: Vec<f64> = v
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_f64().unwrap())
                    .collect();
                [a[0], a[1], a[2]]
            })
            .unwrap_or([1.0, 1.0, 1.0]);
        let rot = [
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
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] = rot[i][j] * s[j];
            }
            m[i][3] = t[i];
        }
        m
    }
    let n = js["nodes"].as_array().unwrap().len();
    let mut worlds: Vec<Option<Mat4>> = vec![None; n];
    fn walk(js: &Value, worlds: &mut Vec<Option<Mat4>>, idx: usize, parent: &Mat4) {
        let w = mat_mul(parent, &local(&js["nodes"][idx]));
        worlds[idx] = Some(w);
        if let Some(children) = js["nodes"][idx].get("children") {
            for c in children.as_array().unwrap() {
                walk(js, worlds, c.as_u64().unwrap() as usize, &w);
            }
        }
    }
    let ident = {
        let mut m = [[0.0; 4]; 4];
        for (i, row) in m.iter_mut().enumerate() {
            row[i] = 1.0;
        }
        m
    };
    for scene in js["scenes"].as_array().unwrap() {
        for root in scene["nodes"].as_array().unwrap() {
            walk(js, &mut worlds, root.as_u64().unwrap() as usize, &ident);
        }
    }
    worlds.into_iter().map(|w| w.unwrap()).collect()
}

fn to_foundry(p: [f64; 3]) -> [f64; 3] {
    [p[0], -p[2], p[1]]
}

struct Build {
    pos: Vec<[f64; 3]>,
    dom_names: Vec<String>,
    weights: Vec<[f64; 4]>,
    joints: Vec<[u32; 4]>,
    bone_names: Vec<String>,
    bone_pos: HashMap<String, [f64; 3]>,
}

fn load_build(path: &str) -> Result<Build, String> {
    let (js, bin) = read_glb(path)?;
    let worlds = node_world(&js);
    let mut best: Option<(usize, usize, Value)> = None;
    for (mi, mesh) in js["meshes"].as_array().unwrap().iter().enumerate() {
        for prim in mesh["primitives"].as_array().unwrap() {
            if prim["attributes"].get("JOINTS_0").is_none() {
                continue;
            }
            let pos = accessor(
                &js,
                &bin,
                prim["attributes"]["POSITION"].as_u64().unwrap() as usize,
            );
            let n = pos.len() / 3;
            if best.as_ref().map(|(bn, _, _)| n > *bn).unwrap_or(true) {
                best = Some((n, mi, prim.clone()));
            }
        }
    }
    let (_, mi, prim) = best.unwrap();
    let attrs = &prim["attributes"];
    let acc_idx = |k: &str| attrs[k].as_u64().unwrap() as usize;
    let mesh_node = js["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|n| {
            n.get("mesh").and_then(|m| m.as_u64()) == Some(mi as u64) && n.get("skin").is_some()
        })
        .unwrap();
    let pos_raw = accessor(&js, &bin, acc_idx("POSITION"));
    let joints_raw = accessor(&js, &bin, acc_idx("JOINTS_0"));
    let weights_raw = accessor(&js, &bin, acc_idx("WEIGHTS_0"));
    let nv = pos_raw.len() / 3;
    let wmat = worlds[mesh_node];
    let mut pos: Vec<[f64; 3]> = Vec::with_capacity(nv);
    let mut joints: Vec<[u32; 4]> = Vec::with_capacity(nv);
    let mut weights: Vec<[f64; 4]> = Vec::with_capacity(nv);
    for i in 0..nv {
        let p = [pos_raw[3 * i], pos_raw[3 * i + 1], pos_raw[3 * i + 2]];
        let wp = [
            wmat[0][0] * p[0] + wmat[0][1] * p[1] + wmat[0][2] * p[2] + wmat[0][3],
            wmat[1][0] * p[0] + wmat[1][1] * p[1] + wmat[1][2] * p[2] + wmat[1][3],
            wmat[2][0] * p[0] + wmat[2][1] * p[1] + wmat[2][2] * p[2] + wmat[2][3],
        ];
        pos.push(to_foundry(wp));
        joints.push([
            joints_raw[4 * i] as u32,
            joints_raw[4 * i + 1] as u32,
            joints_raw[4 * i + 2] as u32,
            joints_raw[4 * i + 3] as u32,
        ]);
        weights.push([
            weights_raw[4 * i],
            weights_raw[4 * i + 1],
            weights_raw[4 * i + 2],
            weights_raw[4 * i + 3],
        ]);
    }
    let skin = &js["skins"][js["nodes"][mesh_node]["skin"].as_u64().unwrap() as usize];
    let mut bone_names: Vec<String> = Vec::new();
    let mut bone_pos: HashMap<String, [f64; 3]> = HashMap::new();
    for node_idx_v in skin["joints"].as_array().unwrap() {
        let node_idx = node_idx_v.as_u64().unwrap() as usize;
        let name = js["nodes"][node_idx]["name"].as_str().unwrap().to_string();
        let w = worlds[node_idx];
        bone_pos.insert(name.clone(), to_foundry([w[0][3], w[1][3], w[2][3]]));
        bone_names.push(name);
    }
    let dom_names: Vec<String> = (0..nv)
        .map(|i| {
            let w = weights[i];
            let mut am = 0usize;
            for k in 1..4 {
                if w[k] > w[am] {
                    am = k;
                }
            }
            bone_names[joints[i][am] as usize].clone()
        })
        .collect();
    Ok(Build {
        pos,
        dom_names,
        weights,
        joints,
        bone_names,
        bone_pos,
    })
}

fn ring_girth_extent(verts: &[[f64; 3]]) -> f64 {
    let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in verts {
        x0 = x0.min(v[0]);
        x1 = x1.max(v[0]);
        y0 = y0.min(v[1]);
        y1 = y1.max(v[1]);
    }
    ellipse_perimeter((x1 - x0) / 2.0, (y1 - y0) / 2.0)
}

fn ring_girth_pca(verts2: &[[f64; 2]]) -> f64 {
    let n = verts2.len();
    let (mut mx, mut my) = (0.0, 0.0);
    for v in verts2 {
        mx += v[0];
        my += v[1];
    }
    mx /= n as f64;
    my /= n as f64;
    let (mut cxx, mut cxy, mut cyy) = (0.0, 0.0, 0.0);
    for v in verts2 {
        let (dx, dy) = (v[0] - mx, v[1] - my);
        cxx += dx * dx;
        cxy += dx * dy;
        cyy += dy * dy;
    }
    let d = (n.max(1)) as f64;
    let (cxx, cxy, cyy) = (cxx / d, cxy / d, cyy / d);
    // eigvalsh of [[cxx, cxy], [cxy, cyy]], ascending
    let half_tr = (cxx + cyy) / 2.0;
    let disc = (((cxx - cyy) / 2.0).powi(2) + cxy * cxy).sqrt();
    let (ev0, ev1) = (half_tr - disc, half_tr + disc);
    let b = (2.0 * ev0.max(0.0)).sqrt();
    let a = (2.0 * ev1.max(0.0)).sqrt();
    ellipse_perimeter(a, b)
}

fn interp_at(samples: &[(f64, f64)], x: f64) -> f64 {
    if x <= samples[0].0 {
        return samples[0].1;
    }
    if x >= samples[samples.len() - 1].0 {
        return samples[samples.len() - 1].1;
    }
    for i in 0..samples.len() - 1 {
        let (x0, v0) = samples[i];
        let (x1, v1) = samples[i + 1];
        if x0 <= x && x <= x1 {
            let t = if x1 == x0 { 0.0 } else { (x - x0) / (x1 - x0) };
            return v0 + t * (v1 - v0);
        }
    }
    samples[samples.len() - 1].1
}

fn search_extremum(samples: &[(f64, f64)], zc: f64, window: f64, mode_max: bool) -> (f64, f64) {
    let cand: Vec<(f64, f64)> = samples
        .iter()
        .filter(|s| (s.0 - zc).abs() <= window)
        .cloned()
        .collect();
    let cand = if cand.is_empty() {
        samples.to_vec()
    } else {
        cand
    };
    let mut pick = cand[0];
    for s in &cand[1..] {
        if (mode_max && s.1 > pick.1) || (!mode_max && s.1 < pick.1) {
            pick = *s;
        }
    }
    let i = samples.iter().position(|s| *s == pick).unwrap();
    let (mut z2, g2) = pick;
    if i > 0 && i < samples.len() - 1 {
        let (z1, g1) = samples[i - 1];
        let (z3, g3) = samples[i + 1];
        let denom = g1 - 2.0 * g2 + g3;
        if (mode_max && denom < 0.0) || (!mode_max && denom > 0.0) {
            let dz = 0.5 * (g1 - g3) / denom;
            if dz.abs() <= 1.0 {
                z2 += dz * (z3 - z1) / 2.0;
            }
        }
    }
    (z2, interp_at(samples, z2))
}

fn limb_girth_samples(verts: &[[f64; 3]], a: [f64; 3], b: [f64; 3]) -> Vec<(f64, f64)> {
    let d0 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let l = (d0[0] * d0[0] + d0[1] * d0[1] + d0[2] * d0[2]).sqrt();
    let d = [d0[0] / l, d0[1] / l, d0[2] / l];
    let tmp = if d[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let cross = |u: [f64; 3], v: [f64; 3]| {
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]
    };
    let u0 = cross(d, tmp);
    let ul = (u0[0] * u0[0] + u0[1] * u0[1] + u0[2] * u0[2]).sqrt();
    let u = [u0[0] / ul, u0[1] / ul, u0[2] / ul];
    let w = cross(d, u);
    let mut rows: Vec<(f64, [f64; 2])> = verts
        .iter()
        .map(|v| {
            let rel = [v[0] - a[0], v[1] - a[1], v[2] - a[2]];
            let t = (rel[0] * d[0] + rel[1] * d[1] + rel[2] * d[2]) / l;
            let proj = [
                rel[0] * u[0] + rel[1] * u[1] + rel[2] * u[2],
                rel[0] * w[0] + rel[1] * w[1] + rel[2] * w[2],
            ];
            (t, proj)
        })
        .collect();
    rows.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap());
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut start = 0usize;
    for i in 1..=rows.len() {
        if i == rows.len() || rows[i].0 - rows[i - 1].0 > 0.03 {
            let sel = &rows[start..i];
            if sel.len() >= 6 {
                let tm: f64 = sel.iter().map(|r| r.0).sum::<f64>() / sel.len() as f64;
                let proj: Vec<[f64; 2]> = sel.iter().map(|r| r.1).collect();
                out.push((tm, ring_girth_pca(&proj)));
            }
            start = i;
        }
    }
    out.sort_by(|x, y| {
        x.0.partial_cmp(&y.0)
            .unwrap()
            .then(x.1.partial_cmp(&y.1).unwrap())
    });
    out
}

fn band_max(samples: &[(f64, f64)], t0: f64, t1: f64) -> f64 {
    let step = (t1 - t0) / 25.0;
    let mut best = f64::NEG_INFINITY;
    for i in 0..26 {
        let t = if i == 25 { t1 } else { t0 + step * (i as f64) };
        best = best.max(interp_at(samples, t));
    }
    best
}

fn np_round(x: f64, decimals: i32) -> f64 {
    let scale = 10f64.powi(decimals);
    (x * scale).round_ties_even() / scale
}

const TORSO_BONES: [&str; 5] = [
    "mixamorig:Hips",
    "mixamorig:Spine",
    "mixamorig:Spine1",
    "mixamorig:Spine2",
    "mixamorig:Neck",
];

pub fn measure(
    glb_path: &str,
    stature: f64,
    stations: &Stations,
) -> Result<BTreeMap<String, f64>, String> {
    let b = load_build(glb_path)?;
    let pos = &b.pos;
    let h = stature;
    let mut m: BTreeMap<String, f64> = BTreeMap::new();
    let bone = |name: &str| -> [f64; 3] { b.bone_pos[name] };
    let sel = |names: &[&str], left_only: bool| -> Vec<[f64; 3]> {
        pos.iter()
            .zip(b.dom_names.iter())
            .filter(|(_, dn)| names.contains(&dn.as_str()))
            .filter(|(p, _)| !left_only || p[0] > 0.0)
            .map(|(p, _)| *p)
            .collect()
    };

    // head / neck
    let hj = b
        .bone_names
        .iter()
        .position(|n| n == "mixamorig:Head")
        .unwrap() as u32;
    let mut hw = vec![0.0f64; pos.len()];
    for i in 0..pos.len() {
        for k in 0..4 {
            if b.joints[i][k] == hj {
                hw[i] = b.weights[i][k];
            }
        }
    }
    let head_v: Vec<[f64; 3]> = pos
        .iter()
        .zip(hw.iter())
        .filter(|(_, w)| **w >= 0.02)
        .map(|(p, _)| *p)
        .collect();
    let hzmax = head_v
        .iter()
        .map(|v| v[2])
        .fold(f64::NEG_INFINITY, f64::max);
    let hzmin = head_v.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min);
    m.insert("head_height".into(), (hzmax - hzmin) / h);

    // torso rings
    let torso_v = sel(&TORSO_BONES, false);
    let mut keys: Vec<f64> = torso_v.iter().map(|v| np_round(v[2], 4)).collect();
    keys.sort_by(|a, b| a.partial_cmp(b).unwrap());
    keys.dedup_by(|a, b| *a == *b);
    let ring_of = |k: f64| -> Vec<[f64; 3]> {
        torso_v
            .iter()
            .filter(|v| np_round(v[2], 4) == k)
            .cloned()
            .collect()
    };
    let mut rings: Vec<(f64, f64)> = Vec::new();
    for &k in &keys {
        let sel_r = ring_of(k);
        if sel_r.len() >= 8 {
            let g = ring_girth_extent(&sel_r);
            if g > 0.0 {
                rings.push((k, g));
            }
        }
    }
    rings.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    // neck landmark
    let junction_z = h * (1.452 / 1.68);
    let neck_z = (stations.neck * h).min(junction_z);
    let mut pole_y: Option<f64> = None;
    let mut junction: Option<(f64, Vec<[f64; 3]>)> = None;
    for &k in &keys {
        if (k - neck_z).abs() > 0.02 {
            continue;
        }
        let sel_r = ring_of(k);
        if sel_r.len() < 4 {
            continue;
        }
        if ring_girth_extent(&sel_r) == 0.0 {
            pole_y = Some(sel_r.iter().map(|v| v[1]).sum::<f64>() / sel_r.len() as f64);
        } else if junction
            .as_ref()
            .map(|(d0, _)| (k - neck_z).abs() < *d0)
            .unwrap_or(true)
        {
            junction = Some(((k - neck_z).abs(), sel_r));
        }
    }
    let ring = junction.unwrap().1;
    let pole_y = match pole_y {
        Some(p) => p,
        None => {
            // Python argmax takes the FIRST maximum
            let ymax = ring.iter().map(|v| v[1]).fold(f64::NEG_INFINITY, f64::max);
            let first = ring.iter().position(|v| v[1] == ymax).unwrap();
            ring[first][1] - ring.iter().map(|v| v[0]).fold(f64::NEG_INFINITY, f64::max)
        }
    };
    let rx_m = ring.iter().map(|v| v[0].abs()).fold(0.0f64, f64::max);
    let ry_m = ring.iter().map(|v| v[1]).fold(f64::NEG_INFINITY, f64::max) - pole_y;
    m.insert("neck_girth".into(), ellipse_perimeter(rx_m, ry_m) / h);
    let (bz, bg) = search_extremum(&rings, stations.bust * h, 0.035 * h, true);
    m.insert("bust_y".into(), bz / h);
    m.insert("bust_girth".into(), bg / h);
    let (wz, wg) = search_extremum(&rings, stations.waist * h, 0.045 * h, false);
    m.insert("waist_y".into(), wz / h);
    m.insert("waist_girth".into(), wg / h);
    let (hz2, hg) = search_extremum(&rings, stations.hip * h, 0.045 * h, true);
    m.insert("hip_y".into(), hz2 / h);
    m.insert("hip_girth".into(), hg / h);
    // crotch
    let zone: Vec<[f64; 3]> = pos
        .iter()
        .filter(|p| p[0].abs() < 0.04 && p[2] > 0.46 * h && p[2] < 0.50 * h)
        .cloned()
        .collect();
    let mut zk: Vec<f64> = zone.iter().map(|v| np_round(v[2], 3)).collect();
    zk.sort_by(|a, b| a.partial_cmp(b).unwrap());
    zk.dedup_by(|a, b| *a == *b);
    let mut crotch: Option<f64> = None;
    for &k in &zk {
        let count = zone.iter().filter(|v| np_round(v[2], 3) == k).count();
        if count >= 6 {
            crotch = Some(match crotch {
                None => k,
                Some(c) => c.min(k),
            });
        }
    }
    m.insert("crotch_y".into(), crotch.unwrap() / h);

    // skeleton pivots
    m.insert("hip_height".into(), bone("mixamorig:LeftUpLeg")[2] / h);
    m.insert("knee_height".into(), bone("mixamorig:LeftLeg")[2] / h);
    m.insert("ankle_height".into(), bone("mixamorig:LeftFoot")[2] / h);
    let dist = |a: [f64; 3], b: [f64; 3]| {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    };
    m.insert(
        "thigh_len".into(),
        dist(bone("mixamorig:LeftLeg"), bone("mixamorig:LeftUpLeg")) / h,
    );
    m.insert(
        "shank_len".into(),
        dist(bone("mixamorig:LeftFoot"), bone("mixamorig:LeftLeg")) / h,
    );
    let (sl, sr) = (
        bone("mixamorig:LeftShoulder"),
        bone("mixamorig:RightShoulder"),
    );
    m.insert("shoulder_height".into(), (sl[2] + sr[2]) / 2.0 / h);
    m.insert("shoulder_breadth".into(), (sl[0] - sr[0]).abs() / h);
    m.insert(
        "hip_breadth".into(),
        2.0 * bone("mixamorig:LeftUpLeg")[0].abs() / h,
    );

    // arms
    let (s, e, w) = (
        sl,
        bone("mixamorig:LeftForeArm"),
        bone("mixamorig:LeftHand"),
    );
    m.insert("upper_arm_len".into(), dist(e, s) / h);
    m.insert("forearm_len".into(), dist(w, e) / h);
    let arm_v = sel(
        &[
            "mixamorig:LeftShoulder",
            "mixamorig:LeftArm",
            "mixamorig:LeftForeArm",
            "mixamorig:LeftHand",
        ],
        false,
    );
    let ua = limb_girth_samples(&arm_v, s, e);
    let fa = limb_girth_samples(&arm_v, e, w);
    m.insert("upper_arm_girth".into(), band_max(&ua, 0.35, 0.65) / h);
    m.insert("forearm_girth".into(), band_max(&fa, 0.35, 0.65) / h);
    let fing: Vec<&str> = b
        .bone_names
        .iter()
        .map(|n| n.as_str())
        .filter(|n| n.contains("LeftHand") && *n != "mixamorig:LeftHand")
        .collect();
    let fing_v = sel(&fing, false);
    let hand_len = fing_v.iter().map(|v| dist(*v, w)).fold(0.0f64, f64::max);
    m.insert("hand_len".into(), hand_len / h);

    // legs
    let z_girth_samples = |verts: &[[f64; 3]]| -> Vec<(f64, f64)> {
        let mut v_s: Vec<[f64; 3]> = verts.to_vec();
        v_s.sort_by(|a, b| a[2].partial_cmp(&b[2]).unwrap());
        let mut out: Vec<(f64, f64)> = Vec::new();
        let mut start = 0usize;
        for i in 1..=v_s.len() {
            if i == v_s.len() || v_s[i][2] - v_s[i - 1][2] > 0.01 {
                let sel_r = &v_s[start..i];
                if sel_r.len() >= 12 {
                    let zm = sel_r.iter().map(|v| v[2]).sum::<f64>() / sel_r.len() as f64;
                    let proj: Vec<[f64; 2]> = sel_r.iter().map(|v| [v[0], v[1]]).collect();
                    out.push((zm, ring_girth_pca(&proj)));
                }
                start = i;
            }
        }
        out.sort_by(|x, y| {
            x.0.partial_cmp(&y.0)
                .unwrap()
                .then(x.1.partial_cmp(&y.1).unwrap())
        });
        out
    };
    let thigh_v = sel(&["mixamorig:LeftUpLeg", "mixamorig:LeftLeg"], true);
    let shank_v = sel(&["mixamorig:LeftLeg", "mixamorig:LeftFoot"], true);
    let th = z_girth_samples(&thigh_v);
    let sh = z_girth_samples(&shank_v);
    let (hjj, kj, aj) = (stations.hip_j, stations.knee_j, stations.ankle_j);
    let (d1, d2) = (hjj - kj, kj - aj);
    m.insert(
        "thigh_girth".into(),
        band_max(&th, h * (hjj - 0.6 * d1), h * (hjj - 0.35 * d1)) / h,
    );
    m.insert(
        "calf_girth".into(),
        band_max(&sh, h * (kj - 0.6 * d2), h * (kj - 0.1 * d2)) / h,
    );
    m.insert(
        "ankle_girth".into(),
        band_max(&sh, h * (kj - 1.0 * d2), h * (kj - 0.85 * d2)) / h,
    );
    let foot_v = sel(&["mixamorig:LeftFoot", "mixamorig:LeftToeBase"], false);
    let foot_len_m = foot_v
        .iter()
        .map(|v| v[1])
        .fold(f64::NEG_INFINITY, f64::max)
        - foot_v.iter().map(|v| v[1]).fold(f64::INFINITY, f64::min);
    m.insert("foot_len_m".into(), foot_len_m);
    m.insert("foot_len".into(), foot_len_m / h);
    m.insert(
        "foot_height".into(),
        (foot_v
            .iter()
            .map(|v| v[2])
            .fold(f64::NEG_INFINITY, f64::max)
            - foot_v.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min))
            / h,
    );
    m.insert(
        "stature_measured_m".into(),
        pos.iter().map(|v| v[2]).fold(f64::NEG_INFINITY, f64::max)
            - pos.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min),
    );
    Ok(m)
}
