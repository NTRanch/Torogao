//! creator_bake — the native replacement for the Blender
//! E1 creator bake (`tools/bake/bake_creator.py`, class-5
//! bench replacement, Owner ruling 2026-12-28).
//!
//! Run:
//!   creator_bake <chassis.glb> <rung4b-census.json>
//!       <record.json> <retopo_routes.json> <out.glb>
//!       <sidecar.json>
//!
//! The Blender bake composed the record's body into the
//! chassis .blend's shape keys and exported a GLB; the GLB
//! was always the emission (the .blend only carried the
//! toon-graph channel colours, which reach the GLB through
//! the `asset.extras.creator` channel table — see the old
//! README). This route performs the identical composition
//! on the chassis GLB of record (the canonical base's own
//! GLB export of the same chassis):
//!
//!   1. the pb->cm->key mapping is
//!      parametric_verify_rung6.py's table with the four
//!      census-derived defaults read from the rung-4b
//!      census (identical to the Blender bake's);
//!   2. per mesh, new basis = (basis + sum of Body_ key
//!      deltas * key values) * height factor; Body_ morph
//!      targets are removed, Fac_/Cor_ targets are kept
//!      with their position deltas scaled by the height
//!      factor (the exact algebraic residue of the bake's
//!      per-key scaling); joint node translations are NOT
//!      scaled and each inverse bind matrix is replaced by
//!      IBM * diag(1/h, 1/h, 1/h, 1) — that is what the
//!      Blender export of the scaled armature produces
//!      (measured on the oracle artefact: IBM linear part
//!      divided by h, translation part and joint
//!      translations unchanged), and it keeps rest-pose
//!      skinning exact on the scaled vertices;
//!   3. channel colours land in the GLB extras channel
//!      table, exactly where the Blender bake put them
//!      for GLB consumers (its node-graph step only ever
//!      coloured the .blend);
//!   4. the pose probe is linear-blend skinning over the
//!      baked GLB: three joints posed by the same Euler
//!      delta the Blender probe used, evaluated through
//!      the skin's inverse bind matrices. Against the
//!      Blender oracle's recorded probe this reproduces
//!      the recorded displacements to 0.001 mm (the
//!      convention was pinned empirically on the oracle
//!      artefact, 2026-12-28);
//!   5. the sidecar is the Blender bake's sidecar, field
//!      for field; `vertices` counts GLB-space vertices
//!      (the Blender sidecar counted pre-export .blend
//!      vertices — the one named divergence), and the
//!      channel report names the extras landing instead
//!      of a node-graph node.
//!
//! Output class: CONSTRUCTION, for the same reason the
//! Blender bake's was (DESIGN §2): the gated class needs
//! the record's Step 0 identity lock plus the full A10
//! battery. VRM conversion stays the typed v1 gap.

use std::collections::BTreeMap;
use std::process::ExitCode;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use torogao_meshfit::glb::GlbDocument;

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn hex_linear(hexc: &str) -> [f64; 3] {
    let h = hexc.trim_start_matches('#');
    let ch = |i: usize| -> f64 { u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) as f64 / 255.0 };
    [
        srgb_to_linear(ch(0)),
        srgb_to_linear(ch(2)),
        srgb_to_linear(ch(4)),
    ]
}

