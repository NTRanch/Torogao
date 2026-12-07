//! The skeletal TRS cache texture: the delivery bake of a
//! frozen `torogao-motion-clip/2` document in the VAT family
//! (H6 law, `routes.md`: "VAT bakes derive from frozen clips
//! under the same rule set: clip hash in the bake manifest,
//! quantization recorded as the loss, re-bake on edit").
//!
//! This is a **skeletal TRS cache texture**, not a per-vertex
//! VAT: one RGBA `uint16` texel per joint per frame holding
//! the joint's local rotation quaternion, one row for the
//! root translation, and the clip's scalar parameter channels
//! packed four per texel row. Skinning is deferred to the
//! consumer (the trial viewer's sampler is the consumer of
//! record); nothing in this module skins, renders, or knows
//! about meshes. The measured case for the TRS form over a
//! per-vertex position texture is in the trial record
//! (`TRIAL-vat.md` section 1: 844,992 bytes vs ~278 MB at
//! equal fidelity for the fixture rig).
//!
//! Bake semantics are a port of the evaluator of record for
//! the fixture clip's own bake and FK validation,
//! `bake_compute3.sample_keys` (primo wrenna-dance v2
//! scripts): quaternions nlerp with sign alignment,
//! vectors/scalars lerp, holds outside the keyed range, and
//! an exact key hit returns the key's value **unnormalized**.
//! The port is deliberately bug-compatible with that
//! function — it, not the slerp/Hermite evaluator in
//! [`crate::motion_clip_eval`], is what the trial artefact
//! was baked with, and byte-identical reproduction of the
//! trial bake is this module's byte gate.
//!
//! Quantization (the recorded loss, carried in the manifest):
//! - rotation: quaternion components as signed int16, scale
//!   32767, stored offset +32768 in the uint16 channel
//!   (round-half-even, clamped to the channel range);
//! - translation: per-axis min/max bounds over the clip,
//!   uint16 linear (round-half-even); a zero-range axis
//!   encodes 0; the row's alpha channel is 65535 (unused);
//! - parameters: per-channel min/max bounds, uint16 linear;
//!   a zero-range channel encodes 0; unused pack slots are 0.
//!
//! Texture layout: row-major texels, `x = frame`,
//! `y = texel row`; rows `0..J-1` are the rotation joints in
//! sorted order, row `J` is the root translation, rows
//! `J+1..` are the parameter channels (sorted) packed four
//! per row. Each texel is 4 little-endian `uint16` channels.

#![forbid(unsafe_code)]

use std::fmt;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// The manifest format token this baker emits.
pub const VAT_FORMAT: &str = "torogao-trs-cache/1";
/// The clip dialect this baker consumes.
pub const VAT_CLIP_FORMAT: &str = "torogao-motion-clip/2";
/// Bytes per texel (RGBA, uint16 per channel).
pub const TEXEL_BYTES: usize = 8;
/// Maximum channels in one clip document.
pub const CHANNELS_MAX: usize = 4096;
/// Maximum keys across all channels in one document.
pub const KEYS_TOTAL_MAX: usize = 1_000_000;
/// Maximum frames in one bake.
pub const FRAMES_MAX: i64 = 1_000_000;
/// Maximum rotation joints in one bake.
pub const JOINTS_MAX: usize = 4096;
/// Maximum parameter channels in one bake.
pub const PARAMETERS_MAX: usize = 4096;

/// A typed refusal from the TRS cache baker: a stable
/// `TG-VAT-` code plus a human message, the shape this
/// crate's surfaces report (the [`crate::ClipError`] shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VatError {
    code: String,
    message: String,
}

