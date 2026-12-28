//! foundry-build-character — native port of
//! tools/foundry/build_character.py (the D-654 character builder).
//!
//! Usage: foundry-build-character <workdir> <spec.json>
//! (the spec path is joined to the workdir, as in the Python).
//! Writes <name>.glb and build_record.json in the workdir. The
//! Python also wrote a .blend working file; per the class-5 bake
//! precedent the .blend is a named divergence — the GLB and the
//! build record are the artefacts of record, and the native
//! record carries no "blend" output key.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::f64::consts::PI;
use torogao_foundry::armature::{Bone, bone_frame_bl, solve};
use torogao_foundry::geom::{Mat3, V3, gauss, py_round, srgb2lin, sstep};
use torogao_foundry::glb::{ArmatureIn, Material, MeshIn, MorphSet};
use torogao_foundry::normals::{WeightMode, fan_normals, fan_partition, vertex_normals};
use torogao_foundry::part::{Part, Section, TubeFrame, Weights, bridge, frame_at, loft, tube};
use torogao_foundry::spec::{arr, f, fv, get, s};

struct Ctx {
    raw: Value,
    spec: Value,
    zs: f64,
    rs: f64,
    name: String,
}

#[derive(Default)]
struct Rec {
    parts: Map<String, Value>,
    welds: Map<String, Value>,
    weld_rings: Map<String, Value>,
    webbing_tris: i64,
    uv_protection: Map<String, Value>,
    morph_max: Map<String, Value>,
    posed_strain_max: Map<String, Value>,
    bones: usize,
    body: (usize, usize),
    outputs: Map<String, Value>,
}

fn rows_of(v: &Value) -> Vec<Vec<f64>> {
    arr(v).iter().map(fv).collect()
}

fn to_sections(rows: &[Vec<f64>]) -> Vec<Section> {
    rows.iter()
        .map(|r| {
            let n = if r.len() > 4 { r[4] as u32 } else { 24 };
            (r[0], r[1], r[2], r[3], n)
        })
        .collect()
}

/// (build_torso/build_pelvis build rows as `tuple(s) + (24,)`:
/// a 4-field row takes n = 24; a 5-field row keeps its own n in
/// slot 4 — the appended value is dropped by the loft unpack,
/// exactly as in Python. `to_sections` covers both.)

fn scale_spec(spec: &mut Value, zs: f64, rs: f64) {
    for key in ["torso_sections", "pelvis_sections", "head_sections"] {
        let rows = rows_of(get(spec, key));
        let scaled: Vec<Value> = rows
            .iter()
            .map(|r| {
                let mut out = vec![r[0] * zs, r[1] * rs, r[2] * rs, r[3] * rs];
                out.extend_from_slice(&r[4..]);
                Value::Array(out.iter().map(|x| json!(x)).collect())
            })
            .collect();
        spec[key] = Value::Array(scaled);
    }
    {
        let leg = spec["leg"].clone();
        let rows = rows_of(get(&leg, "sections"));
        let scaled: Vec<Value> = rows
            .iter()
            .map(|r| {
                let mut out = vec![r[0] * zs, r[1] * rs, r[2] * rs, r[3] * rs];
                out.extend_from_slice(&r[4..]);
                Value::Array(out.iter().map(|x| json!(x)).collect())
            })
            .collect();
        spec["leg"]["sections"] = Value::Array(scaled);
        let hx = f(get(&leg, "hip_x")) * rs;
        spec["leg"]["hip_x"] = json!(hx);
        let sb = f(get(&leg, "shoe_below_z")) * zs;
        spec["leg"]["shoe_below_z"] = json!(sb);
    }
    let hcz = f(get(spec, "head_cap_z")) * zs;
    spec["head_cap_z"] = json!(hcz);
    let pcz = f(get(spec, "pelvis_cap_z")) * zs;
    spec["pelvis_cap_z"] = json!(pcz);
    for (k, m) in [
        ("eye_x", rs),
        ("eye_z", zs),
        ("mouth_z", zs),
        ("brow_z", zs),
        ("eyeball_r", rs),
        ("eyeball_centre_y", rs),
        ("iris_r", rs),
        ("pupil_r", rs),
    ] {
        let v = f(get(get(spec, "face"), k)) * m;
        spec["face"][k] = json!(v);
    }
    let bz = f(get(get(spec, "bust"), "z")) * zs;
    spec["bust"]["z"] = json!(bz);
    let bs = f(get(get(spec, "bust"), "sigma")) * zs;
    spec["bust"]["sigma"] = json!(bs);
    for pt in ["shoulder", "elbow", "wrist"] {
        let p = fv(get(get(spec, "arm"), pt));
        spec["arm"][pt] = json!([p[0] * rs, p[1] * rs, p[2] * zs]);
    }
    let radii: Vec<Value> = fv(get(get(spec, "arm"), "radii"))
        .iter()
        .map(|r| json!(r * rs))
        .collect();
    spec["arm"]["radii"] = Value::Array(radii);
}

// ---------------------------------------------------------- neck band
fn lipschitz_floor(samples: &[f64], slope_max: f64, dz: f64) -> Vec<f64> {
    let n = samples.len();
    (0..n)
        .map(|i| {
            let mut best = f64::INFINITY;
            for j in 0..n {
                let v = samples[j] + slope_max * ((i as f64 - j as f64).abs()) * dz;
                if v < best {
                    best = v;
                }
            }
            best
        })
        .collect()
}

fn pl_interp(pts: &[(f64, f64)], z: f64) -> f64 {
    if z <= pts[0].0 {
        return pts[0].1;
    }
    if z >= pts[pts.len() - 1].0 {
        return pts[pts.len() - 1].1;
    }
    for i in 0..pts.len() - 1 {
        let (z0, v0) = pts[i];
        let (z1, v1) = pts[i + 1];
        if z0 <= z && z <= z1 {
            let t = (z - z0) / (z1 - z0).max(1e-12);
            return v0 * (1.0 - t) + v1 * t;
        }
    }
    pts[pts.len() - 1].1
}

fn continuous_neck_band(spec: &mut Value, zs: f64, rs: f64) {
    let slope_max = 1.30f64;
    let torso = rows_of(get(spec, "torso_sections"));
    let head = rows_of(get(spec, "head_sections"));
    let band_lo = 1.36 * zs;
    let band_hi = 1.56 * zs;
    let feather = 0.02f64;
    let slope = slope_max * rs / zs;
    let step = 0.001f64;
    let rows = |secs: &[Vec<f64>]| -> Vec<(f64, f64, f64, f64, f64)> {
        secs.iter()
            .map(|r| {
                (
                    r[0],
                    r[1],
                    r[2],
                    r[3],
                    if r.len() > 4 { r[4] } else { 128.0 },
                )
            })
            .collect()
    };
    let mut t_rows = rows(&torso);
    t_rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let mut h_rows = rows(&head);
    h_rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let mut rx_pts: Vec<(f64, f64)> = Vec::new();
    let mut ry_pts: Vec<(f64, f64)> = Vec::new();
    {
        // Python dict keyed by the float z itself; use the bit
        // pattern as the key (z values are exact spec doubles).
        let mut rxm: HashMap<u64, f64> = HashMap::new();
        let mut rym: HashMap<u64, f64> = HashMap::new();
        for (z, rx, ry, _cy, _n) in t_rows.iter().chain(h_rows.iter()) {
            let k = z.to_bits();
            let e = rxm.entry(k).or_insert(f64::NEG_INFINITY);
            if *rx > *e {
                *e = *rx;
            }
            let e = rym.entry(k).or_insert(f64::NEG_INFINITY);
            if *ry > *e {
                *e = *ry;
            }
        }
        for (k, v) in rxm {
            rx_pts.push((f64::from_bits(k), v));
        }
        for (k, v) in rym {
            ry_pts.push((f64::from_bits(k), v));
        }
        rx_pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        ry_pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    }
    let z0 = band_lo - feather - 0.03;
    let z1 = band_hi + feather + 0.03;
    let mut grid: Vec<f64> = Vec::new();
    let mut z = z0;
    while z <= z1 + 1e-9 {
        grid.push(z);
        z += step;
    }
    let rx_env = lipschitz_floor(
        &grid
            .iter()
            .map(|g| pl_interp(&rx_pts, *g))
            .collect::<Vec<_>>(),
        slope,
        step,
    );
    let ry_env = lipschitz_floor(
        &grid
            .iter()
            .map(|g| pl_interp(&ry_pts, *g))
            .collect::<Vec<_>>(),
        slope,
        step,
    );
    let env_rx: Vec<(f64, f64)> = grid.iter().copied().zip(rx_env.iter().copied()).collect();
    let env_ry: Vec<(f64, f64)> = grid.iter().copied().zip(ry_env.iter().copied()).collect();
    let final_ = |z: f64| -> Option<(f64, f64)> {
        let w = sstep(band_lo - feather, band_lo + feather, z)
            * (1.0 - sstep(band_hi - feather, band_hi + feather, z));
        if w <= 0.0 {
            return None;
        }
        Some((
            pl_interp(&rx_pts, z) * (1.0 - w) + pl_interp(&env_rx, z) * w,
            pl_interp(&ry_pts, z) * (1.0 - w) + pl_interp(&env_ry, z) * w,
        ))
    };
    let join_zs = (
        t_rows.iter().map(|r| r.0).fold(f64::NEG_INFINITY, f64::max),
        h_rows.iter().map(|r| r.0).fold(f64::INFINITY, f64::min),
    );
    let process = |secs: &[Vec<f64>], rows_sorted: &[(f64, f64, f64, f64, f64)]| -> Vec<Vec<f64>> {
        let mut out: Vec<(f64, f64, f64, f64, f64)> = Vec::new();
        for (z, rx, ry, cy, n) in rows_sorted {
            let (mut rx, mut ry) = (*rx, *ry);
            let fin = final_(*z);
            let anchored = (*z - join_zs.0).abs() < 1e-6 || (*z - join_zs.1).abs() < 1e-6;
            if let Some((frx, fry)) = fin {
                if !anchored {
                    rx = frx;
                    ry = fry;
                }
            }
            out.push((*z, rx, ry, *cy, *n));
        }
        let keep4 = secs[0].len() == 4;
        let mut res: Vec<Vec<f64>> = out
            .iter()
            .map(|(z, rx, ry, cy, n)| {
                if keep4 {
                    vec![*z, *rx, *ry, *cy]
                } else {
                    vec![*z, *rx, *ry, *cy, *n]
                }
            })
            .collect();
        let reverse = secs[0][0] > secs[secs.len() - 1][0];
        res.sort_by(|a, b| {
            if reverse {
                b[0].partial_cmp(&a[0]).unwrap()
            } else {
                a[0].partial_cmp(&b[0]).unwrap()
            }
        });
        res
    };
    let new_torso = process(&torso, &t_rows);
    let new_head = process(&head, &h_rows);
    spec["torso_sections"] = Value::Array(
        new_torso
            .iter()
            .map(|r| Value::Array(r.iter().map(|x| json!(x)).collect()))
            .collect(),
    );
    spec["head_sections"] = Value::Array(
        new_head
            .iter()
            .map(|r| Value::Array(r.iter().map(|x| json!(x)).collect()))
            .collect(),
    );
}

// ---------------------------------------------------------- weights
fn w_torso(z: f64, zs: f64) -> Weights {
    let chain: [(&str, f64); 6] = [
        ("mixamorig:Hips", -1.0),
        ("mixamorig:Spine", 0.98 * zs),
        ("mixamorig:Spine1", 1.10 * zs),
        ("mixamorig:Spine2", 1.22 * zs),
        ("mixamorig:Neck", 1.42 * zs),
        ("mixamorig:Head", 1.475 * zs),
    ];
    for i in 0..chain.len() - 1 {
        let (b1, z1) = chain[i + 1];
        if z < z1 - 0.025 {
            return vec![(chain[i].0.to_string(), 1.0)];
        }
        if z <= z1 + 0.025 {
            let fr = sstep(z1 - 0.025, z1 + 0.025, z);
            return vec![(chain[i].0.to_string(), 1.0 - fr), (b1.to_string(), fr)];
        }
    }
    vec![(chain[chain.len() - 1].0.to_string(), 1.0)]
}

fn w_leg(z: f64, side: &str, zs: f64) -> Weights {
    let up = format!("mixamorig:{side}UpLeg");
    let leg = format!("mixamorig:{side}Leg");
    let foot = format!("mixamorig:{side}Foot");
    let hips = "mixamorig:Hips".to_string();
    let f_hip = sstep(0.80 * zs, 0.88 * zs, z);
    let rem = 1.0 - f_hip;
    let f_leg = sstep(0.42 * zs, 0.55 * zs, z);
    let rem2 = rem * (1.0 - f_leg);
    let f_foot = 1.0 - sstep(0.08 * zs, 0.17 * zs, z);
    let all: Vec<(String, f64)> = vec![
        (hips, f_hip),
        (up, rem * f_leg),
        (leg, rem2 * (1.0 - f_foot)),
        (foot, rem2 * f_foot),
    ];
    all.into_iter().filter(|(_, v)| *v > 1e-4).collect()
}

fn w_head(z: f64, zs: f64) -> Weights {
    if z >= 1.50 * zs {
        return vec![("mixamorig:Head".to_string(), 1.0)];
    }
    let fr = sstep(1.458 * zs, 1.50 * zs, z);
    vec![
        ("mixamorig:Neck".to_string(), 1.0 - fr),
        ("mixamorig:Head".to_string(), fr),
    ]
}

// ---------------------------------------------------------- torso
fn build_torso(ctx: &Ctx, rec: &mut Rec) -> (Part, Vec<Vec<u32>>) {
    let secs = to_sections(&rows_of(get(&ctx.spec, "torso_sections")));
    let bust = get(&ctx.spec, "bust");
    let (amp, bz, bsig) = (
        f(get(bust, "amp")),
        f(get(bust, "z")),
        f(get(bust, "sigma")),
    );
    let mut p = Part::new("torso");
    let rings = loft(
        &mut p,
        &secs,
        &|_si, _k, _upper| "Skin".to_string(),
        Some(&|_si, _k, _th, _co| "SKIN".to_string()),
        Some(&|_si, _k, _th, co: &V3| w_torso(co.z(), ctx.zs)),
        true,
        false,
        0.0,
    );
    for i in 0..p.verts.len() {
        let v = p.verts[i];
        let fr = (-v.y().atan2(v.x()).sin()).max(0.0);
        let d = amp * gauss(v.z(), bz, bsig) * fr * fr;
        if d > 0.0 {
            p.verts[i] = v + V3::new(0.0, -d, 0.0);
        }
    }
    rec.parts.insert(
        "torso".into(),
        json!({"verts": p.verts.len(), "faces": p.faces.len()}),
    );
    rec.weld_rings
        .insert("neck_body_ring_verts".into(), json!(24));
    (p, rings)
}

