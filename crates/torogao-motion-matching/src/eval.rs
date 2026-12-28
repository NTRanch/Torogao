//! run_eval.py / run_eval_tranche.py / suppl_eval.py /
//! suppl_eval_tranche.py — the evaluation runners. One shared
//! implementation parameterised by the stitch (open-loop drive vs
//! closed-loop drive), exactly as the Python tranche/suppl files
//! are copies of the baseline files with the drive swapped.

use std::path::{Path, PathBuf};

use crate::corpus;
use crate::drive::{self, Lane};
use crate::mm::{Clip, Rig, kinematic_census, load_json_file, sha256_file};
use crate::pyjson::{JVal, dump_compact, dump_indent1, py_round};
use crate::stitch;
use crate::{MmError, Result};

pub fn loco_corpus(root: &Path) -> Result<Vec<PathBuf>> {
    let dir = root.join("corpus");
    let mut paths: Vec<PathBuf> = Vec::new();
    let entries = std::fs::read_dir(&dir).map_err(|e| MmError::Io {
        path: dir.display().to_string(),
        message: e.to_string(),
    })?;
    for e in entries {
        let p = e
            .map_err(|e| MmError::Io {
                path: dir.display().to_string(),
                message: e.to_string(),
            })?
            .path();
        if p.file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.ends_with(".clip.json"))
            .unwrap_or(false)
        {
            paths.push(p);
        }
    }
    paths.sort();
    if paths.len() > 1024 {
        return Err(MmError::Invalid(
            "corpus clip count out of bounds".to_string(),
        ));
    }
    Ok(paths)
}

pub fn lane_query_path(root: &Path, query: &str) -> PathBuf {
    let file = match query {
        "ayaka3s" => "ayaka3s-out5.clip.json",
        _ => "wrenna-r6.frozen.clip.json",
    };
    root.join("queries").join(file)
}

fn out_clip(out: &drive::DriveOut) -> Clip {
    out.doc_clip()
}

/// One eval drive: run, write clip + report into `out_dir`, and
/// return the finished report (census/sha/hip fields appended, in
/// the Python order). Mirrors run_eval.run_drive and its tranche
/// twin.
#[allow(clippy::too_many_arguments)]
pub fn run_drive(
    lane: &Lane,
    rig: &Rig,
    corpus_paths: &[PathBuf],
    query: &str,
    control: Option<&str>,
    closed: bool,
    out_dir: &Path,
    tag: &str,
) -> Result<JVal> {
    let clips = lane.load_clips(corpus_paths)?;
    let out = if closed {
        stitch::drive_closed(rig, &clips, query, None, control)?
    } else {
        drive::drive(rig, &clips, query, None, control)?
    };
    std::fs::create_dir_all(out_dir).map_err(|e| MmError::Io {
        path: out_dir.display().to_string(),
        message: e.to_string(),
    })?;
    let cp = out_dir.join(format!("drive-{tag}.clip.json"));
    drive::write_doc(&out.doc, &cp)?;
    let census = kinematic_census(&out_clip(&out), rig, drive::FK_MODE);
    let sha = sha256_file(&cp)?;
    let oc = out_clip(&out);
    let hip_mean = py_round(oc.trans.iter().map(|t| t[1]).sum::<f64>() / oc.n as f64, 3);
    let hip_final = py_round(oc.trans[oc.n - 1][1], 3);
    let mut report = out.report;
    if let JVal::Obj(entries) = &mut report {
        entries.push(("output_census".to_string(), census));
        entries.push(("output_sha256".to_string(), JVal::Str(sha)));
        entries.push(("output_hip_mean_m".to_string(), JVal::Float(hip_mean)));
        entries.push(("output_hip_final_m".to_string(), JVal::Float(hip_final)));
    }
    let rp = out_dir.join(format!("drive-{tag}.report.json"));
    std::fs::write(&rp, dump_indent1(&report)).map_err(|e| MmError::Io {
        path: rp.display().to_string(),
        message: e.to_string(),
    })?;
    Ok(report)
}

