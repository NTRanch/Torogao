//! Port of `author_solenne_bundle_v2.py`: derive the toon bundle
//! (data-atlas TEXCOORD_1 rewrite, packed / face_sdf / ramp / sphere
//! sidecars, manifest) from a finished GLB.
//!
//! numpy dtype behaviour is replicated where it is observable: UV
//! accessors are float32, and the atlas remap and the rasteriser's
//! UV unwrap are computed in float32 exactly as the original does,
//! while positions, matrices and barycentric weights are float64.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::glb::{self, Glb};
use crate::pyjson;
use crate::{AlbedoError, Result, invalid, np_str_f64, py_float};

const P: usize = 1024;
const MESH_ORDER: [&str; 8] = [
    "Solenne_Body",
    "Solenne_Hair",
    "Solenne_Outfit",
    "Solenne_OutfitEnd",
    "Solenne_FaceKit_MouthLine",
    "Solenne_FaceKit_OralCavity",
    "Solenne_FaceKit_Teeth",
    "Solenne_FaceKit_Tongue",
];
const LABS: [&str; 4] = ["SkinBody", "SkinFace", "Hair", "Garment"];

type Mat4 = [[f64; 4]; 4];

fn mat4_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

fn local_m(node: &Value) -> Mat4 {
    if let Some(m) = node.get("matrix").and_then(Value::as_array) {
        let raw: Vec<f64> = m.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect();
        let mut out = [[0.0; 4]; 4];
        for a in 0..4 {
            for b in 0..4 {
                out[a][b] = raw[b * 4 + a];
            }
        }
        return out;
    }
    let t = vec3(node.get("translation"));
    let r = node
        .get("rotation")
        .and_then(Value::as_array)
        .map(|a| {
            [
                a.first().and_then(Value::as_f64).unwrap_or(0.0),
                a.get(1).and_then(Value::as_f64).unwrap_or(0.0),
                a.get(2).and_then(Value::as_f64).unwrap_or(0.0),
                a.get(3).and_then(Value::as_f64).unwrap_or(1.0),
            ]
        })
        .unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let s = vec3s(node.get("scale"));
    let (x, y, z, w) = (r[0], r[1], r[2], r[3]);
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
    let mut m = [[0.0; 4]; 4];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = rot[i][j] * s[j];
        }
        m[i][3] = t[i];
    }
    m[3][3] = 1.0;
    m
}

fn vec3(v: Option<&Value>) -> [f64; 3] {
    match v.and_then(Value::as_array) {
        Some(a) => [
            a.first().and_then(Value::as_f64).unwrap_or(0.0),
            a.get(1).and_then(Value::as_f64).unwrap_or(0.0),
            a.get(2).and_then(Value::as_f64).unwrap_or(0.0),
        ],
        None => [0.0, 0.0, 0.0],
    }
}

fn vec3s(v: Option<&Value>) -> [f64; 3] {
    match v.and_then(Value::as_array) {
        Some(a) => [
            a.first().and_then(Value::as_f64).unwrap_or(1.0),
            a.get(1).and_then(Value::as_f64).unwrap_or(1.0),
            a.get(2).and_then(Value::as_f64).unwrap_or(1.0),
        ],
        None => [1.0, 1.0, 1.0],
    }
}

struct Prim {
    mesh: String,
    pos: Vec<[f64; 3]>,
    uv0: Vec<[f32; 2]>,
    uv1: Vec<[f32; 2]>,
    uv1_data: Vec<[f32; 2]>,
    idx: Vec<i64>,
    lab_v: Vec<String>,
    uv1_start: usize,
    uv1_nbytes: usize,
}

fn zone_class(lab: &str) -> (i64, [f64; 3]) {
    match lab {
        "SkinBody" => (0, [1.0, 0.30, 0.0]),
        "SkinFace" => (1, [1.0, 0.30, 0.0]),
        "Hair" => (2, [0.92, 0.55, 0.0]),
        _ => (3, [0.97, 0.25, 0.0]), // Garment
    }
}

