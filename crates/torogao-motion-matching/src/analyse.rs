//! analyse_picks.py — pick/switch-log measurement over a drive
//! output. Port of the Python original.

use std::path::Path;

use crate::Result;
use crate::mm::{BLEND, CADENCE, Clip, Rig, fk_pos};
use crate::pyjson::{JVal, percentile, py_round};

fn step_matrix(clip: &Clip, rig: &Rig) -> (Vec<String>, Vec<Vec<f64>>) {
    let frames: Vec<usize> = (0..clip.n).collect();
    let (pos, _) = rig.fk(clip, &frames, "raw");
    let names: Vec<String> = pos
        .iter()
        .map(|(n, _)| n.clone())
        .filter(|n| clip.rot.contains_key(n))
        .collect();
    // S[j][i] for i in 0..n-1
    let s: Vec<Vec<f64>> = names
        .iter()
        .map(|name| {
            let p = fk_pos(&pos, name);
            (0..clip.n.saturating_sub(1))
                .map(|i| {
                    let d = [
                        p[i + 1][0] - p[i][0],
                        p[i + 1][1] - p[i][1],
                        p[i + 1][2] - p[i][2],
                    ];
                    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() * 1000.0
                })
                .collect()
        })
        .collect();
    (names, s)
}

fn stats(mx: &[f64], idx: &std::collections::BTreeSet<usize>) -> JVal {
    if idx.is_empty() {
        return JVal::Null;
    }
    let v: Vec<f64> = idx.iter().map(|&i| mx[i]).collect();
    let max = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    JVal::obj(vec![
        ("max_mm", JVal::Float(py_round(max, 1))),
        ("p99_mm", JVal::Float(py_round(percentile(&v, 99.0), 1))),
        (
            "n_over_120",
            JVal::Int(v.iter().filter(|x| **x > 120.0).count() as i64),
        ),
        ("n", JVal::Int(v.len() as i64)),
    ])
}

/// analyse_picks main: drive clip + report + query clip -> the
/// measurement JSON object.
pub fn analyse(
    drive_path: &Path,
    report_path: &Path,
    query_path: &Path,
    rig: &Rig,
) -> Result<JVal> {
    let doc = Clip::from_path(drive_path)?;
    let rep = crate::pyjson::from_serde(&crate::mm::load_json_file(report_path)?);
    let q = Clip::from_path(query_path)?;
    let out_xz: Vec<[f64; 2]> = doc.trans.iter().map(|t| [t[0], t[2]]).collect();
    let q_xz: Vec<[f64; 2]> = q.trans.iter().map(|t| [t[0], t[2]]).collect();
    let picks = match rep.get("picks") {
        Some(JVal::Arr(p)) => p.clone(),
        _ => Vec::new(),
    };
    let mut starts: Vec<usize> = vec![0];
    for p in &picks {
        starts.push(p.get("t").and_then(|v| v.as_f64()).unwrap_or(0.0) as usize);
    }
    let dist = |a: [f64; 2], b: [f64; 2]| -> f64 {
        let dx = a[0] - b[0];
        let dz = a[1] - b[1];
        (dx * dx + dz * dz).sqrt()
    };
    let mut rows: Vec<JVal> = Vec::new();
    for (si, &t0) in starts.iter().enumerate() {
        let t1 = (t0 + CADENCE).min(doc.n);
        let refr = if t0 > 0 { t0 - 1 } else { 0 };
        let (clip_name, frame) = if si == 0 {
            ("(initial)".to_string(), JVal::Int(0))
        } else {
            let p = &picks[si - 1];
            (
                match p.get("clip") {
                    Some(JVal::Str(s)) => s.clone(),
                    _ => String::new(),
                },
                p.get("frame").cloned().unwrap_or(JVal::Null),
            )
        };
        rows.push(JVal::obj(vec![
            ("t", JVal::Int(t0 as i64)),
            ("clip", JVal::Str(clip_name)),
            ("frame", frame),
            (
                "out_travel_m",
                JVal::Float(py_round(dist(out_xz[t1 - 1], out_xz[refr]), 3)),
            ),
            (
                "query_travel_m",
                JVal::Float(py_round(dist(q_xz[t1 - 1], q_xz[refr]), 3)),
            ),
            (
                "end_dev_m",
                JVal::Float(py_round(dist(out_xz[t1 - 1], q_xz[t1 - 1]), 3)),
            ),
        ]));
    }
    let (names, s) = step_matrix(&doc, rig);
    let nsteps = doc.n.saturating_sub(1);
    let mx: Vec<f64> = (0..nsteps)
        .map(|i| s.iter().map(|row| row[i]).fold(f64::NEG_INFINITY, f64::max))
        .collect();
    let mut switch_idx = std::collections::BTreeSet::new();
    let mut search_idx = std::collections::BTreeSet::new();
    let mut prev_clip = match &rows[0] {
        JVal::Obj(e) => match e.iter().find(|(k, _)| k == "clip") {
            Some((_, JVal::Str(s))) => s.clone(),
            _ => String::new(),
        },
        _ => String::new(),
    };
    for (si, &t0) in starts.iter().enumerate() {
        if si == 0 {
            continue;
        }
        let lo = t0 - 1;
        let hi = (t0 - 1 + BLEND + 1).min(mx.len());
        for w in lo..hi {
            search_idx.insert(w);
        }
        let row_clip = match &rows[si] {
            JVal::Obj(e) => match e.iter().find(|(k, _)| k == "clip") {
                Some((_, JVal::Str(s))) => s.clone(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        if row_clip != prev_clip {
            for w in lo..hi {
                switch_idx.insert(w);
            }
        }
        prev_clip = row_clip;
    }
    let other_idx: std::collections::BTreeSet<usize> =
        (0..mx.len()).filter(|i| !switch_idx.contains(i)).collect();
    let all_idx: std::collections::BTreeSet<usize> = (0..mx.len()).collect();
    // Top-5 step frames, descending (numpy argsort reversed).
    let mut order: Vec<usize> = (0..mx.len()).collect();
    order.sort_by(|&a, &b| {
        mx[b]
            .partial_cmp(&mx[a])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let top: Vec<JVal> = order
        .iter()
        .take(5)
        .map(|&i| {
            let mut best_j = 0usize;
            let mut best_v = f64::NEG_INFINITY;
            for (j, row) in s.iter().enumerate() {
                if row[i] > best_v {
                    best_v = row[i];
                    best_j = j;
                }
            }
            JVal::obj(vec![
                ("frame", JVal::Int(i as i64 + 1)),
                ("mm", JVal::Float(py_round(mx[i], 1))),
                ("joint", JVal::Str(names[best_j].clone())),
            ])
        })
        .collect();
    let travel = |xz: &[[f64; 2]]| -> f64 {
        (0..xz.len().saturating_sub(1))
            .map(|i| dist(xz[i + 1], xz[i]))
            .sum()
    };
    Ok(JVal::obj(vec![
        ("frames", JVal::Int(doc.n as i64)),
        (
            "root_travel_xz_m",
            JVal::Float(py_round(travel(&out_xz), 3)),
        ),
        (
            "query_travel_xz_m",
            JVal::Float(py_round(travel(&q_xz[..doc.n]), 3)),
        ),
        ("picks", JVal::Arr(rows)),
        ("step_all", stats(&mx, &all_idx)),
        ("step_at_clip_switches", stats(&mx, &switch_idx)),
        ("step_at_searches", stats(&mx, &search_idx)),
        ("step_elsewhere", stats(&mx, &other_idx)),
        ("top_steps", JVal::Arr(top)),
    ]))
}
