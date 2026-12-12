//! The pose library (hand-animation programme Rung H3,
//! DESIGN.md section 4): pose records with apply / blend /
//! flip over a versioned symmetry table.
//!
//! A pose record is a `torogao-motion-clip/2` document of
//! exactly one frame — the same shape as a Blender pose
//! asset, chosen so the two libraries convert losslessly.
//! This module is the operations half the format never
//! carried:
//!
//! - [`validate_pose_record`] — the pose-record census: a
//!   valid /2 document whose range is a single frame and
//!   whose every channel carries exactly one key, at that
//!   frame. Anything else refuses by name (`TG-POSE-*`).
//! - [`apply_pose`] — write the pose as keys at an integer
//!   frame of a working clip.
//! - [`blend_pose`] — write keys interpolated between the
//!   clip's evaluated pose at the target frame (the
//!   evaluator of record, [`crate::motion_clip_eval`]) and
//!   the library pose, at a stated rational factor
//!   `num / den`. The factor is an operation argument; only
//!   the resulting keys are stored, so no float time and no
//!   float factor ever enters a stored artefact. Rotation
//!   channels blend by the evaluator's own slerp (short
//!   arc); every other value blends componentwise.
//! - [`flip_pose`] — mirror a pose record through a
//!   [`crate::symmetry::SymmetryTable`]: pair swap plus the
//!   table's sign law. A joint channel the table does not
//!   know refuses BY NAME — a silent skip would author a
//!   half-flipped pose and call it the mirror.
//!
//! All three operations refuse a frozen target (editing a
//! frozen clip means thawing it first, per the format law),
//! append their provenance to the document's op log, and
//! re-validate the result through the /2 validator before
//! returning it: an operation that cannot produce a valid
//! document produces a refusal instead. Interpolation-mode
//! bookkeeping on inserted keys follows the validator's
//! tangent law exactly: a split segment keeps its mode, a
//! key inserted into a cubic segment carries explicit zero
//! tangents where the law requires them, and a key appended
//! at a clip's end is a final key (interp `step`).

use serde_json::{Map, Value};

use crate::error::{FormatResult, TorogaoError};
use crate::motion_clip::{validate_clip, validate_document};
use crate::motion_clip_eval::parse_clip2;
use crate::symmetry::{Mirror, SymmetryTable};

fn refuse<T>(code: &str, message: impl Into<String>) -> FormatResult<T> {
    Err(TorogaoError::new(code, message))
}

fn map_clip_error<T>(result: Result<T, crate::motion_clip::ClipError>) -> FormatResult<T> {
    result.map_err(|error| TorogaoError::new(error.code().to_string(), error.message().to_string()))
}

/// What the pose-record census established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoseReport {
    /// The pose record's document name.
    pub name: String,
    /// The rig identity the pose was authored against.
    pub rig: String,
    /// The pose's single frame.
    pub frame: i64,
    /// Channel count.
    pub channels: usize,
}

/// One channel's identity: the /2 target triple.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TargetKey {
    kind: String,
    name: String,
    property: String,
}

impl TargetKey {
    fn describe(&self) -> String {
        format!("{} {:?} {}", self.kind, self.name, self.property)
    }
}

fn target_of(channel: &Value) -> FormatResult<TargetKey> {
    let target = channel.get("target").and_then(Value::as_object);
    match target {
        Some(target) => {
            let field = |name: &str| target.get(name).and_then(Value::as_str).unwrap_or("");
            Ok(TargetKey {
                kind: field("kind").to_string(),
                name: field("name").to_string(),
                property: field("property").to_string(),
            })
        }
        None => refuse(
            "TG-POSE-CHANNEL-SHAPE",
            "a channel carries no target object",
        ),
    }
}

fn channels_of(doc: &Value) -> FormatResult<&Vec<Value>> {
    match doc.get("channels").and_then(Value::as_array) {
        Some(channels) => Ok(channels),
        None => refuse(
            "TG-POSE-CHANNEL-SHAPE",
            "the document carries no channels array",
        ),
    }
}

fn value_components(value: &Value) -> Option<Vec<f64>> {
    match value {
        Value::Number(number) => number.as_f64().map(|scalar| vec![scalar]),
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(item.as_f64()?);
            }
            Some(out)
        }
        _ => None,
    }
}

fn components_value(components: &[f64], scalar: bool) -> Value {
    if scalar {
        return Value::from(components[0]);
    }
    Value::Array(components.iter().map(|c| Value::from(*c)).collect())
}

