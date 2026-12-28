//! Differential tests against ground truth captured from the
//! Python original (`sim2freeze.py`) BEFORE the port — see the
//! lane GT directory (env KC3_GT_DIR). Without the env var the
//! tests skip, and a green run is not a differential pass.

use std::path::PathBuf;

use serde_json::Value;
use torogao_sim2freeze::{convert, frame_delta, quat_mul, quat_rotate, sha256_hex};

fn gt_dir() -> Option<PathBuf> {
    std::env::var_os("KC3_GT_DIR").map(PathBuf::from)
}

fn load(dir: &std::path::Path, name: &str) -> Value {
    let text = std::fs::read_to_string(dir.join(name)).expect("gt file readable");
    serde_json::from_str(&text).expect("gt file parses")
}

#[test]
fn convert_matches_python_bytes() {
    let Some(dir) = gt_dir() else { return };
    let gt = load(&dir, "sim2freeze-gt.json");
    let rig = dir.join("test-rig.json");
    let tmp = std::env::temp_dir().join("kc3-sim-diff");
    std::fs::create_dir_all(&tmp).unwrap();
    for (samples, cls, name) in [
        ("cloth-samples.json", "cloth", "cloth-cloth.source.json"),
        (
            "cloth-nomarkers-samples.json",
            "cloth",
            "cloth-nomarkers-cloth.source.json",
        ),
        ("flip-samples.json", "flip", "flip-flip.source.json"),
    ] {
        let out = tmp.join(name);
        let doc = convert(&dir.join(samples), &rig, cls, &out).expect("convert runs");
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(
            sha256_hex(&bytes),
            gt[name]["sha256"].as_str().unwrap(),
            "convert bytes differ for {name}"
        );
        assert_eq!(
            doc.get("surface").is_some(),
            gt[name]["has_surface"].as_bool().unwrap(),
            "surface presence differs for {name}"
        );
        // twin-run determinism: a second convert is byte-identical
        let out2 = tmp.join(format!("{name}.twin"));
        convert(&dir.join(samples), &rig, cls, &out2).expect("twin convert");
        assert_eq!(bytes, std::fs::read(&out2).unwrap(), "twin run differs");
    }
}

#[test]
fn helpers_match_python() {
    let Some(dir) = gt_dir() else { return };
    let gt = load(&dir, "sim2freeze-gt.json");
    let qm = quat_mul(&[0.1, 0.2, 0.3, 0.9], &[-0.2, 0.4, 0.1, 0.88]);
    for (got, want) in qm.iter().zip(gt["quat_mul"].as_array().unwrap()) {
        assert_eq!(got, &want.as_f64().unwrap(), "quat_mul component");
    }
    let qr = quat_rotate(
        &[0.0, 0.0, 0.479425538604203, 0.8775825618903728],
        &[1.0, 2.0, 3.0],
    );
    for (got, want) in qr.iter().zip(gt["quat_rotate"].as_array().unwrap()) {
        assert_eq!(got, &want.as_f64().unwrap(), "quat_rotate component");
    }
    let (worst, first) = frame_delta(
        &dir.join("cloth-samples.json"),
        &dir.join("cloth-samples-b.json"),
    );
    assert_eq!(worst, gt["frame_delta"][0].as_f64().unwrap());
    assert_eq!(first, Some(gt["frame_delta"][1].clone()));
    let (worst, first) = frame_delta(
        &dir.join("cloth-samples.json"),
        &dir.join("cloth-samples.json"),
    );
    assert_eq!(worst, 0.0);
    assert_eq!(first, None);
}
