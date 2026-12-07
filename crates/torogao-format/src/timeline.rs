//! The `torogao-timeline/1` prototype: a textual, time-stamped
//! segment view over `torogao-motion-clip/2` documents.
//!
//! Adapted from TiMo (Ou et al., arXiv:2612.06805, "Timeline as
//! Interface"): TiMo's interface is an ordered list of
//! time-stamped segment descriptions serving both generation
//! (segments at user-specified times compile to motion) and
//! understanding (motion decomposes into the same timeline).
//! TiMo's segments carry free-form natural-language text and a
//! neural model supplies the motion; the estate adaptation
//! keeps the interface shape — an ordered, time-stamped segment
//! list with a free-form `desc` per segment — and adds the
//! layer a deterministic format requires: each segment also
//! carries the exact key rows (target + verbatim key object)
//! whose frames open inside its span, so both directions are
//! mechanical and the round-trip is a gate, not a hope.
//!
//! The contract, stated once and held everywhere below:
//!
//! - UP ([`decompose_clip`]): a clip is validated by the real
//!   motion-clip validator first; an invalid clip decomposes
//!   never. Segment boundaries are the sorted union of the
//!   range start, every key frame, and the range end. A key
//!   belongs to the segment starting at its frame; a key at
//!   the range end belongs to the final segment. `desc` is a
//!   deterministic generated label (see [`generated_desc`]):
//!   the decomposition of record, reproducible byte for byte.
//!   When the clip carries a `segments` annotation (the
//!   motion-clip/2 amendment, 2026-12-07), the annotation's
//!   spans and descriptions are the decomposition's own —
//!   the annotation is the authored segmentation of record —
//!   and key rows are bucketed by span containment instead.
//! - DOWN ([`compile_timeline`]): segments must tile the clip
//!   range exactly — an overlap refuses as
//!   `TG-TIMELINE-SEGMENT-OVERLAP`, a gap as
//!   `TG-TIMELINE-SEGMENT-GAP`, by name, before any assembly.
//!   The assembled document is validated by the real
//!   motion-clip validator, and a declared freeze is applied
//!   through the real [`freeze_document`], so a compiled clip
//!   is a clip in full standing. The compiled clip carries a
//!   `segments` annotation exactly when the timeline's spans
//!   or descriptions carry something decomposition could not
//!   regenerate (a free-authored `desc`, or a segmentation
//!   coarser than the key-frame union); a timeline that is
//!   exactly the generated decomposition compiles to the
//!   plain clip, byte for byte as before the amendment.
//! - Round-trip: clip -> timeline -> clip reproduces the
//!   canonical bytes exactly (the freeze digest, a derived
//!   value, is recomputed and compared, never carried).
//!   Timeline -> clip -> timeline is a fixed point outright:
//!   authored spans and descriptions ride the compiled clip
//!   as its annotation and return verbatim. Decomposition of
//!   a clip carrying no annotation still yields the generated
//!   segmentation (the key-frame union, generated labels) —
//!   the annotation is the only carrier of an authored one.
//!   [`diff_timelines`] names any divergence, per segment,
//!   never averaged away.

use std::collections::BTreeSet;
use std::fmt;

use serde_json::{Map, Value};

use crate::jsonfmt::to_d_json;
use crate::motion_clip::{ClipError, freeze_document, validate_document};

/// The format stamp for timeline documents.
pub const TIMELINE_FORMAT: &str = "torogao-timeline/1";

/// The byte cap on a segment's free-form description.
pub const TIMELINE_DESC_BYTES_MAX: usize = 1024;

/// The cap on segments in one timeline document.
pub const TIMELINE_SEGMENTS_MAX: usize = 65_536;

/// A typed refusal from the timeline layer: a stable
/// `TG-TIMELINE-` code (or a motion-clip validator code,
/// propagated unchanged) plus a human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineError {
    code: String,
    message: String,
}

