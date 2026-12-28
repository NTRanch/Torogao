//! Emit stage: solved joint curves -> `torogao-motion-clip/2` draft
//! document + loss-report data. Port of the Python `mocap/emit.py`,
//! including the hips-translation depth track (the z-root cure) with
//! its named residual losses, finger flexion channels, and face
//! parameter channels.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::cleanup::median_f64;
use crate::pose_math as pm;
use crate::retarget as rt;
use crate::rig::Rig;
use crate::savgol::savgol_filter;
use crate::{Quat, Result, V3};

/// ARKit-named face channels the emit stage forwards (Python FACE_SUBSET).
pub const FACE_SUBSET: [&str; 15] = [
    "eyeBlinkLeft",
    "eyeBlinkRight",
    "eyeWideLeft",
    "eyeWideRight",
    "eyeSquintLeft",
    "eyeSquintRight",
    "jawOpen",
    "mouthSmileLeft",
    "mouthSmileRight",
    "mouthFunnel",
    "mouthPucker",
    "browInnerUp",
    "browDownLeft",
    "browDownRight",
    "cheekPuff",
];

/// MediaPipe hand landmark chains per finger (wrist = 0), tip last.
fn hand_chain(finger: &str) -> [usize; 4] {
    match finger {
        "Thumb" => [1, 2, 3, 4],
        "Index" => [5, 6, 7, 8],
        "Middle" => [9, 10, 11, 12],
        "Ring" => [13, 14, 15, 16],
        _ => [17, 18, 19, 20], // Pinky
    }
}

fn keys_from(values: &[Value]) -> Value {
    let n = values.len();
    let keys: Vec<Value> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            json!({
                "frame": i,
                "interp": if i == n - 1 { "step" } else { "linear" },
                "key_type": "keyframe",
                "value": v,
            })
        })
        .collect();
    Value::Array(keys)
}

fn rot_keys(quats: &[Quat]) -> Value {
    let values: Vec<Value> = quats
        .iter()
        .map(|q| json!([q[0], q[1], q[2], q[3]]))
        .collect();
    keys_from(&values)
}

fn angle(p_prev: V3, p_cur: V3, p_next: V3) -> f64 {
    let a = pm::sub(p_prev, p_cur);
    let b = pm::sub(p_next, p_cur);
    let (na, nb) = (pm::norm(a), pm::norm(b));
    if na < 1e-9 || nb < 1e-9 {
        return std::f64::consts::PI;
    }
    (pm::dot(a, b) / (na * nb)).clamp(-1.0, 1.0).acos()
}

/// Per-side hand detection counts for the loss report.
#[derive(Debug, Default)]
pub struct HandReport {
    pub frames_detected: usize,
    pub frames_total: usize,
}