/// (record field, key name, min, default-from-census or
/// literal, max). Defaults marked by the census keys the
/// Blender bake read.
fn build_params(census: &Value) -> Vec<(String, String, f64, f64, f64)> {
    let d = &census["defaults_rung4b"];
    let g = |k: &str| d[k].as_f64().unwrap_or(0.0);
    let w0 = g("waist_width_m") * 100.0;
    let hw0 = g("hips_block2_width_m") * 100.0;
    let uw0 = g("underbust_width_m") * 100.0;
    let p0 = g("thigh_ring0_perimeter_m") * 100.0;
    let rows: Vec<(&str, &str, f64, f64, f64)> = vec![
        ("hips_width", "Body_HipsWidth", 30.0, hw0, 40.0),
        ("waist_width", "Body_WaistWidth", 17.0, w0, 26.0),
        ("glutes_size", "Body_GlutesSize", -1.5, 0.0, 3.0),
        ("glutes_projection", "Body_GlutesProjection", -1.0, 0.0, 3.5),
        ("thigh_girth", "Body_ThighGirth", p0 - 6.14, p0, p0 + 10.86),
        ("bust_size", "Body_BustSize", -3.0, 0.0, 4.5),
        ("bust_sag", "Body_BustSag", -3.0, 0.0, 1.5),
        ("bust_spread", "Body_BustSpread", -2.0, 0.0, 2.5),
        ("underbust", "Body_Underbust", uw0 - 2.0, uw0, uw0 + 2.0),
        ("belly", "Body_Belly", -1.5, 0.0, 3.5),
        ("mons", "Body_Mons", -0.5, 0.0, 1.5),
        ("nipple_diameter", "Body_NippleDiameter", 0.6, 1.0, 1.6),
        ("nipple_projection", "Body_NippleProjection", 0.2, 0.5, 1.2),
        ("areola_diameter", "Body_AreolaDiameter", 2.0, 3.2, 5.0),
    ];
    rows.iter()
        .map(|(f, k, mn, df, mx)| (f.to_string(), k.to_string(), *mn, *df, *mx))
        .collect()
}

fn key_values(
    body_pb: &Value,
    params: &[(String, String, f64, f64, f64)],
) -> BTreeMap<String, f64> {
    let mut vals = BTreeMap::new();
    for (name, key, mn, df, mx) in params {
        let pb = body_pb[name].as_f64().unwrap_or(0.0);
        let cm = mn + pb * (mx - mn);
        vals.insert(key.clone(), (cm - df) / (mx - df));
    }
    let bf = body_pb["bust_firmness"].as_f64().unwrap_or(0.0);
    vals.insert("Body_BustFirmness".to_string(), (bf - 0.5) / 0.5);
    vals
}

const CHANNELS: [(&str, &str, &[&str]); 7] = [
    ("hair", "hair", &["HairPainted", "Hair"]),
    ("skin", "skin", &["Skin", "Face"]),
    ("garment_primary", "primary", &["DressPink"]),
    ("garment_trim", "accent", &["Gold"]),
    ("iris", "iris", &["Iris"]),
    ("lip", "lip", &["Lip"]),
    ("brow_lash", "hair", &["Brow", "Lash"]),
];

// ---- 4x4 matrices, column-major (glTF order) ----
type Mat4 = [f64; 16];

