//! H4: the gated `motion-clip/2` exporters (animation-gap
//! census G-8, layer 12).
//!
//! Two exporters live here, both built on the one discipline
//! the census found only in the INP / mmd-ingest surfaces:
//! **every channel gets a named loss-ledger entry, and an
//! export without a loss report does not pass.** Nothing is
//! dropped, quantised, resampled, clamped, or re-interpolated
//! silently.
//!
//! 1. [`export_gltf`] — the promotion of `tools/cliplib/
//!    inject_glb.py` (the tree's only clip→GLB path, which
//!    emitted no loss report and silently LINEARised every
//!    non-step channel, dropping its Hermite tangents) to a
//!    gated Rust exporter. Uniform-interp channels map
//!    exactly (step→STEP, linear→LINEAR, cubic→CUBICSPLINE
//!    with tangents converted d/dframe → d/dsecond, under
//!    which the Hermite product Δ·m is invariant); mixed-
//!    interp channels are LINEARised and the loss is named
//!    with its measured magnitude; parameter channels are
//!    dropped and named; a joint channel naming a node the
//!    skeleton does not carry is a REFUSAL, not a drop.
//! 2. [`export_unity_humanoid`] — motion-clip/2 → the
//!    `torogao-unity-humanoid/1` muscle-curve document a
//!    Unity Editor importer consumes (the reference games'
//!    engine; the census measured 51–55 Humanoid-mapped
//!    bones per avatar, and the muscle table here covers
//!    the full 55-bone standard set). Non-Humanoid aux
//!    bones, non-Hips translation/scale, and parameter
//!    channels are dropped and named; muscle clamping is
//!    named with its magnitude in degrees.
//!
//! Both exporters are GATED: the clip is validated by
//! [`crate::motion_clip::validate_clip`] first, and any
//! refusal aborts the export by name — no partial artefact,
//! no report for a refused clip.
//!
//! Round-trip reconciliation: every channel entry carries
//! `predicted_max_delta`, computed by simulating the exported
//! representation (from its f32-rounded values) against the
//! source evaluator ([`crate::motion_clip_eval`]) at the
//! probe set (every key frame plus every segment midpoint).
//! [`verify_gltf`] / [`verify_unity_humanoid`] re-read the
//! artefact through an independent reader, measure the same
//! deltas, and [`reconcile`] refuses a report whose channels
//! understate (or overstate beyond tolerance) the measured
//! loss, or that fails to name a dropped channel.
//! [`verify_gltf`] additionally runs an independent
//! spec-conformance leg over accessor bounds (required on
//! POSITION attributes and animation inputs, correct
//! wherever carried) — the class of defect the channel
//! reader cannot see and spec-strict loaders refuse on.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::motion_clip::validate_clip;
use crate::motion_clip_eval::{Channel, Clip2, TargetKind, parse_clip2};

/// The loss-report format stamp.
pub const LOSS_REPORT_FORMAT: &str = "torogao-clip-loss-report/1";
/// The Unity Humanoid document format stamp.
pub const UNITY_HUMANOID_FORMAT: &str = "torogao-unity-humanoid/1";
/// The skeleton-definition format stamp.
pub const SKELETON_FORMAT: &str = "torogao-export-skeleton/1";

/// Maximum skeleton nodes an export will bind against.
pub const SKELETON_NODES_MAX: usize = 4096;
/// Maximum GLB bytes an export or read-back will process.
pub const GLB_BYTES_MAX: usize = 256 * 1024 * 1024;

/// A typed export refusal: a stable `TG-EXPORT-` code plus a
/// human message, the shape this crate's surfaces report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportError {
    code: String,
    message: String,
}

impl ExportError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> ExportError {
        ExportError { code: code.into(), message: message.into() }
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

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for ExportError {}

/// The result type every export operation returns.
pub type ExportResult<T> = Result<T, ExportError>;

fn refuse<T>(code: impl Into<String>, message: impl Into<String>) -> ExportResult<T> {
    Err(ExportError::new(code, message))
}

// ----------------------------------------------------------------
// Skeleton definition

/// One skeleton node: rest TRS in glTF convention (translation
/// metres, rotation quaternion xyzw, scale unitless), an
/// optional parent index, and the morph-target names a mesh on
/// this node carries (the weights-channel binding).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkeletonNode {
    /// Node name (the clip channel target name).
    pub name: String,
    /// Parent node index, or null for a root.
    #[serde(default)]
    pub parent: Option<usize>,
    /// Rest translation `[x, y, z]`.
    #[serde(default = "default_translation")]
    pub translation: [f64; 3],
    /// Rest rotation quaternion `[x, y, z, w]`.
    #[serde(default = "default_rotation")]
    pub rotation: [f64; 4],
    /// Rest scale `[x, y, z]`.
    #[serde(default = "default_scale")]
    pub scale: [f64; 3],
    /// Morph target names on this node's mesh, in target order.
    #[serde(default)]
    pub morph_names: Vec<String>,
}

fn default_translation() -> [f64; 3] {
    [0.0, 0.0, 0.0]
}
fn default_rotation() -> [f64; 4] {
    [0.0, 0.0, 0.0, 1.0]
}
fn default_scale() -> [f64; 3] {
    [1.0, 1.0, 1.0]
}

/// A skeleton definition an export binds against.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skeleton {
    /// Format stamp (checked when present).
    #[serde(default)]
    pub format: Option<String>,
    /// Character height in metres (documentary; Unity root
    /// motion is emitted in metres regardless).
    #[serde(default = "default_height")]
    pub height_m: f64,
    /// Nodes in glTF node order.
    pub nodes: Vec<SkeletonNode>,
}

fn default_height() -> f64 {
    1.7
}

impl Skeleton {
    /// Index of the node with this name, if any.
    pub fn node_index(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }
    /// The node carrying this morph target name, and the
    /// target's index on it.
    pub fn morph_owner(&self, morph: &str) -> Option<(usize, usize)> {
        for (i, node) in self.nodes.iter().enumerate() {
            if let Some(j) = node.morph_names.iter().position(|m| m == morph) {
                return Some((i, j));
            }
        }
        None
    }
    fn validate(&self) -> ExportResult<()> {
        if self.nodes.is_empty() || self.nodes.len() > SKELETON_NODES_MAX {
            return refuse(
                "TG-EXPORT-SKELETON-SIZE",
                format!("skeleton carries {} nodes", self.nodes.len()),
            );
        }
        for (i, node) in self.nodes.iter().enumerate() {
            if node.name.is_empty() {
                return refuse("TG-EXPORT-SKELETON-NAME", format!("node {i} has no name"));
            }
            if self.nodes.iter().filter(|n| n.name == node.name).count() > 1 {
                return refuse(
                    "TG-EXPORT-SKELETON-DUP",
                    format!("node name {:?} is used twice", node.name),
                );
            }
            if let Some(parent) = node.parent {
                if parent >= self.nodes.len() || parent == i {
                    return refuse(
                        "TG-EXPORT-SKELETON-PARENT",
                        format!("node {:?} has parent index {parent}", node.name),
                    );
                }
            }
            for value in node.translation.iter().chain(node.rotation.iter()).chain(node.scale.iter()) {
                if !value.is_finite() {
                    return refuse(
                        "TG-EXPORT-SKELETON-NONFINITE",
                        format!("node {:?} carries a non-finite rest value", node.name),
                    );
                }
            }
        }
        Ok(())
    }
}

/// Parses a skeleton definition from its JSON bytes.
pub fn parse_skeleton(bytes: &[u8]) -> ExportResult<Skeleton> {
    let skeleton: Skeleton = serde_json::from_slice(bytes).map_err(|error| {
        ExportError::new("TG-EXPORT-SKELETON-JSON", format!("skeleton is not valid skeleton JSON: {error}"))
    })?;
    if let Some(format) = &skeleton.format {
        if format != SKELETON_FORMAT {
            return refuse(
                "TG-EXPORT-SKELETON-FORMAT",
                format!("skeleton format is {format:?}, not {SKELETON_FORMAT:?}"),
            );
        }
    }
    skeleton.validate()?;
    Ok(skeleton)
}

// ----------------------------------------------------------------
// Loss report

/// One named loss in one channel's ledger entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LossEntry {
    /// The loss kind: `f32_quantisation`,
    /// `tangent_f32_quantisation`, `quaternion_renormalisation`,
    /// `interpolation_linearised`, `weights_resampled`,
    /// `muscle_clamp`, `euler_decomposition`, `channel_dropped`.
    pub kind: String,
    /// The measured magnitude, in `unit`.
    pub magnitude: f64,
    /// The magnitude's unit (`abs`, `degrees`, `keys`, …).
    pub unit: String,
    /// What happened, in words.
    pub detail: String,
}

/// One source channel's ledger entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelLoss {
    /// `joint` | `morph` | `parameter` | `part_set` | `section`.
    pub target_kind: String,
    /// The channel's target name.
    pub target_name: String,
    /// The channel's property.
    pub property: String,
    /// `exported` | `dropped`.
    pub disposition: String,
    /// Every named loss this channel took, in order.
    pub losses: Vec<LossEntry>,
    /// The exporter's simulated round-trip bound: the max
    /// absolute delta (quaternions under the double cover)
    /// between the source evaluator and the exported
    /// representation at the probe set. Verification measures
    /// the real artefact and reconciles against this number.
    pub predicted_max_delta: f64,
    /// Source key count.
    pub keys: usize,
}

/// The per-export loss report. An export without one does
/// not pass its gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LossReport {
    /// Format stamp.
    pub format: String,
    /// `gltf` | `unity-humanoid`.
    pub exporter: String,
    /// The source clip's name.
    pub clip: String,
    /// The source clip's freeze hash, when frozen.
    pub source_freeze: Option<String>,
    /// One entry per source channel, in document order.
    pub channels: Vec<ChannelLoss>,
    /// Count of `exported` entries.
    pub exported_channels: usize,
    /// Count of `dropped` entries.
    pub dropped_channels: usize,
}

impl LossReport {
    fn new(exporter: &str, clip: &Clip2) -> LossReport {
        LossReport {
            format: LOSS_REPORT_FORMAT.to_string(),
            exporter: exporter.to_string(),
            clip: clip.name.clone(),
            source_freeze: None,
            channels: Vec::new(),
            exported_channels: 0,
            dropped_channels: 0,
        }
    }
    fn push(&mut self, entry: ChannelLoss) {
        if entry.disposition == "dropped" {
            self.dropped_channels += 1;
        } else {
            self.exported_channels += 1;
        }
        self.channels.push(entry);
    }
    /// The ledger entry for one channel, if present.
    pub fn entry(&self, kind: &str, name: &str, property: &str) -> Option<&ChannelLoss> {
        self.channels
            .iter()
            .find(|c| c.target_kind == kind && c.target_name == name && c.property == property)
    }
}

// ----------------------------------------------------------------
// Shared evaluation helpers

fn qmul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn qnorm(q: [f64; 4]) -> [f64; 4] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n == 0.0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
}

fn f32_of(v: f64) -> f64 {
    f64::from(v as f32)
}

/// Max absolute component delta; for quaternions, under the
/// double cover (q and −q are the same rotation).
fn delta_max(a: &[f64], b: &[f64], quaternion: bool) -> f64 {
    let direct = a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).fold(0.0f64, f64::max);
    if quaternion {
        let flipped = a.iter().zip(b.iter()).map(|(x, y)| (x + y).abs()).fold(0.0f64, f64::max);
        direct.min(flipped)
    } else {
        direct
    }
}

