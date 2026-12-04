//! Validation of `segment-manifest/1` documents.
//!
//! Schema (one JSON object):
//! ```text
//! { "format": "segment-manifest/1", "title": str,
//!   "rate": {"num": u64>0, "den": u64>0},
//!   "entry": "<segment name>",
//!   "embargo_frames": u64,
//!   "participants": [{"id": str, "prior_state": str}, ...],   // >= 1
//!   "spectators":   [{"id": str, "parking": [f64;3]}, ...],   // may be []
//!   "camera": { "base_position": [f64;3],
//!               "follow_clamp": {"min": [f64;3], "max": [f64;3]} },
//!   "segments": [ Segment, ... ] }                            // >= 1
//! Segment = { "name": str,
//!   "kind": "intro"|"loop"|"transition"|"finisher_start"|
//!           "finisher_loop"|"outro"|"outro_loop",
//!   "clip": {"format": "torogao-motion-clip/2", "ref": str,
//!            "freeze": "<64 lowercase hex>"},
//!   "duration_frames": u64 >= 1,
//!   "loop": {"min": u64 >= 1, "max": u64 >= min},
//!   "transition_frame": u64 < duration_frames,   // optional
//!   "camera": {"shake_intensity": f64 >= 0,
//!              "shake_duration_frames": u64 <= duration_frames},
//!   "on_complete":  "<segment name>" | "END",    // required key
//!   "on_interrupt": "<segment name>" | "END" }   // required key
//! ```
//! Both exit paths are authored on every segment; an exit naming
//! a segment that does not exist refuses SEG-MISSING-SEGMENT and
//! names it.

use crate::canonical::canonical_hash;
use crate::error::{SegError, SegResult};
use serde_json::Value;
use std::collections::BTreeSet;

pub const KINDS: [&str; 7] = [
    "intro",
    "loop",
    "transition",
    "finisher_start",
    "finisher_loop",
    "outro",
    "outro_loop",
];
pub const MAX_SEGMENTS: usize = 256;
pub const MAX_PARTICIPANTS: usize = 64;
pub const MAX_SPECTATORS: usize = 64;

