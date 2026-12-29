//! Full estimator differential against Python ground truth.
//!
//! Ground truth was captured from the Python original
//! (`tools/mocap/mocap/estimate.py`, pinned mediapipe 1.2.3 venv)
//! on the banked takes, twice per video, bit-identical across the
//! repeat captures (determinism pre-verified). This test runs the
//! Rust estimator over the same videos and requires:
//!   - every stage array bit-identical to the Python arrays
//!     (NaN cells compared by class in JSON, by exact bits in the
//!     .npy/.npz payloads, where the sign of NaN is observable);
//!   - the written `.stage.npz` member payloads byte-identical to
//!     the Python `save_stage` members;
//!   - the `.stage.npz.meta.json` bytes identical to Python's.
//!
//! Env-gated (KC8 pattern): set KC165_LANE to the lane root
//! holding `corpus/`, the GT capture dirs and `seat/`. Without it
//! the test skips — and a green run then is NOT a pass.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use torogao_mocap_estimate::{EstimatorConfig, estimate_video, stage_json, write_stage_files};

fn lane() -> Option<PathBuf> {
    std::env::var_os("KC165_LANE").map(PathBuf::from)
}

fn cfg(seat: &Path) -> EstimatorConfig {
    let root = seat.join("tools/mocap");
    let text = std::fs::read_to_string(root.join("config/default.json")).unwrap();
    let c: serde_json::Value = serde_json::from_str(&text).unwrap();
    let s = |k: &str| c[k].as_str().unwrap().to_string();
    let resolve = |k: &str| root.join(s(k));
    EstimatorConfig {
        pose_model: resolve("pose_model"),
        pose_model_sha256: Some(s("pose_model_sha256")),
        face_model: resolve("face_model"),
        face_model_sha256: Some(s("face_model_sha256")),
        hand_model: resolve("hand_model"),
        hand_model_sha256: Some(s("hand_model_sha256")),
        rate_num: c["rate_num"].as_i64().unwrap(),
        rate_den: c["rate_den"].as_i64().unwrap(),
        min_detection_confidence: c["min_detection_confidence"].as_f64().unwrap() as f32,
        min_presence_confidence: c["min_presence_confidence"].as_f64().unwrap() as f32,
        hands: c["hands"].as_bool().unwrap(),
        face: c["face"].as_bool().unwrap(),
        mediapipe_lib: root.join("lib/libmediapipe.so"),
    }
}

/// Compare float64 cells: NaN matches NaN (any sign); finite
/// values must be bit-identical. Returns a mismatch report.
fn cmp_cells(what: &str, got: &[f64], want: &[f64]) -> Result<(), String> {
    if got.len() != want.len() {
        return Err(format!("{what}: length {} != {}", got.len(), want.len()));
    }
    let mut bad = 0usize;
    let mut max_diff = 0.0f64;
    for (g, w) in got.iter().zip(want.iter()) {
        if g.is_nan() && w.is_nan() {
            continue;
        }
        if g.to_bits() != w.to_bits() {
            bad += 1;
            if g.is_finite() && w.is_finite() {
                max_diff = max_diff.max((g - w).abs());
            }
        }
    }
    if bad > 0 {
        return Err(format!(
            "{what}: {bad} cells differ (max abs diff {max_diff:e})"
        ));
    }
    Ok(())
}

/// Exact-bit compare (NaN sign included) for .npy payloads.
fn cmp_bits(what: &str, got: &[f64], want: &[f64]) -> Result<(), String> {
    if got.len() != want.len() {
        return Err(format!("{what}: length {} != {}", got.len(), want.len()));
    }
    let bad = got
        .iter()
        .zip(want.iter())
        .filter(|(g, w)| g.to_bits() != w.to_bits())
        .count();
    if bad > 0 {
        return Err(format!("{what}: {bad} cells differ in exact bits"));
    }
    Ok(())
}

