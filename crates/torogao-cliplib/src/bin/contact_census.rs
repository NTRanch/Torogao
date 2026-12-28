//! Port of `tools/contact_census.py` — the contact census gate for
//! `torogao-paired-scene/1` documents (animation quality-gap
//! programme, Lane GA, G-A item A2).
//!
//! Given a FROZEN paired scene and the rig artefacts it names
//! (resolved by `--rig <instance-id>=<glb path>`), the census
//! measures, per integer frame of the scene range: per declared
//! contact, the surface separation between its two endpoints
//! against the contact's band over its declared frame interval;
//! and a global two-body interpenetration census over sampled
//! body surface vertices.
//!
//! Verdict law: a contact is PASS when every measured frame in
//! its interval is inside its band, FAIL otherwise. A scene
//! reports GREEN only when every contact is PASS or carries an
//! explicit waiver AND the penetration census shows no
//! penetration beyond the stated tolerance. Exit code 0 = GREEN,
//! 1 = RED, 2 = refusal (no measurement was made). The freeze
//! hash is verified before any measurement.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use torogao_cliplib::canon::freeze_hash;
use torogao_cliplib::glbkit::{Glb, Vec3, dist, evaluate_clip, trs_matrix};
use torogao_cliplib::pyjson::dumps_pretty;

const PEN_TOLERANCE_M: f64 = 0.010;
const BODY_TOKENS: [&str; 3] = ["Body", "Torso", "Pelvis"];

fn nearest_distances(a: &[Vec3], b: &[Vec3]) -> Vec<f64> {
    let mut out = vec![0.0; a.len()];
    for (chunk_start, chunk) in a.chunks(512).enumerate() {
        for (i, p) in chunk.iter().enumerate() {
            let mut best = f64::INFINITY;
            for q in b {
                let d = dist(*p, *q);
                if d < best {
                    best = d;
                }
            }
            out[chunk_start * 512 + i] = best;
        }
    }
    out
}

/// Ray-parity point-in-mesh test (+X ray). Approximate on open
/// shells; the body prims of the fleet's finished artefacts are
/// closed enough for a census, and the report names the method.
fn points_inside(points: &[Vec3], verts: &[Vec3], tris: &[[usize; 3]]) -> Vec<bool> {
    if points.is_empty() || tris.is_empty() {
        return vec![false; points.len()];
    }
    let sub = |a: Vec3, b: Vec3| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let v0: Vec<Vec3> = tris.iter().map(|t| verts[t[0]]).collect();
    let v1: Vec<Vec3> = tris.iter().map(|t| verts[t[1]]).collect();
    let v2: Vec<Vec3> = tris.iter().map(|t| verts[t[2]]).collect();
    let e1: Vec<Vec3> = v1.iter().zip(&v0).map(|(a, b)| sub(*a, *b)).collect();
    let e2: Vec<Vec3> = v2.iter().zip(&v0).map(|(a, b)| sub(*a, *b)).collect();
    // pvec = dir x e2 with dir = (1,0,0): (0, -e2z, e2y)
    let pvec: Vec<Vec3> = e2.iter().map(|e| [0.0, -e[2], e[1]]).collect();
    let det: Vec<f64> = e1
        .iter()
        .zip(&pvec)
        .map(|(a, p)| a[0] * p[0] + a[1] * p[1] + a[2] * p[2])
        .collect();
    let ok: Vec<bool> = det.iter().map(|d| d.abs() > 1e-12).collect();
    let inv: Vec<f64> = det
        .iter()
        .zip(&ok)
        .map(|(d, o)| if *o { 1.0 / d } else { 0.0 })
        .collect();
    let mut inside = vec![false; points.len()];
    for (i, o) in points.iter().enumerate() {
        let mut hits = 0usize;
        for t in 0..tris.len() {
            let tvec = sub(*o, v0[t]);
            let u = (tvec[0] * pvec[t][0] + tvec[1] * pvec[t][1] + tvec[2] * pvec[t][2]) * inv[t];
            let qvec = [
                tvec[1] * e1[t][2] - tvec[2] * e1[t][1],
                tvec[2] * e1[t][0] - tvec[0] * e1[t][2],
                tvec[0] * e1[t][1] - tvec[1] * e1[t][0],
            ];
            let v = qvec[0] * inv[t]; // dir=(1,0,0): v = (dir . qvec) * inv
            let tt = (e2[t][0] * qvec[0] + e2[t][1] * qvec[1] + e2[t][2] * qvec[2]) * inv[t];
            if ok[t] && u >= 0.0 && v >= 0.0 && u + v <= 1.0 && tt > 1e-9 {
                hits += 1;
            }
        }
        inside[i] = hits % 2 == 1;
    }
    inside
}

