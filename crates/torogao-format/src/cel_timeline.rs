//! The `torogao-cel-timeline/1` format: sparse-key cel timing,
//! a camera track, and seconds-true sound clips.
//!
//! The specification of record is the format's entry in
//! `FORMATS.md`. This module owns the reader (a document
//! value lifted into the typed model, every malformed shape a
//! typed `TG-CEL-` refusal, nothing repaired), the timeline
//! operations (exposure insert/extend/shrink, camera key
//! split/merge — a refused operation mutates nothing), the
//! evaluator (hold coverage, eased camera state, sound
//! coverage), the per-frame compiler, and the freeze.
//!
//! The mechanisms are the cel-animation timing model the
//! estate adopted clean-room from the Pencil2D grill record
//! (hatch `grill-intake-20261229/pencil2d/GRILL.md` M1/M2/M4):
//! a keyframe is drawn once and held for its exposure length;
//! the camera is the one interpolated object (eased progress,
//! translation on a quadratic Bezier path through one control
//! point, rotation and scale lerped); a sound clip's truth is
//! its duration in seconds and its frame span is derived at
//! the project fps. No Pencil2D code, format, or easing table
//! was read or copied; the easings are the standard curves,
//! re-derived.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::error::{FormatResult, TorogaoError};
use crate::jsonfmt::to_d_json;
use crate::limits::{
    CEL_CLIP_SECONDS_MAX, CEL_CLIPS_PER_TRACK_MAX, CEL_FPS_MAX, CEL_KEYS_PER_TRACK_MAX,
    CEL_RANGE_FRAMES_MAX, CEL_TRACKS_MAX, INPUT_BYTES_MAX, NAME_BYTES_MAX,
};

/// The format stamp, matched at one site ([`parse_document`]).
pub const CEL_TIMELINE_FORMAT: &str = "torogao-cel-timeline/1";

/// Shorthand for a refusal in the cel-timeline vocabulary.
fn refuse<T>(code: &'static str, message: String) -> FormatResult<T> {
    Err(TorogaoError::new(code, message))
}

/// A name (document, track, payload) is legal when it is
/// present and within the crate's general name bound.
fn name_legal(name: &str) -> bool {
    !name.is_empty() && name.len() <= NAME_BYTES_MAX
}

/// An integer field: a JSON number that is an integer. A
/// float — even an integral one — is not an integer here
/// (the motion-clip format's float-frame rule, carried over).
fn as_frame(value: &Value) -> Option<i64> {
    value.as_i64()
}

/// A float field: any finite JSON number.
fn as_finite_f64(value: &Value) -> Option<f64> {
    value.as_f64().filter(|v| v.is_finite())
}

/// Round half up, for the non-negative quantities the sound
/// rules derive (a span in frames, a placement frame).
fn round_half_up(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

// ----------------------------------------------------------------
// Easing

/// The closed easing vocabulary. The curves are the standard
/// quadratic/cubic/sine families, re-derived; each maps
/// progress 0 to 0 and 1 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Easing {
    Linear,
    QuadIn,
    QuadOut,
    QuadInOut,
    CubicIn,
    CubicOut,
    CubicInOut,
    SineIn,
    SineOut,
    SineInOut,
}

impl Easing {
    /// The document name of the curve.
    pub fn name(self) -> &'static str {
        match self {
            Easing::Linear => "linear",
            Easing::QuadIn => "quad_in",
            Easing::QuadOut => "quad_out",
            Easing::QuadInOut => "quad_in_out",
            Easing::CubicIn => "cubic_in",
            Easing::CubicOut => "cubic_out",
            Easing::CubicInOut => "cubic_in_out",
            Easing::SineIn => "sine_in",
            Easing::SineOut => "sine_out",
            Easing::SineInOut => "sine_in_out",
        }
    }

    /// Parses a document name; an unknown name is `None`
    /// (the caller refuses with `TG-CEL-EASING`).
    pub fn from_name(name: &str) -> Option<Easing> {
        Some(match name {
            "linear" => Easing::Linear,
            "quad_in" => Easing::QuadIn,
            "quad_out" => Easing::QuadOut,
            "quad_in_out" => Easing::QuadInOut,
            "cubic_in" => Easing::CubicIn,
            "cubic_out" => Easing::CubicOut,
            "cubic_in_out" => Easing::CubicInOut,
            "sine_in" => Easing::SineIn,
            "sine_out" => Easing::SineOut,
            "sine_in_out" => Easing::SineInOut,
            _ => return None,
        })
    }

    /// Evaluates the curve at raw progress `t` in `0..=1`.
    /// The endpoints are exact by definition: the sine
    /// curves' floating-point forms land an ulp off 1.0 at
    /// `t = 1` (`1.0 - cos(pi/2)` is `0.9999999999999999`
    /// in f64), so both endpoints short-circuit.
    pub fn apply(self, t: f64) -> f64 {
        if t == 0.0 {
            return 0.0;
        }
        if t == 1.0 {
            return 1.0;
        }
        match self {
            Easing::Linear => t,
            Easing::QuadIn => t * t,
            Easing::QuadOut => 1.0 - (1.0 - t) * (1.0 - t),
            Easing::QuadInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    let u = -2.0 * t + 2.0;
                    1.0 - u * u / 2.0
                }
            }
            Easing::CubicIn => t * t * t,
            Easing::CubicOut => {
                let u = 1.0 - t;
                1.0 - u * u * u
            }
            Easing::CubicInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    let u = -2.0 * t + 2.0;
                    1.0 - u * u * u / 2.0
                }
            }
            Easing::SineIn => 1.0 - (t * std::f64::consts::FRAC_PI_2).cos(),
            Easing::SineOut => (t * std::f64::consts::FRAC_PI_2).sin(),
            Easing::SineInOut => (1.0 - (std::f64::consts::PI * t).cos()) / 2.0,
        }
    }
}

// ----------------------------------------------------------------
// Typed model

/// One sparse key on a hold track: `payload` shows on every
/// frame from `pos` through `pos + len - 1` (M1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldKey {
    pub pos: i64,
    pub len: i64,
    pub payload: String,
}

/// A sparse-key hold track. Keys are in strictly increasing
/// `pos` order; spans may overlap (coverage resolves to the
/// covering key with the greatest `pos`) and may leave gaps
/// (a gap frame shows nothing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldTrack {
    pub name: String,
    pub keys: Vec<HoldKey>,
}

/// One camera key (M2). The segment a key opens is governed
/// by the key's own `easing` and `path_ctrl`.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraKey {
    pub pos: i64,
    pub translate: [f64; 2],
    pub rotate: f64,
    pub scale: f64,
    pub easing: Easing,
    pub path_ctrl: Option<[f64; 2]>,
}

/// A camera track: the document's one interpolated object.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraTrack {
    pub name: String,
    pub keys: Vec<CameraKey>,
}

/// One sound clip (M4): placed at `start_frame`, its truth
/// is `duration_seconds`; the frame span is derived at the
/// document fps and re-derived on any fps change.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundClip {
    pub start_frame: i64,
    pub duration_seconds: f64,
}

/// A sound track: an unordered set of clips (coverage is a
/// set; document order is the clips' identity order).
#[derive(Debug, Clone, PartialEq)]
pub struct SoundTrack {
    pub name: String,
    pub clips: Vec<SoundClip>,
}

/// One track of a cel-timeline document.
#[derive(Debug, Clone, PartialEq)]
pub enum CelTrack {
    Hold(HoldTrack),
    Camera(CameraTrack),
    Sound(SoundTrack),
}

impl CelTrack {
    /// The track's name.
    pub fn name(&self) -> &str {
        match self {
            CelTrack::Hold(track) => &track.name,
            CelTrack::Camera(track) => &track.name,
            CelTrack::Sound(track) => &track.name,
        }
    }

    /// The track's kind stamp.
    pub fn kind(&self) -> &'static str {
        match self {
            CelTrack::Hold(_) => "hold",
            CelTrack::Camera(_) => "camera",
            CelTrack::Sound(_) => "sound",
        }
    }
}

/// A validated `torogao-cel-timeline/1` document.
#[derive(Debug, Clone, PartialEq)]
pub struct CelTimeline {
    pub name: String,
    pub fps: i64,
    pub range: (i64, i64),
    pub tracks: Vec<CelTrack>,
}

/// The census a validation reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CelReport {
    pub name: String,
    pub fps: i64,
    pub tracks: usize,
    pub hold_keys: usize,
    pub camera_keys: usize,
    pub sound_clips: usize,
    /// The freeze hash, when the document is frozen.
    pub freeze_sha256: Option<String>,
}

// ----------------------------------------------------------------
// Canonical form and freeze

/// The canonical byte form of a cel-timeline document: the
/// estate canonical JSON writer over the document with its
/// freeze block removed. The freeze hash covers exactly
/// these bytes.
pub fn canonical_bytes(doc: &Value) -> String {
    let mut stripped = doc.clone();
    if let Some(object) = stripped.as_object_mut() {
        object.remove("freeze");
    }
    to_d_json(&stripped)
}