/// Finger flexion channels from hand world landmarks. `hands` maps a
/// side ("Left"/"Right") to (frames, 21, 3) landmarks, NaN allowed.
/// Mirrors the Python `finger_channels`; the report counts are
/// returned per side.
pub fn finger_channels(
    hands: &BTreeMap<String, Vec<Vec<V3>>>,
    rig: &Rig,
) -> (Vec<Value>, BTreeMap<String, HandReport>) {
    let mut channels = Vec::new();
    let mut reports = BTreeMap::new();
    for side in ["Left", "Right"] {
        let Some(lm) = hands.get(side) else { continue };
        let hand_j = format!("mixamorig:{side}Hand");
        let hand_pos = rig.rest_pos[&hand_j];
        let idx_dir = pm::sub(
            rig.rest_pos[&format!("mixamorig:{side}HandIndex1")],
            hand_pos,
        );
        let pin_dir = pm::sub(
            rig.rest_pos[&format!("mixamorig:{side}HandPinky1")],
            hand_pos,
        );
        let palm_n = pm::normalize(pm::cross(idx_dir, pin_dir));
        let detected = lm.iter().filter(|f| !f[0][0].is_nan()).count();
        reports.insert(
            side.to_string(),
            HandReport {
                frames_detected: detected,
                frames_total: lm.len(),
            },
        );
        if detected == 0 {
            continue;
        }
        for finger in ["Thumb", "Index", "Middle", "Ring", "Pinky"] {
            let chain = hand_chain(finger);
            let rig_names: Vec<String> = (1..=3)
                .map(|k| format!("mixamorig:{side}Hand{finger}{k}"))
                .collect();
            let mut pts: Vec<V3> = vec![hand_pos];
            for n in &rig_names {
                pts.push(rig.rest_pos[n]);
            }
            let tip = pm::add(pts[3], pm::sub(pts[3], pts[2]));
            pts.push(tip);
            for (ji, jname) in rig_names.iter().enumerate() {
                let theta_rest = angle(pts[ji], pts[ji + 1], pts[ji + 2]);
                let bone_dir = pm::normalize(pm::sub(pts[ji + 2], pts[ji + 1]));
                let a_world = pm::normalize(pm::cross(bone_dir, palm_n));
                let a_j = pm::matrix_from_quat(rig.rest_quat[jname]);
                let a_local = pm::mat_vec(pm::mat_transpose(a_j), a_world);
                let par = rig
                    .parent_of(jname)
                    .unwrap_or_else(|| panic!("finger joint {jname} has no parent"))
                    .to_string();
                let a_p = pm::matrix_from_quat(rig.rest_quat[&par]);
                let l_rest = pm::quat_from_matrix(pm::mat_mul(pm::mat_transpose(a_p), a_j));
                let mp_chain = [0usize, chain[0], chain[1], chain[2], chain[3]];
                let mut thetas: Vec<f64> = Vec::with_capacity(lm.len());
                for f in lm {
                    if f[0][0].is_nan() {
                        thetas.push(*thetas.last().unwrap_or(&theta_rest));
                        continue;
                    }
                    thetas.push(angle(
                        f[mp_chain[ji]],
                        f[mp_chain[ji + 1]],
                        f[mp_chain[ji + 2]],
                    ));
                }
                let mut quats: Vec<Quat> = Vec::with_capacity(thetas.len());
                for th in &thetas {
                    let d = th - theta_rest;
                    let s = (d / 2.0).sin();
                    let qd = [
                        a_local[0] * s,
                        a_local[1] * s,
                        a_local[2] * s,
                        (d / 2.0).cos(),
                    ];
                    quats.push(pm::quat_mul(qd, l_rest));
                }
                pm::sign_continuity(&mut quats);
                channels.push(json!({
                    "target": {"kind": "joint", "name": jname, "property": "rotation"},
                    "keys": rot_keys(&quats),
                }));
            }
        }
    }
    (channels, reports)
}

fn fill_nan(col: &[f64]) -> Option<Vec<f64>> {
    let valid: Vec<usize> = (0..col.len()).filter(|&i| !col[i].is_nan()).collect();
    if valid.is_empty() {
        return None;
    }
    let mut out = vec![0.0; col.len()];
    for (i, cell) in out.iter_mut().enumerate() {
        if i <= valid[0] {
            *cell = col[valid[0]];
        } else if i >= valid[valid.len() - 1] {
            *cell = col[valid[valid.len() - 1]];
        } else {
            let k = valid.partition_point(|&x| x < i);
            let (x0, x1) = (valid[k - 1], valid[k]);
            *cell = col[x0] + (col[x1] - col[x0]) * ((i - x0) as f64) / ((x1 - x0) as f64);
        }
    }
    Some(out)
}

fn torso_foreshortening(world_lm: &[Vec<V3>]) -> Option<Vec<f64>> {
    let n = world_lm.len();
    let mut f = vec![0.0; n];
    let mut any = false;
    for i in 0..n {
        let hip = pm::scale(pm::add(world_lm[i][rt::HIP_L], world_lm[i][rt::HIP_R]), 0.5);
        let sho = pm::scale(pm::add(world_lm[i][rt::SHO_L], world_lm[i][rt::SHO_R]), 0.5);
        let d = pm::sub(sho, hip);
        let nrm = pm::norm(d);
        let ok = nrm > 1e-6;
        any |= ok;
        let dz = if ok { d[2] / nrm.max(1e-9) } else { 0.0 };
        f[i] = (1.0 - dz * dz).clamp(0.04, 1.0).sqrt();
    }
    if !any {
        return None;
    }
    fill_nan(&f)
}

