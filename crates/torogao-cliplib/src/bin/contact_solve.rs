//! Port of `tools/contact_solve.py` — author_embrace, the Phase-1
//! contact-solving authoring aid (G-A item A3, lite) and
//! proof-scene author for Lane GA.
//!
//! Authors a short embrace/hold paired scene for Prima + Wrenna:
//! instance placements are solved so the two bodies stand facing,
//! chests close, sampled torso separation >= 0.01 m; the approach
//! is an integer-frame ramp (smoothstep over frames 6..42 of 0..72
//! at 24/1) carried on the Hips translation channels; three arm
//! chains are solved by deterministic CCD (bounded iterations,
//! fixed order, no randomness) and baked as motion-clip/2 keys
//! every 3 frames. A loss report records the CCD residuals.
//!
//! Deterministic: same inputs -> same document bytes.
//!
//! Named deviation for testability: the two rig paths keep the
//! Python original's hardcoded defaults, overridable via the
//! CONTACT_SOLVE_PRIMA_GLB / CONTACT_SOLVE_WRENNA_GLB environment
//! variables (the differential harness points them at synthetic
//! rigs; unset, behaviour is the original's).

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use torogao_cliplib::glbkit::{
    Glb, IDENTITY, Mat4, Pose, Quat, Vec3, dist, mat_inv, mat_to_q, norm3, q_conj, q_mul, q_norm,
    q_to_mat, trs_matrix,
};
use torogao_cliplib::pyjson::{dumps_pretty, repr_f64};

const PRIMA_GLB_DEFAULT: &str =
    "/home/phaedrus/.local/share/pax/finish-programme-20261201/out/prima_finished_dh1_hairgrad.glb";
const WRENNA_GLB_DEFAULT: &str = "/home/phaedrus/.local/share/pax/fleet-buildout-20261201/wrenna/wrenna_finished_vc_hairbound_ornbound.glb";

const RATE: (i64, i64) = (24, 1);
const RANGE: (i64, i64) = (0, 72);
const KEY_STEP: i64 = 3;
const APPROACH: (i64, i64) = (6, 42);
const EXTRA_START: f64 = 0.30;

fn rig_identity(glb: &Glb) -> String {
    let names: Vec<String> = glb
        .joints
        .iter()
        .map(|j| {
            glb.nodes[*j]
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        })
        .collect();
    let d = Sha256::digest(names.join("\n").as_bytes());
    d.iter().map(|x| format!("{x:02x}")).collect()
}

fn file_sha256(path: &str) -> String {
    let bytes = std::fs::read(path).unwrap();
    let d = Sha256::digest(&bytes);
    d.iter().map(|x| format!("{x:02x}")).collect()
}

fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn approach_s(frame: i64) -> f64 {
    let (a, b) = APPROACH;
    smoothstep((frame - a) as f64 / (b - a) as f64)
}

fn world_rot(world: &[Mat4], idx: usize) -> Quat {
    let m = world[idx];
    mat_to_q(&[
        [m[0][0], m[0][1], m[0][2]],
        [m[1][0], m[1][1], m[1][2]],
        [m[2][0], m[2][1], m[2][2]],
    ])
}

/// C `%.8g` (numpy's default float printing precision): 8
/// significant digits, fixed notation for decimal exponents in
/// `[-4, 8)`, trailing zeros stripped.
fn fmt_g8(x: f64) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    let sci = format!("{:.7e}", x);
    let (mant, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let neg = mant.starts_with('-');
    let mut digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if (-4..8).contains(&exp) {
        let nd = digits.len() as i32;
        if exp >= nd - 1 {
            out.push_str(&digits);
            for _ in 0..(exp - (nd - 1)) {
                out.push('0');
            }
        } else if exp >= 0 {
            let split = (exp + 1) as usize;
            out.push_str(&digits[..split]);
            out.push('.');
            out.push_str(&digits[split..]);
        } else {
            out.push_str("0.");
            for _ in 0..(-exp - 1) {
                out.push('0');
            }
            out.push_str(&digits);
        }
    } else {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        let ae = exp.abs();
        if ae < 10 {
            out.push('0');
        }
        out.push_str(&ae.to_string());
    }
    out
}

