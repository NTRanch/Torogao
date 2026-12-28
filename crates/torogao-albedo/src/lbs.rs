//! Port of `lbs_pose.py`: bake a named pose (joint euler rotations
//! plus morph key weights) into a GLB's POSITION accessors via
//! linear blend skinning, faithfully including the original's
//! accessor semantics (sparse morph support; JOINTS/WEIGHTS are read
//! raw, without glTF normalisation, exactly as the original does).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use serde_json::{Value, json};

use crate::glb::{self, Glb};
use crate::{AlbedoError, Result, invalid};

type Mat4 = [[f64; 4]; 4];

fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn quat_mat(q: [f64; 4]) -> [[f64; 3]; 3] {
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

fn euler_quat(x: f64, y: f64, z: f64) -> [f64; 4] {
    let qx = [(x / 2.0).sin(), 0.0, 0.0, (x / 2.0).cos()];
    let qy = [0.0, (y / 2.0).sin(), 0.0, (y / 2.0).cos()];
    let qz = [0.0, 0.0, (z / 2.0).sin(), (z / 2.0).cos()];
    quat_mul(quat_mul(qx, qy), qz)
}

fn node_local(n: &Value) -> (Mat4, [f64; 4], [f64; 3], [f64; 3]) {
    let t = arr3(n.get("translation"), 0.0);
    let q = n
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
    let s = arr3(n.get("scale"), 1.0);
    (compose(q, s, t), q, t, s)
}

fn arr3(v: Option<&Value>, dflt: f64) -> [f64; 3] {
    match v.and_then(Value::as_array) {
        Some(a) => [
            a.first().and_then(Value::as_f64).unwrap_or(dflt),
            a.get(1).and_then(Value::as_f64).unwrap_or(dflt),
            a.get(2).and_then(Value::as_f64).unwrap_or(dflt),
        ],
        None => [dflt; 3],
    }
}

fn compose(q: [f64; 4], s: [f64; 3], t: [f64; 3]) -> Mat4 {
    let r = quat_mat(q);
    let mut m = [[0.0; 4]; 4];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = r[i][j] * s[j];
        }
        m[i][3] = t[i];
    }
    m[3][3] = 1.0;
    m
}

/// Length-4 dot product as an FMA chain: numpy's dgemm accumulates
/// with fused multiply-adds, and the f64 accessor min/max the original
/// writes expose the difference (plain mul+add sums land 1 ulp off on
/// boundary vertices; verified against lbs_pose.py ground truth).
fn dot4(a: [f64; 4], b: [f64; 4]) -> f64 {
    a[3].mul_add(b[3], a[2].mul_add(b[2], a[1].mul_add(b[1], a[0] * b[0])))
}

fn mat4_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] = dot4(a[i], [b[0][j], b[1][j], b[2][j], b[3][j]]);
        }
    }
    out
}

fn raw_values(
    doc: &Value,
    bin: &[u8],
    sub: &Value,
    count: usize,
    nc: usize,
    fallback_ct: u64,
) -> Result<Vec<Vec<f64>>> {
    let ct = sub["componentType"].as_u64().unwrap_or(fallback_ct);
    let sz = glb::component_size(ct)
        .ok_or_else(|| AlbedoError::Invalid("sparse componentType".into()))?;
    let bvi = sub["bufferView"]
        .as_u64()
        .ok_or_else(|| AlbedoError::Invalid("sparse bufferView missing".into()))?
        as usize;
    let bv = &doc["bufferViews"][bvi];
    let start = bv["byteOffset"].as_u64().unwrap_or(0) as usize
        + sub["byteOffset"].as_u64().unwrap_or(0) as usize;
    let mut out = Vec::with_capacity(count);
    for r in 0..count {
        let mut row = Vec::with_capacity(nc);
        for c in 0..nc {
            let off = start + (r * nc + c) * sz;
            row.push(match ct {
                5126 => f64::from(f32::from_le_bytes(bin[off..off + 4].try_into().unwrap())),
                5123 => f64::from(u16::from_le_bytes(bin[off..off + 2].try_into().unwrap())),
                5125 => f64::from(u32::from_le_bytes(bin[off..off + 4].try_into().unwrap())),
                _ => f64::from(bin[off]),
            });
        }
        out.push(row);
    }
    Ok(out)
}