fn tri_zone(p: &Prim, tri: &[i64; 3]) -> String {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for &v in tri {
        *counts.entry(p.lab_v[v as usize].clone()).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .max_by_key(|(_, c)| *c)
        .map(|(l, _)| l)
        .unwrap_or_default()
}

/// Bilinear AO sampling (the Python `sample_ao`).
fn sample_ao(ao: &[f64], aw: usize, ah: usize, pts: &[[f64; 2]]) -> Vec<f64> {
    pts.iter()
        .map(|p| {
            let u = p[0].clamp(0.0, 1.0) * (aw - 1) as f64;
            let v = p[1].clamp(0.0, 1.0) * (ah - 1) as f64;
            let x0 = u.floor() as usize;
            let y0 = v.floor() as usize;
            let x1 = (x0 + 1).min(aw - 1);
            let y1 = (y0 + 1).min(ah - 1);
            let fx = u - x0 as f64;
            let fy = v - y0 as f64;
            let r = |yy: usize, xx: usize| ao[(yy * aw + xx) * 3];
            (r(y0, x0) * (1.0 - fx) + r(y0, x1) * fx) * (1.0 - fy)
                + (r(y1, x0) * (1.0 - fx) + r(y1, x1) * fx) * fy
        })
        .collect()
}

/// Per-triangle value callback for `paint`.
type PaintValueFn<'a> = dyn Fn(&[[f64; 3]]) -> Vec<[f64; 4]> + 'a;

/// Lana's `paint()`, verbatim method: UV-unwrap in float32,
/// barycentric fill in float64 over the bounding box, vertex/centroid
/// stamps as the fallback and edge-completion paths.
fn paint(arr: &mut [f64], uv_in: &[[f32; 2]; 3], value_fn: &PaintValueFn<'_>) {
    let mut uv = *uv_in;
    for k in 1..3 {
        for c in 0..2 {
            uv[k][c] += (uv[0][c] - uv[k][c]).round_ties_even();
        }
    }
    let xy: [[f32; 2]; 3] = [
        [uv[0][0] * P as f32, uv[0][1] * P as f32],
        [uv[1][0] * P as f32, uv[1][1] * P as f32],
        [uv[2][0] * P as f32, uv[2][1] * P as f32],
    ];
    let (x0, y0) = (f64::from(xy[0][0]), f64::from(xy[0][1]));
    let (x1, y1) = (f64::from(xy[1][0]), f64::from(xy[1][1]));
    let (x2, y2) = (f64::from(xy[2][0]), f64::from(xy[2][1]));
    let den = (xy[1][1] - xy[2][1]) * (xy[0][0] - xy[2][0])
        + (xy[2][0] - xy[1][0]) * (xy[0][1] - xy[2][1]);
    let den = f64::from(den);
    let c_lo = (x0.min(x1).min(x2)).floor() as i64;
    let c_hi = (x0.max(x1).max(x2)).floor() as i64;
    let r_lo = (y0.min(y1).min(y2)).floor() as i64;
    let r_hi = (y0.max(y1).max(y2)).floor() as i64;
    let at = |arr: &mut [f64], r: i64, c: i64, v: [f64; 4]| {
        let rr = r.rem_euclid(P as i64) as usize;
        let cc = c.rem_euclid(P as i64) as usize;
        arr[(rr * P + cc) * 4..(rr * P + cc) * 4 + 4].copy_from_slice(&v);
    };
    if c_hi - c_lo > P as i64 || r_hi - r_lo > P as i64 || den.abs() < 1e-12 {
        let mean = [
            (uv[0][0] + uv[1][0] + uv[2][0]) / 3.0,
            (uv[0][1] + uv[1][1] + uv[2][1]) / 3.0,
        ];
        for s in [uv[0], uv[1], uv[2], mean] {
            let cc = (s[0] * P as f32).floor() as i64;
            let rr = (s[1] * P as f32).floor() as i64;
            let val = value_fn(&[[1.0, 0.0, 0.0]])[0];
            at(arr, rr, cc, val);
        }
        return;
    }
    let w_cols = (c_hi - c_lo + 1) as usize;
    let w_rows = (r_hi - r_lo + 1) as usize;
    let mut ws: Vec<[f64; 3]> = Vec::with_capacity(w_cols * w_rows);
    let mut inside: Vec<bool> = Vec::with_capacity(w_cols * w_rows);
    for ri in 0..w_rows {
        let py = (r_lo + ri as i64) as f64 + 0.5;
        for ci in 0..w_cols {
            let px = (c_lo + ci as i64) as f64 + 0.5;
            // The coefficient differences are float32 subtractions in
            // the original (both operands are float32 xy components);
            // only the products with the float64 pixel centres promote.
            let a = f64::from(xy[1][1] - xy[2][1]);
            let b = f64::from(xy[2][0] - xy[1][0]);
            let c = f64::from(xy[2][1] - xy[0][1]);
            let d = f64::from(xy[0][0] - xy[2][0]);
            let w0 = (a * (px - x2) + b * (py - y2)) / den;
            let w1 = (c * (px - x2) + d * (py - y2)) / den;
            let w2 = 1.0 - w0 - w1;
            inside.push(w0 >= -1e-9 && w1 >= -1e-9 && w2 >= -1e-9);
            ws.push([w0, w1, w2]);
        }
    }
    let mean = [
        (uv[0][0] + uv[1][0] + uv[2][0]) / 3.0,
        (uv[0][1] + uv[1][1] + uv[2][1]) / 3.0,
    ];
    let mut extra: Vec<(usize, usize)> = Vec::new();
    for s in [uv[0], uv[1], uv[2], mean] {
        let cc = (s[0] * P as f32).floor() as i64;
        let rr = (s[1] * P as f32).floor() as i64;
        if (r_lo..=r_hi).contains(&rr) && (c_lo..=c_hi).contains(&cc) {
            extra.push(((rr - r_lo) as usize, (cc - c_lo) as usize));
        }
    }
    if !inside.iter().any(|&b| b) && extra.is_empty() {
        return;
    }
    let vals = value_fn(&ws);
    for ri in 0..w_rows {
        for ci in 0..w_cols {
            if inside[ri * w_cols + ci] {
                let v = vals[ri * w_cols + ci];
                at(arr, r_lo + ri as i64, c_lo + ci as i64, v);
            }
        }
    }
    for (er, ec) in extra {
        let v = vals[er * w_cols + ec];
        at(arr, r_lo + er as i64, c_lo + ec as i64, v);
    }
}

fn round4(v: f64) -> f64 {
    (v * 10000.0).round_ties_even() / 10000.0
}

/// Port of `author_solenne_bundle_v2.py` (module-level script).
pub fn bundle_run(src_p: &Path, outdir: &Path, out: &mut dyn Write) -> Result<()> {
    std::fs::create_dir_all(outdir).map_err(|e| crate::io(outdir, &e))?;
    let data = std::fs::read(src_p).map_err(|e| crate::io(src_p, &e))?;
    let src_sha = format!("{:x}", Sha256::digest(&data));
    let Glb { doc, bin } = glb::parse_glb(&data)?;
    let mut binchunk = bin.clone();
    let w = |s: String, out: &mut dyn Write| -> Result<()> {
        writeln!(out, "{s}").map_err(|e| AlbedoError::Invalid(e.to_string()))
    };

    // ---- node world matrices ----
    let nodes = doc["nodes"]
        .as_array()
        .ok_or_else(|| AlbedoError::Invalid("nodes missing".into()))?
        .clone();
    let mut parents: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, node) in nodes.iter().enumerate() {
        if let Some(ch) = node.get("children").and_then(Value::as_array) {
            for c in ch {
                if let Some(ci) = c.as_u64() {
                    parents.insert(ci as usize, i);
                }
            }
        }
    }
    let world_m = |mut i: usize| -> Mat4 {
        let mut m = local_m(&nodes[i]);
        while let Some(&p) = parents.get(&i) {
            m = mat4_mul(&local_m(&nodes[p]), &m);
            i = p;
        }
        m
    };
    let mut mesh_node: BTreeMap<usize, (String, Mat4)> = BTreeMap::new();
    for (i, node) in nodes.iter().enumerate() {
        if let Some(mi) = node.get("mesh").and_then(Value::as_u64) {
            mesh_node.insert(
                mi as usize,
                (node["name"].as_str().unwrap_or("").to_string(), world_m(i)),
            );
        }
    }
    let skin = &doc["skins"][0];
    let joint_names: Vec<Option<String>> = skin["joints"]
        .as_array()
        .map(|js| {
            js.iter()
                .map(|n| {
                    nodes[n.as_u64().unwrap_or(0) as usize]["name"]
                        .as_str()
                        .map(|s| s.to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    let head_joint_idxs: Vec<usize> = joint_names
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.as_deref() == Some("mixamorig:Head") || n.as_deref() == Some("mixamorig:HeadTop_End")
        })
        .map(|(j, _)| j)
        .collect();
    let head_pos_in_joints = joint_names
        .iter()
        .position(|n| n.as_deref() == Some("mixamorig:Head"))
        .ok_or_else(|| AlbedoError::Invalid("mixamorig:Head joint missing".into()))?;
    let hj_list: Vec<String> = head_joint_idxs
        .iter()
        .map(|&j| format!("({j}, '{}')", joint_names[j].as_deref().unwrap_or("")))
        .collect();
    w(
        format!(
            "head joints (skin-local): [{}] head joint_index: {head_pos_in_joints}",
            hj_list.join(", ")
        ),
        out,
    )?;

    // ---- AO image ----
    let ao_tex = doc["materials"][0]["occlusionTexture"]["index"]
        .as_u64()
        .ok_or_else(|| AlbedoError::Invalid("occlusionTexture missing".into()))?
        as usize;
    let mut ao_img_idx = doc["textures"][ao_tex]["source"].as_u64().unwrap_or(0) as usize;
    let n_images = doc["images"].as_array().map(|a| a.len()).unwrap_or(0);
    if ao_img_idx >= n_images {
        w(
            format!(
                "DANGLING texture source {ao_img_idx} with {n_images} image(s): using sole embedded image 0"
            ),
            out,
        )?;
        ao_img_idx = 0;
    }
    let ao_bytes = glb::image_bytes(&doc, &bin, ao_img_idx)?;
    let (aw, ah, ao_px) = glb::decode_png_rgb(&ao_bytes)?;
    let ao: Vec<f64> = ao_px.iter().map(|&v| f64::from(v) / 255.0).collect();
    w(format!("AO image: ({aw}, {ah})"), out)?;

    // ---- per-prim data + zones ----
    let meshes = doc["meshes"]
        .as_array()
        .ok_or_else(|| AlbedoError::Invalid("meshes missing".into()))?
        .clone();
    let acc2 = |doc: &Value, bin: &[u8], ai: usize| -> Result<Vec<[f32; 2]>> {
        let (rows, _, _) = glb::acc_arr_normalized(doc, bin, ai)?;
        Ok(rows.iter().map(|r| [r[0] as f32, r[1] as f32]).collect())
    };
    let mut prims: Vec<Prim> = Vec::new();
    for (mi, mesh) in meshes.iter().enumerate() {
        let (name, m4) = mesh_node
            .get(&mi)
            .cloned()
            .ok_or_else(|| AlbedoError::Invalid(format!("mesh {mi} has no node")))?;
        for prim in mesh["primitives"].as_array().cloned().unwrap_or_default() {
            let at = &prim["attributes"];
            let get_acc = |k: &str| -> Result<usize> {
                at[k]
                    .as_u64()
                    .map(|u| u as usize)
                    .ok_or_else(|| AlbedoError::Invalid(format!("attribute {k} missing")))
            };
            let (pos_raw, _, _) = glb::acc_arr_normalized(&doc, &bin, get_acc("POSITION")?)?;
            let pos: Vec<[f64; 3]> = pos_raw
                .iter()
                .map(|p| {
                    let v = [p[0], p[1], p[2], 1.0];
                    [
                        (0..4).map(|k| m4[0][k] * v[k]).sum(),
                        (0..4).map(|k| m4[1][k] * v[k]).sum(),
                        (0..4).map(|k| m4[2][k] * v[k]).sum(),
                    ]
                })
                .collect();
            let uv0 = acc2(&doc, &bin, get_acc("TEXCOORD_0")?)?;
            let (uv1r, uv1_start, uv1_nbytes) =
                glb::acc_arr_normalized(&doc, &bin, get_acc("TEXCOORD_1")?)?;
            let uv1: Vec<[f32; 2]> = uv1r.iter().map(|r| [r[0] as f32, r[1] as f32]).collect();
            let (jts, _, _) = glb::acc_arr_normalized(&doc, &bin, get_acc("JOINTS_0")?)?;
            let (wts, _, _) = glb::acc_arr_normalized(&doc, &bin, get_acc("WEIGHTS_0")?)?;
            let idx_ai = prim["indices"]
                .as_u64()
                .ok_or_else(|| AlbedoError::Invalid("indices missing".into()))?
                as usize;
            let (idxr, _, _) = glb::acc_arr_normalized(&doc, &bin, idx_ai)?;
            let idx: Vec<i64> = idxr.iter().map(|r| r[0] as i64).collect();
            let lab_v: Vec<String> = if name == "Solenne_Hair" {
                vec!["Hair".to_string(); pos.len()]
            } else if name == "Solenne_Outfit" || name == "Solenne_OutfitEnd" {
                vec!["Garment".to_string(); pos.len()]
            } else {
                (0..pos.len())
                    .map(|vi| {
                        let mut hs = 0.0f64;
                        for &hj in &head_joint_idxs {
                            for c in 0..4 {
                                if jts[vi][c] == hj as f64 {
                                    hs += wts[vi][c];
                                }
                            }
                        }
                        if hs >= 0.5 { "SkinFace" } else { "SkinBody" }.to_string()
                    })
                    .collect()
            };
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            for l in &lab_v {
                *counts.entry(l.clone()).or_insert(0) += 1;
            }
            let zones: Vec<String> = counts.iter().map(|(k, v)| format!("'{k}': {v}")).collect();
            w(
                format!("{name}: verts={} zones={{{}}}", pos.len(), zones.join(", ")),
                out,
            )?;
            prims.push(Prim {
                mesh: name.clone(),
                pos,
                uv0,
                uv1,
                uv1_data: Vec::new(),
                idx,
                lab_v,
                uv1_start,
                uv1_nbytes,
            });
        }
    }
    let body_idx = prims
        .iter()
        .position(|p| p.mesh == "Solenne_Body")
        .ok_or_else(|| AlbedoError::Invalid("Solenne_Body prim missing".into()))?;
    let body_uv1: Vec<[f64; 2]> = prims[body_idx]
        .uv1
        .iter()
        .map(|p| [f64::from(p[0]), f64::from(p[1])])
        .collect();
    let ao_mean = crate::np_mean(&sample_ao(&ao, aw, ah, &body_uv1));
    w(
        format!("AO sample mean (Body verts): {}", py_float(round4(ao_mean))),
        out,
    )?;

    // ---- 1. data-atlas TEXCOORD_1 ----
    let mut group_keys: Vec<(String, String)> = Vec::new();
    for p in &prims {
        for lab in LABS {
            if p.lab_v.iter().any(|l| l == lab) {
                let key = (p.mesh.clone(), lab.to_string());
                if !group_keys.contains(&key) {
                    group_keys.push(key);
                }
            }
        }
    }
    let mut ordered = group_keys.clone();
    ordered.sort_by(|a, b| {
        let ia = MESH_ORDER
            .iter()
            .position(|&m| m == a.0)
            .unwrap_or(usize::MAX);
        let ib = MESH_ORDER
            .iter()
            .position(|&m| m == b.0)
            .unwrap_or(usize::MAX);
        ia.cmp(&ib).then_with(|| a.1.cmp(&b.1))
    });
    for k in &ordered {
        if !MESH_ORDER.contains(&k.0.as_str()) {
            return invalid(format!(
                "mesh {} not in MESH_ORDER (Python ValueError)",
                k.0
            ));
        }
    }
    const CELL: f64 = 0.2;
    const INSET: f64 = 0.008;
    let mut cells: BTreeMap<(String, String), (f64, f64)> = BTreeMap::new();
    let mut cell_list: Vec<((String, String), (f64, f64))> = Vec::new();
    for (i, k) in ordered.iter().enumerate() {
        let cell = ((i % 5) as f64 * CELL, (i / 5) as f64 * CELL);
        cells.insert(k.clone(), cell);
        cell_list.push((k.clone(), cell));
    }
    let cells_str: Vec<String> = cell_list
        .iter()
        .map(|(k, v)| format!("'{}|{}': ({}, {})", k.0, k.1, py_float(v.0), py_float(v.1)))
        .collect();
    w(format!("atlas cells: {{{}}}", cells_str.join(", ")), out)?;
    for p in prims.iter_mut() {
        let mut new_uv1 = vec![[0.0f32; 2]; p.uv1.len()];
        for lab in LABS {
            let sel: Vec<usize> = (0..p.lab_v.len()).filter(|&i| p.lab_v[i] == lab).collect();
            if sel.is_empty() {
                continue;
            }
            let (mut umin, mut umax) = (f32::MAX, f32::MIN);
            let (mut vmin, mut vmax) = (f32::MAX, f32::MIN);
            for &i in &sel {
                umin = umin.min(p.uv0[i][0]);
                umax = umax.max(p.uv0[i][0]);
                vmin = vmin.min(p.uv0[i][1]);
                vmax = vmax.max(p.uv0[i][1]);
            }
            let (ox, oy) = cells[&(p.mesh.clone(), lab.to_string())];
            // numpy: (ox + INSET) is a float64 scalar added to a
            // float32 array (cast to float32); the ratio term is
            // float32 throughout with cw cast to float32. Python's
            // conditional expression makes the degenerate branch
            // plain `cw / 2` with no cell offset.
            let cw = CELL - 2.0 * INSET;
            let cw32 = cw as f32;
            let base_u = (ox + INSET) as f32;
            let base_v = (oy + INSET) as f32;
            for &i in &sel {
                let nu = if f64::from(umax - umin) > 1e-9 {
                    base_u + (p.uv0[i][0] - umin) / (umax - umin) * cw32
                } else {
                    (cw / 2.0) as f32
                };
                let nv = if f64::from(vmax - vmin) > 1e-9 {
                    base_v + (p.uv0[i][1] - vmin) / (vmax - vmin) * cw32
                } else {
                    (cw / 2.0) as f32
                };
                new_uv1[i] = [nu, nv];
            }
        }
        p.uv1_data = new_uv1;
        // Python aliasing, replicated faithfully: the original's
        // acc_arr returns np.frombuffer VIEWS over the mutable
        // binchunk, so the in-place TEXCOORD_1 payload replacement
        // below also rewrites every prim's `uv1` array. The packed
        // paint therefore samples AO at the ATLAS-remapped uv1, not
        // the source TEXCOORD_1. (The AO sanity mean is printed
        // before this loop and still sees the original values.)
        p.uv1 = p.uv1_data.clone();
        let mut raw = Vec::with_capacity(p.uv1_nbytes);
        for v in &p.uv1_data {
            raw.extend_from_slice(&v[0].to_le_bytes());
            raw.extend_from_slice(&v[1].to_le_bytes());
        }
        if raw.len() != p.uv1_nbytes {
            return invalid("uv1 payload size mismatch");
        }
        binchunk[p.uv1_start..p.uv1_start + p.uv1_nbytes].copy_from_slice(&raw);
    }

    // ---- 2. packed ----
    let mut packed = vec![0.0f64; P * P * 4];
    for px in packed.chunks_exact_mut(4) {
        px[0] = 1.0;
        px[1] = 0.30;
        px[2] = 0.0;
    }
    let hair = prims
        .iter()
        .find(|p| p.mesh == "Solenne_Hair")
        .ok_or_else(|| AlbedoError::Invalid("Solenne_Hair prim missing".into()))?;
    let hz = (
        hair.pos.iter().map(|p| p[1]).fold(f64::MAX, f64::min),
        hair.pos.iter().map(|p| p[1]).fold(f64::MIN, f64::max),
    );
    struct TriJob {
        mid: i64,
        mesh: String,
        lab: String,
        prim: usize,
        tri: [i64; 3],
        vals: [f64; 3],
    }
    let mut all_tris: Vec<TriJob> = Vec::new();
    for (pi, p) in prims.iter().enumerate() {
        for tri in p.idx.chunks_exact(3) {
            let t = [tri[0], tri[1], tri[2]];
            let lab = tri_zone(p, &t);
            let (mid, vals) = zone_class(&lab);
            all_tris.push(TriJob {
                mid,
                mesh: p.mesh.clone(),
                lab,
                prim: pi,
                tri: t,
                vals,
            });
        }
    }
    all_tris.sort_by(|a, b| {
        a.mid
            .cmp(&b.mid)
            .then_with(|| a.mesh.cmp(&b.mesh))
            .then_with(|| a.lab.cmp(&b.lab))
    });
    for job in &all_tris {
        let p = &prims[job.prim];
        let (ao0, sp, mt) = (job.vals[0], job.vals[1], job.vals[2]);
        let mid = job.mid;
        let uv1_tri: [[f32; 2]; 3] = [
            p.uv1[job.tri[0] as usize],
            p.uv1[job.tri[1] as usize],
            p.uv1[job.tri[2] as usize],
        ];
        let uv1d_tri: [[f32; 2]; 3] = [
            p.uv1_data[job.tri[0] as usize],
            p.uv1_data[job.tri[1] as usize],
            p.uv1_data[job.tri[2] as usize],
        ];
        let pos_tri: [[f64; 3]; 3] = [
            p.pos[job.tri[0] as usize],
            p.pos[job.tri[1] as usize],
            p.pos[job.tri[2] as usize],
        ];
        let is_hair = job.lab == "Hair";
        let ao_ref = &ao;
        let fnc = move |ws: &[[f64; 3]]| -> Vec<[f64; 4]> {
            let pts: Vec<[f64; 2]> = ws
                .iter()
                .map(|w| {
                    [
                        (0..3).map(|k| w[k] * f64::from(uv1_tri[k][0])).sum(),
                        (0..3).map(|k| w[k] * f64::from(uv1_tri[k][1])).sum(),
                    ]
                })
                .collect();
            let ao_s = sample_ao(ao_ref, aw, ah, &pts);
            ws.iter()
                .enumerate()
                .map(|(i, w)| {
                    let mut r = ao0 * ao_s[i];
                    if is_hair {
                        let z: f64 = (0..3).map(|k| w[k] * pos_tri[k][1]).sum();
                        let t = ((z - hz.0) / (hz.1 - hz.0).max(1e-9)).clamp(0.0, 1.0);
                        r *= 0.88 + 0.12 * (1.0 - t);
                    }
                    [r, sp, mt, mid as f64 / 15.0]
                })
                .collect()
        };
        paint(&mut packed, &uv1d_tri, &fnc);
    }
    let r_mean = crate::np_mean(
        &packed
            .chunks_exact(4)
            .filter(|px| px[3] >= 0.0)
            .map(|px| px[0])
            .collect::<Vec<_>>(),
    );
    w(
        format!(
            "packed painted; R mean over painted: {}",
            py_float(round4(r_mean))
        ),
        out,
    )?;

    // ---- 3. face SDF ----
    let mut sdf = vec![0.0f64; P * P * 4];
    for px in sdf.chunks_exact_mut(4) {
        px[0] = 0.485;
    }
    let b = &prims[body_idx];
    let mut face_tris: Vec<[i64; 3]> = Vec::new();
    let mut face_pts: Vec<[f64; 3]> = Vec::new();
    for tri in b.idx.chunks_exact(3) {
        let t = [tri[0], tri[1], tri[2]];
        if tri_zone(b, &t) == "SkinFace" {
            face_tris.push(t);
            let mut c = [0.0; 3];
            for k in 0..3 {
                c[k] =
                    (b.pos[t[0] as usize][k] + b.pos[t[1] as usize][k] + b.pos[t[2] as usize][k])
                        / 3.0;
            }
            face_pts.push(c);
        }
    }
    let fc = [
        crate::np_mean(&face_pts.iter().map(|p| p[0]).collect::<Vec<_>>()),
        crate::np_mean(&face_pts.iter().map(|p| p[1]).collect::<Vec<_>>()),
        crate::np_mean(&face_pts.iter().map(|p| p[2]).collect::<Vec<_>>()),
    ];
    let fc_r: Vec<f64> = fc.iter().map(|&v| round4(v)).collect();
    w(
        format!(
            "face centre: {} face tris: {}",
            np_str_f64(&fc_r),
            face_tris.len()
        ),
        out,
    )?;
    for t in &face_tris {
        let pos_tri: [[f64; 3]; 3] = [
            b.pos[t[0] as usize],
            b.pos[t[1] as usize],
            b.pos[t[2] as usize],
        ];
        let uv0_tri: [[f32; 2]; 3] = [
            b.uv0[t[0] as usize],
            b.uv0[t[1] as usize],
            b.uv0[t[2] as usize],
        ];
        let fnc = |ws: &[[f64; 3]]| -> Vec<[f64; 4]> {
            ws.iter()
                .map(|w| {
                    let p3: [f64; 3] = [
                        (0..3).map(|k| w[k] * pos_tri[k][0]).sum(),
                        (0..3).map(|k| w[k] * pos_tri[k][1]).sum(),
                        (0..3).map(|k| w[k] * pos_tri[k][2]).sum(),
                    ];
                    let theta = (p3[0] - fc[0]).atan2(-(p3[2] - fc[2]));
                    let r = (0.485 + 0.36 * (theta - 0.6).cos()).clamp(0.05, 0.92);
                    [r, 0.0, 0.0, 0.0]
                })
                .collect()
        };
        paint(&mut sdf, &uv0_tri, &fnc);
    }
    w("sdf painted".into(), out)?;

    // ---- 4. ramp + sphere ----
    let ramp_classes: BTreeMap<i64, (f64, [f64; 3])> = [
        (0, (0.46, [1.00, 0.93, 0.90])),
        (1, (0.50, [1.00, 0.94, 0.91])),
        (2, (0.34, [1.00, 0.93, 0.92])),
        (3, (0.44, [1.00, 0.96, 0.94])),
        (4, (0.50, [1.00, 0.98, 0.92])),
        (5, (0.62, [1.0, 1.0, 1.0])),
        (6, (0.55, [1.0, 1.0, 1.0])),
        (7, (0.55, [1.0, 1.0, 1.0])),
        (8, (0.42, [1.00, 0.92, 0.90])),
        (11, (0.50, [1.0, 1.0, 1.0])),
    ]
    .into_iter()
    .collect();
    let (w2, h2) = (256usize, 32usize);
    let mut ramp = vec![0.0f64; h2 * w2 * 4];
    for px in ramp.chunks_exact_mut(4) {
        px[3] = 1.0;
    }
    for mid in 0..16i64 {
        let (s, tint) = ramp_classes
            .get(&mid)
            .copied()
            .unwrap_or((0.50, [1.0, 1.0, 1.0]));
        for col in 0..w2 {
            let uu = (col as f64 + 0.5) / w2 as f64;
            let mut step = ((uu - 0.44) / 0.12).clamp(0.0, 1.0);
            step = step * step * (3.0 - 2.0 * step);
            let val = s + (1.0 - s) * step;
            for ch in 0..3 {
                ramp[(mid as usize * w2 + col) * 4 + ch] = val * tint[ch];
                let f = [0.88, 0.94, 1.08][ch];
                ramp[((mid + 16) as usize * w2 + col) * 4 + ch] =
                    (val * tint[ch] * f).clamp(0.0, 1.0);
            }
        }
    }
    let s256 = 256usize;
    let mut sphere = vec![0.0f64; s256 * s256 * 4];
    for row in 0..s256 {
        let vv = (row as f64 + 0.5) / s256 as f64;
        let band = 0.18 + 0.82 * (-(((vv - 0.60) / 0.10).powi(2))).exp();
        for col in 0..s256 {
            let o = (row * s256 + col) * 4;
            sphere[o] = band;
            sphere[o + 1] = band;
            sphere[o + 2] = band;
            sphere[o + 3] = 1.0;
        }
    }

    // ---- write sidecars ----
    let write_sidecar = |name: &str, arr: &[f64], wdt: usize, hgt: usize| -> Result<Value> {
        let raw: Vec<u8> = arr
            .iter()
            .map(|&v| crate::py_round_i64(v.clamp(0.0, 1.0) * 255.0) as u8)
            .collect();
        let rp = outdir.join(format!("{name}.rgba"));
        std::fs::write(&rp, &raw).map_err(|e| crate::io(&rp, &e))?;
        // PNG twin: vertical flip of the raw image
        let mut flipped = vec![0u8; raw.len()];
        let row_bytes = wdt * 4;
        for r in 0..hgt {
            flipped[r * row_bytes..(r + 1) * row_bytes]
                .copy_from_slice(&raw[(hgt - 1 - r) * row_bytes..(hgt - r) * row_bytes]);
        }
        let png = glb::encode_png_rgba(wdt, hgt, &flipped)?;
        let pp = outdir.join(format!("{name}.png"));
        std::fs::write(&pp, png).map_err(|e| crate::io(&pp, &e))?;
        Ok(json!({"file": format!("{name}.rgba"), "height": hgt,
                  "png": format!("{name}.png"), "width": wdt}))
    };
    let mut textures = Map::new();
    textures.insert("packed".into(), write_sidecar("packed", &packed, P, P)?);
    textures.insert("face_sdf".into(), write_sidecar("face_sdf", &sdf, P, P)?);
    textures.insert("ramp".into(), write_sidecar("ramp", &ramp, w2, h2)?);
    textures.insert(
        "sphere".into(),
        write_sidecar("sphere", &sphere, s256, s256)?,
    );

    // ---- bundle GLB ----
    let mut out_doc = doc.clone();
    if let Some(mats) = out_doc["materials"].as_array_mut() {
        for m in mats.iter_mut() {
            if let Some(o) = m.as_object_mut() {
                o.remove("occlusionTexture");
            }
        }
    }
    {
        let o = out_doc
            .as_object_mut()
            .ok_or_else(|| AlbedoError::Invalid("doc not object".into()))?;
        o.insert("images".into(), json!([]));
        o.insert("textures".into(), json!([]));
        o.insert("samplers".into(), json!([]));
    }
    let out_bytes = glb::write_glb(&out_doc, &binchunk);
    let glb_path = outdir.join("solenne_bundle.glb");
    std::fs::write(&glb_path, &out_bytes).map_err(|e| crate::io(&glb_path, &e))?;
    let glb_sha = format!("{:x}", Sha256::digest(&out_bytes));
    w(format!("bundle GLB sha256: {glb_sha}"), out)?;

    // ---- head fwd/right ----
    let head_joint_node = skin["joints"][head_pos_in_joints].as_u64().unwrap_or(0) as usize;
    let rw = world_m(head_joint_node);
    let mut r3 = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r3[i][j] = rw[i][j];
        }
    }
    for j in 0..3 {
        let norm = (0..3).map(|i| r3[i][j] * r3[i][j]).sum::<f64>().sqrt();
        for row in &mut r3 {
            row[j] /= norm;
        }
    }
    // R.T @ v as a true matmul (summed products): numpy's summation
    // turns the -0.0 of a lone negated zero into +0.0 (-0.0 + 0.0),
    // which a direct row negation would preserve.
    let fwd: Vec<f64> = (0..3)
        .map(|i| round4(r3[0][i] * 0.0 + r3[1][i] * 0.0 + r3[2][i] * 1.0))
        .collect();
    let right: Vec<f64> = (0..3)
        .map(|i| round4(-r3[0][i] + r3[1][i] * 0.0 + r3[2][i] * 0.0))
        .collect();
    let manifest = json!({
        "camera_gltf": {"eye": [0.35, 1.05, 2.75], "target": [0, 0.86, 0], "up": [0, 1, 0]},
        "glb": "solenne_bundle.glb",
        "head": {"forward_local": fwd, "joint_index": head_pos_in_joints, "right_local": right},
        "lights": {
            "fill_energy": 0.35,
            "fill_to_light_gltf": [-0.6016, 0.3825, 0.7013],
            "sun_energy": 1.15,
            "sun_left_to_light_gltf": [-0.453, 0.423, 0.785],
            "sun_profile_to_light_gltf": [0.906, 0.423, 0.0],
            "sun_to_light_gltf": [0.453, 0.423, 0.785],
            "world": [0.055, 0.055, 0.065]
        },
        "render": {"height": 800, "width": 640},
        "source_glb": src_p.display().to_string(),
        "source_glb_sha256": src_sha,
        "bundle_glb_sha256": glb_sha,
        "textures": Value::Object(textures),
    });
    let mpath = outdir.join("manifest.json");
    std::fs::write(&mpath, pyjson::dumps_indent(&manifest, 1, true))
        .map_err(|e| crate::io(&mpath, &e))?;
    let fmt_list = |v: &[f64]| -> String {
        format!(
            "[{}]",
            v.iter()
                .map(|&x| py_float(x))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    w(
        format!(
            "manifest written; head fwd {} right {}",
            fmt_list(&fwd),
            fmt_list(&right)
        ),
        out,
    )?;
    Ok(())
}