/// The pose-record census. The document must first pass the
/// /2 validator; then: its range is a single frame, and
/// every channel carries exactly one key, at that frame.
/// Refusals name the pose record.
pub fn validate_pose_record(doc: &Value) -> FormatResult<PoseReport> {
    let report = map_clip_error(validate_document(doc))?;
    if report.range_start != report.range_end {
        return refuse(
            "TG-POSE-NOT-ONE-FRAME",
            format!(
                "pose record {:?} spans frames {}..={}, not a single frame",
                report.name, report.range_start, report.range_end
            ),
        );
    }
    let frame = report.range_start;
    for channel in channels_of(doc)? {
        let target = target_of(channel)?;
        let keys = channel.get("keys").and_then(Value::as_array);
        match keys {
            Some(keys)
                if keys.len() == 1
                    && keys[0].get("frame").and_then(Value::as_i64) == Some(frame) => {}
            Some(keys) => {
                return refuse(
                    "TG-POSE-CHANNEL-KEYS",
                    format!(
                        "pose record {:?} channel {} carries {} keys, not exactly one at frame {frame}",
                        report.name,
                        target.describe(),
                        keys.len()
                    ),
                );
            }
            None => {
                return refuse(
                    "TG-POSE-CHANNEL-SHAPE",
                    format!(
                        "pose record {:?} channel {} carries no keys array",
                        report.name,
                        target.describe()
                    ),
                );
            }
        }
    }
    Ok(PoseReport {
        name: report.name,
        rig: report.rig,
        frame,
        channels: report.channels,
    })
}

/// The single key of a pose channel (the census has already
/// established there is exactly one).
fn pose_key(channel: &Value) -> &Value {
    &channel["keys"][0]
}

fn append_op_log(doc: &mut Value, op: &str) {
    if let Some(log) = doc.get_mut("op_log").and_then(Value::as_array_mut) {
        let seq = log.len();
        let mut entry = Map::new();
        entry.insert("actor".to_string(), Value::String("converter".to_string()));
        entry.insert("op".to_string(), Value::String(op.to_string()));
        entry.insert("seq".to_string(), Value::from(seq));
        entry.insert(
            "session".to_string(),
            Value::String("pose-library".to_string()),
        );
        log.push(Value::Object(entry));
    }
}

fn check_working_clip(clip: &Value) -> FormatResult<crate::motion_clip::ClipReport> {
    let report = map_clip_error(validate_document(clip))?;
    if clip.get("freeze").is_some() {
        return refuse(
            "TG-POSE-FROZEN-CLIP",
            format!(
                "clip {:?} is frozen; pose operations edit working documents — thaw it (remove the freeze block) and re-freeze as a new revision",
                report.name
            ),
        );
    }
    Ok(report)
}

fn check_pose_and_frame(
    clip: &Value,
    pose: &Value,
    frame: i64,
) -> FormatResult<(crate::motion_clip::ClipReport, PoseReport)> {
    let clip_report = check_working_clip(clip)?;
    let pose_report = validate_pose_record(pose)?;
    if pose_report.rig != clip_report.rig {
        return refuse(
            "TG-POSE-RIG-MISMATCH",
            format!(
                "pose record {:?} is authored against rig {}, clip {:?} against rig {}",
                pose_report.name, pose_report.rig, clip_report.name, clip_report.rig
            ),
        );
    }
    if frame < clip_report.range_start || frame > clip_report.range_end {
        return refuse(
            "TG-POSE-FRAME-OUT-OF-RANGE",
            format!(
                "frame {frame} is outside clip {:?} range {}..={}",
                clip_report.name, clip_report.range_start, clip_report.range_end
            ),
        );
    }
    Ok((clip_report, pose_report))
}