fn build_pelvis_legs(ctx: &Ctx, rec: &mut Rec) -> Part {
    let zs = ctx.zs;
    let mut p = Part::new("pelvis");
    let secs = to_sections(&rows_of(get(&ctx.spec, "pelvis_sections")));
    let leg_mat = ctx.spec.get("leg_mat").map(|v| s(v));
    let wfn = |_si: usize, _k: u32, _th: f64, co: &V3| -> Weights {
        if co.z() >= 0.86 * zs {
            return w_torso(co.z(), zs);
        }
        let side = if co.x() >= 0.0 { "Left" } else { "Right" };
        let wl = w_leg(co.z(), side, zs);
        let fr = sstep(0.80 * zs, 0.86 * zs, co.z());
        let mut out: Weights = vec![("mixamorig:Hips".to_string(), fr)];
        for (k2, v2) in wl {
            if k2 != "mixamorig:Hips" {
                out.push((k2, v2 * (1.0 - fr)));
            }
        }
        out.into_iter().filter(|(_, v)| *v > 1e-4).collect()
    };
    let lm = leg_mat.clone();
    loft(
        &mut p,
        &secs,
        &|_si, _k, _u| lm.clone().unwrap_or_else(|| "Skin".to_string()),
        None,
        Some(&wfn),
        true,
        false,
        0.0,
    );
    let leg = get(&ctx.spec, "leg");
    let leg_secs_raw = rows_of(get(leg, "sections"));
    let ring_segments = f(get(leg, "ring_segments")) as u32;
    let hip_x = f(get(leg, "hip_x"));
    let shoe_below = f(get(leg, "shoe_below_z"));
    let leg_mat_top = ctx
        .spec
        .get("leg_mat_top")
        .map(|v| f(v))
        .unwrap_or(0.94 * zs);
    let leg_mat_bottom = ctx.spec.get("leg_mat_bottom").map(|v| f(v)).unwrap_or(0.0);
    for (side_sign, side) in [(1.0, "Left"), (-1.0, "Right")] {
        let lsecs: Vec<Section> = leg_secs_raw
            .iter()
            .map(|r| (r[0], r[1], r[2], r[3], ring_segments))
            .collect();
        let mut lp = Part::new(&format!("leg_{side}"));
        let cx = side_sign * hip_x;
        let secs_z: Vec<f64> = leg_secs_raw.iter().map(|r| r[0]).collect();
        let lm2 = leg_mat.clone();
        let mfn = |si: usize, _k: u32, _u: bool| -> String {
            if secs_z[si] <= shoe_below {
                return "Shoe".to_string();
            }
            if let Some(m) = &lm2 {
                if secs_z[si] <= leg_mat_top && secs_z[si] >= leg_mat_bottom {
                    return m.clone();
                }
            }
            "Skin".to_string()
        };
        let wfn2 = |_si: usize, _k: u32, _th: f64, co: &V3| -> Weights {
            let mut w = w_leg(co.z(), side, zs);
            if co.z() < 0.05 && co.y() < -0.05 {
                let tb = format!("mixamorig:{side}ToeBase");
                let ft = format!("mixamorig:{side}Foot");
                let fv_ = w
                    .iter()
                    .find(|(k, _)| *k == ft)
                    .map(|(_, v)| *v)
                    .unwrap_or(0.0);
                // Python: w[tb] = w.get(ft, 0) * 0.6 (assigns in
                // place if present, else appends); w[ft] *= 0.4.
                match w.iter_mut().find(|(k, _)| *k == tb) {
                    Some(e) => e.1 = fv_ * 0.6,
                    None => w.push((tb, fv_ * 0.6)),
                }
                if let Some(e) = w.iter_mut().find(|(k, _)| *k == ft) {
                    e.1 = fv_ * 0.4;
                }
            }
            w
        };
        loft(&mut lp, &lsecs, &mfn, None, Some(&wfn2), false, true, 0.0);
        for v in lp.verts.iter_mut() {
            *v = V3::new(v.x() + cx, v.y(), v.z());
        }
        p.merge(&lp);
    }
    rec.parts.insert(
        "pelvis_legs".into(),
        json!({"verts": p.verts.len(), "faces": p.faces.len()}),
    );
    p
}

fn build_arm(ctx: &Ctx, side_sign: f64, side: &str, rec: &mut Rec) -> (Part, Vec<u32>, V3) {
    let arm = get(&ctx.spec, "arm");
    let mir = |p: &[f64]| V3::new(side_sign * p[0], p[1], p[2]);
    let sv = mir(&fv(get(arm, "shoulder")));
    let ev = mir(&fv(get(arm, "elbow")));
    let wv = mir(&fv(get(arm, "wrist")));
    let radii = fv(get(arm, "radii"));
    let n = f(get(arm, "ring_segments")) as u32;
    let mut pts: Vec<V3> = Vec::new();
    for t in 0..4 {
        pts.push(sv.lerp(&ev, (t as f64) / 3.0));
    }
    for t in 1..5 {
        pts.push(ev.lerp(&wv, (t as f64) / 4.0));
    }
    let mut frames: Vec<TubeFrame> = Vec::new();
    for (i, c) in pts.iter().enumerate() {
        let tan = if i == 0 {
            pts[1] - pts[0]
        } else if i == pts.len() - 1 {
            pts[pts.len() - 1] - pts[pts.len() - 2]
        } else {
            pts[i + 1] - pts[i - 1]
        };
        let (nrm, binm) = frame_at(&tan);
        frames.push(TubeFrame {
            centre: *c,
            n: nrm,
            b: binm,
            r: radii[i],
            segs: n,
            axis: tan.normalized(),
            flare: 0.0,
        });
    }
    let sh = format!("mixamorig:{side}Shoulder");
    let ar = format!("mixamorig:{side}Arm");
    let fa = format!("mixamorig:{side}ForeArm");
    let ha = format!("mixamorig:{side}Hand");
    let ring_w: Vec<Weights> = vec![
        vec![("mixamorig:Spine2".to_string(), 0.5), (sh.clone(), 0.5)],
        vec![(sh.clone(), 0.45), (ar.clone(), 0.55)],
        vec![(ar.clone(), 1.0)],
        vec![(ar.clone(), 0.55), (fa.clone(), 0.45)],
        vec![(fa.clone(), 1.0)],
        vec![(fa.clone(), 1.0)],
        vec![(fa.clone(), 0.8), (ha.clone(), 0.2)],
        vec![(fa.clone(), 0.45), (ha.clone(), 0.55)],
    ];
    let mut p = Part::new(&format!("arm_{side}"));
    let rings = tube(
        &mut p,
        &frames,
        &|_fi, _k| "Skin".to_string(),
        None,
        Some(&|fi: usize, _k: u32, _a: f64, _co: &V3| ring_w[fi].clone()),
        true,
        false,
    );
    rec.parts.insert(
        format!("arm_{side}"),
        json!({"verts": p.verts.len(), "faces": p.faces.len()}),
    );
    let last = rings[rings.len() - 1].clone();
    (p, last, wv)
}

// ---------------------------------------------------------- head
fn disc(p: &mut Part, centre: V3, r: f64, zone: &str, mat: &str, bone: &str, n: u32) -> Vec<u32> {
    let w: Weights = vec![(bone.to_string(), 1.0)];
    let ci = p.add_vert(centre, zone, &w, (0.5, 0.5));
    let mut ring = Vec::new();
    for kj in 0..n {
        let a = 2.0 * PI * (kj as f64) / (n as f64);
        ring.push(p.add_vert(
            centre + V3::new(r * a.cos(), 0.0, r * a.sin()),
            zone,
            &w,
            (0.5 + 0.5 * a.cos(), 0.5 + 0.5 * a.sin()),
        ));
    }
    for kj in 0..n {
        let k2 = (kj + 1) % n;
        p.add_face(&[ci, ring[k2 as usize], ring[kj as usize]], mat);
    }
    ring
}

fn build_head(ctx: &Ctx, rec: &mut Rec) -> (Part, HashMap<u32, V3>, Vec<u32>) {
    let (zs, rs) = (ctx.zs, ctx.rs);
    let fc = get(&ctx.spec, "face");
    let (ex, ez) = (f(get(fc, "eye_x")), f(get(fc, "eye_z")));
    let mouth_z = f(get(fc, "mouth_z"));
    let brow_z = f(get(fc, "brow_z"));
    let secs_rows = rows_of(get(&ctx.spec, "head_sections"));
    let secs = to_sections(&secs_rows);
    let mut p = Part::new("head");
    let rings = loft(
        &mut p,
        &secs,
        &|_si, _k, _u| "Skin".to_string(),
        None,
        Some(&|_si: usize, _k: u32, _th: f64, co: &V3| w_head(co.z(), zs)),
        false,
        true,
        0.0,
    );
    // sculpt
    for i in 0..p.verts.len() {
        let v = p.verts[i];
        let th = v.y().atan2(v.x());
        let front = (-th.sin()).max(0.0);
        if front < 0.25 {
            continue;
        }
        let mut d = V3::zero();
        d.0[1] -= 0.0115 * gauss(v.z(), 1.554 * zs, 0.0095) * gauss(th, -PI / 2.0, 0.17);
        d.0[1] -= 0.0035 * gauss(v.z(), 1.568 * zs, 0.010) * gauss(th, -PI / 2.0, 0.13);
        d.0[1] -= 0.0038 * gauss(v.z(), mouth_z, 0.006) * gauss(th, -PI / 2.0, 0.30);
        d.0[1] -= 0.0042 * gauss(v.z(), 1.480 * zs, 0.006) * gauss(th, -PI / 2.0, 0.26);
        for s in [1.0, -1.0] {
            let dd = ((v.x() - s * ex) * (v.x() - s * ex) + (v.z() - ez) * (v.z() - ez)).sqrt();
            d.0[1] += 0.0038 * gauss(dd, 0.0, 0.014) * front;
        }
        p.verts[i] = v + d;
    }
    // zones from the artefact's own section rings
    let szs: Vec<f64> = secs_rows.iter().map(|r| r[0]).collect();
    let mlo = szs
        .iter()
        .copied()
        .filter(|z| *z < mouth_z)
        .fold(f64::NEG_INFINITY, f64::max);
    let mhi = szs
        .iter()
        .copied()
        .filter(|z| *z > mouth_z)
        .fold(f64::INFINITY, f64::min);
    let elo = szs
        .iter()
        .copied()
        .filter(|z| *z < ez - 0.001)
        .fold(f64::NEG_INFINITY, f64::max);
    for i in 0..p.verts.len() {
        let v = p.verts[i];
        let mut zone = "SKIN".to_string();
        if v.y() < -0.038 {
            for (sgn, nm) in [(1.0, "L"), (-1.0, "R")] {
                if (v.x() - sgn * ex).abs() <= 0.022 && v.z() >= elo - 0.001 {
                    zone = if v.z() >= ez - 0.001 {
                        format!("LID_U_{nm}")
                    } else {
                        format!("LID_L_{nm}")
                    };
                }
            }
        }
        if v.x().abs() <= 0.021 && v.z() >= mlo - 0.001 && v.z() <= mhi + 0.001 && v.y() < -0.040 {
            zone = "LIP".to_string();
        }
        p.zones[i] = zone;
    }
    // lip material on faces spanning the two lip rings
    for fi in 0..p.faces.len() {
        let idxs = p.faces[fi].0.clone();
        let mut c = V3::zero();
        for &ix in &idxs {
            c = c + p.verts[ix as usize];
        }
        c = c * (1.0 / idxs.len() as f64);
        if c.x().abs() <= 0.019 && c.z() > mlo && c.z() < mhi && c.y() < -0.044 {
            p.faces[fi].1 = "Lip".to_string();
        }
    }
    // eye assemblies, lashes, brows, ears
    let mut heart_targets: HashMap<u32, V3> = HashMap::new();
    let eb_r = f(get(fc, "eyeball_r"));
    let eb_cy = f(get(fc, "eyeball_centre_y"));
    let iris_r = f(get(fc, "iris_r"));
    let pupil_r = f(get(fc, "pupil_r"));
    for (sgn, nm) in [(1.0, "L"), (-1.0, "R")] {
        let eb = format!("mixamorig:{}Eye", if sgn > 0.0 { "Left" } else { "Right" });
        let c = V3::new(sgn * ex, eb_cy, ez);
        let (lat_n, lon_n) = (7u32, 12u32);
        let base0 = p.verts.len() as u32;
        let w_eb: Weights = vec![(eb.clone(), 1.0)];
        for li in 0..=lat_n {
            let t = PI * (li as f64) / (lat_n as f64);
            let rr = eb_r * t.sin();
            let yy = -eb_r * t.cos();
            for kj in 0..lon_n {
                let a = 2.0 * PI * (kj as f64) / (lon_n as f64);
                let co = c + V3::new(rr * a.cos(), yy, rr * a.sin());
                p.add_vert(
                    co,
                    "EYE_S",
                    &w_eb,
                    ((kj as f64) / (lon_n as f64), (li as f64) / (lat_n as f64)),
                );
            }
        }
        for li in 0..lat_n {
            for kj in 0..lon_n {
                let a0 = base0 + li * lon_n + kj;
                let a1 = base0 + li * lon_n + (kj + 1) % lon_n;
                let b0 = base0 + (li + 1) * lon_n + kj;
                let b1 = base0 + (li + 1) * lon_n + (kj + 1) % lon_n;
                p.add_face(&[a0, b0, b1, a1], "Sclera");
            }
        }
        let ci_disc = c + V3::new(0.0, -0.0118, 0.0);
        disc(&mut p, ci_disc, iris_r, "EYE_I", "Iris", &eb, 14);
        disc(
            &mut p,
            ci_disc + V3::new(0.0, -0.0011, 0.0),
            pupil_r,
            "PUPIL",
            "Pupil",
            &eb,
            14,
        );
        disc(
            &mut p,
            ci_disc + V3::new(sgn * -0.0021, -0.0006, 0.0031),
            0.0016,
            "EYE_I",
            "Sclera",
            &eb,
            14,
        );
        // heart: collapsed at pupil centre in basis; targets stored
        let hcen = ci_disc + V3::new(0.0, -0.0016, 0.0);
        let hci = p.add_vert(hcen, "HEART", &w_eb, (0.5, 0.5));
        let hn = 14u32;
        for kj in 0..hn {
            let t = 2.0 * PI * (kj as f64) / (hn as f64);
            let hx = 16.0 * t.sin().powi(3);
            let hy =
                13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            let tgt = hcen + V3::new(hx * 0.00021, 0.0, hy * 0.00021);
            let vi = p.add_vert(hcen, "HEART", &w_eb, (0.5, 0.5));
            heart_targets.insert(vi, tgt);
        }
        let hring: Vec<u32> = ((hci + 1)..(hci + 1 + hn)).collect();
        for kj in 0..hn {
            let k2 = (kj + 1) % hn;
            p.add_face(&[hci, hring[k2 as usize], hring[kj as usize]], "Heart");
        }
        // lashes
        for upper in [true, false] {
            let zone = if upper {
                format!("LASH_U_{nm}")
            } else {
                format!("LASH_D_{nm}")
            };
            let rad = if upper { 0.0148 } else { 0.0138 };
            let wid = if upper { 0.0013 } else { 0.0007 };
            let (a0, a1) = if upper {
                (0.10, PI - 0.10)
            } else {
                (PI + 0.25, 2.0 * PI - 0.25)
            };
            let steps = 10u32;
            let w_head1: Weights = vec![("mixamorig:Head".to_string(), 1.0)];
            let mut prev: Option<(u32, u32)> = None;
            for si in 0..=steps {
                let a = a0 + (a1 - a0) * (si as f64) / (steps as f64);
                let lx = a.cos() * rad * 1.18;
                let lz = a.sin() * rad * 0.82;
                let mut ctr = V3::new(c.x() + lx, 0.0, c.z() + lz);
                let fx = ctr.x() / 0.0705;
                let fz = (ctr.z() - 1.578) / 0.052;
                let sy = -0.0605 * (1.0 - fx * fx * 0.55 - fz * fz).max(0.05).sqrt() - 0.0008;
                ctr.0[1] = sy;
                let na = V3::new(a.cos() * 1.18, 0.0, a.sin() * 0.82).normalized();
                let v_in = p.add_vert(
                    ctr - na * wid,
                    &zone,
                    &w_head1,
                    ((si as f64) / (steps as f64), 0.0),
                );
                let v_out = p.add_vert(
                    ctr + na * wid,
                    &zone,
                    &w_head1,
                    ((si as f64) / (steps as f64), 0.05),
                );
                if let Some((p0, p1)) = prev {
                    p.add_face(&[p0, v_in, v_out, p1], "Lash");
                }
                prev = Some((v_in, v_out));
            }
        }
        // brow ribbon
        {
            let steps = 8u32;
            let w_head1: Weights = vec![("mixamorig:Head".to_string(), 1.0)];
            let mut prev: Option<(u32, u32)> = None;
            for si in 0..=steps {
                let t = (si as f64) / (steps as f64);
                let bx = sgn * (0.011 + 0.041 * t);
                let bz = brow_z + 0.0042 * (PI * t).sin() - 0.0015 * t;
                let fx = bx / 0.0695;
                let fz = (bz - 1.578) / 0.052;
                let by = -0.0595 * (1.0 - fx * fx * 0.6 - fz * fz).max(0.05).sqrt() - 0.0012;
                let zone = format!("BROW_{nm}");
                let v0 = p.add_vert(V3::new(bx, by, bz - 0.0015), &zone, &w_head1, (t, 0.0));
                let v1 = p.add_vert(
                    V3::new(bx, by - 0.0006, bz + 0.0015),
                    &zone,
                    &w_head1,
                    (t, 0.05),
                );
                if let Some((p0, p1)) = prev {
                    p.add_face(&[p0, v0, v1, p1], "Brow");
                }
                prev = Some((v0, v1));
            }
        }
        // ear
        {
            let ec = V3::new(sgn * 0.0695 * rs, -0.002 * rs, 1.566 * zs);
            let b0 = p.verts.len() as u32;
            let w_head1: Weights = vec![("mixamorig:Head".to_string(), 1.0)];
            for li in 0..5u32 {
                let t = PI * (li as f64) / 4.0;
                let cz = 0.014 * zs * t.cos();
                let rxr = 0.005 * rs * t.sin();
                let ryr = 0.008 * rs * t.sin();
                for kj in 0..8u32 {
                    let a = 2.0 * PI * (kj as f64) / 8.0;
                    let co = ec + V3::new(rxr * a.cos(), ryr * a.sin(), cz);
                    p.add_vert(co, "SKIN", &w_head1, ((kj as f64) / 8.0, (li as f64) / 4.0));
                }
            }
            for li in 0..4u32 {
                for kj in 0..8u32 {
                    let a0 = b0 + li * 8 + kj;
                    let a1 = b0 + li * 8 + (kj + 1) % 8;
                    let b1 = b0 + (li + 1) * 8 + kj;
                    let b2 = b0 + (li + 1) * 8 + (kj + 1) % 8;
                    p.add_face(&[a0, a1, b2, b1], "Skin");
                }
            }
        }
    }
    // teeth + mouth interior
    {
        let tc = V3::new(0.0, -0.0508, 1.5160 * zs);
        let w_head1: Weights = vec![("mixamorig:Head".to_string(), 1.0)];
        let mut tv: Vec<u32> = Vec::new();
        for dx in [-0.0105, 0.0105] {
            for dy in [-0.0012, 0.0012] {
                for dz in [-0.0028, 0.0028] {
                    tv.push(p.add_vert(tc + V3::new(dx, dy, dz), "TEETH", &w_head1, (0.5, 0.5)));
                }
            }
        }
        let quads: [[usize; 4]; 6] = [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ];
        for q in quads {
            let idxs: Vec<u32> = q.iter().map(|&i| tv[i]).collect();
            p.add_face(&idxs, "Teeth");
        }
        let mci = p.add_vert(
            V3::new(0.0, -0.0498, 1.5135 * zs),
            "MOUTH_IN",
            &w_head1,
            (0.5, 0.5),
        );
        let mut mring: Vec<u32> = Vec::new();
        for kj in 0..12u32 {
            let a = 2.0 * PI * (kj as f64) / 12.0;
            mring.push(p.add_vert(
                V3::new(0.0085 * a.cos(), -0.0498, 1.5135 * zs + 0.0058 * a.sin()),
                "MOUTH_IN",
                &w_head1,
                (0.5, 0.5),
            ));
        }
        for kj in 0..12u32 {
            let k2 = (kj + 1) % 12;
            p.add_face(&[mci, mring[k2 as usize], mring[kj as usize]], "Mouth");
        }
    }
    rec.parts.insert(
        "head".into(),
        json!({"verts": p.verts.len(), "faces": p.faces.len()}),
    );
    rec.weld_rings
        .insert("neck_head_ring_verts".into(), json!(24));
    // freckles
    if ctx
        .spec
        .get("freckles")
        .map(|v| !v.is_null() && v.as_bool() != Some(false))
        .unwrap_or(false)
    {
        let spots: [(f64, f64); 14] = [
            (-0.034, -0.030),
            (-0.027, -0.033),
            (-0.020, -0.029),
            (-0.013, -0.032),
            (0.013, -0.032),
            (0.020, -0.029),
            (0.027, -0.033),
            (0.034, -0.030),
            (-0.006, -0.021),
            (0.006, -0.021),
            (-0.030, -0.041),
            (-0.023, -0.043),
            (0.023, -0.043),
            (0.030, -0.041),
        ];
        for (fx, dz) in spots {
            let fz = ez + dz;
            // first-min over the head section rows
            let mut row = &secs_rows[0];
            let mut best = f64::INFINITY;
            for r in &secs_rows {
                let d = (r[0] - fz).abs();
                if d < best {
                    best = d;
                    row = r;
                }
            }
            let fy = row[3] - row[2] * (1.0 - (fx / row[1]).powi(2)).max(0.02).sqrt() - 0.0008;
            let w = w_head(fz, zs);
            let cen = p.add_vert(V3::new(fx, fy, fz), "SKIN", &w, (0.5, 0.5));
            let mut ring: Vec<u32> = Vec::new();
            for k in 0..6u32 {
                let a = 2.0 * PI * (k as f64) / 6.0;
                ring.push(p.add_vert(
                    V3::new(fx + 0.0016 * a.cos(), fy - 0.0002, fz + 0.0016 * a.sin()),
                    "SKIN",
                    &w,
                    (0.5, 0.5),
                ));
            }
            for k in 0..6u32 {
                let k2 = (k + 1) % 6;
                p.add_face(&[cen, ring[k as usize], ring[k2 as usize]], "Freckle");
            }
        }
    }
    let ring0 = rings[0].clone();
    (p, heart_targets, ring0)
}