/// The Python `acc_data`, including its sparse branch.
pub fn acc_data(doc: &Value, bin: &[u8], ai: usize) -> Result<Vec<Vec<f64>>> {
    let a = &doc["accessors"][ai];
    if a.is_null() {
        return invalid(format!("accessor {ai} out of range"));
    }
    let nc = glb::type_components(a["type"].as_str().unwrap_or(""))
        .ok_or_else(|| AlbedoError::Invalid("accessor type".into()))?;
    let count = a["count"].as_u64().unwrap_or(0) as usize;
    if let Some(sp) = a.get("sparse") {
        let act = a["componentType"].as_u64().unwrap_or(0);
        let scount = sp["count"].as_u64().unwrap_or(0) as usize;
        let idx_rows = raw_values(doc, bin, &sp["indices"], scount, 1, act)?;
        let val_rows = raw_values(doc, bin, &sp["values"], scount, nc, act)?;
        let mut out = vec![vec![0.0; nc]; count];
        for (k, irow) in idx_rows.iter().enumerate() {
            out[irow[0] as usize] = val_rows[k].clone();
        }
        return Ok(out);
    }
    glb::acc_f64(doc, bin, ai)
}

fn poses() -> BTreeMap<&'static str, BTreeMap<&'static str, [f64; 3]>> {
    let mut m: BTreeMap<&'static str, BTreeMap<&'static str, [f64; 3]>> = BTreeMap::new();
    m.insert("none", BTreeMap::new());
    m.insert(
        "idle",
        [
            ("mixamorig:Head", [2.0, 0.0, 4.0]),
            ("mixamorig:Spine", [1.0, 0.0, 1.0]),
            ("mixamorig:LeftArm", [0.0, 0.0, 4.0]),
            ("mixamorig:RightArm", [0.0, 0.0, -4.0]),
        ]
        .into_iter()
        .collect(),
    );
    m.insert(
        "action",
        [
            ("mixamorig:RightArm", [0.0, 0.0, -155.0]),
            ("mixamorig:RightForeArm", [0.0, 0.0, -25.0]),
            ("mixamorig:RightHand", [0.0, 0.0, -15.0]),
            ("mixamorig:Head", [-3.0, 0.0, -3.0]),
            ("mixamorig:Spine1", [0.0, 0.0, -2.0]),
            ("mixamorig:LeftArm", [0.0, 0.0, 10.0]),
        ]
        .into_iter()
        .collect(),
    );
    m
}

fn keys() -> BTreeMap<&'static str, BTreeMap<&'static str, f64>> {
    let mut m: BTreeMap<&'static str, BTreeMap<&'static str, f64>> = BTreeMap::new();
    m.insert("none", BTreeMap::new());
    m.insert(
        "idle",
        [
            ("Fac_Mth_Smile", 0.55),
            ("Fac_Eye_HalfClose", 0.25),
            ("Fac_Ebr_Relax", 0.5),
        ]
        .into_iter()
        .collect(),
    );
    m.insert(
        "action",
        [
            ("Fac_Mth_Laugh", 0.7),
            ("Fac_Eye_SmileClose", 0.6),
            ("Fac_Ebr_Up", 0.4),
        ]
        .into_iter()
        .collect(),
    );
    m
}

