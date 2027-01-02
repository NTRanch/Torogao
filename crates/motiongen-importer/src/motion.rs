//! The `avl.motion.v1` action-JSON contract, parsed and validated
//! exactly as censused in `COSPLAY-CENSUS-20261209.md` (the source
//! of record for this importer). The contract's own validator of
//! record is the client package's `motion.py::validate`; this
//! module mirrors its checks one for one and names every place it
//! is stricter, and why:
//!
//! - The track named `world` carries LOCAL (parent-relative)
//!   rotations, not world rotations — proven from the client's own
//!   forward-kinematics code (`smart.py::fk` composes
//!   `q_world[j] = q_world[parent] * q_local[j]`). The name lies;
//!   the importer converts the values as local rotations and this
//!   module's documentation says so wherever it matters.
//! - A `camera` track or a top-level `camera` block is REFUSED by
//!   name. `motion.py` validates the block's shape, but no genuine
//!   sample action carries either, and motion-clip/2 defines no
//!   mapping for source-video intrinsics; guessing one would be
//!   inventing contract. (MGIN-CAMERA-TRACK / MGIN-CAMERA-BLOCK.)
//! - `provenance`, when present, must be an object
//!   (MGIN-PROVENANCE-TYPE); `motion.py` does not inspect it.
//! - The frame rate must be exactly representable as a rational
//!   with denominator <= 1000 (MGIN-FPS-RATIONAL), because
//!   motion-clip/2 carries rates as integer num/den pairs and an
//!   approximation would silently retime the motion.
//! - Unknown top-level keys are not an error (parity with
//!   `motion.py`), but they are collected and reported by the
//!   conversion report — never dropped silently.

use crate::djson::{Value, parse};
use crate::sha256::sha256_hex;

pub const SCHEMA: &str = "avl.motion.v1";
pub const MANIFEST_SCHEMA: &str = "avl.approved-actions.v1";
pub const COORDINATES: &str = "BLENDER_Z_UP";

/// The 22-joint skeleton, in contract order.
pub const JOINTS: [&str; 22] = [
    "pelvis",
    "left_hip",
    "right_hip",
    "spine1",
    "left_knee",
    "right_knee",
    "spine2",
    "left_ankle",
    "right_ankle",
    "spine3",
    "left_foot",
    "right_foot",
    "neck",
    "left_collar",
    "right_collar",
    "head",
    "left_shoulder",
    "right_shoulder",
    "left_elbow",
    "right_elbow",
    "left_wrist",
    "right_wrist",
];

/// Parent index per joint (-1 for the pelvis root), contract order.
pub const PARENTS: [i64; 22] = [
    -1, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 9, 12, 13, 14, 16, 17, 18, 19,
];

/// Source-side per-file limit (`motion.load` refuses past 128 MiB).
pub const MAX_INPUT_BYTES: usize = 128 * 1024 * 1024;
pub const MIN_FRAMES: usize = 2;
pub const MAX_FRAMES: usize = 18_000;
/// Quaternion norm tolerance from `motion.py::validate`.
pub const QUAT_NORM_TOLERANCE: f64 = 0.02;
/// Minimum rest-pose segment length from `motion.py::validate`.
pub const REST_SEGMENT_MIN: f64 = 1e-5;

/// A named refusal. The `code` is stable and machine-checkable;
/// the message is for humans.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Refusal {}

fn refuse(code: &'static str, message: impl Into<String>) -> Refusal {
    Refusal {
        code,
        message: message.into(),
    }
}

/// A validated action document, values verbatim from the source.
#[derive(Debug, Clone)]
pub struct MotionDoc {
    pub fps: f64,
    pub rate_num: u64,
    pub rate_den: u64,
    /// Rest-pose world positions, contract order.
    pub rest: [[f64; 3]; 22],
    /// Per frame, per joint: LOCAL rotations as written, in the
    /// file's (w, x, y, z) component order.
    pub rotations: Vec<[[f64; 4]; 22]>,
    /// Per frame: pelvis world position.
    pub root_positions: Vec<[f64; 3]>,
    /// The in-band provenance block, verbatim, when present.
    pub provenance: Option<Value>,
    /// Top-level keys outside the contract's known set, sorted.
    /// Reported by the conversion report, never dropped silently.
    pub extra_top_level_keys: Vec<String>,
    /// SHA-256 of the raw input bytes.
    pub source_sha256: String,
}

impl MotionDoc {
    pub fn frames(&self) -> usize {
        self.rotations.len()
    }
}

const KNOWN_TOP_LEVEL_KEYS: [&str; 9] = [
    "camera",
    "coordinates",
    "fps",
    "joints",
    "parents",
    "provenance",
    "rest_joints",
    "schema",
    "tracks",
];