fn pick_fields(rep: &JVal, keys: &[&str]) -> JVal {
    JVal::Obj(
        keys.iter()
            .map(|k| (k.to_string(), rep.get(k).cloned().unwrap_or(JVal::Null)))
            .collect(),
    )
}

fn criteria(fk: &JVal, a: &JVal, a_shuf: &JVal, rev: &JVal) -> JVal {
    let getf = |r: &JVal, k: &str| r.get(k).and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
    let step = |r: &JVal| {
        r.get("output_census")
            .and_then(|c| c.get("max_joint_step_mm"))
            .and_then(|v| v.as_f64())
            .unwrap_or(f64::NAN)
    };
    let crit = vec![
        (
            "i_fk_controls",
            fk.get("C1_pass") == Some(&JVal::Bool(true))
                && fk.get("C2_planted_flip_detected") == Some(&JVal::Bool(true)),
        ),
        (
            "ii_shuffle_trips_5x",
            getf(a_shuf, "mean_pick_cost") >= 5.0 * getf(a, "mean_pick_cost"),
        ),
        ("iii_driveA_step<=120", step(a) <= 120.0),
        ("iii_reverse_step<=120", step(rev) <= 120.0),
        (
            "iv_driveA_rmse<=0.250",
            getf(a, "root_path_rmse_m") <= 0.250,
        ),
        (
            "iv_reverse_rmse<=0.243",
            getf(rev, "root_path_rmse_m") <= 0.243,
        ),
        (
            "v_reverse_hip_mean_in_bounds",
            (0.55..=1.15).contains(&getf(rev, "output_hip_mean_m")),
        ),
        (
            "v_reverse_hip_final>0.5",
            getf(rev, "output_hip_final_m") > 0.5,
        ),
    ];
    JVal::Obj(
        crit.into_iter()
            .map(|(k, v)| (k.to_string(), JVal::Bool(v)))
            .collect(),
    )
}

fn all_true(crit: &JVal) -> bool {
    match crit {
        JVal::Obj(entries) => entries.iter().all(|(_, v)| *v == JVal::Bool(true)),
        _ => false,
    }
}