fn grid3(v: &serde_json::Value) -> Vec<f64> {
    let mut out = Vec::new();
    for frame in v.as_array().unwrap() {
        for pt in frame.as_array().unwrap() {
            match pt {
                serde_json::Value::Null => out.extend([f64::NAN; 3]),
                a => {
                    for c in a.as_array().unwrap() {
                        out.push(c.as_f64().unwrap());
                    }
                }
            }
        }
    }
    out
}

fn grid2(v: &serde_json::Value) -> Vec<f64> {
    let mut out = Vec::new();
    for frame in v.as_array().unwrap() {
        for pt in frame.as_array().unwrap() {
            match pt {
                serde_json::Value::Null => out.extend([f64::NAN; 2]),
                a => {
                    for c in a.as_array().unwrap() {
                        out.push(c.as_f64().unwrap());
                    }
                }
            }
        }
    }
    out
}

fn flat(v: &serde_json::Value) -> Vec<f64> {
    let mut out = Vec::new();
    for frame in v.as_array().unwrap() {
        for c in frame.as_array().unwrap() {
            out.push(c.as_f64().unwrap());
        }
    }
    out
}

fn read_npy_f64(path: &Path) -> Vec<f64> {
    let b = std::fs::read(path).unwrap();
    assert_eq!(&b[0..6], b"\x93NUMPY", "{}: npy magic", path.display());
    let hlen = u16::from_le_bytes([b[8], b[9]]) as usize;
    let data = &b[10 + hlen..];
    data.chunks_exact(8)
        .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

/// Minimal ZIP reader via the central directory: name -> payload.
fn unzip_members(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut eocd = None;
    for i in (0..=bytes.len() - 22).rev() {
        if bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            eocd = Some(i);
            break;
        }
    }
    let eocd = eocd.expect("eocd");
    let count = u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]) as usize;
    let mut off = u32::from_le_bytes([
        bytes[eocd + 16],
        bytes[eocd + 17],
        bytes[eocd + 18],
        bytes[eocd + 19],
    ]) as usize;
    let mut out = BTreeMap::new();
    for _ in 0..count {
        assert_eq!(&bytes[off..off + 4], &[0x50, 0x4b, 0x01, 0x02]);
        let method = u16::from_le_bytes([bytes[off + 10], bytes[off + 11]]);
        let csize = u32::from_le_bytes([
            bytes[off + 20],
            bytes[off + 21],
            bytes[off + 22],
            bytes[off + 23],
        ]) as usize;
        let nlen = u16::from_le_bytes([bytes[off + 28], bytes[off + 29]]) as usize;
        let elen = u16::from_le_bytes([bytes[off + 30], bytes[off + 31]]) as usize;
        let clen = u16::from_le_bytes([bytes[off + 32], bytes[off + 33]]) as usize;
        let loff = u32::from_le_bytes([
            bytes[off + 42],
            bytes[off + 43],
            bytes[off + 44],
            bytes[off + 45],
        ]) as usize;
        let name = String::from_utf8(bytes[off + 46..off + 46 + nlen].to_vec()).unwrap();
        let lnlen = u16::from_le_bytes([bytes[loff + 26], bytes[loff + 27]]) as usize;
        let lelen = u16::from_le_bytes([bytes[loff + 28], bytes[loff + 29]]) as usize;
        let start = loff + 30 + lnlen + lelen;
        let raw = &bytes[start..start + csize];
        let payload = if method == 8 {
            let mut d = flate2::read::DeflateDecoder::new(raw);
            let mut v = Vec::new();
            d.read_to_end(&mut v).unwrap();
            v
        } else {
            raw.to_vec()
        };
        out.insert(name, payload);
        off += 46 + nlen + elen + clen;
    }
    out
}