fn finite(v: &Value) -> Option<f64> {
    v.as_f64().filter(|f| f.is_finite())
}

fn vec3(v: &Value) -> Option<[f64; 3]> {
    match v {
        Value::Arr(items) if items.len() == 3 => {
            Some([finite(&items[0])?, finite(&items[1])?, finite(&items[2])?])
        }
        _ => None,
    }
}

fn quat4(v: &Value) -> Option<[f64; 4]> {
    match v {
        Value::Arr(items) if items.len() == 4 => Some([
            finite(&items[0])?,
            finite(&items[1])?,
            finite(&items[2])?,
            finite(&items[3])?,
        ]),
        _ => None,
    }
}

/// The smallest-denominator rational (denominator <= 1000) whose
/// f64 value equals `fps` exactly, or `None`. Exactness is judged
/// in f64: `(num as f64) / (den as f64) == fps`.
fn fps_rate(fps: f64) -> Option<(u64, u64)> {
    for den in 1..=1000u64 {
        let num = (fps * den as f64).round();
        if num >= 1.0 && num <= f64::from(u32::MAX) && (num / den as f64) == fps {
            let (n, d) = (num as u64, den);
            let g = gcd(n, d);
            return Some((n / g, d / g));
        }
    }
    None
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a
}

/// Parse and validate raw action-JSON bytes against the contract.
/// Every failure is a named refusal; nothing is defaulted,
/// repaired, or assumed.
pub fn parse_motion(bytes: &[u8]) -> Result<MotionDoc, Refusal> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(refuse(
            "MGIN-INPUT-TOO-LARGE",
            format!(
                "input is {} bytes; the contract limit is {MAX_INPUT_BYTES}",
                bytes.len()
            ),
        ));
    }
    let source_sha256 = sha256_hex(bytes);
    let text = std::str::from_utf8(bytes)
        .map_err(|e| refuse("MGIN-NOT-JSON", format!("input is not UTF-8: {e}")))?;
    let root = parse(text).map_err(|e| refuse("MGIN-NOT-JSON", e.to_string()))?;
    let fields = match &root {
        Value::Obj(fields) => fields,
        _ => {
            return Err(refuse(
                "MGIN-NOT-OBJECT",
                "the document root is not a JSON object",
            ));
        }
    };
    let get = |key: &str| root.get(key);

    // schema — exact match, refused by name otherwise.
    match get("schema") {
        Some(Value::Str(s)) if s == SCHEMA => {}
        Some(Value::Str(s)) => {
            return Err(refuse(
                "MGIN-SCHEMA",
                format!("unknown schema {s:?}; this importer reads {SCHEMA} only"),
            ));
        }
        _ => {
            return Err(refuse(
                "MGIN-SCHEMA",
                format!("schema is missing or not a string; expected {SCHEMA}"),
            ));
        }
    }

    // joints / parents — the fixed 22-joint skeleton, exact match.
    match get("joints") {
        Some(Value::Arr(items))
            if items.len() == JOINTS.len()
                && items
                    .iter()
                    .zip(JOINTS.iter())
                    .all(|(v, name)| matches!(v, Value::Str(s) if s == name)) => {}
        _ => {
            return Err(refuse(
                "MGIN-SKELETON",
                "joints do not match the contract's 22-joint skeleton in order",
            ));
        }
    }
    match get("parents") {
        Some(Value::Arr(items))
            if items.len() == PARENTS.len()
                && items
                    .iter()
                    .zip(PARENTS.iter())
                    .all(|(v, p)| matches!(v, Value::Int(i) if i == p)) => {}
        _ => {
            return Err(refuse(
                "MGIN-SKELETON",
                "parents do not match the contract's parent table",
            ));
        }
    }

    // coordinates — the one attested convention, never assumed.
    match get("coordinates") {
        Some(Value::Str(s)) if s == COORDINATES => {}
        Some(Value::Str(s)) => {
            return Err(refuse(
                "MGIN-COORDINATES",
                format!(
                    "coordinate convention {s:?} is not attested by the contract; \
                     only {COORDINATES} is"
                ),
            ));
        }
        _ => {
            return Err(refuse(
                "MGIN-COORDINATES",
                format!("coordinates is missing or not a string; expected {COORDINATES}"),
            ));
        }
    }

    // fps — from the file, finite, in range, exactly rational.
    let fps = match get("fps") {
        Some(v) => {
            finite(v).ok_or_else(|| refuse("MGIN-FPS", "fps is missing or not a finite number"))?
        }
        None => return Err(refuse("MGIN-FPS", "fps is missing")),
    };
    if !(1.0..=240.0).contains(&fps) {
        return Err(refuse(
            "MGIN-FPS",
            format!("fps {fps} is outside the contract range 1..=240"),
        ));
    }
    let (rate_num, rate_den) = fps_rate(fps).ok_or_else(|| {
        refuse(
            "MGIN-FPS-RATIONAL",
            format!(
                "fps {fps} has no exact rational form with denominator <= 1000; \
                 refusing rather than retiming the motion"
            ),
        )
    })?;

    // rest_joints — 22 finite world positions, no collapsed segment.
    let rest_items = match get("rest_joints") {
        Some(Value::Arr(items)) if items.len() == 22 => items,
        _ => {
            return Err(refuse(
                "MGIN-REST",
                "rest_joints is missing or does not hold 22 positions",
            ));
        }
    };
    let mut rest = [[0.0; 3]; 22];
    for (i, item) in rest_items.iter().enumerate() {
        rest[i] = vec3(item).ok_or_else(|| {
            refuse(
                "MGIN-REST",
                format!("rest_joints[{i}] is not a finite [x, y, z] position"),
            )
        })?;
    }
    for (j, parent) in PARENTS.iter().enumerate() {
        if *parent >= 0 {
            let a = rest[j];
            let b = rest[*parent as usize];
            let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
            if d < REST_SEGMENT_MIN {
                return Err(refuse(
                    "MGIN-REST",
                    format!(
                        "rest segment {} -> {} has length {d}; the contract minimum is {REST_SEGMENT_MIN}",
                        JOINTS[j], JOINTS[*parent as usize]
                    ),
                ));
            }
        }
    }

    // tracks — keys within {camera, world}; world required; a
    // camera track is refused by name (see module docs).
    let tracks = match get("tracks") {
        Some(t @ Value::Obj(_)) => t,
        _ => return Err(refuse("MGIN-TRACKS", "tracks is missing or not an object")),
    };
    let track_fields = match tracks {
        Value::Obj(f) => f,
        _ => unreachable!(),
    };
    if track_fields.is_empty() {
        return Err(refuse("MGIN-TRACKS", "tracks is empty"));
    }
    for (key, _) in track_fields {
        if key != "camera" && key != "world" {
            return Err(refuse(
                "MGIN-TRACKS",
                format!("unknown track {key:?}; the contract defines camera and world only"),
            ));
        }
    }
    if tracks.get("camera").is_some() {
        return Err(refuse(
            "MGIN-CAMERA-TRACK",
            "a camera track is present; no genuine sample attests one and \
             motion-clip/2 defines no mapping for it here — refused, not guessed",
        ));
    }
    let world = tracks
        .get("world")
        .ok_or_else(|| refuse("MGIN-TRACKS", "tracks carries no world track"))?;

    // world track — frame counts, then per-frame values.
    let rotation_rows = match world.get("rotations") {
        Some(Value::Arr(rows)) => rows,
        _ => {
            return Err(refuse(
                "MGIN-FRAMES",
                "world.rotations is missing or not an array",
            ));
        }
    };
    let root_rows = match world.get("root_positions") {
        Some(Value::Arr(rows)) => rows,
        _ => {
            return Err(refuse(
                "MGIN-FRAMES",
                "world.root_positions is missing or not an array",
            ));
        }
    };
    let frames = rotation_rows.len();
    if !(MIN_FRAMES..=MAX_FRAMES).contains(&frames) || root_rows.len() != frames {
        return Err(refuse(
            "MGIN-FRAMES",
            format!(
                "frame counts rotations={} root_positions={}; the contract requires \
                 equal counts in {MIN_FRAMES}..={MAX_FRAMES}",
                frames,
                root_rows.len()
            ),
        ));
    }
    let mut rotations = Vec::with_capacity(frames);
    for (f, row) in rotation_rows.iter().enumerate() {
        let joints = match row {
            Value::Arr(items) if items.len() == 22 => items,
            _ => {
                return Err(refuse(
                    "MGIN-QUATERNION",
                    format!("rotations[{f}] does not hold 22 quaternions"),
                ));
            }
        };
        let mut frame = [[0.0; 4]; 22];
        for (j, qv) in joints.iter().enumerate() {
            let q = quat4(qv).ok_or_else(|| {
                refuse(
                    "MGIN-QUATERNION",
                    format!("rotations[{f}][{j}] is not a finite [w, x, y, z] quaternion"),
                )
            })?;
            let norm = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
            if (norm - 1.0).abs() > QUAT_NORM_TOLERANCE {
                return Err(refuse(
                    "MGIN-QUATERNION",
                    format!(
                        "rotations[{f}][{j}] ({}) has norm {norm}; the contract tolerance is {QUAT_NORM_TOLERANCE}",
                        JOINTS[j]
                    ),
                ));
            }
            frame[j] = q;
        }
        rotations.push(frame);
    }
    let mut root_positions = Vec::with_capacity(frames);
    for (f, row) in root_rows.iter().enumerate() {
        root_positions.push(vec3(row).ok_or_else(|| {
            refuse(
                "MGIN-FRAMES",
                format!("root_positions[{f}] is not a finite [x, y, z] position"),
            )
        })?);
    }

    // camera block — refused by name (see module docs).
    if get("camera").is_some() {
        return Err(refuse(
            "MGIN-CAMERA-BLOCK",
            "a top-level camera block is present; no genuine sample attests one \
             and motion-clip/2 defines no mapping for source-video intrinsics — \
             refused, not guessed",
        ));
    }

    // provenance — verbatim when present; an object or refused.
    let provenance = match get("provenance") {
        None => None,
        Some(v @ Value::Obj(_)) => Some(v.clone()),
        Some(_) => {
            return Err(refuse(
                "MGIN-PROVENANCE-TYPE",
                "provenance is present but is not an object",
            ));
        }
    };

    // Unknown top-level keys: collected for the report.
    let mut extra_top_level_keys: Vec<String> = fields
        .iter()
        .map(|(k, _)| k.clone())
        .filter(|k| !KNOWN_TOP_LEVEL_KEYS.contains(&k.as_str()))
        .collect();
    extra_top_level_keys.sort();

    Ok(MotionDoc {
        fps,
        rate_num,
        rate_den,
        rest,
        rotations,
        root_positions,
        provenance,
        extra_top_level_keys,
        source_sha256,
    })
}