/// Diagnostics for the hips depth track (part of the loss report).
#[derive(Debug, Clone)]
pub struct DepthDiag {
    pub depth_source: String,
    pub dist_ref_m: f64,
    pub depth_clamped_frames: usize,
    pub depth_fallback: bool,
    pub foreshortening_corrected: bool,
    pub torso_ref_m: Option<f64>,
    pub z_range_m: f64,
}

impl DepthDiag {
    pub fn to_json(&self) -> Value {
        let mut m = serde_json::Map::new();
        m.insert("depth_source".into(), json!(self.depth_source));
        m.insert("dist_ref_m".into(), json!(self.dist_ref_m));
        m.insert(
            "depth_clamped_frames".into(),
            json!(self.depth_clamped_frames),
        );
        m.insert("depth_fallback".into(), json!(self.depth_fallback));
        m.insert(
            "foreshortening_corrected".into(),
            json!(self.foreshortening_corrected),
        );
        if let Some(t) = self.torso_ref_m {
            m.insert("torso_ref_m".into(), json!(t));
        }
        m.insert("z_range_m".into(), json!(self.z_range_m));
        Value::Object(m)
    }
}

/// Hips translation with diagnostics. Port of
/// `hips_translation_diag`; see the Python docstring for the method
/// and its named residual losses (carried in the README).
#[allow(clippy::too_many_arguments)]
pub fn hips_translation_diag(
    image_lm: &[Vec<[f64; 2]>],
    width: f64,
    height: f64,
    subject_height_m: f64,
    savgol_poly: usize,
    camera_rotation: [[f64; 3]; 3],
    rest_hips: V3,
    world_lm: Option<&[Vec<V3>]>,
) -> Result<(Vec<V3>, DepthDiag)> {
    let n = image_lm.len();
    let hip: Vec<[f64; 2]> = (0..n)
        .map(|i| {
            [
                (image_lm[i][rt::HIP_L][0] + image_lm[i][rt::HIP_R][0]) / 2.0,
                (image_lm[i][rt::HIP_L][1] + image_lm[i][rt::HIP_R][1]) / 2.0,
            ]
        })
        .collect();
    let sho: Vec<[f64; 2]> = (0..n)
        .map(|i| {
            [
                (image_lm[i][rt::SHO_L][0] + image_lm[i][rt::SHO_R][0]) / 2.0,
                (image_lm[i][rt::SHO_L][1] + image_lm[i][rt::SHO_R][1]) / 2.0,
            ]
        })
        .collect();
    let span: Vec<f64> = (0..n)
        .map(|i| {
            let ank_y = (image_lm[i][rt::ANK_L][1] + image_lm[i][rt::ANK_R][1]) / 2.0;
            (image_lm[i][rt::NOSE][1] - ank_y).abs()
        })
        .collect();
    let valid_spans: Vec<f64> = span
        .iter()
        .copied()
        .filter(|s| !s.is_nan() && *s > 0.1)
        .collect();
    let span_med = if valid_spans.is_empty() {
        0.6
    } else {
        median_f64(&valid_spans)
    };
    let dist_ref = subject_height_m / span_med;
    let mut out = vec![[0.0; 2]; n];
    for c in 0..2 {
        let col: Vec<f64> = hip.iter().map(|h| h[c]).collect();
        if let Some(filled) = fill_nan(&col) {
            for i in 0..n {
                out[i][c] = filled[i];
            }
        }
    }
    let torso: Vec<f64> = (0..n)
        .map(|i| {
            let d = [sho[i][0] - hip[i][0], sho[i][1] - hip[i][1]];
            (d[0] * d[0] + d[1] * d[1]).sqrt()
        })
        .collect();
    let torso_f = fill_nan(&torso);
    let f = world_lm.and_then(torso_foreshortening);
    let mut diag = DepthDiag {
        depth_source: "torso-perspective".to_string(),
        dist_ref_m: dist_ref,
        depth_clamped_frames: 0,
        depth_fallback: false,
        foreshortening_corrected: f.is_some(),
        torso_ref_m: None,
        z_range_m: 0.0,
    };
    let dist: Vec<f64>;
    match &torso_f {
        None => {
            dist = vec![dist_ref; n];
            diag.depth_source = "none-fallback-constant".to_string();
            diag.depth_fallback = true;
        }
        Some(tf) if median_f64(tf) < 1e-6 => {
            dist = vec![dist_ref; n];
            diag.depth_source = "none-fallback-constant".to_string();
            diag.depth_fallback = true;
        }
        Some(tf) => {
            let s_meas: Vec<f64> = match &f {
                None => tf.clone(),
                Some(fv) => tf.iter().zip(fv.iter()).map(|(t, fv)| t / fv).collect(),
            };
            let s_ref = median_f64(&s_meas);
            let mut d: Vec<f64> = s_meas
                .iter()
                .map(|s| dist_ref * s_ref / s.max(1e-6))
                .collect();
            let w = if n % 2 == 1 { 31.min(n) } else { 31.min(n - 1) };
            if w >= 5 {
                d = savgol_filter(&d, w, savgol_poly)?;
            }
            let (lo, hi) = (0.45 * dist_ref, 2.2 * dist_ref);
            diag.depth_clamped_frames = d.iter().filter(|&&x| x < lo || x > hi).count();
            for x in d.iter_mut() {
                *x = x.clamp(lo, hi);
            }
            diag.torso_ref_m = Some(s_ref * dist_ref);
            dist = d;
        }
    }
    let mut disp = vec![[0.0; 3]; n];
    for i in 0..n {
        let dx = (out[i][0] - out[0][0]) * dist[i] * (width / height);
        let dy = -(out[i][1] - out[0][1]) * dist[i];
        let dz = dist[0] - dist[i];
        disp[i] = pm::mat_vec(pm::mat_transpose(camera_rotation), [dx, dy, dz]);
    }
    if n > 0 {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for d in &disp {
            lo = lo.min(d[2]);
            hi = hi.max(d[2]);
        }
        diag.z_range_m = hi - lo;
    }
    let trans: Vec<V3> = disp.iter().map(|d| pm::add(rest_hips, *d)).collect();
    Ok((trans, diag))
}

