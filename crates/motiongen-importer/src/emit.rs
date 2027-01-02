//! Emission: a validated `avl.motion.v1` document becomes a
//! frozen torogao-motion-clip/2 document.
//!
//! Channel layout (23 channels):
//! - joint `pelvis`, property `translation`: the per-frame root
//!   positions, verbatim;
//! - one `rotation` channel per joint (all 22, pelvis included):
//!   the file's LOCAL rotations, values verbatim, reordered from
//!   the file's (w, x, y, z) into the clip's [x, y, z, w].
//!
//! Non-root joints have no translation channel: in this contract
//! a joint's local translation is its rest offset, constant across
//! frames, so it is carried once in the hierarchy document (whose
//! canonical hash is the clip's `rig`) instead of as 22 constant
//! channels. Keys are written at every frame, `linear` except the
//! final key of each channel, which is `step` as the format
//! requires. `loop` stays null: a source manifest may declare a
//! cycle range, but the action file itself does not, and the
//! importer converts the action file — the manifest cycle is
//! reported by the CLI when a manifest is supplied, never applied
//! silently.
//!
//! Provenance discipline: the clip's provenance block carries the
//! source format, the SHA-256 of the raw source bytes, and the
//! file's in-band provenance block verbatim (or null, stated in
//! the report — absence is reported, never papered over).

use crate::djson::{Value, parse, to_d_json};
use crate::motion::{JOINTS, MotionDoc, PARENTS};
use crate::sha256::sha256_hex;

pub const COMPILER: &str = "motiongen-importer avl.motion.v1 0.1.0 (2026-12-09)";
pub const SESSION: &str = "motiongen-importer avl.motion.v1 0.1.0";
pub const HIERARCHY_FORMAT: &str = "motiongen-importer/hierarchy/1";

/// The hierarchy document: the 22-joint skeleton with parent
/// names and rest-pose world positions. Its canonical d-json
/// SHA-256 is the clip's `rig`, following the convention the
/// camera-track adapter established (torogao-motion-clip/2
/// references the hierarchy by hash and does not formalise the
/// hierarchy document itself).
pub fn hierarchy_doc(doc: &MotionDoc) -> Value {
    let joints = JOINTS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let parent = if PARENTS[i] < 0 {
                Value::Null
            } else {
                Value::Str(JOINTS[PARENTS[i] as usize].to_string())
            };
            Value::obj(vec![
                ("name", Value::Str((*name).to_string())),
                ("parent", parent),
                (
                    "rest",
                    Value::Arr(doc.rest[i].iter().map(|v| Value::Float(*v)).collect()),
                ),
            ])
        })
        .collect();
    Value::obj(vec![
        ("format", Value::Str(HIERARCHY_FORMAT.to_string())),
        ("joints", Value::Arr(joints)),
        (
            "source_format",
            Value::Str(crate::motion::SCHEMA.to_string()),
        ),
    ])
}

fn key(frame: usize, last: bool, value: Vec<f64>) -> Value {
    Value::obj(vec![
        ("frame", Value::Int(frame as i64)),
        (
            "interp",
            Value::Str(if last { "step" } else { "linear" }.to_string()),
        ),
        (
            "value",
            Value::Arr(value.into_iter().map(Value::Float).collect()),
        ),
    ])
}

fn channel(joint: &str, property: &str, keys: Vec<Value>) -> Value {
    Value::obj(vec![
        ("keys", Value::Arr(keys)),
        (
            "target",
            Value::obj(vec![
                ("kind", Value::Str("joint".to_string())),
                ("name", Value::Str(joint.to_string())),
                ("property", Value::Str(property.to_string())),
            ]),
        ),
    ])
}

/// What a conversion produced, beyond the clip itself.
#[derive(Debug, Clone)]
pub struct Report {
    pub name: String,
    pub frames: usize,
    pub channels: usize,
    pub keys: usize,
    pub rig: String,
    pub hierarchy: Value,
    pub freeze_sha256: String,
    pub band: String,
    pub max_roundtrip_error: f64,
    pub provenance_present: bool,
    pub provenance_keys: Vec<String>,
    pub notes: Vec<String>,
}

pub struct Conversion {
    pub clip: Value,
    pub report: Report,
}