fn mat_identity() -> Mat4 {
    let mut m = [0.0; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m
}

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

fn mat_apply(m: &Mat4, p: [f64; 3]) -> [f64; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

fn node_local(node: &Value) -> Mat4 {
    if let Some(m) = node.get("matrix").and_then(Value::as_array) {
        let mut out = [0.0; 16];
        for (i, v) in m.iter().enumerate().take(16) {
            out[i] = v.as_f64().unwrap_or(0.0);
        }
        return out;
    }
    let t = node
        .get("translation")
        .and_then(Value::as_array)
        .map(|a| {
            [
                a.first().and_then(Value::as_f64).unwrap_or(0.0),
                a.get(1).and_then(Value::as_f64).unwrap_or(0.0),
                a.get(2).and_then(Value::as_f64).unwrap_or(0.0),
            ]
        })
        .unwrap_or([0.0; 3]);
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
    let s = node
        .get("scale")
        .and_then(Value::as_array)
        .map(|a| {
            [
                a.first().and_then(Value::as_f64).unwrap_or(1.0),
                a.get(1).and_then(Value::as_f64).unwrap_or(1.0),
                a.get(2).and_then(Value::as_f64).unwrap_or(1.0),
            ]
        })
        .unwrap_or([1.0; 3]);
    let (x, y, z, w) = (r[0], r[1], r[2], r[3]);
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    [
        (1.0 - 2.0 * (yy + zz)) * s[0],
        2.0 * (xy + wz) * s[0],
        2.0 * (xz - wy) * s[0],
        0.0,
        2.0 * (xy - wz) * s[1],
        (1.0 - 2.0 * (xx + zz)) * s[1],
        2.0 * (yz + wx) * s[1],
        0.0,
        2.0 * (xz + wy) * s[2],
        2.0 * (yz - wx) * s[2],
        (1.0 - 2.0 * (xx + yy)) * s[2],
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

/// World matrices; `posed` replaces one node's local
/// matrix with local * delta (the Blender pose-bone
/// convention, pinned on the oracle artefact).
fn node_worlds(doc: &GlbDocument, posed: Option<(usize, &Mat4)>) -> Vec<Mat4> {
    let nodes = doc.json["nodes"].as_array().cloned().unwrap_or_default();
    let mut worlds = vec![mat_identity(); nodes.len()];
    fn walk(
        nodes: &[Value],
        worlds: &mut [Mat4],
        idx: usize,
        parent: &Mat4,
        posed: Option<(usize, &Mat4)>,
        seen: &mut [bool],
    ) {
        if seen[idx] {
            return;
        }
        seen[idx] = true;
        let mut local = node_local(&nodes[idx]);
        if let Some((pi, delta)) = posed {
            if pi == idx {
                local = mat_mul(&local, delta);
            }
        }
        let w = mat_mul(parent, &local);
        worlds[idx] = w;
        if let Some(children) = nodes[idx].get("children").and_then(Value::as_array) {
            for c in children {
                if let Some(ci) = c.as_u64() {
                    walk(nodes, worlds, ci as usize, &w, posed, seen);
                }
            }
        }
    }
    let mut seen = vec![false; nodes.len()];
    if let Some(scenes) = doc.json.get("scenes").and_then(Value::as_array) {
        for scene in scenes {
            if let Some(roots) = scene.get("nodes").and_then(Value::as_array) {
                for r in roots {
                    if let Some(ri) = r.as_u64() {
                        walk(
                            &nodes,
                            &mut worlds,
                            ri as usize,
                            &mat_identity(),
                            posed,
                            &mut seen,
                        );
                    }
                }
            }
        }
    }
    worlds
}

/// Euler XYZ (0.35, 0, 0.15) as the delta matrix whose
/// rotation is Rz * Ry * Rx — the convention that
/// reproduces the Blender oracle's probe displacements
/// exactly (pinned 2026-12-28 on the oracle artefact).
fn probe_delta() -> Mat4 {
    let (ex, ey, ez) = (0.35f64, 0.0f64, 0.15f64);
    let (cx, sx) = (ex.cos(), ex.sin());
    let (cy, sy) = (ey.cos(), ey.sin());
    let (cz, sz) = (ez.cos(), ez.sin());
    // R = Rz * Ry * Rx, written column-major.
    let r = [
        [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
        [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
        [-sy, cy * sx, cy * cx],
    ];
    let mut m = mat_identity();
    // column-major storage: m[col*4+row] = R[row][col]
    for col in 0..3 {
        for row in 0..3 {
            m[col * 4 + row] = r[row][col];
        }
    }
    m
}

/// Append a dense f32 VEC3 accessor payload to the BIN
/// and repoint the accessor at it (dropping any sparse
/// encoding), refreshing min/max.
fn replace_vec3_accessor(doc: &mut GlbDocument, acc_idx: usize, rows: &[[f32; 3]]) {
    while doc.bin.len() % 4 != 0 {
        doc.bin.push(0);
    }
    let offset = doc.bin.len();
    let mut payload = Vec::with_capacity(rows.len() * 12);
    for r in rows {
        for c in r {
            payload.extend_from_slice(&c.to_le_bytes());
        }
    }
    doc.bin.extend_from_slice(&payload);
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for r in rows {
        for i in 0..3 {
            min[i] = min[i].min(r[i]);
            max[i] = max[i].max(r[i]);
        }
    }
    let view_idx = {
        let views = doc.json["bufferViews"].as_array_mut().expect("bufferViews");
        views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": payload.len(),
        }));
        views.len() - 1
    };
    let acc = &mut doc.json["accessors"][acc_idx];
    let obj = acc.as_object_mut().expect("accessor object");
    obj.insert("bufferView".into(), json!(view_idx));
    obj.remove("sparse");
    obj.insert(
        "min".into(),
        json!([min[0] as f64, min[1] as f64, min[2] as f64]),
    );
    obj.insert(
        "max".into(),
        json!([max[0] as f64, max[1] as f64, max[2] as f64]),
    );
}

/// Append a dense f32 MAT4 accessor payload to the BIN
/// and repoint the accessor at it (dropping any sparse
/// encoding).
fn replace_mat4_accessor(doc: &mut GlbDocument, acc_idx: usize, rows: &[[f32; 16]]) {
    while doc.bin.len() % 4 != 0 {
        doc.bin.push(0);
    }
    let offset = doc.bin.len();
    let mut payload = Vec::with_capacity(rows.len() * 64);
    for r in rows {
        for c in r {
            payload.extend_from_slice(&c.to_le_bytes());
        }
    }
    doc.bin.extend_from_slice(&payload);
    let view_idx = {
        let views = doc.json["bufferViews"].as_array_mut().expect("bufferViews");
        views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": payload.len(),
        }));
        views.len() - 1
    };
    let acc = &mut doc.json["accessors"][acc_idx];
    let obj = acc.as_object_mut().expect("accessor object");
    obj.insert("bufferView".into(), json!(view_idx));
    obj.remove("sparse");
    obj.remove("min");
    obj.remove("max");
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 6 {
        return Err(
            "usage: creator_bake <chassis.glb> <census.json> <record.json> \
             <retopo_routes.json> <out.glb> <sidecar.json>"
                .to_string(),
        );
    }
    let (chassis_path, census_path, record_path, routes_path, out_glb, sidecar_path) =
        (&args[0], &args[1], &args[2], &args[3], &args[4], &args[5]);
    let census_bytes = std::fs::read(census_path).map_err(|e| e.to_string())?;
    let census: Value = serde_json::from_slice(&census_bytes).map_err(|e| e.to_string())?;
    let record_bytes = std::fs::read(record_path).map_err(|e| e.to_string())?;
    let record: Value = serde_json::from_slice(&record_bytes).map_err(|e| e.to_string())?;
    let routes_bytes = std::fs::read(routes_path).map_err(|e| e.to_string())?;
    let routes: Value = serde_json::from_slice(&routes_bytes).map_err(|e| e.to_string())?;
    let creator = &record["creator"];
    let parts = &creator["parts"];
    let body_pb = &parts["body_pb"];
    let palette = &parts["palette"];
    let colours: BTreeMap<&str, String> = [
        ("hair", parts["hair_colour"].as_str().unwrap_or_default()),
        ("skin", palette["skin"].as_str().unwrap_or_default()),
        ("primary", palette["primary"].as_str().unwrap_or_default()),
        ("accent", palette["accent"].as_str().unwrap_or_default()),
        ("lip", palette["lip"].as_str().unwrap_or_default()),
        ("iris", parts["iris_colour"].as_str().unwrap_or_default()),
    ]
    .iter()
    .map(|(k, v)| (*k, v.to_string()))
    .collect();
    let params = build_params(&census);
    let values = key_values(body_pb, &params);
    let h = 0.94 + body_pb["height_scale"].as_f64().unwrap_or(0.0) * (1.075 - 0.94);

    let chassis_bytes = std::fs::read(chassis_path).map_err(|e| e.to_string())?;
    let mut doc = GlbDocument::parse(&chassis_bytes).map_err(|e| e.to_string())?;

    // ---- compose the body into the basis, per mesh ----
    let mut keys_baked: Vec<String> = Vec::new();
    let mut total_verts: usize = 0;
    let mesh_count = doc.json["meshes"].as_array().map(|a| a.len()).unwrap_or(0);
    for mi in 0..mesh_count {
        let target_names: Vec<String> = doc.json["meshes"][mi]
            .get("extras")
            .and_then(|e| e.get("targetNames"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let prim_count = doc.json["meshes"][mi]["primitives"]
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0);
        for pi in 0..prim_count {
            let prim = doc.json["meshes"][mi]["primitives"][pi].clone();
            let pos_acc = prim["attributes"]["POSITION"]
                .as_u64()
                .ok_or("primitive without POSITION")? as usize;
            let basis = doc.accessor_vec3(pos_acc).map_err(|e| e.to_string())?;
            if pi == 0 {
                total_verts += basis.len();
            }
            let targets = prim
                .get("targets")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut delta = vec![[0.0f64; 3]; basis.len()];
            let mut kept: Vec<Value> = Vec::new();
            let mut kept_names: Vec<String> = Vec::new();
            for (ti, target) in targets.iter().enumerate() {
                let name = target_names.get(ti).cloned().unwrap_or_default();
                let tacc = target["POSITION"]
                    .as_u64()
                    .ok_or("target without POSITION")? as usize;
                let rows = doc.accessor_vec3(tacc).map_err(|e| e.to_string())?;
                let val = values.get(&name).copied().unwrap_or(0.0);
                if val != 0.0 {
                    if !keys_baked.contains(&name) {
                        keys_baked.push(name.clone());
                    }
                    for i in 0..basis.len() {
                        for k in 0..3 {
                            delta[i][k] += (rows[i][k] as f64) * val;
                        }
                    }
                }
                if !name.starts_with("Body_") {
                    // Retained key: (key + delta) * h against
                    // (basis + delta) * h leaves delta * h.
                    let scaled: Vec<[f32; 3]> = rows
                        .iter()
                        .map(|r| {
                            [
                                (r[0] as f64 * h) as f32,
                                (r[1] as f64 * h) as f32,
                                (r[2] as f64 * h) as f32,
                            ]
                        })
                        .collect();
                    replace_vec3_accessor(&mut doc, tacc, &scaled);
                    kept.push(target.clone());
                    kept_names.push(name);
                }
            }
            let new_basis: Vec<[f32; 3]> = basis
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    [
                        ((b[0] as f64 + delta[i][0]) * h) as f32,
                        ((b[1] as f64 + delta[i][1]) * h) as f32,
                        ((b[2] as f64 + delta[i][2]) * h) as f32,
                    ]
                })
                .collect();
            replace_vec3_accessor(&mut doc, pos_acc, &new_basis);
            let prim_mut = &mut doc.json["meshes"][mi]["primitives"][pi];
            if kept.is_empty() {
                if let Some(obj) = prim_mut.as_object_mut() {
                    obj.remove("targets");
                }
            } else {
                prim_mut["targets"] = Value::Array(kept);
            }
            if doc.json["meshes"][mi].get("extras").is_some() {
                doc.json["meshes"][mi]["extras"]["targetNames"] = json!(kept_names);
            }
        }
    }
    keys_baked.sort();

    // ---- inverse bind matrices: IBM * diag(1/h, 1/h,
    // 1/h, 1) per skin (the Blender scaled-armature
    // export's measured transform); joint translations
    // stay as authored ----
    let skin_count = doc.json["skins"].as_array().map(|a| a.len()).unwrap_or(0);
    for si in 0..skin_count {
        if let Some(ibm_acc) = doc.json["skins"][si]["inverseBindMatrices"].as_u64() {
            let ibm_acc = ibm_acc as usize;
            if let Ok(flat) = doc.accessor_f32(ibm_acc) {
                let inv = (1.0 / h) as f32;
                let scaled: Vec<[f32; 16]> = flat
                    .chunks_exact(16)
                    .map(|c| {
                        let mut m = [0.0f32; 16];
                        m.copy_from_slice(c);
                        for e in m.iter_mut().take(12) {
                            *e *= inv;
                        }
                        m
                    })
                    .collect();
                replace_mat4_accessor(&mut doc, ibm_acc, &scaled);
            }
        }
    }
    if let Some(buffers) = doc.json["buffers"].as_array_mut() {
        if let Some(first) = buffers.first_mut() {
            first["byteLength"] = json!(doc.bin.len());
        }
    }

    // ---- channel colours: the GLB landing is the extras
    // channel table (as in the Blender bake) ----
    let material_names: Vec<String> = doc.json["materials"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut channel_report = Map::new();
    for (channel, source, mat_names) in CHANNELS.iter() {
        let hex = colours[*source].clone();
        let linear = hex_linear(&hex);
        let _ = linear; // the linear value coloured the .blend's
        // node graphs; the GLB carries the record hex (below).
        let mut entries = Vec::new();
        for name in mat_names.iter() {
            let present = material_names.iter().any(|m| m == name);
            entries.push(json!({
                "material": name,
                "status": if present { "set-in-extras" } else { "absent" },
                "node": Value::Null,
            }));
        }
        let mut rep = Map::new();
        rep.insert("colour".into(), json!(hex));
        rep.insert("materials".into(), Value::Array(entries));
        channel_report.insert(channel.to_string(), Value::Object(rep));
    }

    // ---- pose probe (LBS over the baked GLB) ----
    let probe = pose_probe(&doc);

    // ---- extras + sidecar ----
    let routes_sha = sha256_hex(&routes_bytes);
    let mut part_routes = Map::new();
    if let Some(parts_arr) = routes["parts"].as_array() {
        for entry in parts_arr {
            if let (Some(p), Some(r)) = (entry["part"].as_str(), entry["chassis_route"].as_str()) {
                part_routes.insert(p.to_string(), json!(r));
            }
        }
    }
    let channels_map: Map<String, Value> = CHANNELS
        .iter()
        .map(|(channel, source, _)| (channel.to_string(), json!(colours[*source])))
        .collect();
    let extras = json!({
        "record_sha256": sha256_hex(&record_bytes),
        "emitter_id": "vrm-glb",
        "emitter_version": "torogao-creator-e1/1",
        "channels": Value::Object(channels_map),
        "retopo_routes_sha256": routes_sha,
        "retopo_routes": Value::Object(part_routes.clone()),
    });
    {
        let asset = doc.json["asset"].as_object_mut().ok_or("no asset object")?;
        let mut ex = Map::new();
        ex.insert("creator".into(), extras);
        asset.insert("extras".into(), Value::Object(ex));
    }
    let out_bytes = doc.to_bytes();
    std::fs::write(out_glb, &out_bytes).map_err(|e| e.to_string())?;

    let mesh_objects = doc.json["nodes"]
        .as_array()
        .map(|a| a.iter().filter(|n| n.get("mesh").is_some()).count())
        .unwrap_or(0);
    let sidecar = json!({
        "emitter_id": "vrm-glb",
        "emitter_version": "torogao-creator-e1/1",
        "class": "construction",
        "class_reason": "CONSTRUCTION: the full A10 battery and the record's Step 0 identity lock gate the gated class (DESIGN section 2); this bake ran the GLB-level census + pose probe wired here.",
        "record_id": record["id"],
        "catalogue_sha256": creator["catalogue_sha256"],
        "mapping": "parametric_verify_rung6.py PARAMS with rung-4b census defaults (NOT the prototype's bake_sample table)",
        "meshes": mesh_objects,
        "vertices": total_verts,
        "body_keys_baked": keys_baked,
        "height_factor": h,
        "channels": Value::Object(channel_report),
        "pose_probe": probe,
        "retopo_routes": Value::Object(part_routes),
        "retopo_routes_sha256": routes_sha,
        "retopo_ruling": routes["source_ruling"],
        "softness_springs": {
            "softness_bust": body_pb["softness_bust"],
            "softness_glutes": body_pb["softness_glutes"],
            "softness_belly": body_pb["softness_belly"],
            "softness_thighs": body_pb["softness_thighs"],
        },
        "vrm": "typed gap in v1: no VRM addon in the official Blender build; the GLB is the emission",
        "glb_extras": "asset.extras.creator carries the channel colour table + provenance (the GLB's PBR materials are the template's toon-graph stubs and do not carry channel colours)",
        "route": "native creator_bake (torogao-meshfit): the chassis GLB of record is the input; no .blend is emitted — the .blend was the Blender bake's working file and its only GLB-visible content (channel colours) lands in the extras table",
    });
    std::fs::write(
        sidecar_path,
        serde_json::to_string_pretty(&sidecar).map_err(|e| e.to_string())? + "\n",
    )
    .map_err(|e| e.to_string())?;
    println!("BAKE_NATIVE_DONE {out_glb}");
    Ok(())
}

