//! The generic scene player / evaluator.
//!
//! One director clock slaves N actors: at scene start every
//! participant surrenders to the director-slaved state
//! (`SlavedToDirector`), its prior state retained in the trace;
//! on scene exit (either authored path) the prior state is
//! restored. Spectators are parked at their authored parking
//! positions for the whole scene. The player tracks part and
//! loop counters, emits transition-point events, evaluates
//! per-segment camera shake as data, clamps the camera position
//! into the manifest's follow clamp, and stamps a re-trigger
//! embargo on exit.
//!
//! Determinism: the evaluation is a pure function of
//! (manifest, inputs). Shake offsets derive from an integer
//! splitmix64 hash of the tick — no clock, no RNG state. Same
//! manifest + same inputs yields a byte-identical trace.

use crate::canonical::{canonical_hash, serialize_canonical};
use crate::error::{SegError, SegResult};
use crate::validate::validate;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub const SLAVED_STATE: &str = "SlavedToDirector";
pub const END: &str = "END";

/// Player inputs — all data, all part of the determinism contract.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayInputs {
    /// Per-segment loop counts chosen for this run; each must lie
    /// inside the segment's authored loop range. Absent = loop.min.
    pub loops: BTreeMap<String, u64>,
    /// Global tick at which an interruption signal arrives, if any.
    /// The current segment's authored `on_interrupt` exit is taken.
    pub interrupt_at_tick: Option<u64>,
    /// Director-clock budget; exceeding it takes the current
    /// segment's `on_interrupt` exit with reason "timeout".
    pub max_ticks: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    pub document: Value,
}

impl Trace {
    pub fn to_canonical_string(&self) -> String {
        serialize_canonical(&self.document)
    }
    pub fn hash(&self) -> String {
        self.document["hash"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }
    pub fn embargo_until(&self) -> u64 {
        self.document["embargo_until_tick"].as_u64().unwrap_or(0)
    }
    pub fn can_retrigger(&self, tick: u64) -> bool {
        tick >= self.embargo_until()
    }
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Deterministic shake offset for a tick: each component in
/// [-intensity, +intensity], from integer hashing only.
fn shake_offset(intensity: f64, tick: u64) -> [f64; 3] {
    let mut out = [0.0; 3];
    for (axis, slot) in out.iter_mut().enumerate() {
        let h = splitmix64(tick.wrapping_mul(3).wrapping_add(axis as u64 + 1));
        let unit = ((h % 2001) as f64 - 1000.0) / 1000.0;
        *slot = intensity * unit;
    }
    out
}

fn seg_by_name<'a>(doc: &'a Value, name: &str) -> SegResult<&'a Value> {
    doc["segments"]
        .as_array()
        .ok_or_else(|| SegError::format("segments missing"))?
        .iter()
        .find(|s| s["name"].as_str() == Some(name))
        .ok_or_else(|| SegError::missing_segment(format!("segment '{name}' not found")))
}

struct Ctx {
    entries: Vec<Value>,
    tick: u64,
    part_index: u64,
    base: [f64; 3],
    clamp_min: [f64; 3],
    clamp_max: [f64; 3],
}

impl Ctx {
    fn frame(&mut self, seg: &Value, segment_name: &str, frame: u64, loop_index: u64) {
        let intensity = seg["camera"]["shake_intensity"].as_f64().unwrap();
        let shake_dur = seg["camera"]["shake_duration_frames"].as_u64().unwrap();
        if seg.get("transition_frame").and_then(Value::as_u64) == Some(frame) {
            self.entries
                .push(json!({"tick": self.tick, "event": "transition_point",
                "segment": segment_name, "segment_frame": frame}));
        }
        let offset = if frame < shake_dur && intensity > 0.0 {
            shake_offset(intensity, self.tick)
        } else {
            [0.0; 3]
        };
        let mut cam = [0.0; 3];
        for axis in 0..3 {
            cam[axis] =
                (self.base[axis] + offset[axis]).clamp(self.clamp_min[axis], self.clamp_max[axis]);
        }
        self.entries.push(
            json!({"tick": self.tick, "event": "frame", "segment": segment_name,
            "segment_frame": frame, "loop_index": loop_index,
            "part_index": self.part_index, "camera_position": cam,
            "shake_offset": offset}),
        );
        self.tick += 1;
    }
    fn segment_start(&mut self, seg: &Value, name: &str, loops_planned: u64) {
        self.part_index += 1;
        self.entries.push(
            json!({"tick": self.tick, "event": "segment_start", "segment": name,
            "kind": seg["kind"], "part_index": self.part_index,
            "clip_ref": seg["clip"]["ref"], "loops_planned": loops_planned}),
        );
    }
}

