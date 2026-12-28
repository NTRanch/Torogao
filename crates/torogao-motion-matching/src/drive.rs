//! mm_cli.py — the build/drive/census driver: FK positive
//! controls, the open-loop leave-one-out drive, and the freeze
//! document writer. Port of the Python original.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::mm::{
    BLEND, CADENCE, Clip, Db, Quat, ROOT, Rig, TRAJ_DIM, V3, features_for, qinv, qmul, slerp,
    yaw_of,
};
use crate::pyjson::{JVal, dump_indent1, py_round};
use crate::rng;

pub const FK_MODE: &str = "raw";
pub const RIG_HASH: &str = "a570e608f574d0968be507ec18ea77403b2d16aa366489cff962d5024d33754e";

pub struct Lane {
    pub root: PathBuf,
}

impl Lane {
    pub fn rig_path(&self) -> PathBuf {
        self.root.join("queries").join("canonical162.json")
    }
    pub fn default_corpus(&self) -> Vec<PathBuf> {
        vec![
            self.root.join("queries").join("wrenna-r6.frozen.clip.json"),
            self.root.join("queries").join("ayaka3s-out5.clip.json"),
        ]
    }
    pub fn load_rig(&self) -> Result<Rig> {
        Rig::from_path(&self.rig_path())
    }
    pub fn load_clips(&self, paths: &[PathBuf]) -> Result<Vec<Clip>> {
        paths.iter().map(|p| Clip::from_path(p)).collect()
    }
}

fn rest_local(rig: &Rig, joint: &str) -> Quat {
    match rig.parent_of(joint) {
        Some(None) | None => rig.rest_quat[joint],
        Some(Some(p)) => qmul(qinv(rig.rest_quat[p]), rig.rest_quat[joint]),
    }
}

/// FK positive controls C1/C2. Mirrors mm_cli.fkcheck; the joint
/// set is the union over the given corpus clips.
pub fn fkcheck(rig: &Rig, clips: &[Clip]) -> JVal {
    let mut joint_set: Vec<String> = Vec::new();
    for c in clips {
        for j in c.rot.keys() {
            if !joint_set.contains(j) {
                joint_set.push(j.clone());
            }
        }
    }
    joint_set.sort();
    let synth = |hips_quat: Quat| -> Clip {
        let mut rot: BTreeMap<String, Vec<Quat>> = BTreeMap::new();
        for j in &joint_set {
            let q = if j == ROOT {
                hips_quat
            } else {
                rest_local(rig, j)
            };
            rot.insert(j.clone(), vec![q; 4]);
        }
        Clip {
            name: "synth".to_string(),
            rate: 30.0,
            n: 4,
            rot,
            trans: vec![rig.rest_pos[ROOT]; 4],
            joints: joint_set.clone(),
        }
    };
    let c1 = synth(rest_local(rig, ROOT));
    let frames: Vec<usize> = (0..c1.n).collect();
    let (pos1, _) = rig.fk(&c1, &frames, FK_MODE);
    let mut err = 0.0f64;
    for j in &joint_set {
        if let Some(p) = pos1.iter().find(|(n, _)| n == j) {
            for k in 0..3 {
                err = err.max((p.1[0][k] - rig.rest_pos[j][k]).abs());
            }
        }
    }
    let flipped = qmul([1.0, 0.0, 0.0, 0.0], rest_local(rig, ROOT));
    let c2 = synth(flipped);
    let (pos2, _) = rig.fk(&c2, &frames, FK_MODE);
    let feet_mean_y = crate::mm::FEET
        .iter()
        .map(|f| crate::mm::fk_pos(&pos2, f)[0][1])
        .sum::<f64>()
        / 2.0;
    let hips_y = crate::mm::fk_pos(&pos2, ROOT)[0][1];
    let flip = feet_mean_y > hips_y;
    JVal::obj(vec![
        ("C1_rest_reproduction_max_err_m", JVal::Float(err)),
        ("C1_pass", JVal::Bool(err < 1e-6)),
        ("C2_planted_flip_detected", JVal::Bool(flip)),
    ])
}