/// The `value` array of key `f` in channel `idx`, if the shape holds.
fn key_value(channels: &[Value], idx: usize, f: usize) -> Option<&Vec<Value>> {
    match channels.get(idx)?.get("keys") {
        Some(Value::Arr(rows)) => match rows.get(f)?.get("value") {
            Some(Value::Arr(vals)) => Some(vals),
            _ => None,
        },
        _ => None,
    }
}

/// The largest absolute difference between the source values and
/// the values read back out of a built clip document (channel
/// values only; frames are integers and exact by construction).
/// Any shape surprise yields INFINITY, which lands in the band as
/// a measured (bad) tier rather than passing silently.
fn measure(clip: &Value, doc: &MotionDoc) -> f64 {
    let channels = match clip.get("channels") {
        Some(Value::Arr(c)) if c.len() == 23 => c,
        _ => return f64::INFINITY,
    };
    let mut max_err = 0.0f64;
    let mut check = |got: Option<&Value>, want: f64| match got.and_then(Value::as_f64) {
        Some(v) => max_err = max_err.max((v - want).abs()),
        None => max_err = f64::INFINITY,
    };
    for (f, frame_rots) in doc.rotations.iter().enumerate() {
        // Channel 0: pelvis translation.
        let vals = key_value(channels, 0, f);
        for (c, want) in doc.root_positions[f].iter().enumerate() {
            check(vals.and_then(|v| v.get(c)), *want);
        }
        // Channels 1..=22: rotations, clip order [x, y, z, w].
        for (j, src) in frame_rots.iter().enumerate() {
            let vals = key_value(channels, 1 + j, f);
            let want = [src[1], src[2], src[3], src[0]];
            for (c, w) in want.iter().enumerate() {
                check(vals.and_then(|v| v.get(c)), *w);
            }
        }
    }
    max_err
}

/// Convert a validated document into a frozen clip plus its
/// conversion report. Deterministic: the same document and name
/// always produce byte-identical canonical output.
pub fn convert(doc: &MotionDoc, name: &str) -> Conversion {
    let frames = doc.frames();
    let hierarchy = hierarchy_doc(doc);
    let rig = sha256_hex(to_d_json(&hierarchy).as_bytes());

    let mut channels = Vec::with_capacity(23);
    let translation_keys = (0..frames)
        .map(|f| key(f, f + 1 == frames, doc.root_positions[f].to_vec()))
        .collect();
    channels.push(channel("pelvis", "translation", translation_keys));
    for j in 0..22 {
        let keys = (0..frames)
            .map(|f| {
                let q = doc.rotations[f][j]; // (w, x, y, z)
                key(f, f + 1 == frames, vec![q[1], q[2], q[3], q[0]])
            })
            .collect();
        channels.push(channel(JOINTS[j], "rotation", keys));
    }
    let total_keys = channels
        .iter()
        .map(|c| match c.get("keys") {
            Some(Value::Arr(k)) => k.len(),
            _ => 0,
        })
        .sum();

    let provenance_block = match &doc.provenance {
        Some(block) => block.clone(),
        None => Value::Null,
    };
    let mut clip = Value::obj(vec![
        ("channels", Value::Arr(channels)),
        ("format", Value::Str("torogao-motion-clip/2".to_string())),
        ("loop", Value::Null),
        ("name", Value::Str(name.to_string())),
        (
            "op_log",
            Value::Arr(vec![Value::obj(vec![
                ("actor", Value::Str("converter".to_string())),
                ("op", Value::Str("convert".to_string())),
                ("seq", Value::Int(0)),
                ("session", Value::Str(SESSION.to_string())),
            ])]),
        ),
        (
            "provenance",
            Value::obj(vec![
                ("block", provenance_block),
                (
                    "source_format",
                    Value::Str(crate::motion::SCHEMA.to_string()),
                ),
                ("source_sha256", Value::Str(doc.source_sha256.clone())),
            ]),
        ),
        (
            "range",
            Value::obj(vec![
                ("end", Value::Int((frames - 1) as i64)),
                ("start", Value::Int(0)),
            ]),
        ),
        (
            "rate",
            Value::obj(vec![
                ("den", Value::Int(doc.rate_den as i64)),
                ("num", Value::Int(doc.rate_num as i64)),
            ]),
        ),
        ("rig", Value::Str(rig.clone())),
    ]);

    // Freeze band, measured two ways: values read back from the
    // built document, and values read back after a canonical
    // serialise/parse round-trip (what a consumer of the frozen
    // bytes will actually see).
    let direct = measure(&clip, doc);
    let round_tripped = parse(&to_d_json(&clip)).expect("own canonical output reparses");
    let via_text = measure(&round_tripped, doc);
    let max_err = direct.max(via_text);
    let band = if max_err < 1e-6 {
        "tier2-1e-6".to_string()
    } else {
        format!("tier2-{max_err:.1e}")
    };

    let freeze_sha = sha256_hex(to_d_json(&clip).as_bytes());
    if let Value::Obj(fields) = &mut clip {
        fields.push((
            "freeze".to_string(),
            Value::obj(vec![
                ("band", Value::Str(band.clone())),
                ("compiler", Value::Str(COMPILER.to_string())),
                ("sha256", Value::Str(freeze_sha.clone())),
            ]),
        ));
    }

    let (provenance_present, provenance_keys) = match &doc.provenance {
        Some(Value::Obj(fields)) => {
            let mut keys: Vec<String> = fields.iter().map(|(k, _)| k.clone()).collect();
            keys.sort();
            (true, keys)
        }
        _ => (false, Vec::new()),
    };
    let mut notes = vec![
        "the source track is named \"world\" but carries local (parent-relative) \
         rotations (proven from the client's own FK); the clip's rotation channels \
         carry those local values verbatim"
            .to_string(),
        "loop is null: the action file declares no cycle; a manifest cycle, when a \
         manifest is supplied, is reported by the CLI and never applied silently"
            .to_string(),
    ];
    if !provenance_present {
        notes.push(
            "the source carried no provenance block; the clip's provenance block \
             records null — the absence is stated, not papered over"
                .to_string(),
        );
    }
    if !doc.extra_top_level_keys.is_empty() {
        notes.push(format!(
            "top-level keys outside the contract's known set are not carried into \
             the clip: {}",
            doc.extra_top_level_keys.join(", ")
        ));
    }

    Conversion {
        clip,
        report: Report {
            name: name.to_string(),
            frames,
            channels: 23,
            keys: total_keys,
            rig,
            hierarchy,
            freeze_sha256: freeze_sha,
            band,
            max_roundtrip_error: max_err,
            provenance_present,
            provenance_keys,
            notes,
        },
    }
}

