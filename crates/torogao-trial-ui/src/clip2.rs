//! The viewer's own small reader + evaluator for the
//! `torogao-motion-clip/2` dialect.
//!
//! Why this module exists: at the canon pin (torogao main
//! `9d0b498`) the in-tree `torogao-motion-clip` crate speaks
//! the /1 dialect only and treats "/2" as a foreign version
//! string; no canonical /2 evaluator exists in the tree.
//! This module is therefore a spec-faithful reader of exactly
//! what the frozen /2 documents show — nothing more is
//! defined here, and no second dialect definition is forked
//! beyond the frozen clips' own fields.
//!
//! Evaluation semantics are the adjudicated ones of record
//! (lana-idle-t2 lane, L-45 adjudication, implemented by the
//! binder of record `bind_idle.py` and stated there to be
//! bit-identical at integer frames to the Rust runtime
//! evaluator): the segment's interpolation mode is the
//! segment-START key's `interp`; cubic segments are Hermite
//! over the keys' tangents, which are derivatives with
//! respect to frames; quaternion Hermite results are
//! renormalized; linear quaternion segments slerp.

#![forbid(unsafe_code)]

use serde::Deserialize;

use crate::TrialError;

/// The one format string this reader accepts.
pub const CLIP2_FORMAT: &str = "torogao-motion-clip/2";

/// Bounds (Tiger Style: every input is bounded before use).
pub const CLIP_BYTES_MAX: usize = 64 * 1024 * 1024;
/// Maximum channels in one clip document.
pub const CHANNELS_MAX: usize = 4096;
/// Maximum keys across all channels in one document.
pub const KEYS_TOTAL_MAX: usize = 1_000_000;
/// Maximum value components in one key.
pub const COMPONENTS_MAX: usize = 4;

/// A rational rate (`rate.num / rate.den` frames per second).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    /// Numerator.
    pub num: u32,
    /// Denominator (never zero in a parsed clip).
    pub den: u32,
}

impl Rate {
    /// Frames per second as a float (display + transport).
    #[must_use]
    pub fn fps(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }
}

/// An inclusive frame range (`range` or `loop`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRange {
    /// First frame.
    pub start: i64,
    /// Last frame.
    pub end: i64,
}

/// What a channel drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// A skeleton joint (node) of the rig.
    Joint,
    /// A scalar grammar parameter.
    Parameter,
}

/// One channel's target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Joint or parameter.
    pub kind: TargetKind,
    /// Joint node name or parameter name.
    pub name: String,
    /// `rotation` | `translation` | `value`.
    pub property: String,
}

/// One key: a value at a frame, with the interpolation mode
/// that governs the segment STARTING at this key.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    /// Frame the key sits on.
    pub frame: i64,
    /// `step` | `linear` | `cubic` (segment-start semantics).
    pub interp: String,
    /// Value components (1 scalar, 3 translation, 4 quat).
    pub value: Vec<f64>,
    /// Hermite in-tangent, per component, when present.
    pub in_tangent: Option<Vec<f64>>,
    /// Hermite out-tangent, per component, when present.
    pub out_tangent: Option<Vec<f64>>,
}

/// One channel of a /2 clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// What the channel drives.
    pub target: Target,
    /// Keys in ascending frame order (parse enforces this).
    pub keys: Vec<Key>,
}

impl Channel {
    /// Number of value components per key.
    #[must_use]
    pub fn components(&self) -> usize {
        self.keys.first().map_or(0, |k| k.value.len())
    }

    /// Per-component `[min, max]` over the key values.
    #[must_use]
    pub fn key_range(&self) -> Vec<(f64, f64)> {
        let n = self.components();
        let mut out = vec![(f64::INFINITY, f64::NEG_INFINITY); n];
        for key in &self.keys {
            for (i, v) in key.value.iter().enumerate() {
                out[i].0 = out[i].0.min(*v);
                out[i].1 = out[i].1.max(*v);
            }
        }
        out
    }

    /// Evaluate the channel at a fractional frame.
    ///
    /// Segment semantics per the module docs. Outside the
    /// keyed span the end values hold.
    #[must_use]
    pub fn sample(&self, t: f64) -> Vec<f64> {
        let keys = &self.keys;
        assert!(!keys.is_empty(), "a parsed channel always has keys");
        if t <= keys[0].frame as f64 {
            return keys[0].value.clone();
        }
        let last = &keys[keys.len() - 1];
        if t >= last.frame as f64 {
            return last.value.clone();
        }
        // Segment start = last key with frame <= t.
        let mut i = 0;
        while i + 1 < keys.len() && (keys[i + 1].frame as f64) <= t {
            i += 1;
        }
        let a = &keys[i];
        let b = &keys[i + 1];
        if (t - a.frame as f64).abs() < f64::EPSILON {
            return a.value.clone();
        }
        match a.interp.as_str() {
            "step" => a.value.clone(),
            "cubic" => sample_cubic(a, b, t),
            // "linear" and any future mode the frozen clips do
            // not show fall back to the linear reading; the
            // census reports the modes present so an unknown
            // mode is visible, never silent.
            _ => sample_linear(a, b, t),
        }
    }
}

