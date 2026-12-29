//! torogao-mocap-estimate — the estimation stage of the mocap route,
//! in Rust. This crate replaces `tools/mocap/mocap/estimate.py`
//! (MediaPipe Tasks + OpenCV under Python) with a native route:
//!
//! - video decode: system FFmpeg libraries (libavformat /
//!   libavcodec / libswscale), the same decoder stack OpenCV's
//!   `VideoCapture` drives, selected frames converted to packed
//!   RGB24 — byte-identical to `cv2.cvtColor(frame, BGR2RGB)` on the
//!   differential corpus;
//! - inference: the pinned MediaPipe Tasks native library
//!   (`libmediapipe.so`, Apache-2.0, provisioned + SHA-256-verified
//!   by `tools/mocap/fetch_lib.sh`), dlopened at runtime. This is
//!   the identical native library the Python Tasks API wrapped, so
//!   the estimator remains a pure function of (frame, pinned model):
//!   two runs over the same video produce bit-identical stage data.
//!
//! The stage contract is unchanged from the Python original: pose
//! in IMAGE mode (stateless per frame), deterministic frame
//! resampling, world landmarks converted y-down -> y-up at ingest,
//! face blendshapes and hand world landmarks as sidecar channels,
//! and the frozen stage document (`.stage.npz` + meta JSON for the
//! archive, `.stage.json` for `torogao-mocap from-stage`).
//!
//! All `unsafe` is confined to the `av` and `mp` FFI modules; this
//! module and the writers are safe code.

mod av;
mod mp;
mod npz;
mod pyfmt;

pub use pyfmt::py_float_repr;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub(crate) const ESTIMATOR_NAME: &str = "mediapipe PoseLandmarker (BlazePose GHUM)";
pub(crate) const RUNNING_MODE: &str = "IMAGE (stateless per frame)";
pub(crate) const WORLD_FRAME: &str =
    "MediaPipe world landmarks converted y-down -> y-up (y negated) at ingest";

/// BlazePose landmark count, fixed by the stage contract.
pub const LANDMARKS: usize = 33;
/// Hand landmark count, fixed by the hand model.
pub const HAND_LANDMARKS: usize = 21;

/// Errors of the estimation stage. Expected failures are typed,
/// never panics (Tiger Style).
#[derive(Debug)]
pub enum EstimateError {
    /// The video could not be opened (mirrors the Python
    /// `SystemExit("cannot open video: ...")`).
    CannotOpen(String),
    /// A model file's SHA-256 differs from the config pin (mirrors
    /// the Python `check_model` SystemExit message).
    ModelPinMismatch(String),
    /// The native library or an inference call failed.
    Native(String),
    /// Input data violated the stage contract.
    Invalid(String),
    /// An I/O failure on a named file.
    Io { path: String, message: String },
}

impl std::fmt::Display for EstimateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EstimateError::CannotOpen(p) => write!(f, "cannot open video: {p}"),
            EstimateError::ModelPinMismatch(m) => write!(f, "{m}"),
            EstimateError::Native(m) => write!(f, "native estimator: {m}"),
            EstimateError::Invalid(m) => write!(f, "invalid input: {m}"),
            EstimateError::Io { path, message } => write!(f, "io {path}: {message}"),
        }
    }
}

impl std::error::Error for EstimateError {}

pub type Result<T> = std::result::Result<T, EstimateError>;

fn io_err(path: &Path, e: std::io::Error) -> EstimateError {
    EstimateError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    }
}

/// Resolved estimator configuration (the caller resolves config
/// paths the same way the Python CLI did).
pub struct EstimatorConfig {
    pub pose_model: PathBuf,
    pub pose_model_sha256: Option<String>,
    pub face_model: PathBuf,
    pub face_model_sha256: Option<String>,
    pub hand_model: PathBuf,
    pub hand_model_sha256: Option<String>,
    pub rate_num: i64,
    pub rate_den: i64,
    pub min_detection_confidence: f32,
    pub min_presence_confidence: f32,
    pub hands: bool,
    pub face: bool,
    /// Path to the pinned `libmediapipe.so`.
    pub mediapipe_lib: PathBuf,
}

/// One video's frozen stage data, in the exact layout the Python
/// estimator produced (float64 throughout; NaN marks undetected).
pub struct StageData {
    pub model_file: String,
    pub model_sha256: String,
    pub src_fps: f64,
    pub src_frames: i64,
    pub width: i64,
    pub height: i64,
    /// (N, 33, 3) world landmarks, y negated at ingest.
    pub world: Vec<f64>,
    /// (N, 33, 2) image landmarks.
    pub image: Vec<f64>,
    /// (N, 33) visibility (zeros on undetected frames).
    pub visibility: Vec<f64>,
    /// Source frame index per output frame.
    pub src_idx: Vec<i64>,
    /// [Left, Right] (N, 21, 3) world landmarks, NaN where absent.
    pub hands: Option<[Vec<f64>; 2]>,
    /// Blendshape names + (N, K) scores.
    pub face: Option<(Vec<String>, Vec<f64>)>,
}