/// The conversion report as a d-json document (the CLI prints it).
pub fn report_json(report: &Report, doc: &MotionDoc) -> Value {
    Value::obj(vec![
        ("band", Value::Str(report.band.clone())),
        ("channels", Value::Int(report.channels as i64)),
        ("format", Value::Str("torogao-motion-clip/2".to_string())),
        ("fps", Value::Float(doc.fps)),
        ("frames", Value::Int(report.frames as i64)),
        ("freeze_sha256", Value::Str(report.freeze_sha256.clone())),
        ("hierarchy", report.hierarchy.clone()),
        ("keys", Value::Int(report.keys as i64)),
        (
            "max_roundtrip_error",
            Value::Float(report.max_roundtrip_error),
        ),
        ("name", Value::Str(report.name.clone())),
        (
            "notes",
            Value::Arr(report.notes.iter().map(|n| Value::Str(n.clone())).collect()),
        ),
        (
            "provenance",
            Value::obj(vec![
                ("carried_verbatim", Value::Bool(report.provenance_present)),
                (
                    "keys",
                    Value::Arr(
                        report
                            .provenance_keys
                            .iter()
                            .map(|k| Value::Str(k.clone()))
                            .collect(),
                    ),
                ),
            ]),
        ),
        (
            "rate",
            Value::obj(vec![
                ("den", Value::Int(doc.rate_den as i64)),
                ("num", Value::Int(doc.rate_num as i64)),
            ]),
        ),
        ("rig", Value::Str(report.rig.clone())),
        (
            "source",
            Value::obj(vec![
                (
                    "extra_top_level_keys",
                    Value::Arr(
                        doc.extra_top_level_keys
                            .iter()
                            .map(|k| Value::Str(k.clone()))
                            .collect(),
                    ),
                ),
                ("format", Value::Str(crate::motion::SCHEMA.to_string())),
                ("sha256", Value::Str(doc.source_sha256.clone())),
            ]),
        ),
    ])
}