// ---------------------------------------------------------- hands
type HandJoints = HashMap<String, [V3; 4]>;

fn rot_rodrigues(v: &V3, axis: &V3, ang: f64) -> V3 {
    *v * ang.cos() + axis.cross(v) * ang.sin() + *axis * (axis.dot(v) * (1.0 - ang.cos()))
}

fn build_hand(ctx: &Ctx, w: V3, rec: &mut Rec) -> (Part, HandJoints, Vec<u32>) {
    let hd = get(&ctx.spec, "hand");
    let wrist_segs = f(get(hd, "wrist_ring_segments")) as u32;
    let finger_segs = f(get(hd, "finger_ring_segments")) as u32;
    let flare = f(get(hd, "flare"));
    let curl_deg = fv(get(hd, "joint_curl_deg"));
    let mut p = Part::new("hand");
    let secs: Vec<Section> = vec![
        (w.z() - 0.082, 0.035, 0.0130, w.y(), wrist_segs),
        (w.z() - 0.055, 0.036, 0.0140, w.y(), wrist_segs),
        (w.z() - 0.028, 0.034, 0.0135, w.y(), wrist_segs),
        (w.z(), 0.030, 0.0135, w.y(), wrist_segs),
    ];
    let palm_w = |si: usize, _k: u32, _th: f64, _co: &V3| -> Weights {
        if si == secs.len() - 1 {
            vec![
                ("mixamorig:LeftForeArm".to_string(), 0.45),
                ("mixamorig:LeftHand".to_string(), 0.55),
            ]
        } else {
            vec![("mixamorig:LeftHand".to_string(), 1.0)]
        }
    };
    let rings = loft(
        &mut p,
        &secs,
        &|_si, _k, _u| "Skin".to_string(),
        Some(&|_si: usize, _k: u32, _th: f64, _co: &V3| "PALM".to_string()),
        Some(&palm_w),
        true,
        false,
        0.0,
    );
    for v in p.verts.iter_mut() {
        *v = V3::new(v.x() + w.x(), v.y(), v.z());
    }
    let wrist_ring = rings[rings.len() - 1].clone();
    let mut joints: HandJoints = HashMap::new();
    let mut finger_rings: HashMap<String, Vec<Vec<u32>>> = HashMap::new();
    let flex_axis = V3::new(-1.0, 0.0, 0.0);
    let fingers = get(hd, "fingers");
    let finger_keys: Vec<String> = match fingers {
        Value::Object(m) => m.keys().cloned().collect(),
        _ => panic!("hand.fingers must be an object"),
    };
    for fname in &finger_keys {
        let fs = get(fingers, fname);
        let base = w + V3(fv3(get(fs, "base")));
        let d0 = V3(fv3(get(fs, "dir"))).normalized();
        let lens = fv(get(fs, "lengths"));
        let curl = [curl_deg[0].to_radians(), curl_deg[1].to_radians()];
        let d1 = rot_rodrigues(&d0, &flex_axis, curl[0]);
        let d2 = rot_rodrigues(&d1, &flex_axis, curl[1]);
        let j0 = base;
        let j1 = j0 + d0 * lens[0];
        let j2 = j1 + d1 * lens[1];
        let j3 = j2 + d2 * lens[2];
        joints.insert(fname.clone(), [j0, j1, j2, j3]);
        let r = f(get(fs, "radius"));
        let path: Vec<(V3, f64)> = vec![
            (j0 - d0 * 0.010, r * 1.02),
            (j0 + d0 * (lens[0] * 0.45), r * 0.97),
            (j1, r * 1.0),
            (j1 + d1 * (lens[1] * 0.45), r * 0.92),
            (j2, r * 0.95),
            (j2 + d2 * (lens[2] * 0.5), r * 0.84),
            (j2 + d2 * (lens[2] * 0.92), r * 0.60),
            (j3, r * 0.30),
        ];
        let mut frames: Vec<TubeFrame> = Vec::new();
        for (ci, (c, rr)) in path.iter().enumerate() {
            let tan = if ci == 0 {
                path[1].0 - path[0].0
            } else if ci == path.len() - 1 {
                path[path.len() - 1].0 - path[path.len() - 2].0
            } else {
                path[ci + 1].0 - path[ci - 1].0
            };
            let (nrm, binm) = frame_at(&tan);
            let fl = if ci == 2 || ci == 4 {
                -(flare - 1.0)
            } else {
                0.0
            };
            frames.push(TubeFrame {
                centre: *c,
                n: nrm,
                b: binm,
                r: *rr,
                segs: finger_segs,
                axis: tan.normalized(),
                flare: fl,
            });
        }
        let cap = capitalize(fname);
        let b1 = format!("mixamorig:LeftHand{cap}1");
        let b2 = format!("mixamorig:LeftHand{cap}2");
        let b3 = format!("mixamorig:LeftHand{cap}3");
        let ha = "mixamorig:LeftHand".to_string();
        let ring_w: Vec<Weights> = vec![
            vec![(ha.clone(), 0.35), (b1.clone(), 0.65)],
            vec![(b1.clone(), 1.0)],
            vec![(b1.clone(), 0.5), (b2.clone(), 0.5)],
            vec![(b2.clone(), 1.0)],
            vec![(b2.clone(), 0.5), (b3.clone(), 0.5)],
            vec![(b3.clone(), 1.0)],
            vec![(b3.clone(), 1.0)],
            vec![(b3.clone(), 1.0)],
        ];
        let fr = tube(
            &mut p,
            &frames,
            &|_fi, _k| "Skin".to_string(),
            Some(&|_fi: usize, _k: u32, _a: f64, _co: &V3| "FINGER".to_string()),
            Some(&|fi: usize, _k: u32, _a: f64, _co: &V3| ring_w[fi].clone()),
            false,
            true,
        );
        finger_rings.insert(fname.clone(), fr);
    }
    // webbing between adjacent finger bases
    let order = ["index", "middle", "ring", "pinky"];
    for (a_name, b_name) in order.iter().zip(order.iter().skip(1)) {
        let ra = finger_rings[*a_name][0].clone();
        let rb = finger_rings[*b_name][0].clone();
        let ca = joints[*a_name][0];
        let cb = joints[*b_name][0];
        let ka = first_min(&ra, |&ix| (p.verts[ix as usize] - cb).length());
        let kb = first_min(&rb, |&ix| (p.verts[ix as usize] - ca).length());
        let ra1 = finger_rings[*a_name][1].clone();
        let rb1 = finger_rings[*b_name][1].clone();
        let ka1 = first_min(&ra1, |&ix| (p.verts[ix as usize] - cb).length());
        let kb1 = first_min(&rb1, |&ix| (p.verts[ix as usize] - ca).length());
        p.add_face(&[ra[ka], rb[kb], rb1[kb1]], "Skin");
        p.add_face(&[ra[ka], rb1[kb1], ra1[ka1]], "Skin");
        rec.webbing_tris += 2;
    }
    (p, joints, wrist_ring)
}

/// Python `min(range, key=...)`: the FIRST index attaining the
/// minimum.
fn first_min<T: Copy>(items: &[T], key: impl Fn(&T) -> f64) -> usize {
    let mut best = 0usize;
    let mut best_v = f64::INFINITY;
    for (i, it) in items.iter().enumerate() {
        let v = key(it);
        if v < best_v {
            best_v = v;
            best = i;
        }
    }
    best
}

fn fv3(v: &Value) -> [f64; 3] {
    let a = fv(v);
    [a[0], a[1], a[2]]
}