/// Port of `lbs_pose.py` (module-level script).
pub fn lbs_run(src_p: &Path, out_p: &Path, pose: &str, out: &mut dyn Write) -> Result<()> {
    let all_poses = poses();
    let all_keys = keys();
    let prot = all_poses
        .get(pose)
        .ok_or_else(|| AlbedoError::Invalid(format!("unknown pose {pose} (Python KeyError)")))?;
    let pkeys = &all_keys[pose];
    let Glb { doc, bin } = glb::load_glb(src_p)?;
    let mut bin = bin;
    let nodes = doc["nodes"]
        .as_array()
        .ok_or_else(|| AlbedoError::Invalid("nodes missing".into()))?
        .clone();
    let mut parent: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if let Some(ch) = n.get("children").and_then(Value::as_array) {
            for c in ch {
                if let Some(ci) = c.as_u64() {
                    parent.insert(ci as usize, i);
                }
            }
        }
    }
    fn globals(
        nodes: &[Value],
        parent: &BTreeMap<usize, usize>,
        extra: Option<&BTreeMap<&'static str, [f64; 3]>>,
    ) -> Vec<Mat4> {
        fn comp(
            i: usize,
            nodes: &[Value],
            parent: &BTreeMap<usize, usize>,
            extra: Option<&BTreeMap<&'static str, [f64; 3]>>,
            g: &mut Vec<Option<Mat4>>,
        ) -> Mat4 {
            if let Some(m) = g[i] {
                return m;
            }
            let n = &nodes[i];
            let (mut m, q, t, s) = node_local(n);
            if let Some(ex) = extra {
                if let Some(name) = n["name"].as_str() {
                    if let Some(deg) = ex.get(name) {
                        let dq = euler_quat(
                            deg[0].to_radians(),
                            deg[1].to_radians(),
                            deg[2].to_radians(),
                        );
                        let q2 = quat_mul(q, dq);
                        m = compose(q2, s, t);
                    }
                }
            }
            if let Some(&p) = parent.get(&i) {
                let pm = comp(p, nodes, parent, extra, g);
                m = mat4_mul(&pm, &m);
            }
            g[i] = Some(m);
            m
        }
        let mut g: Vec<Option<Mat4>> = vec![None; nodes.len()];
        for i in 0..nodes.len() {
            comp(i, nodes, parent, extra, &mut g);
        }
        g.into_iter().map(|m| m.unwrap()).collect()
    }
    let gp = globals(&nodes, &parent, Some(prot));
    let skin = &doc["skins"][0];
    let joints: Vec<usize> = skin["joints"]
        .as_array()
        .map(|js| {
            js.iter()
                .map(|j| j.as_u64().unwrap_or(0) as usize)
                .collect()
        })
        .unwrap_or_default();
    let ibm_ai = skin["inverseBindMatrices"]
        .as_u64()
        .ok_or_else(|| AlbedoError::Invalid("inverseBindMatrices missing".into()))?
        as usize;
    let ibm_raw = acc_data(&doc, &bin, ibm_ai)?;
    // reshape(-1,4,4).transpose(0,2,1): ibm[k][a][b] = raw[k][b*4+a]
    let ibms: Vec<Mat4> = ibm_raw
        .iter()
        .map(|row| {
            let mut m = [[0.0; 4]; 4];
            for a in 0..4 {
                for b in 0..4 {
                    m[a][b] = row[b * 4 + a];
                }
            }
            m
        })
        .collect();
    let skin_mats: Vec<Mat4> = joints
        .iter()
        .enumerate()
        .map(|(k, &ji)| mat4_mul(&gp[ji], &ibms[k]))
        .collect();

    let mut out_doc = doc.clone();
    let meshes = doc["meshes"]
        .as_array()
        .ok_or_else(|| AlbedoError::Invalid("meshes missing".into()))?
        .clone();
    for (mi, m) in meshes.iter().enumerate() {
        let names: Vec<String> = m
            .get("extras")
            .and_then(|e| e.get("targetNames"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default();
        for prim in m["primitives"].as_array().cloned().unwrap_or_default() {
            let attrs = &prim["attributes"];
            let pos_ai = attrs["POSITION"]
                .as_u64()
                .ok_or_else(|| AlbedoError::Invalid("POSITION missing".into()))?
                as usize;
            let mut pos = acc_data(&doc, &bin, pos_ai)?;
            if let Some(targets) = prim.get("targets").and_then(Value::as_array) {
                for (ti, tgt) in targets.iter().enumerate() {
                    let nm = names.get(ti);
                    if let Some(nm) = nm {
                        if let Some(&kw) = pkeys.get(nm.as_str()) {
                            if kw != 0.0 {
                                let tai = tgt["POSITION"].as_u64().ok_or_else(|| {
                                    AlbedoError::Invalid("target POSITION missing".into())
                                })? as usize;
                                let delta = acc_data(&doc, &bin, tai)?;
                                for (r, d) in pos.iter_mut().zip(delta.iter()) {
                                    for c in 0..3 {
                                        r[c] += kw * d[c];
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if attrs.get("JOINTS_0").is_some() && attrs.get("WEIGHTS_0").is_some() {
                let jj = acc_data(&doc, &bin, attrs["JOINTS_0"].as_u64().unwrap_or(0) as usize)?;
                let ww = acc_data(
                    &doc,
                    &bin,
                    attrs["WEIGHTS_0"].as_u64().unwrap_or(0) as usize,
                )?;
                let mut unique_js: Vec<i64> = jj
                    .iter()
                    .flat_map(|r| r.iter().map(|&v| v as i64))
                    .collect();
                unique_js.sort();
                unique_js.dedup();
                let mut skinned = vec![vec![0.0; 3]; pos.len()];
                for ji in unique_js {
                    let sm = &skin_mats[ji as usize];
                    for vi in 0..pos.len() {
                        let mut wsel = 0.0f64;
                        for c in 0..4 {
                            if jj[vi][c] as i64 == ji {
                                wsel += ww[vi][c];
                            }
                        }
                        if wsel > 0.0 {
                            let ph = [pos[vi][0], pos[vi][1], pos[vi][2], 1.0];
                            for c in 0..3 {
                                let v = dot4(ph, sm[c]);
                                skinned[vi][c] += wsel * v;
                            }
                        }
                    }
                }
                pos = skinned;
            }
            // write back into the BIN chunk + refresh min/max
            let a = &doc["accessors"][pos_ai];
            let bvi = a["bufferView"]
                .as_u64()
                .ok_or_else(|| AlbedoError::Invalid("POSITION bufferView missing".into()))?
                as usize;
            let start = doc["bufferViews"][bvi]["byteOffset"].as_u64().unwrap_or(0) as usize
                + a["byteOffset"].as_u64().unwrap_or(0) as usize;
            let mut bytes = Vec::with_capacity(pos.len() * 12);
            for r in &pos {
                for &comp in r {
                    bytes.extend_from_slice(&(comp as f32).to_le_bytes());
                }
            }
            if start + bytes.len() > bin.len() {
                return invalid("POSITION writeback overruns bin");
            }
            bin[start..start + bytes.len()].copy_from_slice(&bytes);
            let mut mn = [f64::MAX; 3];
            let mut mx = [f64::MIN; 3];
            for r in &pos {
                for c in 0..3 {
                    mn[c] = mn[c].min(r[c]);
                    mx[c] = mx[c].max(r[c]);
                }
            }
            let acc = &mut out_doc["accessors"][pos_ai];
            acc.as_object_mut()
                .ok_or_else(|| AlbedoError::Invalid("accessor not object".into()))?
                .insert("min".into(), json!(mn));
            out_doc["accessors"][pos_ai]
                .as_object_mut()
                .unwrap()
                .insert("max".into(), json!(mx));
            let _ = mi;
        }
    }
    let res = glb::write_glb(&out_doc, &bin);
    std::fs::write(out_p, &res).map_err(|e| crate::io(out_p, &e))?;
    writeln!(out, "LBS-OK {} {}", pose, out_p.display())
        .map_err(|e| AlbedoError::Invalid(e.to_string()))?;
    Ok(())
}