fn run_case(lane: &Path, video: &str, gt_dir: &str, name: &str) {
    let seat = lane.join("seat");
    let cfg = cfg(&seat);
    let data = estimate_video(&cfg, &lane.join(video))
        .unwrap_or_else(|e| panic!("{name}: estimate failed: {e}"));
    let gt_text =
        std::fs::read_to_string(lane.join(format!("{gt_dir}/{name}.stage.json"))).unwrap();
    let gt: serde_json::Value = serde_json::from_str(&gt_text).unwrap();

    // Meta scalars.
    assert_eq!(data.src_fps, gt["meta"]["src_fps"].as_f64().unwrap());
    assert_eq!(data.src_frames, gt["meta"]["src_frames"].as_i64().unwrap());
    assert_eq!(data.width, gt["meta"]["width"].as_i64().unwrap());
    assert_eq!(data.height, gt["meta"]["height"].as_i64().unwrap());
    assert_eq!(
        data.frames(),
        gt["meta"]["frames"].as_u64().unwrap() as usize
    );

    // Arrays vs the GT stage document (value-exact).
    cmp_cells("world", &data.world, &grid3(&gt["world"])).unwrap();
    cmp_cells("image", &data.image, &grid2(&gt["image"])).unwrap();
    cmp_cells("visibility", &data.visibility, &flat(&gt["visibility"])).unwrap();
    let gt_idx: Vec<i64> = gt["src_idx"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    assert_eq!(data.src_idx, gt_idx, "src_idx");

    // The Rust stage JSON must carry the same values (it is what
    // from-stage consumes).
    let doc = stage_json(&data);
    cmp_cells(
        "stage.json world",
        &grid3(&doc["world"]),
        &grid3(&gt["world"]),
    )
    .unwrap();
    cmp_cells(
        "stage.json image",
        &grid2(&doc["image"]),
        &grid2(&gt["image"]),
    )
    .unwrap();

    // Hands vs GT .npy (exact bits).
    let hands = data.hands.as_ref().expect("hands enabled");
    for (s, side) in ["Left", "Right"].iter().enumerate() {
        let want = read_npy_f64(&lane.join(format!("{gt_dir}/{name}.hands_{side}.npy")));
        cmp_bits(&format!("hands {side}"), &hands[s], &want).unwrap();
    }

    // Face: present exactly when the GT captured it.
    let gt_face = lane.join(format!("{gt_dir}/{name}.face_values.npy"));
    if gt_face.exists() {
        let (names, values) = data.face.as_ref().expect("face captured");
        let want = read_npy_f64(&gt_face);
        cmp_bits("face values", values, &want).unwrap();
        let gt_names: Vec<String> = serde_json::from_str(
            &std::fs::read_to_string(lane.join(format!("{gt_dir}/{name}.face_names.json")))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(*names, gt_names, "face names");
    } else {
        assert!(data.face.is_none(), "face must be None for {name}");
    }

    // Written artefacts: npz member payloads + meta bytes vs GT.
    let tmp = std::env::temp_dir().join(format!("kc165-diff-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    write_stage_files(&tmp, name, &data).unwrap();
    let mine = unzip_members(&std::fs::read(tmp.join(format!("{name}.stage.npz"))).unwrap());
    let theirs =
        unzip_members(&std::fs::read(lane.join(format!("{gt_dir}/{name}.stage.npz"))).unwrap());
    assert_eq!(
        mine.keys().collect::<Vec<_>>(),
        theirs.keys().collect::<Vec<_>>()
    );
    for (k, v) in &theirs {
        assert_eq!(&mine[k], v, "npz member {k} payload differs");
    }
    let my_meta = std::fs::read(tmp.join(format!("{name}.stage.npz.meta.json"))).unwrap();
    let gt_meta = std::fs::read(lane.join(format!("{gt_dir}/{name}.stage.npz.meta.json"))).unwrap();
    assert_eq!(my_meta, gt_meta, "meta json bytes differ");
    std::fs::remove_dir_all(&tmp).ok();
}

#[test]
fn estimator_differential_vs_python_gt() {
    let Some(lane) = lane() else {
        eprintln!("KC165_LANE unset: differential skipped (not a pass)");
        return;
    };
    run_case(&lane, "corpus/gt/gt.mp4", "gtA", "prima-gt");
    run_case(&lane, "corpus/gt2/gt.mp4", "gt2A", "prima-gt");
    run_case(&lane, "corpus/runs/ayaka3s.mp4", "ayakaA", "ayaka3s");
}