fn capitalize(sname: &str) -> String {
    let mut c = sname.chars();
    match c.next() {
        Some(ch) => ch.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn mirror_part(p: &Part, rename: &[(&str, &str)]) -> Part {
    let mut q = Part::new(&format!("{}_mirrored", p.name));
    for ((v, z), (w, uv)) in p
        .verts
        .iter()
        .zip(p.zones.iter())
        .zip(p.weights.iter().zip(p.uvs.iter()))
    {
        let mut nw: Weights = Vec::new();
        for (k2, v2) in w {
            let mut nk = k2.clone();
            for (a, b) in rename {
                nk = nk.replace(a, b);
            }
            nw.push((nk, *v2));
        }
        q.add_vert(V3::new(-v.x(), v.y(), v.z()), z, &nw, *uv);
    }
    for (idxs, mat) in &p.faces {
        let mut rev: Vec<u32> = idxs.clone();
        rev.reverse();
        q.add_face(&rev, mat);
    }
    q
}

// ---------------------------------------------------------- hair
fn hw(co: &V3) -> Weights {
    let fr = sstep(1.02, 1.52, co.z());
    vec![
        ("mixamorig:Head".to_string(), fr),
        ("mixamorig:Spine2".to_string(), 1.0 - fr),
    ]
}

fn tube_from_pts(p: &mut Part, pts: &[(V3, f64)], segs: u32, mat: &str) {
    let mut frames: Vec<TubeFrame> = Vec::new();
    let last = pts.len() - 1;
    for (ci, (c, rr)) in pts.iter().enumerate() {
        let hi = if ci + 1 <= last { ci + 1 } else { last };
        let lo = if ci >= 1 { ci - 1 } else { 0 };
        let tan = pts[hi].0 - pts[lo].0;
        let (nrm, binm) = frame_at(&tan);
        frames.push(TubeFrame {
            centre: *c,
            n: nrm,
            b: binm,
            r: *rr,
            segs,
            axis: tan.normalized(),
            flare: 0.0,
        });
    }
    tube(
        p,
        &frames,
        &|_fi, _k| mat.to_string(),
        Some(&|_fi: usize, _k: u32, _a: f64, _co: &V3| "HAIR".to_string()),
        Some(&|_fi: usize, _k: u32, _a: f64, co: &V3| hw(co)),
        true,
        true,
    );
}

fn build_hair(ctx: &Ctx, rec: &mut Rec) -> Part {
    let style = ctx
        .spec
        .get("hair_style")
        .map(|v| s(v))
        .unwrap_or_else(|| "waves".to_string());
    let mut p = Part::new("hair");
    let c_cap = V3::new(0.0, 0.004, 1.585);
    let r_cap = V3::new(0.080, 0.070, 0.115);
    // scalp cap
    {
        let (lat_n, lon_n) = (9u32, 20u32);
        let mut grid: HashMap<(u32, u32), u32> = HashMap::new();
        for li in 0..=lat_n {
            let t = (PI * 0.58) * (li as f64) / (lat_n as f64);
            for kj in 0..lon_n {
                let a = 2.0 * PI * (kj as f64) / (lon_n as f64);
                let d = V3::new(t.sin() * a.cos(), t.sin() * a.sin(), t.cos());
                let co = c_cap + V3::new(d.x() * r_cap.x(), d.y() * r_cap.y(), d.z() * r_cap.z());
                if co.y() < -0.045 && co.z() < 1.60 {
                    continue;
                }
                let w = hw(&co);
                let idx = p.add_vert(
                    co,
                    "HAIR",
                    &w,
                    ((kj as f64) / (lon_n as f64), (li as f64) / (lat_n as f64)),
                );
                grid.insert((li, kj), idx);
            }
        }
        for li in 0..lat_n {
            for kj in 0..lon_n {
                let ks = [
                    (li, kj),
                    (li, (kj + 1) % lon_n),
                    (li + 1, (kj + 1) % lon_n),
                    (li + 1, kj),
                ];
                if ks.iter().all(|k| grid.contains_key(k)) {
                    let face: Vec<u32> = ks.iter().map(|k| grid[k]).collect();
                    p.add_face(&face, "Hair");
                }
            }
        }
    }
    // fringe curtain
    {
        let (steps_u, steps_v) = (16u32, 3u32);
        let rows_n = if style != "scraped" { steps_v + 1 } else { 0 };
        let mut prev_row: Option<Vec<u32>> = None;
        for vi in 0..rows_n {
            let mut row: Vec<u32> = Vec::new();
            for ui in 0..=steps_u {
                let a = (-72.0 + 144.0 * (ui as f64) / (steps_u as f64)).to_radians();
                let top = V3::new(a.sin() * 0.0735, -a.cos() * 0.0625 + 0.004, 1.640);
                let zz = if style == "hime" {
                    1.640 - 0.052 * ((vi as f64) / (steps_v as f64))
                } else if style == "bob_messy" {
                    1.640
                        - (0.042 - 0.015 * (a * 3.7).sin().abs()) * ((vi as f64) / (steps_v as f64))
                } else {
                    1.640
                        - (0.042 - 0.006 * (a * 2.6).sin().abs()) * ((vi as f64) / (steps_v as f64))
                };
                let co = V3::new(
                    top.x() * (1.0 + 0.012 * (vi as f64)),
                    top.y() - 0.0025 * (vi as f64),
                    zz,
                );
                let w = hw(&co);
                row.push(p.add_vert(
                    co,
                    "HAIR",
                    &w,
                    ((ui as f64) / (steps_u as f64), 0.85 + 0.05 * (vi as f64)),
                ));
            }
            if let Some(prev) = &prev_row {
                for ui in 0..steps_u {
                    let (ui, ui1) = (ui as usize, (ui + 1) as usize);
                    p.add_face(&[prev[ui], row[ui], row[ui1], prev[ui1]], "Hair");
                }
            }
            prev_row = Some(row);
        }
    }
    // side locks
    if !["bob", "bob_messy", "scraped", "braid"].contains(&style.as_str()) {
        for sgn in [1.0, -1.0] {
            let mut pts: Vec<(V3, f64)> = Vec::new();
            for i in 0..7u32 {
                let t = (i as f64) / 6.0;
                if style == "hime" {
                    pts.push((
                        V3::new(sgn * (0.066 - 0.002 * t), -0.046, 1.628 - 0.52 * t),
                        0.0155 * (1.0 - 0.5 * t),
                    ));
                } else if style.starts_with("ponytail") {
                    pts.push((
                        V3::new(sgn * (0.064 - 0.006 * t), -0.044, 1.628 - 0.20 * t),
                        0.015 * (1.0 - 0.5 * t),
                    ));
                } else {
                    pts.push((
                        V3::new(
                            sgn * (0.064 - 0.006 * t + 0.004 * (t * 5.0).sin()),
                            -0.044 - 0.006 * (t * 3.0).sin(),
                            1.628 - 0.47 * t,
                        ),
                        0.0165 * (1.0 - 0.55 * t),
                    ));
                }
            }
            tube_from_pts(&mut p, &pts, 10, "Hair");
        }
    }
    // back shell
    {
        let mut rows: Vec<(f64, f64, f64)> = vec![
            (1.665, 0.052, 0.048),
            (1.60, 0.080, 0.070),
            (1.50, 0.083, 0.074),
            (1.38, 0.082, 0.074),
            (1.24, 0.079, 0.072),
            (1.10, 0.074, 0.068),
            (1.00, 0.066, 0.062),
        ];
        if style == "bob" || style == "bob_messy" {
            rows.retain(|r| r.0 >= 1.465);
            rows.push((1.465, 0.080, 0.071));
        } else if style.starts_with("ponytail") || style == "braid" {
            rows.retain(|r| r.0 >= 1.50);
        }
        if style == "scraped" {
            rows = rows
                .iter()
                .map(|(z, rx, ry)| (*z, rx * 0.96, ry * 0.96))
                .collect();
        }
        if style == "curls" {
            rows = rows
                .iter()
                .map(|(z, rx, ry)| (*z, rx * 1.10, ry * 1.10))
                .collect();
        }
        let accent = ctx
            .spec
            .get("hair_accent")
            .map(|v| !v.is_null() && v.as_bool() != Some(false))
            .unwrap_or(false);
        let mut prev: Option<Vec<u32>> = None;
        for (z, rx, ry) in rows {
            let mut row: Vec<u32> = Vec::new();
            for ui in 0..13u32 {
                let a = (-96.0 + 192.0 * (ui as f64) / 12.0).to_radians();
                let co = V3::new(rx * a.sin(), 0.004 + ry * a.cos(), z);
                let w = hw(&co);
                row.push(p.add_vert(co, "HAIR", &w, ((ui as f64) / 12.0, z)));
            }
            if let Some(prev) = &prev {
                let mat = if accent && z <= 1.475 {
                    "HairAccent"
                } else {
                    "Hair"
                };
                for ui in 0..12usize {
                    p.add_face(&[prev[ui], prev[ui + 1], row[ui + 1], row[ui]], mat);
                }
            }
            prev = Some(row);
        }
    }
    // back strands
    if !["bob", "bob_messy", "scraped", "braid"].contains(&style.as_str())
        && !style.starts_with("ponytail")
    {
        for sx in [-0.048, -0.024, 0.0, 0.024, 0.048] {
            let mut pts: Vec<(V3, f64)> = Vec::new();
            for i in 0..6u32 {
                let t = (i as f64) / 5.0;
                if style == "curls" {
                    pts.push((
                        V3::new(
                            sx * (1.0 - 0.25 * t) + 0.016 * (t * 7.0 + sx * 40.0).sin(),
                            0.058 + 0.016 * t,
                            1.635 - 0.635 * t,
                        ),
                        0.023 * (1.0 - 0.55 * t),
                    ));
                } else {
                    pts.push((
                        V3::new(
                            sx * (1.0 - 0.25 * t) + 0.006 * (t * 4.0 + sx * 40.0).sin(),
                            0.058 + 0.016 * t,
                            1.635 - 0.635 * t,
                        ),
                        0.019 * (1.0 - 0.55 * t),
                    ));
                }
            }
            tube_from_pts(&mut p, &pts, 8, "Hair");
        }
    }
    if style.starts_with("ponytail") {
        let high = style == "ponytail_high";
        let base = V3::new(
            ctx.spec.get("ponytail_x").map(|v| f(v)).unwrap_or(0.0),
            0.052,
            if high { 1.640 } else { 1.575 },
        );
        let length = if high { 0.66 } else { 0.52 };
        for ox in [-0.020, 0.0, 0.020] {
            let mut pts: Vec<(V3, f64)> = Vec::new();
            for i in 0..7u32 {
                let t = (i as f64) / 6.0;
                pts.push((
                    V3::new(
                        ox * (1.0 - 0.6 * t) + 0.010 * (t * 3.0 + ox * 30.0).sin(),
                        0.052 + 0.045 * (t * PI * 0.62).sin(),
                        base.z() - length * t,
                    ),
                    0.027 * (1.0 - 0.62 * t),
                ));
            }
            tube_from_pts(&mut p, &pts, 8, "Hair");
        }
    }
    if style == "braid" {
        let bpts: Vec<(V3, f64)> = vec![
            (V3::new(0.052, 0.045, 1.615), 0.0215),
            (V3::new(0.066, 0.012, 1.490), 0.0175),
            (V3::new(0.072, -0.046, 1.345), 0.0215),
            (V3::new(0.070, -0.062, 1.190), 0.0175),
            (V3::new(0.064, -0.058, 1.045), 0.0200),
        ];
        tube_from_pts(&mut p, &bpts, 10, "Hair");
    }
    if style == "scraped" {
        let cb = V3::new(0.0, 0.058, 1.612);
        let rb = V3::new(0.034, 0.028, 0.030);
        let mut grid: HashMap<(u32, u32), u32> = HashMap::new();
        for li in 0..7u32 {
            let t = PI * (li as f64) / 6.0;
            for kj in 0..10u32 {
                let a = 2.0 * PI * (kj as f64) / 10.0;
                let d = V3::new(t.sin() * a.cos(), t.sin() * a.sin(), t.cos());
                let co = cb + V3::new(d.x() * rb.x(), d.y() * rb.y(), d.z() * rb.z());
                let w = hw(&co);
                let idx = p.add_vert(co, "HAIR", &w, ((kj as f64) / 10.0, (li as f64) / 6.0));
                grid.insert((li, kj), idx);
            }
        }
        for li in 0..6u32 {
            for kj in 0..10u32 {
                let ks = [
                    (li, kj),
                    (li, (kj + 1) % 10),
                    (li + 1, (kj + 1) % 10),
                    (li + 1, kj),
                ];
                let face: Vec<u32> = ks.iter().map(|k| grid[k]).collect();
                p.add_face(&face, "Hair");
            }
        }
    }
    rec.parts.insert(
        "hair".into(),
        json!({"verts": p.verts.len(), "faces": p.faces.len()}),
    );
    p
}

fn post_scale(part: &mut Part, rs: f64, zs: f64) {
    for v in part.verts.iter_mut() {
        *v = V3::new(v.x() * rs, v.y() * rs, v.z() * zs);
    }
}

// ---------------------------------------------------------- outfit
fn sphere(
    p: &mut Part,
    centre: V3,
    radii: (f64, f64, f64),
    mat: &str,
    weights: &Weights,
    n_lat: u32,
    n_lon: u32,
) {
    let b0 = p.verts.len() as u32;
    let mut grid: HashMap<(u32, u32), u32> = HashMap::new();
    for li in 0..=n_lat {
        let t = PI * (li as f64) / (n_lat as f64);
        for kj in 0..n_lon {
            let a = 2.0 * PI * (kj as f64) / (n_lon as f64);
            let d = V3::new(t.sin() * a.cos(), t.sin() * a.sin(), t.cos());
            let co = centre + V3::new(d.x() * radii.0, d.y() * radii.1, d.z() * radii.2);
            let idx = p.add_vert(
                co,
                "SKIN",
                weights,
                ((kj as f64) / (n_lon as f64), (li as f64) / (n_lat as f64)),
            );
            grid.insert((li, kj), idx);
        }
    }
    let _ = b0;
    for li in 0..n_lat {
        for kj in 0..n_lon {
            let ks = [
                (li, kj),
                (li, (kj + 1) % n_lon),
                (li + 1, (kj + 1) % n_lon),
                (li + 1, kj),
            ];
            let face: Vec<u32> = ks.iter().map(|k| grid[k]).collect();
            p.add_face(&face, mat);
        }
    }
}

fn octa(p: &mut Part, centre: V3, r_xy: f64, h: f64, mat: &str, weights: &Weights) {
    let top = p.add_vert(centre + V3::new(0.0, 0.0, h), "SKIN", weights, (0.5, 0.5));
    let bot = p.add_vert(centre + V3::new(0.0, 0.0, -h), "SKIN", weights, (0.5, 0.5));
    let mut ring: Vec<u32> = Vec::new();
    for kj in 0..4u32 {
        let a = PI / 4.0 + (kj as f64) * PI / 2.0;
        ring.push(p.add_vert(
            centre + V3::new(r_xy * a.cos(), r_xy * a.sin(), 0.0),
            "SKIN",
            weights,
            (0.5, 0.5),
        ));
    }
    for kj in 0..4usize {
        let kn = (kj + 1) % 4;
        p.add_face(&[top, ring[kn], ring[kj]], mat);
        p.add_face(&[bot, ring[kj], ring[kn]], mat);
    }
}

fn build_outfit(ctx: &Ctx, g: &Value, rec: &mut Rec) -> Part {
    let zs = ctx.zs;
    let raw = &ctx.raw;
    let mut p = Part::new("outfit");
    let gmat = s(get(g, "bodice"));
    let top_z = g.get("top").map(|v| f(v)).unwrap_or(1.36);
    let mut secs: Vec<Section> = rows_of(get(raw, "torso_sections"))
        .iter()
        .filter(|r| r[0] >= 0.955 && r[0] <= top_z)
        .map(|r| (r[0], r[1] + 0.013, r[2] + 0.013, r[3], 24))
        .collect();
    secs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    loft(
        &mut p,
        &secs,
        &|_si, _k, _u| gmat.clone(),
        None,
        Some(&|_si: usize, _k: u32, _th: f64, co: &V3| w_torso(co.z() * zs, zs)),
        true,
        false,
        0.0,
    );
    // bust mound (raw frame, raw bust values)
    {
        let bust = get(raw, "bust");
        let (amp, bz, bsig) = (
            f(get(bust, "amp")),
            f(get(bust, "z")),
            f(get(bust, "sigma")),
        );
        for i in 0..p.verts.len() {
            let v = p.verts[i];
            let fr = (-v.y().atan2(v.x()).sin()).max(0.0);
            let d = amp * 1.12 * gauss(v.z(), bz, bsig) * fr * fr;
            if d > 0.0 {
                p.verts[i] = v + V3::new(0.0, -d, 0.0);
            }
        }
    }
    if g.get("panel").map(|v| s(v)).as_deref() == Some("bodice") {
        let (steps_u, steps_v) = (12u32, 3u32);
        let mut prev: Option<Vec<u32>> = None;
        for vi in 0..=steps_v {
            let mut row: Vec<u32> = Vec::new();
            for ui in 0..=steps_u {
                let a = (-78.0 + 156.0 * (ui as f64) / (steps_u as f64)).to_radians();
                let x = 0.147 * a.sin();
                let y = 0.002 - 0.096 * a.cos();
                let ztop =
                    1.445 - 0.045 * (a.cos().powi(2)) * (if a.cos() > 0.0 { 1.0 } else { 0.25 });
                let z = 1.345 + (ztop - 1.345) * ((vi as f64) / (steps_v as f64));
                let co = V3::new(x, y, z);
                let w = w_torso(z * zs, zs);
                row.push(p.add_vert(co, "SKIN", &w, ((ui as f64) / (steps_u as f64), 0.6)));
            }
            if let Some(prev) = &prev {
                for ui in 0..steps_u as usize {
                    p.add_face(&[prev[ui], prev[ui + 1], row[ui + 1], row[ui]], &gmat);
                }
            }
            prev = Some(row);
        }
    }
    if g.get("panel").map(|v| s(v)).as_deref() == Some("apron") {
        let (steps_u, steps_v) = (10u32, 3u32);
        let mut prev: Option<Vec<u32>> = None;
        for vi in 0..=steps_v {
            let mut row: Vec<u32> = Vec::new();
            for ui in 0..=steps_u {
                let a = (-58.0 + 116.0 * (ui as f64) / (steps_u as f64)).to_radians();
                let x = 0.152 * a.sin();
                let y = 0.002 - 0.099 * a.cos();
                let z = 0.99 + (1.295 - 0.99) * ((vi as f64) / (steps_v as f64));
                let co = V3::new(x, y, z);
                let w = w_torso(z * zs, zs);
                row.push(p.add_vert(co, "SKIN", &w, ((ui as f64) / (steps_u as f64), 0.5)));
            }
            if let Some(prev) = &prev {
                for ui in 0..steps_u as usize {
                    p.add_face(&[prev[ui], prev[ui + 1], row[ui + 1], row[ui]], "Apron");
                }
            }
            prev = Some(row);
        }
    }
    let collar = g.get("collar").map(|v| s(v));
    if collar.as_deref() == Some("lace") {
        let collar_secs: Vec<Section> = vec![
            (1.416, 0.0565, 0.0515, 0.002, 24),
            (1.446, 0.0495, 0.0455, 0.002, 24),
        ];
        let crings = loft(
            &mut p,
            &collar_secs,
            &|_si, _k, _u| "Lace".to_string(),
            None,
            Some(&|_si: usize, _k: u32, _th: f64, co: &V3| w_torso(co.z() * zs, zs)),
            false,
            false,
            0.0,
        );
        let ring0 = crings[0].clone();
        for (k, vi) in ring0.iter().enumerate() {
            let th = 2.0 * PI * (k as f64) / (ring0.len() as f64);
            let v = p.verts[*vi as usize];
            p.verts[*vi as usize] = V3::new(v.x(), v.y(), v.z() + 0.0045 * (4.0 * th).sin().abs());
        }
    }
    if matches!(collar.as_deref(), Some("turtle") | Some("scrub")) {
        let cmat = g
            .get("collar_mat")
            .map(|v| s(v))
            .unwrap_or_else(|| gmat.clone());
        let collar_secs: Vec<Section> = vec![
            (1.398, 0.0545, 0.0495, 0.002, 24),
            (1.450, 0.0505, 0.0455, 0.002, 24),
        ];
        loft(
            &mut p,
            &collar_secs,
            &|_si, _k, _u| cmat.clone(),
            None,
            Some(&|_si: usize, _k: u32, _th: f64, co: &V3| w_torso(co.z() * zs, zs)),
            false,
            false,
            0.0,
        );
    }
    if let Some(skirt_mat) = g.get("skirt").map(|v| s(v)) {
        let lenf = g.get("skirt_len").map(|v| f(v)).unwrap_or(1.0);
        let sk_base: Vec<(f64, f64, f64)> = vec![
            (1.03, 0.158, 0.092),
            (0.90, 0.188, 0.108),
            (0.70, 0.218, 0.128),
            (0.50, 0.248, 0.143),
            (0.30, 0.273, 0.158),
            (0.12, 0.298, 0.173),
        ];
        let sk: Vec<(f64, f64, f64)> = sk_base
            .iter()
            .map(|(z, rx, ry)| (1.03 - (1.03 - z) * lenf, *rx, *ry))
            .collect();
        let skirt_w = |_si: usize, _k: u32, _th: f64, co: &V3| -> Weights {
            let legw = (1.0 - sstep(0.18, 0.98, co.z())) * 0.55;
            let sidef = (co.x() / 0.10).clamp(-1.0, 1.0);
            let mut w: Weights = vec![("mixamorig:Hips".to_string(), (1.0 - legw).max(0.0))];
            if legw > 0.0 {
                w.push(("mixamorig:LeftUpLeg".to_string(), legw * sidef.max(0.0)));
                w.push(("mixamorig:RightUpLeg".to_string(), legw * (-sidef).max(0.0)));
                // Python inserts Hips first, then adds into it —
                // the dict keeps Hips at slot 0 with the summed value.
                let extra = legw * (1.0 - sidef.abs());
                w[0].1 += extra;
            }
            w
        };
        let outer_secs: Vec<Section> = sk
            .iter()
            .map(|(z, rx, ry)| (*z, *rx, *ry, 0.002, 24))
            .collect();
        let outer = loft(
            &mut p,
            &outer_secs,
            &|_si, _k, _u| skirt_mat.clone(),
            None,
            Some(&skirt_w),
            false,
            false,
            0.0,
        );
        let n_before = p.verts.len();
        let inner_secs: Vec<Section> = sk
            .iter()
            .map(|(z, rx, ry)| (z + 0.012, rx * 0.93, ry * 0.93, 0.002, 24))
            .collect();
        let inner = loft(
            &mut p,
            &inner_secs,
            &|_si, _k, _u| skirt_mat.clone(),
            None,
            Some(&skirt_w),
            false,
            false,
            0.0,
        );
        for fi in 0..p.faces.len() {
            let (idxs, _) = &p.faces[fi];
            if idxs.iter().all(|&v2| (v2 as usize) >= n_before) {
                p.faces[fi].0.reverse();
            }
        }
        let c0 = V3::new(0.0, 0.002, sk[0].0);
        bridge(&mut p, &outer[0], &inner[0], &c0, &skirt_mat);
        let c1 = V3::new(0.0, 0.002, sk[sk.len() - 1].0);
        bridge(
            &mut p,
            &outer[outer.len() - 1],
            &inner[inner.len() - 1],
            &c1,
            &skirt_mat,
        );
    }
    // sleeves
    let smode = g
        .get("sleeves")
        .map(|v| s(v))
        .unwrap_or_else(|| "long".to_string());
    if smode != "none" {
        let smat = g
            .get("sleeve_mat")
            .map(|v| s(v))
            .unwrap_or_else(|| gmat.clone());
        let arm_raw = get(raw, "arm");
        for (sgn, side) in [(1.0, "Left"), (-1.0, "Right")] {
            let sp = fv(get(arm_raw, "shoulder"));
            let ep = fv(get(arm_raw, "elbow"));
            let wp = fv(get(arm_raw, "wrist"));
            let sv = V3::new(sgn * sp[0], sp[1], sp[2]);
            let ev = V3::new(sgn * ep[0], ep[1], ep[2]);
            let wv = V3::new(sgn * wp[0], wp[1], wp[2]);
            let mut pts: Vec<V3> = Vec::new();
            for i in 0..5u32 {
                let t = (i as f64) / 4.0;
                let c = if t < 0.5 {
                    sv.lerp(&ev, t * 2.0)
                } else {
                    ev.lerp(&wv, t * 2.0 - 1.0)
                };
                pts.push(if i == 0 {
                    c + V3::new(0.0, 0.0, 0.012)
                } else {
                    c
                });
            }
            let mut rads: Vec<f64> = vec![0.066, 0.058, 0.049, 0.042, 0.038];
            if smode == "short" {
                pts.truncate(3);
                rads.truncate(3);
            }
            let mut frames: Vec<TubeFrame> = Vec::new();
            let last = pts.len() - 1;
            for (ci, c) in pts.iter().enumerate() {
                let hi = if ci + 1 <= last { ci + 1 } else { last };
                let lo = if ci >= 1 { ci - 1 } else { 0 };
                let tan = pts[hi] - pts[lo];
                let (nrm, binm) = frame_at(&tan);
                frames.push(TubeFrame {
                    centre: *c,
                    n: nrm,
                    b: binm,
                    r: rads[ci],
                    segs: 12,
                    axis: tan.normalized(),
                    flare: 0.0,
                });
            }
            let fa = format!("mixamorig:{side}ForeArm");
            let ar = format!("mixamorig:{side}Arm");
            let sh = format!("mixamorig:{side}Shoulder");
            let ha = format!("mixamorig:{side}Hand");
            let rw: Vec<Weights> = vec![
                vec![(sh.clone(), 0.6), ("mixamorig:Spine2".to_string(), 0.4)],
                vec![(ar.clone(), 1.0)],
                vec![(ar.clone(), 0.5), (fa.clone(), 0.5)],
                vec![(fa.clone(), 1.0)],
                vec![(fa.clone(), 0.6), (ha.clone(), 0.4)],
            ];
            tube(
                &mut p,
                &frames,
                &|_fi, _k| smat.clone(),
                Some(&|_fi: usize, _k: u32, _a: f64, _co: &V3| "SKIN".to_string()),
                Some(&|fi: usize, _k: u32, _a: f64, _co: &V3| rw[fi].clone()),
                true,
                smode == "short",
            );
        }
    }
    if g.get("glasses")
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false)
    {
        let fcr = get(raw, "face");
        let (ex2, ez2) = (f(get(fcr, "eye_x")), f(get(fcr, "eye_z")));
        let hw_: Weights = vec![("mixamorig:Head".to_string(), 1.0)];
        for sgn in [1.0, -1.0] {
            let cx = sgn * ex2;
            let (mut ring_o, mut ring_i) = (Vec::new(), Vec::new());
            for k in 0..14u32 {
                let a = 2.0 * PI * (k as f64) / 14.0;
                ring_o.push(p.add_vert(
                    V3::new(cx + 0.0225 * a.cos(), -0.0585, ez2 + 0.0225 * a.sin()),
                    "SKIN",
                    &hw_,
                    (0.5, 0.5),
                ));
                ring_i.push(p.add_vert(
                    V3::new(cx + 0.0198 * a.cos(), -0.0585, ez2 + 0.0198 * a.sin()),
                    "SKIN",
                    &hw_,
                    (0.5, 0.5),
                ));
            }
            for k in 0..14usize {
                let k2 = (k + 1) % 14;
                p.add_face(&[ring_o[k], ring_o[k2], ring_i[k2], ring_i[k]], "Glasses");
            }
            let t0 = p.add_vert(
                V3::new(cx + sgn * 0.0215, -0.0570, ez2 + 0.0032),
                "SKIN",
                &hw_,
                (0.5, 0.5),
            );
            let t1 = p.add_vert(
                V3::new(cx + sgn * 0.0215, -0.0570, ez2 - 0.0032),
                "SKIN",
                &hw_,
                (0.5, 0.5),
            );
            let e0 = p.add_vert(
                V3::new(sgn * 0.069, -0.004, ez2 + 0.0032),
                "SKIN",
                &hw_,
                (0.5, 0.5),
            );
            let e1 = p.add_vert(
                V3::new(sgn * 0.069, -0.004, ez2 - 0.0032),
                "SKIN",
                &hw_,
                (0.5, 0.5),
            );
            p.add_face(&[t0, e0, e1, t1], "Glasses");
        }
        let b0 = p.add_vert(
            V3::new(-ex2 + 0.0198, -0.0585, ez2 + 0.004),
            "SKIN",
            &hw_,
            (0.5, 0.5),
        );
        let b1 = p.add_vert(
            V3::new(ex2 - 0.0198, -0.0585, ez2 + 0.004),
            "SKIN",
            &hw_,
            (0.5, 0.5),
        );
        let b2 = p.add_vert(
            V3::new(-ex2 + 0.0198, -0.0585, ez2 - 0.004),
            "SKIN",
            &hw_,
            (0.5, 0.5),
        );
        let b3 = p.add_vert(
            V3::new(ex2 - 0.0198, -0.0585, ez2 - 0.004),
            "SKIN",
            &hw_,
            (0.5, 0.5),
        );
        p.add_face(&[b0, b1, b3, b2], "Glasses");
    }
    if g.get("jewellery")
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false)
    {
        for i in 0..9u32 {
            let t = (i as f64) / 8.0;
            let a = (-52.0 + 104.0 * t).to_radians();
            let co = V3::new(
                0.105 * a.sin(),
                -0.040 - 0.058 * a.cos(),
                1.415 - 0.115 * a.cos(),
            );
            let b0 = p.verts.len() as u32;
            let w_sp2: Weights = vec![("mixamorig:Spine2".to_string(), 1.0)];
            for li in 0..3u32 {
                let tt = PI * (li as f64) / 2.0;
                let rr = 0.0028 * tt.sin();
                for kj in 0..6u32 {
                    let aa = 2.0 * PI * (kj as f64) / 6.0;
                    p.add_vert(
                        co + V3::new(rr * aa.cos(), rr * aa.sin(), 0.0028 * tt.cos()),
                        "SKIN",
                        &w_sp2,
                        (0.5, 0.5),
                    );
                }
            }
            for li in 0..2u32 {
                for kj in 0..6u32 {
                    let a0 = b0 + li * 6 + kj;
                    let a1 = b0 + li * 6 + (kj + 1) % 6;
                    let b1 = b0 + (li + 1) * 6 + kj;
                    let b2 = b0 + (li + 1) * 6 + (kj + 1) % 6;
                    p.add_face(&[a0, a1, b2, b1], &gmat);
                }
            }
        }
        let w_sp2: Weights = vec![("mixamorig:Spine2".to_string(), 1.0)];
        octa(
            &mut p,
            V3::new(0.0, -0.104, 1.298),
            0.0095,
            0.0145,
            "Gem",
            &w_sp2,
        );
        let w_hd: Weights = vec![("mixamorig:Head".to_string(), 1.0)];
        for sgn in [1.0, -1.0] {
            octa(
                &mut p,
                V3::new(sgn * 0.0715, -0.002, 1.546),
                0.0058,
                0.0105,
                "Gem",
                &w_hd,
            );
        }
    }
    let head_w: Weights = vec![("mixamorig:Head".to_string(), 1.0)];
    if g.get("cow_set")
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false)
    {
        for sgn in [1.0, -1.0] {
            sphere(
                &mut p,
                V3::new(sgn * 0.054, 0.002, 1.652),
                (0.021, 0.009, 0.013),
                "CowEar",
                &head_w,
                5,
                8,
            );
            let mut cone: Vec<TubeFrame> = Vec::new();
            let cps: Vec<(V3, f64)> = vec![
                (V3::new(sgn * 0.036, 0.004, 1.660), 0.0075),
                (V3::new(sgn * 0.044, 0.006, 1.682), 0.0045),
                (V3::new(sgn * 0.050, 0.008, 1.700), 0.0008),
            ];
            for (cc, rr) in &cps {
                let tan = V3::new(sgn * 0.2, 0.03, 1.0);
                let (nrm, binm) = frame_at(&tan);
                cone.push(TubeFrame {
                    centre: *cc,
                    n: nrm,
                    b: binm,
                    r: *rr,
                    segs: 8,
                    axis: tan.normalized(),
                    flare: 0.0,
                });
            }
            tube(
                &mut p,
                &cone,
                &|_fi, _k| "Horn".to_string(),
                Some(&|_fi: usize, _k: u32, _a: f64, _co: &V3| "SKIN".to_string()),
                Some(&|_fi: usize, _k: u32, _a: f64, _co: &V3| head_w.clone()),
                true,
                true,
            );
        }
        for i in 0..9u32 {
            let a = (-64.0 + 128.0 * (i as f64) / 8.0).to_radians();
            sphere(
                &mut p,
                V3::new(
                    0.066 * a.sin(),
                    -0.0565 * a.cos() - 0.001,
                    1.640 + 0.004 * a.cos(),
                ),
                (0.0085, 0.006, 0.0075),
                "Apron",
                &head_w,
                4,
                6,
            );
        }
        let bell_secs: Vec<Section> = vec![
            (1.412, 0.0575, 0.0525, 0.002, 24),
            (1.442, 0.0515, 0.0475, 0.002, 24),
        ];
        loft(
            &mut p,
            &bell_secs,
            &|_si, _k, _u| "CollarBell".to_string(),
            None,
            Some(&|_si: usize, _k: u32, _th: f64, co: &V3| w_torso(co.z() * zs, zs)),
            false,
            false,
            0.0,
        );
        let w_sp2: Weights = vec![("mixamorig:Spine2".to_string(), 1.0)];
        sphere(
            &mut p,
            V3::new(0.0, -0.066, 1.372),
            (0.0135, 0.011, 0.0155),
            "Gold",
            &w_sp2,
            6,
            10,
        );
    }
    if g.get("collar_band")
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false)
    {
        let cb_secs: Vec<Section> = vec![
            (1.408, 0.0585, 0.0535, 0.002, 24),
            (1.444, 0.0520, 0.0480, 0.002, 24),
        ];
        loft(
            &mut p,
            &cb_secs,
            &|_si, _k, _u| "Collar".to_string(),
            None,
            Some(&|_si: usize, _k: u32, _th: f64, co: &V3| w_torso(co.z() * zs, zs)),
            false,
            false,
            0.0,
        );
    }
    if g.get("mala")
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false)
    {
        let w_sp2: Weights = vec![("mixamorig:Spine2".to_string(), 1.0)];
        for i in 0..13u32 {
            let t = (i as f64) / 12.0;
            let a = (-56.0 + 112.0 * t).to_radians();
            let co = V3::new(
                0.112 * a.sin(),
                -0.042 - 0.062 * a.cos(),
                1.418 - 0.175 * a.cos(),
            );
            sphere(&mut p, co, (0.0048, 0.0048, 0.0048), "Mala", &w_sp2, 3, 6);
        }
        sphere(
            &mut p,
            V3::new(0.0, -0.108, 1.240),
            (0.008, 0.007, 0.010),
            "Mala",
            &w_sp2,
            4,
            8,
        );
    }
    if g.get("blindfold")
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false)
    {
        let mut prev: Option<Vec<u32>> = None;
        for vi in 0..3u32 {
            let mut row: Vec<u32> = Vec::new();
            for ui in 0..17u32 {
                let a = (-82.0 + 164.0 * (ui as f64) / 16.0).to_radians();
                let co = V3::new(
                    0.0735 * a.sin(),
                    -0.0615 * a.cos(),
                    1.578 + ((vi as f64) - 1.0) * 0.0115,
                );
                row.push(p.add_vert(co, "SKIN", &head_w, ((ui as f64) / 16.0, 0.5)));
            }
            if let Some(prev) = &prev {
                for ui in 0..16usize {
                    p.add_face(&[prev[ui], prev[ui + 1], row[ui + 1], row[ui]], "Blindfold");
                }
            }
            prev = Some(row);
        }
    }
    rec.parts.insert(
        "outfit".into(),
        json!({"verts": p.verts.len(), "faces": p.faces.len()}),
    );
    p
}

