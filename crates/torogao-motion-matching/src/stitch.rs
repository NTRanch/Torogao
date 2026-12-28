//! stitch_closed.py — the closed-loop stitch: heading servo +
//! trajectory servo + switch blend over the open-loop drive's
//! search. Port of the Python original with its frozen parameters.

use std::collections::BTreeMap;

use crate::Result;
use crate::drive::{DriveOut, Placed, fk_controls_pass, fkcheck, freeze_doc};
use crate::mm::{
    BLEND, CADENCE, Clip, Db, Quat, ROOT, Rig, TRAJ_DIM, V3, features_for, qmul, slerp, yaw_of,
};
use crate::pyjson::{JVal, percentile, py_round};
use crate::rng;

pub const GAIN: f64 = 1.0;
pub const U_MAX: f64 = 0.040;
pub const SLEW: f64 = 0.20;
pub const BLEND_SWITCH: usize = 10;

fn wrap(a: f64) -> f64 {
    a.sin().atan2(a.cos())
}

/// Mirrors stitch_closed.drive_closed with the frozen parameters.
pub fn drive_closed(
    rig: &Rig,
    clips: &[Clip],
    query_name: &str,
    out_frames: Option<usize>,
    control: Option<&str>,
) -> Result<DriveOut> {
    let gain = GAIN;
    let u_max = U_MAX;
    let slew = SLEW;
    let blend_switch = BLEND_SWITCH;
    let chk = fkcheck(rig, clips);
    assert!(fk_controls_pass(&chk), "fk controls failed: {chk:?}");
    let qi = clips
        .iter()
        .position(|c| c.name == query_name)
        .expect("query clip present in corpus");
    let dbclips: Vec<Clip> = clips
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != qi)
        .map(|(_, c)| c.clone())
        .collect();
    let db = Db::new(&dbclips, rig, crate::drive::FK_MODE);
    let qclip = &clips[qi];
    let out_frames = out_frames.unwrap_or(qclip.n);
    let (qf, qroot, _) = features_for(qclip, rig, crate::drive::FK_MODE);
    let db_f: Vec<(String, Vec<Vec<f64>>)> = dbclips
        .iter()
        .map(|c| {
            (
                c.name.clone(),
                features_for(c, rig, crate::drive::FK_MODE).0,
            )
        })
        .collect();
    let mut joints: Vec<String> = Vec::new();
    for c in &dbclips {
        for j in c.rot.keys() {
            if !joints.contains(j) {
                joints.push(j.clone());
            }
        }
    }
    joints.sort();
    let mut out_rot: BTreeMap<String, Vec<Quat>> = joints
        .iter()
        .map(|j| (j.clone(), vec![[0.0, 0.0, 0.0, 1.0]; out_frames]))
        .collect();
    let mut out_trans = vec![[0.0f64; 3]; out_frames];
    let mut picks: Vec<JVal> = Vec::new();
    let mut costs: Vec<f64> = Vec::new();
    let mut prev: Option<(usize, usize)> = None;
    let mut prev_placed: Option<Placed> = None;
    let mut dyaw_state = 0.0f64;
    let mut t = 0usize;
    while t < out_frames {
        let seg = CADENCE.min(out_frames - t);
        let (ci, f) = match prev {
            None => (0, 0),
            Some((pci, pend)) => {
                let mut qfeat = qf[t.min(qclip.n - 1)].clone();
                let db_row = &db_f
                    .iter()
                    .find(|(n, _)| *n == dbclips[pci].name)
                    .expect("db clip features")
                    .1;
                let src_row = &db_row[pend.min(dbclips[pci].n - 1)];
                qfeat[TRAJ_DIM..].copy_from_slice(&src_row[TRAJ_DIM..]);
                if control == Some("shuffle") {
                    let perm = rng::permutation(12345, qfeat.len());
                    qfeat = perm.iter().map(|&i| qfeat[i]).collect();
                }
                let (k, cost) = db.query(&qfeat);
                let (ci, f) = db.entries[k];
                picks.push(JVal::obj(vec![
                    ("t", JVal::Int(t as i64)),
                    ("clip", JVal::Str(dbclips[ci].name.clone())),
                    ("frame", JVal::Int(f as i64)),
                    ("cost", JVal::Float(py_round(cost, 3))),
                ]));
                costs.push(cost);
                (ci, f)
            }
        };
        let src = &dbclips[ci];
        let ext = seg + BLEND.max(blend_switch);
        let (base, dyaw_raw) = if prev.is_none() {
            (src.trans[f], 0.0)
        } else {
            (
                out_trans[t - 1],
                yaw_of(qclip.rot[ROOT][t.min(qclip.n - 1)]) - yaw_of(src.rot[ROOT][f]),
            )
        };
        // Heading servo: slew-limited toward the raw alignment.
        let dyaw = dyaw_state + wrap(dyaw_raw - dyaw_state).clamp(-slew, slew);
        dyaw_state = dyaw;
        let q_yaw: Quat = [0.0, (dyaw / 2.0).sin(), 0.0, (dyaw / 2.0).cos()];
        let (cy, sy) = (dyaw.cos(), dyaw.sin());
        let place = |p: V3| -> V3 {
            let d = [
                p[0] - src.trans[f][0],
                p[1] - src.trans[f][1],
                p[2] - src.trans[f][2],
            ];
            [
                base[0] + cy * d[0] + sy * d[2],
                base[1] + d[1],
                base[2] - sy * d[0] + cy * d[2],
            ]
        };
        let idx: Vec<usize> = (0..ext).map(|s| (f + s).min(src.n - 1)).collect();
        let mut placed_trans: Vec<V3> = idx.iter().map(|&i| place(src.trans[i])).collect();
        // Trajectory servo on the placed root path (xz only).
        let tgt: Vec<[f64; 2]> = (0..ext)
            .map(|k| {
                let q = qroot[(t + k).min(qclip.n - 1)];
                [q[0], q[2]]
            })
            .collect();
        let e_pred = [
            placed_trans[seg][0] - tgt[seg][0],
            placed_trans[seg][2] - tgt[seg][1],
        ];
        let mut u = [gain * e_pred[0] / seg as f64, gain * e_pred[1] / seg as f64];
        let un = (u[0] * u[0] + u[1] * u[1]).sqrt();
        if un > u_max {
            u = [u[0] * (u_max / un), u[1] * (u_max / un)];
        }
        for (k, p) in placed_trans.iter_mut().enumerate() {
            p[0] -= u[0] * k as f64;
            p[2] -= u[1] * k as f64;
        }
        let mut placed_rot: BTreeMap<String, Vec<Quat>> = BTreeMap::new();
        for j in &joints {
            if let Some(track) = src.rot.get(j) {
                placed_rot.insert(j.clone(), idx.iter().map(|&i| track[i]).collect());
            }
        }
        if let Some(root_track) = placed_rot.get_mut(ROOT) {
            for q in root_track.iter_mut() {
                *q = qmul(q_yaw, *q);
            }
        }
        for s in 0..seg {
            for j in &joints {
                if let Some(pr) = placed_rot.get(j) {
                    out_rot.get_mut(j).expect("out joint")[t + s] = pr[s];
                }
            }
            out_trans[t + s] = placed_trans[s];
        }
        if let Some((prot, ptrans)) = &prev_placed {
            let bl = if ci != prev.expect("prev set").0 {
                blend_switch
            } else {
                BLEND
            };
            for s in 0..bl.min(seg) {
                let w = (s + 1) as f64 / (bl + 1) as f64;
                for j in &joints {
                    if let (Some(old), Some(_)) = (prot.get(j), placed_rot.get(j)) {
                        let cur = out_rot[j][t + s];
                        out_rot.get_mut(j).expect("out joint")[t + s] =
                            slerp(old[CADENCE + s], cur, w);
                    }
                }
                for k in 0..3 {
                    out_trans[t + s][k] =
                        (1.0 - w) * ptrans[CADENCE + s][k] + w * out_trans[t + s][k];
                }
            }
        }
        prev_placed = Some((placed_rot, placed_trans));
        prev = Some((ci, f + seg - 1));
        t += seg;
    }
    let mut errs: Vec<f64> = Vec::with_capacity(out_frames);
    let mut err_sq = 0.0;
    for i in 0..out_frames {
        let dx = out_trans[i][0] - qroot[i][0];
        let dz = out_trans[i][2] - qroot[i][2];
        let e = (dx * dx + dz * dz).sqrt();
        errs.push(e);
        err_sq += e * e;
    }
    let rmse = (err_sq / out_frames as f64).sqrt();
    let doc = freeze_doc(&out_rot, &out_trans, &joints, 30);
    let admission = JVal::Obj(
        db.admission
            .iter()
            .map(|(name, (a, b))| (name.clone(), JVal::Str(format!("{a}/{b}"))))
            .collect(),
    );
    let report = JVal::obj(vec![
        ("fk_controls", chk),
        ("query_clip", JVal::Str(query_name.to_string())),
        (
            "db_clips",
            JVal::Arr(dbclips.iter().map(|c| JVal::Str(c.name.clone())).collect()),
        ),
        ("db_frames", JVal::Int(db.entries.len() as i64)),
        ("db_admission", admission),
        ("out_frames", JVal::Int(out_frames as i64)),
        ("picks", JVal::Arr(picks)),
        (
            "mean_pick_cost",
            if costs.is_empty() {
                JVal::Null
            } else {
                JVal::Float(py_round(costs.iter().sum::<f64>() / costs.len() as f64, 3))
            },
        ),
        ("root_path_rmse_m", JVal::Float(py_round(rmse, 4))),
        (
            "root_path_err_p95_m",
            JVal::Float(py_round(percentile(&errs, 95.0), 4)),
        ),
        (
            "control",
            control
                .map(|c| JVal::Str(c.to_string()))
                .unwrap_or(JVal::Null),
        ),
        (
            "stitch",
            JVal::obj(vec![
                ("gain", JVal::Float(gain)),
                ("u_max_m_per_frame", JVal::Float(u_max)),
                ("slew_rad_per_pick", JVal::Float(slew)),
                ("blend_switch_frames", JVal::Int(blend_switch as i64)),
            ]),
        ),
    ]);
    Ok(DriveOut {
        doc,
        report,
        out_rot,
        out_trans,
    })
}