/// The probe set for one channel: every key frame plus every
/// segment midpoint, ascending.
fn probes(channel: &Channel) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    for (i, key) in channel.keys.iter().enumerate() {
        out.push(key.frame as f64);
        if i + 1 < channel.keys.len() {
            out.push((key.frame + channel.keys[i + 1].frame) as f64 / 2.0);
        }
    }
    out
}

/// The source channel's value in EXPORT space at frame `t`:
/// rotation deltas are composed with the rest rotation
/// (`rest * delta`, the inject_glb binder of record) and
/// renormalised; every other property is already absolute.
fn source_value(channel: &Channel, rest: Option<[f64; 4]>, t: f64) -> Vec<f64> {
    let value = channel.sample(t);
    if channel.target.property == "rotation" {
        let delta = [value[0], value[1], value[2], value[3]];
        let composed = qnorm(qmul(rest.unwrap_or([0.0, 0.0, 0.0, 1.0]), delta));
        return composed.to_vec();
    }
    value
}

/// Gate + parse: validation first (by name), then the
/// evaluator's parser. Returns the parsed clip and the
/// validator's freeze hash.
fn gated_parse(clip_bytes: &[u8]) -> ExportResult<(Clip2, Option<String>)> {
    let report = validate_clip(clip_bytes).map_err(|error| {
        ExportError::new(error.code(), format!("clip refused by the motion-clip/2 gate: {error}"))
    })?;
    let clip = parse_clip2(clip_bytes).map_err(|error| {
        ExportError::new(error.code(), format!("clip refused by the evaluator parser: {error}"))
    })?;
    Ok((clip, report.freeze_sha256))
}

fn dropped_entry(
    kind: &str,
    name: &str,
    property: &str,
    keys: usize,
    magnitude: f64,
    unit: &str,
    detail: String,
) -> ChannelLoss {
    ChannelLoss {
        target_kind: kind.to_string(),
        target_name: name.to_string(),
        property: property.to_string(),
        disposition: "dropped".to_string(),
        losses: vec![LossEntry {
            kind: "channel_dropped".to_string(),
            magnitude,
            unit: unit.to_string(),
            detail,
        }],
        predicted_max_delta: 0.0,
        keys,
    }
}

/// Section-level drops shared by both exporters: the clip's
/// events / exposure / surface sections have no equivalent in
/// either target and are named here, never passed over.
fn section_entries(clip: &Clip2, report: &mut LossReport) {
    if !clip.events.is_empty() {
        report.push(dropped_entry(
            "section",
            "events",
            "events",
            clip.events.len(),
            clip.events.len() as f64,
            "events",
            "the clip's timed-event section has no equivalent in this target".to_string(),
        ));
    }
    if !clip.exposure.is_empty() {
        report.push(dropped_entry(
            "section",
            "exposure",
            "exposure",
            clip.exposure.len(),
            clip.exposure.len() as f64,
            "tracks",
            "the clip's exposure section has no equivalent in this target".to_string(),
        ));
    }
    if clip.surface.is_some() {
        report.push(dropped_entry(
            "section",
            "surface",
            "surface",
            1,
            1.0,
            "layers",
            "the clip's surface residual layer has no equivalent in this target".to_string(),
        ));
    }
    for channel in &clip.part_set_channels {
        report.push(dropped_entry(
            "part_set",
            &channel.target.name,
            "set",
            channel.keys.len(),
            channel.keys.len() as f64,
            "keys",
            "part-set selections are named set choices, not numeric curves; this target cannot carry them".to_string(),
        ));
    }
}

fn parameter_entry(channel: &Channel) -> ChannelLoss {
    let (min, max) = channel
        .keys
        .iter()
        .map(|k| k.value[0])
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    dropped_entry(
        "parameter",
        &channel.target.name,
        &channel.target.property,
        channel.keys.len(),
        max - min,
        "value_range",
        format!(
            "parameter channels have no equivalent in this target; {} keys spanning {min}..={max} dropped",
            channel.keys.len()
        ),
    )
}

// ----------------------------------------------------------------
// glTF exporter

struct SamplerData {
    times: Vec<f32>,
    values: Vec<f32>,
    components: usize,
    interpolation: &'static str,
}

/// Simulates one exported glTF sampler at frame `t`, from its
/// f32-rounded values, under glTF interpolation semantics
/// (STEP hold, LINEAR lerp / normalised-lerp for quaternions,
/// CUBICSPLINE Hermite with tangents w.r.t. seconds).
fn sample_gltf(sampler: &SamplerData, fps: f64, t: f64, quaternion: bool) -> Vec<f64> {
    let n = sampler.components;
    let stride = if sampler.interpolation == "CUBICSPLINE" { 3 } else { 1 };
    let count = sampler.times.len();
    let value_at = |i: usize, slot: usize| -> Vec<f64> {
        let base = (i * stride + slot) * n;
        (0..n).map(|c| f64::from(sampler.values[base + c])).collect()
    };
    let time_s = t / fps;
    if count == 0 {
        return vec![0.0; n];
    }
    if time_s <= f64::from(sampler.times[0]) {
        return value_at(0, if stride == 3 { 1 } else { 0 });
    }
    if time_s >= f64::from(sampler.times[count - 1]) {
        return value_at(count - 1, if stride == 3 { 1 } else { 0 });
    }
    let mut i = 0;
    while i + 1 < count && f64::from(sampler.times[i + 1]) <= time_s {
        i += 1;
    }
    let t0 = f64::from(sampler.times[i]);
    let t1 = f64::from(sampler.times[i + 1]);
    let u = (time_s - t0) / (t1 - t0);
    match sampler.interpolation {
        "STEP" => value_at(i, 0),
        "CUBICSPLINE" => {
            let p0 = value_at(i, 1);
            let m0 = value_at(i, 2);
            let p1 = value_at(i + 1, 1);
            let m1 = value_at(i + 1, 0);
            let dt = t1 - t0;
            let (u2, u3) = (u * u, u * u * u);
            let mut out: Vec<f64> = (0..n)
                .map(|c| {
                    (2.0 * u3 - 3.0 * u2 + 1.0) * p0[c]
                        + (u3 - 2.0 * u2 + u) * dt * m0[c]
                        + (-2.0 * u3 + 3.0 * u2) * p1[c]
                        + (u3 - u2) * dt * m1[c]
                })
                .collect();
            if quaternion {
                let q = qnorm([out[0], out[1], out[2], out[3]]);
                out = q.to_vec();
            }
            out
        }
        _ => {
            let a = value_at(i, 0);
            let b = value_at(i + 1, 0);
            let mut out: Vec<f64> = a.iter().zip(b.iter()).map(|(x, y)| x + (y - x) * u).collect();
            if quaternion {
                let q = qnorm([out[0], out[1], out[2], out[3]]);
                out = q.to_vec();
            }
            out
        }
    }
}

/// Builds the sampler for one joint channel, plus its loss
/// entries and predicted delta.
fn build_joint_sampler(
    channel: &Channel,
    rest: &SkeletonNode,
    fps: f64,
) -> (SamplerData, Vec<LossEntry>, f64) {
    let property = channel.target.property.as_str();
    let quaternion = property == "rotation";
    let n = channel.components();
    let modes: Vec<&str> = channel.keys[..channel.keys.len() - 1]
        .iter()
        .map(|k| k.interp.as_str())
        .collect();
    let uniform = modes.is_empty() || modes.iter().all(|m| *m == modes[0]);
    let mode = if modes.is_empty() {
        "step"
    } else if uniform {
        modes[0]
    } else {
        "linear"
    };

    // Export-space key values (absolute), before f32 rounding.
    let rest_q = rest.rotation;
    let raw_values: Vec<Vec<f64>> = channel
        .keys
        .iter()
        .map(|key| {
            if quaternion {
                let delta = [key.value[0], key.value[1], key.value[2], key.value[3]];
                qnorm(qmul(rest_q, delta)).to_vec()
            } else {
                key.value.clone()
            }
        })
        .collect();

    let mut losses: Vec<LossEntry> = Vec::new();
    // f32 quantisation of the key values.
    let quant = raw_values
        .iter()
        .flat_map(|v| v.iter())
        .map(|v| (v - f32_of(*v)).abs())
        .fold(0.0f64, f64::max);
    if quant > 0.0 {
        losses.push(LossEntry {
            kind: "f32_quantisation".to_string(),
            magnitude: quant,
            unit: "abs".to_string(),
            detail: "key values are stored as glTF f32".to_string(),
        });
    }
    if quaternion {
        let renorm = channel
            .keys
            .iter()
            .map(|key| {
                let d = [key.value[0], key.value[1], key.value[2], key.value[3]];
                let composed = qmul(rest_q, d);
                let norm = (composed.iter().map(|c| c * c).sum::<f64>()).sqrt();
                (norm - 1.0).abs()
            })
            .fold(0.0f64, f64::max);
        if renorm > 0.0 {
            losses.push(LossEntry {
                kind: "quaternion_renormalisation".to_string(),
                magnitude: renorm,
                unit: "abs".to_string(),
                detail: "rest * delta keys are renormalised to the unit sphere, as in inject_glb.py".to_string(),
            });
        }
    }

    let times: Vec<f32> = channel.keys.iter().map(|k| (k.frame as f64 / fps) as f32).collect();
    let mut values: Vec<f32> = Vec::new();
    let interpolation: &'static str;
    match mode {
        "step" => {
            interpolation = "STEP";
            for v in &raw_values {
                values.extend(v.iter().map(|x| *x as f32));
            }
        }
        "cubic" => {
            interpolation = "CUBICSPLINE";
            // Tangent quantisation, measured on the converted
            // (d/dsecond) tangents.
            let mut tquant = 0.0f64;
            let tangent = |key: &crate::motion_clip_eval::Key, out: bool| -> Vec<f64> {
                let raw = if out { &key.out_tangent } else { &key.in_tangent };
                match raw {
                    Some(v) if v.len() == n => {
                        // Rotation tangents live in delta space;
                        // rotating them by the rest quaternion
                        // puts them in export space.
                        if quaternion {
                            let t = [v[0], v[1], v[2], v[3]];
                            let r = qmul(rest_q, t);
                            r.iter().map(|c| c * fps).collect()
                        } else {
                            v.iter().map(|c| c * fps).collect()
                        }
                    }
                    _ => vec![0.0; n],
                }
            };
            for (i, key) in channel.keys.iter().enumerate() {
                let in_t = if i == 0 { vec![0.0; n] } else { tangent(key, false) };
                let out_t = if i + 1 == channel.keys.len() {
                    vec![0.0; n]
                } else {
                    tangent(key, true)
                };
                for t in in_t.iter().chain(out_t.iter()) {
                    tquant = tquant.max((t - f32_of(*t)).abs());
                }
                values.extend(in_t.iter().map(|x| *x as f32));
                values.extend(raw_values[i].iter().map(|x| *x as f32));
                values.extend(out_t.iter().map(|x| *x as f32));
            }
            if tquant > 0.0 {
                losses.push(LossEntry {
                    kind: "tangent_f32_quantisation".to_string(),
                    magnitude: tquant,
                    unit: "abs_per_second".to_string(),
                    detail: "Hermite tangents are converted d/dframe → d/dsecond (×fps) and stored as f32".to_string(),
                });
            }
        }
        _ => {
            interpolation = "LINEAR";
            for v in &raw_values {
                values.extend(v.iter().map(|x| *x as f32));
            }
            if !uniform {
                losses.push(LossEntry {
                    kind: "interpolation_linearised".to_string(),
                    magnitude: 0.0, // filled from the predicted delta below
                    unit: "abs".to_string(),
                    detail: format!(
                        "channel mixes segment modes {modes:?}; one glTF sampler carries one interpolation, so every segment is LINEARised"
                    ),
                });
            } else if quaternion {
                losses.push(LossEntry {
                    kind: "interpolation_linearised".to_string(),
                    magnitude: 0.0,
                    unit: "abs".to_string(),
                    detail: "linear quaternion segments slerp in the source format; glTF LINEAR is normalised lerp".to_string(),
                });
            }
        }
    }

    let sampler = SamplerData { times, values, components: n, interpolation };
    // Predicted round-trip delta: simulate the exported
    // representation against the source evaluator.
    let mut predicted = 0.0f64;
    for t in probes(channel) {
        let source = source_value(channel, Some(rest_q), t);
        let exported = sample_gltf(&sampler, fps, t, quaternion);
        predicted = predicted.max(delta_max(&source, &exported, quaternion));
    }
    for loss in losses.iter_mut() {
        if loss.kind == "interpolation_linearised" && loss.magnitude == 0.0 {
            loss.magnitude = predicted;
        }
    }
    (sampler, losses, predicted)
}