/// numpy `str()` of a float vector, as the Python original's
/// `print(...)` rendered it (8 significant digits, trailing `.`
/// on integral values, elements right-aligned to the widest).
fn np_vec_str(v: &[f64]) -> String {
    let fmt_one = |x: f64| -> String {
        if x == 0.0 {
            return "0.".to_string();
        }
        let mut s = fmt_g8(x);
        if !s.contains('.') && !s.contains('e') {
            s.push('.');
        }
        s
    };
    let parts: Vec<String> = v.iter().map(|x| fmt_one(*x)).collect();
    let w = parts.iter().map(|p| p.len()).max().unwrap_or(0);
    // numpy pads each element to the widest, trailing spaces, one
    // space between elements (as the GT stdout shows).
    let padded: Vec<String> = parts.iter().map(|p| format!("{p:<w$}")).collect();
    format!("[{}]", padded.join(" "))
}

struct Rig {
    glb: Glb,
    rest_world: Vec<Mat4>,
    rest_local_q: HashMap<usize, Quat>,
    rest_local_t: HashMap<usize, Vec3>,
}

impl Rig {
    fn new(path: &str) -> Rig {
        let glb = Glb::load(path);
        let rest_world = glb.fk(None, None);
        let mut rest_local_q = HashMap::new();
        let mut rest_local_t = HashMap::new();
        for (i, n) in glb.nodes.iter().enumerate() {
            let q: Quat = match n.get("rotation") {
                Some(v) => [
                    v[0].as_f64().unwrap(),
                    v[1].as_f64().unwrap(),
                    v[2].as_f64().unwrap(),
                    v[3].as_f64().unwrap(),
                ],
                None => [0.0, 0.0, 0.0, 1.0],
            };
            let t: Vec3 = match n.get("translation") {
                Some(v) => [
                    v[0].as_f64().unwrap(),
                    v[1].as_f64().unwrap(),
                    v[2].as_f64().unwrap(),
                ],
                None => [0.0, 0.0, 0.0],
            };
            rest_local_q.insert(i, q);
            rest_local_t.insert(i, t);
        }
        Rig {
            glb,
            rest_world,
            rest_local_q,
            rest_local_t,
        }
    }

    fn joint_pos(&self, world: &[Mat4], name: &str) -> Vec3 {
        self.glb.joint_world_pos(world, name)
    }

    fn forward(&self) -> Vec3 {
        let foot = self.joint_pos(&self.rest_world, "mixamorig:LeftFoot");
        let toe = self.joint_pos(&self.rest_world, "mixamorig:LeftToeBase");
        let mut f = [toe[0] - foot[0], 0.0, toe[2] - foot[2]];
        let n = norm3(f);
        f = [f[0] / n, f[1] / n, f[2] / n];
        f
    }
}

type PoseMap = HashMap<(String, String), Vec<f64>>;

fn pose_to_clip_pose(pose: &PoseMap) -> Pose {
    pose.iter()
        .map(|((name, prop), v)| {
            (
                ("joint".to_string(), name.clone(), prop.clone()),
                torogao_cliplib::glbkit::ClipVal::Num(v.clone()),
            )
        })
        .collect()
}