impl VatError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> VatError {
        VatError {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `TG-VAT-CLIP-FORMAT`).
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for VatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for VatError {}

/// The result type every TRS cache operation returns.
pub type VatResult<T> = Result<T, VatError>;

/// Lowercase hex SHA-256 of `bytes` (this crate's digest
/// spelling, matching `motion_clip::freeze_hash`).
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// One channel's keys, reduced to what the sampler needs.
#[derive(Debug, Clone, PartialEq)]
struct Keys {
    frames: Vec<i64>,
    values: Vec<Vec<f64>>,
}

/// Dense-sample a key list at integer frame `f`, a verbatim
/// port of `bake_compute3.sample_keys` semantics (see the
/// module docs): nlerp with sign alignment for quaternions,
/// lerp otherwise, holds outside the keyed range, and an
/// exact key hit returns the stored value unnormalized.
fn sample_keys(keys: &Keys, f: i64, quat: bool) -> Vec<f64> {
    let ks = &keys.frames;
    let vals = &keys.values;
    let last = ks.len() - 1;
    if f <= ks[0] {
        return vals[0].clone();
    }
    if f >= ks[last] {
        return vals[last].clone();
    }
    // The reference walks a cursor with
    // `while j < len-2 and frames[j+1] < f`; from a standing
    // start that lands on the same segment as the last key
    // with frame < f, which is what this scan computes.
    let mut j = 0_usize;
    while (j as i64) < (ks.len() as i64 - 2) && ks[j + 1] < f {
        j += 1;
    }
    if ks[j + 1] == f {
        return vals[j + 1].clone();
    }
    let a = &vals[j];
    let b_raw = &vals[j + 1];
    let t = (f - ks[j]) as f64 / (ks[j + 1] - ks[j]) as f64;
    let mut b = b_raw.clone();
    if quat {
        let dot: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        if dot < 0.0 {
            for component in &mut b {
                *component = -*component;
            }
        }
    }
    let mut v: Vec<f64> = a
        .iter()
        .zip(b.iter())
        .map(|(x, y)| x * (1.0 - t) + y * t)
        .collect();
    if quat {
        let norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        for component in &mut v {
            *component /= norm;
        }
    }
    v
}

/// Round half to even (the reference baker's `round()`),
/// then convert to an integer channel value.
fn round_half_even_i64(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// Quantize one quaternion component: signed int16 at scale
/// 32767, stored offset +32768 in a uint16 channel.
fn quantize_rotation_component(q: f64) -> u16 {
    let scaled = round_half_even_i64(q * 32767.0) + 32768;
    u16::try_from(scaled.clamp(0, 65535)).unwrap_or(0)
}

/// Quantize one bounded scalar: uint16 linear over
/// `[min, max]`; a zero-range bound encodes 0.
fn quantize_bounded(v: f64, min: f64, max: f64) -> u16 {
    if max > min {
        let scaled = round_half_even_i64((v - min) / (max - min) * 65535.0);
        u16::try_from(scaled.clamp(0, 65535)).unwrap_or(0)
    } else {
        0
    }
}

fn required<'a>(doc: &'a Value, key: &str, context: &str) -> VatResult<&'a Value> {
    doc.get(key).ok_or_else(|| {
        VatError::new(
            "TG-VAT-CLIP-SHAPE",
            format!("{context}: missing field {key:?}"),
        )
    })
}

fn as_array<'a>(value: &'a Value, context: &str) -> VatResult<&'a Vec<Value>> {
    value
        .as_array()
        .ok_or_else(|| VatError::new("TG-VAT-CLIP-SHAPE", format!("{context}: not an array")))
}

fn as_str<'a>(value: &'a Value, context: &str) -> VatResult<&'a str> {
    value
        .as_str()
        .ok_or_else(|| VatError::new("TG-VAT-CLIP-SHAPE", format!("{context}: not a string")))
}

fn as_i64(value: &Value, context: &str) -> VatResult<i64> {
    value
        .as_i64()
        .ok_or_else(|| VatError::new("TG-VAT-CLIP-SHAPE", format!("{context}: not an integer")))
}

fn as_f64(value: &Value, context: &str) -> VatResult<f64> {
    value
        .as_f64()
        .ok_or_else(|| VatError::new("TG-VAT-CLIP-SHAPE", format!("{context}: not a number")))
}