fn obj<'a>(v: &'a Value, what: &str) -> SegResult<&'a serde_json::Map<String, Value>> {
    v.as_object()
        .ok_or_else(|| SegError::format(format!("{what} must be an object")))
}
fn get<'a>(v: &'a Value, key: &str, what: &str) -> SegResult<&'a Value> {
    v.get(key)
        .ok_or_else(|| SegError::format(format!("{what} is missing required field '{key}'")))
}
fn u64f(v: &Value, what: &str) -> SegResult<u64> {
    v.as_u64()
        .ok_or_else(|| SegError::format(format!("{what} must be a non-negative integer")))
}
fn f64f(v: &Value, what: &str) -> SegResult<f64> {
    v.as_f64()
        .ok_or_else(|| SegError::format(format!("{what} must be a number")))
}
fn strf<'a>(v: &'a Value, what: &str) -> SegResult<&'a str> {
    v.as_str()
        .ok_or_else(|| SegError::format(format!("{what} must be a string")))
}
fn vec3(v: &Value, what: &str) -> SegResult<[f64; 3]> {
    let a = v
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(|| SegError::format(format!("{what} must be an array of 3 numbers")))?;
    Ok([f64f(&a[0], what)?, f64f(&a[1], what)?, f64f(&a[2], what)?])
}
fn is_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub fn validate(doc: &Value) -> SegResult<()> {
    let root = obj(doc, "manifest")?;
    if root.get("format").and_then(Value::as_str) != Some("segment-manifest/1") {
        return Err(SegError::format(
            "document format must be \"segment-manifest/1\"",
        ));
    }
    strf(get(doc, "title", "manifest")?, "title")?;
    let rate = get(doc, "rate", "manifest")?.clone();
    obj(&rate, "rate")?;
    if u64f(get(&rate, "num", "rate")?, "rate.num")? == 0
        || u64f(get(&rate, "den", "rate")?, "rate.den")? == 0
    {
        return Err(SegError::format("rate num/den must be positive"));
    }
    u64f(get(doc, "embargo_frames", "manifest")?, "embargo_frames")?;

    let participants = get(doc, "participants", "manifest")?
        .as_array()
        .ok_or_else(|| SegError::format("participants must be an array"))?;
    if participants.is_empty() || participants.len() > MAX_PARTICIPANTS {
        return Err(SegError::limit(format!(
            "participants count {} outside 1..={MAX_PARTICIPANTS}",
            participants.len()
        )));
    }
    let mut ids = BTreeSet::new();
    for p in participants {
        let id = strf(get(p, "id", "participant")?, "participant.id")?;
        strf(
            get(p, "prior_state", "participant")?,
            "participant.prior_state",
        )?;
        if !ids.insert(id.to_string()) {
            return Err(SegError::duplicate(format!(
                "duplicate participant id '{id}'"
            )));
        }
    }
    let spectators = get(doc, "spectators", "manifest")?
        .as_array()
        .ok_or_else(|| SegError::format("spectators must be an array"))?;
    if spectators.len() > MAX_SPECTATORS {
        return Err(SegError::limit("too many spectators"));
    }
    for s in spectators {
        let id = strf(get(s, "id", "spectator")?, "spectator.id")?;
        vec3(get(s, "parking", "spectator")?, "spectator.parking")?;
        if !ids.insert(id.to_string()) {
            return Err(SegError::duplicate(format!("duplicate actor id '{id}'")));
        }
    }

    let camera = get(doc, "camera", "manifest")?;
    let base = vec3(
        get(camera, "base_position", "camera")?,
        "camera.base_position",
    )?;
    let clamp = get(camera, "follow_clamp", "camera")?;
    let cmin = vec3(get(clamp, "min", "follow_clamp")?, "follow_clamp.min")?;
    let cmax = vec3(get(clamp, "max", "follow_clamp")?, "follow_clamp.max")?;
    for axis in 0..3 {
        if cmin[axis] > cmax[axis] {
            return Err(SegError::clamp(format!(
                "follow_clamp min {} exceeds max {} on axis {axis}",
                cmin[axis], cmax[axis]
            )));
        }
        if base[axis] < cmin[axis] || base[axis] > cmax[axis] {
            return Err(SegError::clamp(format!(
                "camera.base_position axis {axis} value {} outside follow_clamp [{}, {}]",
                base[axis], cmin[axis], cmax[axis]
            )));
        }
    }

    let segments = get(doc, "segments", "manifest")?
        .as_array()
        .ok_or_else(|| SegError::format("segments must be an array"))?;
    if segments.is_empty() || segments.len() > MAX_SEGMENTS {
        return Err(SegError::limit(format!(
            "segments count {} outside 1..={MAX_SEGMENTS}",
            segments.len()
        )));
    }
    let mut names = BTreeSet::new();
    for s in segments {
        let name = strf(get(s, "name", "segment")?, "segment.name")?;
        if !names.insert(name.to_string()) {
            return Err(SegError::duplicate(format!(
                "duplicate segment name '{name}'"
            )));
        }
    }
    for s in segments {
        let name = strf(get(s, "name", "segment")?, "segment.name")?;
        let kind = strf(get(s, "kind", "segment")?, "segment.kind")?;
        if !KINDS.contains(&kind) {
            return Err(SegError::kind(format!(
                "segment '{name}' has unknown kind '{kind}'"
            )));
        }
        let clip = get(s, "clip", "segment")?;
        if get(clip, "format", "clip")?.as_str() != Some("torogao-motion-clip/2") {
            return Err(SegError::clip(format!(
                "segment '{name}' clip.format must be \"torogao-motion-clip/2\""
            )));
        }
        let cref = strf(get(clip, "ref", "clip")?, "clip.ref")?;
        if cref.is_empty() {
            return Err(SegError::clip(format!(
                "segment '{name}' clip.ref is empty"
            )));
        }
        let cfreeze = strf(get(clip, "freeze", "clip")?, "clip.freeze")?;
        if !is_hex64(cfreeze) {
            return Err(SegError::clip(format!(
                "segment '{name}' clip.freeze must be 64 lowercase hex chars"
            )));
        }
        let duration = u64f(get(s, "duration_frames", "segment")?, "duration_frames")?;
        if duration == 0 {
            return Err(SegError::duration(format!(
                "segment '{name}' duration_frames is 0"
            )));
        }
        let lp = get(s, "loop", "segment")?;
        let lmin = u64f(get(lp, "min", "loop")?, "loop.min")?;
        let lmax = u64f(get(lp, "max", "loop")?, "loop.max")?;
        if lmin == 0 || lmax < lmin {
            return Err(SegError::loop_range(format!(
                "segment '{name}' loop range inverted or empty: min={lmin} max={lmax}"
            )));
        }
        if let Some(tf) = s.get("transition_frame") {
            let tf = u64f(tf, "transition_frame")?;
            if tf >= duration {
                return Err(SegError::transition(format!(
                    "segment '{name}' transition_frame {tf} not inside duration {duration}"
                )));
            }
        }
        let cam = get(s, "camera", "segment")?;
        let intensity = f64f(
            get(cam, "shake_intensity", "segment.camera")?,
            "shake_intensity",
        )?;
        if intensity < 0.0 || !intensity.is_finite() {
            return Err(SegError::camera(format!(
                "segment '{name}' shake_intensity must be finite and >= 0, got {intensity}"
            )));
        }
        let sdur = u64f(
            get(cam, "shake_duration_frames", "segment.camera")?,
            "shake_duration_frames",
        )?;
        if sdur > duration {
            return Err(SegError::camera(format!(
                "segment '{name}' shake_duration_frames {sdur} exceeds duration {duration}"
            )));
        }
        for key in ["on_complete", "on_interrupt"] {
            let target = strf(get(s, key, "segment")?, &format!("segment '{name}' {key}"))?;
            if target != "END" && !names.contains(target) {
                return Err(SegError::missing_segment(format!(
                    "segment '{name}' {key} references missing segment '{target}'"
                )));
            }
        }
    }
    let entry = strf(get(doc, "entry", "manifest")?, "entry")?;
    if !names.contains(entry) {
        return Err(SegError::missing_segment(format!(
            "entry references missing segment '{entry}'"
        )));
    }
    if let Some(freeze) = doc.get("freeze") {
        let declared = freeze
            .get("hash")
            .and_then(Value::as_str)
            .ok_or_else(|| SegError::format("freeze block lacks a hash"))?;
        if declared != canonical_hash(doc) {
            return Err(SegError::freeze_mismatch(format!(
                "freeze hash {declared} does not recompute to {}",
                canonical_hash(doc)
            )));
        }
    }
    Ok(())
}