/// Writes `value` as the key at `frame` in `channel`
/// (a /2 channel object), honouring the validator's
/// interp/tangent law as designed in the module docs.
fn write_key(channel: &mut Value, frame: i64, value: Value, pose_ref: Value) {
    let keys = channel
        .get_mut("keys")
        .and_then(Value::as_array_mut)
        .expect("a validated channel carries a keys array");
    if let Some(existing) = keys
        .iter_mut()
        .find(|key| key.get("frame").and_then(Value::as_i64) == Some(frame))
    {
        // Replacement: the segment structure is unchanged, so
        // interp and tangents stay; the value and the pose
        // provenance move.
        if let Some(object) = existing.as_object_mut() {
            object.insert("value".to_string(), value);
            object.insert("pose_ref".to_string(), pose_ref);
        }
        return;
    }
    let predecessor = keys
        .iter()
        .rev()
        .find(|key| {
            key.get("frame")
                .and_then(Value::as_i64)
                .is_some_and(|f| f < frame)
        })
        .map(|key| {
            (
                key.get("interp")
                    .and_then(Value::as_str)
                    .unwrap_or("step")
                    .to_string(),
                key.get("frame").and_then(Value::as_i64).unwrap_or(0),
            )
        });
    let has_successor = keys.iter().any(|key| {
        key.get("frame")
            .and_then(Value::as_i64)
            .is_some_and(|f| f > frame)
    });
    let width = match &value {
        Value::Array(items) => items.len(),
        _ => 1,
    };
    let zeros = Value::Array(vec![Value::from(0.0); width]);
    let mut key = Map::new();
    key.insert("frame".to_string(), Value::from(frame));
    let interp = if !has_successor {
        "step".to_string()
    } else if let Some((ref pred_interp, _)) = predecessor {
        pred_interp.clone()
    } else {
        "step".to_string()
    };
    if let Some((ref pred_interp, _)) = predecessor {
        if pred_interp == "cubic" {
            key.insert("in_tangent".to_string(), zeros.clone());
        }
    }
    if has_successor && interp == "cubic" {
        key.insert("out_tangent".to_string(), zeros);
    }
    key.insert("interp".to_string(), Value::String(interp));
    key.insert(
        "key_type".to_string(),
        Value::String("keyframe".to_string()),
    );
    key.insert("pose_ref".to_string(), pose_ref);
    key.insert("value".to_string(), value);
    keys.push(Value::Object(key));
    keys.sort_by_key(|key| key.get("frame").and_then(Value::as_i64).unwrap_or(i64::MAX));
}

fn pose_ref_value(pose_name: &str, blend: f64) -> Value {
    let mut pose_ref = Map::new();
    pose_ref.insert("blend".to_string(), Value::from(blend));
    pose_ref.insert("pose".to_string(), Value::String(pose_name.to_string()));
    Value::Object(pose_ref)
}

fn find_or_create_channel<'a>(clip: &'a mut Value, target: &TargetKey) -> &'a mut Value {
    let channels = clip
        .get_mut("channels")
        .and_then(Value::as_array_mut)
        .expect("a validated clip carries a channels array");
    let index = channels
        .iter()
        .position(|channel| target_of(channel).is_ok_and(|t| &t == target));
    if let Some(index) = index {
        return &mut channels[index];
    }
    let mut target_object = Map::new();
    target_object.insert("kind".to_string(), Value::String(target.kind.clone()));
    target_object.insert("name".to_string(), Value::String(target.name.clone()));
    target_object.insert(
        "property".to_string(),
        Value::String(target.property.clone()),
    );
    let mut channel = Map::new();
    channel.insert("keys".to_string(), Value::Array(Vec::new()));
    channel.insert("target".to_string(), Value::Object(target_object));
    channels.push(Value::Object(channel));
    let last = channels.len() - 1;
    &mut channels[last]
}

/// Applies a pose record to a working clip: the pose's
/// values are written as keys at `frame` (an integer frame
/// inside the clip's range), one per pose channel, each key
/// citing the pose as its `pose_ref` provenance at blend 1.
/// Channels the clip does not carry yet are created. The
/// result is re-validated before it is returned.
pub fn apply_pose(clip: &Value, pose: &Value, frame: i64) -> FormatResult<Value> {
    let (clip_report, pose_report) = check_pose_and_frame(clip, pose, frame)?;
    let mut out = clip.clone();
    for channel in channels_of(pose)?.clone() {
        let target = target_of(&channel)?;
        if target.kind == "part_set" {
            return refuse(
                "TG-POSE-UNSUPPORTED-KIND",
                format!(
                    "pose record {:?} channel {} is a part-set channel; pose operations carry numeric channels only",
                    pose_report.name,
                    target.describe()
                ),
            );
        }
        let value = pose_key(&channel)["value"].clone();
        let target_channel = find_or_create_channel(&mut out, &target);
        write_key(
            target_channel,
            frame,
            value,
            pose_ref_value(&pose_report.name, 1.0),
        );
    }
    append_op_log(
        &mut out,
        &format!("apply pose {} at frame {frame}", pose_report.name),
    );
    let _ = clip_report;
    map_clip_error(validate_document(&out))?;
    Ok(out)
}