/// The freeze hash of a document: lowercase hex SHA-256 of
/// its canonical bytes.
pub fn freeze_hash(doc: &Value) -> String {
    let digest = Sha256::digest(canonical_bytes(doc).as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// Freezes a working document: validates it, then returns
/// the document carrying a `freeze` block whose `sha256` is
/// the freeze hash. A document already frozen with a
/// reproducing hash is returned unchanged; a freeze block
/// whose hash does not reproduce refuses (`TG-CEL-FREEZE`).
pub fn freeze_document(doc: &Value) -> FormatResult<Value> {
    parse_document(doc)?;
    let mut frozen = doc.clone();
    let hash = freeze_hash(doc);
    if let Some(object) = frozen.as_object_mut() {
        object.insert(
            "freeze".to_string(),
            Value::Object({
                let mut block = Map::new();
                block.insert("sha256".to_string(), Value::String(hash));
                block
            }),
        );
    }
    Ok(frozen)
}

// ----------------------------------------------------------------
// Reading and validation

/// Validates a cel-timeline document from its bytes.
pub fn validate_bytes(bytes: &[u8]) -> FormatResult<CelReport> {
    if bytes.len() > INPUT_BYTES_MAX {
        return refuse(
            "TG-CEL-TOO-LARGE",
            format!(
                "document is {} bytes, over the {INPUT_BYTES_MAX} byte limit",
                bytes.len()
            ),
        );
    }
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        TorogaoError::new("TG-CEL-NOT-JSON", format!("document is not JSON: {error}"))
    })?;
    validate_document(&doc)
}

/// Validates an already-parsed document (see
/// [`validate_bytes`]).
pub fn validate_document(doc: &Value) -> FormatResult<CelReport> {
    let timeline = parse_document(doc)?;
    let mut report = CelReport {
        name: timeline.name.clone(),
        fps: timeline.fps,
        tracks: timeline.tracks.len(),
        hold_keys: 0,
        camera_keys: 0,
        sound_clips: 0,
        freeze_sha256: None,
    };
    for track in &timeline.tracks {
        match track {
            CelTrack::Hold(track) => report.hold_keys += track.keys.len(),
            CelTrack::Camera(track) => report.camera_keys += track.keys.len(),
            CelTrack::Sound(track) => report.sound_clips += track.clips.len(),
        }
    }
    if doc.get("freeze").is_some() {
        report.freeze_sha256 = Some(freeze_hash(doc));
    }
    Ok(report)
}

/// Lifts a document value into the typed model, running
/// every check in specification order and stopping at the
/// first failure. A document carrying a `freeze` block is
/// held to the frozen rule: the block's hash must reproduce.
pub fn parse_document(doc: &Value) -> FormatResult<CelTimeline> {
    let root = doc.as_object().ok_or_else(|| {
        TorogaoError::new("TG-CEL-NOT-OBJECT", "the document root is not an object")
    })?;

    // The format stamp: the one match site.
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == CEL_TIMELINE_FORMAT => {}
        Some(token) => {
            return refuse(
                "TG-CEL-FORMAT",
                format!("format stamp is {token:?}, not {CEL_TIMELINE_FORMAT:?}"),
            );
        }
        None => {
            return refuse(
                "TG-CEL-FORMAT",
                format!("format stamp is missing, not {CEL_TIMELINE_FORMAT:?}"),
            );
        }
    }

    let name = match root.get("name").and_then(Value::as_str) {
        Some(name) if name_legal(name) => name.to_string(),
        _ => {
            return refuse(
                "TG-CEL-NAME",
                format!("document name is missing, empty, or over {NAME_BYTES_MAX} bytes"),
            );
        }
    };

    let fps = match root.get("fps") {
        Some(value) => match as_frame(value) {
            Some(fps) if (1..=CEL_FPS_MAX).contains(&fps) => fps,
            _ => {
                return refuse(
                    "TG-CEL-FPS",
                    format!("fps must be an integer in 1..={CEL_FPS_MAX}"),
                );
            }
        },
        None => return refuse("TG-CEL-FPS", "fps is missing".to_string()),
    };

    let range = parse_range(root.get("range"))?;

    let tracks_value = match root.get("tracks").and_then(Value::as_array) {
        Some(tracks) => tracks,
        None => {
            return refuse(
                "TG-CEL-SHAPE",
                "tracks is missing or not an array".to_string(),
            );
        }
    };
    if tracks_value.len() > CEL_TRACKS_MAX {
        return refuse(
            "TG-CEL-TRACKS",
            format!(
                "document carries {} tracks, over the {CEL_TRACKS_MAX} track limit",
                tracks_value.len()
            ),
        );
    }
    let mut tracks: Vec<CelTrack> = Vec::with_capacity(tracks_value.len());
    for value in tracks_value {
        let track = parse_track(value, range, fps)?;
        if tracks.iter().any(|carried| carried.name() == track.name()) {
            return refuse(
                "TG-CEL-TRACKS",
                format!("track name {:?} is carried twice", track.name()),
            );
        }
        tracks.push(track);
    }

    // The freeze block: when present, its hash must
    // reproduce over the document without it.
    if let Some(freeze) = root.get("freeze") {
        let recorded = freeze
            .as_object()
            .and_then(|block| block.get("sha256"))
            .and_then(Value::as_str);
        match recorded {
            Some(hash) if hash == freeze_hash(doc) => {}
            _ => {
                return refuse(
                    "TG-CEL-FREEZE",
                    "the freeze block's sha256 does not reproduce over the document".to_string(),
                );
            }
        }
    }

    Ok(CelTimeline {
        name,
        fps,
        range,
        tracks,
    })
}

fn parse_range(value: Option<&Value>) -> FormatResult<(i64, i64)> {
    let object = match value.and_then(Value::as_object) {
        Some(object) => object,
        None => {
            return refuse(
                "TG-CEL-RANGE",
                "range is missing or not an object".to_string(),
            );
        }
    };
    let start = match object.get("start") {
        Some(value) => match as_frame(value) {
            Some(frame) => frame,
            None => {
                return refuse(
                    "TG-CEL-FLOAT-FRAME",
                    "range start is not an integer frame".to_string(),
                );
            }
        },
        None => return refuse("TG-CEL-RANGE", "range start is missing".to_string()),
    };
    let end = match object.get("end") {
        Some(value) => match as_frame(value) {
            Some(frame) => frame,
            None => {
                return refuse(
                    "TG-CEL-FLOAT-FRAME",
                    "range end is not an integer frame".to_string(),
                );
            }
        },
        None => return refuse("TG-CEL-RANGE", "range end is missing".to_string()),
    };
    if start < 0 || end < start || end - start > CEL_RANGE_FRAMES_MAX {
        return refuse(
            "TG-CEL-RANGE",
            format!(
                "range {start}..={end} is inverted, negative, or spans over {CEL_RANGE_FRAMES_MAX} frames"
            ),
        );
    }
    Ok((start, end))
}

fn track_name(value: &Map<String, Value>) -> FormatResult<String> {
    match value.get("name").and_then(Value::as_str) {
        Some(name) if name_legal(name) => Ok(name.to_string()),
        _ => refuse(
            "TG-CEL-NAME",
            format!("a track name is missing, empty, or over {NAME_BYTES_MAX} bytes"),
        ),
    }
}

fn parse_track(value: &Value, range: (i64, i64), fps: i64) -> FormatResult<CelTrack> {
    let object = match value.as_object() {
        Some(object) => object,
        None => {
            return refuse("TG-CEL-SHAPE", "a track is not an object".to_string());
        }
    };
    let name = track_name(object)?;
    match object.get("kind").and_then(Value::as_str) {
        Some("hold") => Ok(CelTrack::Hold(parse_hold_track(object, name, range)?)),
        Some("camera") => Ok(CelTrack::Camera(parse_camera_track(object, name, range)?)),
        Some("sound") => Ok(CelTrack::Sound(parse_sound_track(
            object, name, range, fps,
        )?)),
        Some(kind) => refuse(
            "TG-CEL-SHAPE",
            format!("track {name:?} has unknown kind {kind:?}"),
        ),
        None => refuse("TG-CEL-SHAPE", format!("track {name:?} carries no kind")),
    }
}

