//! clipmath — pure curve mathematics for the Torogao bench.
//! Rust conversion of `tools/blender/torogao_bench/clipmath.py`,
//! operation for operation (see that module's doc comment, kept
//! in substance below).
//!
//! 1. The Appendix C evaluation of DESIGN.md, replicated from
//!    `crates/torogao-runtime/src/clip_eval.rs` (the H1
//!    evaluator): step / componentwise linear / quaternion slerp
//!    with shortest-arc correction and the near-parallel
//!    normalised-lerp fallback / cubic Hermite with tangents
//!    read as derivatives with respect to frames, scaled by the
//!    segment length, rotation results normalised. Keyframe
//!    exactness is by construction. [`clip_digest`] reproduces
//!    the Rust Tier 2 digest: SHA-256 over the f64 little-endian
//!    bit patterns of every channel's value at every witness
//!    tick, frames resolved through the clip's loop rule.
//!
//! 2. The Bezier <-> Hermite conversion pair of DESIGN.md
//!    section 3.2 (see the conversion functions below).

use serde_json::Value;
use sha2::{Digest, Sha256};

fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut total = 0.0;
    for (x, y) in a.iter().zip(b.iter()) {
        total += x * y;
    }
    total
}

fn lerp(a: &[f64], b: &[f64], t: f64) -> Vec<f64> {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| x + (y - x) * t)
        .collect()
}

fn normalize(value: &[f64]) -> Vec<f64> {
    let length = dot(value, value).sqrt();
    if length == 0.0 {
        return value.to_vec();
    }
    value.iter().map(|c| c / length).collect()
}

fn slerp(q0: &[f64], q1: &[f64], t: f64) -> Vec<f64> {
    let mut b = q1.to_vec();
    let mut cosine = dot(q0, &b);
    if cosine < 0.0 {
        b = b.iter().map(|c| -c).collect();
        cosine = -cosine;
    }
    let blended = if cosine > 0.9995 {
        lerp(q0, &b, t)
    } else {
        let theta = cosine.acos();
        let sine = theta.sin();
        let a_weight = ((1.0 - t) * theta).sin() / sine;
        let b_weight = (t * theta).sin() / sine;
        q0.iter()
            .zip(b.iter())
            .map(|(x, y)| a_weight * x + b_weight * y)
            .collect()
    };
    normalize(&blended)
}

fn hermite(p0: &[f64], m0: &[f64], p1: &[f64], m1: &[f64], delta: f64, t: f64) -> Vec<f64> {
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    p0.iter()
        .enumerate()
        .map(|(i, x)| h00 * x + h10 * delta * m0[i] + h01 * p1[i] + h11 * delta * m1[i])
        .collect()
}

/// A clip value in evaluation shape: scalar properties are bare
/// numbers in the document, vec3/quaternion are arrays.
fn as_components(value: &Value) -> Vec<f64> {
    match value {
        Value::Array(items) => items.iter().map(|c| c.as_f64().unwrap_or(0.0)).collect(),
        other => vec![other.as_f64().unwrap_or(0.0)],
    }
}

fn key_frame(key: &Value) -> i64 {
    key["frame"].as_i64().unwrap_or(0)
}

/// One channel's value (component list) at an integer frame,
/// exactly as `clip_eval.rs` `evaluate_channel` computes it.
pub fn evaluate_channel(channel: &Value, frame: i64) -> Vec<f64> {
    let keys = channel["keys"].as_array().expect("channel keys");
    let prop = channel["target"]["property"].as_str().unwrap_or("");
    let first = &keys[0];
    if frame <= key_frame(first) {
        return as_components(&first["value"]);
    }
    let last = &keys[keys.len() - 1];
    if frame >= key_frame(last) {
        return as_components(&last["value"]);
    }
    // partition_point(|key| key.frame <= frame) - 1
    let mut segment = 0usize;
    for (i, key) in keys.iter().enumerate() {
        if key_frame(key) <= frame {
            segment = i;
        } else {
            break;
        }
    }
    let k0 = &keys[segment];
    if frame == key_frame(k0) {
        return as_components(&k0["value"]);
    }
    let k1 = &keys[segment + 1];
    let delta = (key_frame(k1) - key_frame(k0)) as f64;
    let t = (frame - key_frame(k0)) as f64 / delta;
    let interp = k0["interp"].as_str().unwrap_or("");
    if interp == "step" {
        return as_components(&k0["value"]);
    }
    if interp == "linear" {
        if prop == "rotation" {
            return slerp(
                &as_components(&k0["value"]),
                &as_components(&k1["value"]),
                t,
            );
        }
        return lerp(
            &as_components(&k0["value"]),
            &as_components(&k1["value"]),
            t,
        );
    }
    // cubic
    let m0 = as_components(&k0["out_tangent"]);
    let m1 = as_components(&k1["in_tangent"]);
    let value = hermite(
        &as_components(&k0["value"]),
        &m0,
        &as_components(&k1["value"]),
        &m1,
        delta,
        t,
    );
    if prop == "rotation" {
        return normalize(&value);
    }
    value
}