impl TimelineError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> TimelineError {
        TimelineError {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for TimelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for TimelineError {}

impl From<ClipError> for TimelineError {
    fn from(error: ClipError) -> TimelineError {
        TimelineError::new(error.code(), error.message())
    }
}

/// The result type every timeline operation returns.
pub type TimelineResult<T> = Result<T, TimelineError>;

fn timeline_error(code: impl Into<String>, message: impl Into<String>) -> TimelineError {
    TimelineError::new(code, message)
}

/// The identity of a channel target as one comparable string:
/// `kind name property` (the triple the clip validator itself
/// treats as a channel's identity).
fn target_identity(target: &Value) -> Option<String> {
    let object = target.as_object()?;
    let kind = object.get("kind")?.as_str()?;
    let name = object.get("name")?.as_str()?;
    let property = object.get("property")?.as_str()?;
    Some(format!("{kind} {name} {property}"))
}

/// The deterministic generated label for one segment, from its
/// key rows in row order: `Name.property:key_type@frame` per
/// row, joined by `; `. A segment opening no keys is labelled
/// `(no keys open)` — a held span, named as one.
pub fn generated_desc(rows: &[Value]) -> String {
    if rows.is_empty() {
        return "(no keys open)".to_string();
    }
    let mut parts = Vec::with_capacity(rows.len());
    for row in rows {
        let target = row.get("target");
        let name = target
            .and_then(|target| target.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("?");
        let property = target
            .and_then(|target| target.get("property"))
            .and_then(Value::as_str)
            .unwrap_or("?");
        let key = row.get("key");
        let key_type = key
            .and_then(|key| key.get("key_type"))
            .and_then(Value::as_str)
            .unwrap_or("key");
        let frame = key
            .and_then(|key| key.get("frame"))
            .and_then(Value::as_i64)
            .unwrap_or(-1);
        parts.push(format!("{name}.{property}:{key_type}@{frame}"));
    }
    parts.join("; ")
}

/// UP: decomposes a motion-clip document into its timeline.
/// The clip is validated by the real validator first; the
/// decomposition of an invalid clip is a refusal carrying the
/// validator's own code.
pub fn decompose_clip(doc: &Value) -> TimelineResult<Value> {
    let report = validate_document(doc)?;
    let root = doc.as_object().expect("validated as an object");

    // The boundary set: range ends plus every key frame.
    let mut boundaries: BTreeSet<i64> = BTreeSet::new();
    boundaries.insert(report.range_start);
    boundaries.insert(report.range_end);
    let channels = root
        .get("channels")
        .and_then(Value::as_array)
        .expect("validated as an array");
    // Key rows per channel, in document order.
    let mut channel_rows: Vec<Vec<(i64, Value)>> = Vec::with_capacity(channels.len());
    for channel in channels {
        let target = channel.get("target").expect("validated").clone();
        let keys = channel
            .get("keys")
            .and_then(Value::as_array)
            .expect("validated");
        let mut rows = Vec::with_capacity(keys.len());
        for key in keys {
            let frame = key.get("frame").and_then(Value::as_i64).expect("validated");
            boundaries.insert(frame);
            rows.push((
                frame,
                serde_json::json!({"target": target, "key": key.clone()}),
            ));
        }
        channel_rows.push(rows);
    }
    // The segments annotation, when the clip carries one:
    // the validator has already established that its spans
    // tile the range and its descriptions are bounded, so the
    // entries are read directly. The annotation's spans and
    // descriptions are the decomposition's own.
    let annotation: Option<Vec<(i64, i64, String)>> = root
        .get("segments")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .map(|entry| {
                    (
                        entry
                            .get("start")
                            .and_then(Value::as_i64)
                            .expect("validated"),
                        entry.get("end").and_then(Value::as_i64).expect("validated"),
                        entry
                            .get("desc")
                            .and_then(Value::as_str)
                            .expect("validated")
                            .to_string(),
                    )
                })
                .collect()
        });

    let bounds: Vec<i64> = boundaries.into_iter().collect();

    // Segment spans: the annotation's spans when annotated;
    // otherwise consecutive boundary pairs (a single-frame
    // range yields one degenerate span carrying every key).
    let spans: Vec<(i64, i64)> = match &annotation {
        Some(entries) => entries
            .iter()
            .map(|(start, end, _)| (*start, *end))
            .collect(),
        None if bounds.len() < 2 => vec![(report.range_start, report.range_end)],
        None => bounds.windows(2).map(|pair| (pair[0], pair[1])).collect(),
    };
    let mut segment_rows: Vec<Vec<Value>> = vec![Vec::new(); spans.len()];
    for rows in channel_rows.iter() {
        for (frame, row) in rows {
            // The segment holding the key: at the range end,
            // the final segment; under an annotation, the span
            // containing the frame; otherwise the segment
            // starting at the key's frame.
            let index = if *frame == report.range_end {
                spans.len() - 1
            } else if annotation.is_some() {
                spans
                    .iter()
                    .position(|(start, end)| start <= frame && frame < end)
                    .expect("the annotation tiles the range; every frame is covered")
            } else {
                spans
                    .iter()
                    .position(|(start, _)| start == frame)
                    .expect("every key frame is a boundary")
            };
            segment_rows[index].push(row.clone());
        }
    }
    // Rows were pushed channel by channel; within a segment the
    // row order is channel order, which is the order pushed.
    let mut segments = Vec::with_capacity(spans.len());
    for (index, (start, end)) in spans.iter().enumerate() {
        let rows = std::mem::take(&mut segment_rows[index]);
        let desc = match &annotation {
            Some(entries) => entries[index].2.clone(),
            None => generated_desc(&rows),
        };
        segments.push(serde_json::json!({
            "start": start,
            "end": end,
            "desc": desc,
            "keys": rows,
        }));
    }

    // The header: the clip's own fields, carried presence-
    // faithfully (a field the clip omits, the header omits).
    let mut header = Map::new();
    for field in ["name", "rig", "rate", "range"] {
        header.insert(
            field.to_string(),
            root.get(field).expect("validated").clone(),
        );
    }
    if let Some(loop_value) = root.get("loop") {
        header.insert("loop".to_string(), loop_value.clone());
    }
    let targets: Vec<Value> = channels
        .iter()
        .map(|channel| channel.get("target").expect("validated").clone())
        .collect();
    header.insert("channels".to_string(), Value::Array(targets));
    if let Some(shaders) = root.get("shaders") {
        header.insert("shaders".to_string(), shaders.clone());
    }
    header.insert(
        "op_log".to_string(),
        root.get("op_log").expect("validated").clone(),
    );
    if let Some(freeze) = root.get("freeze") {
        // The digest is derived, never carried: compiler and
        // band are the freeze's identity for recompilation.
        let mut freeze_header = Map::new();
        freeze_header.insert(
            "compiler".to_string(),
            freeze.get("compiler").expect("validated").clone(),
        );
        freeze_header.insert(
            "band".to_string(),
            freeze.get("band").expect("validated").clone(),
        );
        header.insert("freeze".to_string(), Value::Object(freeze_header));
    }

    Ok(serde_json::json!({
        "format": TIMELINE_FORMAT,
        "clip": Value::Object(header),
        "segments": segments,
    }))
}

/// Reads a required integer frame field from a timeline
/// object, refusing by name.
fn required_frame_field(
    object: &Map<String, Value>,
    field: &str,
    context: &str,
) -> TimelineResult<i64> {
    match object.get(field) {
        Some(value) => value.as_i64().ok_or_else(|| {
            timeline_error(
                "TG-TIMELINE-FRAME",
                format!("{context} field {field} is not an integer frame"),
            )
        }),
        None => Err(timeline_error(
            "TG-TIMELINE-MISSING-FIELD",
            format!("{context} carries no {field} field"),
        )),
    }
}

/// DOWN: compiles a timeline document into a motion-clip
/// document. Segment tiling is checked first and refuses by
/// name; the assembled document is then held to the real
/// motion-clip validator, and a declared freeze is applied
/// through the real freeze path.
pub fn compile_timeline(doc: &Value) -> TimelineResult<Value> {
    let root = doc.as_object().ok_or_else(|| {
        timeline_error(
            "TG-TIMELINE-NOT-OBJECT",
            "the document root is not an object",
        )
    })?;
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == TIMELINE_FORMAT => {}
        Some(token) => {
            return Err(timeline_error(
                "TG-TIMELINE-FORMAT",
                format!("format stamp is {token:?}, not {TIMELINE_FORMAT:?}"),
            ));
        }
        None => {
            return Err(timeline_error(
                "TG-TIMELINE-FORMAT",
                "the format field is missing or not a string",
            ));
        }
    }
    let header = root
        .get("clip")
        .and_then(Value::as_object)
        .ok_or_else(|| timeline_error("TG-TIMELINE-HEADER", "the clip header is missing"))?;
    let range = header
        .get("range")
        .and_then(Value::as_object)
        .ok_or_else(|| timeline_error("TG-TIMELINE-HEADER", "the header range is missing"))?;
    let range_start = required_frame_field(range, "start", "header range")?;
    let range_end = required_frame_field(range, "end", "header range")?;
    let channel_targets = header
        .get("channels")
        .and_then(Value::as_array)
        .ok_or_else(|| timeline_error("TG-TIMELINE-HEADER", "the header channels are missing"))?;
    let mut channel_order: Vec<String> = Vec::with_capacity(channel_targets.len());
    for target in channel_targets {
        let identity = target_identity(target).ok_or_else(|| {
            timeline_error(
                "TG-TIMELINE-HEADER",
                "a header channel target is not a kind/name/property triple",
            )
        })?;
        if channel_order.contains(&identity) {
            return Err(timeline_error(
                "TG-TIMELINE-HEADER",
                format!("header channel {identity} is declared twice"),
            ));
        }
        channel_order.push(identity);
    }