/// The glTF export result: the GLB bytes and their loss report.
#[derive(Debug)]
pub struct GltfExport {
    /// The GLB artefact.
    pub glb: Vec<u8>,
    /// The per-channel loss report.
    pub report: LossReport,
}

/// Exports a motion-clip/2 document to a GLB with animations,
/// gated, with its loss report. The promotion of
/// `tools/cliplib/inject_glb.py` described in the module docs.
pub fn export_gltf(clip_bytes: &[u8], skeleton: &Skeleton) -> ExportResult<GltfExport> {
    skeleton.validate()?;
    let (clip, freeze) = gated_parse(clip_bytes)?;
    let fps = clip.rate.fps();
    let mut report = LossReport::new("gltf", &clip);
    report.source_freeze = freeze;

    // Accessor plumbing over one BIN buffer.
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let add_accessor = |bin: &mut Vec<u8>,
                            buffer_views: &mut Vec<Value>,
                            accessors: &mut Vec<Value>,
                            data: &[f32],
                            components: usize|
     -> usize {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let offset = bin.len();
        for v in data {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        buffer_views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": data.len() * 4}));
        let (ctype, atype) = match components {
            1 => (5126, "SCALAR"),
            3 => (5126, "VEC3"),
            4 => (5126, "VEC4"),
            _ => (5126, "SCALAR"),
        };
        let count = if components == 0 { 0 } else { data.len() / components };
        // Bounds for every accessor, recomputed from the data
        // itself. The glTF spec requires min/max on POSITION
        // accessors and on animation sampler inputs, and a
        // spec-strict loader refuses the whole file when a
        // required bound is absent (the G-8 verdict's Bevy
        // refusal: the synthetic dummy-morph POSITION accessor
        // went out bare). Emitting bounds everywhere, always
        // computed here rather than patched in per call site,
        // closes that class of omission at the cause.
        let mut accessor = json!({"bufferView": buffer_views.len() - 1, "componentType": ctype, "type": atype, "count": count});
        if components > 0 && count > 0 {
            let mut min = vec![f32::INFINITY; components];
            let mut max = vec![f32::NEG_INFINITY; components];
            for element in data.chunks_exact(components).take(count) {
                for (c, v) in element.iter().enumerate() {
                    min[c] = min[c].min(*v);
                    max[c] = max[c].max(*v);
                }
            }
            accessor["min"] = json!(min);
            accessor["max"] = json!(max);
        }
        accessors.push(accessor);
        accessors.len() - 1
    };

    let mut samplers: Vec<Value> = Vec::new();
    let mut channels_json: Vec<Value> = Vec::new();

    // Morph channels group per node; collect them first.
    let mut morph_groups: Vec<(usize, Vec<&Channel>)> = Vec::new();

    for channel in &clip.channels {
        match channel.target.kind {
            TargetKind::Joint => {
                let node_idx = skeleton.node_index(&channel.target.name).ok_or_else(|| {
                    ExportError::new(
                        "TG-EXPORT-UNKNOWN-NODE",
                        format!(
                            "channel targets joint {:?} which the skeleton does not carry; refusing rather than dropping it silently",
                            channel.target.name
                        ),
                    )
                })?;
                let node = &skeleton.nodes[node_idx];
                let (sampler, losses, predicted) = build_joint_sampler(channel, node, fps);
                let tacc = add_accessor(&mut bin, &mut buffer_views, &mut accessors, &sampler.times, 1);
                let vacc = add_accessor(&mut bin, &mut buffer_views, &mut accessors, &sampler.values, sampler.components);
                samplers.push(json!({"input": tacc, "output": vacc, "interpolation": sampler.interpolation}));
                channels_json.push(json!({
                    "sampler": samplers.len() - 1,
                    "target": {"node": node_idx, "path": channel.target.property},
                }));
                report.push(ChannelLoss {
                    target_kind: "joint".to_string(),
                    target_name: channel.target.name.clone(),
                    property: channel.target.property.clone(),
                    disposition: "exported".to_string(),
                    losses,
                    predicted_max_delta: predicted,
                    keys: channel.keys.len(),
                });
            }
            TargetKind::Morph => {
                match skeleton.morph_owner(&channel.target.name) {
                    Some((node_idx, _)) => {
                        if let Some(group) = morph_groups.iter_mut().find(|(i, _)| *i == node_idx) {
                            group.1.push(channel);
                        } else {
                            morph_groups.push((node_idx, vec![channel]));
                        }
                    }
                    None => {
                        report.push(dropped_entry(
                            "morph",
                            &channel.target.name,
                            &channel.target.property,
                            channel.keys.len(),
                            channel.keys.len() as f64,
                            "keys",
                            format!(
                                "no skeleton node carries a morph target named {:?}; the channel is dropped, named here",
                                channel.target.name
                            ),
                        ));
                    }
                }
            }
            TargetKind::Parameter => report.push(parameter_entry(channel)),
            TargetKind::PartSet => {} // named in section_entries via part_set_channels
        }
    }

    // Morph groups → one weights channel per node.
    for (node_idx, group) in &morph_groups {
        let node = &skeleton.nodes[*node_idx];
        let width = node.morph_names.len();
        let mut frames: Vec<i64> = group.iter().flat_map(|c| c.keys.iter().map(|k| k.frame)).collect();
        frames.sort_unstable();
        frames.dedup();
        let resampled = group.iter().any(|c| c.keys.len() != frames.len());
        let all_step = group
            .iter()
            .all(|c| c.keys[..c.keys.len() - 1].iter().all(|k| k.interp == "step"));
        let times: Vec<f32> = frames.iter().map(|f| (*f as f64 / fps) as f32).collect();
        let mut values: Vec<f32> = Vec::new();
        for frame in &frames {
            let mut row = vec![0.0f64; width];
            for channel in group.iter() {
                let (_, mi) = skeleton.morph_owner(&channel.target.name).expect("grouped by owner");
                row[mi] = channel.sample(*frame as f64)[0];
            }
            values.extend(row.iter().map(|v| *v as f32));
        }
        let sampler = SamplerData {
            times: times.clone(),
            values: values.clone(),
            components: width,
            interpolation: if all_step { "STEP" } else { "LINEAR" },
        };
        let tacc = add_accessor(&mut bin, &mut buffer_views, &mut accessors, &times, 1);
        // glTF weights accessors are SCALAR with count =
        // keys × morph width.
        let vacc = add_accessor(&mut bin, &mut buffer_views, &mut accessors, &values, 1);
        samplers.push(json!({"input": tacc, "output": vacc, "interpolation": sampler.interpolation}));
        channels_json.push(json!({
            "sampler": samplers.len() - 1,
            "target": {"node": node_idx, "path": "weights"},
        }));
        // Per-source-channel ledger entries + predicted deltas.
        for channel in group.iter() {
            let (_, mi) = skeleton.morph_owner(&channel.target.name).expect("grouped by owner");
            let mut losses = Vec::new();
            let quant = channel
                .keys
                .iter()
                .map(|k| (k.value[0] - f32_of(k.value[0])).abs())
                .fold(0.0f64, f64::max);
            if quant > 0.0 {
                losses.push(LossEntry {
                    kind: "f32_quantisation".to_string(),
                    magnitude: quant,
                    unit: "abs".to_string(),
                    detail: "morph weights are stored as glTF f32".to_string(),
                });
            }
            if resampled {
                losses.push(LossEntry {
                    kind: "weights_resampled".to_string(),
                    magnitude: 0.0,
                    unit: "abs".to_string(),
                    detail: format!(
                        "morph channels on node {:?} key on different frames; all are resampled onto the union of {} key frames for the shared weights channel",
                        node.name,
                        frames.len()
                    ),
                });
            }
            if !all_step {
                losses.push(LossEntry {
                    kind: "interpolation_linearised".to_string(),
                    magnitude: 0.0,
                    unit: "abs".to_string(),
                    detail: "the shared weights channel is LINEAR (or STEP); per-channel cubic/linear segment shapes are approximated between union frames".to_string(),
                });
            }
            // Predicted: simulate the weights sampler for this
            // morph's component against the source channel.
            let mut predicted = 0.0f64;
            for t in probes(channel) {
                let source = channel.sample(t)[0];
                let exported_row = sample_gltf(&sampler, fps, t, false);
                predicted = predicted.max((source - exported_row[mi]).abs());
            }
            for loss in losses.iter_mut() {
                if (loss.kind == "weights_resampled" || loss.kind == "interpolation_linearised")
                    && loss.magnitude == 0.0
                {
                    loss.magnitude = predicted;
                }
            }
            report.push(ChannelLoss {
                target_kind: "morph".to_string(),
                target_name: channel.target.name.clone(),
                property: channel.target.property.clone(),
                disposition: "exported".to_string(),
                losses,
                predicted_max_delta: predicted,
                keys: channel.keys.len(),
            });
        }
    }

    section_entries(&clip, &mut report);

    // Nodes JSON (children derived from parents), with a
    // minimal mesh for morph-carrying nodes so the weights
    // channel has a legal target.
    let mut meshes: Vec<Value> = Vec::new();
    let mut nodes_json: Vec<Value> = Vec::new();
    // One shared dummy POSITION accessor for morph meshes.
    let dummy_pos = add_accessor(
        &mut bin,
        &mut buffer_views,
        &mut accessors,
        &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        3,
    );
    for (i, node) in skeleton.nodes.iter().enumerate() {
        let mut entry = json!({"name": node.name});
        if node.translation != [0.0, 0.0, 0.0] {
            entry["translation"] = json!(node.translation);
        }
        if node.rotation != [0.0, 0.0, 0.0, 1.0] {
            entry["rotation"] = json!(node.rotation);
        }
        if node.scale != [1.0, 1.0, 1.0] {
            entry["scale"] = json!(node.scale);
        }
        let children: Vec<usize> = skeleton
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.parent == Some(i))
            .map(|(j, _)| j)
            .collect();
        if !children.is_empty() {
            entry["children"] = json!(children);
        }
        if !node.morph_names.is_empty() {
            let targets: Vec<Value> = node.morph_names.iter().map(|_| json!({})).collect();
            meshes.push(json!({
                "primitives": [{"attributes": {"POSITION": dummy_pos}, "targets": targets}],
                "weights": vec![0.0; node.morph_names.len()],
            }));
            entry["mesh"] = json!(meshes.len() - 1);
            if let Some(mesh) = meshes.last_mut() {
                mesh["extras"] = json!({"morph_names": node.morph_names});
            }
        }
        nodes_json.push(entry);
    }
    let roots: Vec<usize> = skeleton
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.parent.is_none())
        .map(|(i, _)| i)
        .collect();

    let mut gltf = json!({
        "asset": {"version": "2.0", "generator": "torogao-format clip_export (H4/G-8)"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes_json,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": buffer_views,
        "accessors": accessors,
        "animations": [{"name": clip.name, "samplers": samplers, "channels": channels_json}],
    });
    if !meshes.is_empty() {
        gltf["meshes"] = json!(meshes);
    }
    let mut json_bytes = serde_json::to_vec(&gltf).map_err(|error| {
        ExportError::new("TG-EXPORT-GLTF-JSON", format!("glTF JSON does not serialise: {error}"))
    })?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb: Vec<u8> = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    Ok(GltfExport { glb, report })
}