/// CCD solve, a direct port: `pose` mutated in place; returns the
/// final residual in metres.
fn ccd_solve(
    rig: &Rig,
    pose: &mut PoseMap,
    chain_names: &[String],
    target_local: Vec3,
    iters: usize,
    tol: f64,
) -> f64 {
    let glb = &rig.glb;
    let idx: Vec<usize> = chain_names
        .iter()
        .map(|n| glb.name_to_idx[n.as_str()])
        .collect();
    for _ in 0..iters {
        let world = glb.fk(Some(&pose_to_clip_pose(pose)), None);
        let end = [
            world[idx[idx.len() - 1]][0][3],
            world[idx[idx.len() - 1]][1][3],
            world[idx[idx.len() - 1]][2][3],
        ];
        let err = [
            target_local[0] - end[0],
            target_local[1] - end[1],
            target_local[2] - end[2],
        ];
        if norm3(err) < tol {
            break;
        }
        for pos in (0..idx.len() - 1).rev() {
            let j = idx[pos];
            let world = glb.fk(Some(&pose_to_clip_pose(pose)), None);
            let jp = [world[j][0][3], world[j][1][3], world[j][2][3]];
            let end = [
                world[idx[idx.len() - 1]][0][3],
                world[idx[idx.len() - 1]][1][3],
                world[idx[idx.len() - 1]][2][3],
            ];
            let mut v1 = [end[0] - jp[0], end[1] - jp[1], end[2] - jp[2]];
            let mut v2 = [
                target_local[0] - jp[0],
                target_local[1] - jp[1],
                target_local[2] - jp[2],
            ];
            let n1 = norm3(v1);
            let n2 = norm3(v2);
            if n1 < 1e-9 || n2 < 1e-9 {
                continue;
            }
            v1 = [v1[0] / n1, v1[1] / n1, v1[2] / n1];
            v2 = [v2[0] / n2, v2[1] / n2, v2[2] / n2];
            let mut axis = [
                v1[1] * v2[2] - v1[2] * v2[1],
                v1[2] * v2[0] - v1[0] * v2[2],
                v1[0] * v2[1] - v1[1] * v2[0],
            ];
            let s = norm3(axis);
            if s < 1e-9 {
                continue;
            }
            axis = [axis[0] / s, axis[1] / s, axis[2] / s];
            let mut angle = s.clamp(-1.0, 1.0).asin();
            if v1[0] * v2[0] + v1[1] * v2[1] + v1[2] * v2[2] < 0.0 {
                angle = std::f64::consts::PI - angle;
            }
            let dq: Quat = [
                axis[0] * (angle / 2.0).sin(),
                axis[1] * (angle / 2.0).sin(),
                axis[2] * (angle / 2.0).sin(),
                (angle / 2.0).cos(),
            ];
            let pq = match glb.parent.get(&j) {
                Some(p) => world_rot(&world, *p),
                None => [0.0, 0.0, 0.0, 1.0],
            };
            let name = &chain_names[pos];
            let key = (name.clone(), "rotation".to_string());
            let cur: Quat = match pose.get(&key) {
                Some(v) => [v[0], v[1], v[2], v[3]],
                None => rig.rest_local_q[&j],
            };
            let newq = q_mul(q_conj(pq), q_mul(dq, q_mul(pq, cur)));
            pose.insert(key, q_norm(newq).to_vec());
        }
    }
    let world = glb.fk(Some(&pose_to_clip_pose(pose)), None);
    let end_idx = idx[idx.len() - 1];
    dist(
        target_local,
        [
            world[end_idx][0][3],
            world[end_idx][1][3],
            world[end_idx][2][3],
        ],
    )
}

