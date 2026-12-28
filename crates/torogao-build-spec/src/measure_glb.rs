//! T14 / GAP-18 — bindpose-length proportion measurement for GLB rigs.
//! Port of tools/build-spec/src/measure_glb.py — see that file's
//! docstring for the method and the pre-registered cross-checks.

use crate::common::{dist3, is_corrective_bone, is_corrective_shape};
use crate::pyjson::*;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

type Mat = [[f64; 4]; 4];

struct Glb {
    raw: Vec<u8>,
    gltf: Value,
    bin: Vec<u8>,
}

fn read_u32(raw: &[u8], off: usize) -> Option<u32> {
    raw.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

impl Glb {
    fn load(path: &str) -> Result<Glb, String> {
        let raw = std::fs::read(path).map_err(|e| e.to_string())?;
        if raw.get(..4) != Some(b"glTF".as_slice()) {
            return Err("not a GLB".into());
        }
        let jlen = read_u32(&raw, 12).ok_or("truncated GLB")? as usize;
        let gltf: Value = serde_json::from_slice(raw.get(20..20 + jlen).ok_or("truncated GLB")?)
            .map_err(|e| e.to_string())?;
        let off = 20 + jlen;
        let blen = read_u32(&raw, off).ok_or("truncated GLB")? as usize;
        let bin = raw
            .get(off + 8..off + 8 + blen)
            .ok_or("truncated GLB")?
            .to_vec();
        Ok(Glb { raw, gltf, bin })
    }

    /// accessor(idx) -> rows of components as f64 (ints exact in f64).
    fn accessor(&self, idx: usize) -> Vec<Vec<f64>> {
        let a = &self.gltf["accessors"][idx];
        let bv = &self.gltf["bufferViews"][a["bufferView"].as_u64().unwrap_or(0) as usize];
        let start = (bv.get("byteOffset").map(as_f64).unwrap_or(0.0) as usize)
            + (a.get("byteOffset").map(as_f64).unwrap_or(0.0) as usize);
        let (fmt_size, signed): (usize, i32) = match a["componentType"].as_i64().unwrap_or(0) {
            5120 => (1, 1),
            5121 => (1, 0),
            5122 => (2, 2),
            5123 => (2, 3),
            5125 => (4, 4),
            5126 => (4, 5),
            _ => (0, 0),
        };
        let n = match a["type"].as_str().unwrap_or("") {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => 0,
        };
        let step = bv
            .get("byteStride")
            .map(as_f64)
            .map(|v| v as usize)
            .unwrap_or(fmt_size * n);
        let count = a["count"].as_u64().unwrap_or(0) as usize;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let mut row = Vec::with_capacity(n);
            for c in 0..n {
                let o = start + i * step + c * fmt_size;
                let v = match signed {
                    1 => i8::from_le_bytes([self.bin[o]]) as f64,
                    0 => self.bin[o] as f64,
                    2 => i16::from_le_bytes([self.bin[o], self.bin[o + 1]]) as f64,
                    3 => u16::from_le_bytes([self.bin[o], self.bin[o + 1]]) as f64,
                    4 => u32::from_le_bytes([
                        self.bin[o],
                        self.bin[o + 1],
                        self.bin[o + 2],
                        self.bin[o + 3],
                    ]) as f64,
                    _ => f32::from_le_bytes([
                        self.bin[o],
                        self.bin[o + 1],
                        self.bin[o + 2],
                        self.bin[o + 3],
                    ]) as f64,
                };
                row.push(v);
            }
            out.push(row);
        }
        out
    }
}

fn mat_mul(a: &Mat, b: &Mat) -> Mat {
    let mut out = [[0.0; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[r][k] * b[k][c];
            }
            out[r][c] = sum;
        }
    }
    out
}

fn mat_point(m: &Mat, p: [f64; 3]) -> [f64; 3] {
    let (x, y, z) = (p[0], p[1], p[2]);
    [
        m[0][0] * x + m[0][1] * y + m[0][2] * z + m[0][3],
        m[1][0] * x + m[1][1] * y + m[1][2] * z + m[1][3],
        m[2][0] * x + m[2][1] * y + m[2][2] * z + m[2][3],
    ]
}

