//! The clip emitter: IR -> a frozen torogao-motion-clip/2
//! document carrying a camera track. The emitter depends only on
//! the IR (`track::CameraTrack`); it has never seen a dialect.
//!
//! Camera motion as a /2 clip (the recorded minimal extension —
//! a hierarchy convention, not a format fork):
//!
//! - The clip's `rig` is the SHA-256 of a one-joint hierarchy
//!   definition naming a single joint, `camera`; channels target
//!   that joint's translation/rotation/scale with the WORLD
//!   transform the export states, decomposed under the authored
//!   convention (`TRACK_CONVENTION`).
//! - Focal length rides as a `parameter` channel named `lens`
//!   (Blender's camera-data property name), keyed per frame.
//! - The static intrinsics (`shift_x`, `shift_y`, `clip_start`,
//!   `clip_end`) ride as parameter channels with a single step
//!   key at the range start — no decoded camera data is dropped.
//! - The feature-point cloud is NOT embedded (motion-clip/2 has
//!   no mesh payload); its census rides in the conversion report.
//!
//! Frame rate: the Voodoo export carries none. The emitter
//! refuses to run without an explicit rate — it never guesses.

use crate::decompose::{Convention, compose, decompose, max_abs_diff};
use crate::dialect::DecodeError;
use crate::djson::{Value, to_d_json};
use crate::sha256::sha256_hex;
use crate::track::CameraTrack;

/// The convention the emitted clip's world transforms are
/// decomposed under. Voodoo writes its matrices in the tracker's
/// row-vector layout (translation in row 4 — the reading under
/// which the per-frame translations form the camera path, and
/// the reading the Blender 2.4x pipeline the format was authored
/// for used). The adapter record carries the probe evidence and
/// names the modern-mathutils divergence, if any, with numbers.
pub const TRACK_CONVENTION: Convention = Convention::VoodooAuthored;

/// The adapter's compiler stamp for frozen clips (free-form per
/// the format; truthful: dialect set + crate version).
pub const COMPILER: &str = "camera-track-adapter voodoo/1 0.1.0 (2026-12-09)";

/// The one-joint camera hierarchy definition. Its canonical
/// d-json bytes, hashed, are the clip's `rig`.
pub fn camera_hierarchy() -> Value {
    Value::obj(vec![
        (
            "format",
            Value::Str("camera-track-adapter/hierarchy/1".to_string()),
        ),
        (
            "joints",
            Value::Arr(vec![Value::obj(vec![
                ("name", Value::Str("camera".to_string())),
                ("parent", Value::Null),
            ])]),
        ),
    ])
}

pub fn camera_rig_hash() -> String {
    sha256_hex(to_d_json(&camera_hierarchy()).as_bytes())
}

#[derive(Debug, Clone, Copy)]
pub struct Rate {
    pub num: u32,
    pub den: u32,
}

/// What a conversion measured and decided, for the record and
/// the CLI report. Not part of the clip.
#[derive(Debug, Clone)]
pub struct ConversionReport {
    pub dialect: &'static str,
    pub frames: usize,
    pub range_start: i64,
    pub range_end: i64,
    pub channels: usize,
    pub keys: usize,
    pub max_reconstruction_error: f64,
    pub band: String,
    pub rig: String,
    pub freeze_sha256: String,
    pub helper_present: bool,
    pub cloud_present: bool,
    pub cloud_parsed: bool,
    pub cloud_vertices: usize,
    pub cloud_sha256: String,
    pub notes: Vec<String>,
}

fn key(frame: i64, value: Value, interp: &str) -> Value {
    Value::obj(vec![
        ("frame", Value::Int(frame)),
        ("interp", Value::Str(interp.to_string())),
        ("value", value),
    ])
}

fn vec3(v: [f64; 3]) -> Value {
    Value::Arr(vec![
        Value::Float(v[0]),
        Value::Float(v[1]),
        Value::Float(v[2]),
    ])
}