    let segments = root
        .get("segments")
        .and_then(Value::as_array)
        .ok_or_else(|| timeline_error("TG-TIMELINE-SEGMENTS", "the segments are missing"))?;
    if segments.is_empty() {
        return Err(timeline_error(
            "TG-TIMELINE-SEGMENTS-EMPTY",
            "the timeline carries no segments",
        ));
    }
    if segments.len() > TIMELINE_SEGMENTS_MAX {
        return Err(timeline_error(
            "TG-TIMELINE-TOO-MANY-SEGMENTS",
            format!(
                "{} segments, over the {TIMELINE_SEGMENTS_MAX} limit",
                segments.len()
            ),
        ));
    }

    // Tiling: the segments must cover the range exactly, in
    // order, sharing only endpoints.
    let mut expected_start = range_start;
    for (index, segment) in segments.iter().enumerate() {
        let segment = segment.as_object().ok_or_else(|| {
            timeline_error(
                "TG-TIMELINE-SEGMENTS",
                format!("segment {index} is not an object"),
            )
        })?;
        let start = required_frame_field(segment, "start", &format!("segment {index}"))?;
        let end = required_frame_field(segment, "end", &format!("segment {index}"))?;
        if start < expected_start {
            return Err(timeline_error(
                "TG-TIMELINE-SEGMENT-OVERLAP",
                format!(
                    "segment {index} starts at {start}, before the previous segment ends at {expected_start}"
                ),
            ));
        }
        if start > expected_start {
            return Err(timeline_error(
                "TG-TIMELINE-SEGMENT-GAP",
                format!(
                    "segment {index} starts at {start}, leaving {expected_start}..{start} uncovered"
                ),
            ));
        }
        if end < start || (end == start && segments.len() > 1) {
            return Err(timeline_error(
                "TG-TIMELINE-SEGMENT-SPAN",
                format!("segment {index} span {start}..{end} is empty or inverted"),
            ));
        }
        expected_start = end;
    }
    if expected_start != range_end {
        return Err(timeline_error(
            "TG-TIMELINE-SEGMENT-GAP",
            format!(
                "the segments end at {expected_start}, leaving the range end {range_end} uncovered"
            ),
        ));
    }