/// Short-arc slerp, operation-for-operation the evaluator's
/// own (see `motion_clip_eval`): blend uses the playback
/// law, not a second interpolation.
fn slerp(a: &[f64], b: &[f64], t: f64) -> Vec<f64> {
    let norm = |q: &[f64]| {
        let len = q.iter().map(|c| c * c).sum::<f64>().sqrt();
        if len == 0.0 {
            vec![0.0, 0.0, 0.0, 1.0]
        } else {
            q.iter().map(|c| c / len).collect::<Vec<f64>>()
        }
    };
    let a = norm(a);
    let mut b = norm(b);
    let mut dot: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    if dot < 0.0 {
        dot = -dot;
        b = b.iter().map(|c| -c).collect();
    }
    if dot > 0.9995 {
        let blended: Vec<f64> = a
            .iter()
            .zip(b.iter())
            .map(|(x, y)| x + t * (y - x))
            .collect();
        return norm(&blended);
    }
    let theta = dot.clamp(-1.0, 1.0).acos();
    let sin_theta = theta.sin();
    let wa = ((1.0 - t) * theta).sin() / sin_theta;
    let wb = (t * theta).sin() / sin_theta;
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| wa * x + wb * y)
        .collect()
}

/// Blends a pose record into a working clip at `frame`: for
/// each pose channel, the clip's evaluated value at `frame`
/// (the evaluator of record over the clip as given) is
/// interpolated toward the pose value at the rational factor
/// `num / den` — 0 writes the current value, 1 writes the
/// pose value exactly — and the result is written as a key
/// citing the pose at that blend. A pose channel the clip
/// does not carry has no current value to blend from and
/// refuses BY NAME.
pub fn blend_pose(
    clip: &Value,
    pose: &Value,
    frame: i64,
    num: u64,
    den: u64,
) -> FormatResult<Value> {
    if den == 0 || num > den {
        return refuse(
            "TG-POSE-BLEND-FACTOR",
            format!(
                "blend factor {num}/{den} is outside 0..=1 (a rational with 0 <= num <= den, den >= 1)"
            ),
        );
    }
    let (_, pose_report) = check_pose_and_frame(clip, pose, frame)?;
    let factor = num as f64 / den as f64;
    // The current pose, from the evaluator of record.
    let clip_bytes = serde_json::to_vec(clip).map_err(|error| {
        TorogaoError::new(
            "TG-POSE-INTERNAL",
            format!("clip re-serialisation failed: {error}"),
        )
    })?;
    let parsed = parse_clip2(&clip_bytes)?;
    let mut out = clip.clone();
    for channel in channels_of(pose)?.clone() {
        let target = target_of(&channel)?;
        if target.kind == "part_set" {
            return refuse(
                "TG-POSE-UNSUPPORTED-KIND",
                format!(
                    "pose record {:?} channel {} is a part-set channel; pose operations carry numeric channels only",
                    pose_report.name,
                    target.describe()
                ),
            );
        }
        let pose_value = &pose_key(&channel)["value"];
        let pose_components = value_components(pose_value).ok_or_else(|| {
            TorogaoError::new(
                "TG-POSE-VALUE-SHAPE",
                format!(
                    "pose record {:?} channel {} carries a non-numeric value",
                    pose_report.name,
                    target.describe()
                ),
            )
        })?;
        let current = parsed
            .channels
            .iter()
            .find(|candidate| {
                let kind = match candidate.target.kind {
                    crate::motion_clip_eval::TargetKind::Joint => "joint",
                    crate::motion_clip_eval::TargetKind::Morph => "morph",
                    crate::motion_clip_eval::TargetKind::Parameter => "parameter",
                    crate::motion_clip_eval::TargetKind::PartSet => "part_set",
                };
                kind == target.kind
                    && candidate.target.name == target.name
                    && candidate.target.property == target.property
            })
            .map(|candidate| candidate.sample(frame as f64));
        let Some(current) = current else {
            return refuse(
                "TG-POSE-BLEND-NO-CURRENT",
                format!(
                    "clip carries no channel {} to blend pose record {:?} from at frame {frame}",
                    target.describe(),
                    pose_report.name
                ),
            );
        };
        if current.len() != pose_components.len() {
            return refuse(
                "TG-POSE-VALUE-SHAPE",
                format!(
                    "pose record {:?} channel {} has {} components, the clip channel has {}",
                    pose_report.name,
                    target.describe(),
                    pose_components.len(),
                    current.len()
                ),
            );
        }
        let blended = if target.property == "rotation" && pose_components.len() == 4 {
            slerp(&current, &pose_components, factor)
        } else {
            current
                .iter()
                .zip(pose_components.iter())
                .map(|(a, b)| a + (b - a) * factor)
                .collect::<Vec<f64>>()
        };
        let scalar = pose_value.is_number();
        let target_channel = find_or_create_channel(&mut out, &target);
        write_key(
            target_channel,
            frame,
            components_value(&blended, scalar),
            pose_ref_value(&pose_report.name, factor),
        );
    }
    append_op_log(
        &mut out,
        &format!(
            "blend pose {} at frame {frame} by {num}/{den}",
            pose_report.name
        ),
    );
    map_clip_error(validate_document(&out))?;
    Ok(out)
}