fn channel(kind: &str, name: &str, property: &str, keys: Vec<Value>) -> Value {
    Value::obj(vec![
        ("keys", Value::Arr(keys)),
        (
            "target",
            Value::obj(vec![
                ("kind", Value::Str(kind.to_string())),
                ("name", Value::Str(name.to_string())),
                ("property", Value::Str(property.to_string())),
            ]),
        ),
    ])
}

/// Sanitise a clip name to the format's 128-byte limit, on a
/// char boundary. An empty name falls back to a fixed stem.
fn clip_name(raw: &str) -> String {
    let mut name = raw.to_string();
    if name.len() > 128 {
        let mut cut = 128;
        while !name.is_char_boundary(cut) {
            cut -= 1;
        }
        name.truncate(cut);
    }
    if name.trim().is_empty() {
        name = "camera-track".to_string();
    }
    name
}

/// Emit the frozen clip document plus the conversion report.
pub fn emit(track: &CameraTrack, rate: Rate) -> Result<(Value, ConversionReport), DecodeError> {
    if rate.num == 0 || rate.den == 0 {
        return Err(DecodeError::new(
            "ADAPT-RATE-INVALID",
            "frame rate num/den must both be positive",
        ));
    }
    if track.frames.is_empty() {
        return Err(DecodeError::new(
            "ADAPT-FRAME-NONE",
            "the track carries no frames to emit",
        ));
    }
    let start = track.frames.first().expect("checked non-empty").frame;
    let end = track.frames.last().expect("checked non-empty").frame;
    let n = track.frames.len();

    // Decompose every frame; measure reconstruction error against
    // the written matrices.
    let mut decomposed = Vec::with_capacity(n);
    let mut max_err = 0.0_f64;
    for sample in &track.frames {
        // Affine sanity under the authored layout: the projective
        // column of rows 0..2 is zero within print precision.
        for row in &sample.matrix_rows[..3] {
            if row[3].abs() > 1e-4 {
                return Err(DecodeError::new(
                    "ADAPT-MATRIX-NONAFFINE",
                    format!(
                        "frame {} matrix carries {} in the projective column; \
                         not an affine camera matrix in the authored layout",
                        sample.frame, row[3]
                    ),
                ));
            }
        }
        let d = decompose(&sample.matrix_rows, TRACK_CONVENTION)?;
        let rebuilt = compose(&d, TRACK_CONVENTION);
        let err = max_abs_diff(&sample.matrix_rows, &rebuilt);
        if err > max_err {
            max_err = err;
        }
        decomposed.push(d);
    }

    let interp = |index: usize| if index + 1 == n { "step" } else { "linear" };

    let mut t_keys = Vec::with_capacity(n);
    let mut r_keys = Vec::with_capacity(n);
    let mut s_keys = Vec::with_capacity(n);
    let mut lens_keys = Vec::with_capacity(n);
    for (i, (sample, d)) in track.frames.iter().zip(&decomposed).enumerate() {
        t_keys.push(key(sample.frame, vec3(d.translation), interp(i)));
        r_keys.push(key(
            sample.frame,
            Value::Arr(vec![
                Value::Float(d.rotation_xyzw[0]),
                Value::Float(d.rotation_xyzw[1]),
                Value::Float(d.rotation_xyzw[2]),
                Value::Float(d.rotation_xyzw[3]),
            ]),
            interp(i),
        ));
        s_keys.push(key(sample.frame, vec3(d.scale), interp(i)));
        lens_keys.push(key(sample.frame, Value::Float(sample.lens), interp(i)));
    }

    let static_channel = |name: &str, value: f64| {
        channel(
            "parameter",
            name,
            "value",
            vec![key(start, Value::Float(value), "step")],
        )
    };

    let channels = vec![
        channel("joint", "camera", "translation", t_keys),
        channel("joint", "camera", "rotation", r_keys),
        channel("joint", "camera", "scale", s_keys),
        channel("parameter", "lens", "value", lens_keys),
        static_channel("shift_x", track.statics.shift_x),
        static_channel("shift_y", track.statics.shift_y),
        static_channel("clip_start", track.statics.clip_start),
        static_channel("clip_end", track.statics.clip_end),
    ];
    let key_count: usize = channels
        .iter()
        .map(|c| match c.get("keys") {
            Some(Value::Arr(keys)) => keys.len(),
            _ => 0,
        })
        .sum();

    let rig = camera_rig_hash();
    let mut doc = Value::obj(vec![
        ("channels", Value::Arr(channels)),
        ("format", Value::Str("torogao-motion-clip/2".to_string())),
        ("loop", Value::Null),
        ("name", Value::Str(clip_name(&track.name))),
        (
            "op_log",
            Value::Arr(vec![Value::obj(vec![
                ("actor", Value::Str("converter".to_string())),
                ("op", Value::Str("convert".to_string())),
                ("seq", Value::Int(0)),
                (
                    "session",
                    Value::Str("camera-track-adapter voodoo/1".to_string()),
                ),
            ])]),
        ),
        (
            "range",
            Value::obj(vec![("end", Value::Int(end)), ("start", Value::Int(start))]),
        ),
        (
            "rate",
            Value::obj(vec![
                ("den", Value::Int(rate.den as i64)),
                ("num", Value::Int(rate.num as i64)),
            ]),
        ),
        ("rig", Value::Str(rig.clone())),
    ]);

    // Freeze: hash the canonical form (the document without the
    // freeze block), then insert the block.
    let canonical = to_d_json(&doc);
    let freeze_sha256 = sha256_hex(canonical.as_bytes());
    let band = if max_err < 1e-6 {
        "tier2-1e-6".to_string()
    } else {
        format!("measured-max-abs-err-{max_err:.3e}")
    };
    if let Value::Obj(fields) = &mut doc {
        fields.push((
            "freeze".to_string(),
            Value::obj(vec![
                ("band", Value::Str(band.clone())),
                ("compiler", Value::Str(COMPILER.to_string())),
                ("sha256", Value::Str(freeze_sha256.clone())),
            ]),
        ));
    }

    let report = ConversionReport {
        dialect: track.dialect,
        frames: n,
        range_start: start,
        range_end: end,
        channels: 8,
        keys: key_count,
        max_reconstruction_error: max_err,
        band,
        rig,
        freeze_sha256,
        helper_present: track.helper.is_some(),
        cloud_present: track.cloud.present,
        cloud_parsed: track.cloud.parsed,
        cloud_vertices: track.cloud.vertices.len(),
        cloud_sha256: track.cloud.sha256.clone(),
        notes: track.header_notes.clone(),
    };
    Ok((doc, report))
}