    // Key rows: checked against their segment and the header's
    // channel list, collected per channel.
    let mut keys_by_channel: Vec<Vec<Value>> = vec![Vec::new(); channel_order.len()];
    let mut seen_keys: Vec<(String, i64)> = Vec::new();
    let last_index = segments.len() - 1;
    for (index, segment) in segments.iter().enumerate() {
        let segment = segment.as_object().expect("checked above");
        let start = segment["start"].as_i64().expect("checked");
        let end = segment["end"].as_i64().expect("checked");
        match segment.get("desc") {
            Some(Value::String(text)) if text.len() <= TIMELINE_DESC_BYTES_MAX => {}
            Some(Value::String(text)) => {
                return Err(timeline_error(
                    "TG-TIMELINE-DESC",
                    format!(
                        "segment {index} desc is {} bytes, over the {TIMELINE_DESC_BYTES_MAX} byte cap",
                        text.len()
                    ),
                ));
            }
            _ => {
                return Err(timeline_error(
                    "TG-TIMELINE-DESC",
                    format!("segment {index} carries no desc string"),
                ));
            }
        }
        let rows = segment
            .get("keys")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                timeline_error(
                    "TG-TIMELINE-KEYS",
                    format!("segment {index} keys are missing"),
                )
            })?;
        for (row_index, row) in rows.iter().enumerate() {
            let context = format!("segment {index} key row {row_index}");
            let target = row.get("target").ok_or_else(|| {
                timeline_error("TG-TIMELINE-KEYS", format!("{context} carries no target"))
            })?;
            let identity = target_identity(target).ok_or_else(|| {
                timeline_error(
                    "TG-TIMELINE-KEYS",
                    format!("{context} target is not a kind/name/property triple"),
                )
            })?;
            let channel_index = channel_order
                .iter()
                .position(|known| known == &identity)
                .ok_or_else(|| {
                    timeline_error(
                        "TG-TIMELINE-TARGET-UNKNOWN",
                        format!("{context} targets {identity}, which the header does not declare"),
                    )
                })?;
            let key = row.get("key").ok_or_else(|| {
                timeline_error("TG-TIMELINE-KEYS", format!("{context} carries no key"))
            })?;
            let frame = key.get("frame").and_then(Value::as_i64).ok_or_else(|| {
                timeline_error(
                    "TG-TIMELINE-KEY-FRAME",
                    format!("{context} key carries no integer frame"),
                )
            })?;
            let in_span = (start <= frame && frame < end) || (index == last_index && frame == end);
            if !in_span {
                return Err(timeline_error(
                    "TG-TIMELINE-KEY-FRAME",
                    format!(
                        "{context} key frame {frame} is outside its segment span {start}..{end}"
                    ),
                ));
            }
            if seen_keys.contains(&(identity.clone(), frame)) {
                return Err(timeline_error(
                    "TG-TIMELINE-KEY-DUP",
                    format!("{context} duplicates the key for {identity} at frame {frame}"),
                ));
            }
            seen_keys.push((identity, frame));
            keys_by_channel[channel_index].push(key.clone());
        }
    }

    // Assembly: channels in header order, keys sorted by frame.
    let mut channels = Vec::with_capacity(channel_targets.len());
    for (index, target) in channel_targets.iter().enumerate() {
        let mut keys = std::mem::take(&mut keys_by_channel[index]);
        keys.sort_by_key(|key| key.get("frame").and_then(Value::as_i64).unwrap_or(0));
        channels.push(serde_json::json!({"target": target.clone(), "keys": keys}));
    }
    let mut clip = Map::new();
    clip.insert(
        "format".to_string(),
        Value::String(crate::motion_clip::MOTION_CLIP_FORMAT.to_string()),
    );
    for field in ["name", "rig", "rate", "range"] {
        let value = header.get(field).ok_or_else(|| {
            timeline_error(
                "TG-TIMELINE-HEADER",
                format!("the header carries no {field} field"),
            )
        })?;
        clip.insert(field.to_string(), value.clone());
    }
    if let Some(loop_value) = header.get("loop") {
        clip.insert("loop".to_string(), loop_value.clone());
    }
    clip.insert("channels".to_string(), Value::Array(channels));
    if let Some(shaders) = header.get("shaders") {
        clip.insert("shaders".to_string(), shaders.clone());
    }
    let op_log = header.get("op_log").ok_or_else(|| {
        timeline_error("TG-TIMELINE-HEADER", "the header carries no op_log field")
    })?;
    clip.insert("op_log".to_string(), op_log.clone());
    let mut clip = Value::Object(clip);

    // The real validator is the gate: a compiled document that
    // is not a clip in full standing does not leave this
    // function as one.
    validate_document(&clip)?;

    // Annotation carriage (FORMATS.md amendment, 2026-12-07):
    // the compiled clip carries a `segments` annotation exactly
    // when the timeline's spans or descriptions carry something
    // the generated decomposition could not regenerate — a
    // free-authored desc, or a segmentation coarser than the
    // key-frame union. A timeline that is exactly the generated
    // decomposition compiles to the plain clip, byte for byte
    // as before the amendment, so unannotated clips (every
    // committed golden among them) round-trip unchanged.
    let triples = |segments: &[Value]| -> Vec<(i64, i64, String)> {
        segments
            .iter()
            .map(|segment| {
                (
                    segment
                        .get("start")
                        .and_then(Value::as_i64)
                        .expect("checked above"),
                    segment
                        .get("end")
                        .and_then(Value::as_i64)
                        .expect("checked above"),
                    segment
                        .get("desc")
                        .and_then(Value::as_str)
                        .expect("checked above")
                        .to_string(),
                )
            })
            .collect()
    };
    let generated = decompose_clip(&clip)?;
    let generated_segments = generated
        .get("segments")
        .and_then(Value::as_array)
        .expect("a decomposition carries segments");
    if triples(segments) != triples(generated_segments) {
        let annotation: Vec<Value> = segments
            .iter()
            .map(|segment| {
                serde_json::json!({
                    "start": segment.get("start").expect("checked above"),
                    "end": segment.get("end").expect("checked above"),
                    "desc": segment.get("desc").expect("checked above"),
                })
            })
            .collect();
        clip.as_object_mut()
            .expect("assembled as an object")
            .insert("segments".to_string(), Value::Array(annotation));
        // The annotated document is held to the validator
        // again: the annotation census gates the freeze below.
        validate_document(&clip)?;
    }
    match header.get("freeze") {
        None => Ok(clip),
        Some(freeze) => {
            let compiler = freeze
                .get("compiler")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    timeline_error(
                        "TG-TIMELINE-HEADER",
                        "the header freeze carries no compiler string",
                    )
                })?;
            let band = freeze.get("band").and_then(Value::as_str).ok_or_else(|| {
                timeline_error(
                    "TG-TIMELINE-HEADER",
                    "the header freeze carries no band string",
                )
            })?;
            Ok(freeze_document(&clip, compiler, band)?)
        }
    }
}