impl StageData {
    pub fn frames(&self) -> usize {
        self.src_idx.len()
    }
    fn face_k(&self) -> usize {
        self.face.as_ref().map(|(n, _)| n.len()).unwrap_or(0)
    }
}

/// Deterministic resampling, a line-for-line port of
/// `estimate.frame_indices`: clip frame k takes the source frame
/// nearest to k * src_fps / rate. Python `round()` is
/// round-half-to-even on the float64 value; `int()` truncates.
pub fn frame_indices(src_fps: f64, rate_num: i64, rate_den: i64, n_src: i64) -> Vec<i64> {
    let rate = rate_num as f64 / rate_den as f64;
    let n_out = (n_src as f64 * rate / src_fps) as i64;
    let mut out = Vec::with_capacity(n_out.max(0) as usize);
    for k in 0..n_out {
        let idx = (k as f64 * src_fps / rate).round_ties_even() as i64;
        out.push(idx.min(n_src - 1));
    }
    out
}

/// SHA-256 of a file, streamed in 1 MiB chunks (as the Python
/// `check_model` did).
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path).map_err(|e| io_err(path, e))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = std::io::Read::read(&mut f, &mut buf).map_err(|e| io_err(path, e))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

/// Mirror of the Python `check_model`: verify the pin if one is
/// configured; returns the model's actual SHA-256.
fn check_model(path: &Path, expected: &Option<String>) -> Result<String> {
    let got = sha256_file(path)?;
    if let Some(exp) = expected {
        if !exp.is_empty() && *exp != got {
            return Err(EstimateError::ModelPinMismatch(format!(
                "model pin mismatch: {} sha256 {got} != config {exp}",
                path.display()
            )));
        }
    }
    Ok(got)
}

/// Run the full estimation stage over one video.
pub fn estimate_video(cfg: &EstimatorConfig, video: &Path) -> Result<StageData> {
    let lib = mp::MpLib::load(&cfg.mediapipe_lib)?;
    let model_sha = check_model(&cfg.pose_model, &cfg.pose_model_sha256)?;
    let mut reader = av::VideoReader::open(video)?;
    let info = reader.info;
    let want = frame_indices(info.fps, cfg.rate_num, cfg.rate_den, info.frame_count);
    let want_set: std::collections::HashSet<i64> = want.iter().copied().collect();

    let mut pose = lib.pose_landmarker(
        &cfg.pose_model,
        cfg.min_detection_confidence,
        cfg.min_presence_confidence,
    )?;
    let n = want.len();
    let mut world = vec![f64::NAN; n * LANDMARKS * 3];
    let mut image = vec![f64::NAN; n * LANDMARKS * 2];
    let mut visibility = vec![0.0f64; n * LANDMARKS];
    let mut src_idx: Vec<i64> = Vec::with_capacity(n);
    let mut slot_of: BTreeMap<i64, usize> = BTreeMap::new();
    let mut i: i64 = -1;
    while let Some(rgb) = reader.next_rgb()? {
        i += 1;
        if !want_set.contains(&i) {
            continue;
        }
        let slot = src_idx.len();
        slot_of.insert(i, slot);
        src_idx.push(i);
        if let Some(det) = pose.detect(&rgb, info.width, info.height)? {
            for j in 0..LANDMARKS {
                let w = det.world[j];
                world[(slot * LANDMARKS + j) * 3] = w[0];
                world[(slot * LANDMARKS + j) * 3 + 1] = w[1];
                world[(slot * LANDMARKS + j) * 3 + 2] = w[2];
                let im = det.image[j];
                image[(slot * LANDMARKS + j) * 2] = im[0];
                image[(slot * LANDMARKS + j) * 2 + 1] = im[1];
                visibility[slot * LANDMARKS + j] = det.visibility[j];
            }
        }
    }
    drop(pose);
    // `want` may list a source frame more than once (up-sampling);
    // the Python iterated the video once and appended per source
    // frame, so the stage carries one row per captured frame.
    let m = src_idx.len();
    world.truncate(m * LANDMARKS * 3);
    image.truncate(m * LANDMARKS * 2);
    visibility.truncate(m * LANDMARKS);
    // World-frame conversion (named, deterministic): negate y at
    // ingest, exactly as the Python did after collecting all frames
    // (NaN rows included: -NaN keeps the payload, flips the sign).
    for f in 0..src_idx.len() {
        for j in 0..LANDMARKS {
            world[(f * LANDMARKS + j) * 3 + 1] *= -1.0;
        }
    }

    let hands = if cfg.hands {
        Some(estimate_hands(cfg, &lib, video, &src_idx, &slot_of)?)
    } else {
        None
    };
    let face = if cfg.face {
        estimate_face(cfg, &lib, video, &src_idx)?
    } else {
        None
    };

    Ok(StageData {
        model_file: cfg
            .pose_model
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        model_sha256: model_sha,
        src_fps: info.fps,
        src_frames: info.frame_count,
        width: info.width as i64,
        height: info.height as i64,
        world,
        image,
        visibility,
        src_idx,
        hands,
        face,
    })
}

