//! build_corpus.py — the authored locomotion corpus: synthetic
//! BlazePose-shaped gait landmarks run through the estate mocap
//! retarget solver + clip emit. The Python original imported
//! tools/mocap's Python emit/retarget; those were converted to
//! crates/torogao-mocap by KC8 (the Python package no longer
//! exists on main), so this port calls the Rust successors —
//! the same construction path the Python tool used.

use std::path::{Path, PathBuf};

use torogao_mocap::emit::build_clip;
use torogao_mocap::retarget as rt;
use torogao_mocap::rig::Rig as MocapRig;

use crate::mm::{V3, load_json_file};
use crate::pyjson::{dump_compact, from_serde};
use crate::{MmError, Result};

pub const RATE: f64 = 30.0;

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn smoothstep(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Trapezoidal-velocity swing progress (build_corpus.trap_frac).
pub fn trap_frac(w: f64) -> f64 {
    if w <= 0.0 {
        return 0.0;
    }
    if w >= 1.0 {
        return 1.0;
    }
    let a = 0.25;
    if w < a {
        return (w * w) / (2.0 * a * (1.0 - a));
    }
    if w > 1.0 - a {
        return 1.0 - ((1.0 - w) * (1.0 - w)) / (2.0 * a * (1.0 - a));
    }
    (w - a / 2.0) / (1.0 - a)
}

#[derive(Clone, Copy)]
pub struct Gait {
    pub step_len: fn(f64) -> f64,
    pub stance: f64,
    pub lift: f64,
    pub bob: f64,
    pub arm_swing: f64,
    pub crouch: f64,
}

pub const WALK: Gait = Gait {
    step_len: |v| 0.34 + 0.26 * v,
    stance: 0.62,
    lift: 0.085,
    bob: 0.020,
    arm_swing: 0.15,
    crouch: 0.035,
};
pub const JOG: Gait = Gait {
    step_len: |v| 0.52 + 0.20 * v,
    stance: 0.38,
    lift: 0.150,
    bob: 0.034,
    arm_swing: 0.20,
    crouch: 0.055,
};
pub const IDLE: Gait = Gait {
    step_len: |_| 0.5,
    stance: 0.62,
    lift: 0.0,
    bob: 0.0,
    arm_swing: 0.0,
    crouch: 0.030,
};

/// Speed/heading profiles over frames (the Python callables).
#[derive(Clone, Copy)]
pub enum Profile {
    Const(f64),
    Ramp { v0: f64, v1: f64, f0: f64, f1: f64 },
    Turn { total: f64, f0: f64, f1: f64 },
}

impl Profile {
    pub fn at(&self, i: usize) -> f64 {
        match *self {
            Profile::Const(v) => v,
            Profile::Ramp { v0, v1, f0, f1 } => {
                v0 + (v1 - v0) * smoothstep((i as f64 - f0) / (f1 - f0).max(1.0))
            }
            Profile::Turn { total, f0, f1 } => {
                total * smoothstep((i as f64 - f0) / (f1 - f0).max(1.0))
            }
        }
    }
}

pub fn ramp(v0: f64, v1: f64, f0: f64, f1: f64) -> Profile {
    Profile::Ramp { v0, v1, f0, f1 }
}
pub fn const_(v: f64) -> Profile {
    Profile::Const(v)
}
pub fn turn(total: f64, f0: f64, f1: f64) -> Profile {
    Profile::Turn { total, f0, f1 }
}

/// Synthesise one clip's landmarks + root translation.
/// Mirrors build_corpus.gait_landmarks operation for operation.
pub fn gait_landmarks(
    n: usize,
    speed: &dyn Fn(usize) -> f64,
    heading: &dyn Fn(usize) -> f64,
    gait: &Gait,
    hip_y_rest: f64,
) -> (Vec<Vec<V3>>, Vec<V3>) {
    let dt = 1.0 / RATE;
    let mut phase = 0.0f64;
    let mut pos: V3 = [0.0; 3];
    let mut lm: Vec<Vec<V3>> = vec![vec![[0.0; 3]; 33]; n];
    let mut trans: Vec<V3> = vec![[0.0; 3]; n];
    for i in 0..n {
        let (v, th) = (speed(i), heading(i));
        let step_len = (gait.step_len)(v);
        let freq = if step_len > 1e-6 && v > 1e-6 {
            v / (2.0 * step_len)
        } else {
            0.0
        };
        phase += 2.0 * std::f64::consts::PI * freq * dt;
        let f_dir: V3 = [th.sin(), 0.0, th.cos()];
        let l_dir: V3 = [th.cos(), 0.0, -th.sin()];
        let amp = if v > 0.0 { smoothstep(v / 0.9) } else { 0.0 };
        let bob = if v > 0.0 {
            gait.bob * amp * phase.sin().abs()
        } else {
            0.0
        };
        let hip_y = hip_y_rest - gait.crouch - bob
            + if v == 0.0 {
                0.004 * (2.0 * std::f64::consts::PI * i as f64 / (4.0 * RATE)).sin()
            } else {
                0.0
            };
        let root = add(pos, [0.0, hip_y, 0.0]);
        let sway = 0.010 * phase.sin() * amp;
        let pelvis_yaw = th + 0.07 * phase.sin() * amp;
        let sho_yaw = th - 0.10 * phase.sin() * amp;
        let lp: V3 = [pelvis_yaw.cos(), 0.0, -pelvis_yaw.sin()];
        let fs: V3 = [sho_yaw.sin(), 0.0, sho_yaw.cos()];
        let ls: V3 = [sho_yaw.cos(), 0.0, -sho_yaw.sin()];
        let p = &mut lm[i];
        let hip_c = add(root, scale(l_dir, sway));
        p[rt::HIP_L] = add(add(hip_c, scale(lp, 0.0865)), [0.0, -0.0442, 0.0]);
        p[rt::HIP_R] = add(sub(hip_c, scale(lp, 0.0865)), [0.0, -0.0442, 0.0]);
        let sho_c = add(add(root, [0.0, 0.475, 0.0]), scale(scale(l_dir, sway), 0.4));
        p[rt::SHO_L] = add(sho_c, scale(ls, 0.19));
        p[rt::SHO_R] = sub(sho_c, scale(ls, 0.19));
        // Legs: two-bone geometry off the authored ankle placement.
        let (l1, l2, r_ext) = (0.4016f64, 0.4336f64, 0.830f64);
        for (hip_i, kne_i, ank_i, hee_i, toe_i, sgn, phase_off) in [
            (
                rt::HIP_L,
                rt::KNE_L,
                rt::ANK_L,
                rt::HEE_L,
                rt::TOE_L,
                1.0,
                0.0,
            ),
            (
                rt::HIP_R,
                rt::KNE_R,
                rt::ANK_R,
                rt::HEE_R,
                rt::TOE_R,
                -1.0,
                std::f64::consts::PI,
            ),
        ] {
            let phi = phase + phase_off;
            let u = (phi / (2.0 * std::f64::consts::PI)).rem_euclid(1.0);
            let st = gait.stance;
            let hipj = p[hip_i];
            let fxr = sgn * (0.10 - 0.0865);
            let (fz, lift_now) = if u < st {
                let w = u / st;
                (step_len * (0.5 - w) * amp, 0.0)
            } else {
                let w = (u - st) / (1.0 - st);
                (
                    step_len * (-0.5 + trap_frac(w)) * amp,
                    gait.lift * amp * (std::f64::consts::PI * w.clamp(0.0, 1.0)).sin(),
                )
            };
            let dy = (r_ext * r_ext - fz * fz - fxr * fxr).max(0.0016).sqrt();
            let ankle = add(
                add(add(hipj, scale(f_dir, fz)), scale(lp, fxr)),
                [0.0, -dy + lift_now, 0.0],
            );
            p[ank_i] = ankle;
            let dvec = sub(ankle, hipj);
            let d = (dvec[0] * dvec[0] + dvec[1] * dvec[1] + dvec[2] * dvec[2]).sqrt();
            let dirv = scale(dvec, 1.0 / d.max(1e-9));
            let a = (l1 * l1 - l2 * l2 + d * d) / (2.0 * d.max(1e-9));
            let h = (l1 * l1 - a * a).max(0.0009).sqrt();
            let dot = f_dir[0] * dirv[0] + f_dir[1] * dirv[1] + f_dir[2] * dirv[2];
            let perp_raw = sub(f_dir, scale(dirv, dot));
            let pn =
                (perp_raw[0] * perp_raw[0] + perp_raw[1] * perp_raw[1] + perp_raw[2] * perp_raw[2])
                    .sqrt();
            let perp = if pn > 1e-6 {
                scale(perp_raw, 1.0 / pn)
            } else {
                [0.0, 0.0, 1.0]
            };
            p[kne_i] = add(add(hipj, scale(dirv, a)), scale(perp, h));
            p[toe_i] = add(
                add(ankle, scale(f_dir, 0.135)),
                [0.0, -(ankle[1] - 0.035).max(0.0) * 0.72, 0.0],
            );
            p[hee_i] = add(sub(ankle, scale(f_dir, 0.055)), [0.0, -0.008, 0.0]);
        }
        // Arms, swinging opposite the same-side leg.
        for (sho_i, elb_i, wri_i, pin_i, idx_i, sgn, phase_off, thumb_i) in [
            (
                rt::SHO_L,
                rt::ELB_L,
                rt::WRI_L,
                rt::PIN_L,
                rt::IDX_L,
                1.0,
                std::f64::consts::PI,
                21usize,
            ),
            (
                rt::SHO_R,
                rt::ELB_R,
                rt::WRI_R,
                rt::PIN_R,
                rt::IDX_R,
                -1.0,
                0.0,
                22usize,
            ),
        ] {
            let phi = phase + phase_off;
            let swing = gait.arm_swing * amp * phi.sin();
            let sho = p[sho_i];
            let elb = add(
                add(add(sho, [0.0, -0.285, 0.0]), scale(fs, -swing)),
                scale(ls, sgn * 0.03),
            );
            let wri = add(
                add(elb, [0.0, -0.265, 0.0]),
                scale(fs, -swing * 0.55 - 0.10),
            );
            p[elb_i] = elb;
            p[wri_i] = wri;
            p[idx_i] = add(add(wri, [0.0, -0.15, 0.0]), scale(ls, sgn * 0.028));
            p[pin_i] = sub(add(wri, [0.0, -0.15, 0.0]), scale(ls, sgn * 0.028));
            p[thumb_i] = add(add(wri, [0.0, -0.06, 0.0]), scale(fs, 0.05));
        }
        // Head (offsets mirror retarget.synth_rest_landmarks).
        let head = add(sho_c, [0.0, 0.245, 0.0]);
        let up: V3 = [0.0, 1.0, 0.0];
        p[rt::NOSE] = add(add(head, scale(fs, 0.105)), scale(up, 0.01));
        p[rt::L_EYE] = add(
            add(add(head, scale(ls, 0.036)), scale(fs, 0.045)),
            scale(up, 0.066),
        );
        p[rt::R_EYE] = add(
            add(sub(head, scale(ls, 0.036)), scale(fs, 0.045)),
            scale(up, 0.066),
        );
        p[rt::L_EAR] = add(
            sub(add(head, scale(ls, 0.085)), scale(fs, 0.005)),
            scale(up, 0.055),
        );
        p[rt::R_EAR] = add(
            sub(sub(head, scale(ls, 0.085)), scale(fs, 0.005)),
            scale(up, 0.055),
        );
        p[rt::MOUTH_L] = add(
            sub(add(head, scale(fs, 0.09)), scale(up, 0.05)),
            scale(ls, 0.028),
        );
        p[rt::MOUTH_R] = sub(
            sub(add(head, scale(fs, 0.09)), scale(up, 0.05)),
            scale(ls, 0.028),
        );
        p[1] = p[rt::L_EYE];
        p[3] = p[rt::L_EYE];
        p[4] = p[rt::R_EYE];
        p[6] = p[rt::R_EYE];
        trans[i] = root;
        pos = add(pos, scale(scale(f_dir, v), dt));
    }
    (lm, trans)
}

pub struct ClipSpec {
    pub name: &'static str,
    pub frames: usize,
    pub speed: Profile,
    pub heading: Profile,
    pub gait: &'static Gait,
}

pub fn clip_specs() -> Vec<ClipSpec> {
    use std::f64::consts::PI;
    vec![
        ClipSpec {
            name: "loco_idle",
            frames: 90,
            speed: const_(0.0),
            heading: const_(0.0),
            gait: &IDLE,
        },
        ClipSpec {
            name: "loco_walk_start",
            frames: 75,
            speed: ramp(0.0, 1.25, 8.0, 62.0),
            heading: const_(0.0),
            gait: &WALK,
        },
        ClipSpec {
            name: "loco_walk_slow",
            frames: 150,
            speed: const_(0.75),
            heading: const_(0.0),
            gait: &WALK,
        },
        ClipSpec {
            name: "loco_walk_mid",
            frames: 180,
            speed: const_(1.15),
            heading: const_(0.0),
            gait: &WALK,
        },
        ClipSpec {
            name: "loco_walk_fast",
            frames: 150,
            speed: const_(1.28),
            heading: const_(0.0),
            gait: &WALK,
        },
        ClipSpec {
            name: "loco_walk_stop",
            frames: 75,
            speed: ramp(1.25, 0.0, 8.0, 62.0),
            heading: const_(0.0),
            gait: &WALK,
        },
        ClipSpec {
            name: "loco_jog",
            frames: 150,
            speed: const_(1.65),
            heading: const_(0.0),
            gait: &JOG,
        },
        ClipSpec {
            name: "loco_jog_start",
            frames: 75,
            speed: ramp(0.0, 1.65, 8.0, 62.0),
            heading: const_(0.0),
            gait: &JOG,
        },
        ClipSpec {
            name: "loco_jog_stop",
            frames: 75,
            speed: ramp(1.65, 0.0, 8.0, 62.0),
            heading: const_(0.0),
            gait: &JOG,
        },
        ClipSpec {
            name: "loco_turn_left90",
            frames: 120,
            speed: const_(1.05),
            heading: turn(PI / 2.0, 12.0, 108.0),
            gait: &WALK,
        },
        ClipSpec {
            name: "loco_turn_right90",
            frames: 120,
            speed: const_(1.05),
            heading: turn(-PI / 2.0, 12.0, 108.0),
            gait: &WALK,
        },
        ClipSpec {
            name: "loco_turn_180",
            frames: 120,
            speed: const_(0.95),
            heading: turn(PI, 12.0, 108.0),
            gait: &WALK,
        },
        ClipSpec {
            name: "loco_walk_long",
            frames: 240,
            speed: const_(1.15),
            heading: const_(0.0),
            gait: &WALK,
        },
    ]
}

/// Load the canonical162 rig (raw JSON + mocap rig) from the lane root.
pub fn load_mocap_rig(root: &Path) -> Result<(serde_json::Value, MocapRig)> {
    let doc = load_json_file(&root.join("queries").join("canonical162.json"))?;
    let rig = MocapRig::from_json(&doc).map_err(|e| MmError::Invalid(format!("mocap rig: {e}")))?;
    Ok((doc, rig))
}

pub fn hip_y_rest(rig_json: &serde_json::Value) -> Result<f64> {
    rig_json
        .pointer("/rest/mixamorig:Hips/pos/1")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| MmError::Invalid("rig rest hips pos missing".to_string()))
}