/// The full stage-3 / tranche evaluation. Writes all artefacts
/// under eval/baseline or eval/tranche and returns the summary.
/// Mirrors run_eval.main / run_eval_tranche.main.
pub fn run_eval(lane: &Lane, closed: bool) -> Result<JVal> {
    let root = &lane.root;
    let rig = lane.load_rig()?;
    let loco = loco_corpus(root)?;
    let out_dir = root
        .join("eval")
        .join(if closed { "tranche" } else { "baseline" });
    let mut corpus0 = loco.clone();
    corpus0.push(lane_query_path(root, "ayaka3s"));
    let fk_clips = lane.load_clips(&corpus0)?;
    let fk = drive::fkcheck(&rig, &fk_clips);
    let run = |query: &str, control: Option<&str>| -> Result<JVal> {
        let mut corpus = loco.clone();
        corpus.push(lane_query_path(root, query));
        let tag = format!(
            "loco-{query}{}",
            control.map(|c| format!("-{c}")).unwrap_or_default()
        );
        run_drive(lane, &rig, &corpus, query, control, closed, &out_dir, &tag)
    };
    let a = run("ayaka3s", None)?;
    let a_shuf = run("ayaka3s", Some("shuffle"))?;
    let rev = run("wrenna-dance", None)?;
    let crit = criteria(&fk, &a, &a_shuf, &rev);
    let verdict = all_true(&crit);
    let mut summary_entries: Vec<(String, JVal)> = vec![("fk_controls".to_string(), fk.clone())];
    if closed {
        summary_entries.push((
            "stitch".to_string(),
            JVal::obj(vec![
                ("gain", JVal::Float(stitch::GAIN)),
                ("u_max_m_per_frame", JVal::Float(stitch::U_MAX)),
                ("slew_rad_per_pick", JVal::Float(stitch::SLEW)),
                (
                    "blend_switch_frames",
                    JVal::Int(stitch::BLEND_SWITCH as i64),
                ),
            ]),
        ));
    }
    summary_entries.push((
        "driveA".to_string(),
        pick_fields(
            &a,
            &[
                "mean_pick_cost",
                "root_path_rmse_m",
                "db_frames",
                "db_admission",
            ],
        ),
    ));
    summary_entries.push((
        "driveA_output_census".to_string(),
        a.get("output_census").cloned().unwrap_or(JVal::Null),
    ));
    summary_entries.push((
        "driveA_shuffle_mean_pick_cost".to_string(),
        a_shuf.get("mean_pick_cost").cloned().unwrap_or(JVal::Null),
    ));
    summary_entries.push((
        "reverse".to_string(),
        pick_fields(
            &rev,
            &[
                "mean_pick_cost",
                "root_path_rmse_m",
                "db_frames",
                "output_hip_mean_m",
                "output_hip_final_m",
            ],
        ),
    ));
    summary_entries.push((
        "reverse_output_census".to_string(),
        rev.get("output_census").cloned().unwrap_or(JVal::Null),
    ));
    summary_entries.push(("criteria".to_string(), crit));
    summary_entries.push(("verdict_flips".to_string(), JVal::Bool(verdict)));
    if closed {
        let base_path = root
            .join("eval")
            .join("baseline")
            .join("stage3-summary.json");
        let base = load_json_file(&base_path)?;
        let base = crate::pyjson::from_serde(&base);
        // The baseline criteria are re-emitted in the baseline
        // summary's own insertion order (a parsed serde map would
        // sort the keys; the Python original carries the dict).
        let base_crit = base.get("criteria").cloned().unwrap_or(JVal::Null);
        let crit_ordered = JVal::Obj(
            [
                "i_fk_controls",
                "ii_shuffle_trips_5x",
                "iii_driveA_step<=120",
                "iii_reverse_step<=120",
                "iv_driveA_rmse<=0.250",
                "iv_reverse_rmse<=0.243",
                "v_reverse_hip_mean_in_bounds",
                "v_reverse_hip_final>0.5",
            ]
            .iter()
            .map(|k| {
                (
                    k.to_string(),
                    base_crit.get(k).cloned().unwrap_or(JVal::Null),
                )
            })
            .collect(),
        );
        let side = JVal::obj(vec![
            ("criteria", crit_ordered),
            (
                "verdict_flips",
                base.get("verdict_flips").cloned().unwrap_or(JVal::Null),
            ),
            (
                "driveA_root_path_rmse_m",
                base.get("driveA")
                    .and_then(|d| d.get("root_path_rmse_m"))
                    .cloned()
                    .unwrap_or(JVal::Null),
            ),
            (
                "driveA_max_joint_step_mm",
                base.get("driveA_output_census")
                    .and_then(|d| d.get("max_joint_step_mm"))
                    .cloned()
                    .unwrap_or(JVal::Null),
            ),
            (
                "reverse_root_path_rmse_m",
                base.get("reverse")
                    .and_then(|d| d.get("root_path_rmse_m"))
                    .cloned()
                    .unwrap_or(JVal::Null),
            ),
            (
                "reverse_max_joint_step_mm",
                base.get("reverse_output_census")
                    .and_then(|d| d.get("max_joint_step_mm"))
                    .cloned()
                    .unwrap_or(JVal::Null),
            ),
        ]);
        summary_entries.push(("stage3_baseline".to_string(), side));
    }
    let summary = JVal::Obj(summary_entries);
    let name = if closed {
        "tranche-summary.json"
    } else {
        "stage3-summary.json"
    };
    let sp = out_dir.join(name);
    std::fs::write(&sp, dump_indent1(&summary)).map_err(|e| MmError::Io {
        path: sp.display().to_string(),
        message: e.to_string(),
    })?;
    Ok(summary)
}