/// A manifest entry that vouches for an action file.
#[derive(Debug, Clone)]
pub struct ManifestEntry {
    pub id: String,
    pub entry: Value,
}

/// Verify an action file against its approved-actions manifest,
/// mirroring the client's own discipline: the manifest entry must
/// exist, must be approved, and its sha256 pin must match the
/// action bytes exactly. Tampering is a named refusal
/// (MGIN-PROVENANCE-HASH).
pub fn verify_manifest(
    manifest_bytes: &[u8],
    file_name: &str,
    action_bytes: &[u8],
) -> Result<ManifestEntry, Refusal> {
    let text = std::str::from_utf8(manifest_bytes)
        .map_err(|e| refuse("MGIN-MANIFEST", format!("manifest is not UTF-8: {e}")))?;
    let root = parse(text).map_err(|e| refuse("MGIN-MANIFEST", e.to_string()))?;
    match root.get("schema") {
        Some(Value::Str(s)) if s == MANIFEST_SCHEMA => {}
        _ => {
            return Err(refuse(
                "MGIN-MANIFEST-SCHEMA",
                format!("manifest schema is not {MANIFEST_SCHEMA}"),
            ));
        }
    }
    let actions = match root.get("actions") {
        Some(a @ Value::Obj(_)) => a,
        _ => {
            return Err(refuse(
                "MGIN-MANIFEST",
                "manifest carries no actions object",
            ));
        }
    };
    let action_fields = match actions {
        Value::Obj(f) => f,
        _ => unreachable!(),
    };
    for (id, entry) in action_fields {
        let motion_name = match entry.get("motion") {
            Some(Value::Str(s)) => s,
            _ => continue,
        };
        if motion_name != file_name {
            continue;
        }
        if entry.get("approved") != Some(&Value::Bool(true)) {
            return Err(refuse(
                "MGIN-MANIFEST-UNAPPROVED",
                format!("manifest entry {id} for {file_name} is not approved"),
            ));
        }
        let actual = sha256_hex(action_bytes);
        match entry.get("sha256") {
            Some(Value::Str(pin)) if *pin == actual => {
                return Ok(ManifestEntry {
                    id: id.clone(),
                    entry: entry.clone(),
                });
            }
            Some(Value::Str(pin)) => {
                return Err(refuse(
                    "MGIN-PROVENANCE-HASH",
                    format!(
                        "manifest entry {id} pins sha256 {pin} but {file_name} hashes to {actual}; \
                         the file does not match its provenance pin"
                    ),
                ));
            }
            _ => {
                return Err(refuse(
                    "MGIN-MANIFEST",
                    format!("manifest entry {id} for {file_name} carries no sha256 pin"),
                ));
            }
        }
    }
    Err(refuse(
        "MGIN-MANIFEST-MISSING",
        format!("manifest carries no entry whose motion is {file_name}"),
    ))
}