fn negate_components(value: &Value, indices: &[usize]) -> FormatResult<Value> {
    if indices.is_empty() {
        return Ok(value.clone());
    }
    let mut components = value_components(value).ok_or_else(|| {
        TorogaoError::new(
            "TG-POSE-VALUE-SHAPE",
            "a pose value to mirror is not numeric".to_string(),
        )
    })?;
    for &index in indices {
        if index >= components.len() {
            return refuse(
                "TG-POSE-VALUE-SHAPE",
                format!(
                    "mirror index {index} is outside a {}-component value",
                    components.len()
                ),
            );
        }
        components[index] = -components[index];
    }
    Ok(components_value(&components, value.is_number()))
}

/// Flips a pose record through a symmetry table: every
/// joint channel is renamed to its mirror (pair partner or
/// centre) and its value mirrored by the table's sign law
/// for the channel's property; morph and parameter channels
/// are renamed through the table's channel pairs (a
/// symmetric single keeps its name) with values unchanged.
/// The flipped record cites the table and its version in
/// its op log. Flip is an involution: flipping the result
/// through the same table returns the original record's
/// channel values exactly.
pub fn flip_pose(pose: &Value, table: &SymmetryTable) -> FormatResult<Value> {
    let pose_report = validate_pose_record(pose)?;
    if pose_report.rig != table.rig {
        return refuse(
            "TG-POSE-RIG-MISMATCH",
            format!(
                "pose record {:?} is authored against rig {}, symmetry table {:?} version {} serves rig {}",
                pose_report.name, pose_report.rig, table.table, table.version, table.rig
            ),
        );
    }
    let mut out = pose.clone();
    let channels = out
        .get_mut("channels")
        .and_then(Value::as_array_mut)
        .expect("a validated pose record carries a channels array");
    for channel in channels.iter_mut() {
        let target = target_of(channel)?;
        let (new_name, negate) = match target.kind.as_str() {
            "joint" => match table.mirror_joint(&target.name) {
                Some(Mirror::Paired(partner)) => (partner, true),
                Some(Mirror::Centre) => (target.name.clone(), true),
                None => {
                    return refuse(
                        "TG-POSE-FLIP-UNKNOWN-JOINT",
                        format!(
                            "pose record {:?} joint {:?} is not in symmetry table {:?} version {} (no pair, no centre entry); flip refused rather than half-flipping the pose",
                            pose_report.name, target.name, table.table, table.version
                        ),
                    );
                }
            },
            "morph" | "parameter" => (table.mirror_channel(&target.name), false),
            other => {
                return refuse(
                    "TG-POSE-UNSUPPORTED-KIND",
                    format!(
                        "pose record {:?} channel {} has kind {other:?}; flip carries joint, morph, and parameter channels",
                        pose_report.name,
                        target.describe()
                    ),
                );
            }
        };
        if let Some(target_object) = channel.get_mut("target").and_then(Value::as_object_mut) {
            target_object.insert("name".to_string(), Value::String(new_name));
        }
        if negate {
            let indices: &[usize] = match target.property.as_str() {
                "translation" => &table.translation_negate,
                "rotation" => &table.rotation_quat_negate,
                "scale" => &table.scale_negate,
                _ => &[],
            };
            let key = &mut channel["keys"][0];
            let mirrored = negate_components(&key["value"], indices)?;
            if let Some(object) = key.as_object_mut() {
                object.insert("value".to_string(), mirrored);
            }
        }
    }
    append_op_log(
        &mut out,
        &format!(
            "flip via {} version {} (table digest {})",
            crate::symmetry::SYMMETRY_TABLE_FORMAT,
            table.version,
            &table.digest[..16]
        ),
    );
    map_clip_error(validate_document(&out))?;
    Ok(out)
}

/// Validates pose-record bytes end to end (the byte-level
/// entry a converter calls): parse, then the census.
pub fn validate_pose_record_bytes(bytes: &[u8]) -> FormatResult<PoseReport> {
    let report = map_clip_error(validate_clip(bytes))?;
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        TorogaoError::new(
            "TG-POSE-NOT-JSON",
            format!("pose record is not JSON: {error}"),
        )
    })?;
    let _ = report;
    validate_pose_record(&doc)
}