/// The conversion report as a d-json document (CLI output).
pub fn report_json(report: &ConversionReport) -> Value {
    Value::obj(vec![
        ("band", Value::Str(report.band.clone())),
        ("channels", Value::Int(report.channels as i64)),
        ("cloud_parsed", Value::Bool(report.cloud_parsed)),
        ("cloud_present", Value::Bool(report.cloud_present)),
        ("cloud_sha256", Value::Str(report.cloud_sha256.clone())),
        ("cloud_vertices", Value::Int(report.cloud_vertices as i64)),
        ("dialect", Value::Str(report.dialect.to_string())),
        ("frames", Value::Int(report.frames as i64)),
        ("freeze_sha256", Value::Str(report.freeze_sha256.clone())),
        ("helper_present", Value::Bool(report.helper_present)),
        ("keys", Value::Int(report.keys as i64)),
        (
            "max_reconstruction_error",
            Value::Float(report.max_reconstruction_error),
        ),
        (
            "notes",
            Value::Arr(report.notes.iter().map(|n| Value::Str(n.clone())).collect()),
        ),
        (
            "range",
            Value::obj(vec![
                ("end", Value::Int(report.range_end)),
                ("start", Value::Int(report.range_start)),
            ]),
        ),
        ("rig", Value::Str(report.rig.clone())),
    ])
}