/// Assemble the draft clip document. Port of `build_clip`.
#[allow(clippy::too_many_arguments)]
pub fn build_clip(
    name: &str,
    solved: &BTreeMap<String, Vec<Quat>>,
    trans: &[V3],
    face: Option<(&[String], &[Vec<f64>])>,
    finger_chans: &[Value],
    rig: &Rig,
    rate_num: i64,
    rate_den: i64,
    op_entries: &Value,
) -> Value {
    let mut channels: Vec<Value> = Vec::new();
    for jname in rt::driven() {
        channels.push(json!({
            "target": {"kind": "joint", "name": jname, "property": "rotation"},
            "keys": rot_keys(&solved[&jname]),
        }));
    }
    let trans_values: Vec<Value> = trans.iter().map(|v| json!([v[0], v[1], v[2]])).collect();
    channels.push(json!({
        "target": {"kind": "joint", "name": "mixamorig:Hips", "property": "translation"},
        "keys": keys_from(&trans_values),
    }));
    channels.extend(finger_chans.iter().cloned());
    if let Some((names, vals)) = face {
        for nm in FACE_SUBSET {
            if let Some(idx) = names.iter().position(|x| x == nm) {
                let col: Vec<Value> = vals.iter().map(|row| json!(row[idx])).collect();
                channels.push(json!({
                    "target": {"kind": "parameter", "name": format!("mocapface.{nm}"), "property": "value"},
                    "keys": keys_from(&col),
                }));
            }
        }
    }
    let n = trans.len();
    json!({
        "format": "torogao-motion-clip/2",
        "name": name,
        "rig": rig.hierarchy_sha256,
        "rate": {"num": rate_num, "den": rate_den},
        "range": {"start": 0, "end": n as i64 - 1},
        "loop": Value::Null,
        "channels": channels,
        "op_log": op_entries,
    })
}