fn node_local(node: &Value) -> Mat {
    if let Some(m) = get(node, "matrix").and_then(|v| v.as_array()) {
        let g = |i: usize| as_f64(&m[i]);
        return [
            [g(0), g(4), g(8), g(12)],
            [g(1), g(5), g(9), g(13)],
            [g(2), g(6), g(10), g(14)],
            [g(3), g(7), g(11), g(15)],
        ];
    }
    let t = get(node, "translation")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let q = get(node, "rotation")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let sc = get(node, "scale")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let tv = |a: &Vec<Value>, i: usize, d: f64| a.get(i).map(as_f64).unwrap_or(d);
    let (tx, ty, tz) = (tv(&t, 0, 0.0), tv(&t, 1, 0.0), tv(&t, 2, 0.0));
    let (x, y, z, w) = (
        tv(&q, 0, 0.0),
        tv(&q, 1, 0.0),
        tv(&q, 2, 0.0),
        tv(&q, 3, 1.0),
    );
    let (sx, sy, sz) = (tv(&sc, 0, 1.0), tv(&sc, 1, 1.0), tv(&sc, 2, 1.0));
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
        [r[0][0] * sx, r[0][1] * sy, r[0][2] * sz, tx],
        [r[1][0] * sx, r[1][1] * sy, r[1][2] * sz, ty],
        [r[2][0] * sx, r[2][1] * sy, r[2][2] * sz, tz],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn world_matrices(nodes: &[Value]) -> (HashMap<usize, Mat>, HashMap<usize, usize>) {
    let mut parent: HashMap<usize, usize> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if let Some(children) = get(n, "children").and_then(|v| v.as_array()) {
            for c in children {
                parent.insert(as_f64(c) as usize, i);
            }
        }
    }
    fn compute(
        i: usize,
        nodes: &[Value],
        parent: &HashMap<usize, usize>,
        world: &mut HashMap<usize, Mat>,
    ) -> Mat {
        if let Some(m) = world.get(&i) {
            return *m;
        }
        let local = node_local(&nodes[i]);
        let m = match parent.get(&i) {
            Some(p) => {
                let pm = compute(*p, nodes, parent, world);
                mat_mul(&pm, &local)
            }
            None => local,
        };
        world.insert(i, m);
        m
    }
    let mut world = HashMap::new();
    for i in 0..nodes.len() {
        compute(i, nodes, &parent, &mut world);
    }
    (world, parent)
}

fn find_head_joint(gltf: &Value, joint_nodes: &[usize], nodes: &[Value]) -> Option<usize> {
    for j in joint_nodes {
        let name = get(&nodes[*j], "name")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let low = name.to_lowercase();
        if low == "head" || low.ends_with(":head") || low.ends_with("_head") || name == "頭" {
            return Some(*j);
        }
    }
    let _ = gltf;
    None
}