fn parse_hold_track(
    object: &Map<String, Value>,
    name: String,
    range: (i64, i64),
) -> FormatResult<HoldTrack> {
    let keys_value = match object.get("keys").and_then(Value::as_array) {
        Some(keys) => keys,
        None => {
            return refuse(
                "TG-CEL-SHAPE",
                format!("hold track {name:?} keys is missing or not an array"),
            );
        }
    };
    if keys_value.len() > CEL_KEYS_PER_TRACK_MAX {
        return refuse(
            "TG-CEL-KEYS",
            format!(
                "hold track {name:?} carries {} keys, over the {CEL_KEYS_PER_TRACK_MAX} key limit",
                keys_value.len()
            ),
        );
    }
    let mut keys = Vec::with_capacity(keys_value.len());
    let mut previous_pos: Option<i64> = None;
    for value in keys_value {
        let key_object = match value.as_object() {
            Some(object) => object,
            None => {
                return refuse(
                    "TG-CEL-SHAPE",
                    format!("hold track {name:?} carries a key that is not an object"),
                );
            }
        };
        let pos = match key_object.get("pos") {
            Some(value) => match as_frame(value) {
                Some(frame) => frame,
                None => {
                    return refuse(
                        "TG-CEL-FLOAT-FRAME",
                        format!(
                            "hold track {name:?} carries a key whose pos is not an integer frame"
                        ),
                    );
                }
            },
            None => {
                return refuse(
                    "TG-CEL-KEYS",
                    format!("hold track {name:?} carries a key with no pos"),
                );
            }
        };
        let len = match key_object.get("len") {
            Some(value) => match as_frame(value) {
                Some(len) => len,
                None => {
                    return refuse(
                        "TG-CEL-FLOAT-FRAME",
                        format!("hold track {name:?} carries a key whose len is not an integer"),
                    );
                }
            },
            None => {
                return refuse(
                    "TG-CEL-KEYS",
                    format!("hold track {name:?} carries a key with no len"),
                );
            }
        };
        let payload = match key_object.get("payload").and_then(Value::as_str) {
            Some(payload) if name_legal(payload) => payload.to_string(),
            _ => {
                return refuse(
                    "TG-CEL-NAME",
                    format!(
                        "hold track {name:?} carries a key whose payload is missing, empty, or over {NAME_BYTES_MAX} bytes"
                    ),
                );
            }
        };
        if len < 1 {
            return refuse(
                "TG-CEL-KEYS",
                format!("hold track {name:?} key at {pos} has exposure length {len}, under 1"),
            );
        }
        // The span comparison is ordered so no intermediate
        // can overflow: `pos` is inside the range before
        // `range.1 - pos` is formed, and `len` is at least 1
        // (checked above) before `len - 1` is formed.
        if pos < range.0 || pos > range.1 || len - 1 > range.1 - pos {
            return refuse(
                "TG-CEL-KEYS",
                format!(
                    "hold track {name:?} key at {pos} with length {len} leaves the range {}..={}",
                    range.0, range.1
                ),
            );
        }
        if let Some(previous) = previous_pos {
            if pos <= previous {
                return refuse(
                    "TG-CEL-KEYS",
                    format!(
                        "hold track {name:?} keys are not in strictly increasing pos order at {pos}"
                    ),
                );
            }
        }
        previous_pos = Some(pos);
        keys.push(HoldKey { pos, len, payload });
    }
    Ok(HoldTrack { name, keys })
}

fn parse_point(value: Option<&Value>, what: &str, track: &str) -> FormatResult<[f64; 2]> {
    let items = match value.and_then(Value::as_array) {
        Some(items) if items.len() == 2 => items,
        _ => {
            return refuse(
                "TG-CEL-CAMERA",
                format!("camera track {track:?} {what} is missing or not a two-component array"),
            );
        }
    };
    let mut point = [0.0; 2];
    for (index, item) in items.iter().enumerate() {
        match as_finite_f64(item) {
            Some(component) => point[index] = component,
            None => {
                return refuse(
                    "TG-CEL-CAMERA",
                    format!("camera track {track:?} {what} carries a non-finite component"),
                );
            }
        }
    }
    Ok(point)
}

fn parse_camera_track(
    object: &Map<String, Value>,
    name: String,
    range: (i64, i64),
) -> FormatResult<CameraTrack> {
    let keys_value = match object.get("keys").and_then(Value::as_array) {
        Some(keys) => keys,
        None => {
            return refuse(
                "TG-CEL-SHAPE",
                format!("camera track {name:?} keys is missing or not an array"),
            );
        }
    };
    if keys_value.is_empty() {
        return refuse(
            "TG-CEL-CAMERA",
            format!("camera track {name:?} carries no keys"),
        );
    }
    if keys_value.len() > CEL_KEYS_PER_TRACK_MAX {
        return refuse(
            "TG-CEL-KEYS",
            format!(
                "camera track {name:?} carries {} keys, over the {CEL_KEYS_PER_TRACK_MAX} key limit",
                keys_value.len()
            ),
        );
    }
    let mut keys = Vec::with_capacity(keys_value.len());
    let mut previous_pos: Option<i64> = None;
    for value in keys_value {
        let key_object = match value.as_object() {
            Some(object) => object,
            None => {
                return refuse(
                    "TG-CEL-SHAPE",
                    format!("camera track {name:?} carries a key that is not an object"),
                );
            }
        };
        let pos = match key_object.get("pos") {
            Some(value) => match as_frame(value) {
                Some(frame) => frame,
                None => {
                    return refuse(
                        "TG-CEL-FLOAT-FRAME",
                        format!(
                            "camera track {name:?} carries a key whose pos is not an integer frame"
                        ),
                    );
                }
            },
            None => {
                return refuse(
                    "TG-CEL-KEYS",
                    format!("camera track {name:?} carries a key with no pos"),
                );
            }
        };
        if pos < range.0 || pos > range.1 {
            return refuse(
                "TG-CEL-KEYS",
                format!(
                    "camera track {name:?} key at {pos} leaves the range {}..={}",
                    range.0, range.1
                ),
            );
        }
        if let Some(previous) = previous_pos {
            if pos <= previous {
                return refuse(
                    "TG-CEL-KEYS",
                    format!(
                        "camera track {name:?} keys are not in strictly increasing pos order at {pos}"
                    ),
                );
            }
        }
        previous_pos = Some(pos);
        let translate = parse_point(key_object.get("translate"), "translate", &name)?;
        let rotate = match key_object.get("rotate") {
            Some(value) => match as_finite_f64(value) {
                Some(rotate) => rotate,
                None => {
                    return refuse(
                        "TG-CEL-CAMERA",
                        format!("camera track {name:?} key at {pos} has a non-finite rotate"),
                    );
                }
            },
            None => {
                return refuse(
                    "TG-CEL-CAMERA",
                    format!("camera track {name:?} key at {pos} carries no rotate"),
                );
            }
        };
        let scale = match key_object.get("scale") {
            Some(value) => match as_finite_f64(value) {
                Some(scale) if scale > 0.0 => scale,
                _ => {
                    return refuse(
                        "TG-CEL-CAMERA",
                        format!(
                            "camera track {name:?} key at {pos} has a non-finite or non-positive scale"
                        ),
                    );
                }
            },
            None => {
                return refuse(
                    "TG-CEL-CAMERA",
                    format!("camera track {name:?} key at {pos} carries no scale"),
                );
            }
        };
        let easing = match key_object.get("easing").and_then(Value::as_str) {
            Some(name_value) => match Easing::from_name(name_value) {
                Some(easing) => easing,
                None => {
                    return refuse(
                        "TG-CEL-EASING",
                        format!(
                            "camera track {name:?} key at {pos} names unknown easing {name_value:?}"
                        ),
                    );
                }
            },
            None => {
                return refuse(
                    "TG-CEL-EASING",
                    format!("camera track {name:?} key at {pos} carries no easing"),
                );
            }
        };
        let path_ctrl = match key_object.get("path_ctrl") {
            Some(value) if !value.is_null() => Some(parse_point(Some(value), "path_ctrl", &name)?),
            _ => None,
        };
        keys.push(CameraKey {
            pos,
            translate,
            rotate,
            scale,
            easing,
            path_ctrl,
        });
    }
    Ok(CameraTrack { name, keys })
}