fn segment_u(a: &Key, b: &Key, t: f64) -> (f64, f64) {
    let delta = (b.frame - a.frame) as f64;
    assert!(delta > 0.0, "keys are strictly ascending after parse");
    (delta, (t - a.frame as f64) / delta)
}

fn sample_linear(a: &Key, b: &Key, t: f64) -> Vec<f64> {
    let (_, u) = segment_u(a, b, t);
    if a.value.len() == 4 {
        // Quaternion segment: slerp along the short arc.
        let q = torogao_render3d::math::Quat::slerp(
            torogao_render3d::math::Quat::from_array([
                a.value[0], a.value[1], a.value[2], a.value[3],
            ]),
            torogao_render3d::math::Quat::from_array([
                b.value[0], b.value[1], b.value[2], b.value[3],
            ]),
            u,
        );
        return vec![q.x, q.y, q.z, q.w];
    }
    a.value
        .iter()
        .zip(b.value.iter())
        .map(|(x, y)| x + (y - x) * u)
        .collect()
}

fn hermite(p0: f64, m0: f64, p1: f64, m1: f64, delta: f64, u: f64) -> f64 {
    let u2 = u * u;
    let u3 = u2 * u;
    (2.0 * u3 - 3.0 * u2 + 1.0) * p0
        + (u3 - 2.0 * u2 + u) * delta * m0
        + (-2.0 * u3 + 3.0 * u2) * p1
        + (u3 - u2) * delta * m1
}

fn tangent(key: &Key, out: bool, components: usize) -> Vec<f64> {
    let raw = if out {
        &key.out_tangent
    } else {
        &key.in_tangent
    };
    match raw {
        Some(v) if v.len() == components => v.clone(),
        _ => vec![0.0; components],
    }
}

fn sample_cubic(a: &Key, b: &Key, t: f64) -> Vec<f64> {
    let (delta, u) = segment_u(a, b, t);
    let n = a.value.len();
    let m0 = tangent(a, true, n);
    let m1 = tangent(b, false, n);
    let mut out: Vec<f64> = (0..n)
        .map(|i| hermite(a.value[i], m0[i], b.value[i], m1[i], delta, u))
        .collect();
    if n == 4 {
        // Quaternion Hermite drifts off the unit sphere; the
        // binder of record renormalizes, and so do we.
        let q =
            torogao_render3d::math::Quat::from_array([out[0], out[1], out[2], out[3]]).normalized();
        out = vec![q.x, q.y, q.z, q.w];
    }
    out
}

/// A parsed `torogao-motion-clip/2` document.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip2 {
    /// The document's `format` string, verbatim.
    pub format: String,
    /// Clip name.
    pub name: String,
    /// Authored rate; playback honours it, never overrides.
    pub rate: Rate,
    /// Full frame range.
    pub range: FrameRange,
    /// Loop range (playback wraps inside it).
    pub loop_range: FrameRange,
    /// Rig hierarchy hash the clip was frozen against.
    pub rig: String,
    /// Channels in file order.
    pub channels: Vec<Channel>,
}

impl Clip2 {
    /// True when `format` is exactly the /2 dialect string.
    #[must_use]
    pub fn format_ok(&self) -> bool {
        self.format == CLIP2_FORMAT
    }

    /// Count of joint channels.
    #[must_use]
    pub fn joint_count(&self) -> usize {
        self.channels
            .iter()
            .filter(|c| c.target.kind == TargetKind::Joint)
            .count()
    }

    /// Count of parameter channels.
    #[must_use]
    pub fn parameter_count(&self) -> usize {
        self.channels
            .iter()
            .filter(|c| c.target.kind == TargetKind::Parameter)
            .count()
    }
}

#[derive(Deserialize)]
struct ClipDoc {
    format: String,
    name: String,
    rate: RateDoc,
    range: RangeDoc,
    #[serde(rename = "loop")]
    loop_range: RangeDoc,
    rig: String,
    channels: Vec<ChannelDoc>,
}

#[derive(Deserialize)]
struct RateDoc {
    num: u32,
    den: u32,
}

#[derive(Deserialize)]
struct RangeDoc {
    start: i64,
    end: i64,
}

#[derive(Deserialize)]
struct ChannelDoc {
    target: TargetDoc,
    keys: Vec<KeyDoc>,
}

#[derive(Deserialize)]
struct TargetDoc {
    kind: String,
    name: String,
    property: String,
}

#[derive(Deserialize)]
struct KeyDoc {
    frame: i64,
    interp: String,
    value: serde_json::Value,
    in_tangent: Option<serde_json::Value>,
    out_tangent: Option<serde_json::Value>,
}