pub fn play(doc: &Value, inputs: &PlayInputs) -> SegResult<Trace> {
    validate(doc)?;
    let mut loop_counts: BTreeMap<String, u64> = BTreeMap::new();
    for seg in doc["segments"].as_array().expect("validated") {
        let name = seg["name"].as_str().expect("validated");
        let (lmin, lmax) = (
            seg["loop"]["min"].as_u64().unwrap(),
            seg["loop"]["max"].as_u64().unwrap(),
        );
        let chosen = inputs.loops.get(name).copied().unwrap_or(lmin);
        if chosen < lmin || chosen > lmax {
            return Err(SegError::loop_range(format!(
                "play input loop count {chosen} for segment '{name}' outside authored range {lmin}..={lmax}"
            )));
        }
        loop_counts.insert(name.to_string(), chosen);
    }
    for key in inputs.loops.keys() {
        if seg_by_name(doc, key).is_err() {
            return Err(SegError::missing_segment(format!(
                "play input loops reference missing segment '{key}'"
            )));
        }
    }

    let participants: Vec<(String, String)> = doc["participants"]
        .as_array()
        .expect("validated")
        .iter()
        .map(|p| {
            (
                p["id"].as_str().unwrap().to_string(),
                p["prior_state"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let embargo_frames = doc["embargo_frames"].as_u64().unwrap();
    let arr3 = |v: &Value| -> [f64; 3] {
        [
            v[0].as_f64().unwrap(),
            v[1].as_f64().unwrap(),
            v[2].as_f64().unwrap(),
        ]
    };
    let mut ctx = Ctx {
        entries: Vec::new(),
        tick: 0,
        part_index: 0,
        base: arr3(&doc["camera"]["base_position"]),
        clamp_min: arr3(&doc["camera"]["follow_clamp"]["min"]),
        clamp_max: arr3(&doc["camera"]["follow_clamp"]["max"]),
    };

    for s in doc["spectators"].as_array().expect("validated") {
        ctx.entries
            .push(json!({"tick": 0, "event": "park", "actor": s["id"], "parking": s["parking"]}));
    }
    for (id, prior) in &participants {
        ctx.entries
            .push(json!({"tick": 0, "event": "surrender", "actor": id,
            "from_state": prior, "to_state": SLAVED_STATE}));
    }

    let mut current = doc["entry"].as_str().unwrap().to_string();
    let mut exit_reason = "completed".to_string();
    let mut guard: u64 = 0;
    'scene: loop {
        guard += 1;
        if guard > 100_000 {
            return Err(SegError::play(
                "segment chain exceeded 100000 segments (cycle?)",
            ));
        }
        if current == END {
            break;
        }
        let seg = seg_by_name(doc, &current)?.clone();
        let duration = seg["duration_frames"].as_u64().unwrap();
        let loops = loop_counts[current.as_str()];
        ctx.segment_start(&seg, &current, loops);
        let mut interrupted: Option<&'static str> = None;
        'loops: for loop_index in 1..=loops {
            ctx.entries.push(
                json!({"tick": ctx.tick, "event": "loop_start", "segment": current,
                "loop_index": loop_index, "loops_planned": loops}),
            );
            for frame in 0..duration {
                if inputs.interrupt_at_tick == Some(ctx.tick) {
                    interrupted = Some("interrupt");
                    break 'loops;
                }
                if let Some(max) = inputs.max_ticks {
                    if ctx.tick >= max {
                        interrupted = Some("timeout");
                        break 'loops;
                    }
                }
                ctx.frame(&seg, &current, frame, loop_index);
            }
            ctx.entries.push(
                json!({"tick": ctx.tick, "event": "loop_end", "segment": current,
                "loop_index": loop_index}),
            );
        }
        match interrupted {
            Some(reason) => {
                exit_reason = reason.to_string();
                let target = seg["on_interrupt"].as_str().unwrap().to_string();
                ctx.entries.push(
                    json!({"tick": ctx.tick, "event": "exit", "segment": current,
                    "path": "interrupt", "reason": reason, "to": target}),
                );
                if target != END {
                    // The authored interruption-exit segment plays once
                    // through (single pass), then the scene ends.
                    let exit_seg = seg_by_name(doc, &target)?.clone();
                    let d = exit_seg["duration_frames"].as_u64().unwrap();
                    ctx.segment_start(&exit_seg, &target, 1);
                    for frame in 0..d {
                        ctx.frame(&exit_seg, &target, frame, 1);
                    }
                    ctx.entries
                        .push(json!({"tick": ctx.tick, "event": "exit", "segment": target,
                        "path": "interrupt_exit_played", "to": END}));
                }
                break 'scene;
            }
            None => {
                let target = seg["on_complete"].as_str().unwrap().to_string();
                ctx.entries.push(
                    json!({"tick": ctx.tick, "event": "exit", "segment": current,
                    "path": "complete", "to": target}),
                );
                current = target;
            }
        }
    }

    for (id, prior) in &participants {
        ctx.entries
            .push(json!({"tick": ctx.tick, "event": "restore", "actor": id,
            "from_state": SLAVED_STATE, "to_state": prior}));
    }
    let embargo_until = ctx.tick + embargo_frames;
    ctx.entries.push(
        json!({"tick": ctx.tick, "event": "scene_end", "reason": exit_reason,
        "embargo_until_tick": embargo_until}),
    );

    let mut trace_obj = Map::new();
    trace_obj.insert("format".into(), json!("segment-trace/1"));
    trace_obj.insert("manifest_title".into(), doc["title"].clone());
    let mut inputs_obj = Map::new();
    inputs_obj.insert("loops".into(), serde_json::to_value(&loop_counts).unwrap());
    inputs_obj.insert("interrupt_at_tick".into(), json!(inputs.interrupt_at_tick));
    inputs_obj.insert("max_ticks".into(), json!(inputs.max_ticks));
    trace_obj.insert("inputs".into(), Value::Object(inputs_obj));
    trace_obj.insert("entries".into(), Value::Array(ctx.entries));
    trace_obj.insert("total_ticks".into(), json!(ctx.tick));
    trace_obj.insert("embargo_until_tick".into(), json!(embargo_until));
    let mut trace_doc = Value::Object(trace_obj);
    let hash = canonical_hash(&trace_doc);
    trace_doc["hash"] = json!(hash);
    Ok(Trace {
        document: trace_doc,
    })
}