fn parse_sound_track(
    object: &Map<String, Value>,
    name: String,
    range: (i64, i64),
    fps: i64,
) -> FormatResult<SoundTrack> {
    let clips_value = match object.get("clips").and_then(Value::as_array) {
        Some(clips) => clips,
        None => {
            return refuse(
                "TG-CEL-SHAPE",
                format!("sound track {name:?} clips is missing or not an array"),
            );
        }
    };
    if clips_value.len() > CEL_CLIPS_PER_TRACK_MAX {
        return refuse(
            "TG-CEL-SOUND",
            format!(
                "sound track {name:?} carries {} clips, over the {CEL_CLIPS_PER_TRACK_MAX} clip limit",
                clips_value.len()
            ),
        );
    }
    let mut clips = Vec::with_capacity(clips_value.len());
    for value in clips_value {
        let clip_object = match value.as_object() {
            Some(object) => object,
            None => {
                return refuse(
                    "TG-CEL-SHAPE",
                    format!("sound track {name:?} carries a clip that is not an object"),
                );
            }
        };
        let start_frame = match clip_object.get("start_frame") {
            Some(value) => match as_frame(value) {
                Some(frame) => frame,
                None => {
                    return refuse(
                        "TG-CEL-FLOAT-FRAME",
                        format!(
                            "sound track {name:?} carries a clip whose start_frame is not an integer frame"
                        ),
                    );
                }
            },
            None => {
                return refuse(
                    "TG-CEL-SOUND",
                    format!("sound track {name:?} carries a clip with no start_frame"),
                );
            }
        };
        if start_frame < range.0 || start_frame > range.1 {
            return refuse(
                "TG-CEL-SOUND",
                format!(
                    "sound track {name:?} clip at frame {start_frame} leaves the range {}..={}",
                    range.0, range.1
                ),
            );
        }
        let duration_seconds = match clip_object.get("duration_seconds") {
            Some(value) => match as_finite_f64(value) {
                Some(seconds) if seconds > 0.0 && seconds <= CEL_CLIP_SECONDS_MAX => seconds,
                _ => {
                    return refuse(
                        "TG-CEL-SOUND",
                        format!(
                            "sound track {name:?} clip at frame {start_frame} has a duration outside (0, {CEL_CLIP_SECONDS_MAX}] seconds"
                        ),
                    );
                }
            },
            None => {
                return refuse(
                    "TG-CEL-SOUND",
                    format!("sound track {name:?} carries a clip with no duration_seconds"),
                );
            }
        };
        if sound_len_frames(duration_seconds, fps) < 1 {
            return refuse(
                "TG-CEL-SOUND",
                format!(
                    "sound track {name:?} clip at frame {start_frame} spans no frame at {fps} fps"
                ),
            );
        }
        clips.push(SoundClip {
            start_frame,
            duration_seconds,
        });
    }
    Ok(SoundTrack { name, clips })
}

// ----------------------------------------------------------------
// Evaluation (M1 coverage, M2 camera, M4 spans)

/// The key covering `frame`: among keys whose span
/// `pos..=pos + len - 1` covers the frame, the one with the
/// greatest `pos`; `None` when the frame falls in a gap.
pub fn key_covering<'a>(track: &'a HoldTrack, frame: i64) -> Option<&'a HoldKey> {
    let mut covering: Option<&HoldKey> = None;
    for key in &track.keys {
        if key.pos > frame {
            break;
        }
        if frame <= key.pos + key.len - 1 {
            covering = Some(key);
        }
    }
    covering
}

/// The greatest key position strictly before `frame`.
pub fn prev_key_pos(track: &HoldTrack, frame: i64) -> Option<i64> {
    track
        .keys
        .iter()
        .map(|key| key.pos)
        .filter(|pos| *pos < frame)
        .last()
}

/// The smallest key position strictly after `frame`.
pub fn next_key_pos(track: &HoldTrack, frame: i64) -> Option<i64> {
    track
        .keys
        .iter()
        .map(|key| key.pos)
        .find(|pos| *pos > frame)
}

/// The span a sound clip derives at `fps`: its length in
/// frames, `round_half_up(duration_seconds * fps)`. Nothing
/// per clip is stored against an fps, so re-derivation at a
/// new fps is exact and returning to an old fps reproduces
/// the old span with no drift.
pub fn sound_len_frames(duration_seconds: f64, fps: i64) -> i64 {
    round_half_up(duration_seconds * fps as f64)
}

/// Whether a sound clip covers `frame` at `fps`.
pub fn sound_covers(clip: &SoundClip, fps: i64, frame: i64) -> bool {
    frame >= clip.start_frame
        && frame < clip.start_frame + sound_len_frames(clip.duration_seconds, fps)
}

/// The evaluated camera state at a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraState {
    pub translate: [f64; 2],
    pub rotate: f64,
    pub scale: f64,
}

fn key_state(key: &CameraKey) -> CameraState {
    CameraState {
        translate: key.translate,
        rotate: key.rotate,
        scale: key.scale,
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn lerp_point(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t)]
}

fn quad_bezier(p0: [f64; 2], ctrl: [f64; 2], p1: [f64; 2], t: f64) -> [f64; 2] {
    let u = 1.0 - t;
    [
        u * u * p0[0] + 2.0 * u * t * ctrl[0] + t * t * p1[0],
        u * u * p0[1] + 2.0 * u * t * ctrl[1] + t * t * p1[1],
    ]
}

/// The control point a segment resolves to: the left key's
/// `path_ctrl` when set, else the centred default — the
/// midpoint of the segment's endpoints.
fn resolved_ctrl(a: &CameraKey, b: &CameraKey) -> [f64; 2] {
    a.path_ctrl.unwrap_or([
        (a.translate[0] + b.translate[0]) / 2.0,
        (a.translate[1] + b.translate[1]) / 2.0,
    ])
}

/// Evaluates the camera track at `frame`. Outside the keyed
/// span the end values hold; inside a segment, progress runs
/// through the segment-start key's easing, translation
/// follows the quadratic Bezier through the resolved control
/// point at the eased progress, and rotation and scale are
/// lerped at the eased progress.
///
/// Precondition: the track carries at least one key, as
/// every document [`parse_document`] accepts guarantees
/// (an empty camera track refuses at parse).
pub fn camera_eval(track: &CameraTrack, frame: i64) -> CameraState {
    debug_assert!(
        !track.keys.is_empty(),
        "camera_eval requires a non-empty camera track"
    );
    let first = &track.keys[0];
    let last = &track.keys[track.keys.len() - 1];
    if frame <= first.pos {
        return key_state(first);
    }
    if frame >= last.pos {
        return key_state(last);
    }
    for pair in track.keys.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if frame == b.pos {
            return key_state(b);
        }
        if frame > a.pos && frame < b.pos {
            let raw = (frame - a.pos) as f64 / (b.pos - a.pos) as f64;
            let t = a.easing.apply(raw);
            return CameraState {
                translate: quad_bezier(a.translate, resolved_ctrl(a, b), b.translate, t),
                rotate: lerp(a.rotate, b.rotate, t),
                scale: lerp(a.scale, b.scale, t),
            };
        }
    }
    key_state(last)
}

// ----------------------------------------------------------------
// Serialisation

/// The document value of a validated timeline (the freeze
/// block is not carried; see [`freeze_document`]).
pub fn to_document(timeline: &CelTimeline) -> Value {
    let mut root = Map::new();
    root.insert(
        "format".to_string(),
        Value::String(CEL_TIMELINE_FORMAT.to_string()),
    );
    root.insert("name".to_string(), Value::String(timeline.name.clone()));
    root.insert("fps".to_string(), Value::from(timeline.fps));
    let mut range = Map::new();
    range.insert("start".to_string(), Value::from(timeline.range.0));
    range.insert("end".to_string(), Value::from(timeline.range.1));
    root.insert("range".to_string(), Value::Object(range));
    let mut tracks = Vec::with_capacity(timeline.tracks.len());
    for track in &timeline.tracks {
        tracks.push(track_to_value(track));
    }
    root.insert("tracks".to_string(), Value::Array(tracks));
    Value::Object(root)
}

fn track_to_value(track: &CelTrack) -> Value {
    let mut object = Map::new();
    object.insert("name".to_string(), Value::String(track.name().to_string()));
    object.insert("kind".to_string(), Value::String(track.kind().to_string()));
    match track {
        CelTrack::Hold(track) => {
            let keys = track
                .keys
                .iter()
                .map(|key| {
                    let mut key_object = Map::new();
                    key_object.insert("pos".to_string(), Value::from(key.pos));
                    key_object.insert("len".to_string(), Value::from(key.len));
                    key_object.insert("payload".to_string(), Value::String(key.payload.clone()));
                    Value::Object(key_object)
                })
                .collect();
            object.insert("keys".to_string(), Value::Array(keys));
        }
        CelTrack::Camera(track) => {
            let keys = track
                .keys
                .iter()
                .map(|key| {
                    let mut key_object = Map::new();
                    key_object.insert("pos".to_string(), Value::from(key.pos));
                    key_object.insert(
                        "translate".to_string(),
                        Value::Array(vec![
                            Value::from(key.translate[0]),
                            Value::from(key.translate[1]),
                        ]),
                    );
                    key_object.insert("rotate".to_string(), Value::from(key.rotate));
                    key_object.insert("scale".to_string(), Value::from(key.scale));
                    key_object.insert(
                        "easing".to_string(),
                        Value::String(key.easing.name().to_string()),
                    );
                    if let Some(ctrl) = key.path_ctrl {
                        key_object.insert(
                            "path_ctrl".to_string(),
                            Value::Array(vec![Value::from(ctrl[0]), Value::from(ctrl[1])]),
                        );
                    }
                    Value::Object(key_object)
                })
                .collect();
            object.insert("keys".to_string(), Value::Array(keys));
        }
        CelTrack::Sound(track) => {
            let clips = track
                .clips
                .iter()
                .map(|clip| {
                    let mut clip_object = Map::new();
                    clip_object.insert("start_frame".to_string(), Value::from(clip.start_frame));
                    clip_object.insert(
                        "duration_seconds".to_string(),
                        Value::from(clip.duration_seconds),
                    );
                    Value::Object(clip_object)
                })
                .collect();
            object.insert("clips".to_string(), Value::Array(clips));
        }
    }
    Value::Object(object)
}