fn value_components(raw: &serde_json::Value, what: &str) -> Result<Vec<f64>, TrialError> {
    match raw {
        serde_json::Value::Number(n) => n
            .as_f64()
            .map(|v| vec![v])
            .ok_or_else(|| TrialError::Document(format!("{what}: non-finite number"))),
        serde_json::Value::Array(items) => {
            if items.is_empty() || items.len() > COMPONENTS_MAX {
                return Err(TrialError::Document(format!(
                    "{what}: component count {} outside 1..={COMPONENTS_MAX}",
                    items.len()
                )));
            }
            items
                .iter()
                .map(|item| {
                    item.as_f64()
                        .ok_or_else(|| TrialError::Document(format!("{what}: non-numeric value")))
                })
                .collect()
        }
        _ => Err(TrialError::Document(format!(
            "{what}: value is neither a scalar nor an array"
        ))),
    }
}

fn parse_channel(doc: ChannelDoc, index: usize) -> Result<Channel, TrialError> {
    let kind = match doc.target.kind.as_str() {
        "joint" => TargetKind::Joint,
        "parameter" => TargetKind::Parameter,
        other => {
            return Err(TrialError::Document(format!(
                "channel {index}: unknown target kind {other:?}"
            )));
        }
    };
    if doc.keys.is_empty() {
        return Err(TrialError::Document(format!("channel {index}: no keys")));
    }
    let mut keys = Vec::with_capacity(doc.keys.len());
    for (ki, kd) in doc.keys.into_iter().enumerate() {
        let what = format!("channel {index} key {ki}");
        let value = value_components(&kd.value, &what)?;
        let in_tangent = match &kd.in_tangent {
            Some(v) => Some(value_components(v, &what)?),
            None => None,
        };
        let out_tangent = match &kd.out_tangent {
            Some(v) => Some(value_components(v, &what)?),
            None => None,
        };
        keys.push(Key {
            frame: kd.frame,
            interp: kd.interp,
            value,
            in_tangent,
            out_tangent,
        });
    }
    for pair in keys.windows(2) {
        if pair[1].frame <= pair[0].frame {
            return Err(TrialError::Document(format!(
                "channel {index}: key frames not strictly ascending"
            )));
        }
        if pair[1].value.len() != pair[0].value.len() {
            return Err(TrialError::Document(format!(
                "channel {index}: key component counts differ"
            )));
        }
    }
    Ok(Channel {
        target: Target {
            kind,
            name: doc.target.name,
            property: doc.target.property,
        },
        keys,
    })
}

/// Parse a /2 clip document from bytes.
///
/// # Errors
/// Typed [`TrialError::Document`] on oversize input, malformed
/// JSON, a zero rate denominator, inverted ranges, unknown
/// target kinds, empty or non-ascending key lists, or counts
/// beyond the module bounds. The `format` string is NOT
/// refused here — the census reports it and the binding layer
/// refuses playback, so a foreign document stays inspectable.
pub fn parse_clip2(bytes: &[u8]) -> Result<Clip2, TrialError> {
    if bytes.len() > CLIP_BYTES_MAX {
        return Err(TrialError::Document(format!(
            "clip document {} bytes exceeds the {CLIP_BYTES_MAX}-byte bound",
            bytes.len()
        )));
    }
    let doc: ClipDoc = serde_json::from_slice(bytes)
        .map_err(|e| TrialError::Document(format!("clip JSON: {e}")))?;
    if doc.rate.den == 0 {
        return Err(TrialError::Document(
            "clip rate denominator is zero".to_string(),
        ));
    }
    if doc.range.end < doc.range.start || doc.loop_range.end < doc.loop_range.start {
        return Err(TrialError::Document(
            "clip range or loop range is inverted".to_string(),
        ));
    }
    if doc.channels.len() > CHANNELS_MAX {
        return Err(TrialError::Document(format!(
            "clip carries {} channels, bound is {CHANNELS_MAX}",
            doc.channels.len()
        )));
    }
    let keys_total: usize = doc.channels.iter().map(|c| c.keys.len()).sum();
    if keys_total > KEYS_TOTAL_MAX {
        return Err(TrialError::Document(format!(
            "clip carries {keys_total} keys, bound is {KEYS_TOTAL_MAX}"
        )));
    }
    let mut channels = Vec::with_capacity(doc.channels.len());
    for (i, c) in doc.channels.into_iter().enumerate() {
        channels.push(parse_channel(c, i)?);
    }
    Ok(Clip2 {
        format: doc.format,
        name: doc.name,
        rate: Rate {
            num: doc.rate.num,
            den: doc.rate.den,
        },
        range: FrameRange {
            start: doc.range.start,
            end: doc.range.end,
        },
        loop_range: FrameRange {
            start: doc.loop_range.start,
            end: doc.loop_range.end,
        },
        rig: doc.rig,
        channels,
    })
}