/// Parse one channel's keys into sampler form, sorted by
/// frame (the reference sorts before sampling). Key values
/// may be a scalar or an array of numbers.
fn parse_keys(channel: &Value, context: &str) -> VatResult<Keys> {
    let raw_keys = as_array(required(channel, "keys", context)?, context)?;
    if raw_keys.is_empty() {
        return Err(VatError::new(
            "TG-VAT-CLIP-SHAPE",
            format!("{context}: channel carries no keys"),
        ));
    }
    let mut pairs: Vec<(i64, Vec<f64>)> = Vec::with_capacity(raw_keys.len());
    for (index, key) in raw_keys.iter().enumerate() {
        let kctx = format!("{context} key {index}");
        let frame = as_i64(required(key, "frame", &kctx)?, &kctx)?;
        let raw_value = required(key, "value", &kctx)?;
        let value = match raw_value {
            Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(as_f64(item, &kctx)?);
                }
                out
            }
            Value::Number(_) => vec![as_f64(raw_value, &kctx)?],
            _ => {
                return Err(VatError::new(
                    "TG-VAT-CLIP-SHAPE",
                    format!("{kctx}: value is neither a scalar nor an array"),
                ));
            }
        };
        pairs.push((frame, value));
    }
    pairs.sort_by_key(|(frame, _)| *frame);
    for pair in pairs.windows(2) {
        if pair[1].0 <= pair[0].0 {
            return Err(VatError::new(
                "TG-VAT-KEYS",
                format!("{context}: key frames not strictly ascending after sort"),
            ));
        }
        if pair[1].1.len() != pair[0].1.len() {
            return Err(VatError::new(
                "TG-VAT-CLIP-SHAPE",
                format!("{context}: key component counts differ"),
            ));
        }
    }
    Ok(Keys {
        frames: pairs.iter().map(|(frame, _)| *frame).collect(),
        values: pairs.into_iter().map(|(_, value)| value).collect(),
    })
}

/// The clip reduced to the channels the bake consumes, in
/// bake order: rotation joints sorted by name, the one root
/// translation channel, parameter channels sorted by name.
struct BakeChannels {
    rotation: Vec<(String, Keys)>,
    translation: (String, Keys),
    parameters: Vec<(String, Keys)>,
}

/// Classify and collect the clip's channels. Fail-closed:
/// a channel class this bake cannot carry (a morph-target
/// channel, a joint scale, a second translation) is a
/// refusal by name, never a silent drop.
fn collect_channels(doc: &Value) -> VatResult<BakeChannels> {
    let raw_channels = as_array(required(doc, "channels", "clip")?, "clip channels")?;
    if raw_channels.len() > CHANNELS_MAX {
        return Err(VatError::new(
            "TG-VAT-CLIP-BOUND",
            format!(
                "clip carries {} channels, bound is {CHANNELS_MAX}",
                raw_channels.len()
            ),
        ));
    }
    let mut rotation: Vec<(String, Keys)> = Vec::new();
    let mut translation: Option<(String, Keys)> = None;
    let mut parameters: Vec<(String, Keys)> = Vec::new();
    let mut keys_total = 0_usize;
    for (index, channel) in raw_channels.iter().enumerate() {
        let ctx = format!("channel {index}");
        let target = required(channel, "target", &ctx)?;
        let kind = as_str(required(target, "kind", &ctx)?, &ctx)?;
        let name = as_str(required(target, "name", &ctx)?, &ctx)?.to_string();
        let property = as_str(required(target, "property", &ctx)?, &ctx)?;
        let keys = parse_keys(channel, &ctx)?;
        keys_total += keys.frames.len();
        if keys_total > KEYS_TOTAL_MAX {
            return Err(VatError::new(
                "TG-VAT-CLIP-BOUND",
                format!("clip carries more than {KEYS_TOTAL_MAX} keys"),
            ));
        }
        match (kind, property) {
            ("joint", "rotation") => {
                if keys.values[0].len() != 4 {
                    return Err(VatError::new(
                        "TG-VAT-CLIP-SHAPE",
                        format!("{ctx}: rotation for {name:?} is not a quaternion (xyzw)"),
                    ));
                }
                rotation.push((name, keys));
            }
            ("joint", "translation") => {
                if keys.values[0].len() != 3 {
                    return Err(VatError::new(
                        "TG-VAT-CLIP-SHAPE",
                        format!("{ctx}: translation for {name:?} is not a vec3"),
                    ));
                }
                if translation.is_some() {
                    return Err(VatError::new(
                        "TG-VAT-CHANNEL-UNSUPPORTED",
                        format!(
                            "{ctx}: second translation channel {name:?}; \
                             the TRS layout carries exactly one root translation"
                        ),
                    ));
                }
                translation = Some((name, keys));
            }
            ("parameter", "value") => {
                if keys.values[0].len() != 1 {
                    return Err(VatError::new(
                        "TG-VAT-CLIP-SHAPE",
                        format!("{ctx}: parameter {name:?} is not a scalar"),
                    ));
                }
                parameters.push((name, keys));
            }
            _ => {
                return Err(VatError::new(
                    "TG-VAT-CHANNEL-UNSUPPORTED",
                    format!(
                        "{ctx}: channel {kind}:{name}:{property} has no row in \
                         the TRS layout; refusing rather than dropping it"
                    ),
                ));
            }
        }
    }
    let Some(translation) = translation else {
        return Err(VatError::new(
            "TG-VAT-CHANNEL-UNSUPPORTED",
            "clip carries no joint translation channel; the TRS layout \
             requires exactly one (the root translation row)",
        ));
    };
    if rotation.len() > JOINTS_MAX || parameters.len() > PARAMETERS_MAX {
        return Err(VatError::new(
            "TG-VAT-CLIP-BOUND",
            "rotation joints or parameters exceed the bake bounds",
        ));
    }
    rotation.sort_by(|a, b| a.0.cmp(&b.0));
    parameters.sort_by(|a, b| a.0.cmp(&b.0));
    for pair in rotation.windows(2) {
        if pair[0].0 == pair[1].0 {
            return Err(VatError::new(
                "TG-VAT-CLIP-SHAPE",
                format!("duplicate rotation channel for {:?}", pair[0].0),
            ));
        }
    }
    Ok(BakeChannels {
        rotation,
        translation,
        parameters,
    })
}