pub fn fk_controls_pass(chk: &JVal) -> bool {
    chk.get("C1_pass") == Some(&JVal::Bool(true))
        && chk.get("C2_planted_flip_detected") == Some(&JVal::Bool(true))
}

/// A placed segment: (rotations per joint, translations).
pub type Placed = (BTreeMap<String, Vec<Quat>>, Vec<V3>);

pub struct DriveOut {
    pub doc: JVal,
    pub report: JVal,
    pub out_rot: BTreeMap<String, Vec<Quat>>,
    pub out_trans: Vec<V3>,
}

impl DriveOut {
    /// The output clip as the Python eval re-reads it: from the
    /// frozen document itself (channel values rounded to 6
    /// decimals by freeze_doc), NOT from the unrounded arrays.
    pub fn doc_clip(&self) -> crate::mm::Clip {
        let serde_doc = crate::pyjson::to_serde(&self.doc);
        crate::mm::Clip::from_doc(&serde_doc).expect("own freeze document parses")
    }
}

/// The open-loop drive. Mirrors mm_cli.drive.
pub fn drive(
    rig: &Rig,
    clips: &[Clip],
    query_name: &str,
    out_frames: Option<usize>,
    control: Option<&str>,
) -> Result<DriveOut> {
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
    let db = Db::new(&dbclips, rig, FK_MODE);
    let qclip = &clips[qi];
    let out_frames = out_frames.unwrap_or(qclip.n);
    let (qf, qroot, _) = features_for(qclip, rig, FK_MODE);
    let db_f: Vec<(String, Vec<Vec<f64>>)> = dbclips
        .iter()
        .map(|c| (c.name.clone(), features_for(c, rig, FK_MODE).0))
        .collect();
    let mut joint_set: Vec<String> = Vec::new();
    for c in &dbclips {
        for j in c.rot.keys() {
            if !joint_set.contains(j) {
                joint_set.push(j.clone());
            }
        }
    }
    joint_set.sort();
    let joints = joint_set;
    let mut out_rot: BTreeMap<String, Vec<Quat>> = joints
        .iter()
        .map(|j| (j.clone(), vec![[0.0, 0.0, 0.0, 1.0]; out_frames]))
        .collect();
    let mut out_trans = vec![[0.0f64; 3]; out_frames];
    let mut picks: Vec<JVal> = Vec::new();
    let mut costs: Vec<f64> = Vec::new();
    let mut prev: Option<(usize, usize)> = None;
    let mut prev_placed: Option<Placed> = None;
    let mut t = 0usize;
    while t < out_frames {
        let seg = CADENCE.min(out_frames - t);
        let (ci, f) = match prev {
            None => (0, 0),
            Some((pci, pend)) => {
                let mut qfeat = qf[(t).min(qclip.n - 1)].clone();
                let db_row = &db_f
                    .iter()
                    .find(|(n, _)| *n == dbclips[pci].name)
                    .expect("db clip features")
                    .1;
                let src_row = &db_row[(pend).min(dbclips[pci].n - 1)];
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
        let ext = seg + BLEND;
        let (base, dyaw) = if prev.is_none() {
            (src.trans[f], 0.0)
        } else {
            let base = out_trans[t - 1];
            let dyaw = yaw_of(qclip.rot[ROOT][(t).min(qclip.n - 1)]) - yaw_of(src.rot[ROOT][f]);
            (base, dyaw)
        };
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
        let placed_trans: Vec<V3> = idx.iter().map(|&i| place(src.trans[i])).collect();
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
            for s in 0..BLEND.min(seg) {
                let w = (s + 1) as f64 / (BLEND + 1) as f64;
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
    let mut err_sq = 0.0;
    let mut errs: Vec<f64> = Vec::with_capacity(out_frames);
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
            JVal::Float(py_round(crate::pyjson::percentile(&errs, 95.0), 4)),
        ),
        (
            "control",
            control
                .map(|c| JVal::Str(c.to_string()))
                .unwrap_or(JVal::Null),
        ),
    ]);
    Ok(DriveOut {
        doc,
        report,
        out_rot,
        out_trans,
    })
}

/// The frozen drive document. Mirrors mm_cli.freeze_doc.
pub fn freeze_doc(
    out_rot: &BTreeMap<String, Vec<Quat>>,
    out_trans: &[V3],
    joints: &[String],
    rate: i64,
) -> JVal {
    let n = out_trans.len();
    let mut chans: Vec<JVal> = Vec::with_capacity(joints.len() + 1);
    for j in joints {
        let keys: Vec<JVal> = (0..n)
            .map(|i| {
                JVal::obj(vec![
                    ("frame", JVal::Int(i as i64)),
                    (
                        "interp",
                        JVal::Str(if i < n - 1 { "linear" } else { "step" }.to_string()),
                    ),
                    (
                        "value",
                        JVal::Arr(
                            out_rot[j][i]
                                .iter()
                                .map(|v| JVal::Float(py_round(*v, 6)))
                                .collect(),
                        ),
                    ),
                ])
            })
            .collect();
        chans.push(JVal::obj(vec![
            (
                "target",
                JVal::obj(vec![
                    ("kind", JVal::Str("joint".to_string())),
                    ("name", JVal::Str(j.clone())),
                    ("property", JVal::Str("rotation".to_string())),
                ]),
            ),
            ("keys", JVal::Arr(keys)),
        ]));
    }
    let keys: Vec<JVal> = (0..n)
        .map(|i| {
            JVal::obj(vec![
                ("frame", JVal::Int(i as i64)),
                (
                    "interp",
                    JVal::Str(if i < n - 1 { "linear" } else { "step" }.to_string()),
                ),
                (
                    "value",
                    JVal::Arr(
                        out_trans[i]
                            .iter()
                            .map(|v| JVal::Float(py_round(*v, 6)))
                            .collect(),
                    ),
                ),
            ])
        })
        .collect();
    chans.push(JVal::obj(vec![
        (
            "target",
            JVal::obj(vec![
                ("kind", JVal::Str("joint".to_string())),
                ("name", JVal::Str(ROOT.to_string())),
                ("property", JVal::Str("translation".to_string())),
            ]),
        ),
        ("keys", JVal::Arr(keys)),
    ]));
    JVal::obj(vec![
        ("format", JVal::Str("torogao-motion-clip/2".to_string())),
        ("name", JVal::Str("wrenna-mm-drive-001".to_string())),
        (
            "rate",
            JVal::obj(vec![("num", JVal::Int(rate)), ("den", JVal::Int(1))]),
        ),
        (
            "range",
            JVal::obj(vec![
                ("start", JVal::Int(0)),
                ("end", JVal::Int(n as i64 - 1)),
            ]),
        ),
        ("loop", JVal::Null),
        ("rig", JVal::Str(RIG_HASH.to_string())),
        ("channels", JVal::Arr(chans)),
        (
            "op_log",
            JVal::Arr(vec![JVal::obj(vec![
                ("actor", JVal::Str("agent".to_string())),
                ("seq", JVal::Int(0)),
                (
                    "op",
                    JVal::Str(
                        "motion-matching drive: pose-search over locomotion corpus, trajectory query, slerp stitch"
                            .to_string(),
                    ),
                ),
                (
                    "session",
                    JVal::Str(
                        "industry-methods lane 6, 2026-12-04; G-7 tree landing 2026-12-11"
                            .to_string(),
                    ),
                ),
            ])]),
        ),
    ])
}

/// `json.dump(doc, indent=1)` + trailing newline, as mm_cli.write_doc.
pub fn write_doc(doc: &JVal, path: &Path) -> Result<()> {
    let mut text = dump_indent1(doc);
    text.push('\n');
    std::fs::write(path, text).map_err(|e| crate::MmError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })
}