// ---------------------------------------------------------- morphs
fn compute_morphs(
    ctx: &Ctx,
    body: &Part,
    heart_targets: &HashMap<u32, V3>,
    rec: &mut Rec,
) -> HashMap<String, Vec<V3>> {
    let fc = get(&ctx.spec, "face");
    let (ex, ez) = (f(get(fc, "eye_x")), f(get(fc, "eye_z")));
    let mouth_z = f(get(fc, "mouth_z"));
    let eb_cy = f(get(fc, "eyeball_centre_y"));
    let eb_r = f(get(fc, "eyeball_r"));
    let names: Vec<String> = arr(get(&ctx.spec, "morphs")).iter().map(s).collect();
    let n = body.verts.len();
    let mut out: HashMap<String, Vec<V3>> = HashMap::new();
    let mut maxd: HashMap<String, f64> = HashMap::new();
    for nm in &names {
        out.insert(nm.clone(), vec![V3::zero(); n]);
        maxd.insert(nm.clone(), 0.0);
    }
    fn put(
        out: &mut HashMap<String, Vec<V3>>,
        maxd: &mut HashMap<String, f64>,
        name: &str,
        i: usize,
        d: V3,
    ) {
        let arr = out
            .get_mut(name)
            .unwrap_or_else(|| panic!("morph not in spec list: {name}"));
        arr[i] = arr[i] + d;
        let l = d.length();
        let m = maxd.get_mut(name).unwrap();
        if l > *m {
            *m = l;
        }
    }
    for i in 0..n {
        let v = body.verts[i];
        let z = body.zones[i].clone();
        if [
            "LID_U_L", "LID_U_R", "LASH_U_L", "LASH_U_R", "LID_L_L", "LID_L_R", "LASH_D_L",
            "LASH_D_R",
        ]
        .contains(&z.as_str())
        {
            let side_l = z.ends_with("_L");
            let sgn = if side_l { 1.0 } else { -1.0 };
            let lx = v.x() - sgn * ex;
            let wf = (-((lx / 0.020).powi(2)) - (((v.z() - ez) / 0.024).powi(2))).exp();
            let inner = (-(((v.x().abs() - 0.006) / 0.014).powi(2))
                - (((v.z() - ez) / 0.014).powi(2)))
            .exp();
            let up = z.starts_with("LID_U") || z.starts_with("LASH_U");
            let fx = (-((lx / 0.024).powi(2))).exp();
            let margin_z = ez - 0.0105 + 0.004 * (lx / 0.016).powi(2);
            let dome_y = eb_cy - eb_r - 0.0018;
            let close_d;
            if z.starts_with("LASH_U") {
                let zt = margin_z;
                close_d = V3::new(0.0, dome_y - 0.0008 - v.y(), zt - v.z()) * fx;
            } else if up {
                let h = (v.z() - ez).max(0.0);
                let t_h = (1.0 - h / 0.034).clamp(0.0, 1.0).max(0.0);
                let zt =
                    ez + h * (1.0 - 0.97 * t_h) - 0.0105 * t_h + 0.004 * (lx / 0.016).powi(2) * t_h;
                close_d = V3::new(0.0, dome_y - v.y(), zt - v.z()) * (t_h * fx);
            } else {
                let zt = ez - 0.0085 + 0.003 * (lx / 0.016).powi(2);
                close_d = V3::new(0.0, dome_y + 0.0010 - v.y(), zt - v.z()) * fx;
            }
            put(&mut out, &mut maxd, "Fac_Eye_Close", i, close_d);
            if side_l {
                put(&mut out, &mut maxd, "Fac_Eye_L_Wink", i, close_d);
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Eye_L_Open",
                    i,
                    (if up {
                        V3::new(0.0, -0.0012, 0.0052)
                    } else {
                        V3::new(0.0, 0.0, -0.0016)
                    }) * wf,
                );
            } else {
                put(&mut out, &mut maxd, "Fac_Eye_R_Wink", i, close_d);
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Eye_R_Open",
                    i,
                    (if up {
                        V3::new(0.0, -0.0012, 0.0052)
                    } else {
                        V3::new(0.0, 0.0, -0.0016)
                    }) * wf,
                );
            }
            put(&mut out, &mut maxd, "Fac_Eye_HalfClose", i, close_d * 0.5);
            if up {
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Eye_Sad",
                    i,
                    V3::new(0.0, 0.0, -0.0045 * inner + 0.0015 * (1.0 - inner)),
                );
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Eye_Angry",
                    i,
                    V3::new(0.0, 0.0, -0.006 * (0.4 + 0.6 * inner)),
                );
            } else {
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Eye_LowlidUp",
                    i,
                    V3::new(0.0, 0.0, 0.0052) * wf,
                );
            }
        }
        if ["EYE_S", "EYE_I", "PUPIL", "HEART"].contains(&z.as_str()) {
            put(
                &mut out,
                &mut maxd,
                "Fac_Eye_MidUp",
                i,
                V3::new(0.0, 0.0, 0.0034),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Eye_MidDown",
                i,
                V3::new(0.0, 0.0, -0.0034),
            );
        }
        if z == "PUPIL" {
            let c = V3::new(if v.x() > 0.0 { ex } else { -ex }, eb_cy - 0.0130, ez);
            put(&mut out, &mut maxd, "Fac_Pupil_Heart", i, (c - v) * 0.88);
        }
        if z == "HEART" {
            if let Some(tgt) = heart_targets.get(&(i as u32)) {
                put(&mut out, &mut maxd, "Fac_Pupil_Heart", i, *tgt - v);
            }
        }
        if z.starts_with("BROW_") {
            let inner = (1.0 - (v.x().abs() - 0.011) / 0.041).max(0.0);
            put(
                &mut out,
                &mut maxd,
                "Fac_Ebr_Up",
                i,
                V3::new(0.0, 0.0, 0.0060),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Ebr_Down",
                i,
                V3::new(0.0, -0.0008, -0.0052),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Ebr_Angry",
                i,
                V3::new(0.0, 0.0, -0.0075 * inner + 0.0022 * (1.0 - inner)),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Ebr_Sad",
                i,
                V3::new(0.0, 0.0, 0.0062 * inner - 0.0020 * (1.0 - inner)),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Ebr_Relax",
                i,
                V3::new(0.0, 0.0, 0.0018),
            );
        }
        if ["LIP", "MOUTH_IN", "TEETH"].contains(&z.as_str()) {
            let cf = sstep(0.006, 0.016, v.x().abs());
            let nf = 1.0 - cf;
            let sgn = if v.x() > 0.0 { 1.0 } else { -1.0 };
            let upper = v.z() > mouth_z;
            let scale = if z == "TEETH" {
                0.25
            } else if z == "MOUTH_IN" {
                0.55
            } else {
                1.0
            };
            let jd = if !upper {
                -0.0092 * (1.0 - 0.45 * cf) * scale
            } else {
                0.0026 * scale
            };
            put(&mut out, &mut maxd, "Fac_Mth_Aa", i, V3::new(0.0, 0.0, jd));
            put(
                &mut out,
                &mut maxd,
                "Fac_Mth_Ii",
                i,
                V3::new(
                    sgn * 0.0058 * cf * scale,
                    0.0012 * scale,
                    (if upper { 0.0012 } else { -0.0012 }) * scale,
                ),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Mth_Uu",
                i,
                V3::new(
                    -sgn * 0.0038 * cf * scale,
                    -0.0042 * scale,
                    (if upper { 0.0018 } else { -0.0018 }) * scale,
                ),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Mth_Ee",
                i,
                V3::new(
                    sgn * 0.0038 * cf * scale,
                    0.0,
                    (if upper { 0.0020 } else { -0.0020 }) * scale,
                ),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Mth_Oo",
                i,
                V3::new(
                    -sgn * 0.0020 * cf * scale,
                    -0.0050 * scale,
                    (if upper { 0.0034 } else { -0.0034 }) * scale,
                ),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Mth_Talk",
                i,
                V3::new(sgn * 0.0026 * cf * scale, 0.0, jd * 0.55),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Mth_Laugh",
                i,
                V3::new(
                    sgn * 0.0048 * cf * scale,
                    0.0,
                    (if upper {
                        0.0030 * scale
                    } else {
                        -0.0120 * (1.0 - 0.4 * cf) * scale
                    }) + (if !upper { 0.0038 * cf * scale } else { 0.0 }),
                ),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Mth_Shout",
                i,
                V3::new(
                    sgn * 0.0030 * cf * scale,
                    0.0,
                    (if upper { 0.0042 } else { -0.0135 }) * scale,
                ),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Mth_Triangle",
                i,
                V3::new(0.0, -0.0022 * nf * scale, -0.0042 * cf * scale),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Mth_Smile",
                i,
                V3::new(sgn * 0.0028 * cf * scale, 0.0, 0.0046 * cf * scale),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Mth_Open",
                i,
                V3::new(
                    0.0,
                    0.0,
                    (if upper {
                        0.0020
                    } else {
                        -0.0068 * (1.0 - 0.4 * cf)
                    }) * scale,
                ),
            );
            if v.x() > 0.006 {
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Mth_L_Up",
                    i,
                    V3::new(0.0, 0.0, 0.0042 * cf * scale),
                );
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Mth_L_Down",
                    i,
                    V3::new(0.0, 0.0, -0.0042 * cf * scale),
                );
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Mth_L_In",
                    i,
                    V3::new(-0.0034 * cf * scale, 0.0, 0.0),
                );
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Mth_L_Out",
                    i,
                    V3::new(0.0034 * cf * scale, 0.0, 0.0),
                );
            }
            if v.x() < -0.006 {
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Mth_R_Up",
                    i,
                    V3::new(0.0, 0.0, 0.0042 * cf * scale),
                );
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Mth_R_Down",
                    i,
                    V3::new(0.0, 0.0, -0.0042 * cf * scale),
                );
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Mth_R_In",
                    i,
                    V3::new(0.0034 * cf * scale, 0.0, 0.0),
                );
                put(
                    &mut out,
                    &mut maxd,
                    "Fac_Mth_R_Out",
                    i,
                    V3::new(-0.0034 * cf * scale, 0.0, 0.0),
                );
            }
        }
    }
    // forehead skin joins the brow channels at 0.35 falloff
    for i in 0..n {
        let v = body.verts[i];
        if body.zones[i] == "SKIN"
            && v.z() >= 1.594 * ctx.zs
            && v.z() <= 1.622 * ctx.zs
            && v.x().abs() >= 0.008
            && v.x().abs() <= 0.056
            && v.y() < -0.040
        {
            let inner = (1.0 - (v.x().abs() - 0.011) / 0.041).max(0.0);
            put(
                &mut out,
                &mut maxd,
                "Fac_Ebr_Up",
                i,
                V3::new(0.0, 0.0, 0.0021),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Ebr_Down",
                i,
                V3::new(0.0, 0.0, -0.0018),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Ebr_Angry",
                i,
                V3::new(0.0, 0.0, -0.0026 * inner),
            );
            put(
                &mut out,
                &mut maxd,
                "Fac_Ebr_Sad",
                i,
                V3::new(0.0, 0.0, 0.0022 * inner),
            );
        }
    }
    for nm in &names {
        rec.morph_max
            .insert(nm.clone(), json!(py_round(maxd[nm], 5)));
    }
    out
}