/// Reads a skeleton definition back out of a GLB's node list
/// (the `inject_glb.py` input shape): names, parents, rest
/// TRS, and morph names from the mesh extras this exporter
/// writes (absent extras → no morphs).
pub fn skeleton_from_glb(glb: &[u8]) -> ExportResult<Skeleton> {
    let (gltf, _) = read_glb(glb)?;
    let nodes = gltf["nodes"].as_array().ok_or_else(|| {
        ExportError::new("TG-EXPORT-GLB-SHAPE", "GLB JSON carries no nodes array")
    })?;
    // Parent map from children lists.
    let mut parents: Vec<Option<usize>> = vec![None; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        if let Some(children) = node["children"].as_array() {
            for child in children {
                if let Some(c) = child.as_u64() {
                    if (c as usize) < parents.len() {
                        parents[c as usize] = Some(i);
                    }
                }
            }
        }
    }
    let meshes = gltf["meshes"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        let vec_of = |field: &str, default: Vec<f64>| -> Vec<f64> {
            node[field]
                .as_array()
                .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
                .unwrap_or(default)
        };
        let t = vec_of("translation", vec![0.0, 0.0, 0.0]);
        let r = vec_of("rotation", vec![0.0, 0.0, 0.0, 1.0]);
        let s = vec_of("scale", vec![1.0, 1.0, 1.0]);
        let mut morph_names = Vec::new();
        if let Some(mesh_idx) = node["mesh"].as_u64() {
            if let Some(names) = meshes
                .get(mesh_idx as usize)
                .and_then(|m| m["extras"]["morph_names"].as_array())
            {
                morph_names = names.iter().filter_map(|n| n.as_str().map(str::to_string)).collect();
            }
        }
        out.push(SkeletonNode {
            name: node["name"].as_str().unwrap_or_default().to_string(),
            parent: parents[i],
            translation: [t[0], t[1], t[2]],
            rotation: [r[0], r[1], r[2], r[3]],
            scale: [s[0], s[1], s[2]],
            morph_names,
        });
    }
    let skeleton = Skeleton { format: None, height_m: default_height(), nodes: out };
    skeleton.validate()?;
    Ok(skeleton)
}

/// Splits a GLB into its JSON document and BIN chunk.
fn read_glb(glb: &[u8]) -> ExportResult<(Value, Vec<u8>)> {
    if glb.len() > GLB_BYTES_MAX || glb.len() < 20 || &glb[0..4] != b"glTF" {
        return refuse("TG-EXPORT-GLB-MAGIC", "artefact is not a GLB (bad magic or size)");
    }
    let read_u32 = |at: usize| -> u32 {
        u32::from_le_bytes([glb[at], glb[at + 1], glb[at + 2], glb[at + 3]])
    };
    let json_len = read_u32(12) as usize;
    if 20 + json_len > glb.len() || &glb[16..20] != b"JSON" {
        return refuse("TG-EXPORT-GLB-SHAPE", "GLB JSON chunk is malformed");
    }
    let gltf: Value = serde_json::from_slice(&glb[20..20 + json_len]).map_err(|error| {
        ExportError::new("TG-EXPORT-GLB-SHAPE", format!("GLB JSON chunk does not parse: {error}"))
    })?;
    let bin_at = 20 + json_len;
    let mut bin = Vec::new();
    if bin_at + 8 <= glb.len() && &glb[bin_at + 4..bin_at + 8] == b"BIN\0" {
        let bin_len = read_u32(bin_at) as usize;
        if bin_at + 8 + bin_len <= glb.len() {
            bin = glb[bin_at + 8..bin_at + 8 + bin_len].to_vec();
        }
    }
    Ok((gltf, bin))
}

fn read_accessor(gltf: &Value, bin: &[u8], index: usize) -> ExportResult<Vec<f64>> {
    let accessor = gltf["accessors"]
        .get(index)
        .ok_or_else(|| ExportError::new("TG-EXPORT-GLB-SHAPE", format!("accessor {index} is missing")))?;
    let components = match accessor["type"].as_str() {
        Some("SCALAR") => 1,
        Some("VEC3") => 3,
        Some("VEC4") => 4,
        other => {
            return refuse(
                "TG-EXPORT-GLB-SHAPE",
                format!("accessor {index} has unsupported type {other:?} (weights accessors are read as SCALAR streams)"),
            )
        }
    };
    // Weights channels are stored with a VEC-typed accessor
    // whose component count is the morph width; the caller
    // passes that width through the JSON type when it is not
    // one of the fixed shapes — handled by read_accessor_wide.
    let _ = components;
    read_accessor_wide(gltf, bin, index, components)
}

fn read_accessor_wide(gltf: &Value, bin: &[u8], index: usize, components: usize) -> ExportResult<Vec<f64>> {
    let accessor = gltf["accessors"]
        .get(index)
        .ok_or_else(|| ExportError::new("TG-EXPORT-GLB-SHAPE", format!("accessor {index} is missing")))?;
    let view_index = accessor["bufferView"].as_u64().unwrap_or(0) as usize;
    let view = gltf["bufferViews"]
        .get(view_index)
        .ok_or_else(|| ExportError::new("TG-EXPORT-GLB-SHAPE", format!("bufferView {view_index} is missing")))?;
    let offset = view["byteOffset"].as_u64().unwrap_or(0) as usize;
    let total_floats = view["byteLength"].as_u64().unwrap_or(0) as usize / 4;
    let mut out = Vec::with_capacity(total_floats);
    for i in 0..total_floats {
        let at = offset + i * 4;
        if at + 4 > bin.len() {
            return refuse("TG-EXPORT-GLB-SHAPE", "accessor overruns the BIN chunk");
        }
        out.push(f64::from(f32::from_le_bytes([bin[at], bin[at + 1], bin[at + 2], bin[at + 3]])));
    }
    let _ = components;
    Ok(out)
}

/// Reconciles measured round-trip deltas against a loss
/// report. Refuses, by name, when a measured delta exceeds
/// the report's prediction (an understating report), when a
/// prediction overstates beyond tolerance (a report that
/// cries wolf fails the same gate), or when a channel the
/// report calls exported has no measurement (or vice versa).
pub fn reconcile(
    report: &LossReport,
    measured: &[((String, String, String), f64)],
) -> ExportResult<()> {
    for entry in &report.channels {
        if entry.disposition != "exported" {
            continue;
        }
        let key = (entry.target_kind.clone(), entry.target_name.clone(), entry.property.clone());
        let found = measured.iter().find(|(k, _)| *k == key);
        let Some((_, delta)) = found else {
            return refuse(
                "TG-EXPORT-RECONCILE-MISSING",
                format!(
                    "channel {} {} {} is reported exported but the artefact carries no measurable channel for it",
                    entry.target_kind, entry.target_name, entry.property
                ),
            );
        };
        let predicted = entry.predicted_max_delta;
        if *delta > predicted + 1e-6 {
            return refuse(
                "TG-EXPORT-RECONCILE-UNDERSTATED",
                format!(
                    "channel {} {} {}: measured round-trip delta {delta:.6e} exceeds the loss report's predicted {predicted:.6e}; the report understates the loss",
                    entry.target_kind, entry.target_name, entry.property
                ),
            );
        }
        let slack = if predicted == 0.0 { 1e-6 } else { predicted * 0.05 + 1e-6 };
        if predicted - *delta > slack {
            return refuse(
                "TG-EXPORT-RECONCILE-OVERSTATED",
                format!(
                    "channel {} {} {}: loss report predicts {predicted:.6e} but the measured round-trip delta is {delta:.6e}; the report overstates the loss beyond tolerance",
                    entry.target_kind, entry.target_name, entry.property
                ),
            );
        }
    }
    for (key, _) in measured {
        if report.entry(&key.0, &key.1, &key.2).is_none() {
            return refuse(
                "TG-EXPORT-RECONCILE-UNREPORTED",
                format!(
                    "artefact carries channel {} {} {} that the loss report never names",
                    key.0, key.1, key.2
                ),
            );
        }
    }
    Ok(())
}

/// Reads exactly one accessor's elements out of the BIN
/// chunk (accessor count × the type's component width, from
/// the bufferView offset plus the accessor's own byteOffset).
/// The spec-bounds leg reads through this, never through the
/// exporter's writer-side bookkeeping.
fn accessor_floats(gltf: &Value, bin: &[u8], index: usize, components: usize) -> ExportResult<Vec<f64>> {
    let accessor = gltf["accessors"]
        .get(index)
        .ok_or_else(|| ExportError::new("TG-EXPORT-GLB-SHAPE", format!("accessor {index} is missing")))?;
    let view_index = accessor["bufferView"].as_u64().unwrap_or(0) as usize;
    let view = gltf["bufferViews"]
        .get(view_index)
        .ok_or_else(|| ExportError::new("TG-EXPORT-GLB-SHAPE", format!("bufferView {view_index} is missing")))?;
    let offset = view["byteOffset"].as_u64().unwrap_or(0) as usize
        + accessor["byteOffset"].as_u64().unwrap_or(0) as usize;
    let count = accessor["count"].as_u64().unwrap_or(0) as usize;
    let total = count * components;
    if offset + total * 4 > bin.len() {
        return refuse("TG-EXPORT-GLB-SHAPE", format!("accessor {index} overruns the BIN chunk"));
    }
    let mut out = Vec::with_capacity(total);
    for i in 0..total {
        let at = offset + i * 4;
        out.push(f64::from(f32::from_le_bytes([bin[at], bin[at + 1], bin[at + 2], bin[at + 3]])));
    }
    Ok(out)
}