/// The supplementary evaluation (baseline or tranche flavour).
/// Mirrors suppl_eval.py / suppl_eval_tranche.py, which run at
/// import time: build the held-out query, run two drives, write
/// supplementary.json, and return the printed summary object.
pub fn run_suppl(lane: &Lane, closed: bool) -> Result<JVal> {
    let root = &lane.root;
    let rig = lane.load_rig()?;
    let (rig_json, mocap_rig) = corpus::load_mocap_rig(root)?;
    let hip_y = corpus::hip_y_rest(&rig_json)?;
    let speed = |i: usize| -> f64 {
        if i < 150 {
            corpus::ramp(0.0, 1.15, 5.0, 40.0).at(i)
        } else {
            corpus::ramp(1.15, 0.0, 150.0, 200.0).at(i)
        }
    };
    let heading = corpus::turn(std::f64::consts::PI / 2.0, 60.0, 140.0);
    let (lm, trans) = corpus::gait_landmarks(210, &speed, &|i| heading.at(i), &corpus::WALK, hip_y);
    let qdoc = corpus::solve_and_emit(
        "query-loco-path",
        &lm,
        &trans,
        &mocap_rig,
        corpus::query_ops(),
    )?;
    let eval_dir = root.join("eval");
    std::fs::create_dir_all(&eval_dir).map_err(|e| MmError::Io {
        path: eval_dir.display().to_string(),
        message: e.to_string(),
    })?;
    let qpath = eval_dir.join("query-loco-path.clip.json");
    std::fs::write(&qpath, dump_compact(&qdoc, true)).map_err(|e| MmError::Io {
        path: qpath.display().to_string(),
        message: e.to_string(),
    })?;
    let loco = loco_corpus(root)?;
    let out_dir = eval_dir.join(if closed { "tranche" } else { "baseline" });
    let mut out_entries: Vec<(String, JVal)> = Vec::new();
    for (tag, corpus_paths, qname) in [
        {
            let mut c = loco.clone();
            c.push(qpath.clone());
            ("heldout-query", c, "query-loco-path")
        },
        ("loo-turn-left90", loco.clone(), "loco_turn_left90"),
    ] {
        let file_tag = format!("supp-{tag}");
        let rep = run_drive(
            lane,
            &rig,
            &corpus_paths,
            qname,
            None,
            closed,
            &out_dir,
            &file_tag,
        )?;
        let entry = JVal::obj(vec![
            (
                "mean_pick_cost",
                rep.get("mean_pick_cost").cloned().unwrap_or(JVal::Null),
            ),
            (
                "root_path_rmse_m",
                rep.get("root_path_rmse_m").cloned().unwrap_or(JVal::Null),
            ),
            (
                "output_max_step_mm",
                rep.get("output_census")
                    .and_then(|c| c.get("max_joint_step_mm"))
                    .cloned()
                    .unwrap_or(JVal::Null),
            ),
            (
                "output_hip_mean_m",
                rep.get("output_hip_mean_m").cloned().unwrap_or(JVal::Null),
            ),
            (
                "output_hip_final_m",
                rep.get("output_hip_final_m").cloned().unwrap_or(JVal::Null),
            ),
            (
                "db_frames",
                rep.get("db_frames").cloned().unwrap_or(JVal::Null),
            ),
        ]);
        out_entries.push((tag.to_string(), entry));
    }
    let out = JVal::Obj(out_entries);
    std::fs::create_dir_all(&out_dir).map_err(|e| MmError::Io {
        path: out_dir.display().to_string(),
        message: e.to_string(),
    })?;
    let sp = out_dir.join("supplementary.json");
    std::fs::write(&sp, dump_indent1(&out)).map_err(|e| MmError::Io {
        path: sp.display().to_string(),
        message: e.to_string(),
    })?;
    Ok(out)
}
