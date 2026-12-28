//! Differentials against the Python ground truth of record.
//!
//! The committed corpus/ and eval/ artefacts in
//! tools/motion-matching are the Python tools' outputs; on
//! 2026-12-28 the Python originals were re-run in a scratch copy
//! on primo and reproduced every one of them byte-identically
//! (make_manifest, run_eval, run_eval_tranche, mm_cli fkcheck and
//! drives). analyse_picks outputs are not committed, so they are
//! pinned under tests/gt/ from that same capture. build_corpus
//! and the suppl pair cannot run as Python on live main (their
//! tools/mocap Python dependency was converted to
//! crates/torogao-mocap by KC8), so their ground truth is the
//! committed corpus + query artefacts, compared numerically:
//! the retarget successor was itself gated at 1e-9 against the
//! Python original by KC8.

use std::path::{Path, PathBuf};

use torogao_motion_matching::analyse::analyse;
use torogao_motion_matching::corpus::build_all;
use torogao_motion_matching::drive::{self, Lane};
use torogao_motion_matching::eval::{run_eval, run_suppl};
use torogao_motion_matching::manifest::build_manifest;
use torogao_motion_matching::mm::{Clip, kinematic_census};
use torogao_motion_matching::pyjson::{JVal, dump_indent1, py_float_repr, to_serde};
use torogao_motion_matching::rng::permutation;

fn mm_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tools")
        .join("motion-matching")
}

fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).expect("mkdir");
    for entry in std::fs::read_dir(src).expect("read_dir") {
        let entry = entry.expect("entry");
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if p.is_dir() {
            copy_tree(&p, &target);
        } else {
            std::fs::copy(&p, &target).expect("copy");
        }
    }
}

fn temp_lane(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("torogao-mm-diff-{tag}-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clean temp");
    }
    copy_tree(&mm_root(), &dir);
    dir
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).expect("read file")
}

fn max_numeric_diff(a: &serde_json::Value, b: &serde_json::Value) -> f64 {
    match (a, b) {
        (serde_json::Value::Number(x), serde_json::Value::Number(y)) => {
            (x.as_f64().unwrap() - y.as_f64().unwrap()).abs()
        }
        (serde_json::Value::Array(x), serde_json::Value::Array(y)) => {
            assert_eq!(x.len(), y.len(), "array length differs");
            x.iter()
                .zip(y.iter())
                .map(|(u, v)| max_numeric_diff(u, v))
                .fold(0.0, f64::max)
        }
        (serde_json::Value::Object(x), serde_json::Value::Object(y)) => {
            let mut d = 0.0f64;
            for (k, v) in x {
                let w = y.get(k).expect("key missing in other document");
                d = d.max(max_numeric_diff(v, w));
            }
            d
        }
        _ => 0.0,
    }
}

#[test]
fn permutation_matches_numpy_gt() {
    assert_eq!(
        permutation(12345, 21),
        vec![
            15, 0, 6, 19, 11, 12, 17, 10, 5, 9, 18, 4, 1, 7, 3, 8, 20, 14, 16, 2, 13
        ]
    );
    assert_eq!(permutation(12345, 10), vec![4, 8, 1, 3, 7, 9, 6, 0, 2, 5]);
}