/// Independent spec-conformance leg of the verify gate:
/// accessor bounds. The reconcile leg below measures channel
/// deltas through the exporter's own reader, which never
/// looks at min/max — so a spec-required bound could be
/// missing (or wrong) and every delta still reconcile, while
/// a spec-strict loader refuses the file outright (the G-8
/// verdict: Bevy's loader rejected the export over the dummy
/// morph mesh's bare POSITION accessor). This leg is the
/// gate's own check of that class, computed from the artefact
/// alone:
///
/// - bounds are REQUIRED on every POSITION attribute
///   accessor (mesh primitives and morph targets) and on
///   every animation sampler input accessor — absence
///   refuses as `TG-EXPORT-GLB-SPEC-BOUNDS`;
/// - any bounds the artefact DOES carry, on any accessor,
///   must be CORRECT: recomputed per component from the BIN
///   data and compared exactly — a wrong or wrong-width
///   bound refuses as `TG-EXPORT-GLB-SPEC-BOUNDS-WRONG`.
fn check_accessor_bounds(gltf: &Value, bin: &[u8]) -> ExportResult<()> {
    let accessors = gltf["accessors"].as_array().ok_or_else(|| {
        ExportError::new("TG-EXPORT-GLB-SHAPE", "GLB JSON carries no accessors array")
    })?;
    // Accessors the spec requires bounds on.
    let mut required: Vec<usize> = Vec::new();
    for mesh in gltf["meshes"].as_array().cloned().unwrap_or_default() {
        for primitive in mesh["primitives"].as_array().cloned().unwrap_or_default() {
            if let Some(position) = primitive["attributes"]["POSITION"].as_u64() {
                required.push(position as usize);
            }
            for target in primitive["targets"].as_array().cloned().unwrap_or_default() {
                if let Some(position) = target["POSITION"].as_u64() {
                    required.push(position as usize);
                }
            }
        }
    }
    for animation in gltf["animations"].as_array().cloned().unwrap_or_default() {
        for sampler in animation["samplers"].as_array().cloned().unwrap_or_default() {
            if let Some(input) = sampler["input"].as_u64() {
                required.push(input as usize);
            }
        }
    }
    for (index, accessor) in accessors.iter().enumerate() {
        let (min, max) = match (accessor["min"].as_array(), accessor["max"].as_array()) {
            (Some(min), Some(max)) => (min, max),
            _ => {
                if required.contains(&index) {
                    return refuse(
                        "TG-EXPORT-GLB-SPEC-BOUNDS",
                        format!(
                            "accessor {index} is used where the glTF spec requires min/max bounds (a POSITION attribute or an animation sampler input) but the artefact carries none; spec-strict loaders refuse such a file"
                        ),
                    );
                }
                continue;
            }
        };
        // Bounds present: they must be right. Only f32
        // accessors can be recomputed here; other component
        // types are outside this exporter's output class and
        // the channel reader refuses them on its own leg.
        if accessor["componentType"].as_u64() != Some(5126) {
            continue;
        }
        let components = match accessor["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            _ => continue,
        };
        if min.len() != components || max.len() != components {
            return refuse(
                "TG-EXPORT-GLB-SPEC-BOUNDS-WRONG",
                format!(
                    "accessor {index} declares bounds of width {}/{} for a {}-component type",
                    min.len(),
                    max.len(),
                    components
                ),
            );
        }
        let floats = accessor_floats(gltf, bin, index, components)?;
        if floats.is_empty() {
            continue;
        }
        let mut computed_min = vec![f64::INFINITY; components];
        let mut computed_max = vec![f64::NEG_INFINITY; components];
        for element in floats.chunks_exact(components) {
            for (c, v) in element.iter().enumerate() {
                computed_min[c] = computed_min[c].min(*v);
                computed_max[c] = computed_max[c].max(*v);
            }
        }
        for c in 0..components {
            let (declared_min, declared_max) = (min[c].as_f64(), max[c].as_f64());
            if declared_min != Some(computed_min[c]) || declared_max != Some(computed_max[c]) {
                return refuse(
                    "TG-EXPORT-GLB-SPEC-BOUNDS-WRONG",
                    format!(
                        "accessor {index} declares min/max [{declared_min:?}..={declared_max:?}] on component {c} but the BIN data recomputes to [{}..={}]; declared bounds must equal the data",
                        computed_min[c], computed_max[c]
                    ),
                );
            }
        }
    }
    Ok(())
}

/// Round-trip gate for the glTF exporter: re-reads the GLB,
/// runs the independent accessor-bounds spec leg, measures
/// every exported channel against the source clip at the
/// probe set, and reconciles against the report.
pub fn verify_gltf(
    clip_bytes: &[u8],
    skeleton: &Skeleton,
    glb: &[u8],
    report: &LossReport,
) -> ExportResult<Vec<((String, String, String), f64)>> {
    let (clip, _) = gated_parse(clip_bytes)?;
    let fps = clip.rate.fps();
    let (gltf, bin) = read_glb(glb)?;
    check_accessor_bounds(&gltf, &bin)?;
    let animation = gltf["animations"]
        .get(0)
        .ok_or_else(|| ExportError::new("TG-EXPORT-GLB-SHAPE", "GLB carries no animation"))?;
    // Build measured samplers keyed by (node name, path).
    struct Measured {
        sampler: SamplerData,
        node: String,
        path: String,
        morph_width: usize,
    }
    let mut measured_samplers: Vec<Measured> = Vec::new();
    for channel_json in animation["channels"].as_array().cloned().unwrap_or_default() {
        let sampler_idx = channel_json["sampler"].as_u64().unwrap_or(0) as usize;
        let sampler_json = animation["samplers"]
            .get(sampler_idx)
            .ok_or_else(|| ExportError::new("TG-EXPORT-GLB-SHAPE", "animation sampler is missing"))?;
        let node_idx = channel_json["target"]["node"].as_u64().unwrap_or(0) as usize;
        let node_name = gltf["nodes"][node_idx]["name"].as_str().unwrap_or_default().to_string();
        let path = channel_json["target"]["path"].as_str().unwrap_or_default().to_string();
        let input_idx = sampler_json["input"].as_u64().unwrap_or(0) as usize;
        let output_idx = sampler_json["output"].as_u64().unwrap_or(0) as usize;
        let times_raw = read_accessor(&gltf, &bin, input_idx)?;
        let times: Vec<f32> = times_raw.iter().map(|v| *v as f32).collect();
        let out_accessor = &gltf["accessors"][output_idx];
        let out_type = out_accessor["type"].as_str().unwrap_or("SCALAR");
        let morph_width = if path == "weights" {
            // The width is the morph-target count on the
            // node's mesh (the weights accessor is SCALAR with
            // count = keys × width, so width cannot be
            // recovered from the accessor alone).
            let mesh_idx = gltf["nodes"][node_idx]["mesh"].as_u64().unwrap_or(0) as usize;
            gltf["meshes"][mesh_idx]["primitives"][0]["targets"]
                .as_array()
                .map(|targets| targets.len())
                .unwrap_or(0)
        } else {
            0
        };
        let _ = out_accessor;
        let components = if path == "weights" {
            morph_width
        } else {
            match out_type {
                "VEC3" => 3,
                "VEC4" => 4,
                _ => 1,
            }
        };
        let values_raw = read_accessor_wide(&gltf, &bin, output_idx, components)?;
        let values: Vec<f32> = values_raw.iter().map(|v| *v as f32).collect();
        measured_samplers.push(Measured {
            sampler: SamplerData {
                times,
                values,
                components,
                interpolation: match sampler_json["interpolation"].as_str() {
                    Some("STEP") => "STEP",
                    Some("CUBICSPLINE") => "CUBICSPLINE",
                    _ => "LINEAR",
                },
            },
            node: node_name,
            path,
            morph_width,
        });
    }

    let mut measured: Vec<((String, String, String), f64)> = Vec::new();
    for channel in &clip.channels {
        match channel.target.kind {
            TargetKind::Joint => {
                let node = skeleton
                    .nodes
                    .iter()
                    .find(|n| n.name == channel.target.name)
                    .ok_or_else(|| {
                        ExportError::new(
                            "TG-EXPORT-UNKNOWN-NODE",
                            format!("channel targets joint {:?} absent from the skeleton", channel.target.name),
                        )
                    })?;
                let found = measured_samplers
                    .iter()
                    .find(|m| m.node == channel.target.name && m.path == channel.target.property)
                    .ok_or_else(|| {
                        ExportError::new(
                            "TG-EXPORT-RECONCILE-MISSING",
                            format!("artefact carries no channel for joint {} {}", channel.target.name, channel.target.property),
                        )
                    })?;
                let quaternion = channel.target.property == "rotation";
                let mut delta = 0.0f64;
                for t in probes(channel) {
                    let source = source_value(channel, Some(node.rotation), t);
                    let got = sample_gltf(&found.sampler, fps, t, quaternion);
                    delta = delta.max(delta_max(&source, &got, quaternion));
                }
                measured.push((
                    ("joint".to_string(), channel.target.name.clone(), channel.target.property.clone()),
                    delta,
                ));
            }
            TargetKind::Morph => {
                if skeleton.morph_owner(&channel.target.name).is_none() {
                    continue; // reported dropped; must be absent
                }
                let (node_idx, mi) = skeleton.morph_owner(&channel.target.name).expect("checked above");
                let node_name = skeleton.nodes[node_idx].name.clone();
                let found = measured_samplers
                    .iter()
                    .find(|m| m.node == node_name && m.path == "weights")
                    .ok_or_else(|| {
                        ExportError::new(
                            "TG-EXPORT-RECONCILE-MISSING",
                            format!("artefact carries no weights channel for node {node_name}"),
                        )
                    })?;
                let mut delta = 0.0f64;
                for t in probes(channel) {
                    let source = channel.sample(t)[0];
                    let row = sample_gltf(&found.sampler, fps, t, false);
                    delta = delta.max((source - row[mi]).abs());
                }
                measured.push((
                    ("morph".to_string(), channel.target.name.clone(), channel.target.property.clone()),
                    delta,
                ));
            }
            TargetKind::Parameter | TargetKind::PartSet => {}
        }
    }
    reconcile(report, &measured)?;
    Ok(measured)
}

// ----------------------------------------------------------------
// Unity Humanoid exporter

/// One axis of one Humanoid bone's muscle mapping: the Unity
/// muscle name, the Euler axis it reads (0 = x, 1 = y,
/// 2 = z, ZXY order — Unity's Euler order), and the muscle
/// limit in degrees (muscle value = angle / limit, clamped
/// to [-1, 1]).
#[derive(Debug, Clone, Copy)]
pub struct MuscleAxis {
    /// Unity muscle name, e.g. `Left Upper Arm Front-Back`.
    pub muscle: &'static str,
    /// Euler axis index.
    pub axis: usize,
    /// Muscle limit, degrees.
    pub limit_deg: f64,
}

/// The Humanoid muscle table: the full 55-bone standard set
/// the census measured on the reference avatars (51–55 mapped
/// bones each). Bones not in this table are aux bones —
/// Humanoid has no muscles for them.
pub fn humanoid_muscles(bone: &str) -> Option<Vec<MuscleAxis>> {
    let a = |muscle: &'static str, axis: usize, limit_deg: f64| MuscleAxis { muscle, axis, limit_deg };
    let tri = |front: &'static str, side: &'static str, twist: &'static str, limits: [f64; 3]| {
        vec![a(front, 0, limits[0]), a(side, 2, limits[1]), a(twist, 1, limits[2])]
    };
    let named = match bone {
        "Spine" => tri("Spine Front-Back", "Spine Left-Right", "Spine Twist", [40.0, 40.0, 30.0]),
        "Chest" => tri("Chest Front-Back", "Chest Left-Right", "Chest Twist", [40.0, 40.0, 30.0]),
        "UpperChest" => {
            tri("Upper Chest Front-Back", "Upper Chest Left-Right", "Upper Chest Twist", [40.0, 40.0, 30.0])
        }
        "Neck" => vec![
            a("Neck Nod Down-Up", 0, 40.0),
            a("Neck Tilt Left-Right", 2, 40.0),
            a("Neck Turn Left-Right", 1, 55.0),
        ],
        "Head" => vec![
            a("Head Nod Down-Up", 0, 50.0),
            a("Head Tilt Left-Right", 2, 45.0),
            a("Head Turn Left-Right", 1, 70.0),
        ],
        "Jaw" => vec![a("Jaw Close", 0, 30.0), a("Jaw Left-Right", 1, 15.0)],
        "LeftEye" => vec![a("Left Eye Down-Up", 0, 30.0), a("Left Eye In-Out", 1, 35.0)],
        "RightEye" => vec![a("Right Eye Down-Up", 0, 30.0), a("Right Eye In-Out", 1, 35.0)],
        _ => {
            // Sides: Left / Right prefixed limb bones.
            let (side, rest) = if let Some(rest) = bone.strip_prefix("Left") {
                ("Left", rest)
            } else if let Some(rest) = bone.strip_prefix("Right") {
                ("Right", rest)
            } else {
                return None;
            };
            // Muscle names are per-side string literals in
            // Unity; build them from the side at run time via
            // leaked-free static pairs: match the full bone
            // name against the generated table below.
            let _ = (side, rest);
            return humanoid_muscles_sided(bone);
        }
    };
    Some(named)
}