/// Hand stage: a fresh pass over the video, as the Python
/// `estimate_hands` did. Returns [Left, Right] (N,21,3) arrays.
fn estimate_hands(
    cfg: &EstimatorConfig,
    lib: &mp::MpLib,
    video: &Path,
    src_idx: &[i64],
    slot_of: &BTreeMap<i64, usize>,
) -> Result<[Vec<f64>; 2]> {
    check_model(&cfg.hand_model, &cfg.hand_model_sha256)?;
    let mut reader = av::VideoReader::open(video)?;
    let info = reader.info;
    let n = src_idx.len();
    let mut sides = [
        vec![f64::NAN; n * HAND_LANDMARKS * 3],
        vec![f64::NAN; n * HAND_LANDMARKS * 3],
    ];
    let mut hands = lib.hand_landmarker(&cfg.hand_model)?;
    let mut i: i64 = -1;
    while let Some(rgb) = reader.next_rgb()? {
        i += 1;
        let Some(&slot) = slot_of.get(&i) else {
            continue;
        };
        for (side, pts) in hands.detect(&rgb, info.width, info.height)? {
            let s = match side.as_str() {
                "Left" => 0,
                "Right" => 1,
                other => {
                    return Err(EstimateError::Invalid(format!(
                        "handedness category not Left/Right: {other}"
                    )));
                }
            };
            for j in 0..HAND_LANDMARKS {
                let p = pts[j];
                sides[s][(slot * HAND_LANDMARKS + j) * 3] = p[0];
                sides[s][(slot * HAND_LANDMARKS + j) * 3 + 1] = -p[1];
                sides[s][(slot * HAND_LANDMARKS + j) * 3 + 2] = p[2];
            }
        }
    }
    Ok(sides)
}

/// Face stage: blendshapes at the pose stage's source indices,
/// with the Python hold-previous fill for undetected frames.
fn estimate_face(
    cfg: &EstimatorConfig,
    lib: &mp::MpLib,
    video: &Path,
    src_idx: &[i64],
) -> Result<Option<(Vec<String>, Vec<f64>)>> {
    check_model(&cfg.face_model, &cfg.face_model_sha256)?;
    let mut reader = av::VideoReader::open(video)?;
    let info = reader.info;
    let want_set: std::collections::HashSet<i64> = src_idx.iter().copied().collect();
    let mut face = lib.face_landmarker(&cfg.face_model)?;
    let mut names: Option<Vec<String>> = None;
    let mut rows: Vec<Option<Vec<f64>>> = Vec::with_capacity(src_idx.len());
    let mut i: i64 = -1;
    while let Some(rgb) = reader.next_rgb()? {
        i += 1;
        if !want_set.contains(&i) {
            continue;
        }
        match face.detect_blendshapes(&rgb, info.width, info.height)? {
            Some((ns, scores)) => {
                if names.is_none() {
                    names = Some(ns);
                }
                rows.push(Some(scores));
            }
            None => rows.push(None),
        }
    }
    let Some(names) = names else {
        return Ok(None);
    };
    let k = names.len();
    let mut out = vec![0.0f64; rows.len() * k];
    for (r, row) in rows.iter().enumerate() {
        match row {
            Some(scores) => {
                if scores.len() != k {
                    return Err(EstimateError::Invalid(format!(
                        "blendshape count changed mid-video: {} != {k}",
                        scores.len()
                    )));
                }
                out[r * k..(r + 1) * k].copy_from_slice(scores);
            }
            None => {
                if r > 0 {
                    let (done, cur) = out.split_at_mut(r * k);
                    cur[..k].copy_from_slice(&done[(r - 1) * k..r * k]);
                }
            }
        }
    }
    Ok(Some((names, out)))
}