#[test]
fn py_float_repr_matches_cpython() {
    let cases = [
        (30.0, "30.0"),
        (2.213, "2.213"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (1e-6, "1e-06"),
        (1e16, "1e+16"),
        (1e15, "1000000000000000.0"),
        (1.1102230246251565e-16, "1.1102230246251565e-16"),
        (-0.0, "-0.0"),
        (0.0, "0.0"),
        (123456789.123, "123456789.123"),
        (100.0, "100.0"),
    ];
    for (v, want) in cases {
        assert_eq!(py_float_repr(v), want, "repr of {v}");
    }
}

#[test]
fn fkcheck_matches_python_gt() {
    let lane = Lane { root: mm_root() };
    let rig = lane.load_rig().expect("rig");
    let clips = lane.load_clips(&lane.default_corpus()).expect("clips");
    let chk = drive::fkcheck(&rig, &clips);
    assert_eq!(chk.get("C1_pass"), Some(&JVal::Bool(true)));
    assert_eq!(chk.get("C2_planted_flip_detected"), Some(&JVal::Bool(true)));
    let err = chk
        .get("C1_rest_reproduction_max_err_m")
        .and_then(|v| v.as_f64())
        .expect("err");
    assert!(err < 1e-12, "C1 err {err}");
}

#[test]
fn manifest_is_byte_identical() {
    let lane = Lane { root: mm_root() };
    let (manifest, a, b) = build_manifest(&lane).expect("manifest");
    assert_eq!((a, b), (1230, 1230));
    let mut text = dump_indent1(&manifest);
    text.push('\n');
    assert_eq!(text, read(&mm_root().join("corpus").join("manifest.json")));
}

#[test]
fn census_lines_match_python_gt() {
    let lane = Lane { root: mm_root() };
    let rig = lane.load_rig().expect("rig");
    let clips = lane.load_clips(&lane.default_corpus()).expect("clips");
    let wrenna = kinematic_census(&clips[0], &rig, drive::FK_MODE);
    assert_eq!(
        torogao_motion_matching::pyjson::dump_compact(&wrenna, false),
        "{\"frames\": 648, \"rate\": 30.0, \"joints_fk\": 50, \"max_joint_step_mm\": 1167.9, \"max_joint_step_joint\": \"mixamorig:LeftFoot\", \"step_peaks_feet\": 0, \"ankle_lift_p95_norm\": 1.606, \"contact_slide_p90_mm_s\": 13625.2, \"root_travel_xz_m\": 11.58, \"hip_height_mean_m\": 0.777}"
    );
    let ayaka = kinematic_census(&clips[1], &rig, drive::FK_MODE);
    assert_eq!(
        torogao_motion_matching::pyjson::dump_compact(&ayaka, false),
        "{\"frames\": 90, \"rate\": 30.0, \"joints_fk\": 35, \"max_joint_step_mm\": 688.4, \"max_joint_step_joint\": \"mixamorig:RightFoot\", \"step_peaks_feet\": 0, \"ankle_lift_p95_norm\": 0.8, \"contact_slide_p90_mm_s\": 13300.4, \"root_travel_xz_m\": 6.111, \"hip_height_mean_m\": 0.894}"
    );
}

/// Deep-compare two JSON texts: every value must be exactly
/// equal except `C1_rest_reproduction_max_err_m`, whose last-ulp
/// value depends on numpy's BLAS dot-product order (Python
/// 1.1102230246251565e-16 vs this port's 2.220446049250313e-16;
/// the C1 gate itself, err < 1e-6, passes identically).
fn assert_json_with_c1_tolerance(got: &str, want: &str, ctx: &str) {
    fn cmp(a: &serde_json::Value, b: &serde_json::Value, path: &str, ctx: &str) {
        match (a, b) {
            (serde_json::Value::Number(x), serde_json::Value::Number(y)) => {
                if path.ends_with("C1_rest_reproduction_max_err_m") {
                    let d = (x.as_f64().unwrap() - y.as_f64().unwrap()).abs();
                    assert!(d <= 1e-15, "{ctx}: C1 err differs by {d} at {path}");
                } else {
                    assert_eq!(x, y, "{ctx}: number differs at {path}");
                }
            }
            (serde_json::Value::Array(x), serde_json::Value::Array(y)) => {
                assert_eq!(x.len(), y.len(), "{ctx}: array length at {path}");
                for (i, (u, v)) in x.iter().zip(y.iter()).enumerate() {
                    cmp(u, v, &format!("{path}[{i}]"), ctx);
                }
            }
            (serde_json::Value::Object(x), serde_json::Value::Object(y)) => {
                assert_eq!(x.len(), y.len(), "{ctx}: object size at {path}");
                for (k, v) in x {
                    let w = y.get(k).unwrap_or_else(|| panic!("{ctx}: key {k} missing"));
                    cmp(v, w, &format!("{path}.{k}"), ctx);
                }
            }
            _ => assert_eq!(a, b, "{ctx}: value differs at {path}"),
        }
    }
    let a: serde_json::Value = serde_json::from_str(got).expect("parse got");
    let b: serde_json::Value = serde_json::from_str(want).expect("parse want");
    cmp(&a, &b, "", ctx);
    // And the serialisation must agree everywhere else: re-render
    // both through the same writer is not possible for arbitrary
    // key order, so also require the texts to differ only inside
    // the C1 number token.
    let scrub = |s: &str| -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find("C1_rest_reproduction_max_err_m") {
            let (head, tail) = rest.split_at(i);
            out.push_str(head);
            out.push_str("C1_rest_reproduction_max_err_m");
            let tail = &tail["C1_rest_reproduction_max_err_m".len()..];
            let end = tail.find([',', '\n', '}']).unwrap_or(tail.len());
            out.push_str("<ERR>");
            rest = &tail[end..];
        }
        out.push_str(rest);
        out
    };
    assert_eq!(
        scrub(got),
        scrub(want),
        "{ctx}: text differs beyond the C1 err field"
    );
}