fn humanoid_muscles_sided(bone: &str) -> Option<Vec<MuscleAxis>> {
    let a = |muscle: &'static str, axis: usize, limit_deg: f64| MuscleAxis { muscle, axis, limit_deg };
    let pair = |bone: &str| -> Option<Vec<MuscleAxis>> {
        let v = match bone {
            "LeftShoulder" | "RightShoulder" => vec![
                a(if bone.starts_with("Left") { "Left Shoulder Down-Up" } else { "Right Shoulder Down-Up" }, 2, 30.0),
                a(if bone.starts_with("Left") { "Left Shoulder Front-Back" } else { "Right Shoulder Front-Back" }, 0, 60.0),
            ],
            "LeftUpperArm" | "RightUpperArm" => vec![
                a(if bone.starts_with("Left") { "Left Upper Arm Down-Up" } else { "Right Upper Arm Down-Up" }, 2, 90.0),
                a(if bone.starts_with("Left") { "Left Upper Arm Front-Back" } else { "Right Upper Arm Front-Back" }, 0, 90.0),
                a(if bone.starts_with("Left") { "Left Upper Arm Twist In-Out" } else { "Right Upper Arm Twist In-Out" }, 1, 90.0),
            ],
            "LeftLowerArm" | "RightLowerArm" => vec![
                a(if bone.starts_with("Left") { "Left Lower Arm Stretch" } else { "Right Lower Arm Stretch" }, 0, 140.0),
                a(if bone.starts_with("Left") { "Left Lower Arm Twist In-Out" } else { "Right Lower Arm Twist In-Out" }, 1, 90.0),
            ],
            "LeftHand" | "RightHand" => vec![
                a(if bone.starts_with("Left") { "Left Hand Down-Up" } else { "Right Hand Down-Up" }, 0, 80.0),
                a(if bone.starts_with("Left") { "Left Hand In-Out" } else { "Right Hand In-Out" }, 2, 40.0),
            ],
            "LeftUpperLeg" | "RightUpperLeg" => vec![
                a(if bone.starts_with("Left") { "Left Upper Leg Front-Back" } else { "Right Upper Leg Front-Back" }, 0, 110.0),
                a(if bone.starts_with("Left") { "Left Upper Leg In-Out" } else { "Right Upper Leg In-Out" }, 2, 60.0),
                a(if bone.starts_with("Left") { "Left Upper Leg Twist In-Out" } else { "Right Upper Leg Twist In-Out" }, 1, 60.0),
            ],
            "LeftLowerLeg" | "RightLowerLeg" => vec![
                a(if bone.starts_with("Left") { "Left Lower Leg Stretch" } else { "Right Lower Leg Stretch" }, 0, 120.0),
                a(if bone.starts_with("Left") { "Left Lower Leg Twist In-Out" } else { "Right Lower Leg Twist In-Out" }, 1, 45.0),
            ],
            "LeftFoot" | "RightFoot" => vec![
                a(if bone.starts_with("Left") { "Left Foot Up-Down" } else { "Right Foot Up-Down" }, 0, 50.0),
                a(if bone.starts_with("Left") { "Left Foot Twist In-Out" } else { "Right Foot Twist In-Out" }, 1, 35.0),
            ],
            "LeftToes" | "RightToes" => vec![
                a(if bone.starts_with("Left") { "Left Toes Up-Down" } else { "Right Toes Up-Down" }, 0, 40.0),
                a(if bone.starts_with("Left") { "Left Toes Twist In-Out" } else { "Right Toes Twist In-Out" }, 1, 25.0),
            ],
            _ => return finger_muscles(bone),
        };
        Some(v)
    };
    pair(bone)
}

fn finger_muscles(bone: &str) -> Option<Vec<MuscleAxis>> {
    // Bone names: <Side><Finger><Segment>, Finger in
    // Thumb/Index/Middle/Ring/Little, Segment in
    // Proximal/Intermediate/Distal (muscle segments 1/2/3).
    let (side, rest) = if let Some(r) = bone.strip_prefix("Left") {
        ("Left", r)
    } else if let Some(r) = bone.strip_prefix("Right") {
        ("Right", r)
    } else {
        return None;
    };
    let fingers = ["Thumb", "Index", "Middle", "Ring", "Little"];
    let segments = [("Proximal", 1), ("Intermediate", 2), ("Distal", 3)];
    for finger in fingers {
        if let Some(tail) = rest.strip_prefix(finger) {
            for (segment, number) in segments {
                if tail == segment {
                    // Muscle names are string literals in
                    // Unity's table; the estate document
                    // carries the composed name.
                    let stretch = match (side, finger, number) {
                        ("Left", "Thumb", 1) => "Left Thumb 1 Stretched",
                        ("Left", "Thumb", 2) => "Left Thumb 2 Stretched",
                        ("Left", "Thumb", 3) => "Left Thumb 3 Stretched",
                        ("Left", "Index", 1) => "Left Index 1 Stretched",
                        ("Left", "Index", 2) => "Left Index 2 Stretched",
                        ("Left", "Index", 3) => "Left Index 3 Stretched",
                        ("Left", "Middle", 1) => "Left Middle 1 Stretched",
                        ("Left", "Middle", 2) => "Left Middle 2 Stretched",
                        ("Left", "Middle", 3) => "Left Middle 3 Stretched",
                        ("Left", "Ring", 1) => "Left Ring 1 Stretched",
                        ("Left", "Ring", 2) => "Left Ring 2 Stretched",
                        ("Left", "Ring", 3) => "Left Ring 3 Stretched",
                        ("Left", "Little", 1) => "Left Little 1 Stretched",
                        ("Left", "Little", 2) => "Left Little 2 Stretched",
                        ("Left", "Little", 3) => "Left Little 3 Stretched",
                        ("Right", "Thumb", 1) => "Right Thumb 1 Stretched",
                        ("Right", "Thumb", 2) => "Right Thumb 2 Stretched",
                        ("Right", "Thumb", 3) => "Right Thumb 3 Stretched",
                        ("Right", "Index", 1) => "Right Index 1 Stretched",
                        ("Right", "Index", 2) => "Right Index 2 Stretched",
                        ("Right", "Index", 3) => "Right Index 3 Stretched",
                        ("Right", "Middle", 1) => "Right Middle 1 Stretched",
                        ("Right", "Middle", 2) => "Right Middle 2 Stretched",
                        ("Right", "Middle", 3) => "Right Middle 3 Stretched",
                        ("Right", "Ring", 1) => "Right Ring 1 Stretched",
                        ("Right", "Ring", 2) => "Right Ring 2 Stretched",
                        ("Right", "Ring", 3) => "Right Ring 3 Stretched",
                        ("Right", "Little", 1) => "Right Little 1 Stretched",
                        ("Right", "Little", 2) => "Right Little 2 Stretched",
                        ("Right", "Little", 3) => "Right Little 3 Stretched",
                        _ => return None,
                    };
                    let mut out = vec![MuscleAxis { muscle: stretch, axis: 0, limit_deg: 90.0 }];
                    if number == 1 {
                        let spread = match (side, finger) {
                            ("Left", "Thumb") => "Left Thumb Spread",
                            ("Left", "Index") => "Left Index Spread",
                            ("Left", "Middle") => "Left Middle Spread",
                            ("Left", "Ring") => "Left Ring Spread",
                            ("Left", "Little") => "Left Little Spread",
                            ("Right", "Thumb") => "Right Thumb Spread",
                            ("Right", "Index") => "Right Index Spread",
                            ("Right", "Middle") => "Right Middle Spread",
                            ("Right", "Ring") => "Right Ring Spread",
                            ("Right", "Little") => "Right Little Spread",
                            _ => return None,
                        };
                        out.push(MuscleAxis { muscle: spread, axis: 2, limit_deg: 30.0 });
                    }
                    return Some(out);
                }
            }
        }
    }
    None
}

/// Every Humanoid bone name in the table (55 bones).
pub fn humanoid_bone_names() -> Vec<&'static str> {
    let mut out = vec![
        "Hips", "Spine", "Chest", "UpperChest", "Neck", "Head", "Jaw", "LeftEye", "RightEye",
    ];
    for side in ["Left", "Right"] {
        for limb in ["Shoulder", "UpperArm", "LowerArm", "Hand", "UpperLeg", "LowerLeg", "Foot", "Toes"] {
            out.push(match (side, limb) {
                ("Left", "Shoulder") => "LeftShoulder",
                ("Right", "Shoulder") => "RightShoulder",
                ("Left", "UpperArm") => "LeftUpperArm",
                ("Right", "UpperArm") => "RightUpperArm",
                ("Left", "LowerArm") => "LeftLowerArm",
                ("Right", "LowerArm") => "RightLowerArm",
                ("Left", "Hand") => "LeftHand",
                ("Right", "Hand") => "RightHand",
                ("Left", "UpperLeg") => "LeftUpperLeg",
                ("Right", "UpperLeg") => "RightUpperLeg",
                ("Left", "LowerLeg") => "LeftLowerLeg",
                ("Right", "LowerLeg") => "RightLowerLeg",
                ("Left", "Foot") => "LeftFoot",
                ("Right", "Foot") => "RightFoot",
                ("Left", "Toes") => "LeftToes",
                ("Right", "Toes") => "RightToes",
                _ => unreachable!(),
            });
        }
        for finger in ["Thumb", "Index", "Middle", "Ring", "Little"] {
            for segment in ["Proximal", "Intermediate", "Distal"] {
                out.push(match (side, finger, segment) {
                    ("Left", "Thumb", "Proximal") => "LeftThumbProximal",
                    ("Left", "Thumb", "Intermediate") => "LeftThumbIntermediate",
                    ("Left", "Thumb", "Distal") => "LeftThumbDistal",
                    ("Left", "Index", "Proximal") => "LeftIndexProximal",
                    ("Left", "Index", "Intermediate") => "LeftIndexIntermediate",
                    ("Left", "Index", "Distal") => "LeftIndexDistal",
                    ("Left", "Middle", "Proximal") => "LeftMiddleProximal",
                    ("Left", "Middle", "Intermediate") => "LeftMiddleIntermediate",
                    ("Left", "Middle", "Distal") => "LeftMiddleDistal",
                    ("Left", "Ring", "Proximal") => "LeftRingProximal",
                    ("Left", "Ring", "Intermediate") => "LeftRingIntermediate",
                    ("Left", "Ring", "Distal") => "LeftRingDistal",
                    ("Left", "Little", "Proximal") => "LeftLittleProximal",
                    ("Left", "Little", "Intermediate") => "LeftLittleIntermediate",
                    ("Left", "Little", "Distal") => "LeftLittleDistal",
                    ("Right", "Thumb", "Proximal") => "RightThumbProximal",
                    ("Right", "Thumb", "Intermediate") => "RightThumbIntermediate",
                    ("Right", "Thumb", "Distal") => "RightThumbDistal",
                    ("Right", "Index", "Proximal") => "RightIndexProximal",
                    ("Right", "Index", "Intermediate") => "RightIndexIntermediate",
                    ("Right", "Index", "Distal") => "RightIndexDistal",
                    ("Right", "Middle", "Proximal") => "RightMiddleProximal",
                    ("Right", "Middle", "Intermediate") => "RightMiddleIntermediate",
                    ("Right", "Middle", "Distal") => "RightMiddleDistal",
                    ("Right", "Ring", "Proximal") => "RightRingProximal",
                    ("Right", "Ring", "Intermediate") => "RightRingIntermediate",
                    ("Right", "Ring", "Distal") => "RightRingDistal",
                    ("Right", "Little", "Proximal") => "RightLittleProximal",
                    ("Right", "Little", "Intermediate") => "RightLittleIntermediate",
                    ("Right", "Little", "Distal") => "RightLittleDistal",
                    _ => unreachable!(),
                });
            }
        }
    }
    out
}