// ----------------------------------------------------------------
// Operations. Every operation runs against a clone and
// commits only when the result re-validates, so a refused
// operation mutates nothing.

/// Frame arithmetic for the operations: a caller-supplied
/// count is an unbounded `i64`, so every shift is checked —
/// an overflowing shift is a `TG-CEL-OP` refusal, never a
/// wrap or a panic.
fn shifted(value: i64, delta: i64) -> FormatResult<i64> {
    value.checked_add(delta).ok_or_else(|| {
        TorogaoError::new(
            "TG-CEL-OP",
            "the operation overflows the frame space".to_string(),
        )
    })
}

impl CelTimeline {
    fn find_hold_mut(&mut self, track: &str) -> FormatResult<&mut HoldTrack> {
        for candidate in &mut self.tracks {
            if let CelTrack::Hold(hold) = candidate {
                if hold.name == track {
                    return Ok(hold);
                }
            }
        }
        refuse("TG-CEL-OP", format!("no hold track named {track:?}"))
    }

    fn find_camera_mut(&mut self, track: &str) -> FormatResult<&mut CameraTrack> {
        for candidate in &mut self.tracks {
            if let CelTrack::Camera(camera) = candidate {
                if camera.name == track {
                    return Ok(camera);
                }
            }
        }
        refuse("TG-CEL-OP", format!("no camera track named {track:?}"))
    }

    fn find_sound_mut(&mut self, track: &str) -> FormatResult<&mut SoundTrack> {
        for candidate in &mut self.tracks {
            if let CelTrack::Sound(sound) = candidate {
                if sound.name == track {
                    return Ok(sound);
                }
            }
        }
        refuse("TG-CEL-OP", format!("no sound track named {track:?}"))
    }

    fn commit(&mut self, next: CelTimeline) -> FormatResult<()> {
        // The result must re-validate as a document; only
        // then does it replace the current state.
        parse_document(&to_document(&next))?;
        *self = next;
        Ok(())
    }

    /// M1 exposure insert: the key covering `frame` grows by
    /// `count` frames and every later key shifts by `count`.
    /// A frame in a gap refuses — there is no key to grow.
    pub fn insert_exposure(&mut self, track: &str, frame: i64, count: i64) -> FormatResult<()> {
        if count < 1 {
            return refuse(
                "TG-CEL-OP",
                format!("exposure insert count {count} is under 1"),
            );
        }
        let mut next = self.clone();
        let hold = next.find_hold_mut(track)?;
        let covering = key_covering(hold, frame).map(|key| key.pos);
        let covering = match covering {
            Some(pos) => pos,
            None => {
                return refuse(
                    "TG-CEL-OP",
                    format!("no key on track {track:?} covers frame {frame} to grow"),
                );
            }
        };
        for key in &mut hold.keys {
            if key.pos == covering {
                key.len = shifted(key.len, count)?;
            } else if key.pos > frame {
                key.pos = shifted(key.pos, count)?;
            }
        }
        self.commit(next)
    }

    /// M1 exposure extend: the key at `pos` grows by `count`
    /// frames and every later key shifts by `count`.
    pub fn extend_key(&mut self, track: &str, pos: i64, count: i64) -> FormatResult<()> {
        if count < 1 {
            return refuse(
                "TG-CEL-OP",
                format!("exposure extend count {count} is under 1"),
            );
        }
        let mut next = self.clone();
        let hold = next.find_hold_mut(track)?;
        if !hold.keys.iter().any(|key| key.pos == pos) {
            return refuse(
                "TG-CEL-OP",
                format!("no key at {pos} on track {track:?} to extend"),
            );
        }
        for key in &mut hold.keys {
            if key.pos == pos {
                key.len = shifted(key.len, count)?;
            } else if key.pos > pos {
                key.pos = shifted(key.pos, count)?;
            }
        }
        self.commit(next)
    }

    /// M1 exposure shrink: the key at `pos` shrinks by
    /// `count` frames and every later key shifts back by
    /// `count`. A shrink that would take the key under
    /// length 1 refuses (it is never clamped).
    pub fn shrink_key(&mut self, track: &str, pos: i64, count: i64) -> FormatResult<()> {
        if count < 1 {
            return refuse(
                "TG-CEL-OP",
                format!("exposure shrink count {count} is under 1"),
            );
        }
        let mut next = self.clone();
        let hold = next.find_hold_mut(track)?;
        let current = hold
            .keys
            .iter()
            .find(|key| key.pos == pos)
            .map(|key| key.len);
        let current = match current {
            Some(len) => len,
            None => {
                return refuse(
                    "TG-CEL-OP",
                    format!("no key at {pos} on track {track:?} to shrink"),
                );
            }
        };
        if count >= current {
            return refuse(
                "TG-CEL-OP",
                format!(
                    "shrinking the key at {pos} on track {track:?} by {count} would take it under length 1"
                ),
            );
        }
        for key in &mut hold.keys {
            if key.pos == pos {
                key.len = shifted(key.len, -count)?;
            } else if key.pos > pos {
                key.pos = shifted(key.pos, -count)?;
            }
        }
        self.commit(next)
    }

    /// M2 camera key insert: splits the segment containing
    /// `frame`. The inserted key carries the evaluated state
    /// at the frame; the split is by de Casteljau at the
    /// eased progress: the left key's control point becomes
    /// the left sub-segment's, the inserted key carries the
    /// right sub-segment's. For a linear segment the
    /// resolved path is reproduced exactly; for an eased
    /// segment the split preserves the curve geometry and
    /// the inserted key's state, and the sub-segments then
    /// re-apply the easing over their own spans, so the
    /// timing curve of an eased segment is the new
    /// document's own. A frame on an existing key, or
    /// outside every segment, refuses.
    pub fn insert_camera_key(&mut self, track: &str, frame: i64) -> FormatResult<()> {
        let mut next = self.clone();
        let camera = next.find_camera_mut(track)?;
        if camera.keys.iter().any(|key| key.pos == frame) {
            return refuse(
                "TG-CEL-OP",
                format!("a camera key already stands at {frame} on track {track:?}"),
            );
        }
        let segment = camera
            .keys
            .windows(2)
            .position(|pair| frame > pair[0].pos && frame < pair[1].pos);
        let index = match segment {
            Some(index) => index,
            None => {
                return refuse(
                    "TG-CEL-OP",
                    format!("frame {frame} is inside no camera segment on track {track:?}"),
                );
            }
        };
        let a = camera.keys[index].clone();
        let b = camera.keys[index + 1].clone();
        let raw = (frame - a.pos) as f64 / (b.pos - a.pos) as f64;
        let t = a.easing.apply(raw);
        let ctrl = resolved_ctrl(&a, &b);
        let left_ctrl = lerp_point(a.translate, ctrl, t);
        let right_ctrl = lerp_point(ctrl, b.translate, t);
        let state = camera_eval(camera, frame);
        camera.keys[index].path_ctrl = Some(left_ctrl);
        camera.keys.insert(
            index + 1,
            CameraKey {
                pos: frame,
                translate: state.translate,
                rotate: state.rotate,
                scale: state.scale,
                easing: a.easing,
                path_ctrl: Some(right_ctrl),
            },
        );
        self.commit(next)
    }

    /// M2 camera key delete: removes the key at `pos`. When
    /// the key stands between two segments, the surviving
    /// left key's control point becomes the midpoint of the
    /// two segments' resolved control points, so the merged
    /// segment keeps the path's intent. Deleting a track's
    /// only key refuses.
    pub fn delete_camera_key(&mut self, track: &str, pos: i64) -> FormatResult<()> {
        let mut next = self.clone();
        let camera = next.find_camera_mut(track)?;
        let index = camera.keys.iter().position(|key| key.pos == pos);
        let index = match index {
            Some(index) => index,
            None => {
                return refuse(
                    "TG-CEL-OP",
                    format!("no camera key at {pos} on track {track:?} to delete"),
                );
            }
        };
        if camera.keys.len() == 1 {
            return refuse(
                "TG-CEL-OP",
                format!("track {track:?} would be left with no camera key"),
            );
        }
        if index > 0 && index + 1 < camera.keys.len() {
            let left_ctrl = resolved_ctrl(&camera.keys[index - 1], &camera.keys[index]);
            let right_ctrl = resolved_ctrl(&camera.keys[index], &camera.keys[index + 1]);
            let merged = [
                (left_ctrl[0] + right_ctrl[0]) / 2.0,
                (left_ctrl[1] + right_ctrl[1]) / 2.0,
            ];
            camera.keys[index - 1].path_ctrl = Some(merged);
        }
        camera.keys.remove(index);
        self.commit(next)
    }