fn compare_eval_tree(work: &Path, sub: &str, files: &[&str]) {
    for f in files {
        let got = read(&work.join("eval").join(sub).join(f));
        let want = read(&mm_root().join("eval").join(sub).join(f));
        if f.ends_with(".clip.json") {
            assert_eq!(got, want, "eval/{sub}/{f} differs");
        } else {
            assert_json_with_c1_tolerance(&got, &want, &format!("eval/{sub}/{f}"));
        }
    }
}

#[test]
fn baseline_eval_reproduces_committed_artefacts() {
    let work = temp_lane("baseline");
    let lane = Lane { root: work.clone() };
    let summary = run_eval(&lane, false).expect("run_eval");
    assert_eq!(
        summary.get("verdict_flips"),
        Some(&JVal::Bool(false)),
        "baseline verdict of record is 5/8 (verdict_flips false)"
    );
    compare_eval_tree(
        &work,
        "baseline",
        &[
            "stage3-summary.json",
            "drive-loco-ayaka3s.clip.json",
            "drive-loco-ayaka3s.report.json",
            "drive-loco-ayaka3s-shuffle.clip.json",
            "drive-loco-ayaka3s-shuffle.report.json",
            "drive-loco-wrenna-dance.clip.json",
            "drive-loco-wrenna-dance.report.json",
        ],
    );
    std::fs::remove_dir_all(&work).ok();
}

#[test]
fn tranche_eval_reproduces_committed_artefacts() {
    let work = temp_lane("tranche");
    let lane = Lane { root: work.clone() };
    let summary = run_eval(&lane, true).expect("run_eval_tranche");
    assert_eq!(
        summary.get("verdict_flips"),
        Some(&JVal::Bool(true)),
        "tranche verdict of record is 8/8"
    );
    compare_eval_tree(
        &work,
        "tranche",
        &[
            "tranche-summary.json",
            "drive-loco-ayaka3s.clip.json",
            "drive-loco-ayaka3s.report.json",
            "drive-loco-ayaka3s-shuffle.clip.json",
            "drive-loco-ayaka3s-shuffle.report.json",
            "drive-loco-wrenna-dance.clip.json",
            "drive-loco-wrenna-dance.report.json",
        ],
    );
    std::fs::remove_dir_all(&work).ok();
}

#[test]
fn analyse_matches_captured_python_gt() {
    let lane = Lane { root: mm_root() };
    let rig = lane.load_rig().expect("rig");
    for (sub, gt_name) in [
        ("baseline", "analyse_baseline_ayaka.json"),
        ("tranche", "analyse_tranche_ayaka.json"),
    ] {
        let out = analyse(
            &mm_root()
                .join("eval")
                .join(sub)
                .join("drive-loco-ayaka3s.clip.json"),
            &mm_root()
                .join("eval")
                .join(sub)
                .join("drive-loco-ayaka3s.report.json"),
            &mm_root().join("queries").join("ayaka3s-out5.clip.json"),
            &rig,
        )
        .expect("analyse");
        let mut text = dump_indent1(&out);
        text.push('\n');
        let want = read(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join("gt")
                .join(gt_name),
        );
        assert_eq!(text, want, "analyse {sub} differs");
    }
}