/// Serialise the stage data as the frozen stage JSON document the
/// `torogao-mocap from-stage` subcommand consumes: NaN points are
/// `null`, keys sorted, float64 values round-trip exact.
pub fn stage_json(data: &StageData) -> serde_json::Value {
    fn grid3(flat: &[f64], n: usize, pts: usize) -> serde_json::Value {
        let mut frames = Vec::with_capacity(n);
        for f in 0..n {
            let mut frame = Vec::with_capacity(pts);
            for j in 0..pts {
                let p = &flat[(f * pts + j) * 3..(f * pts + j) * 3 + 3];
                if p.iter().any(|v| v.is_nan()) {
                    frame.push(serde_json::Value::Null);
                } else {
                    frame.push(serde_json::json!([p[0], p[1], p[2]]));
                }
            }
            frames.push(serde_json::Value::Array(frame));
        }
        serde_json::Value::Array(frames)
    }
    let n = data.frames();
    let mut image_frames = Vec::with_capacity(n);
    for f in 0..n {
        let mut frame = Vec::with_capacity(LANDMARKS);
        for j in 0..LANDMARKS {
            let p = &data.image[(f * LANDMARKS + j) * 2..(f * LANDMARKS + j) * 2 + 2];
            if p.iter().any(|v| v.is_nan()) {
                frame.push(serde_json::Value::Null);
            } else {
                frame.push(serde_json::json!([p[0], p[1]]));
            }
        }
        image_frames.push(serde_json::Value::Array(frame));
    }
    let mut doc = serde_json::Map::new();
    doc.insert(
        "meta".into(),
        serde_json::json!({
            "estimator": ESTIMATOR_NAME,
            "model_file": data.model_file,
            "model_sha256": data.model_sha256,
            "running_mode": RUNNING_MODE,
            "world_frame": WORLD_FRAME,
            "src_fps": data.src_fps,
            "src_frames": data.src_frames,
            "width": data.width,
            "height": data.height,
            "frames": n,
        }),
    );
    doc.insert("world".into(), grid3(&data.world, n, LANDMARKS));
    doc.insert("image".into(), serde_json::Value::Array(image_frames));
    doc.insert(
        "visibility".into(),
        serde_json::Value::Array(
            (0..n)
                .map(|f| {
                    serde_json::Value::Array(
                        data.visibility[f * LANDMARKS..(f + 1) * LANDMARKS]
                            .iter()
                            .map(|v| serde_json::json!(v))
                            .collect(),
                    )
                })
                .collect(),
        ),
    );
    doc.insert(
        "src_idx".into(),
        serde_json::Value::Array(data.src_idx.iter().map(|v| serde_json::json!(v)).collect()),
    );
    if let Some(hands) = &data.hands {
        let mut h = serde_json::Map::new();
        h.insert("Left".into(), grid3(&hands[0], n, HAND_LANDMARKS));
        h.insert("Right".into(), grid3(&hands[1], n, HAND_LANDMARKS));
        doc.insert("hands".into(), serde_json::Value::Object(h));
    }
    if let Some((names, values)) = &data.face {
        let k = data.face_k();
        doc.insert(
            "face".into(),
            serde_json::json!({
                "names": names,
                "values": (0..n).map(|f| {
                    serde_json::Value::Array(
                        values[f * k..(f + 1) * k].iter().map(|v| serde_json::json!(v)).collect::<Vec<_>>()
                    )
                }).collect::<Vec<_>>(),
            }),
        );
    }
    serde_json::Value::Object(doc)
}

/// Write `<name>.stage.npz` + `<name>.stage.npz.meta.json` exactly
/// as the Python `save_stage` did (member payloads byte-identical;
/// meta bytes identical).
pub fn write_stage_files(dir: &Path, name: &str, data: &StageData) -> Result<()> {
    let n = data.frames();
    let npz_path = dir.join(format!("{name}.stage.npz"));
    let members: [(&str, Vec<u8>); 4] = [
        ("world", npz::npy_f64(&[n, LANDMARKS, 3], &data.world)),
        ("image", npz::npy_f64(&[n, LANDMARKS, 2], &data.image)),
        (
            "visibility",
            npz::npy_f64(&[n, LANDMARKS], &data.visibility),
        ),
        ("src_idx", npz::npy_i64(&[n], &data.src_idx)),
    ];
    let refs: Vec<(&str, &[u8])> = members.iter().map(|(k, v)| (*k, v.as_slice())).collect();
    npz::write_npz(&npz_path, &refs).map_err(|e| io_err(&npz_path, e))?;
    let meta_path = dir.join(format!("{name}.stage.npz.meta.json"));
    std::fs::write(&meta_path, pyfmt::meta_json(data)).map_err(|e| io_err(&meta_path, e))?;
    Ok(())
}