// ---------------------------------------------------------- assembly
fn uv_hash(uvs: &[(f64, f64)]) -> String {
    let mut h = Sha256::new();
    for (u, v) in uvs {
        h.update(format!("{u:.6},{v:.6};").as_bytes());
    }
    format!("{:x}", h.finalize())
}

fn bone_table(ctx: &Ctx, joints_l: &HandJoints, joints_r: &HandJoints) -> Vec<Bone> {
    let (rs, zs) = (ctx.rs, ctx.zs);
    let arm = get(&ctx.raw, "arm");
    let mut bones: Vec<Bone> = Vec::new();
    fn add(
        bones: &mut Vec<Bone>,
        name: &str,
        h: [f64; 3],
        t: [f64; 3],
        parent: Option<&str>,
        rs: f64,
        zs: f64,
        raw: bool,
    ) {
        let (h, t) = if raw {
            (V3(h), V3(t))
        } else {
            (
                V3::new(h[0] * rs, h[1] * rs, h[2] * zs),
                V3::new(t[0] * rs, t[1] * rs, t[2] * zs),
            )
        };
        let parent_idx = parent.map(|pn| {
            bones
                .iter()
                .position(|b| b.name == pn)
                .expect("parent bone")
        });
        bones.push(Bone {
            name: name.to_string(),
            head: h,
            tail: t,
            parent: parent_idx,
        });
    }
    add(
        &mut bones,
        "mixamorig:Hips",
        [0.0, 0.0, 0.930],
        [0.0, 0.0, 1.005],
        None,
        rs,
        zs,
        false,
    );
    add(
        &mut bones,
        "mixamorig:Spine",
        [0.0, 0.0, 1.005],
        [0.0, 0.0, 1.105],
        Some("mixamorig:Hips"),
        rs,
        zs,
        false,
    );
    add(
        &mut bones,
        "mixamorig:Spine1",
        [0.0, 0.0, 1.105],
        [0.0, 0.0, 1.225],
        Some("mixamorig:Spine"),
        rs,
        zs,
        false,
    );
    add(
        &mut bones,
        "mixamorig:Spine2",
        [0.0, 0.0, 1.225],
        [0.0, 0.0, 1.415],
        Some("mixamorig:Spine1"),
        rs,
        zs,
        false,
    );
    add(
        &mut bones,
        "mixamorig:Neck",
        [0.0, 0.0, 1.435],
        [0.0, 0.0, 1.500],
        Some("mixamorig:Spine2"),
        rs,
        zs,
        false,
    );
    add(
        &mut bones,
        "mixamorig:Head",
        [0.0, 0.0, 1.500],
        [0.0, 0.0, 1.680],
        Some("mixamorig:Neck"),
        rs,
        zs,
        false,
    );
    let shp = fv(get(arm, "shoulder"));
    let elp = fv(get(arm, "elbow"));
    let wrp = fv(get(arm, "wrist"));
    for (sgn, nm) in [(1.0, "Left"), (-1.0, "Right")] {
        add(
            &mut bones,
            &format!("mixamorig:{nm}Eye"),
            [sgn * 0.0325, -0.0414, 1.578],
            [sgn * 0.0325, -0.075, 1.578],
            Some("mixamorig:Head"),
            rs,
            zs,
            false,
        );
        let sv = [sgn * shp[0], shp[1], shp[2]];
        let ev = [sgn * elp[0], elp[1], elp[2]];
        let wv = [sgn * wrp[0], wrp[1], wrp[2]];
        let shoulder_tail = [sgn * shp[0] + sgn * 0.144, 0.0, 1.398];
        add(
            &mut bones,
            &format!("mixamorig:{nm}Shoulder"),
            sv,
            shoulder_tail,
            Some("mixamorig:Spine2"),
            rs,
            zs,
            false,
        );
        add(
            &mut bones,
            &format!("mixamorig:{nm}Arm"),
            shoulder_tail,
            ev,
            Some(&format!("mixamorig:{nm}Shoulder")),
            rs,
            zs,
            false,
        );
        add(
            &mut bones,
            &format!("mixamorig:{nm}ForeArm"),
            ev,
            wv,
            Some(&format!("mixamorig:{nm}Arm")),
            rs,
            zs,
            false,
        );
        add(
            &mut bones,
            &format!("mixamorig:{nm}Hand"),
            wv,
            [sgn * 0.290, 0.012, 0.790],
            Some(&format!("mixamorig:{nm}ForeArm")),
            rs,
            zs,
            false,
        );
        let joints = if sgn > 0.0 { joints_l } else { joints_r };
        for (fname, cap) in [
            ("thumb", "Thumb"),
            ("index", "Index"),
            ("middle", "Middle"),
            ("ring", "Ring"),
            ("pinky", "Pinky"),
        ] {
            let js = &joints[fname];
            for bi in 0..3 {
                let par = if bi == 0 {
                    format!("mixamorig:{nm}Hand")
                } else {
                    format!("mixamorig:{nm}Hand{cap}{bi}")
                };
                add(
                    &mut bones,
                    &format!("mixamorig:{nm}Hand{cap}{}", bi + 1),
                    js[bi].0,
                    js[bi + 1].0,
                    Some(&par),
                    rs,
                    zs,
                    true,
                );
            }
        }
        add(
            &mut bones,
            &format!("mixamorig:{nm}UpLeg"),
            [sgn * 0.088, 0.0, 0.885],
            [sgn * 0.096, 0.0, 0.475],
            Some("mixamorig:Hips"),
            rs,
            zs,
            false,
        );
        add(
            &mut bones,
            &format!("mixamorig:{nm}Leg"),
            [sgn * 0.096, 0.0, 0.475],
            [sgn * 0.100, 0.004, 0.095],
            Some(&format!("mixamorig:{nm}UpLeg")),
            rs,
            zs,
            false,
        );
        add(
            &mut bones,
            &format!("mixamorig:{nm}Foot"),
            [sgn * 0.100, 0.004, 0.095],
            [sgn * 0.100, -0.055, 0.040],
            Some(&format!("mixamorig:{nm}Leg")),
            rs,
            zs,
            false,
        );
        add(
            &mut bones,
            &format!("mixamorig:{nm}ToeBase"),
            [sgn * 0.100, -0.055, 0.040],
            [sgn * 0.100, -0.155, 0.028],
            Some(&format!("mixamorig:{nm}Foot")),
            rs,
            zs,
            false,
        );
    }
    bones
}