#[test]
fn corpus_build_matches_committed_clips() {
    let work = temp_lane("corpus");
    let outdir = work.join("corpus-out");
    let written = build_all(&work, &outdir).expect("build_all");
    assert_eq!(written.len(), 13);
    let rig = Lane { root: work.clone() }.load_rig().expect("rig");
    let mut worst = 0.0f64;
    for p in &written {
        let committed = mm_root().join("corpus").join(p.file_name().unwrap());
        let a: serde_json::Value = serde_json::from_str(&read(p)).expect("parse built");
        let b: serde_json::Value =
            serde_json::from_str(&read(&committed)).expect("parse committed");
        worst = worst.max(max_numeric_diff(&a, &b));
        // The consuming census must agree on every rounded value.
        // Sole exception: max_joint_step_joint on an exact rounded
        // tie (e.g. loco_idle, 0.2 mm for several joints) — which
        // joint wins the unrounded argmax is retarget-noise
        // dependent; the rounded max itself must be identical.
        let ca = Clip::from_path(p).expect("clip built");
        let cb = Clip::from_path(&committed).expect("clip committed");
        let (ea, eb) = (
            kinematic_census(&ca, &rig, drive::FK_MODE),
            kinematic_census(&cb, &rig, drive::FK_MODE),
        );
        let (JVal::Obj(fa), JVal::Obj(fb)) = (&ea, &eb) else {
            panic!("census not an object");
        };
        for ((ka, va), (kb, vb)) in fa.iter().zip(fb.iter()) {
            assert_eq!(ka, kb);
            if ka == "max_joint_step_joint" {
                continue;
            }
            assert_eq!(va, vb, "census field {ka} differs for {}", p.display());
        }
        assert_eq!(
            ea.get("max_joint_step_mm"),
            eb.get("max_joint_step_mm"),
            "rounded max step differs for {}",
            p.display()
        );
    }
    assert!(
        worst <= 1e-6,
        "corpus numeric diff {worst} exceeds the retarget successor tolerance"
    );
    std::fs::remove_dir_all(&work).ok();
}

#[test]
fn suppl_reproduces_committed_summary() {
    for closed in [false, true] {
        let work = temp_lane(if closed { "suppl-t" } else { "suppl-b" });
        let lane = Lane { root: work.clone() };
        let out = run_suppl(&lane, closed).expect("run_suppl");
        let sub = if closed { "tranche" } else { "baseline" };
        let got = read(&work.join("eval").join(sub).join("supplementary.json"));
        let want = read(&mm_root().join("eval").join(sub).join("supplementary.json"));
        assert_eq!(got, want, "supplementary ({sub}) differs");
        assert_eq!(dump_indent1(&out), want);
        // The held-out query document: numeric parity vs the
        // Python-generated artefact of record.
        let a: serde_json::Value =
            serde_json::from_str(&read(&work.join("eval").join("query-loco-path.clip.json")))
                .expect("parse query");
        let b: serde_json::Value = serde_json::from_str(&read(
            &mm_root().join("eval").join("query-loco-path.clip.json"),
        ))
        .expect("parse committed query");
        let diff = max_numeric_diff(&a, &b);
        assert!(diff <= 1e-6, "query doc numeric diff {diff}");
        let _ = to_serde(&out);
        std::fs::remove_dir_all(&work).ok();
    }
}

#[test]
fn drive_is_twin_run_deterministic() {
    let lane = Lane { root: mm_root() };
    let rig = lane.load_rig().expect("rig");
    let clips = lane.load_clips(&lane.default_corpus()).expect("clips");
    let a = drive::drive(&rig, &clips, "ayaka3s", None, None).expect("drive a");
    let b = drive::drive(&rig, &clips, "ayaka3s", None, None).expect("drive b");
    assert_eq!(dump_indent1(&a.doc), dump_indent1(&b.doc));
    assert_eq!(dump_indent1(&a.report), dump_indent1(&b.report));
}