fn push_residual(residuals: &mut Vec<(String, Vec<(i64, f64)>)>, label: &str, f: i64, r: f64) {
    match residuals.iter_mut().find(|(l, _)| l == label) {
        Some((_, rows)) => rows.push((f, r)),
        None => residuals.push((label.to_string(), vec![(f, r)])),
    }
}

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let out_scene = &argv[0];
    let out_loss = &argv[1];
    let prima_path =
        std::env::var("CONTACT_SOLVE_PRIMA_GLB").unwrap_or_else(|_| PRIMA_GLB_DEFAULT.to_string());
    let wrenna_path = std::env::var("CONTACT_SOLVE_WRENNA_GLB")
        .unwrap_or_else(|_| WRENNA_GLB_DEFAULT.to_string());
    let prima = Rig::new(&prima_path);
    let wrenna = Rig::new(&wrenna_path);
    let fa = prima.forward();
    let fb = wrenna.forward();
    println!(
        "prima forward {} wrenna forward {}",
        np_vec_str(&fa),
        np_vec_str(&fb)
    );
    let head = prima.joint_pos(&prima.rest_world, "mixamorig:Head");
    let hips = prima.joint_pos(&prima.rest_world, "mixamorig:Hips");
    println!(
        "prima head y {} hips {}",
        repr_f64(head[1]),
        np_vec_str(&hips)
    );

    // Placement for Wrenna: yaw so her forward faces Prima's.
    fn yaw_of(v: Vec3) -> f64 {
        v[0].atan2(v[2])
    }
    let theta = yaw_of([-fa[0], -fa[1], -fa[2]]) - yaw_of(fb);
    let q_yaw: Quat = [0.0, (theta / 2.0).sin(), 0.0, (theta / 2.0).cos()];

    // Choose facing distance: smallest d with torso-sample
    // separation >= 0.01 m at rest pose.
    fn torso_filter(name: &str) -> bool {
        ["Body", "Torso", "Pelvis"]
            .iter()
            .any(|tok| name.contains(tok))
    }
    let mut chosen: Option<(f64, f64, Mat4)> = None;
    let mut di = 0;
    loop {
        let d = 0.30 + di as f64 * 0.01;
        if d >= 0.701 {
            break;
        }
        di += 1;
        let place_b = trs_matrix([fa[0] * d, 0.0, fa[2] * d], q_yaw, [1.0, 1.0, 1.0]);
        let wa = prima.glb.fk(None, None);
        let wb = wrenna.glb.fk(None, Some(&place_b));
        let (va, _) = prima.glb.skinned_vertices(&wa, &torso_filter, 800);
        let (vb, _) = wrenna.glb.skinned_vertices(&wb, &torso_filter, 800);
        let mut mind = f64::INFINITY;
        for p in &va {
            for q in &vb {
                let dd = dist(*p, *q);
                if dd < mind {
                    mind = dd;
                }
            }
        }
        if mind >= 0.01 {
            chosen = Some((d, mind, place_b));
            break;
        }
    }
    let Some((dist_facing, torso_sep, place_b)) = chosen else {
        println!("NO facing distance found");
        return 1;
    };
    println!("facing distance {dist_facing:.2} m, rest torso separation {torso_sep:.4} m");

    let place_a = IDENTITY;
    let hips_a = "mixamorig:Hips";
    let mut hips_parent_world_q: HashMap<usize, Quat> = HashMap::new();
    for (rid, rig) in [(0usize, &prima), (1usize, &wrenna)] {
        let p = rig.glb.parent[&rig.glb.name_to_idx[hips_a]];
        hips_parent_world_q.insert(rid, world_rot(&rig.rest_world, p));
    }
    let hips_pose = |rig: &Rig, rid: usize, world_offset: Vec3| -> PoseMap {
        let pq = hips_parent_world_q[&rid];
        let rot = q_to_mat(q_conj(pq));
        let local_off = [
            rot[0][0] * world_offset[0] + rot[0][1] * world_offset[1] + rot[0][2] * world_offset[2],
            rot[1][0] * world_offset[0] + rot[1][1] * world_offset[1] + rot[1][2] * world_offset[2],
            rot[2][0] * world_offset[0] + rot[2][1] * world_offset[1] + rot[2][2] * world_offset[2],
        ];
        let rest_t = rig.rest_local_t[&rig.glb.name_to_idx[hips_a]];
        let mut pose = PoseMap::new();
        pose.insert(
            (hips_a.to_string(), "translation".to_string()),
            vec![
                rest_t[0] + local_off[0],
                rest_t[1] + local_off[1],
                rest_t[2] + local_off[2],
            ],
        );
        pose
    };

    let arm = ["mixamorig:{}Arm", "mixamorig:{}ForeArm", "mixamorig:{}Hand"];
    let mut loss = json!({
        "chains": {},
        "channels_not_authored": [
            "finger joint rotations (all): no keys authored in this proof clip",
            "spine/head rotations: no keys authored; the embrace is carried by root approach + arm chains",
            "morph target (Fac_) channels: no keys authored; no expression claim is made for this clip",
            "cloth/hair spring joints: no keys authored; spring payloads are presentation, not clip data",
        ],
    });

    let key_frames: Vec<i64> = (RANGE.0..=RANGE.1).step_by(KEY_STEP as usize).collect();
    // solved[rig_id][joint_name] = {frame: value}
    let mut solved: HashMap<String, HashMap<String, HashMap<i64, Vec<f64>>>> = HashMap::new();
    let mut residuals: Vec<(String, Vec<(i64, f64)>)> = Vec::new();

    for f in &key_frames {
        let s = approach_s(*f);
        let off_a = [fa[0] * (s * 0.04), fa[1] * (s * 0.04), fa[2] * (s * 0.04)];
        let off_b = [
            fa[0] * (-(1.0 - s) * EXTRA_START),
            fa[1] * (-(1.0 - s) * EXTRA_START),
            fa[2] * (-(1.0 - s) * EXTRA_START),
        ];
        let mut pose_a = hips_pose(&prima, 0, off_a);
        let mut pose_b = hips_pose(&wrenna, 1, off_b);
        let wa = prima
            .glb
            .fk(Some(&pose_to_clip_pose(&pose_a)), Some(&place_a));
        let wb = wrenna
            .glb
            .fk(Some(&pose_to_clip_pose(&pose_b)), Some(&place_b));
        // Aim points (world).
        let sh_l = wrenna.glb.joint_world_pos(&wb, "mixamorig:LeftArm");
        let sh_r = wrenna.glb.joint_world_pos(&wb, "mixamorig:RightArm");
        let spine_w = wrenna.glb.joint_world_pos(&wb, "mixamorig:Spine");
        let mut out_l = [
            sh_l[0] - spine_w[0],
            sh_l[1] - spine_w[1],
            sh_l[2] - spine_w[2],
        ];
        let n = norm3(out_l);
        out_l = [out_l[0] / n, out_l[1] / n, out_l[2] / n];
        let mut out_r = [
            sh_r[0] - spine_w[0],
            sh_r[1] - spine_w[1],
            sh_r[2] - spine_w[2],
        ];
        let n = norm3(out_r);
        out_r = [out_r[0] / n, out_r[1] / n, out_r[2] / n];
        let t1 = [
            sh_l[0] + out_l[0] * (0.03 + 0.07 + 0.01),
            sh_l[1] + out_l[1] * (0.03 + 0.07 + 0.01),
            sh_l[2] + out_l[2] * (0.03 + 0.07 + 0.01),
        ];
        let t3 = [
            sh_r[0] + out_r[0] * (0.03 + 0.07 + 0.03),
            sh_r[1] + out_r[1] * (0.03 + 0.07 + 0.03),
            sh_r[2] + out_r[2] * (0.03 + 0.07 + 0.03),
        ];
        let arm_a = prima.glb.joint_world_pos(&wa, "mixamorig:LeftArm");
        let spine2_a = prima.glb.joint_world_pos(&wa, "mixamorig:Spine2");
        let mut out_a = [
            arm_a[0] - spine2_a[0],
            arm_a[1] - spine2_a[1],
            arm_a[2] - spine2_a[2],
        ];
        let n = norm3(out_a);
        out_a = [out_a[0] / n, out_a[1] / n, out_a[2] / n];
        let t2 = [
            arm_a[0] + out_a[0] * (0.03 + 0.06 + 0.02),
            arm_a[1] + out_a[1] * (0.03 + 0.06 + 0.02),
            arm_a[2] + out_a[2] * (0.03 + 0.06 + 0.02),
        ];
        let hr_a_r = prima.glb.joint_world_pos(&wa, "mixamorig:RightHand");
        let hr_a_l = prima.glb.joint_world_pos(&wa, "mixamorig:LeftHand");
        let hr_b_r = wrenna.glb.joint_world_pos(&wb, "mixamorig:RightHand");
        let blend = |rest: Vec3, target: Vec3| -> Vec3 {
            [
                (1.0 - s) * rest[0] + s * target[0],
                (1.0 - s) * rest[1] + s * target[1],
                (1.0 - s) * rest[2] + s * target[2],
            ]
        };
        let t1 = blend(hr_a_r, t1);
        let t3 = blend(hr_a_l, t3);
        let t2 = blend(hr_b_r, t2);
        let to_local = |place: &Mat4, p: Vec3| -> Vec3 {
            let inv = mat_inv(place);
            mat_apply4(&inv, p)
        };
        let t1_local = to_local(&place_a, t1);
        let t3_local = to_local(&place_a, t3);
        let t2_local = to_local(&place_b, t2);
        // Solve Prima's two chains (sequential, deterministic).
        for (side, target, label) in [
            ("Right", t1_local, "prima-right-arm"),
            ("Left", t3_local, "prima-left-arm"),
        ] {
            let chain: Vec<String> = arm.iter().map(|p| p.replace("{}", side)).collect();
            let r = ccd_solve(&prima, &mut pose_a, &chain, target, 80, 0.0015);
            push_residual(&mut residuals, label, *f, r);
            for n_name in &chain {
                let v = pose_a
                    .get(&(n_name.clone(), "rotation".to_string()))
                    .cloned()
                    .unwrap_or_else(|| {
                        prima.rest_local_q[&prima.glb.name_to_idx[n_name.as_str()]].to_vec()
                    });
                solved
                    .entry("prima".to_string())
                    .or_default()
                    .entry(n_name.clone())
                    .or_default()
                    .insert(*f, v);
            }
        }
        // Wrenna's right chain.
        let chain: Vec<String> = arm.iter().map(|p| p.replace("{}", "Right")).collect();
        let r = ccd_solve(&wrenna, &mut pose_b, &chain, t2_local, 80, 0.0015);
        push_residual(&mut residuals, "wrenna-right-arm", *f, r);
        for n_name in &chain {
            let v = pose_b
                .get(&(n_name.clone(), "rotation".to_string()))
                .cloned()
                .unwrap_or_else(|| {
                    wrenna.rest_local_q[&wrenna.glb.name_to_idx[n_name.as_str()]].to_vec()
                });
            solved
                .entry("wrenna".to_string())
                .or_default()
                .entry(n_name.clone())
                .or_default()
                .insert(*f, v);
        }
        // Hips translations ride along.
        for (rig_id, pose) in [("prima", &pose_a), ("wrenna", &pose_b)] {
            let v = pose[&(hips_a.to_string(), "translation".to_string())].clone();
            solved
                .entry(rig_id.to_string())
                .or_default()
                .entry(hips_a.to_string())
                .or_default()
                .insert(*f, v);
        }
    }

    // Python dicts preserve insertion order: prima-right-arm,
    // prima-left-arm, wrenna-right-arm (first-insertion order).
    for (label, rows) in &residuals {
        let max_r = rows
            .iter()
            .map(|(_, r)| *r)
            .fold(f64::NEG_INFINITY, f64::max);
        loss["chains"][label] = json!({
            "solver": "CCD, 80 iterations max, tolerance 0.0015 m, deterministic order",
            "max_residual_m": max_r,
            "residual_at_hold_m": rows[rows.len() - 1].1,
        });
        println!("{label} max residual {}", repr_f64(max_r));
    }

    fn build_clip(
        rig: &Rig,
        rig_id: &str,
        name: &str,
        solved: &HashMap<String, HashMap<String, HashMap<i64, Vec<f64>>>>,
        key_frames: &[i64],
        hips_a: &str,
    ) -> Value {
        let mut joint_names: Vec<&String> = solved[rig_id].keys().collect();
        joint_names.sort();
        let mut channels = Vec::new();
        for joint in joint_names {
            let per_frame = &solved[rig_id][joint];
            let prop = if joint == hips_a {
                "translation"
            } else {
                "rotation"
            };
            let mut keys = Vec::new();
            let mut prev: Option<Quat> = None;
            for (ki, f) in key_frames.iter().enumerate() {
                let mut v = per_frame[f].clone();
                if prop == "rotation" {
                    let q: Quat = [v[0], v[1], v[2], v[3]];
                    let mut q = q_norm(q);
                    if let Some(p) = prev {
                        if q[0] * p[0] + q[1] * p[1] + q[2] * p[2] + q[3] * p[3] < 0.0 {
                            q = [-q[0], -q[1], -q[2], -q[3]];
                        }
                    }
                    prev = Some(q);
                    v = q.to_vec();
                }
                keys.push(json!({
                    "frame": f,
                    "interp": if ki != key_frames.len() - 1 { "linear" } else { "step" },
                    "key_type": "keyframe",
                    "value": v,
                }));
            }
            channels.push(json!({
                "target": {"kind": "joint", "name": joint, "property": prop},
                "keys": keys,
            }));
        }
        json!({
            "format": "torogao-motion-clip/2",
            "name": name,
            "rig": rig_identity(&rig.glb),
            "rate": {"num": RATE.0, "den": RATE.1},
            "range": {"start": RANGE.0, "end": RANGE.1},
            "loop": Value::Null,
            "channels": channels,
            "op_log": [{"seq": 0, "actor": "agent", "session": "lane-ga-author-20261202",
                        "op": "author embrace proof clip: hips approach + CCD-solved arm chains baked as keys"}],
        })
    }

    let clip_a = build_clip(
        &prima,
        "prima",
        "prima-embrace-a",
        &solved,
        &key_frames,
        hips_a,
    );
    let clip_b = build_clip(
        &wrenna,
        "wrenna",
        "wrenna-embrace-b",
        &solved,
        &key_frames,
        hips_a,
    );

    let mut scene = Map::new();
    scene.insert("format".into(), json!("torogao-paired-scene/1"));
    scene.insert("name".into(), json!("prima-wrenna-embrace-proof"));
    scene.insert("rate".into(), json!({"num": RATE.0, "den": RATE.1}));
    scene.insert("range".into(), json!({"start": RANGE.0, "end": RANGE.1}));
    scene.insert(
        "instances".into(),
        json!([
            {"id": "prima", "rig": rig_identity(&prima.glb),
             "artefact_sha256": file_sha256(&prima_path),
             "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
             "clip": clip_a},
            {"id": "wrenna", "rig": rig_identity(&wrenna.glb),
             "artefact_sha256": file_sha256(&wrenna_path),
             "placement": {"translation": [fa[0] * dist_facing, 0.0, fa[2] * dist_facing],
                           "rotation": q_yaw},
             "clip": clip_b},
        ]),
    );
    scene.insert(
        "contact_sheet".into(),
        json!([
            {"name": "prima-r-hand-on-wrenna-l-shoulder",
             "a": {"instance": "prima", "joint": "mixamorig:RightHand", "radius_m": 0.03},
             "b": {"instance": "wrenna", "joint": "mixamorig:LeftArm", "radius_m": 0.07},
             "frames": {"start": 45, "end": 72}, "band_m": {"min": 0.0, "max": 0.05},
             "stiffness": "locked", "waiver": Value::Null},
            {"name": "wrenna-r-hand-on-prima-l-upper-arm",
             "a": {"instance": "wrenna", "joint": "mixamorig:RightHand", "radius_m": 0.03},
             "b": {"instance": "prima", "joint": "mixamorig:LeftArm", "radius_m": 0.06},
             "frames": {"start": 45, "end": 72}, "band_m": {"min": 0.0, "max": 0.08},
             "stiffness": "resting", "waiver": Value::Null},
            {"name": "prima-l-hand-on-wrenna-r-shoulder",
             "a": {"instance": "prima", "joint": "mixamorig:LeftHand", "radius_m": 0.03},
             "b": {"instance": "wrenna", "joint": "mixamorig:RightArm", "radius_m": 0.07},
             "frames": {"start": 39, "end": 72}, "band_m": {"min": 0.0, "max": 0.10},
             "stiffness": "sliding", "waiver": Value::Null},
        ]),
    );
    scene.insert(
        "op_log".into(),
        json!([{"seq": 0, "actor": "agent", "session": "lane-ga-author-20261202",
                 "op": "author paired embrace proof scene via author_embrace.py (A3-lite CCD solve)"}]),
    );
    let scene = Value::Object(scene);
    std::fs::write(out_scene, dumps_pretty(&scene, 1)).unwrap();
    std::fs::write(out_loss, dumps_pretty(&loss, 1)).unwrap();
    println!("wrote {out_scene}");
    0
}

fn mat_apply4(m: &Mat4, v: Vec3) -> Vec3 {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2] + m[0][3],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2] + m[1][3],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2] + m[2][3],
    ]
}