fn body_filter(name: &str) -> bool {
    BODY_TOKENS.iter().any(|tok| name.contains(tok))
}

struct Instance {
    glb: Glb,
    placement: torogao_cliplib::glbkit::Mat4,
    clip: Value,
}

fn refuse(msg: &str) -> i32 {
    println!("REFUSE: {msg}");
    2
}

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut scene_path: Option<String> = None;
    let mut rig_specs: Vec<String> = Vec::new();
    let mut json_out: Option<String> = None;
    let mut sample_verts: usize = 1500;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--rig" => {
                rig_specs.push(argv[i + 1].clone());
                i += 2;
            }
            "--json-out" => {
                json_out = Some(argv[i + 1].clone());
                i += 2;
            }
            "--sample-verts" => {
                sample_verts = argv[i + 1].parse().unwrap();
                i += 2;
            }
            other => {
                scene_path = Some(other.to_string());
                i += 1;
            }
        }
    }
    let scene_path = scene_path.expect("usage: contact-census <scene> --rig id=path...");
    let scene: Value =
        serde_json::from_str(&std::fs::read_to_string(&scene_path).unwrap()).unwrap();
    if scene.get("format").and_then(|v| v.as_str()) != Some("torogao-paired-scene/1") {
        return refuse("not a torogao-paired-scene/1 document");
    }
    let Some(freeze) = scene.get("freeze") else {
        return refuse("scene is not frozen");
    };
    let freeze_sha = freeze["sha256"].as_str().unwrap().to_string();
    let actual = freeze_hash(&scene);
    if actual != freeze_sha {
        return refuse(&format!(
            "freeze hash mismatch: block claims {freeze_sha}, document hashes to {actual}"
        ));
    }

    let mut rig_paths: std::collections::HashMap<String, String> = Default::default();
    for spec in &rig_specs {
        let (iid, path) = spec.split_once('=').unwrap();
        rig_paths.insert(iid.to_string(), path.to_string());
    }
    let mut instances: std::collections::HashMap<String, Instance> = Default::default();
    let mut ids: Vec<String> = Vec::new();
    for inst in scene["instances"].as_array().unwrap() {
        let iid = inst["id"].as_str().unwrap().to_string();
        ids.push(iid.clone());
        let Some(path) = rig_paths.get(&iid) else {
            return refuse(&format!("no --rig given for instance {iid}"));
        };
        let digest = {
            let bytes = std::fs::read(path).unwrap();
            let d = Sha256::digest(&bytes);
            d.iter().map(|x| format!("{x:02x}")).collect::<String>()
        };
        let named = inst["artefact_sha256"].as_str().unwrap();
        if digest != named {
            return refuse(&format!(
                "rig artefact for {iid} hashes to {digest}, scene names {named}"
            ));
        }
        let glb = Glb::load(path);
        for contact in scene["contact_sheet"].as_array().unwrap() {
            for side in ["a", "b"] {
                let ep = &contact[side];
                if ep["instance"].as_str() == Some(&iid)
                    && !glb.name_to_idx.contains_key(ep["joint"].as_str().unwrap())
                {
                    return refuse(&format!(
                        "contact {} names joint {} absent from rig {iid}",
                        contact["name"].as_str().unwrap(),
                        ep["joint"].as_str().unwrap()
                    ));
                }
            }
        }
        let pl = &inst["placement"];
        let rot: [f64; 4] = [
            pl["rotation"][0].as_f64().unwrap(),
            pl["rotation"][1].as_f64().unwrap(),
            pl["rotation"][2].as_f64().unwrap(),
            pl["rotation"][3].as_f64().unwrap(),
        ];
        let tr: Vec3 = [
            pl["translation"][0].as_f64().unwrap(),
            pl["translation"][1].as_f64().unwrap(),
            pl["translation"][2].as_f64().unwrap(),
        ];
        let placement = trs_matrix(tr, rot, [1.0, 1.0, 1.0]);
        instances.insert(
            iid,
            Instance {
                glb,
                placement,
                clip: inst["clip"].clone(),
            },
        );
    }

    let start = scene["range"]["start"].as_i64().unwrap();
    let end = scene["range"]["end"].as_i64().unwrap();
    let frames: Vec<i64> = (start..=end).collect();

    // Per-frame joint positions and body samples.
    let mut joint_pos: std::collections::HashMap<
        String,
        std::collections::HashMap<i64, std::collections::HashMap<String, Vec3>>,
    > = Default::default();
    let mut body_samples: std::collections::HashMap<(String, i64), Vec<Vec3>> = Default::default();
    let mut body_tris: std::collections::HashMap<(String, i64), Vec<[usize; 3]>> =
        Default::default();
    for f in &frames {
        for (iid, data) in &instances {
            let pose = evaluate_clip(&data.clip, *f);
            let world = data.glb.fk(Some(&pose), Some(&data.placement));
            let mut m: std::collections::HashMap<String, Vec3> = Default::default();
            for contact in scene["contact_sheet"].as_array().unwrap() {
                for side in ["a", "b"] {
                    let ep = &contact[side];
                    if ep["instance"].as_str() == Some(iid.as_str()) {
                        let name = ep["joint"].as_str().unwrap();
                        m.insert(name.to_string(), data.glb.joint_world_pos(&world, name));
                    }
                }
            }
            joint_pos.entry(iid.clone()).or_default().insert(*f, m);
            let (verts, tris) = data
                .glb
                .skinned_vertices(&world, &body_filter, sample_verts);
            body_samples.insert((iid.clone(), *f), verts);
            body_tris.insert((iid.clone(), *f), tris);
        }
    }

    let mut report = json!({
        "scene": scene["name"],
        "freeze_sha256": freeze_sha,
        "frames": [start, end],
        "contacts": [],
        "penetration": {},
        "waivers": 0,
    });
    let mut all_green = true;
    println!(
        "CONTACT CENSUS {} freeze={} frames {start}..{end}",
        scene["name"].as_str().unwrap(),
        &freeze_sha[..16]
    );
    for contact in scene["contact_sheet"].as_array().unwrap() {
        let (a, b) = (&contact["a"], &contact["b"]);
        let mut seps: Vec<f64> = Vec::new();
        for f in contact["frames"]["start"].as_i64().unwrap()
            ..=contact["frames"]["end"].as_i64().unwrap()
        {
            let pa = joint_pos[a["instance"].as_str().unwrap()][&f][a["joint"].as_str().unwrap()];
            let pb = joint_pos[b["instance"].as_str().unwrap()][&f][b["joint"].as_str().unwrap()];
            seps.push(
                dist(pa, pb) - a["radius_m"].as_f64().unwrap() - b["radius_m"].as_f64().unwrap(),
            );
        }
        let sep_min = seps.iter().cloned().fold(f64::INFINITY, f64::min);
        let sep_max = seps.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let (lo, hi) = (
            contact["band_m"]["min"].as_f64().unwrap(),
            contact["band_m"]["max"].as_f64().unwrap(),
        );
        let bad = seps
            .iter()
            .filter(|s| **s < lo - 1e-9 || **s > hi + 1e-9)
            .count();
        let status = if bad == 0 { "PASS" } else { "FAIL" };
        let waived = !contact.get("waiver").unwrap_or(&Value::Null).is_null();
        if waived {
            let w = report["waivers"].as_i64().unwrap();
            report["waivers"] = json!(w + 1);
        }
        if status == "FAIL" && !waived {
            all_green = false;
        }
        let label = if waived && status == "FAIL" {
            format!(
                "{status} (WAIVED: {})",
                contact["waiver"]["reason"].as_str().unwrap()
            )
        } else {
            status.to_string()
        };
        println!(
            "  contact {:<28} {:<8} sep min={:+.4} max={:+.4} band=[{:.3},{:.3}] out-of-band frames={}  {}",
            contact["name"].as_str().unwrap(),
            contact["stiffness"].as_str().unwrap(),
            sep_min,
            sep_max,
            lo,
            hi,
            bad,
            label
        );
        report["contacts"].as_array_mut().unwrap().push(json!({
            "name": contact["name"], "stiffness": contact["stiffness"],
            "sep_min": sep_min, "sep_max": sep_max,
            "band": [lo, hi], "out_of_band_frames": bad,
            "status": status, "waived": waived,
        }));
    }

    // Two-body penetration census (first two instances).
    let (ia, ib) = (&ids[0], &ids[1]);
    let mut max_pen = 0.0f64;
    let mut pen_frames: Vec<i64> = Vec::new();
    let mut min_sep = f64::INFINITY;
    for f in &frames {
        let va = &body_samples[&(ia.clone(), *f)];
        let vb = &body_samples[&(ib.clone(), *f)];
        if va.is_empty() || vb.is_empty() {
            continue;
        }
        let dab = nearest_distances(va, vb);
        let dba = nearest_distances(vb, va);
        min_sep = min_sep
            .min(*dab.iter().min_by(|x, y| x.partial_cmp(y).unwrap()).unwrap())
            .min(*dba.iter().min_by(|x, y| x.partial_cmp(y).unwrap()).unwrap());
        let cand_a: Vec<Vec3> = va
            .iter()
            .zip(&dab)
            .filter(|(_, d)| **d < 0.02)
            .map(|(p, _)| *p)
            .collect();
        let cand_b: Vec<Vec3> = vb
            .iter()
            .zip(&dba)
            .filter(|(_, d)| **d < 0.02)
            .map(|(p, _)| *p)
            .collect();
        let mut pen = 0.0f64;
        if !cand_a.is_empty() {
            let ins = points_inside(&cand_a, vb, &body_tris[&(ib.clone(), *f)]);
            let inside_pts: Vec<Vec3> = cand_a
                .iter()
                .zip(&ins)
                .filter(|(_, i)| **i)
                .map(|(p, _)| *p)
                .collect();
            if !inside_pts.is_empty() {
                let d = nearest_distances(&inside_pts, vb);
                pen = pen.max(*d.iter().max_by(|x, y| x.partial_cmp(y).unwrap()).unwrap());
            }
        }
        if !cand_b.is_empty() {
            let ins = points_inside(&cand_b, va, &body_tris[&(ia.clone(), *f)]);
            let inside_pts: Vec<Vec3> = cand_b
                .iter()
                .zip(&ins)
                .filter(|(_, i)| **i)
                .map(|(p, _)| *p)
                .collect();
            if !inside_pts.is_empty() {
                let d = nearest_distances(&inside_pts, va);
                pen = pen.max(*d.iter().max_by(|x, y| x.partial_cmp(y).unwrap()).unwrap());
            }
        }
        if pen > 0.0 {
            pen_frames.push(*f);
            max_pen = max_pen.max(pen);
        }
    }
    let pen_red = max_pen > PEN_TOLERANCE_M;
    if pen_red {
        all_green = false;
    }
    println!(
        "  penetration census (body prims, sampled): min sampled separation={:.4} m, max penetration depth={:.4} m, offending frames={:?} (tolerance {} m)  {}",
        min_sep,
        max_pen,
        pen_frames,
        PEN_TOLERANCE_M,
        if pen_red { "FAIL" } else { "PASS" }
    );
    report["penetration"] = json!({
        "scope": "body prims only (Body/Torso/Pelvis name tokens); hair, garment and face-kit surfaces excluded",
        "min_sampled_separation_m": min_sep,
        "max_penetration_depth_m": max_pen,
        "offending_frames": pen_frames,
        "tolerance_m": PEN_TOLERANCE_M,
        "status": if pen_red { "FAIL" } else { "PASS" },
    });
    println!("  waivers counted: {}", report["waivers"]);
    let verdict = if all_green { "GREEN" } else { "RED" };
    println!("VERDICT {verdict}");
    report["verdict"] = json!(verdict);
    if let Some(out) = &json_out {
        std::fs::write(out, dumps_pretty(&report, 1)).unwrap();
    }
    if all_green { 0 } else { 1 }
}