/// make_object's weight rule: normalise to unit sum when the
/// total deviates by more than 1e-6.
fn normalized_weights(w: &Weights) -> Weights {
    let tot: f64 = w.iter().map(|(_, v)| *v).sum();
    if tot > 0.0 && (tot - 1.0).abs() > 1e-6 {
        w.iter().map(|(k, v)| (k.clone(), v / tot)).collect()
    } else {
        w.clone()
    }
}

/// Convert a Part into a GLB mesh input: normals, skin slots
/// (descending weight, ties by vertex-group creation order),
/// material slots and palette colours.
fn part_to_mesh(
    part: &Part,
    name: &str,
    ctx: &Ctx,
    bones: &[Bone],
    morphs: Option<HashMap<String, Vec<V3>>>,
    collapse: bool,
) -> MeshIn {
    // palette colours (linear), first-appearance material order
    let mut colmap: HashMap<String, [f64; 4]> = HashMap::new();
    if let Some(pal) = ctx.raw.get("palette") {
        if let Some(obj) = pal.as_object() {
            for (cname, rgba) in obj {
                let a = fv(rgba);
                colmap.insert(
                    cname.clone(),
                    [srgb2lin(a[0]), srgb2lin(a[1]), srgb2lin(a[2]), a[3]],
                );
            }
        }
    }
    colmap.insert(
        "Heart".to_string(),
        [srgb2lin(0.85), srgb2lin(0.25), srgb2lin(0.55), 1.0],
    );
    let mut src_materials: Vec<(String, [f64; 4])> = Vec::new();
    for (_, m) in &part.faces {
        if !src_materials.iter().any(|(n, _)| n == m) {
            src_materials.push((m.clone(), colmap[m.as_str()]));
        }
    }
    let slot_of = |m: &str| src_materials.iter().position(|(n, _)| n == m).unwrap();
    let faces: Vec<(Vec<u32>, usize)> = part
        .faces
        .iter()
        .map(|(idxs, m)| (idxs.clone(), slot_of(m)))
        .collect();
    // group creation order: first appearance (weight > 0) scanning
    // the part's vertices in order
    let norm_weights: Vec<Weights> = part.weights.iter().map(normalized_weights).collect();
    let mut group_order: Vec<String> = Vec::new();
    for w in &norm_weights {
        for (bname, wt) in w {
            if *wt > 0.0 && !group_order.contains(bname) {
                group_order.push(bname.clone());
            }
        }
    }
    let bone_index = |name: &str| {
        bones
            .iter()
            .position(|b| b.name == name)
            .expect("weight bone") as u16
    };
    let skin: Vec<Vec<(u16, f32)>> = norm_weights
        .iter()
        .map(|w| {
            let mut infl: Vec<(usize, String, f64)> = w
                .iter()
                .filter(|(_, v)| *v > 0.0)
                .map(|(bname, v)| {
                    (
                        group_order.iter().position(|g| g == bname).unwrap(),
                        bname.clone(),
                        *v,
                    )
                })
                .collect();
            infl.sort_by(|a, b| a.0.cmp(&b.0));
            infl.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap());
            infl.truncate(4);
            infl.iter()
                .map(|(_, bname, v)| (bone_index(bname), *v as f32))
                .collect()
        })
        .collect();
    let face_idx: Vec<Vec<u32>> = part.faces.iter().map(|(idxs, _)| idxs.clone()).collect();
    // The Blender exporter emits plain corner (= vertex) normals
    // for meshes without shape keys, but reads normals from
    // KeyBlock.normals_split_get() when morph targets are
    // exported (fitted: export_morph=False on the oracle blend
    // removes every fan split; the split groups match
    // normals_split_get exactly). So the fan partition applies
    // exactly when this mesh carries morphs.
    let (fan_counts, corner_fan) = if morphs.is_some() {
        fan_partition(&face_idx, part.verts.len())
    } else {
        (
            vec![1usize; part.verts.len()],
            face_idx.iter().map(|f| vec![0u32; f.len()]).collect(),
        )
    };
    // Blender's mesh pipeline is f32: positions that coincide in
    // f32 are exactly coincident there, and the normal maths
    // (zero-edge corner angles of pi/2, zero-area fallbacks)
    // turns on that. The Part computes in f64, where sculpted
    // coincident verts differ by ~1e-8 and would measure
    // meaningless micro-angles — so normals are computed on the
    // f32-quantised positions, exactly as Blender sees them.
    let verts32: Vec<V3> = part
        .verts
        .iter()
        .map(|v| {
            V3::new(
                v.x() as f32 as f64,
                v.y() as f32 as f64,
                v.z() as f32 as f64,
            )
        })
        .collect();
    let normals = if morphs.is_some() {
        fan_normals(&verts32, &face_idx, &corner_fan, &fan_counts)
    } else {
        vertex_normals(&verts32, &face_idx, WeightMode::Angle)
            .into_iter()
            .map(|n| vec![n])
            .collect()
    };
    let morph_set = morphs.map(|m| {
        let names: Vec<String> = arr(get(&ctx.spec, "morphs")).iter().map(s).collect();
        let deltas: Vec<Vec<V3>> = names.iter().map(|nm| m[nm].clone()).collect();
        // Target normals: Blender evaluates the key and reads the
        // displaced mesh's fan normals; emit the delta against
        // the basis fan normals computed the same way. Key
        // positions are f32 absolutes in Blender, so the
        // displacement is formed in f32 too.
        let normal_deltas: Vec<Vec<Vec<V3>>> = deltas
            .iter()
            .map(|d| {
                let displaced: Vec<V3> = verts32
                    .iter()
                    .zip(d.iter())
                    .map(|(v, dv)| {
                        V3::new(
                            (v.x() as f32 + dv.x() as f32) as f64,
                            (v.y() as f32 + dv.y() as f32) as f64,
                            (v.z() as f32 + dv.z() as f32) as f64,
                        )
                    })
                    .collect();
                let dn = fan_normals(&displaced, &face_idx, &corner_fan, &fan_counts);
                dn.iter()
                    .zip(normals.iter())
                    .map(|(a, b)| a.iter().zip(b.iter()).map(|(x, y)| *x - *y).collect())
                    .collect()
            })
            .collect();
        MorphSet {
            names,
            deltas,
            normal_deltas: Some(normal_deltas),
        }
    });
    let (out_materials, slot_map) = if collapse {
        (
            vec![Material {
                name: "ExportVC".to_string(),
                base_color: [0.8, 0.8, 0.8, 1.0],
                roughness: 0.5,
                metallic: 0.0,
                double_sided: true,
            }],
            vec![0; src_materials.len()],
        )
    } else {
        (
            src_materials
                .iter()
                .map(|(n, c)| Material {
                    name: n.clone(),
                    base_color: *c,
                    roughness: 0.85,
                    metallic: 0.0,
                    double_sided: true,
                })
                .collect(),
            (0..src_materials.len()).collect(),
        )
    };
    MeshIn {
        name: name.to_string(),
        verts: part.verts.clone(),
        faces,
        corner_fan,
        normals,
        src_materials,
        out_materials,
        slot_map,
        vertex_colours: true,
        uv: Some(part.uvs.clone()),
        skin,
        morphs: morph_set,
    }
}