/// Quaternion → Euler angles in degrees, ZXY order (Unity's
/// Euler order), for the compose convention
/// q = qy · qx · qz.
fn quat_to_euler_zxy_deg(q: [f64; 4]) -> [f64; 3] {
    let [x, y, z, w] = qnorm(q);
    // Rotation matrix (row-major) of the quaternion.
    let m = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ];
    // M = My · Mx · Mz: M[1][2] = −sin(x); M[1][0..2] give z;
    // M[0][2], M[2][2] give y.
    let ex = (-m[1][2]).clamp(-1.0, 1.0).asin();
    let ey = m[0][2].atan2(m[2][2]);
    let ez = m[1][0].atan2(m[1][1]);
    [ex.to_degrees(), ey.to_degrees(), ez.to_degrees()]
}

/// Picks the Euler branch nearest `previous` among the
/// equivalent representations of the same rotation: the
/// extracted branch, the flipped branch
/// (±180 − ex, ey + 180, ez + 180), and ±360 shifts. Without
/// this, a 170° swing extracts as (10°, 180°, 180°) and the
/// muscle limits clamp the wrong axes — the decomposition
/// loss the report names would be an artefact of the branch,
/// not of the motion.
fn euler_branch_near(euler: [f64; 3], previous: [f64; 3]) -> [f64; 3] {
    let wrap = |deg: f64| -> f64 {
        let mut d = deg % 360.0;
        if d > 180.0 {
            d -= 360.0;
        }
        if d < -180.0 {
            d += 360.0;
        }
        d
    };
    let flipped_ex = if euler[0] >= 0.0 { 180.0 - euler[0] } else { -180.0 - euler[0] };
    let bases = [
        euler,
        [flipped_ex, wrap(euler[1] + 180.0), wrap(euler[2] + 180.0)],
    ];
    let mut best = euler;
    let mut best_cost = f64::INFINITY;
    for base in bases {
        for sx in [-360.0, 0.0, 360.0] {
            for sy in [-360.0, 0.0, 360.0] {
                for sz in [-360.0, 0.0, 360.0] {
                    let candidate = [base[0] + sx, base[1] + sy, base[2] + sz];
                    let cost: f64 = candidate
                        .iter()
                        .zip(previous.iter())
                        .map(|(c, p)| (c - p) * (c - p))
                        .sum();
                    if cost < best_cost {
                        best_cost = cost;
                        best = candidate;
                    }
                }
            }
        }
    }
    best
}

/// Euler angles in degrees, ZXY order → quaternion
/// (q = qy · qx · qz). The exact inverse of
/// [`quat_to_euler_zxy_deg`] away from the gimbal pole.
fn euler_zxy_deg_to_quat(e: [f64; 3]) -> [f64; 4] {
    let half = |deg: f64| deg.to_radians() / 2.0;
    let qx = [half(e[0]).sin(), 0.0, 0.0, half(e[0]).cos()];
    let qy = [0.0, half(e[1]).sin(), 0.0, half(e[1]).cos()];
    let qz = [0.0, 0.0, half(e[2]).sin(), half(e[2]).cos()];
    qnorm(qmul(qy, qmul(qx, qz)))
}

/// One curve in the Unity document: a name and its keys as
/// `[frame, value]` pairs (values are f32-rounded, as a Unity
/// importer would receive them).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnityCurve {
    /// Muscle name, `RootT.x` / `RootQ.w`, or `blendShape.<name>`.
    pub name: String,
    /// True when the source channel is uniformly `step`: the
    /// importer must author stepped tangents, and the
    /// verification reader holds values between keys.
    #[serde(default)]
    pub stepped: bool,
    /// `[frame, value]` keys, ascending.
    pub keys: Vec<[f64; 2]>,
}

/// The Unity Humanoid export result.
#[derive(Debug)]
pub struct UnityExport {
    /// The `torogao-unity-humanoid/1` document (JSON value).
    pub document: Value,
    /// The per-channel loss report.
    pub report: LossReport,
}

fn sample_curve(curve: &UnityCurve, t: f64) -> f64 {
    let keys = &curve.keys;
    if keys.is_empty() {
        return 0.0;
    }
    if t <= keys[0][0] {
        return keys[0][1];
    }
    let last = keys[keys.len() - 1];
    if t >= last[0] {
        return last[1];
    }
    let mut i = 0;
    while i + 1 < keys.len() && keys[i + 1][0] <= t {
        i += 1;
    }
    if curve.stepped {
        return keys[i][1];
    }
    let (f0, v0) = (keys[i][0], keys[i][1]);
    let (f1, v1) = (keys[i + 1][0], keys[i + 1][1]);
    v0 + (v1 - v0) * ((t - f0) / (f1 - f0))
}

fn channel_stepped(channel: &Channel) -> bool {
    channel.keys[..channel.keys.len().saturating_sub(1)]
        .iter()
        .all(|k| k.interp == "step")
}