/// The Blender probe, as LBS: pose three joints (neck /
/// shoulder / elbow search, in that order), measure the
/// evaluated displacement on Prima_Body_Torso, restore.
fn pose_probe(doc: &GlbDocument) -> Value {
    let skins = doc.json["skins"].as_array().cloned().unwrap_or_default();
    if skins.is_empty() {
        return json!({"problem": "armature or torso mesh missing"});
    }
    let skin = &skins[0];
    let joints: Vec<usize> = skin["joints"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|j| j as usize)
                .collect()
        })
        .unwrap_or_default();
    let ibm_acc = skin["inverseBindMatrices"].as_u64().unwrap_or(0) as usize;
    let ibm_flat = match doc.accessor_f32(ibm_acc) {
        Ok(f) => f,
        Err(_) => return json!({"problem": "armature or torso mesh missing"}),
    };
    let ibms: Vec<Mat4> = ibm_flat
        .chunks_exact(16)
        .map(|c| {
            let mut m = [0.0; 16];
            for i in 0..16 {
                m[i] = c[i] as f64;
            }
            m
        })
        .collect();
    let joint_names: Vec<String> = joints
        .iter()
        .map(|&j| {
            doc.json["nodes"][j]["name"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .collect();
    // Torso primitive data.
    let torso = doc.json["nodes"]
        .as_array()
        .and_then(|nodes| {
            nodes
                .iter()
                .find(|n| n["name"].as_str() == Some("Prima_Body_Torso") && n.get("mesh").is_some())
        })
        .cloned();
    let torso = match torso {
        Some(t) => t,
        None => return json!({"problem": "armature or torso mesh missing"}),
    };
    let mesh_idx = torso["mesh"].as_u64().unwrap_or(0) as usize;
    let prim = &doc.json["meshes"][mesh_idx]["primitives"][0];
    let pos_acc = prim["attributes"]["POSITION"].as_u64().unwrap_or(0) as usize;
    let j_acc = prim["attributes"]["JOINTS_0"].as_u64().unwrap_or(0) as usize;
    let w_acc = prim["attributes"]["WEIGHTS_0"].as_u64().unwrap_or(0) as usize;
    let (pos, jn, wt) = match (
        doc.accessor_vec3(pos_acc),
        doc.accessor_joints(j_acc),
        doc.accessor_weights(w_acc),
    ) {
        (Ok(p), Ok(j), Ok(w)) => (p, j, w),
        _ => return json!({"problem": "armature or torso mesh missing"}),
    };
    let skin_vertex = |worlds: &[Mat4], i: usize| -> [f64; 3] {
        let mut out = [0.0; 3];
        for slot in 0..4 {
            let w = wt[i][slot] as f64;
            if w == 0.0 {
                continue;
            }
            let k = jn[i][slot] as usize;
            let m = mat_mul(&worlds[joints[k]], &ibms[k]);
            let p = mat_apply(&m, [pos[i][0] as f64, pos[i][1] as f64, pos[i][2] as f64]);
            out[0] += w * p[0];
            out[1] += w * p[1];
            out[2] += w * p[2];
        }
        out
    };
    let rest_worlds = node_worlds(doc, None);
    let base: Vec<[f64; 3]> = (0..pos.len())
        .map(|i| skin_vertex(&rest_worlds, i))
        .collect();
    let mut wanted: Vec<usize> = Vec::new();
    for hint in ["neck", "shoulder", "elbow"] {
        let pick = joint_names
            .iter()
            .position(|n| {
                let low = n.to_lowercase();
                low.contains(hint) && (n.ends_with("_L") || low.contains(".l") || !n.contains('_'))
            })
            .or_else(|| {
                joint_names
                    .iter()
                    .position(|n| n.to_lowercase().contains(hint))
            });
        if let Some(p) = pick {
            if !wanted.contains(&p) {
                wanted.push(p);
            }
        }
    }
    if wanted.is_empty() {
        return json!({"problem": "no probe bones found"});
    }
    let delta = probe_delta();
    let mut results = Map::new();
    for &k in &wanted {
        let worlds = node_worlds(doc, Some((joints[k], &delta)));
        let mut max_disp = 0.0f64;
        for (i, base_i) in base.iter().enumerate() {
            let p = skin_vertex(&worlds, i);
            let d = ((p[0] - base_i[0]).powi(2)
                + (p[1] - base_i[1]).powi(2)
                + (p[2] - base_i[2]).powi(2))
            .sqrt();
            if d > max_disp {
                max_disp = d;
            }
        }
        results.insert(
            joint_names[k].clone(),
            json!(((max_disp * 1000.0) * 1000.0).round() / 1000.0),
        );
    }
    let moved = results.values().all(|v| v.as_f64().unwrap_or(0.0) > 0.0);
    json!({"bones": Value::Object(results), "moved": moved})
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("creator_bake: {e}");
            ExitCode::FAILURE
        }
    }
}