// ---------------------------------------------------------- posed strain
fn rot_x(a: f64) -> Mat3 {
    Mat3 {
        cols: [
            V3::new(1.0, 0.0, 0.0),
            V3::new(0.0, a.cos(), a.sin()),
            V3::new(0.0, -a.sin(), a.cos()),
        ],
    }
}
fn rot_y(a: f64) -> Mat3 {
    Mat3 {
        cols: [
            V3::new(a.cos(), 0.0, -a.sin()),
            V3::new(0.0, 1.0, 0.0),
            V3::new(a.sin(), 0.0, a.cos()),
        ],
    }
}
fn rot_z(a: f64) -> Mat3 {
    Mat3 {
        cols: [
            V3::new(a.cos(), a.sin(), 0.0),
            V3::new(-a.sin(), a.cos(), 0.0),
            V3::new(0.0, 0.0, 1.0),
        ],
    }
}

/// Blender Euler 'XYZ' composition: R = Rz * Ry * Rx.
fn euler_xyz(x: f64, y: f64, z: f64) -> Mat3 {
    rot_z(z).mul_m(&rot_y(y)).mul_m(&rot_x(x))
}

/// Native linear-blend skinning under the record's fixed pose,
/// replicating Blender's pose evaluation (matrix_basis composed
/// with the rest local, hierarchy-composed), in Blender space.
fn posed_verts(part: &Part, bones: &[Bone]) -> Vec<V3> {
    let nb = bones.len();
    let mut rest_r: Vec<Mat3> = Vec::with_capacity(nb);
    for b in bones {
        rest_r.push(bone_frame_bl(&(b.tail - b.head)));
    }
    let mut local_r: Vec<Mat3> = Vec::with_capacity(nb);
    let mut local_t: Vec<V3> = Vec::with_capacity(nb);
    for (i, b) in bones.iter().enumerate() {
        match b.parent {
            None => {
                local_r.push(rest_r[i]);
                local_t.push(b.head);
            }
            Some(p) => {
                let pinv = rest_r[p].transposed();
                local_r.push(pinv.mul_m(&rest_r[i]));
                local_t.push(pinv.mul_v(&(b.head - bones[p].head)));
            }
        }
    }
    let pose: HashMap<&str, (f64, f64, f64)> = HashMap::from([
        ("mixamorig:Neck", (0.436, 0.0, 0.0)),
        ("mixamorig:Head", (0.0, 0.0, 0.30)),
        ("mixamorig:Spine", (0.12, 0.0, 0.0)),
        ("mixamorig:LeftArm", (-0.55, 0.0, 0.0)),
        ("mixamorig:LeftForeArm", (-0.50, 0.0, 0.0)),
        ("mixamorig:LeftHand", (0.40, 0.0, 0.0)),
        ("mixamorig:LeftUpLeg", (-0.45, 0.0, 0.0)),
        ("mixamorig:LeftLeg", (0.35, 0.0, 0.0)),
        ("mixamorig:LeftEye", (0.0, 0.0, 0.30)),
        ("mixamorig:RightEye", (0.0, 0.0, 0.30)),
    ]);
    // Blender pose composition, fitted exactly against the
    // oracle's depsgraph dump (max vertex difference 0.0 over all
    // 3213 body verts): the pose local is rest_local @ basis —
    // the basis rotates in the bone's rest-local frame and the
    // rest translation passes through unchanged.
    let mut pose_r: Vec<Mat3> = Vec::with_capacity(nb);
    let mut pose_t: Vec<V3> = Vec::with_capacity(nb);
    for (i, b) in bones.iter().enumerate() {
        let basis = match pose.get(b.name.as_str()) {
            Some((x, y, z)) => euler_xyz(*x, *y, *z),
            None => Mat3::identity(),
        };
        let (lr, lt) = (local_r[i].mul_m(&basis), local_t[i]);
        match b.parent {
            None => {
                pose_r.push(lr);
                pose_t.push(lt);
            }
            Some(p) => {
                pose_r.push(pose_r[p].mul_m(&lr));
                pose_t.push(pose_r[p].mul_v(&lt) + pose_t[p]);
            }
        }
    }
    let bone_index = |name: &str| bones.iter().position(|b| b.name == name).unwrap();
    part.verts
        .iter()
        .zip(part.weights.iter())
        .map(|(v, w)| {
            let nw = normalized_weights(w);
            let mut acc = V3::zero();
            let mut any = false;
            for (bname, wt) in &nw {
                if *wt <= 0.0 {
                    continue;
                }
                any = true;
                let bi = bone_index(bname);
                let local = rest_r[bi].transposed().mul_v(&(*v - bones[bi].head));
                acc = acc + (pose_r[bi].mul_v(&local) + pose_t[bi]) * *wt;
            }
            if any { acc } else { *v }
        })
        .collect()
}

fn posed_strain(ctx: &Ctx, part: &Part, bones: &[Bone], rec: &mut Rec) {
    use std::collections::HashSet;
    let mut edges: HashSet<(u32, u32)> = HashSet::new();
    for (idxs, _) in &part.faces {
        let n = idxs.len();
        for a in 0..n {
            let (i, j) = (idxs[a], idxs[(a + 1) % n]);
            edges.insert((i.min(j), i.max(j)));
        }
    }
    let posed = posed_verts(part, bones);
    let arm = get(&ctx.spec, "arm");
    let wr = fv(get(arm, "wrist"));
    let sh = fv(get(arm, "shoulder"));
    let w_l = V3::new(wr[0], wr[1], wr[2]);
    let s_l = V3::new(sh[0] + 0.144, 0.0, 1.398);
    let zone = |e: (u32, u32)| -> Option<&'static str> {
        let a = part.verts[e.0 as usize];
        let b = part.verts[e.1 as usize];
        if (1.435..=1.470).contains(&a.z()) && (1.435..=1.470).contains(&b.z()) {
            return Some("neck_weld");
        }
        if (a - w_l).length() < 0.045 && (b - w_l).length() < 0.045 {
            return Some("wrist_weld_L");
        }
        if (a - s_l).length() < 0.11 && (b - s_l).length() < 0.11 {
            return Some("shoulder_L");
        }
        if (0.80..=0.93).contains(&a.z())
            && (0.80..=0.93).contains(&b.z())
            && a.x() > 0.04
            && b.x() > 0.04
        {
            return Some("hip_L");
        }
        None
    };
    let mut out: Map<String, Value> = Map::new();
    for e in &edges {
        let rl = (part.verts[e.0 as usize] - part.verts[e.1 as usize]).length();
        if rl <= 0.0 {
            continue;
        }
        let zn = match zone(*e) {
            Some(z) => z,
            None => continue,
        };
        let pl = (posed[e.0 as usize] - posed[e.1 as usize]).length();
        let st = (pl - rl).abs() / rl;
        let cur = out.get(zn).map(|v| f(v)).unwrap_or(0.0);
        if st > cur {
            out.insert(zn.to_string(), json!(py_round(st, 4)));
        }
    }
    rec.posed_strain_max = out;
}

// ---------------------------------------------------------- main
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: foundry-build-character <workdir> <spec.json>");
        std::process::exit(2);
    }
    let workdir = std::path::PathBuf::from(&args[1]);
    let spec_path = workdir.join(&args[2]);
    let raw: Value = serde_json::from_str(&std::fs::read_to_string(&spec_path).expect("read spec"))
        .expect("parse spec");
    let zs = raw.get("z_scale").map(|v| f(v)).unwrap_or(1.0);
    let rs = raw.get("radial_scale").map(|v| f(v)).unwrap_or(1.0);
    let char_name = s(get(&raw, "character"));
    let mut spec = raw.clone();
    scale_spec(&mut spec, zs, rs);
    continuous_neck_band(&mut spec, zs, rs);
    let ctx = Ctx {
        raw,
        spec,
        zs,
        rs,
        name: char_name,
    };
    let mut rec = Rec::default();
    // The right hand is the mirrored left hand, prepared before
    // the main build (as in the Python's module-level prepare);
    // its build_hand call also feeds the shared webbing count.
    let arm_spec = get(&ctx.spec, "arm");
    let wrist_spec = fv(get(arm_spec, "wrist"));
    let w_l = V3::new(wrist_spec[0], wrist_spec[1], wrist_spec[2]);
    let (hp, joints_l_pre, wr_pre) = build_hand(&ctx, w_l, &mut rec);
    let right_hand_part = mirror_part(&hp, &[("Left", "Right")]);
    let mut joints_r_pre: HandJoints = HashMap::new();
    for (fname, js) in &joints_l_pre {
        joints_r_pre.insert(
            fname.clone(),
            [
                V3::new(-js[0].x(), js[0].y(), js[0].z()),
                V3::new(-js[1].x(), js[1].y(), js[1].z()),
                V3::new(-js[2].x(), js[2].y(), js[2].z()),
                V3::new(-js[3].x(), js[3].y(), js[3].z()),
            ],
        );
    }
    let _ = wr_pre;
    // ---- main build
    let (torso, torso_rings) = build_torso(&ctx, &mut rec);
    let neck_body_ring = torso_rings[0].clone();
    let uv_torso_pre = uv_hash(&torso.uvs);
    let torso_n = torso.verts.len();
    let (head, heart_targets, neck_head_ring) = build_head(&ctx, &mut rec);
    let uv_head_pre = uv_hash(&head.uvs);
    let head_n = head.verts.len();
    let mut body = torso;
    let off_h = body.verts.len();
    body.merge(&head);
    let head_ring_shifted: Vec<u32> = neck_head_ring.iter().map(|i| i + off_h as u32).collect();
    let tris = bridge(
        &mut body,
        &neck_body_ring,
        &head_ring_shifted,
        &V3::new(0.0, 0.002, 1.452),
        "Skin",
    );
    rec.welds.insert("neck_bridge_tris".into(), json!(tris));
    let pelvis = build_pelvis_legs(&ctx, &mut rec);
    body.merge(&pelvis);
    let mut hand_joints: HashMap<String, HandJoints> = HashMap::new();
    for (sgn, side) in [(1.0, "Left"), (-1.0, "Right")] {
        let (arm_part, wrist_ring_local, _bw) = build_arm(&ctx, sgn, side, &mut rec);
        let off_a = body.verts.len() as u32;
        body.merge(&arm_part);
        let wrist_arm: Vec<u32> = wrist_ring_local.iter().map(|i| i + off_a).collect();
        let w = V3::new(sgn * wrist_spec[0], wrist_spec[1], wrist_spec[2]);
        let (hand_part, joints, wrist_hand_local) = if sgn > 0.0 {
            build_hand(&ctx, w, &mut rec)
        } else {
            (
                right_hand_part.clone(),
                joints_r_pre.clone(),
                wr_pre.clone(),
            )
        };
        hand_joints.insert(side.to_string(), joints);
        let off_hd = body.verts.len() as u32;
        body.merge(&hand_part);
        let wrist_hand: Vec<u32> = wrist_hand_local.iter().map(|i| i + off_hd).collect();
        let t2 = bridge(&mut body, &wrist_arm, &wrist_hand, &w, "Skin");
        rec.welds
            .insert(format!("wrist_{side}_bridge_tris"), json!(t2));
        rec.welds.insert(
            format!("wrist_{side}_ring_verts"),
            json!([wrist_arm.len(), wrist_hand.len()]),
        );
    }
    // UV protection verification
    let uv_torso_post = uv_hash(&body.uvs[..torso_n]);
    let uv_head_post = uv_hash(&body.uvs[off_h..off_h + head_n]);
    rec.uv_protection
        .insert("torso_pre".into(), json!(uv_torso_pre));
    rec.uv_protection
        .insert("torso_post".into(), json!(uv_torso_post.clone()));
    rec.uv_protection.insert(
        "torso_unchanged".into(),
        json!(uv_torso_pre == uv_torso_post),
    );
    rec.uv_protection
        .insert("head_pre".into(), json!(uv_head_pre));
    rec.uv_protection
        .insert("head_post".into(), json!(uv_head_post.clone()));
    rec.uv_protection
        .insert("head_unchanged".into(), json!(uv_head_pre == uv_head_post));
    let heart_shifted: HashMap<u32, V3> = heart_targets
        .iter()
        .map(|(k, v)| (k + off_h as u32, *v))
        .collect();
    let morphs = compute_morphs(&ctx, &body, &heart_shifted, &mut rec);
    let mut hair = build_hair(&ctx, &mut rec);
    post_scale(&mut hair, rs, zs);
    let g1 = get(&ctx.spec, "garment1").clone();
    let g2 = get(&ctx.spec, "garment2").clone();
    let mut outfit = build_outfit(&ctx, &g1, &mut rec);
    post_scale(&mut outfit, rs, zs);
    let mut outfit_end = build_outfit(&ctx, &g2, &mut rec);
    post_scale(&mut outfit_end, rs, zs);
    rec.body = (body.verts.len(), body.faces.len());
    let bones = bone_table(&ctx, &hand_joints["Left"], &hand_joints["Right"]);
    rec.bones = bones.len();
    posed_strain(&ctx, &body, &bones, &mut rec);
    // ---- emit
    let solved = solve(&bones);
    let name = ctx.name.clone();
    let meshes = vec![
        part_to_mesh(
            &body,
            &format!("{name}_Body"),
            &ctx,
            &bones,
            Some(morphs),
            true,
        ),
        part_to_mesh(&hair, &format!("{name}_Hair"), &ctx, &bones, None, false),
        part_to_mesh(&outfit, &format!("{name}_Outfit"), &ctx, &bones, None, true),
        part_to_mesh(
            &outfit_end,
            &format!("{name}_OutfitEnd"),
            &ctx,
            &bones,
            None,
            true,
        ),
    ];
    let arm_in = ArmatureIn {
        name: "Armature".to_string(),
        bones,
        solved,
    };
    let glb_path = workdir.join(format!("{}.glb", name.to_lowercase()));
    torogao_foundry::glb::write_glb(
        &glb_path,
        &meshes,
        &arm_in,
        torogao_foundry::glb::SceneShape::MeshesUnderArmature,
    )
    .expect("write glb");
    rec.outputs
        .insert("glb".into(), json!(glb_path.to_string_lossy()));
    rec.outputs.insert(
        "glb_materials".into(),
        json!("one ExportVC + COLOR_0 per skinned mesh"),
    );
    let mut record = Map::new();
    record.insert("bones".into(), json!(rec.bones));
    record.insert(
        "body".into(),
        json!({"verts": rec.body.0, "faces": rec.body.1}),
    );
    record.insert(
        "morph_max_displacement_m".into(),
        Value::Object(rec.morph_max),
    );
    record.insert("outputs".into(), Value::Object(rec.outputs));
    record.insert("parts".into(), Value::Object(rec.parts));
    record.insert(
        "posed_strain_max".into(),
        Value::Object(rec.posed_strain_max),
    );
    record.insert("radial_scale".into(), json!(rs));
    record.insert("uv_protection".into(), Value::Object(rec.uv_protection));
    record.insert("webbing_tris".into(), json!(rec.webbing_tris));
    record.insert("weld_rings".into(), Value::Object(rec.weld_rings));
    record.insert("welds".into(), Value::Object(rec.welds));
    record.insert("z_scale".into(), json!(zs));
    let record_path = workdir.join("build_record.json");
    std::fs::write(
        &record_path,
        serde_json::to_string_pretty(&Value::Object(record)).expect("serialize record"),
    )
    .expect("write record");
    println!(
        "BUILD OK {{\"verts\": {}, \"faces\": {}}} bones {}",
        rec.body.0, rec.body.1, rec.bones
    );
}