/// The frame a witness tick maps to (`clip_eval.rs` frame_at).
/// Python's `%` is floor-modulo; `rem_euclid` matches it.
pub fn frame_at(doc: &Value, tick: i64) -> i64 {
    if let Some(loop_) = doc.get("loop").filter(|l| !l.is_null()) {
        let start = loop_["start"].as_i64().unwrap_or(0);
        let end = loop_["end"].as_i64().unwrap_or(0);
        let span = end - start + 1;
        return start + tick.rem_euclid(span);
    }
    let start = doc["range"]["start"].as_i64().unwrap_or(0);
    let end = doc["range"]["end"].as_i64().unwrap_or(0);
    let frame = start + tick;
    if frame > end { end } else { frame }
}

fn target_id(channel: &Value) -> String {
    let target = &channel["target"];
    format!(
        "{}:{}:{}",
        target["kind"].as_str().unwrap_or(""),
        target["name"].as_str().unwrap_or(""),
        target["property"].as_str().unwrap_or("")
    )
}

/// Every channel's value at one frame, in document order, as
/// (target_id, components) pairs.
pub fn evaluate_all(doc: &Value, frame: i64) -> Vec<(String, Vec<f64>)> {
    doc["channels"]
        .as_array()
        .expect("document channels")
        .iter()
        .map(|channel| (target_id(channel), evaluate_channel(channel, frame)))
        .collect()
}

/// The Tier 2 evaluation digest of `clip_eval.rs` `digest`:
/// SHA-256 over per-tick f64 little-endian bit patterns.
pub fn clip_digest(doc: &Value, from_tick: i64, ticks: i64) -> String {
    let mut hasher = Sha256::new();
    for offset in 0..ticks {
        let frame = frame_at(doc, from_tick + offset);
        for (_target_id, value) in evaluate_all(doc, frame) {
            for component in value {
                hasher.update(component.to_le_bytes());
            }
        }
    }
    format!("{:x}", hasher.finalize())
}

/// Per-channel loop closure (`clip_eval.rs` loop_closure): max
/// abs component difference between loop start and end values,
/// rotation sign-aligned. `None` for a non-looping clip.
pub fn loop_closure(doc: &Value) -> Option<Vec<(String, f64)>> {
    let loop_ = doc.get("loop").filter(|l| !l.is_null())?;
    let start = loop_["start"].as_i64().unwrap_or(0);
    let end = loop_["end"].as_i64().unwrap_or(0);
    let mut report = Vec::new();
    for channel in doc["channels"].as_array().expect("document channels") {
        let a = evaluate_channel(channel, start);
        let mut b = evaluate_channel(channel, end);
        if channel["target"]["property"].as_str() == Some("rotation") && dot(&a, &b) < 0.0 {
            b = b.iter().map(|c| -c).collect();
        }
        let mut worst = 0.0f64;
        for (x, y) in a.iter().zip(b.iter()) {
            let diff = (x - y).abs();
            if diff > worst {
                worst = diff;
            }
        }
        report.push((target_id(channel), worst));
    }
    Some(report)
}

/// Leaving tangent of a Bezier segment, per component, from the
/// opening key's right-handle y. (`next_*` in the Python
/// signature was unused for the leaving tangent; the Rust
/// signature keeps only what the value depends on.)
pub fn bezier_out_tangent(value: f64, handle_y: f64, dt: f64) -> f64 {
    3.0 * (handle_y - value) / dt
}

/// Entering tangent of a Bezier segment, per component, from
/// the closing key's left-handle y.
pub fn bezier_in_tangent(value: f64, handle_y: f64, dt: f64) -> f64 {
    3.0 * (value - handle_y) / dt
}

/// The (frame, value) right handle a Hermite leaving tangent
/// writes back as: at the segment third, value + m*dt/3.
pub fn hermite_handle_right(frame: f64, value: f64, out_tangent: f64, dt: f64) -> (f64, f64) {
    (frame + dt / 3.0, value + out_tangent * dt / 3.0)
}

/// The (frame, value) left handle a Hermite entering tangent
/// writes back as: at the segment third, value - m*dt/3.
pub fn hermite_handle_left(frame: f64, value: f64, in_tangent: f64, dt: f64) -> (f64, f64) {
    (frame - dt / 3.0, value - in_tangent * dt / 3.0)
}
