//! make_manifest.py — regenerate corpus/manifest.json from the
//! corpus clips on disk. Port of the Python original.

use std::path::Path;

use crate::drive::Lane;
use crate::eval::loco_corpus;
use crate::mm::{Db, kinematic_census, sha256_file};
use crate::pyjson::{JVal, dump_indent1};
use crate::{MmError, Result};

/// Build the manifest value for the lane's corpus (does not write).
pub fn build_manifest(lane: &Lane) -> Result<(JVal, usize, usize)> {
    let rig = lane.load_rig()?;
    let paths = loco_corpus(&lane.root)?;
    let clips = lane.load_clips(&paths)?;
    let db = Db::new(&clips, &rig, crate::drive::FK_MODE);
    let mut entries: Vec<JVal> = Vec::new();
    for (p, c) in paths.iter().zip(clips.iter()) {
        let cen = kinematic_census(c, &rig, crate::drive::FK_MODE);
        let adm = db
            .admission
            .iter()
            .find(|(n, _)| n == &c.name)
            .map(|(_, a)| *a)
            .unwrap_or((0, 0));
        let max_step = cen
            .get("max_joint_step_mm")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        entries.push(JVal::obj(vec![
            ("name", JVal::Str(c.name.clone())),
            (
                "file",
                JVal::Str(
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_string(),
                ),
            ),
            ("sha256", JVal::Str(sha256_file(p)?)),
            ("frames", JVal::Int(c.n as i64)),
            ("rate", JVal::Float(30.0)),
            ("max_joint_step_mm", JVal::Float(max_step)),
            ("step_cap_pass", JVal::Bool(max_step <= 120.0)),
            (
                "hip_height_mean_m",
                cen.get("hip_height_mean_m").cloned().unwrap_or(JVal::Null),
            ),
            (
                "root_travel_xz_m",
                cen.get("root_travel_xz_m").cloned().unwrap_or(JVal::Null),
            ),
            ("db_admission", JVal::Str(format!("{}/{}", adm.0, adm.1))),
        ]));
    }
    let total_a: usize = db.admission.iter().map(|(_, (a, _))| *a).sum();
    let total_b: usize = db.admission.iter().map(|(_, (_, b))| *b).sum();
    let manifest = JVal::obj(vec![
        (
            "characterisation",
            JVal::Str("canonical162".to_string()),
        ),
        (
            "rig_hash",
            JVal::Str(crate::drive::RIG_HASH.to_string()),
        ),
        ("step_cap_mm_per_frame_at_30fps", JVal::Int(120)),
        (
            "provenance",
            JVal::Str(
                "Authored 2026-12-05 by the motion-matching locomotion programme (BlazePose-shaped landmark gait trajectories -> estate retarget solver on canonical162; root translation authored with full x/y/z travel). Landed into the torogao tree by G-7, 2026-12-11, regenerated with the cured tools/mocap emit and a <=128-byte op_log op; channel data identical to the 2026-12-05 build."
                    .to_string(),
            ),
        ),
        ("clips", JVal::Arr(entries)),
    ]);
    Ok((manifest, total_a, total_b))
}

/// Write corpus/manifest.json and return the Python print line.
pub fn write_manifest(lane: &Lane) -> Result<String> {
    let (manifest, total_a, total_b) = build_manifest(lane)?;
    let out = lane.root.join("corpus").join("manifest.json");
    let n = match manifest.get("clips") {
        Some(JVal::Arr(a)) => a.len(),
        _ => 0,
    };
    let mut text = dump_indent1(&manifest);
    text.push('\n');
    std::fs::write(&out, text).map_err(|e| MmError::Io {
        path: out.display().to_string(),
        message: e.to_string(),
    })?;
    Ok(format!(
        "{}: {} clips, admission {}/{}",
        out.display(),
        n,
        total_a,
        total_b
    ))
}

/// The manifest output path for a lane root.
pub fn manifest_path(root: &Path) -> std::path::PathBuf {
    root.join("corpus").join("manifest.json")
}