/// The per-segment, per-key accounting between two timelines:
/// one line per divergence, naming the segment span, the
/// channel, and the frame. An empty result is an exact match
/// of boundaries, descriptions, and key rows.
pub fn diff_timelines(a: &Value, b: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    let segments_a = a.get("segments").and_then(Value::as_array);
    let segments_b = b.get("segments").and_then(Value::as_array);
    let (segments_a, segments_b) = match (segments_a, segments_b) {
        (Some(a), Some(b)) => (a, b),
        _ => return vec!["segments missing on one side".to_string()],
    };
    if segments_a.len() != segments_b.len() {
        lines.push(format!(
            "segment count differs: {} != {}",
            segments_a.len(),
            segments_b.len()
        ));
    }
    for (index, (segment_a, segment_b)) in segments_a.iter().zip(segments_b.iter()).enumerate() {
        let span = |segment: &Value| {
            format!(
                "[{}..{}]",
                segment.get("start").and_then(Value::as_i64).unwrap_or(-1),
                segment.get("end").and_then(Value::as_i64).unwrap_or(-1)
            )
        };
        if span(segment_a) != span(segment_b) {
            lines.push(format!(
                "segment {index} span differs: {} != {}",
                span(segment_a),
                span(segment_b)
            ));
            continue;
        }
        let span_text = span(segment_a);
        if segment_a.get("desc") != segment_b.get("desc") {
            lines.push(format!(
                "segment {index} {span_text}: desc differs: {:?} != {:?}",
                segment_a.get("desc").and_then(Value::as_str).unwrap_or(""),
                segment_b.get("desc").and_then(Value::as_str).unwrap_or("")
            ));
        }
        let rows_of = |segment: &Value| -> Vec<(String, i64, String)> {
            let mut rows: Vec<(String, i64, String)> = segment
                .get("keys")
                .and_then(Value::as_array)
                .map(|keys| {
                    keys.iter()
                        .map(|row| {
                            (
                                target_identity(row.get("target").unwrap_or(&Value::Null))
                                    .unwrap_or_default(),
                                row.get("key")
                                    .and_then(|key| key.get("frame"))
                                    .and_then(Value::as_i64)
                                    .unwrap_or(-1),
                                to_d_json(row.get("key").unwrap_or(&Value::Null)),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            rows.sort();
            rows
        };
        let rows_a = rows_of(segment_a);
        let rows_b = rows_of(segment_b);
        for row_a in &rows_a {
            match rows_b
                .iter()
                .find(|row_b| row_b.0 == row_a.0 && row_b.1 == row_a.1)
            {
                None => lines.push(format!(
                    "segment {index} {span_text}: key {} @{} present only in the first timeline",
                    row_a.0, row_a.1
                )),
                Some(row_b) if row_b.2 != row_a.2 => lines.push(format!(
                    "segment {index} {span_text}: key {} @{} differs: {} != {}",
                    row_a.0, row_a.1, row_a.2, row_b.2
                )),
                _ => {}
            }
        }
        for row_b in &rows_b {
            if !rows_a
                .iter()
                .any(|row_a| row_a.0 == row_b.0 && row_a.1 == row_b.1)
            {
                lines.push(format!(
                    "segment {index} {span_text}: key {} @{} present only in the second timeline",
                    row_b.0, row_b.1
                ));
            }
        }
    }
    lines
}