/// One finished bake: the texture bytes and the manifest
/// document (the manifest's byte form is
/// [`Bake::manifest_bytes`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Bake {
    /// Raw RGBA uint16 little-endian texels, row-major.
    pub texture: Vec<u8>,
    /// SHA-256 of [`Bake::texture`], lowercase hex.
    pub texture_sha256: String,
    /// The bake manifest as a JSON document.
    pub manifest: Value,
}

impl Bake {
    /// The manifest in its byte form: keys sorted, one-space
    /// indent (the trial manifest's shape), so two bakes of
    /// one clip diff cleanly.
    #[must_use]
    pub fn manifest_bytes(&self) -> String {
        let mut out = String::new();
        write_pretty_sorted(&self.manifest, 0, &mut out);
        out.push('\n');
        out
    }
}

fn f64_number(x: f64) -> Value {
    serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number)
}

fn bounds_json(bounds: &[(f64, f64)]) -> Value {
    Value::Array(
        bounds
            .iter()
            .map(|(lo, hi)| Value::Array(vec![f64_number(*lo), f64_number(*hi)]))
            .collect(),
    )
}

/// Bake a frozen `torogao-motion-clip/2` document into a
/// skeletal TRS cache texture plus its bake manifest, per
/// the H6 law: the clip's file hash is in the manifest, the
/// quantization is recorded there as the loss, and any edit
/// to the clip is a re-bake (the manifest hash check on the
/// consumer side refuses a mismatched clip by name).
///
/// `freeze_hash_from_record`: the clip's freeze hash as
/// carried by its record of origin, when the caller has it;
/// it is provenance, never derived from the document here.
///
/// # Errors
/// Typed [`VatError`] on a foreign clip format, a malformed
/// or out-of-bound document, an unsupported channel class,
/// or a range the texture cannot hold.
pub fn bake_clip(clip_bytes: &[u8], freeze_hash_from_record: Option<&str>) -> VatResult<Bake> {
    let doc: Value = serde_json::from_slice(clip_bytes).map_err(|e| {
        VatError::new(
            "TG-VAT-CLIP-PARSE",
            format!("clip JSON does not parse: {e}"),
        )
    })?;
    let format = as_str(required(&doc, "format", "clip")?, "clip format")?;
    if format != VAT_CLIP_FORMAT {
        return Err(VatError::new(
            "TG-VAT-CLIP-FORMAT",
            format!("clip format {format:?} is not {VAT_CLIP_FORMAT:?}"),
        ));
    }
    let name = as_str(required(&doc, "name", "clip")?, "clip name")?.to_string();
    let rig = as_str(required(&doc, "rig", "clip")?, "clip rig")?.to_string();
    let rate = required(&doc, "rate", "clip")?;
    let rate_num = as_i64(required(rate, "num", "clip rate")?, "clip rate num")?;
    let rate_den = as_i64(required(rate, "den", "clip rate")?, "clip rate den")?;
    if rate_num <= 0 || rate_den <= 0 {
        return Err(VatError::new(
            "TG-VAT-CLIP-SHAPE",
            "clip rate must be a positive rational",
        ));
    }
    let range = required(&doc, "range", "clip")?;
    let start = as_i64(required(range, "start", "clip range")?, "clip range start")?;
    let end = as_i64(required(range, "end", "clip range")?, "clip range end")?;
    let frames_i64 = end
        .checked_sub(start)
        .and_then(|d| d.checked_add(1))
        .ok_or_else(|| VatError::new("TG-VAT-CLIP-SHAPE", "clip range is inverted or overflows"))?;
    if frames_i64 <= 0 || frames_i64 > FRAMES_MAX {
        return Err(VatError::new(
            "TG-VAT-CLIP-BOUND",
            format!("clip frame count {frames_i64} outside 1..={FRAMES_MAX}"),
        ));
    }
    let frames = usize::try_from(frames_i64).unwrap_or(0);
    let channels = collect_channels(&doc)?;
    if channels.rotation.is_empty() {
        return Err(VatError::new(
            "TG-VAT-CHANNEL-UNSUPPORTED",
            "clip carries no joint rotation channels; a TRS cache texture              with no joints carries no pose",
        ));
    }

    // Dense-sample every channel at the integer frames of
    // the range (the reference sampler's domain).
    let frame_numbers: Vec<i64> = (start..=end).collect();
    let mut rotation_dense: Vec<Vec<Vec<f64>>> = Vec::with_capacity(channels.rotation.len());
    for (_, keys) in &channels.rotation {
        rotation_dense.push(
            frame_numbers
                .iter()
                .map(|&f| sample_keys(keys, f, true))
                .collect(),
        );
    }
    let translation_dense: Vec<Vec<f64>> = frame_numbers
        .iter()
        .map(|&f| sample_keys(&channels.translation.1, f, false))
        .collect();
    let mut parameter_dense: Vec<Vec<Vec<f64>>> = Vec::with_capacity(channels.parameters.len());
    for (_, keys) in &channels.parameters {
        parameter_dense.push(
            frame_numbers
                .iter()
                .map(|&f| sample_keys(keys, f, false))
                .collect(),
        );
    }

    // Bounds are measured over the dense samples, exactly as
    // the reference measured them.
    let mut translation_bounds = [(0.0_f64, 0.0_f64); 3];
    for axis in 0..3 {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for frame in &translation_dense {
            lo = lo.min(frame[axis]);
            hi = hi.max(frame[axis]);
        }
        translation_bounds[axis] = (lo, hi);
    }
    let mut parameter_bounds: Vec<(f64, f64)> = Vec::with_capacity(channels.parameters.len());
    for dense in &parameter_dense {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for frame in dense {
            lo = lo.min(frame[0]);
            hi = hi.max(frame[0]);
        }
        parameter_bounds.push((lo, hi));
    }

    let joints = channels.rotation.len();
    let param_rows = channels.parameters.len().div_ceil(4);
    let height = joints + 1 + param_rows;
    let mut texture = vec![0_u8; frames * height * TEXEL_BYTES];
    let put = |texture: &mut Vec<u8>, row: usize, frame: usize, texel: [u16; 4]| {
        let offset = (row * frames + frame) * TEXEL_BYTES;
        for (i, channel) in texel.iter().enumerate() {
            texture[offset + i * 2..offset + i * 2 + 2].copy_from_slice(&channel.to_le_bytes());
        }
    };
    for (row, dense) in rotation_dense.iter().enumerate() {
        for (frame, q) in dense.iter().enumerate() {
            put(
                &mut texture,
                row,
                frame,
                [
                    quantize_rotation_component(q[0]),
                    quantize_rotation_component(q[1]),
                    quantize_rotation_component(q[2]),
                    quantize_rotation_component(q[3]),
                ],
            );
        }
    }
    for (frame, v) in translation_dense.iter().enumerate() {
        put(
            &mut texture,
            joints,
            frame,
            [
                quantize_bounded(v[0], translation_bounds[0].0, translation_bounds[0].1),
                quantize_bounded(v[1], translation_bounds[1].0, translation_bounds[1].1),
                quantize_bounded(v[2], translation_bounds[2].0, translation_bounds[2].1),
                65535,
            ],
        );
    }
    for (index, dense) in parameter_dense.iter().enumerate() {
        let row = joints + 1 + index / 4;
        let slot = index % 4;
        let (lo, hi) = parameter_bounds[index];
        for (frame, v) in dense.iter().enumerate() {
            let offset = (row * frames + frame) * TEXEL_BYTES + slot * 2;
            let q = quantize_bounded(v[0], lo, hi);
            texture[offset..offset + 2].copy_from_slice(&q.to_le_bytes());
        }
    }

    let texture_sha256 = sha256_hex(&texture);
    let manifest = build_manifest(
        &name,
        &rig,
        (rate_num, rate_den),
        (start, end),
        frames,
        &channels,
        &translation_bounds,
        &parameter_bounds,
        height,
        &texture,
        &texture_sha256,
        clip_bytes,
        freeze_hash_from_record,
    );
    Ok(Bake {
        texture,
        texture_sha256,
        manifest,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_manifest(
    name: &str,
    rig: &str,
    rate: (i64, i64),
    range: (i64, i64),
    frames: usize,
    channels: &BakeChannels,
    translation_bounds: &[(f64, f64); 3],
    parameter_bounds: &[(f64, f64)],
    height: usize,
    texture: &[u8],
    texture_sha256: &str,
    clip_bytes: &[u8],
    freeze_hash_from_record: Option<&str>,
) -> Value {
    let mut parameter_bounds_obj = Map::new();
    for ((pname, _), bounds) in channels.parameters.iter().zip(parameter_bounds.iter()) {
        parameter_bounds_obj.insert(
            pname.clone(),
            Value::Array(vec![f64_number(bounds.0), f64_number(bounds.1)]),
        );
    }
    let mut quantization = Map::new();
    quantization.insert(
        "parameter".to_string(),
        Value::String("per-channel min/max bounds, uint16 linear".to_string()),
    );
    quantization.insert(
        "parameter_bounds".to_string(),
        Value::Object(parameter_bounds_obj),
    );
    quantization.insert(
        "rotation".to_string(),
        Value::String(
            "quaternion xyzw, signed int16 scale 32767, stored offset +32768 in uint16 channel; decode /32767 then renormalize"
                .to_string(),
        ),
    );
    quantization.insert(
        "translation".to_string(),
        Value::String("per-axis min/max bounds, uint16 linear".to_string()),
    );
    quantization.insert(
        "translation_bounds".to_string(),
        bounds_json(translation_bounds),
    );
    let joints = channels.rotation.len();
    let mut texture_obj = Map::new();
    texture_obj.insert("bin_bytes".to_string(), Value::from(texture.len()));
    texture_obj.insert(
        "bin_sha256".to_string(),
        Value::String(texture_sha256.to_string()),
    );
    texture_obj.insert(
        "format".to_string(),
        Value::String("RGBA uint16 little-endian raw (.bin)".to_string()),
    );
    texture_obj.insert("height_texels".to_string(), Value::from(height));
    texture_obj.insert(
        "layout".to_string(),
        Value::String(format!(
            "pixel(x=frame, y=texel row); rows 0..{} rotation joints (sorted), \
             row {} root translation, rows {}..{} parameter packs of 4 (sorted)",
            joints - 1,
            joints,
            joints + 1,
            height - 1,
        )),
    );
    texture_obj.insert("width_frames".to_string(), Value::from(frames));
    let mut manifest = Map::new();
    manifest.insert(
        "clip_file_sha256".to_string(),
        Value::String(sha256_hex(clip_bytes)),
    );
    manifest.insert(
        "clip_format".to_string(),
        Value::String(VAT_CLIP_FORMAT.to_string()),
    );
    if let Some(freeze) = freeze_hash_from_record {
        manifest.insert(
            "clip_freeze_sha256_from_record".to_string(),
            Value::String(freeze.to_string()),
        );
    }
    manifest.insert("clip_name".to_string(), Value::String(name.to_string()));
    manifest.insert(
        "evaluator".to_string(),
        Value::String(
            "bake_compute3.sample_keys (primo wrenna-dance v2/scripts/bake_compute3.py), \
             Rust port in torogao-format::vat: quat nlerp sign-aligned, vec/scalar lerp, \
             hold outside"
                .to_string(),
        ),
    );
    manifest.insert("format".to_string(), Value::String(VAT_FORMAT.to_string()));
    let mut frame_range = Map::new();
    frame_range.insert("end".to_string(), Value::from(range.1));
    frame_range.insert("start".to_string(), Value::from(range.0));
    manifest.insert("frame_range".to_string(), Value::Object(frame_range));
    manifest.insert("frames".to_string(), Value::from(frames));
    manifest.insert(
        "kind".to_string(),
        Value::String(
            "skeletal TRS texture (VAT-family bone/cache texture; local TRS per joint \
             per frame, RGBA16 texels)"
                .to_string(),
        ),
    );
    manifest.insert(
        "parameters".to_string(),
        Value::Array(
            channels
                .parameters
                .iter()
                .map(|(n, _)| Value::String(n.clone()))
                .collect(),
        ),
    );
    manifest.insert("quantization".to_string(), Value::Object(quantization));
    let mut rate_obj = Map::new();
    rate_obj.insert("den".to_string(), Value::from(rate.1));
    rate_obj.insert("num".to_string(), Value::from(rate.0));
    manifest.insert("rate".to_string(), Value::Object(rate_obj));
    manifest.insert(
        "rig_hierarchy_sha256".to_string(),
        Value::String(rig.to_string()),
    );
    manifest.insert(
        "rotation_joints".to_string(),
        Value::Array(
            channels
                .rotation
                .iter()
                .map(|(n, _)| Value::String(n.clone()))
                .collect(),
        ),
    );
    manifest.insert("texture".to_string(), Value::Object(texture_obj));
    manifest.insert(
        "translation_joint".to_string(),
        Value::String(channels.translation.0.clone()),
    );
    Value::Object(manifest)
}

/// Write a JSON value with sorted object keys and a
/// one-space indent (the trial manifest's byte shape).
/// Floats print through `serde_json`'s shortest-roundtrip
/// form, matching the reference writer's `repr` spelling
/// for the values a manifest carries.
fn write_pretty_sorted(value: &Value, depth: usize, out: &mut String) {
    let pad = " ".repeat(depth + 1);
    let close_pad = " ".repeat(depth);
    match value {
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push_str("{\n");
            for (index, (key, item)) in entries.iter().enumerate() {
                out.push_str(&pad);
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_string()));
                out.push_str(": ");
                write_pretty_sorted(item, depth + 1, out);
                if index + 1 < entries.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&close_pad);
            out.push('}');
        }
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            // Short scalar arrays stay on one line, as in the
            // reference manifest (bounds pairs, joint lists
            // print one per line only when nested in objects —
            // the reference prints every array element on its
            // own line; match it).
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                out.push_str(&pad);
                write_pretty_sorted(item, depth + 1, out);
                if index + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&close_pad);
            out.push(']');
        }
        other => {
            out.push_str(&serde_json::to_string(other).unwrap_or_else(|_| "null".to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(frames: &[i64], values: Vec<Vec<f64>>) -> Keys {
        Keys {
            frames: frames.to_vec(),
            values,
        }
    }

    #[test]
    fn sampler_holds_outside_and_hits_keys_unnormalized() {
        // The reference returns the stored key value as-is
        // on an exact hit — including a non-unit quaternion.
        let k = keys(
            &[2, 4],
            vec![vec![0.0, 0.0, 0.0, 2.0], vec![0.0, 0.0, 0.0, 1.0]],
        );
        assert_eq!(sample_keys(&k, 0, true), vec![0.0, 0.0, 0.0, 2.0]);
        assert_eq!(sample_keys(&k, 2, true), vec![0.0, 0.0, 0.0, 2.0]);
        assert_eq!(sample_keys(&k, 9, true), vec![0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn sampler_nlerp_sign_aligns() {
        // b is the negation of a: sign alignment makes the
        // midpoint a itself (renormalized), not zero.
        let k = keys(
            &[0, 2],
            vec![vec![0.0, 0.0, 0.0, 1.0], vec![0.0, 0.0, 0.0, -1.0]],
        );
        assert_eq!(sample_keys(&k, 1, true), vec![0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn quantization_rounds_half_even() {
        // 0.5 ulp at scale: x.5 rounds to the even neighbour.
        assert_eq!(round_half_even_i64(0.5), 0);
        assert_eq!(round_half_even_i64(1.5), 2);
        assert_eq!(round_half_even_i64(2.5), 2);
        assert_eq!(round_half_even_i64(-0.5), 0);
        assert_eq!(quantize_rotation_component(0.0), 32768);
        assert_eq!(quantize_rotation_component(1.0), 65535);
        assert_eq!(quantize_rotation_component(-1.0), 1);
        assert_eq!(quantize_bounded(0.5, 0.0, 0.0), 0, "zero-range encodes 0");
        assert_eq!(quantize_bounded(0.0, 0.0, 1.0), 0);
        assert_eq!(quantize_bounded(1.0, 0.0, 1.0), 65535);
    }

    #[test]
    fn bake_refuses_foreign_format_and_morph_channels() {
        let foreign = br#"{"format":"torogao-motion-clip/1","name":"x","rate":{"num":30,"den":1},"range":{"start":0,"end":1},"rig":"r","channels":[]}"#;
        assert_eq!(
            bake_clip(foreign, None).unwrap_err().code(),
            "TG-VAT-CLIP-FORMAT"
        );
        let morph = br#"{"format":"torogao-motion-clip/2","name":"x","rate":{"num":30,"den":1},"range":{"start":0,"end":1},"rig":"r","channels":[
            {"target":{"kind":"joint","name":"Hips","property":"translation"},"keys":[{"frame":0,"value":[0.0,1.0,0.0]}]},
            {"target":{"kind":"morph","name":"Fac_A","property":"weight"},"keys":[{"frame":0,"value":0.5}]}
        ]}"#;
        let err = bake_clip(morph, None).unwrap_err();
        assert_eq!(err.code(), "TG-VAT-CHANNEL-UNSUPPORTED");
        assert!(
            err.message().contains("Fac_A"),
            "refusal names the channel: {err}"
        );
    }

    #[test]
    fn bake_tiny_clip_layout() {
        let clip = br#"{"format":"torogao-motion-clip/2","name":"tiny","rate":{"num":30,"den":1},"range":{"start":0,"end":1},"rig":"r","channels":[
            {"target":{"kind":"joint","name":"Hips","property":"rotation"},"keys":[{"frame":0,"value":[0.0,0.0,0.0,1.0]}]},
            {"target":{"kind":"joint","name":"Hips","property":"translation"},"keys":[{"frame":0,"value":[0.0,1.0,0.0]}]},
            {"target":{"kind":"parameter","name":"p.a","property":"value"},"keys":[{"frame":0,"value":0.25}]}
        ]}"#;
        let bake = bake_clip(clip, None).expect("tiny bake");
        // 2 frames x 3 rows (1 joint + translation + 1 param row).
        assert_eq!(bake.texture.len(), 2 * 3 * TEXEL_BYTES);
        assert_eq!(bake.manifest["frames"], Value::from(2));
        assert_eq!(bake.manifest["texture"]["height_texels"], Value::from(3));
        // Translation row alpha is the saturated unused channel.
        let offset = 2 * TEXEL_BYTES; // row 1 (translation), frame 0: (1 * 2 + 0)
        let alpha = u16::from_le_bytes([bake.texture[offset + 6], bake.texture[offset + 7]]);
        assert_eq!(alpha, 65535);
    }
}