    /// M4: changes the project fps. Nothing per clip is
    /// stored against the old fps, so every span re-derives
    /// at the new one; a change under which a clip would
    /// span no frame refuses and the fps stands unchanged.
    pub fn set_fps(&mut self, fps: i64) -> FormatResult<()> {
        if !(1..=CEL_FPS_MAX).contains(&fps) {
            return refuse(
                "TG-CEL-FPS",
                format!("fps must be an integer in 1..={CEL_FPS_MAX}"),
            );
        }
        let mut next = self.clone();
        next.fps = fps;
        self.commit(next)
    }

    /// M4 placement: places a clip of `duration_seconds` at
    /// `at_seconds` under the current fps and returns the
    /// frame it anchored to. Placement is frame-anchored
    /// once placed: a later fps change re-derives the span
    /// but never moves the start frame.
    pub fn place_clip_at_seconds(
        &mut self,
        track: &str,
        at_seconds: f64,
        duration_seconds: f64,
    ) -> FormatResult<i64> {
        if !at_seconds.is_finite() || at_seconds < 0.0 || at_seconds > CEL_CLIP_SECONDS_MAX {
            return refuse(
                "TG-CEL-OP",
                format!(
                    "placement time {at_seconds} is outside [0, {CEL_CLIP_SECONDS_MAX}] seconds"
                ),
            );
        }
        if !duration_seconds.is_finite()
            || duration_seconds <= 0.0
            || duration_seconds > CEL_CLIP_SECONDS_MAX
        {
            return refuse(
                "TG-CEL-OP",
                format!(
                    "clip duration {duration_seconds} is outside (0, {CEL_CLIP_SECONDS_MAX}] seconds"
                ),
            );
        }
        let start_frame = round_half_up(at_seconds * self.fps as f64);
        let mut next = self.clone();
        let sound = next.find_sound_mut(track)?;
        sound.clips.push(SoundClip {
            start_frame,
            duration_seconds,
        });
        self.commit(next)?;
        Ok(start_frame)
    }
}

// ----------------------------------------------------------------
// Compilation: the per-frame state the timeline compiler
// emits. Pure in the document, so two renders of one
// document are byte-identical.

/// Evaluates one frame of the document: each track's state
/// at the frame, in document order.
pub fn render_frame(timeline: &CelTimeline, frame: i64) -> Value {
    let mut tracks = Vec::with_capacity(timeline.tracks.len());
    for track in &timeline.tracks {
        let mut entry = Map::new();
        entry.insert("track".to_string(), Value::String(track.name().to_string()));
        entry.insert("kind".to_string(), Value::String(track.kind().to_string()));
        match track {
            CelTrack::Hold(hold) => {
                let payload = match key_covering(hold, frame) {
                    Some(key) => Value::String(key.payload.clone()),
                    None => Value::Null,
                };
                entry.insert("payload".to_string(), payload);
            }
            CelTrack::Camera(camera) => {
                let state = camera_eval(camera, frame);
                entry.insert(
                    "translate".to_string(),
                    Value::Array(vec![
                        Value::from(state.translate[0]),
                        Value::from(state.translate[1]),
                    ]),
                );
                entry.insert("rotate".to_string(), Value::from(state.rotate));
                entry.insert("scale".to_string(), Value::from(state.scale));
            }
            CelTrack::Sound(sound) => {
                let active: Vec<Value> = sound
                    .clips
                    .iter()
                    .enumerate()
                    .filter(|(_, clip)| sound_covers(clip, timeline.fps, frame))
                    .map(|(index, _)| Value::from(index as u64))
                    .collect();
                entry.insert("clips".to_string(), Value::Array(active));
            }
        }
        tracks.push(Value::Object(entry));
    }
    let mut state = Map::new();
    state.insert("frame".to_string(), Value::from(frame));
    state.insert("tracks".to_string(), Value::Array(tracks));
    Value::Object(state)
}

/// Renders the whole range: the canonical bytes of the
/// per-frame states, in frame order.
pub fn render_bytes(timeline: &CelTimeline) -> String {
    let frames: Vec<Value> = (timeline.range.0..=timeline.range.1)
        .map(|frame| render_frame(timeline, frame))
        .collect();
    to_d_json(&Value::Array(frames))
}