pub fn run(args: &[String]) -> i32 {
    if args.len() < 4 {
        eprintln!("usage: build-spec-measure-glb <glb> <anchor_name> <out_measure> <out_spec>");
        return 2;
    }
    let (glb_path, anchor_name, out_measure, out_spec) = (&args[0], &args[1], &args[2], &args[3]);
    let g = match Glb::load(glb_path) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("REFUSED: {e}");
            return 1;
        }
    };
    let gltf = &g.gltf;
    let nodes = get(gltf, "nodes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let (world, parent) = world_matrices(&nodes);
    let skins = get(gltf, "skins")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if skins.is_empty() {
        eprintln!("REFUSED: no skin in GLB — no bindpose skeleton to measure");
        return 1;
    }
    let joint_nodes: Vec<usize> = get(&skins[0], "joints")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().map(|v| as_f64(v) as usize).collect())
        .unwrap_or_default();
    let joint_set: BTreeSet<usize> = joint_nodes.iter().copied().collect();
    let joint_parent = |j: usize| -> Option<usize> {
        let mut p = parent.get(&j).copied();
        while let Some(x) = p {
            if joint_set.contains(&x) {
                return Some(x);
            }
            p = parent.get(&x).copied();
        }
        None
    };
    let wpos = |i: usize| -> [f64; 3] {
        let m = &world[&i];
        [m[0][3], m[1][3], m[2][3]]
    };

    let mut meta_min = [f64::INFINITY; 3];
    let mut meta_max = [f64::NEG_INFINITY; 3];
    let mut vert_min = [f64::INFINITY; 3];
    let mut vert_max = [f64::NEG_INFINITY; 3];
    let head = find_head_joint(gltf, &joint_nodes, &nodes);
    let mut head_dom_min = f64::INFINITY;
    let mut head_dom_max = f64::NEG_INFINITY;
    let mut morph_instances: Vec<String> = Vec::new();
    let meshes = get(gltf, "meshes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for (ni, node) in nodes.iter().enumerate() {
        let mesh_idx = match get(node, "mesh") {
            Some(v) => as_f64(v) as usize,
            None => continue,
        };
        let mesh = &meshes[mesh_idx];
        let m = world[&ni];
        let prims = get(mesh, "primitives")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for prim in &prims {
            let attrs = get(prim, "attributes").cloned().unwrap_or(Value::Null);
            let acc = &gltf["accessors"][as_f64(&attrs["POSITION"]) as usize];
            let amin = get(acc, "min")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let amax = get(acc, "max")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            for cx in [as_f64(&amin[0]), as_f64(&amax[0])] {
                for cy in [as_f64(&amin[1]), as_f64(&amax[1])] {
                    for cz in [as_f64(&amin[2]), as_f64(&amax[2])] {
                        let p = mat_point(&m, [cx, cy, cz]);
                        for k in 0..3 {
                            meta_min[k] = meta_min[k].min(p[k]);
                            meta_max[k] = meta_max[k].max(p[k]);
                        }
                    }
                }
            }
            let pos = g.accessor(as_f64(&attrs["POSITION"]) as usize);
            let joints_a = if head.is_some()
                && get(&attrs, "JOINTS_0").is_some()
                && get(&attrs, "WEIGHTS_0").is_some()
            {
                Some(g.accessor(as_f64(&attrs["JOINTS_0"]) as usize))
            } else {
                None
            };
            let weights_a = if joints_a.is_some() {
                Some(g.accessor(as_f64(&attrs["WEIGHTS_0"]) as usize))
            } else {
                None
            };
            for (vi, v) in pos.iter().enumerate() {
                let p = mat_point(&m, [v[0], v[1], v[2]]);
                for k in 0..3 {
                    vert_min[k] = vert_min[k].min(p[k]);
                    vert_max[k] = vert_max[k].max(p[k]);
                }
                if let (Some(js), Some(ws)) = (&joints_a, &weights_a) {
                    let jrow = &js[vi];
                    let wrow = &ws[vi];
                    let mut dom = 0usize;
                    for t in 1..4 {
                        if wrow[t] > wrow[dom] {
                            dom = t;
                        }
                    }
                    if joint_nodes[jrow[dom] as usize] == head.unwrap() {
                        head_dom_min = head_dom_min.min(p[1]);
                        head_dom_max = head_dom_max.max(p[1]);
                    }
                }
            }
        }
        let tnames: Vec<String> = get(mesh, "extras")
            .and_then(|x| get(x, "targetNames"))
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(py_str).collect())
            .unwrap_or_default();
        for prim in &prims {
            let targets = get(prim, "targets")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            for ti in 0..targets {
                morph_instances.push(
                    tnames
                        .get(ti)
                        .cloned()
                        .unwrap_or_else(|| format!("target{ti}")),
                );
            }
        }
    }

    let height_meta = meta_max[1] - meta_min[1];
    let height_vert = vert_max[1] - vert_min[1];
    let ground_y = vert_min[1];
    let top_y = vert_max[1];

    let mut anchor_id: HashMap<usize, String> = HashMap::new();
    for (i, j) in joint_nodes.iter().enumerate() {
        let name = get(&nodes[*j], "name")
            .map(py_str)
            .unwrap_or_else(|| format!("joint{j}"));
        anchor_id.insert(*j, format!("bone:{i}:{name}"));
    }
    let mut anchors: Vec<Value> = Vec::new();
    for j in &joint_nodes {
        let name = get(&nodes[*j], "name")
            .map(py_str)
            .unwrap_or_else(|| format!("joint{j}"));
        let jp = joint_parent(*j);
        anchors.push(obj(vec![
            ("anchor_id", s(&anchor_id[j])),
            ("source_bone", s(&name)),
            (
                "position_native",
                arr(wpos(*j).iter().map(|x| fnum(py_round(*x, 6))).collect()),
            ),
            (
                "parent_anchor",
                jp.map(|p| s(&anchor_id[&p])).unwrap_or(Value::Null),
            ),
            ("kind", s(if jp.is_none() { "root" } else { "joint" })),
        ]));
    }
    let mut pos_by_name: HashMap<String, [f64; 3]> = HashMap::new();
    for a in &anchors {
        pos_by_name.insert(py_str(get(a, "source_bone").unwrap()), {
            let p = get(a, "position_native")
                .and_then(|v| v.as_array())
                .unwrap();
            [as_f64(&p[0]), as_f64(&p[1]), as_f64(&p[2])]
        });
    }
    let name_by_node: HashMap<usize, String> = joint_nodes
        .iter()
        .map(|j| {
            (
                *j,
                get(&nodes[*j], "name")
                    .map(py_str)
                    .unwrap_or_else(|| format!("joint{j}")),
            )
        })
        .collect();
    let mut segments: Vec<Value> = Vec::new();
    for j in &joint_nodes {
        let jp = match joint_parent(*j) {
            Some(p) => p,
            None => continue,
        };
        let length = dist3(&wpos(*j), &wpos(jp));
        segments.push(obj(vec![
            ("bone", s(&name_by_node[j])),
            ("parent", s(&name_by_node[&jp])),
            ("length_native", fnum(py_round(length, 6))),
            ("ratio_to_height", fnum(py_round(length / height_vert, 6))),
        ]));
    }

    const STATION_MAP: [(&[&str], &str, &str); 10] = [
        (
            &["mixamorig:Hips", "腰"],
            "pelvis_cap_z",
            "hips joint — pelvis/torso boundary",
        ),
        (
            &["mixamorig:Neck", "首"],
            "neck_z",
            "neck joint — torso_sections top",
        ),
        (
            &["mixamorig:Head", "頭"],
            "head_z",
            "head joint — face.* reference frame origin",
        ),
        (
            &["mixamorig:LeftEye", "mixamorig:RightEye", "左目", "右目"],
            "face.eye_z",
            "eye joints, mean of L/R",
        ),
        (
            &["mixamorig:LeftArm", "左肩"],
            "arm.shoulder",
            "shoulder joint (character-left)",
        ),
        (
            &["mixamorig:LeftForeArm", "左ひじ"],
            "arm.elbow",
            "elbow joint (character-left)",
        ),
        (
            &["mixamorig:LeftHand", "左手首"],
            "arm.wrist",
            "wrist joint (character-left)",
        ),
        (
            &["mixamorig:LeftUpLeg", "左足"],
            "leg.hip",
            "hip/leg joint (character-left)",
        ),
        (
            &["mixamorig:LeftLeg", "左ひざ"],
            "leg.knee",
            "knee joint (character-left)",
        ),
        (
            &["mixamorig:LeftFoot", "左足首"],
            "leg.ankle",
            "ankle joint (character-left)",
        ),
    ];
    let mut stations: Vec<Value> = Vec::new();
    for (names, station, note) in STATION_MAP {
        let got: Vec<&[f64; 3]> = names.iter().filter_map(|n| pos_by_name.get(*n)).collect();
        if got.is_empty() {
            stations.push(obj(vec![
                ("foundry_station", s(station)),
                ("evidence", s("not_extracted")),
                (
                    "source",
                    s(&format!(
                        "joint(s) {} absent from skin",
                        py_tuple_repr(names)
                    )),
                ),
            ]));
            continue;
        }
        let y: f64 = got.iter().map(|p| p[1]).sum::<f64>() / got.len() as f64;
        let present: Vec<&str> = names
            .iter()
            .filter(|n| pos_by_name.contains_key(**n))
            .copied()
            .collect();
        stations.push(obj(vec![
            ("foundry_station", s(station)),
            (
                "ratio_to_height",
                fnum(py_round((y - ground_y) / height_vert, 6)),
            ),
            ("evidence", s("measured")),
            (
                "source",
                s(&format!(
                    "joint {} world y={} ({note})",
                    present.join(","),
                    py_fmt_f(y, 6)
                )),
            ),
        ]));
    }

    let head_name = head.map(|h| name_by_node[&h].clone());
    let head_y = head.map(|h| wpos(h)[1]);
    let head_children: Vec<String> = joint_nodes
        .iter()
        .filter(|j| head.is_some() && joint_parent(**j) == head)
        .map(|j| name_by_node[j].clone())
        .collect();
    let head_unit = head_y.map(|hy| top_y - hy);
    let ratio = match head_unit {
        Some(hu) if hu != 0.0 => Some(hu / height_vert),
        _ => None,
    };
    let head_dom_span = if head_dom_max > head_dom_min {
        Some(head_dom_max - head_dom_min)
    } else {
        None
    };
    let head_dom_ratio = match head_dom_span {
        Some(sp) if sp != 0.0 => Some(sp / height_vert),
        _ => None,
    };
    let x1_delta = (height_meta - height_vert).abs();
    let x2_rel = match (head_dom_ratio, ratio) {
        (Some(hdr), Some(r)) if hdr != 0.0 && r != 0.0 => Some((hdr - r).abs() / r),
        _ => None,
    };
    let degenerate = head.is_some() && head_children.is_empty();
    let artefact_sha = sha256_hex(&g.raw);
    let opt_round = |x: Option<f64>| x.map(|v| fnum(py_round(v, 6))).unwrap_or(Value::Null);
    // Python spells these `round(x, 6) if x else None`: 0.0 is falsy.
    let opt_round_falsy = |x: Option<f64>| match x {
        Some(v) if v != 0.0 => fnum(py_round(v, 6)),
        _ => Value::Null,
    };
    let measure = obj(vec![
        ("anchor", s(anchor_name)),
        ("artefact", s(glb_path)),
        ("artefact_sha256", s(&artefact_sha)),
        ("joint_count", inum(joint_nodes.len() as i64)),
        ("segment_count", inum(segments.len() as i64)),
        (
            "head_bone",
            head_name.clone().map(|n| s(&n)).unwrap_or(Value::Null),
        ),
        (
            "head_children",
            arr(head_children.iter().map(|n| s(n)).collect()),
        ),
        ("head_chain_degenerate_single_bone", Value::Bool(degenerate)),
        (
            "transferability",
            s(if degenerate {
                "non-transferable (rule 4): single-bone head chain — ratio is a property of this template's head construction"
            } else {
                "not labelled degenerate"
            }),
        ),
        ("assembled_height_native", fnum(py_round(height_vert, 6))),
        ("height_accessor_meta", fnum(py_round(height_meta, 6))),
        ("x1_height_delta", fnum(py_round(x1_delta, 6))),
        (
            "x1_verdict",
            s(if x1_delta <= 1e-3 { "PASS" } else { "FAIL" }),
        ),
        ("ground_native_y", fnum(py_round(ground_y, 6))),
        ("head_world_y", opt_round(head_y)),
        ("head_unit_native", opt_round_falsy(head_unit)),
        ("head_unit_ratio", opt_round(ratio)),
        (
            "total_head_units",
            opt_round_falsy(head_unit.map(|hu| height_vert / hu)),
        ),
        ("x2_head_dominant_span", opt_round(head_dom_span)),
        ("x2_head_dominant_ratio", opt_round(head_dom_ratio)),
        ("x2_rel_delta", opt_round(x2_rel)),
        (
            "x2_verdict",
            s(match x2_rel {
                Some(v) if v <= 0.30 => "PASS",
                None => "NOT RUN",
                _ => "FAIL",
            }),
        ),
        ("morph_instance_count", inum(morph_instances.len() as i64)),
    ]);

    let corr_bones: Vec<String> = anchors
        .iter()
        .map(|a| py_str(get(a, "source_bone").unwrap()))
        .filter(|n| is_corrective_bone(n))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let fac_names: Vec<String> = morph_instances
        .iter()
        .filter(|n| n.starts_with("Fac_"))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let corr_shape_names: Vec<String> = fac_names
        .iter()
        .filter(|n| is_corrective_shape(n))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let corr_shape_count = morph_instances
        .iter()
        .filter(|n| corr_shape_names.contains(n))
        .count() as i64;
    let total_shapes = morph_instances.len() as i64;
    let root_anchor = anchors.first().and_then(|a| get(a, "anchor_id")).cloned();
    let mut parts: Vec<Value> = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        let mesh_idx = match get(node, "mesh") {
            Some(v) => as_f64(v) as usize,
            None => continue,
        };
        let mesh = &meshes[mesh_idx];
        let mesh_name = get(mesh, "name").map(py_str).unwrap_or_else(|| {
            get(node, "name")
                .map(py_str)
                .unwrap_or_else(|| "mesh".into())
        });
        parts.push(obj(vec![
            ("part_id", s(&format!("part:{i}:{mesh_name}"))),
            ("kind", s("body")),
            (
                "source_materials",
                arr(vec![
                    get(mesh, "name")
                        .map(py_str)
                        .map(|n| s(&n))
                        .unwrap_or_else(|| s("")),
                ]),
            ),
            ("surface_index_count", inum(0)),
            ("draw_order", inum(i as i64)),
            ("draw_order_evidence", s("derived")),
            ("owning_anchor", root_anchor.clone().unwrap_or(Value::Null)),
            ("separation", s("body")),
        ]));
    }
    let mut palette: Vec<Value> = Vec::new();
    let materials = get(gltf, "materials")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for (i, m) in materials.iter().enumerate() {
        let bc = get(m, "pbrMetallicRoughness")
            .and_then(|x| get(x, "baseColorFactor"))
            .filter(|v| truthy(Some(v)))
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_else(|| vec![fnum(1.0), fnum(1.0), fnum(1.0), fnum(1.0)]);
        palette.push(obj(vec![
            (
                "material_id",
                s(&format!(
                    "mat:{i}:{}",
                    get(m, "name")
                        .map(py_str)
                        .unwrap_or_else(|| "material".into())
                )),
            ),
            (
                "source_name",
                s(&get(m, "name")
                    .map(py_str)
                    .unwrap_or_else(|| "material".into())),
            ),
            ("role", s("skin/body")),
            (
                "diffuse_rgba",
                arr(bc.iter().map(|x| fnum(as_f64(x))).collect()),
            ),
            ("texture_locator", Value::Null),
            ("palette_anchor", Value::Bool(i == 0)),
        ]));
    }
    if palette.is_empty() {
        palette.push(obj(vec![
            ("material_id", s("mat:0:none")),
            ("source_name", s("none")),
            ("role", s("skin/body")),
            (
                "diffuse_rgba",
                arr(vec![fnum(1.0), fnum(1.0), fnum(1.0), fnum(1.0)]),
            ),
            ("texture_locator", Value::Null),
            ("palette_anchor", Value::Bool(true)),
        ]));
    }
    let geometry_hash = sha256_hex(&canon(&obj(vec![
        ("sha256", s(&artefact_sha)),
        (
            "joints",
            arr(joint_nodes.iter().map(|j| s(&name_by_node[j])).collect()),
        ),
    ])));
    let mut spec = obj(vec![
        ("format", s("extraction-to-build-spec/1")),
        ("spec_version", inum(1)),
        (
            "subject",
            obj(vec![
                ("name", s(anchor_name)),
                (
                    "source_title",
                    s("estate rig of record (MoonDeep / finish programme)"),
                ),
                ("medium_class", s("3d-mesh")),
                ("origin_lane", s("bindpose-proportions-t14")),
                (
                    "content_label",
                    s(
                        "sfw-study (spec carries names, counts and hashes only, no geometry or pixels)",
                    ),
                ),
            ]),
        ),
        (
            "provenance",
            obj(vec![
                ("census_locator", s(glb_path)),
                ("census_sha256", s(&artefact_sha)),
                (
                    "census_tool",
                    s(
                        "measure_glb.py (T14/GAP-18): GLB skin joints + POSITION/JOINTS_0/WEIGHTS_0 accessors, stdlib",
                    ),
                ),
                (
                    "entry_locator",
                    s(&format!("GLB skin 0, {} joints", joint_nodes.len())),
                ),
                ("geometry_hash", s(&geometry_hash)),
            ]),
        ),
        (
            "units",
            obj(vec![
                ("native", s("glTF metres, Y-up; ratios unit-free")),
                ("evidence", s("measured")),
            ]),
        ),
        (
            "proportions",
            obj(vec![
                ("height_native", fnum(py_round(height_vert, 6))),
                ("height_evidence", s("measured")),
                ("stations", arr(stations)),
            ]),
        ),
        ("part_inventory", arr(parts.clone())),
        ("anchors", arr(anchors)),
        ("palette_materials", arr(palette)),
        (
            "face_panel",
            obj(vec![
                ("morph_count", inum(total_shapes)),
                ("evidence", s("measured")),
                (
                    "fac_names_carried",
                    arr(fac_names.iter().map(|n| s(n)).collect()),
                ),
            ]),
        ),
        (
            "separation_plan",
            obj(vec![
                (
                    "body_parts",
                    arr(parts
                        .iter()
                        .map(|p| get(p, "part_id").cloned().unwrap_or(Value::Null))
                        .collect()),
                ),
                ("garment_parts", arr(vec![])),
                ("hair_parts", arr(vec![])),
                (
                    "method",
                    s(
                        "T14 proportion pass only: parts are the GLB meshes, separation not re-derived in this lane",
                    ),
                ),
                ("evidence", s("derived")),
            ]),
        ),
        (
            "physics_summary",
            obj(vec![
                ("rigid_body_count", inum(0)),
                ("evidence", s("measured")),
            ]),
        ),
        (
            "bindpose_proportions",
            obj(vec![
                ("derived_from", s("bindpose-translations")),
                ("evidence", s("derived")),
                (
                    "method",
                    s(
                        "segment length = euclidean distance between a joint's and its parent joint's world bindpose translations (node hierarchy composed from the GLB itself); head unit = assembled height (world POSITION span) minus the head joint's world height above ground",
                    ),
                ),
                ("assembled_height_native", fnum(py_round(height_vert, 6))),
                ("ground_native_y", fnum(py_round(ground_y, 6))),
                (
                    "head_bone",
                    head_name.clone().map(|n| s(&n)).unwrap_or(Value::Null),
                ),
                ("head_unit_native", opt_round_falsy(head_unit)),
                ("head_unit_ratio", opt_round(ratio)),
                (
                    "total_head_units",
                    opt_round_falsy(head_unit.map(|hu| height_vert / hu)),
                ),
                ("segments", arr(segments)),
            ]),
        ),
        (
            "corrective_budget",
            obj(vec![
                ("method", s("layer-name-census/1")),
                ("evidence", s("derived")),
                (
                    "base_bone_count",
                    inum(joint_nodes.len() as i64 - corr_bones.len() as i64),
                ),
                ("corrective_bone_count", inum(corr_bones.len() as i64)),
                (
                    "corrective_bones",
                    arr(corr_bones.iter().map(|n| s(n)).collect()),
                ),
                ("base_shape_count", inum(total_shapes - corr_shape_count)),
                ("corrective_shape_count", inum(corr_shape_count)),
                (
                    "corrective_shapes",
                    arr(corr_shape_names.iter().map(|n| s(n)).collect()),
                ),
                ("total_bone_count", inum(joint_nodes.len() as i64)),
                ("total_shape_count", inum(total_shapes)),
            ]),
        ),
        (
            "variation_carrier",
            obj(vec![
                ("carrier", s("panel")),
                ("budget_unit", s("channels")),
                ("budget_count", inum(total_shapes)),
                ("evidence", s("derived")),
                (
                    "method",
                    s(
                        "the GLB's morph inventory is the Fac_ face panel; variation is carried as panel channels, not runtime sliders",
                    ),
                ),
            ]),
        ),
        (
            "gaps",
            arr(vec![obj(vec![
                ("field", s("per-part vertex counts")),
                (
                    "gap",
                    s(
                        "not carried by this proportion pass; part surface counts recorded as 0 in part_inventory",
                    ),
                ),
            ])]),
        ),
    ]);
    let spec_hash = sha256_hex(&canon(&spec));
    if let Value::Object(m) = &mut spec {
        m.insert(
            "hash_binding".to_string(),
            obj(vec![
                ("hash_method", s("sha256 of canonical JSON (sorted keys, compact separators, UTF-8) of the instance minus hash_binding (W-5 style)")),
                ("spec_hash", s(&spec_hash)),
            ]),
        );
    }
    if let Err(e) = std::fs::write(out_measure, format!("{}\n", pretty(&measure))) {
        eprintln!("{e}");
        return 1;
    }
    if let Err(e) = std::fs::write(out_spec, format!("{}\n", pretty(&spec))) {
        eprintln!("{e}");
        return 1;
    }
    let opt_f = |x: Option<f64>| x.map(py_float).unwrap_or_else(|| "None".into());
    println!(
        "{}: joints={} segments={} height={} meta={} x1={} head={} head_unit={} ratio={} x2_span={} x2_rel={} degenerate={}",
        anchor_name,
        joint_nodes.len(),
        measure["segment_count"],
        py_fmt_f(height_vert, 6),
        py_fmt_f(height_meta, 6),
        py_fmt_e(x1_delta, 2),
        head_name.clone().unwrap_or_else(|| "None".into()),
        opt_f(head_unit),
        opt_f(ratio),
        opt_f(head_dom_span),
        opt_f(x2_rel),
        if degenerate { "True" } else { "False" }
    );
    0
}