/// Exports a motion-clip/2 document to the Unity Humanoid
/// muscle-curve form, gated, with its loss report.
pub fn export_unity_humanoid(clip_bytes: &[u8], skeleton: &Skeleton) -> ExportResult<UnityExport> {
    skeleton.validate()?;
    let (clip, freeze) = gated_parse(clip_bytes)?;
    let mut report = LossReport::new("unity-humanoid", &clip);
    report.source_freeze = freeze;
    let mut curves: Vec<UnityCurve> = Vec::new();

    for channel in &clip.channels {
        match channel.target.kind {
            TargetKind::Joint => {
                let node = skeleton
                    .nodes
                    .iter()
                    .find(|n| n.name == channel.target.name)
                    .ok_or_else(|| {
                        ExportError::new(
                            "TG-EXPORT-UNKNOWN-NODE",
                            format!(
                                "channel targets joint {:?} which the skeleton does not carry; refusing rather than dropping it silently",
                                channel.target.name
                            ),
                        )
                    })?;
                let stepped = channel_stepped(channel);
                match channel.target.property.as_str() {
                    "rotation" => {
                        if channel.target.name == "Hips" {
                            // Root orientation: absolute
                            // quaternion curves (RootQ), the
                            // Unity humanoid root-motion form.
                            let mut losses = Vec::new();
                            let mut component_curves: Vec<UnityCurve> = ["x", "y", "z", "w"]
                                .iter()
                                .map(|c| UnityCurve { name: format!("RootQ.{c}"), stepped, keys: Vec::new() })
                                .collect();
                            let mut quant = 0.0f64;
                            for key in &channel.keys {
                                let delta = [key.value[0], key.value[1], key.value[2], key.value[3]];
                                let absolute = qnorm(qmul(node.rotation, delta));
                                for (ci, curve) in component_curves.iter_mut().enumerate() {
                                    quant = quant.max((absolute[ci] - f32_of(absolute[ci])).abs());
                                    curve.keys.push([key.frame as f64, f32_of(absolute[ci])]);
                                }
                            }
                            if quant > 0.0 {
                                losses.push(LossEntry {
                                    kind: "f32_quantisation".to_string(),
                                    magnitude: quant,
                                    unit: "abs".to_string(),
                                    detail: "RootQ components are stored as f32".to_string(),
                                });
                            }
                            let mut predicted = 0.0f64;
                            for t in probes(channel) {
                                let source = source_value(channel, Some(node.rotation), t);
                                let got: Vec<f64> =
                                    component_curves.iter().map(|c| sample_curve(c, t)).collect();
                                let got = qnorm([got[0], got[1], got[2], got[3]]).to_vec();
                                predicted = predicted.max(delta_max(&source, &got, true));
                            }
                            curves.extend(component_curves);
                            report.push(ChannelLoss {
                                target_kind: "joint".to_string(),
                                target_name: channel.target.name.clone(),
                                property: "rotation".to_string(),
                                disposition: "exported".to_string(),
                                losses,
                                predicted_max_delta: predicted,
                                keys: channel.keys.len(),
                            });
                            continue;
                        }
                        let Some(muscles) = humanoid_muscles(&channel.target.name) else {
                            // Aux bone: no Humanoid muscle.
                            let max_angle = channel
                                .keys
                                .iter()
                                .map(|k| {
                                    let w = k.value[3].abs().clamp(0.0, 1.0);
                                    2.0 * w.acos().to_degrees()
                                })
                                .fold(0.0f64, f64::max);
                            report.push(dropped_entry(
                                "joint",
                                &channel.target.name,
                                "rotation",
                                channel.keys.len(),
                                max_angle,
                                "degrees",
                                format!(
                                    "bone {:?} is not in the Humanoid muscle table (aux bone); its rotation channel (peak {} keys, max delta angle {max_angle:.3}°) is dropped",
                                    channel.target.name,
                                    channel.keys.len()
                                ),
                            ));
                            continue;
                        };
                        // Muscle curves per axis.
                        let mut losses: Vec<LossEntry> = Vec::new();
                        let mut clamp_max = 0.0f64;
                        let mut quant_max = 0.0f64;
                        let mut axis_curves: Vec<(MuscleAxis, UnityCurve)> = muscles
                            .iter()
                            .map(|m| {
                                (
                                    *m,
                                    UnityCurve { name: m.muscle.to_string(), stepped, keys: Vec::new() },
                                )
                            })
                            .collect();
                        let mut previous_euler = [0.0f64; 3];
                        for key in &channel.keys {
                            let delta = [key.value[0], key.value[1], key.value[2], key.value[3]];
                            let euler = euler_branch_near(quat_to_euler_zxy_deg(delta), previous_euler);
                            previous_euler = euler;
                            for (muscle, curve) in axis_curves.iter_mut() {
                                let raw = euler[muscle.axis] / muscle.limit_deg;
                                let clamped = raw.clamp(-1.0, 1.0);
                                clamp_max = clamp_max
                                    .max((raw - clamped).abs() * muscle.limit_deg);
                                quant_max = quant_max.max((clamped - f32_of(clamped)).abs());
                                curve.keys.push([key.frame as f64, f32_of(clamped)]);
                            }
                        }
                        if clamp_max > 0.0 {
                            losses.push(LossEntry {
                                kind: "muscle_clamp".to_string(),
                                magnitude: clamp_max,
                                unit: "degrees".to_string(),
                                detail: "an Euler axis exceeded its muscle limit and was clamped to [-1, 1]".to_string(),
                            });
                        }
                        if quant_max > 0.0 {
                            losses.push(LossEntry {
                                kind: "f32_quantisation".to_string(),
                                magnitude: quant_max,
                                unit: "abs".to_string(),
                                detail: "muscle values are stored as f32".to_string(),
                            });
                        }
                        losses.push(LossEntry {
                            kind: "euler_decomposition".to_string(),
                            magnitude: 0.0,
                            unit: "abs".to_string(),
                            detail: "delta quaternions are decomposed to ZXY Euler angles and read through per-axis muscle limits; the round-trip bound below is the measured cost of that decomposition at the probe set".to_string(),
                        });
                        // Predicted: simulate the muscle
                        // round-trip at the probe set.
                        let mut predicted = 0.0f64;
                        for t in probes(channel) {
                            let source = channel.sample(t);
                            let mut euler = [0.0f64; 3];
                            for (muscle, curve) in axis_curves.iter() {
                                euler[muscle.axis] = sample_curve(curve, t) * muscle.limit_deg;
                            }
                            let got = euler_zxy_deg_to_quat(euler).to_vec();
                            predicted = predicted.max(delta_max(&source, &got, true));
                        }
                        for loss in losses.iter_mut() {
                            if loss.kind == "euler_decomposition" {
                                loss.magnitude = predicted;
                            }
                        }
                        curves.extend(axis_curves.into_iter().map(|(_, c)| c));
                        report.push(ChannelLoss {
                            target_kind: "joint".to_string(),
                            target_name: channel.target.name.clone(),
                            property: "rotation".to_string(),
                            disposition: "exported".to_string(),
                            losses,
                            predicted_max_delta: predicted,
                            keys: channel.keys.len(),
                        });
                    }
                    "translation" => {
                        if channel.target.name == "Hips" {
                            let mut losses = Vec::new();
                            let mut component_curves: Vec<UnityCurve> = ["x", "y", "z"]
                                .iter()
                                .map(|c| UnityCurve { name: format!("RootT.{c}"), stepped, keys: Vec::new() })
                                .collect();
                            let mut quant = 0.0f64;
                            for key in &channel.keys {
                                for (ci, curve) in component_curves.iter_mut().enumerate() {
                                    quant = quant.max((key.value[ci] - f32_of(key.value[ci])).abs());
                                    curve.keys.push([key.frame as f64, f32_of(key.value[ci])]);
                                }
                            }
                            if quant > 0.0 {
                                losses.push(LossEntry {
                                    kind: "f32_quantisation".to_string(),
                                    magnitude: quant,
                                    unit: "abs".to_string(),
                                    detail: "RootT components (metres) are stored as f32".to_string(),
                                });
                            }
                            let mut predicted = 0.0f64;
                            for t in probes(channel) {
                                let source = channel.sample(t);
                                let got: Vec<f64> =
                                    component_curves.iter().map(|c| sample_curve(c, t)).collect();
                                predicted = predicted.max(delta_max(&source, &got, false));
                            }
                            curves.extend(component_curves);
                            report.push(ChannelLoss {
                                target_kind: "joint".to_string(),
                                target_name: channel.target.name.clone(),
                                property: "translation".to_string(),
                                disposition: "exported".to_string(),
                                losses,
                                predicted_max_delta: predicted,
                                keys: channel.keys.len(),
                            });
                        } else {
                            let range = (0..3)
                                .map(|ci| {
                                    let (lo, hi) = channel.keys.iter().map(|k| k.value[ci]).fold(
                                        (f64::INFINITY, f64::NEG_INFINITY),
                                        |(lo, hi), v| (lo.min(v), hi.max(v)),
                                    );
                                    hi - lo
                                })
                                .fold(0.0f64, f64::max);
                            report.push(dropped_entry(
                                "joint",
                                &channel.target.name,
                                "translation",
                                channel.keys.len(),
                                range,
                                "metres",
                                format!(
                                    "Humanoid root motion carries Hips translation only; {:?} translation (peak component range {range:.4} m) is dropped",
                                    channel.target.name
                                ),
                            ));
                        }
                    }
                    _ => {
                        report.push(dropped_entry(
                            "joint",
                            &channel.target.name,
                            &channel.target.property,
                            channel.keys.len(),
                            channel.keys.len() as f64,
                            "keys",
                            format!(
                                "Humanoid muscle clips carry no {:?} channel for {:?}; dropped",
                                channel.target.property, channel.target.name
                            ),
                        ));
                    }
                }
            }
            TargetKind::Morph => {
                let stepped = channel_stepped(channel);
                let curve = UnityCurve {
                    name: format!("blendShape.{}", channel.target.name),
                    stepped,
                    keys: channel
                        .keys
                        .iter()
                        .map(|k| [k.frame as f64, f32_of(k.value[0] * 100.0)])
                        .collect(),
                };
                let quant = channel
                    .keys
                    .iter()
                    .map(|k| (k.value[0] - f32_of(k.value[0] * 100.0) / 100.0).abs())
                    .fold(0.0f64, f64::max);
                let mut losses = Vec::new();
                if quant > 0.0 {
                    losses.push(LossEntry {
                        kind: "f32_quantisation".to_string(),
                        magnitude: quant,
                        unit: "abs".to_string(),
                        detail: "blend-shape weights are rescaled 0..=1 → 0..=100 (the Unity convention) and stored as f32".to_string(),
                    });
                }
                let mut predicted = 0.0f64;
                for t in probes(channel) {
                    let source = channel.sample(t)[0];
                    let got = sample_curve(&curve, t) / 100.0;
                    predicted = predicted.max((source - got).abs());
                }
                curves.push(curve);
                report.push(ChannelLoss {
                    target_kind: "morph".to_string(),
                    target_name: channel.target.name.clone(),
                    property: channel.target.property.clone(),
                    disposition: "exported".to_string(),
                    losses,
                    predicted_max_delta: predicted,
                    keys: channel.keys.len(),
                });
            }
            TargetKind::Parameter => report.push(parameter_entry(channel)),
            TargetKind::PartSet => {}
        }
    }
    section_entries(&clip, &mut report);

    let document = json!({
        "format": UNITY_HUMANOID_FORMAT,
        "clip": clip.name,
        "rate": {"num": clip.rate.num, "den": clip.rate.den},
        "fps": clip.rate.fps(),
        "range": {"start": clip.range.start, "end": clip.range.end},
        "loop": clip.loop_range.map(|l| json!({"start": l.start, "end": l.end})),
        "height_m": skeleton.height_m,
        "consumer": "a Unity Editor importer that authors a Humanoid AnimationClip: muscle curves by name, RootT/RootQ root motion, blendShape.* curves rescaled 0..100; stepped curves must be authored with stepped tangents",
        "curves": curves,
    });
    Ok(UnityExport { document, report })
}

/// Round-trip gate for the Unity exporter: re-reads the
/// document, reconstructs every exported channel at the
/// probe set, and reconciles against the report.
pub fn verify_unity_humanoid(
    clip_bytes: &[u8],
    skeleton: &Skeleton,
    document: &Value,
    report: &LossReport,
) -> ExportResult<Vec<((String, String, String), f64)>> {
    let (clip, _) = gated_parse(clip_bytes)?;
    if document["format"].as_str() != Some(UNITY_HUMANOID_FORMAT) {
        return refuse("TG-EXPORT-UNITY-FORMAT", "document is not a torogao-unity-humanoid/1 document");
    }
    let curves: Vec<UnityCurve> = serde_json::from_value(document["curves"].clone()).map_err(|error| {
        ExportError::new("TG-EXPORT-UNITY-SHAPE", format!("document curves do not parse: {error}"))
    })?;
    let find = |name: &str| -> Option<&UnityCurve> { curves.iter().find(|c| c.name == name) };

    let mut measured: Vec<((String, String, String), f64)> = Vec::new();
    for channel in &clip.channels {
        match channel.target.kind {
            TargetKind::Joint => match channel.target.property.as_str() {
                "rotation" if channel.target.name == "Hips" => {
                    let node = skeleton
                        .nodes
                        .iter()
                        .find(|n| n.name == "Hips")
                        .ok_or_else(|| ExportError::new("TG-EXPORT-UNKNOWN-NODE", "skeleton carries no Hips node"))?;
                    let mut delta = 0.0f64;
                    for t in probes(channel) {
                        let source = source_value(channel, Some(node.rotation), t);
                        let mut got = [0.0f64; 4];
                        for (ci, comp) in ["x", "y", "z", "w"].iter().enumerate() {
                            let curve = find(&format!("RootQ.{comp}")).ok_or_else(|| {
                                ExportError::new("TG-EXPORT-RECONCILE-MISSING", format!("document carries no RootQ.{comp} curve"))
                            })?;
                            got[ci] = sample_curve(curve, t);
                        }
                        let got = qnorm(got).to_vec();
                        delta = delta.max(delta_max(&source, &got, true));
                    }
                    measured.push((("joint".into(), "Hips".into(), "rotation".into()), delta));
                }
                "rotation" => {
                    let Some(muscles) = humanoid_muscles(&channel.target.name) else {
                        continue; // reported dropped
                    };
                    let mut delta = 0.0f64;
                    for t in probes(channel) {
                        let source = channel.sample(t);
                        let mut euler = [0.0f64; 3];
                        for muscle in &muscles {
                            let curve = find(muscle.muscle).ok_or_else(|| {
                                ExportError::new(
                                    "TG-EXPORT-RECONCILE-MISSING",
                                    format!("document carries no muscle curve {:?}", muscle.muscle),
                                )
                            })?;
                            euler[muscle.axis] = sample_curve(curve, t) * muscle.limit_deg;
                        }
                        let got = euler_zxy_deg_to_quat(euler).to_vec();
                        delta = delta.max(delta_max(&source, &got, true));
                    }
                    measured.push((
                        ("joint".into(), channel.target.name.clone(), "rotation".into()),
                        delta,
                    ));
                }
                "translation" if channel.target.name == "Hips" => {
                    let mut delta = 0.0f64;
                    for t in probes(channel) {
                        let source = channel.sample(t);
                        let mut got = [0.0f64; 3];
                        for (ci, comp) in ["x", "y", "z"].iter().enumerate() {
                            let curve = find(&format!("RootT.{comp}")).ok_or_else(|| {
                                ExportError::new("TG-EXPORT-RECONCILE-MISSING", format!("document carries no RootT.{comp} curve"))
                            })?;
                            got[ci] = sample_curve(curve, t);
                        }
                        delta = delta.max(delta_max(&source, &got.to_vec(), false));
                    }
                    measured.push((("joint".into(), "Hips".into(), "translation".into()), delta));
                }
                _ => {}
            },
            TargetKind::Morph => {
                let curve = find(&format!("blendShape.{}", channel.target.name)).ok_or_else(|| {
                    ExportError::new(
                        "TG-EXPORT-RECONCILE-MISSING",
                        format!("document carries no blendShape curve for {:?}", channel.target.name),
                    )
                })?;
                let mut delta = 0.0f64;
                for t in probes(channel) {
                    delta = delta.max((channel.sample(t)[0] - sample_curve(curve, t) / 100.0).abs());
                }
                measured.push((
                    ("morph".into(), channel.target.name.clone(), channel.target.property.clone()),
                    delta,
                ));
            }
            TargetKind::Parameter | TargetKind::PartSet => {}
        }
    }
    reconcile(report, &measured)?;
    Ok(measured)
}