// ----------------------------------------------------------------
// Tests. The validation half pins the adopted mechanisms'
// hand-computed acceptance tables (the same tables the
// lumen sibling leg gated against); the adversarial half
// probes the refusal paths.

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The shared fixture: a hold track with a gap, a camera
    /// segment with an explicit control point, and a 1.5 s
    /// sound clip at frame 10 — the fixture the acceptance
    /// tables are computed over.
    fn fixture() -> CelTimeline {
        parse_document(&json!({
            "format": "torogao-cel-timeline/1",
            "name": "fixture",
            "fps": 24,
            "range": {"start": 0, "end": 95},
            "tracks": [
                {"name": "cel", "kind": "hold", "keys": [
                    {"pos": 0, "len": 4, "payload": "cel-a"},
                    {"pos": 8, "len": 4, "payload": "cel-c"}
                ]},
                {"name": "cam", "kind": "camera", "keys": [
                    {"pos": 0, "translate": [0.0, 0.0], "rotate": 0.0, "scale": 1.0,
                     "easing": "linear", "path_ctrl": [0.0, 100.0]},
                    {"pos": 4, "translate": [100.0, 0.0], "rotate": 90.0, "scale": 2.0,
                     "easing": "linear"}
                ]},
                {"name": "bgm", "kind": "sound", "clips": [
                    {"start_frame": 10, "duration_seconds": 1.5}
                ]}
            ]
        }))
        .expect("the fixture document validates")
    }

    fn hold_track(timeline: &CelTimeline) -> &HoldTrack {
        match &timeline.tracks[0] {
            CelTrack::Hold(track) => track,
            _ => panic!("track 0 is the hold track"),
        }
    }

    fn camera_track(timeline: &CelTimeline) -> &CameraTrack {
        match &timeline.tracks[1] {
            CelTrack::Camera(track) => track,
            _ => panic!("track 1 is the camera track"),
        }
    }

    fn sound_track(timeline: &CelTimeline) -> &SoundTrack {
        match &timeline.tracks[2] {
            CelTrack::Sound(track) => track,
            _ => panic!("track 2 is the sound track"),
        }
    }

    // ---- validation ----

    #[test]
    fn round_trip_byte_identical() {
        let doc = json!({
            "format": "torogao-cel-timeline/1",
            "name": "fixture",
            "fps": 24,
            "range": {"start": 0, "end": 95},
            "tracks": [
                {"name": "cel", "kind": "hold", "keys": [
                    {"pos": 0, "len": 4, "payload": "cel-a"},
                    {"pos": 8, "len": 4, "payload": "cel-c"}
                ]},
                {"name": "cam", "kind": "camera", "keys": [
                    {"pos": 0, "translate": [0.0, 0.0], "rotate": 0.0, "scale": 1.0,
                     "easing": "linear", "path_ctrl": [0.0, 100.0]},
                    {"pos": 4, "translate": [100.0, 0.0], "rotate": 90.0, "scale": 2.0,
                     "easing": "linear"}
                ]},
                {"name": "bgm", "kind": "sound", "clips": [
                    {"start_frame": 10, "duration_seconds": 1.5}
                ]}
            ]
        });
        let first = canonical_bytes(&doc);
        let reparsed: Value = serde_json::from_str(&first).expect("canonical bytes are JSON");
        assert_eq!(canonical_bytes(&reparsed), first);
        // The typed round trip lands on the same bytes.
        let timeline = parse_document(&doc).expect("the document validates");
        assert_eq!(canonical_bytes(&to_document(&timeline)), first);
        // The freeze hash is stable and a frozen document
        // validates with the same hash reported.
        let hash = freeze_hash(&doc);
        assert_eq!(hash.len(), 64);
        assert_eq!(freeze_hash(&reparsed), hash);
        let frozen = freeze_document(&doc).expect("the document freezes");
        let report = validate_document(&frozen).expect("the frozen document validates");
        assert_eq!(report.freeze_sha256.as_deref(), Some(hash.as_str()));
    }

    #[test]
    fn coverage_hold_gap_and_boundaries() {
        let timeline = fixture();
        let track = hold_track(&timeline);
        assert_eq!(
            key_covering(track, 0).map(|k| k.payload.as_str()),
            Some("cel-a")
        );
        assert_eq!(
            key_covering(track, 3).map(|k| k.payload.as_str()),
            Some("cel-a")
        );
        assert_eq!(key_covering(track, 4), None);
        assert_eq!(key_covering(track, 6), None);
        assert_eq!(
            key_covering(track, 8).map(|k| k.payload.as_str()),
            Some("cel-c")
        );
        assert_eq!(
            key_covering(track, 9).map(|k| k.payload.as_str()),
            Some("cel-c")
        );
        assert_eq!(
            key_covering(track, 11).map(|k| k.payload.as_str()),
            Some("cel-c")
        );
        assert_eq!(key_covering(track, 12), None);
        assert_eq!(prev_key_pos(track, 8), Some(0));
        assert_eq!(prev_key_pos(track, 9), Some(8));
        assert_eq!(next_key_pos(track, 0), Some(8));
        assert_eq!(next_key_pos(track, 8), None);
    }

    #[test]
    fn exposure_extend_and_shrink_shift_later_keys() {
        let mut timeline = fixture();
        timeline.extend_key("cel", 0, 2).expect("extend applies");
        let track = hold_track(&timeline);
        assert_eq!(track.keys[0].len, 6);
        assert_eq!(track.keys[1].pos, 10);
        timeline.shrink_key("cel", 0, 2).expect("shrink applies");
        let track = hold_track(&timeline);
        assert_eq!(track.keys[0].len, 4);
        assert_eq!(track.keys[1].pos, 8);
    }

    #[test]
    fn insert_exposure_grows_covering_key_and_shifts() {
        let mut timeline = fixture();
        timeline
            .insert_exposure("cel", 2, 2)
            .expect("insert applies");
        let track = hold_track(&timeline);
        assert_eq!(track.keys[0].len, 6);
        assert_eq!(track.keys[1].pos, 10);
    }

    #[test]
    fn double_render_byte_identical() {
        let timeline = fixture();
        assert_eq!(render_bytes(&timeline), render_bytes(&timeline));
        // A re-parsed copy of the same document renders the
        // same bytes.
        let reparsed = parse_document(&to_document(&timeline)).expect("round trip validates");
        assert_eq!(render_bytes(&reparsed), render_bytes(&timeline));
    }

    #[test]
    fn camera_linear_explicit_ctrl_table() {
        let timeline = fixture();
        let track = camera_track(&timeline);
        let expected = [
            (0, [0.0, 0.0]),
            (1, [6.25, 37.5]),
            (2, [25.0, 50.0]),
            (3, [56.25, 37.5]),
            (4, [100.0, 0.0]),
            (9, [100.0, 0.0]),
        ];
        for (frame, translate) in expected {
            let state = camera_eval(track, frame);
            assert_eq!(state.translate, translate, "frame {frame}");
        }
        let mid = camera_eval(track, 2);
        assert_eq!(mid.rotate, 45.0);
        assert_eq!(mid.scale, 1.5);
    }

    #[test]
    fn camera_quad_in_centred_default() {
        let timeline = parse_document(&json!({
            "format": "torogao-cel-timeline/1",
            "name": "quad",
            "fps": 24,
            "range": {"start": 0, "end": 10},
            "tracks": [
                {"name": "cam", "kind": "camera", "keys": [
                    {"pos": 0, "translate": [0.0, 0.0], "rotate": 0.0, "scale": 1.0,
                     "easing": "quad_in"},
                    {"pos": 10, "translate": [100.0, 0.0], "rotate": 90.0, "scale": 2.0,
                     "easing": "linear"}
                ]}
            ]
        }))
        .expect("the quad_in document validates");
        let track = match &timeline.tracks[0] {
            CelTrack::Camera(track) => track,
            _ => panic!("track 0 is the camera track"),
        };
        let state = camera_eval(track, 5);
        assert_eq!(state.translate, [25.0, 0.0]);
        assert_eq!(state.rotate, 22.5);
        assert_eq!(state.scale, 1.25);
    }

    #[test]
    fn easing_endpoints_and_midpoints() {
        let table = [
            (Easing::Linear, 0.5),
            (Easing::QuadIn, 0.25),
            (Easing::QuadOut, 0.75),
            (Easing::QuadInOut, 0.5),
            (Easing::CubicIn, 0.125),
            (Easing::CubicOut, 0.875),
            (Easing::CubicInOut, 0.5),
            (Easing::SineIn, 0.2928932188134524),
            (Easing::SineOut, 0.7071067811865476),
            (Easing::SineInOut, 0.5),
        ];
        for (easing, midpoint) in table {
            assert_eq!(easing.apply(0.0), 0.0, "{} at 0", easing.name());
            assert_eq!(easing.apply(1.0), 1.0, "{} at 1", easing.name());
            let actual = easing.apply(0.5);
            assert!(
                (actual - midpoint).abs() < 1e-12,
                "{} at 0.5: {actual} != {midpoint}",
                easing.name()
            );
        }
    }

    #[test]
    fn camera_split_de_casteljau() {
        let mut timeline = fixture();
        let before: Vec<CameraState> = (0..=4)
            .map(|frame| camera_eval(camera_track(&timeline), frame))
            .collect();
        timeline.insert_camera_key("cam", 2).expect("split applies");
        let track = camera_track(&timeline);
        assert_eq!(track.keys.len(), 3);
        assert_eq!(track.keys[0].path_ctrl, Some([0.0, 50.0]));
        assert_eq!(track.keys[1].pos, 2);
        assert_eq!(track.keys[1].translate, [25.0, 50.0]);
        assert_eq!(track.keys[1].rotate, 45.0);
        assert_eq!(track.keys[1].scale, 1.5);
        assert_eq!(track.keys[1].path_ctrl, Some([50.0, 50.0]));
        // The path is reproduced exactly at the old frames.
        for (frame, state) in before.iter().enumerate() {
            assert_eq!(&camera_eval(track, frame as i64), state, "frame {frame}");
        }
    }

    #[test]
    fn camera_delete_merges_midpoint() {
        let mut timeline = fixture();
        timeline.insert_camera_key("cam", 2).expect("split applies");
        timeline
            .delete_camera_key("cam", 2)
            .expect("delete applies");
        let track = camera_track(&timeline);
        assert_eq!(track.keys.len(), 2);
        assert_eq!(track.keys[0].path_ctrl, Some([25.0, 50.0]));
    }

    #[test]
    fn sound_span_fps_table() {
        let timeline = fixture();
        let clip = &sound_track(&timeline).clips[0];
        assert_eq!(clip.start_frame, 10);
        assert_eq!(sound_len_frames(clip.duration_seconds, 24), 36);
        assert_eq!(sound_len_frames(clip.duration_seconds, 30), 45);
        assert_eq!(sound_len_frames(clip.duration_seconds, 12), 18);
        // End-exclusive is start + len: 46 at 24 fps, 55 at 30.
        assert_eq!(
            clip.start_frame + sound_len_frames(clip.duration_seconds, 24),
            46
        );
        assert_eq!(
            clip.start_frame + sound_len_frames(clip.duration_seconds, 30),
            55
        );
        // A -> B -> A reproduces the original span exactly.
        let mut moved = fixture();
        moved.set_fps(30).expect("fps change applies");
        assert_eq!(sound_len_frames(1.5, moved.fps), 45);
        moved.set_fps(24).expect("fps change applies");
        assert_eq!(sound_len_frames(1.5, moved.fps), 36);
        assert_eq!(moved, timeline);
    }

    #[test]
    fn sound_mid_placement_anchor() {
        let mut timeline = parse_document(&json!({
            "format": "torogao-cel-timeline/1",
            "name": "placement",
            "fps": 24,
            "range": {"start": 0, "end": 200},
            "tracks": [
                {"name": "bgm", "kind": "sound", "clips": []}
            ]
        }))
        .expect("the placement document validates");
        let start = timeline
            .place_clip_at_seconds("bgm", 0.5, 2.0)
            .expect("placement applies");
        assert_eq!(start, 12);
        let track = sound_track(&timeline);
        assert_eq!(
            sound_len_frames(track.clips[0].duration_seconds, timeline.fps),
            48
        );
        timeline.set_fps(30).expect("fps change applies");
        let track = sound_track(&timeline);
        // The start frame is anchored; only the span re-derives.
        assert_eq!(track.clips[0].start_frame, 12);
        assert_eq!(
            sound_len_frames(track.clips[0].duration_seconds, timeline.fps),
            60
        );
    }

    #[test]
    fn sound_half_up_rounding() {
        assert_eq!(sound_len_frames(0.5, 25), 13);
        assert_eq!(sound_len_frames(0.5, 24), 12);
        assert_eq!(sound_len_frames(1.5, 24), 36);
    }

    #[test]
    fn compiled_audible_frame_counts() {
        let count = |timeline: &CelTimeline| -> usize {
            (timeline.range.0..=timeline.range.1)
                .filter(|frame| {
                    sound_track(timeline)
                        .clips
                        .iter()
                        .any(|clip| sound_covers(clip, timeline.fps, *frame))
                })
                .count()
        };
        let mut timeline = fixture();
        assert_eq!(count(&timeline), 36);
        timeline.set_fps(30).expect("fps change applies");
        assert_eq!(count(&timeline), 45);
        timeline.set_fps(24).expect("fps change applies");
        assert_eq!(count(&timeline), 36);
        assert_eq!(render_bytes(&timeline), render_bytes(&fixture()));
    }

    // ---- adversarial ----

    #[test]
    fn overlap_resolves_to_latest_start() {
        let timeline = parse_document(&json!({
            "format": "torogao-cel-timeline/1",
            "name": "overlap",
            "fps": 24,
            "range": {"start": 0, "end": 20},
            "tracks": [
                {"name": "cel", "kind": "hold", "keys": [
                    {"pos": 0, "len": 6, "payload": "cel-a"},
                    {"pos": 4, "len": 4, "payload": "cel-b"}
                ]}
            ]
        }))
        .expect("overlapping keys are a legal document");
        let track = hold_track(&timeline);
        assert_eq!(
            key_covering(track, 2).map(|k| k.payload.as_str()),
            Some("cel-a")
        );
        assert_eq!(
            key_covering(track, 5).map(|k| k.payload.as_str()),
            Some("cel-b")
        );
        assert_eq!(
            key_covering(track, 7).map(|k| k.payload.as_str()),
            Some("cel-b")
        );
        assert_eq!(key_covering(track, 8), None);
    }

    #[test]
    fn insert_exposure_in_gap_is_refused_and_changes_nothing() {
        let mut timeline = fixture();
        let before = timeline.clone();
        let error = timeline
            .insert_exposure("cel", 6, 2)
            .expect_err("a gap insert refuses");
        assert_eq!(error.code(), "TG-CEL-OP");
        assert_eq!(timeline, before);
    }

    #[test]
    fn shrink_below_one_and_missing_key_ops_refuse() {
        let mut timeline = fixture();
        let before = timeline.clone();
        assert_eq!(
            timeline.shrink_key("cel", 0, 4).unwrap_err().code(),
            "TG-CEL-OP"
        );
        assert_eq!(
            timeline.shrink_key("cel", 40, 1).unwrap_err().code(),
            "TG-CEL-OP"
        );
        assert_eq!(
            timeline.extend_key("cel", 40, 1).unwrap_err().code(),
            "TG-CEL-OP"
        );
        assert_eq!(
            timeline.insert_exposure("cel", 2, 0).unwrap_err().code(),
            "TG-CEL-OP"
        );
        assert_eq!(timeline, before);
    }

    #[test]
    fn exposure_op_past_the_range_end_refuses() {
        let mut timeline = fixture();
        let before = timeline.clone();
        // Growing cel-c (pos 8, len 4) by 100 would push its
        // span past the range end at 95.
        let error = timeline
            .extend_key("cel", 8, 100)
            .expect_err("an op leaving the range refuses");
        assert_eq!(error.code(), "TG-CEL-KEYS");
        assert_eq!(timeline, before);
    }

    #[test]
    fn float_frames_and_bad_easings_refuse() {
        let mut doc = to_document(&fixture());
        doc["tracks"][0]["keys"][0]["pos"] = json!(2.0);
        assert_eq!(
            parse_document(&doc).unwrap_err().code(),
            "TG-CEL-FLOAT-FRAME"
        );
        let mut doc = to_document(&fixture());
        doc["tracks"][1]["keys"][0]["easing"] = json!("bounce");
        assert_eq!(parse_document(&doc).unwrap_err().code(), "TG-CEL-EASING");
        let mut doc = to_document(&fixture());
        doc["tracks"][1]["keys"][0]["translate"] = json!([0.0, "x"]);
        assert_eq!(parse_document(&doc).unwrap_err().code(), "TG-CEL-CAMERA");
        let mut doc = to_document(&fixture());
        doc["tracks"][1]["keys"][0]["scale"] = json!(0.0);
        assert_eq!(parse_document(&doc).unwrap_err().code(), "TG-CEL-CAMERA");
    }

    #[test]
    fn sound_refusals() {
        let mut doc = to_document(&fixture());
        doc["tracks"][2]["clips"][0]["duration_seconds"] = json!(0.0);
        assert_eq!(parse_document(&doc).unwrap_err().code(), "TG-CEL-SOUND");
        let mut doc = to_document(&fixture());
        doc["tracks"][2]["clips"][0]["duration_seconds"] = json!(-1.5);
        assert_eq!(parse_document(&doc).unwrap_err().code(), "TG-CEL-SOUND");
        // A clip too short to span a frame at the document fps.
        let mut doc = to_document(&fixture());
        doc["tracks"][2]["clips"][0]["duration_seconds"] = json!(0.01);
        assert_eq!(parse_document(&doc).unwrap_err().code(), "TG-CEL-SOUND");
        // An fps change under which a clip would span no
        // frame refuses and leaves the fps standing: a 0.4 s
        // clip spans 10 frames at 24 fps and none at 1 fps.
        let mut short = parse_document(&json!({
            "format": "torogao-cel-timeline/1",
            "name": "short",
            "fps": 24,
            "range": {"start": 0, "end": 47},
            "tracks": [
                {"name": "bgm", "kind": "sound", "clips": [
                    {"start_frame": 3, "duration_seconds": 0.4}
                ]}
            ]
        }))
        .expect("the short-clip document validates");
        let error = short.set_fps(1).expect_err("fps 1 starves the clip");
        assert_eq!(error.code(), "TG-CEL-SOUND");
        assert_eq!(short.fps, 24);
    }

    #[test]
    fn tampered_freeze_refuses() {
        let doc = to_document(&fixture());
        let mut frozen = freeze_document(&doc).expect("the document freezes");
        frozen["name"] = json!("tampered");
        assert_eq!(parse_document(&frozen).unwrap_err().code(), "TG-CEL-FREEZE");
    }

    #[test]
    fn duplicate_tracks_and_bad_fps_refuse() {
        let mut doc = to_document(&fixture());
        doc["tracks"][1]["name"] = json!("cel");
        assert_eq!(parse_document(&doc).unwrap_err().code(), "TG-CEL-TRACKS");
        let mut doc = to_document(&fixture());
        doc["fps"] = json!(0);
        assert_eq!(parse_document(&doc).unwrap_err().code(), "TG-CEL-FPS");
        let mut doc = to_document(&fixture());
        doc["fps"] = json!(24.0);
        assert_eq!(parse_document(&doc).unwrap_err().code(), "TG-CEL-FPS");
    }

    #[test]
    fn camera_op_refusals() {
        let mut timeline = fixture();
        let before = timeline.clone();
        // On an existing key.
        assert_eq!(
            timeline.insert_camera_key("cam", 4).unwrap_err().code(),
            "TG-CEL-OP"
        );
        // Outside every segment (past the last key).
        assert_eq!(
            timeline.insert_camera_key("cam", 40).unwrap_err().code(),
            "TG-CEL-OP"
        );
        // A missing key, and the sole-key floor.
        assert_eq!(
            timeline.delete_camera_key("cam", 3).unwrap_err().code(),
            "TG-CEL-OP"
        );
        assert_eq!(timeline, before);
        let mut single = parse_document(&json!({
            "format": "torogao-cel-timeline/1",
            "name": "single",
            "fps": 24,
            "range": {"start": 0, "end": 10},
            "tracks": [
                {"name": "cam", "kind": "camera", "keys": [
                    {"pos": 0, "translate": [0.0, 0.0], "rotate": 0.0, "scale": 1.0,
                     "easing": "linear"}
                ]}
            ]
        }))
        .expect("the single-key document validates");
        assert_eq!(
            single.delete_camera_key("cam", 0).unwrap_err().code(),
            "TG-CEL-OP"
        );
    }

    #[test]
    fn key_at_the_i64_edge_refuses_without_overflow() {
        // A key pos near i64::MAX must refuse TG-CEL-KEYS,
        // not overflow the span arithmetic (a debug build
        // would panic; a release build would wrap and
        // accept the key).
        let err = parse_document(&json!({
            "format": "torogao-cel-timeline/1",
            "name": "edge",
            "fps": 24,
            "range": {"start": 0, "end": 95},
            "tracks": [
                {"name": "cel", "kind": "hold", "keys": [
                    {"pos": i64::MAX, "len": 2, "payload": "cel-a"}
                ]}
            ]
        }))
        .unwrap_err();
        assert_eq!(err.code(), "TG-CEL-KEYS", "{err}");
    }

    #[test]
    fn exposure_count_at_the_i64_edge_refuses_without_overflow() {
        let mut timeline = fixture();
        let before = timeline.clone();
        let err = timeline.insert_exposure("cel", 2, i64::MAX).unwrap_err();
        assert_eq!(err.code(), "TG-CEL-OP", "{err}");
        let err = timeline.extend_key("cel", 0, i64::MAX).unwrap_err();
        assert_eq!(err.code(), "TG-CEL-OP", "{err}");
        let err = timeline.shrink_key("cel", 0, i64::MAX).unwrap_err();
        assert_eq!(err.code(), "TG-CEL-OP", "{err}");
        assert_eq!(timeline, before, "refused ops mutate nothing");
    }
}