/// Solve landmarks and emit a clip document (JVal form).
pub fn solve_and_emit(
    name: &str,
    lm: &[Vec<V3>],
    trans: &[V3],
    rig: &MocapRig,
    ops: serde_json::Value,
) -> Result<crate::pyjson::JVal> {
    let solver = rt::Retargeter::new(rig.clone());
    let solved = solver.solve(lm);
    let doc = build_clip(name, &solved, trans, None, &[], rig, 30, 1, &ops);
    Ok(from_serde(&doc))
}

pub fn corpus_ops() -> serde_json::Value {
    serde_json::json!([{
        "seq": 0, "actor": "converter",
        "session": "mocap-pipeline/0.1.0+loco-corpus-20261205",
        "op": "authored landmark gait -> estate retarget solver (canonical162); root translation authored, full x/y/z travel",
    }])
}

pub fn query_ops() -> serde_json::Value {
    serde_json::json!([{
        "seq": 0, "actor": "converter",
        "session": "loco-corpus-20261205",
        "op": "held-out locomotion query (authored, not a corpus member)",
    }])
}

/// build_corpus.build_all: write every corpus clip into `outdir`,
/// returning the written paths in CLIPS order.
pub fn build_all(root: &Path, outdir: &Path) -> Result<Vec<PathBuf>> {
    let (rig_json, rig) = load_mocap_rig(root)?;
    let hip_y = hip_y_rest(&rig_json)?;
    std::fs::create_dir_all(outdir).map_err(|e| MmError::Io {
        path: outdir.display().to_string(),
        message: e.to_string(),
    })?;
    let solver = rt::Retargeter::new(rig.clone());
    let mut written = Vec::new();
    for spec in clip_specs() {
        let (lm, trans) = gait_landmarks(
            spec.frames,
            &|i| spec.speed.at(i),
            &|i| spec.heading.at(i),
            spec.gait,
            hip_y,
        );
        let solved = solver.solve(&lm);
        let doc = build_clip(
            spec.name,
            &solved,
            &trans,
            None,
            &[],
            &rig,
            30,
            1,
            &corpus_ops(),
        );
        let path = outdir.join(format!("{}.clip.json", spec.name));
        std::fs::write(&path, dump_compact(&from_serde(&doc), true)).map_err(|e| MmError::Io {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        written.push(path);
    }
    Ok(written)
}
