//! The `torogao-motion-clip/2` validator and freeze pipeline
//! (hand-animation programme Rung H0; the format's specification
//! of record is this crate's `FORMATS.md`).
//!
//! A motion clip is a canonical JSON document: hand-authored
//! keys on integer frames, explicit Hermite tangents, pose
//! provenance, shader modules under a closed uniform contract,
//! and an append-only op log. A *working* document is fluid
//! authoring state and may carry edit-time tangent modes; a
//! *frozen* document carries a freeze block whose SHA-256
//! covers the canonical form of the document without it, and
//! may not carry anything the freeze was required to resolve
//! (DESIGN.md sections 2.3, 3.3, 3.4).
//!
//! A document may also carry the optional `segments`
//! annotation (FORMATS.md amendment, 2026-12-07): authored
//! segment spans with a free-form description each, tiling
//! the clip range exactly. The annotation is non-semantic —
//! no validation outcome, report field, or evaluation input
//! is derived from it — but it is not exempt from the census:
//! when present it is validated (tiling exact, descriptions
//! bounded) before the freeze check, and the freeze hash
//! covers it like every other field, so an annotated frozen
//! clip's identity includes its descriptions.
//!
//! Checks run in specification order and stop at the first
//! failure, so the reported error is deterministic. Nothing is
//! repaired, dropped, or clamped here — invalid input is a
//! typed [`ClipError`], per the loud-error law.
//!
//! Rung H6 (2026-11-29): shader sources are additionally
//! parsed and validated by Naga in the validation path, and
//! a frozen document whose clip carries shaders records each
//! module's SPIR-V hash in its freeze block (`shader_spirv`),
//! compiled by the pinned Naga SPIR-V writer.
//!
//! Wiring (2026-12-01): validation consumes the `exposure`
//! section through [`crate::motion_clip_exposure`] — the
//! census runs inside `validate_document`, after the shader
//! modules and before the op log (the seat the lumen
//! sibling's validator gives it), so a malformed section
//! refuses here and at the freeze with its own
//! `TG-CLIP-EXPOSURE-*` code, and the report carries the
//! track and cell counts.
//!
//! Wiring (2026-12-07): validation also consumes the
//! optional `surface` residual layer through
//! [`crate::motion_clip_surface`] — the census runs inside
//! `validate_document` after the event lane and before the
//! op log, so a malformed layer refuses here and at the
//! freeze with its own `TG-CLIP-SURFACE-*` code, and the
//! report carries the point and residual counts.

use std::fmt;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::jsonfmt::to_d_json;
use crate::limits::{
    CLIP_CHANNELS_MAX, CLIP_KEYS_PER_CHANNEL_MAX, CLIP_NAME_BYTES_MAX, CLIP_OP_LOG_MAX,
    CLIP_SEGMENT_DESC_BYTES_MAX, CLIP_SEGMENTS_MAX, CLIP_SHADER_MODULES_MAX,
    CLIP_SHADER_SOURCE_BYTES_MAX, CLIP_UNIFORMS_PER_MODULE_MAX, INPUT_BYTES_MAX,
};

/// The format stamp. This constant is the one match site for
/// the token; every comparison goes through it.
pub const MOTION_CLIP_FORMAT: &str = "torogao-motion-clip/2";

/// The closed list of shader stage hooks (DESIGN.md section
/// 7.2), in the renderer's composition order.
pub const SHADER_HOOKS: [&str; 3] = ["skinning_assist", "morph_assist", "post_skin_displacement"];

/// The key types: the craft vocabulary, stored as data
/// (DESIGN.md section 2.1).
pub const KEY_TYPES: [&str; 4] = ["keyframe", "breakdown", "moving_hold", "extreme"];

/// Tangent modes a document may name. Automatic modes are
/// edit-time only (DESIGN.md section 3.3): a working document
/// may carry them, a frozen one may not.
pub const TANGENT_MODES: [&str; 6] = [
    "explicit",
    "free",
    "aligned",
    "vector",
    "auto",
    "auto_clamped",
];

/// A typed refusal from the motion-clip validator: a stable
/// `TG-CLIP-` code plus a human message, the shape this crate's
/// surfaces report. The code is carried as data, not a static
/// literal, so a refusal raised by another of the crate's
/// surfaces (the exposure census, wired in 2026-12-01) keeps
/// its own code exactly when it is reported through here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipError {
    code: String,
    message: String,
}

impl ClipError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> ClipError {
        ClipError {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `TG-CLIP-FLOAT-FRAME`).
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ClipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ClipError {}

/// The result type every motion-clip operation returns.
pub type ClipResult<T> = Result<T, ClipError>;

/// What a successful validation established about the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipReport {
    /// The clip's name.
    pub name: String,
    /// The target rig identity (lowercase hex SHA-256).
    pub rig: String,
    /// Frame-rate numerator.
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// First frame of the clip range.
    pub range_start: i64,
    /// Last frame of the clip range.
    pub range_end: i64,
    /// The loop range, when the clip loops.
    pub loop_range: Option<(i64, i64)>,
    /// Channel count.
    pub channels: usize,
    /// Total key count across channels.
    pub keys: usize,
    /// Exposure track count (0 when the document carries no
    /// exposure section).
    pub exposure_tracks: usize,
    /// Total exposure cell count across tracks.
    pub exposure_cells: usize,
    /// Event count on the event lane (0 when the document
    /// carries no `events` section; lane B5, adopted 2026-12-07).
    pub events: usize,
    /// Surface point count (0 when the document carries no
    /// `surface` section).
    pub surface_points: usize,
    /// Total surface residual vectors across the layer's
    /// frames (0 when the document carries no `surface`
    /// section).
    pub surface_residuals: usize,
    /// Shader module names, in document order.
    pub shader_modules: Vec<String>,
    /// The freeze hash, when the document is frozen.
    pub freeze_sha256: Option<String>,
}

/// The canonical byte form of a motion-clip document: the
/// estate canonical JSON writer over the document with its
/// freeze block removed. The freeze hash covers exactly these
/// bytes.
pub fn canonical_bytes(doc: &Value) -> String {
    let mut stripped = doc.clone();
    if let Some(object) = stripped.as_object_mut() {
        object.remove("freeze");
    }
    to_d_json(&stripped)
}

/// The freeze hash of a document: lowercase hex SHA-256 of its
/// canonical bytes.
pub fn freeze_hash(doc: &Value) -> String {
    let digest = Sha256::digest(canonical_bytes(doc).as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// Validates a motion-clip document from its bytes. A document
/// carrying a freeze block is held to the frozen rules
/// (resolution complete, hash reproduces); one without is held
/// to the working rules.
pub fn validate_clip(bytes: &[u8]) -> ClipResult<ClipReport> {
    if bytes.len() > INPUT_BYTES_MAX {
        return Err(ClipError::new(
            "TG-CLIP-TOO-LARGE",
            format!(
                "document is {} bytes, over the {INPUT_BYTES_MAX} byte limit",
                bytes.len()
            ),
        ));
    }
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        ClipError::new("TG-CLIP-NOT-JSON", format!("document is not JSON: {error}"))
    })?;
    validate_document(&doc)
}

/// Validates an already-parsed document (see [`validate_clip`]).
pub fn validate_document(doc: &Value) -> ClipResult<ClipReport> {
    let root = doc.as_object().ok_or_else(|| {
        ClipError::new("TG-CLIP-NOT-OBJECT", "the document root is not an object")
    })?;
    let frozen = root.contains_key("freeze");

    // The format stamp: the one match site.
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == MOTION_CLIP_FORMAT => {}
        Some(token) => {
            return Err(ClipError::new(
                "TG-CLIP-FORMAT",
                format!("format stamp is {token:?}, not {MOTION_CLIP_FORMAT:?}"),
            ));
        }
        None => {
            return Err(ClipError::new(
                "TG-CLIP-FORMAT",
                "the format field is missing or not a string",
            ));
        }
    }

    let name = required_string(root, "name", CLIP_NAME_BYTES_MAX)?;
    let rig = required_string(root, "rig", 64)?;
    if !is_lower_hex(&rig, 64) {
        return Err(ClipError::new(
            "TG-CLIP-RIG-IDENTITY",
            "rig is not a 64-digit lowercase hex SHA-256 of the hierarchy definition",
        ));
    }

    let rate = required_object(root, "rate")?;
    let rate_num = required_positive_u64(rate, "num", "rate")?;
    let rate_den = required_positive_u64(rate, "den", "rate")?;

    let range = required_object(root, "range")?;
    let range_start = required_frame(range, "start", "range")?;
    let range_end = required_frame(range, "end", "range")?;
    if range_start < 0 || range_end < range_start {
        return Err(ClipError::new(
            "TG-CLIP-RANGE",
            format!("range {range_start}..={range_end} is empty or negative"),
        ));
    }

    let loop_range = match root.get("loop") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let object = value.as_object().ok_or_else(|| {
                ClipError::new("TG-CLIP-WRONG-TYPE", "loop is not an object or null")
            })?;
            let start = required_frame(object, "start", "loop")?;
            let end = required_frame(object, "end", "loop")?;
            if start < range_start || end > range_end || start >= end {
                return Err(ClipError::new(
                    "TG-CLIP-LOOP-RANGE",
                    format!(
                        "loop {start}..={end} is not a non-empty sub-range of {range_start}..={range_end}"
                    ),
                ));
            }
            Some((start, end))
        }
    };

    // Channels, with the parameter names collected on the way:
    // shader modules may only read declared parameters.
    let channels = required_array(root, "channels")?;
    if channels.is_empty() {
        return Err(ClipError::new(
            "TG-CLIP-CHANNELS-EMPTY",
            "the clip carries no channels",
        ));
    }
    if channels.len() > CLIP_CHANNELS_MAX {
        return Err(ClipError::new(
            "TG-CLIP-TOO-MANY-CHANNELS",
            format!(
                "{} channels, over the {CLIP_CHANNELS_MAX} limit",
                channels.len()
            ),
        ));
    }
    let mut parameters: Vec<String> = Vec::new();
    let mut seen_targets: Vec<(String, String, String)> = Vec::new();
    let mut total_keys = 0usize;
    for (index, channel) in channels.iter().enumerate() {
        total_keys += validate_channel(
            channel,
            index,
            range_start,
            range_end,
            frozen,
            &mut parameters,
            &mut seen_targets,
        )?;
    }

    // Shader modules.
    let mut shader_modules = Vec::new();
    if let Some(value) = root.get("shaders") {
        let modules = value
            .as_array()
            .ok_or_else(|| ClipError::new("TG-CLIP-WRONG-TYPE", "shaders is not an array"))?;
        if modules.len() > CLIP_SHADER_MODULES_MAX {
            return Err(ClipError::new(
                "TG-CLIP-TOO-MANY-SHADERS",
                format!(
                    "{} shader modules, over the {CLIP_SHADER_MODULES_MAX} limit",
                    modules.len()
                ),
            ));
        }
        for (index, module) in modules.iter().enumerate() {
            let module_name = validate_shader_module(module, index, &parameters)?;
            if shader_modules.contains(&module_name) {
                return Err(ClipError::new(
                    "TG-CLIP-SHADER-NAME-DUP",
                    format!("shader module name {module_name:?} is used twice"),
                ));
            }
            shader_modules.push(module_name);
        }
    }

    // The exposure census: every track tiles the clip range
    // exactly. This runs inside validation, so it gates the
    // freeze (freeze_document validates) as well as the
    // parse. The census is the exposure module's own; its
    // refusals carry their TG-CLIP-EXPOSURE-* codes into
    // this surface unchanged.
    let exposure = crate::motion_clip_exposure::tracks_from_document(doc, (range_start, range_end))
        .map_err(|error| ClipError::new(error.code(), error.message().to_string()))?;
    let exposure_cells: usize = exposure.iter().map(|track| track.cells.len()).sum();

    // The event lane census (lane B5, 2026-12-04; adopted 2026-12-07, T2/GAP-02):
    // an optional `events` section of timed named events,
    // gated here after the exposure census and before the
    // op log, exactly as the exposure section is gated. A
    // document without the section validates exactly as
    // before. Its refusals carry their TG-CLIP-EVENT-* codes
    // into this surface unchanged.
    let events = crate::motion_clip_events::events_from_document(doc, (range_start, range_end))
        .map_err(|error| ClipError::new(error.code(), error.message().to_string()))?;

    // The surface residual layer census (wired 2026-12-07):
    // an optional `surface` section of per-frame residual
    // vectors over a chain of named surface points, gated
    // here after the event lane and before the op log,
    // exactly as the exposure and event sections are gated.
    // A document without the section validates exactly as
    // before. Its refusals carry their TG-CLIP-SURFACE-*
    // codes into this surface unchanged. The census needs
    // the clip's rotation joints: a surface point's segment
    // is oriented by a joint the clip itself drives.
    let rotation_joints: Vec<String> = seen_targets
        .iter()
        .filter(|(kind, _, property)| kind.as_str() == "joint" && property.as_str() == "rotation")
        .map(|(_, name, _)| name.clone())
        .collect();
    let surface = crate::motion_clip_surface::surface_from_document(
        doc,
        (range_start, range_end),
        &rotation_joints,
    )
    .map_err(|error| ClipError::new(error.code(), error.message().to_string()))?;
    let surface_points = surface.as_ref().map_or(0, |layer| layer.points.len());
    let surface_residuals = surface.as_ref().map_or(0, |layer| {
        layer.frames.iter().map(|frame| frame.residuals.len()).sum()
    });

    // Op log: append-only provenance, sequence from zero.
    let op_log = required_array(root, "op_log")?;
    if op_log.is_empty() {
        return Err(ClipError::new(
            "TG-CLIP-OPLOG-EMPTY",
            "the op log is empty; a clip carries its authoring provenance",
        ));
    }
    if op_log.len() > CLIP_OP_LOG_MAX {
        return Err(ClipError::new(
            "TG-CLIP-OPLOG-TOO-LONG",
            format!(
                "{} op log entries, over the {CLIP_OP_LOG_MAX} limit",
                op_log.len()
            ),
        ));
    }
    for (index, entry) in op_log.iter().enumerate() {
        let entry = entry.as_object().ok_or_else(|| {
            ClipError::new(
                "TG-CLIP-WRONG-TYPE",
                format!("op_log[{index}] is not an object"),
            )
        })?;
        let seq = entry.get("seq").and_then(Value::as_i64);
        if seq != Some(index as i64) {
            return Err(ClipError::new(
                "TG-CLIP-OPLOG-SEQ",
                format!("op_log[{index}] has seq {seq:?}, expected {index}"),
            ));
        }
        match entry.get("actor").and_then(Value::as_str) {
            Some("human") | Some("converter") | Some("agent") => {}
            _ => {
                return Err(ClipError::new(
                    "TG-CLIP-OPLOG-ACTOR",
                    format!("op_log[{index}] actor is not human, converter, or agent"),
                ));
            }
        }
        required_string(entry, "session", CLIP_NAME_BYTES_MAX)
            .map_err(|error| prefix(error, &format!("op_log[{index}]")))?;
        required_string(entry, "op", CLIP_NAME_BYTES_MAX)
            .map_err(|error| prefix(error, &format!("op_log[{index}]")))?;
    }

    // Segment annotation census (FORMATS.md amendment,
    // 2026-12-07): the freeze is gated on it, as the lumen
    // copy's exposure census gates its freeze. The census
    // establishes only that the annotation is well-formed;
    // nothing downstream reads it.
    if let Some(segments) = root.get("segments") {
        validate_segments(segments, range_start, range_end)?;
    }

    // The freeze block: resolution first, then the hash.
    let freeze_sha256 = if frozen {
        let freeze = required_object(root, "freeze")?;
        let recorded = required_string(freeze, "sha256", 64)?;
        if !is_lower_hex(&recorded, 64) {
            return Err(ClipError::new(
                "TG-CLIP-FREEZE-FIELD",
                "freeze.sha256 is not a 64-digit lowercase hex digest",
            ));
        }
        required_string(freeze, "compiler", CLIP_NAME_BYTES_MAX)
            .map_err(|error| prefix(error, "freeze"))?;
        required_string(freeze, "band", 64).map_err(|error| prefix(error, "freeze"))?;
        let computed = freeze_hash(doc);
        if computed != recorded {
            return Err(ClipError::new(
                "TG-CLIP-FREEZE-MISMATCH",
                format!(
                    "freeze hash mismatch: recorded {recorded}, computed {computed} over the canonical form"
                ),
            ));
        }
        // Rung H6: a freeze block that carries a `shader_spirv`
        // list holds it to exact reproduction from the shader
        // sources (module names and SPIR-V hashes, in document
        // order), recomputed through Naga end to end. A missing
        // list is a legacy (pre-H6) freeze and reads as before;
        // a present one that does not reproduce refuses.
        if let Some(recorded_spirv) = freeze.get("shader_spirv") {
            let expected = shader_spirv_field(doc)?;
            if expected.as_ref() != Some(recorded_spirv) {
                return Err(ClipError::new(
                    "TG-CLIP-FREEZE-SPIRV-MISMATCH",
                    "freeze.shader_spirv does not reproduce from the shader sources",
                ));
            }
        }
        Some(recorded)
    } else {
        None
    };

    Ok(ClipReport {
        name,
        rig,
        rate_num,
        rate_den,
        range_start,
        range_end,
        loop_range,
        channels: channels.len(),
        keys: total_keys,
        exposure_tracks: exposure.len(),
        exposure_cells,
        events: events.len(),
        surface_points,
        surface_residuals,
        shader_modules,
        freeze_sha256,
    })
}

/// Freezes a working document: validates it, refuses anything
/// the freeze must resolve (edit-time tangent modes, per
/// DESIGN.md section 3.3), renormalises rotation key values to
/// unit norm (the format law ruled 2026-11-30: a frozen clip is
/// normalised by construction, so the freeze never certifies a
/// key the canonical parser refuses with
/// TG-CLIP-QUATERNION-NORM), and returns the document with its
/// freeze block inserted. The input is not mutated.
pub fn freeze_document(doc: &Value, compiler: &str, band: &str) -> ClipResult<Value> {
    let root = doc.as_object().ok_or_else(|| {
        ClipError::new("TG-CLIP-NOT-OBJECT", "the document root is not an object")
    })?;
    if root.contains_key("freeze") {
        return Err(ClipError::new(
            "TG-CLIP-ALREADY-FROZEN",
            "the document already carries a freeze block; edit a thawed copy",
        ));
    }
    // Working validation first (deterministic first error),
    // then the resolution scan the working rules tolerate.
    validate_document(doc)?;
    if let Some(channels) = root.get("channels").and_then(Value::as_array) {
        for (index, channel) in channels.iter().enumerate() {
            if let Some(keys) = channel.get("keys").and_then(Value::as_array) {
                for (key_index, key) in keys.iter().enumerate() {
                    if let Some(mode) = key.get("tangent_mode").and_then(Value::as_str) {
                        if mode != "explicit" {
                            return Err(ClipError::new(
                                "TG-CLIP-UNRESOLVED-TANGENT",
                                format!(
                                    "channel {index} key {key_index} carries edit-time tangent mode {mode:?}; the freeze resolves every mode to explicit tangents"
                                ),
                            ));
                        }
                    }
                }
            }
        }
    }
    // Freeze-time renormalisation: scale every rotation key
    // value to unit norm before the hash is taken. Tangents are
    // derivatives, not rotations, and are never scaled. When
    // the step changes any key it records itself in the op log,
    // so the frozen document carries the provenance of its own
    // normalisation.
    let mut frozen_doc = doc.clone();
    let (renormalised, worst_deviation) = renormalise_rotation_keys(&mut frozen_doc);
    if renormalised > 0 {
        append_freeze_renormalisation_op(&mut frozen_doc, compiler, renormalised, worst_deviation)?;
    }
    let hash = freeze_hash(&frozen_doc);
    let mut freeze = serde_json::json!({
        "band": band,
        "compiler": compiler,
        "sha256": hash,
    });
    // Rung H6: a clip carrying shaders freezes with each
    // module's SPIR-V hash recorded in the freeze block. The
    // field is additive — the freeze hash does not cover the
    // freeze block, and shader-less freezes are byte-identical
    // to the pre-H6 form.
    if let Some(entries) = shader_spirv_field(&frozen_doc)? {
        freeze
            .as_object_mut()
            .expect("the freeze block is an object")
            .insert("shader_spirv".to_string(), entries);
    }
    frozen_doc
        .as_object_mut()
        .expect("validated as an object")
        .insert("freeze".to_string(), freeze);
    // The frozen form must pass its own validation.
    validate_document(&frozen_doc)?;
    Ok(frozen_doc)
}

/// The deviation from unit norm beyond which the freeze
/// treats a rotation key value as unnormalised and scales it.
/// Far inside the canonical parser's 1e-3 tolerance: a key
/// within this epsilon is already unit for every consumer, and
/// a key beyond it is scaled to within float precision of 1.
const QUAT_FREEZE_NORM_EPSILON: f64 = 1e-9;

/// Scales every rotation key value in the document to unit
/// norm, in place. Returns the number of keys changed and the
/// worst deviation seen. Zero and non-finite values are left
/// alone: validation has already refused them by name.
fn renormalise_rotation_keys(doc: &mut Value) -> (usize, f64) {
    let mut changed = 0usize;
    let mut worst = 0.0f64;
    let Some(channels) = doc.get_mut("channels").and_then(Value::as_array_mut) else {
        return (changed, worst);
    };
    for channel in channels.iter_mut() {
        let is_rotation = channel
            .get("target")
            .and_then(|target| target.get("property"))
            .and_then(Value::as_str)
            == Some("rotation");
        if !is_rotation {
            continue;
        }
        let Some(keys) = channel.get_mut("keys").and_then(Value::as_array_mut) else {
            continue;
        };
        for key in keys.iter_mut() {
            let Some(value) = key.get_mut("value").and_then(Value::as_array_mut) else {
                continue;
            };
            if value.len() != 4 {
                continue;
            }
            let components: Vec<f64> = value.iter().filter_map(Value::as_f64).collect();
            if components.len() != 4 {
                continue;
            }
            let norm = components.iter().map(|c| c * c).sum::<f64>().sqrt();
            if norm == 0.0 || !norm.is_finite() {
                continue;
            }
            let deviation = (norm - 1.0).abs();
            if deviation <= QUAT_FREEZE_NORM_EPSILON {
                continue;
            }
            worst = worst.max(deviation);
            for (slot, component) in value.iter_mut().zip(components.iter()) {
                *slot = serde_json::json!(component / norm);
            }
            changed += 1;
        }
    }
    (changed, worst)
}

/// Appends the freeze renormalisation's op-log entry: the
/// freeze is a compiler act, and the frozen document names
/// what it did to the authored keys.
fn append_freeze_renormalisation_op(
    doc: &mut Value,
    compiler: &str,
    renormalised: usize,
    worst_deviation: f64,
) -> ClipResult<()> {
    let op_log = doc
        .get_mut("op_log")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| ClipError::new("TG-CLIP-WRONG-TYPE", "op_log is not an array"))?;
    let seq = op_log.len() as i64;
    op_log.push(serde_json::json!({
        "actor": "agent",
        "op": format!(
            "freeze renormalised {renormalised} rotation keys to unit norm \
             (worst dev {worst_deviation:.6})"
        ),
        "seq": seq,
        "session": compiler,
    }));
    Ok(())
}

/// The segment-annotation census (FORMATS.md amendment,
/// 2026-12-07). The annotation is optional; when present it
/// must be a non-empty array of `{start, end, desc}` entries
/// whose spans tile the clip range exactly — first span opens
/// at the range start, each span opens where the previous
/// closed, the last closes at the range end, and no span is
/// empty or inverted (a one-frame range carries exactly one
/// span, itself one frame wide in the degenerate sense:
/// `start == end == range start`). A float frame refuses
/// with the format's own `TG-CLIP-FLOAT-FRAME`, as everywhere.
/// Descriptions are strings of at most
/// [`CLIP_SEGMENT_DESC_BYTES_MAX`] bytes. The census derives
/// nothing: no report field, key, or evaluation input ever
/// reads the annotation.
fn validate_segments(segments: &Value, range_start: i64, range_end: i64) -> ClipResult<()> {
    let entries = segments
        .as_array()
        .ok_or_else(|| ClipError::new("TG-CLIP-WRONG-TYPE", "segments is not an array"))?;
    if entries.is_empty() {
        return Err(ClipError::new(
            "TG-CLIP-SEGMENTS-EMPTY",
            "the segments annotation is empty; omit the field instead",
        ));
    }
    if entries.len() > CLIP_SEGMENTS_MAX {
        return Err(ClipError::new(
            "TG-CLIP-TOO-MANY-SEGMENTS",
            format!(
                "{} segment annotations, over the {CLIP_SEGMENTS_MAX} limit",
                entries.len()
            ),
        ));
    }
    let degenerate = range_start == range_end;
    let mut expected_start = range_start;
    for (index, entry) in entries.iter().enumerate() {
        let context = format!("segments[{index}]");
        let entry = entry.as_object().ok_or_else(|| {
            ClipError::new("TG-CLIP-WRONG-TYPE", format!("{context} is not an object"))
        })?;
        let start = required_frame(entry, "start", &context)?;
        let end = required_frame(entry, "end", &context)?;
        if start != expected_start {
            let shape = if start > expected_start {
                format!("a gap: {expected_start}..{start} is covered by no segment")
            } else {
                format!("an overlap: the previous segment already covers frame {start}")
            };
            return Err(ClipError::new(
                "TG-CLIP-SEGMENT-TILING",
                format!("{context} opens at {start}, expected {expected_start}: {shape}"),
            ));
        }
        if end < start || (end == start && !(degenerate && entries.len() == 1)) {
            return Err(ClipError::new(
                "TG-CLIP-SEGMENT-TILING",
                format!("{context} span {start}..={end} is empty or inverted"),
            ));
        }
        if degenerate && entries.len() == 1 && end != range_end {
            return Err(ClipError::new(
                "TG-CLIP-SEGMENT-TILING",
                format!(
                    "{context} span {start}..={end} does not close on the one-frame range {range_start}..={range_end}"
                ),
            ));
        }
        match entry.get("desc") {
            Some(Value::String(text)) if text.len() <= CLIP_SEGMENT_DESC_BYTES_MAX => {}
            Some(Value::String(text)) => {
                return Err(ClipError::new(
                    "TG-CLIP-SEGMENT-DESC",
                    format!(
                        "{context} desc is {} bytes, over the {CLIP_SEGMENT_DESC_BYTES_MAX} limit",
                        text.len()
                    ),
                ));
            }
            Some(_) => {
                return Err(ClipError::new(
                    "TG-CLIP-SEGMENT-DESC",
                    format!("{context} desc is not a string"),
                ));
            }
            None => {
                return Err(ClipError::new(
                    "TG-CLIP-SEGMENT-DESC",
                    format!("{context} carries no desc"),
                ));
            }
        }
        expected_start = end;
    }
    if expected_start != range_end {
        return Err(ClipError::new(
            "TG-CLIP-SEGMENT-TILING",
            format!(
                "the segments end at {expected_start}, leaving the range end {range_end} uncovered"
            ),
        ));
    }
    Ok(())
}

fn prefix(error: ClipError, context: &str) -> ClipError {
    ClipError::new(error.code, format!("{context}: {}", error.message))
}

fn is_lower_hex(text: &str, digits: usize) -> bool {
    text.len() == digits
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn required_object<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
) -> ClipResult<&'a serde_json::Map<String, Value>> {
    match parent.get(field) {
        Some(Value::Object(object)) => Ok(object),
        Some(_) => Err(ClipError::new(
            "TG-CLIP-WRONG-TYPE",
            format!("{field} is not an object"),
        )),
        None => Err(ClipError::new(
            "TG-CLIP-MISSING-FIELD",
            format!("required field {field} is missing"),
        )),
    }
}

fn required_array<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
) -> ClipResult<&'a Vec<Value>> {
    match parent.get(field) {
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(ClipError::new(
            "TG-CLIP-WRONG-TYPE",
            format!("{field} is not an array"),
        )),
        None => Err(ClipError::new(
            "TG-CLIP-MISSING-FIELD",
            format!("required field {field} is missing"),
        )),
    }
}

fn required_string(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    max_bytes: usize,
) -> ClipResult<String> {
    match parent.get(field) {
        Some(Value::String(text)) => {
            if text.is_empty() {
                Err(ClipError::new(
                    "TG-CLIP-MISSING-FIELD",
                    format!("{field} is empty"),
                ))
            } else if text.len() > max_bytes {
                Err(ClipError::new(
                    "TG-CLIP-FIELD-TOO-LONG",
                    format!(
                        "{field} is {} bytes, over the {max_bytes} limit",
                        text.len()
                    ),
                ))
            } else {
                Ok(text.clone())
            }
        }
        Some(_) => Err(ClipError::new(
            "TG-CLIP-WRONG-TYPE",
            format!("{field} is not a string"),
        )),
        None => Err(ClipError::new(
            "TG-CLIP-MISSING-FIELD",
            format!("required field {field} is missing"),
        )),
    }
}

fn required_positive_u64(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
) -> ClipResult<u64> {
    match parent.get(field) {
        Some(value) => match value.as_u64() {
            Some(number) if number > 0 => Ok(number),
            _ => Err(ClipError::new(
                "TG-CLIP-RATE",
                format!("{context}.{field} is not a positive integer"),
            )),
        },
        None => Err(ClipError::new(
            "TG-CLIP-MISSING-FIELD",
            format!("required field {context}.{field} is missing"),
        )),
    }
}

/// Reads an integer frame. A float frame — even an integral
/// one — is the typed refusal the format exists to make
/// (DESIGN.md section 2.2: time is integer frames).
fn required_frame(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
) -> ClipResult<i64> {
    match parent.get(field) {
        Some(value) => {
            if let Some(frame) = value.as_i64() {
                Ok(frame)
            } else if let Some(frame) = value.as_u64() {
                i64::try_from(frame).map_err(|_| {
                    ClipError::new(
                        "TG-CLIP-FRAME-OUT-OF-RANGE",
                        format!("{context}.{field} exceeds the integer frame range"),
                    )
                })
            } else if value.is_f64() {
                Err(ClipError::new(
                    "TG-CLIP-FLOAT-FRAME",
                    format!("{context}.{field} is a float; frames are integers"),
                ))
            } else {
                Err(ClipError::new(
                    "TG-CLIP-WRONG-TYPE",
                    format!("{context}.{field} is not an integer frame"),
                ))
            }
        }
        None => Err(ClipError::new(
            "TG-CLIP-MISSING-FIELD",
            format!("required field {context}.{field} is missing"),
        )),
    }
}

/// The shape a value (or tangent) must have for a property:
/// its component count, or 0 for a scalar.
fn value_components(property: &str) -> usize {
    match property {
        "translation" | "scale" => 3,
        "rotation" => 4,
        _ => 0,
    }
}

/// Checks one key value against its property's shape:
/// finite components, and a rotation value is never the
/// zero quaternion (evaluation normalises values; zero has
/// no normal).
fn validate_value(value: &Value, property: &str, context: &str) -> ClipResult<()> {
    validate_components(value, property, context, true)
}

/// Checks one tangent against its property's shape: finite
/// components of the value's shape — and nothing more. A
/// tangent is a derivative with respect to frames, never
/// normalised, so a zero tangent is a meaningful zero
/// derivative: the evaluator reads a missing tangent as
/// zeros. The zero-quaternion refusal therefore does not
/// apply here (amendment of record: FORMATS.md,
/// torogao-motion-clip/2, "zero rotation tangents").
fn validate_tangent(value: &Value, property: &str, context: &str) -> ClipResult<()> {
    validate_components(value, property, context, false)
}

/// The shared shape check behind `validate_value` and
/// `validate_tangent`; `zero_refuses` carries the one
/// semantic difference between a value and its derivative.
fn validate_components(
    value: &Value,
    property: &str,
    context: &str,
    zero_refuses: bool,
) -> ClipResult<()> {
    let components = value_components(property);
    if components == 0 {
        return match value.as_f64() {
            Some(number) if number.is_finite() => Ok(()),
            Some(_) => Err(ClipError::new(
                "TG-CLIP-NONFINITE",
                format!("{context} is not finite"),
            )),
            None => Err(ClipError::new(
                "TG-CLIP-VALUE-SHAPE",
                format!("{context} is not a scalar number"),
            )),
        };
    }
    let items = value.as_array().ok_or_else(|| {
        ClipError::new(
            "TG-CLIP-VALUE-SHAPE",
            format!("{context} is not an array of {components} numbers"),
        )
    })?;
    if items.len() != components {
        return Err(ClipError::new(
            "TG-CLIP-VALUE-SHAPE",
            format!(
                "{context} has {} components, expected {components}",
                items.len()
            ),
        ));
    }
    let mut norm_sq = 0.0f64;
    for item in items {
        match item.as_f64() {
            Some(number) if number.is_finite() => norm_sq += number * number,
            Some(_) => {
                return Err(ClipError::new(
                    "TG-CLIP-NONFINITE",
                    format!("{context} carries a non-finite component"),
                ));
            }
            None => {
                return Err(ClipError::new(
                    "TG-CLIP-VALUE-SHAPE",
                    format!("{context} carries a non-number component"),
                ));
            }
        }
    }
    if zero_refuses && property == "rotation" && norm_sq == 0.0 {
        return Err(ClipError::new(
            "TG-CLIP-ZERO-QUATERNION",
            format!("{context} is the zero quaternion"),
        ));
    }
    Ok(())
}

/// Checks one part-set key value (Decision 23, rule V3):
/// the active set's NAME as a string — non-empty, at most
/// 128 bytes (the format's standing name bound, the same
/// bound the clip's own `name` field carries). A numeric,
/// boolean, array, object, or null value refuses: a part
/// set is addressed by name, never by position.
fn validate_part_set_value(value: &Value, context: &str) -> ClipResult<()> {
    match value.as_str() {
        Some("") => Err(ClipError::new(
            "TG-CLIP-VALUE-SHAPE",
            format!("{context} carries an empty set name"),
        )),
        Some(name) if name.len() > CLIP_NAME_BYTES_MAX => Err(ClipError::new(
            "TG-CLIP-FIELD-TOO-LONG",
            format!(
                "{context} set name is {} bytes, over the {CLIP_NAME_BYTES_MAX}-byte bound",
                name.len()
            ),
        )),
        Some(_) => Ok(()),
        None => Err(ClipError::new(
            "TG-CLIP-VALUE-SHAPE",
            format!("{context} is not a set name string"),
        )),
    }
}

fn validate_channel(
    channel: &Value,
    index: usize,
    range_start: i64,
    range_end: i64,
    frozen: bool,
    parameters: &mut Vec<String>,
    seen_targets: &mut Vec<(String, String, String)>,
) -> ClipResult<usize> {
    let context = format!("channel {index}");
    let channel = channel.as_object().ok_or_else(|| {
        ClipError::new("TG-CLIP-WRONG-TYPE", format!("{context} is not an object"))
    })?;
    let target = required_object(channel, "target").map_err(|error| prefix(error, &context))?;
    let kind = required_string(target, "kind", 16).map_err(|error| prefix(error, &context))?;
    let target_name = required_string(target, "name", CLIP_NAME_BYTES_MAX)
        .map_err(|error| prefix(error, &context))?;
    let property =
        required_string(target, "property", 16).map_err(|error| prefix(error, &context))?;
    let property_ok = match kind.as_str() {
        "joint" => matches!(property.as_str(), "translation" | "rotation" | "scale"),
        "morph" => property == "weight",
        "parameter" => property == "value",
        "part_set" => property == "set",
        _ => {
            return Err(ClipError::new(
                "TG-CLIP-TARGET",
                format!(
                    "{context} target kind {kind:?} is not joint, morph, parameter, or part_set"
                ),
            ));
        }
    };
    if !property_ok {
        return Err(ClipError::new(
            "TG-CLIP-TARGET",
            format!("{context} property {property:?} does not belong to kind {kind:?}"),
        ));
    }
    let identity = (kind.clone(), target_name.clone(), property.clone());
    if seen_targets.contains(&identity) {
        return Err(ClipError::new(
            "TG-CLIP-DUP-CHANNEL",
            format!("{context} duplicates the channel for {kind} {target_name} {property}"),
        ));
    }
    seen_targets.push(identity);
    if kind == "parameter" {
        parameters.push(target_name.clone());
    }

    let keys = required_array(channel, "keys").map_err(|error| prefix(error, &context))?;
    if keys.is_empty() {
        return Err(ClipError::new(
            "TG-CLIP-KEYS-EMPTY",
            format!("{context} carries no keys"),
        ));
    }
    if keys.len() > CLIP_KEYS_PER_CHANNEL_MAX {
        return Err(ClipError::new(
            "TG-CLIP-TOO-MANY-KEYS",
            format!(
                "{context} carries {} keys, over the {CLIP_KEYS_PER_CHANNEL_MAX} limit",
                keys.len()
            ),
        ));
    }

    // Segment modes first: tangent obligations are defined by
    // the mode of the segment a key opens.
    let mut interps: Vec<&str> = Vec::with_capacity(keys.len());
    for (key_index, key) in keys.iter().enumerate() {
        let key = key.as_object().ok_or_else(|| {
            ClipError::new(
                "TG-CLIP-WRONG-TYPE",
                format!("{context} key {key_index} is not an object"),
            )
        })?;
        match key.get("interp").and_then(Value::as_str) {
            Some(mode @ ("step" | "linear" | "cubic")) => {
                if kind == "part_set" && mode != "step" {
                    return Err(ClipError::new(
                        "TG-CLIP-INTERP",
                        format!(
                            "{context} key {key_index} interp {mode:?} blends; part-set keys step only"
                        ),
                    ));
                }
                interps.push(mode);
            }
            Some(other) => {
                return Err(ClipError::new(
                    "TG-CLIP-INTERP",
                    format!(
                        "{context} key {key_index} interp {other:?} is not step, linear, or cubic"
                    ),
                ));
            }
            None => {
                return Err(ClipError::new(
                    "TG-CLIP-INTERP",
                    format!("{context} key {key_index} carries no interp mode"),
                ));
            }
        }
    }
    if interps[keys.len() - 1] != "step" {
        return Err(ClipError::new(
            "TG-CLIP-INTERP",
            format!(
                "{context} final key opens no segment; its interp must be step, not {:?}",
                interps[keys.len() - 1]
            ),
        ));
    }

    let mut previous_frame: Option<i64> = None;
    for (key_index, key) in keys.iter().enumerate() {
        let key_context = format!("{context} key {key_index}");
        let key = key.as_object().expect("keys were checked as objects above");
        let frame = required_frame(key, "frame", &key_context)?;
        if frame < range_start || frame > range_end {
            return Err(ClipError::new(
                "TG-CLIP-FRAME-OUT-OF-RANGE",
                format!("{key_context} frame {frame} is outside {range_start}..={range_end}"),
            ));
        }
        if let Some(previous) = previous_frame {
            if frame <= previous {
                return Err(ClipError::new(
                    "TG-CLIP-FRAME-ORDER",
                    format!("{key_context} frame {frame} does not strictly follow {previous}"),
                ));
            }
        }
        previous_frame = Some(frame);

        let value = key.get("value").ok_or_else(|| {
            ClipError::new(
                "TG-CLIP-MISSING-FIELD",
                format!("{key_context} carries no value"),
            )
        })?;
        if kind == "part_set" {
            validate_part_set_value(value, &key_context)?;
        } else {
            validate_value(value, &property, &key_context)?;
        }

        // Tangent obligations: a key's out-tangent belongs to
        // the segment it opens; its in-tangent to the segment
        // the previous key opened. Presence anywhere else is
        // stray data in a canonical document.
        let needs_out = interps[key_index] == "cubic";
        let needs_in = key_index > 0 && interps[key_index - 1] == "cubic";
        for (field, needed) in [("in_tangent", needs_in), ("out_tangent", needs_out)] {
            match (key.get(field), needed) {
                (Some(tangent), true) => {
                    validate_tangent(tangent, &property, &format!("{key_context} {field}"))?;
                }
                (Some(_), false) => {
                    return Err(ClipError::new(
                        "TG-CLIP-TANGENT-STRAY",
                        format!("{key_context} carries a {field} no cubic segment uses"),
                    ));
                }
                (None, true) => {
                    return Err(ClipError::new(
                        "TG-CLIP-TANGENT-MISSING",
                        format!("{key_context} is missing its {field} for a cubic segment"),
                    ));
                }
                (None, false) => {}
            }
        }

        if let Some(mode) = key.get("tangent_mode") {
            let mode = mode.as_str().ok_or_else(|| {
                ClipError::new(
                    "TG-CLIP-WRONG-TYPE",
                    format!("{key_context} tangent_mode is not a string"),
                )
            })?;
            if !TANGENT_MODES.contains(&mode) {
                return Err(ClipError::new(
                    "TG-CLIP-TANGENT-MODE",
                    format!("{key_context} tangent_mode {mode:?} is not a known mode"),
                ));
            }
            if frozen && mode != "explicit" {
                return Err(ClipError::new(
                    "TG-CLIP-UNRESOLVED-TANGENT",
                    format!(
                        "{key_context} carries edit-time tangent mode {mode:?} in a frozen document; the freeze resolves every mode to explicit tangents"
                    ),
                ));
            }
        }
        if let Some(key_type) = key.get("key_type") {
            match key_type.as_str() {
                Some(kind) if KEY_TYPES.contains(&kind) => {}
                _ => {
                    return Err(ClipError::new(
                        "TG-CLIP-KEY-TYPE",
                        format!(
                            "{key_context} key_type is not keyframe, breakdown, moving_hold, or extreme"
                        ),
                    ));
                }
            }
        }
        if let Some(easing) = key.get("easing") {
            // An easing preset survives only as provenance
            // (DESIGN.md section 3.4): a tag, never a behaviour.
            if easing.as_str().is_none() {
                return Err(ClipError::new(
                    "TG-CLIP-WRONG-TYPE",
                    format!("{key_context} easing provenance is not a string"),
                ));
            }
        }
        if let Some(pose_ref) = key.get("pose_ref") {
            let pose_ref = pose_ref.as_object().ok_or_else(|| {
                ClipError::new(
                    "TG-CLIP-WRONG-TYPE",
                    format!("{key_context} pose_ref is not an object"),
                )
            })?;
            required_string(pose_ref, "pose", CLIP_NAME_BYTES_MAX)
                .map_err(|error| prefix(error, &key_context))?;
            match pose_ref.get("blend").and_then(Value::as_f64) {
                Some(blend) if blend.is_finite() && (0.0..=1.0).contains(&blend) => {}
                _ => {
                    return Err(ClipError::new(
                        "TG-CLIP-POSE-REF",
                        format!("{key_context} pose_ref.blend is not a number in 0..=1"),
                    ));
                }
            }
        }
    }
    Ok(keys.len())
}

/// The WGSL identifier a contract name is declared under:
/// `param:Desire` is written `param_Desire`; every other
/// contract name is already an identifier.
fn wgsl_identifier(contract_name: &str) -> String {
    contract_name.replace(':', "_")
}

/// Scans WGSL source for `var<uniform>` declarations and
/// returns the declared identifiers, in source order.
fn wgsl_uniform_identifiers(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = source;
    while let Some(position) = rest.find("var<uniform>") {
        let after = &rest[position + "var<uniform>".len()..];
        let name: String = after
            .trim_start()
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        if !name.is_empty() {
            found.push(name);
        }
        rest = after;
    }
    found
}

/// Parses WGSL source with Naga and validates the module
/// (Rung H6). The pre-H6 validator read shader source only
/// through the `var<uniform>` substring scan, so WGSL that
/// declared the right uniforms but did not parse — or did
/// not type-check — passed. A Naga refusal is the typed
/// refusal `TG-CLIP-SHADER-NAGA`, carrying Naga's diagnostic.
fn naga_validate(source: &str) -> ClipResult<(naga::Module, naga::valid::ModuleInfo)> {
    let module = naga::front::wgsl::parse_str(source).map_err(|error| {
        ClipError::new(
            "TG-CLIP-SHADER-NAGA",
            format!("shader source does not parse as WGSL: {error}"),
        )
    })?;
    // The validator runs with every flag except BINDINGS and
    // STRUCT_LAYOUTS. Those two measure deployment properties
    // this format deliberately does not carry in source: a
    // module's uniforms are bound by name under the closed
    // contract (the renderer assigns groups and bindings at
    // composition), and host-shareable buffer layout is a
    // property of the composed pipeline, not of a source
    // fragment. Measured on the golden module (2026-11-29):
    // under all() the golden itself refuses — `tick` has no
    // binding (BINDINGS) and `array<f32, 32>` is not a
    // host-shareable uniform stride (STRUCT_LAYOUTS) — while
    // the semantic flags (expressions, blocks, control-flow
    // uniformity, constants) accept it and the SPIR-V writer
    // emits deterministically. Deviation from the H6 design
    // note, which named all(): recorded in FORMATS.md.
    let flags = naga::valid::ValidationFlags::all()
        - naga::valid::ValidationFlags::BINDINGS
        - naga::valid::ValidationFlags::STRUCT_LAYOUTS;
    let info = naga::valid::Validator::new(flags, naga::valid::Capabilities::all())
        .validate(&module)
        .map_err(|error| {
            ClipError::new(
                "TG-CLIP-SHADER-NAGA",
                format!("shader source fails Naga validation: {error}"),
            )
        })?;
    Ok((module, info))
}

/// The SPIR-V writer options for the freeze hash: the
/// writer's defaults with `WriterFlags::DEBUG` removed in
/// every build profile. Naga 30.0.2's `Options::default()`
/// adds `DEBUG` only under `cfg!(debug_assertions)`, so an
/// unpinned emission is profile-dependent — a debug build
/// emits the `OpName`-carrying stream and a release build
/// the plain stream, and the freeze hash differs between
/// them. The golden of record (FORMATS.md) is the plain
/// stream, so the pin removes the flag unconditionally:
/// the emitted stream, and therefore the hash, is a
/// cross-profile contract again.
fn spirv_options() -> naga::back::spv::Options<'static> {
    let mut options = naga::back::spv::Options::default();
    options.flags.remove(naga::back::spv::WriterFlags::DEBUG);
    options
}

/// The SPIR-V hash of one shader module's source: Naga parse
/// and validation, SPIR-V emission by the pinned writer
/// (naga 30.0.2, options pinned by `spirv_options`), and the
/// SHA-256 of the emitted words as a little-endian u32 byte
/// stream. The hash is defined only across that pinned
/// writer version; a Naga upgrade is a format event
/// (FORMATS.md, torogao-motion-clip/2).
pub fn shader_spirv_sha256(source: &str) -> ClipResult<String> {
    let (module, info) = naga_validate(source)?;
    let words =
        naga::back::spv::write_vec(&module, &info, &spirv_options(), None).map_err(|error| {
            ClipError::new(
                "TG-CLIP-SHADER-NAGA",
                format!("SPIR-V emission failed: {error}"),
            )
        })?;
    let mut bytes = Vec::with_capacity(words.len() * 4);
    for word in words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    let digest = Sha256::digest(&bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    Ok(hex)
}

/// The `shader_spirv` freeze field for a document: one
/// `{module, sha256}` record per shader module, in document
/// order, or `None` when the clip carries no shader modules.
fn shader_spirv_field(doc: &Value) -> ClipResult<Option<Value>> {
    let Some(modules) = doc.get("shaders").and_then(Value::as_array) else {
        return Ok(None);
    };
    if modules.is_empty() {
        return Ok(None);
    }
    let mut entries = Vec::with_capacity(modules.len());
    for (index, module) in modules.iter().enumerate() {
        let context = format!("shader module {index}");
        let module = module.as_object().ok_or_else(|| {
            ClipError::new("TG-CLIP-WRONG-TYPE", format!("{context} is not an object"))
        })?;
        let name = required_string(module, "name", CLIP_NAME_BYTES_MAX)
            .map_err(|error| prefix(error, &context))?;
        let source = required_string(module, "source", CLIP_SHADER_SOURCE_BYTES_MAX)
            .map_err(|error| prefix(error, &context))?;
        entries.push(serde_json::json!({
            "module": name,
            "sha256": shader_spirv_sha256(&source)?,
        }));
    }
    Ok(Some(Value::Array(entries)))
}

fn validate_shader_module(
    module: &Value,
    index: usize,
    parameters: &[String],
) -> ClipResult<String> {
    let context = format!("shader module {index}");
    let module = module.as_object().ok_or_else(|| {
        ClipError::new("TG-CLIP-WRONG-TYPE", format!("{context} is not an object"))
    })?;
    let name = required_string(module, "name", CLIP_NAME_BYTES_MAX)
        .map_err(|error| prefix(error, &context))?;
    let hook = required_string(module, "hook", 32).map_err(|error| prefix(error, &context))?;
    if !SHADER_HOOKS.contains(&hook.as_str()) {
        return Err(ClipError::new(
            "TG-CLIP-HOOK",
            format!("{context} hook {hook:?} is not one of the closed stage hooks"),
        ));
    }
    let source = required_string(module, "source", CLIP_SHADER_SOURCE_BYTES_MAX)
        .map_err(|error| prefix(error, &context))?;

    let uniforms = required_array(module, "uniforms").map_err(|error| prefix(error, &context))?;
    if uniforms.len() > CLIP_UNIFORMS_PER_MODULE_MAX {
        return Err(ClipError::new(
            "TG-CLIP-TOO-MANY-UNIFORMS",
            format!(
                "{context} declares {} uniforms, over the {CLIP_UNIFORMS_PER_MODULE_MAX} limit",
                uniforms.len()
            ),
        ));
    }
    let mut declared: Vec<String> = Vec::new();
    for (uniform_index, uniform) in uniforms.iter().enumerate() {
        let uniform_context = format!("{context} uniform {uniform_index}");
        let uniform = uniform.as_object().ok_or_else(|| {
            ClipError::new(
                "TG-CLIP-WRONG-TYPE",
                format!("{uniform_context} is not an object"),
            )
        })?;
        let uniform_name = required_string(uniform, "name", CLIP_NAME_BYTES_MAX)
            .map_err(|error| prefix(error, &uniform_context))?;
        let uniform_type = required_string(uniform, "type", 16)
            .map_err(|error| prefix(error, &uniform_context))?;
        // The wall-clock lint runs before the allowlist
        // (DESIGN.md section 7.3): a time-shaped input under
        // any renaming is a refusal. Parameter inputs are clip
        // data by construction and are not linted.
        let lowered = uniform_name.to_ascii_lowercase();
        if !lowered.starts_with("param:")
            && (lowered.contains("time")
                || lowered.contains("clock")
                || lowered.contains("elapsed")
                || lowered.contains("wall"))
        {
            return Err(ClipError::new(
                "TG-CLIP-WALLCLOCK-UNIFORM",
                format!(
                    "{uniform_context} names a wall-clock-shaped input {uniform_name:?}; the only time a module may read is the integer tick"
                ),
            ));
        }
        let allowed = match uniform_name.as_str() {
            "tick" => {
                if uniform_type != "u32" {
                    return Err(ClipError::new(
                        "TG-CLIP-TICK-TYPE",
                        format!(
                            "{uniform_context} declares tick as {uniform_type:?}; the tick is a u32"
                        ),
                    ));
                }
                true
            }
            "joint_matrices" => {
                matches!(hook.as_str(), "skinning_assist" | "post_skin_displacement")
                    && uniform_type == "mat4[]"
            }
            "morph_weights" => {
                matches!(hook.as_str(), "morph_assist" | "post_skin_displacement")
                    && uniform_type == "f32[]"
            }
            _ => {
                if let Some(parameter) = uniform_name.strip_prefix("param:") {
                    parameters.iter().any(|known| known == parameter) && uniform_type == "f32"
                } else {
                    false
                }
            }
        };
        if !allowed {
            return Err(ClipError::new(
                "TG-CLIP-UNDECLARED-UNIFORM",
                format!(
                    "{uniform_context} input {uniform_name:?} ({uniform_type}) is outside the uniform contract for hook {hook:?}"
                ),
            ));
        }
        declared.push(wgsl_identifier(&uniform_name));
    }

    // Every uniform the WGSL actually declares must be in the
    // module's contract list.
    for identifier in wgsl_uniform_identifiers(&source) {
        if !declared.contains(&identifier) {
            return Err(ClipError::new(
                "TG-CLIP-UNDECLARED-UNIFORM",
                format!(
                    "{context} WGSL declares uniform {identifier:?} that its contract does not"
                ),
            ));
        }
    }

    // Rung H6, after every contract check above (contract
    // errors keep their codes and precedence): Naga parses
    // and validates the source itself, so WGSL that merely
    // declares the right uniforms but does not parse or
    // type-check refuses here.
    naga_validate(&source).map_err(|error| prefix(error, &context))?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_working() -> Value {
        serde_json::json!({
            "format": MOTION_CLIP_FORMAT,
            "name": "minimal",
            "rig": "a".repeat(64),
            "rate": {"num": 24, "den": 1},
            "range": {"start": 0, "end": 24},
            "loop": null,
            "channels": [{
                "target": {"kind": "joint", "name": "Hips", "property": "translation"},
                "keys": [
                    {"frame": 0, "value": [0.0, 1.0, 0.0], "interp": "step"},
                    {"frame": 24, "value": [0.0, 1.0, 0.0], "interp": "step"}
                ]
            }],
            "op_log": [{"seq": 0, "actor": "converter", "session": "test", "op": "author"}]
        })
    }

    #[test]
    fn freeze_hash_of_the_empty_canonical_form_is_the_known_constant() {
        let doc = serde_json::json!({"freeze": {"sha256": "x"}});
        // Canonical form of a freeze-only document is `{}`, and
        // SHA-256 of "{}" is a published constant.
        assert_eq!(canonical_bytes(&doc), "{}");
        assert_eq!(
            freeze_hash(&doc),
            "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"
        );
    }

    #[test]
    fn freeze_then_validate_round_trips() {
        let frozen = freeze_document(&minimal_working(), "test-compiler 0", "tier2-1e-6")
            .expect("the minimal document freezes");
        let report = validate_document(&frozen).expect("the frozen document validates");
        assert_eq!(report.keys, 2);
        assert!(report.freeze_sha256.is_some());
        // Canonicalisation is a fixed point.
        let text = to_d_json(&frozen);
        let reparsed: Value = serde_json::from_str(&text).expect("canonical text parses");
        assert_eq!(to_d_json(&reparsed), text);
    }

    #[test]
    fn freeze_refuses_an_automatic_tangent_mode() {
        let mut doc = minimal_working();
        doc["channels"][0]["keys"][0]["tangent_mode"] = Value::String("auto".to_string());
        // Working validation tolerates the edit-time mode...
        validate_document(&doc).expect("working document validates");
        // ...the freeze does not.
        let refused = freeze_document(&doc, "test-compiler 0", "tier2-1e-6");
        assert_eq!(
            refused.expect_err("auto must refuse").code(),
            "TG-CLIP-UNRESOLVED-TANGENT"
        );
    }

    fn rotation_cubic(zero_tangents: bool, zero_value: bool) -> Value {
        let tangent = if zero_tangents {
            serde_json::json!([0.0, 0.0, 0.0, 0.0])
        } else {
            serde_json::json!([0.0, 0.0, 0.25, 0.0])
        };
        let first_value = if zero_value {
            serde_json::json!([0.0, 0.0, 0.0, 0.0])
        } else {
            serde_json::json!([0.0, 0.0, 0.0, 1.0])
        };
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let mut doc = minimal_working();
        doc["channels"] = serde_json::json!([{
            "target": {"kind": "joint", "name": "Hips", "property": "rotation"},
            "keys": [
                {"frame": 0, "value": first_value, "interp": "cubic",
                 "out_tangent": tangent},
                {"frame": 24,
                 "value": [0.0, 0.0, s, s],
                 "interp": "step", "in_tangent": tangent}
            ]
        }]);
        doc
    }

    #[test]
    fn zero_rotation_tangents_validate() {
        // Planted control for the tangent amendment: a cubic
        // rotation segment whose endpoint tangents are exactly
        // zero is a pair of zero derivatives — the evaluator
        // reads a missing tangent as zeros — and must validate.
        let report = validate_document(&rotation_cubic(true, false))
            .expect("zero rotation tangents validate");
        assert_eq!(report.keys, 2);
    }

    #[test]
    fn zero_rotation_value_still_refuses() {
        // The other half of the control pair: the zero
        // quaternion as a VALUE still has no normal and
        // refuses under its standing code.
        let refused = validate_document(&rotation_cubic(false, true));
        assert_eq!(
            refused.expect_err("zero value must refuse").code(),
            "TG-CLIP-ZERO-QUATERNION"
        );
    }

    fn shader_working() -> Value {
        let mut doc = minimal_working();
        doc["channels"]
            .as_array_mut()
            .expect("channels is an array")
            .push(serde_json::json!({
                "target": {"kind": "parameter", "name": "Flutter", "property": "value"},
                "keys": [
                    {"frame": 0, "value": 0.25, "interp": "linear"},
                    {"frame": 24, "value": 0.25, "interp": "step"}
                ]
            }));
        doc["shaders"] = serde_json::json!([{
            "name": "hair_flutter",
            "hook": "post_skin_displacement",
            "uniforms": [
                {"name": "tick", "type": "u32"},
                {"name": "param:Flutter", "type": "f32"}
            ],
            "source": "var<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nfn flutter_phase() -> f32 {\n  return f32(tick % 48u) / 48.0 * param_Flutter;\n}\n"
        }]);
        doc
    }

    #[test]
    fn naga_refuses_wgsl_that_only_declares_the_right_uniforms() {
        // The planted-bad control at unit scale: every
        // `var<uniform>` declaration matches the contract, but
        // the function body reads an identifier that does not
        // exist. The pre-H6 substring scan passed this shape.
        let mut doc = shader_working();
        doc["shaders"][0]["source"] = serde_json::json!(
            "var<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nfn flutter_phase() -> f32 {\n  return f32(tick % 48u) / 48.0 * param_Fluter;\n}\n"
        );
        let refused = validate_document(&doc);
        assert_eq!(
            refused
                .expect_err("undeclared identifier must refuse")
                .code(),
            "TG-CLIP-SHADER-NAGA"
        );
    }

    #[test]
    fn freeze_records_the_spirv_hash_and_it_reproduces() {
        let frozen = freeze_document(&shader_working(), "test-compiler 0", "tier2-1e-6")
            .expect("the shader document freezes");
        let entries = frozen["freeze"]["shader_spirv"]
            .as_array()
            .expect("the freeze carries the SPIR-V list");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["module"], "hair_flutter");
        let hash = entries[0]["sha256"].as_str().expect("hash is a string");
        assert_eq!(hash.len(), 64);
        assert!(
            hash.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        // Deterministic: a second freeze is byte-identical.
        let refrozen = freeze_document(&shader_working(), "test-compiler 0", "tier2-1e-6")
            .expect("freezes again");
        assert_eq!(to_d_json(&frozen), to_d_json(&refrozen));
        // And the frozen document validates against itself.
        validate_document(&frozen).expect("the frozen document validates");
    }

    #[test]
    fn a_legacy_freeze_without_spirv_still_validates() {
        let mut frozen =
            freeze_document(&shader_working(), "test-compiler 0", "tier2-1e-6").expect("freezes");
        frozen["freeze"]
            .as_object_mut()
            .expect("the freeze block is an object")
            .remove("shader_spirv");
        validate_document(&frozen).expect("the legacy freeze validates");
    }

    #[test]
    fn a_tampered_spirv_hash_refuses() {
        let mut frozen =
            freeze_document(&shader_working(), "test-compiler 0", "tier2-1e-6").expect("freezes");
        frozen["freeze"]["shader_spirv"][0]["sha256"] = serde_json::json!("0".repeat(64));
        let refused = validate_document(&frozen);
        assert_eq!(
            refused
                .expect_err("a tampered SPIR-V hash must refuse")
                .code(),
            "TG-CLIP-FREEZE-SPIRV-MISMATCH"
        );
    }

    /// A working document with a rotation channel whose keys
    /// were stored unnormalised (per-frame nlerp samples, the
    /// defect of record): two linear keys at norm 2 and 0.5.
    fn unnormalised_rotation_working() -> Value {
        serde_json::json!({
            "format": MOTION_CLIP_FORMAT,
            "name": "unnormalised",
            "rig": "a".repeat(64),
            "rate": {"num": 24, "den": 1},
            "range": {"start": 0, "end": 24},
            "loop": null,
            "channels": [{
                "target": {"kind": "joint", "name": "Spine", "property": "rotation"},
                "keys": [
                    {"frame": 0, "value": [0.0, 0.0, 0.0, 2.0], "interp": "linear"},
                    {"frame": 24, "value": [0.25, 0.25, 0.25, 0.25], "interp": "step"}
                ]
            }],
            "op_log": [{"seq": 0, "actor": "converter", "session": "test", "op": "author"}]
        })
    }

    fn key_norm(key: &Value) -> f64 {
        key["value"]
            .as_array()
            .expect("array value")
            .iter()
            .map(|c| c.as_f64().expect("number"))
            .map(|c| c * c)
            .sum::<f64>()
            .sqrt()
    }

    #[test]
    fn freeze_renormalises_unnormalised_rotation_keys() {
        let frozen = freeze_document(
            &unnormalised_rotation_working(),
            "test-compiler 0",
            "tier2-1e-6",
        )
        .expect("the unnormalised document freezes");
        // Every rotation key is unit norm to float precision,
        // directions unchanged (values only scaled).
        let keys = frozen["channels"][0]["keys"].as_array().expect("keys");
        for key in keys {
            assert!((key_norm(key) - 1.0).abs() <= 1e-12, "key unit: {key}");
        }
        assert_eq!(keys[0]["value"], serde_json::json!([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(keys[1]["value"], serde_json::json!([0.5, 0.5, 0.5, 0.5]));
        // The renormalisation is in the op log, at the next seq.
        let op_log = frozen["op_log"].as_array().expect("op log");
        assert_eq!(op_log.len(), 2);
        assert_eq!(op_log[1]["seq"], serde_json::json!(1));
        let op = op_log[1]["op"].as_str().expect("op text");
        assert!(op.contains("renormalised 2 rotation keys"), "op: {op}");
        // The frozen document validates under its own hash.
        validate_document(&frozen).expect("the frozen document validates");
        // Twin-freeze: freezing the same source again is
        // byte-identical.
        let frozen_again = freeze_document(
            &unnormalised_rotation_working(),
            "test-compiler 0",
            "tier2-1e-6",
        )
        .expect("second freeze");
        assert_eq!(to_d_json(&frozen_again), to_d_json(&frozen));
    }

    #[test]
    fn freeze_of_a_unit_norm_document_appends_no_op() {
        let frozen = freeze_document(&minimal_working(), "test-compiler 0", "tier2-1e-6")
            .expect("the minimal document freezes");
        assert_eq!(frozen["op_log"].as_array().expect("op log").len(), 1);
    }

    #[test]
    fn freeze_renormalises_cubic_values_but_never_tangents() {
        let mut doc = unnormalised_rotation_working();
        // Make the first segment cubic: tangents are
        // derivatives (never unit, never scaled by the freeze).
        doc["channels"][0]["keys"][0]["interp"] = Value::String("cubic".to_string());
        doc["channels"][0]["keys"][0]["out_tangent"] = serde_json::json!([0.0, 0.0, 0.0, 0.3]);
        doc["channels"][0]["keys"][1]["in_tangent"] = serde_json::json!([0.0, 0.0, 0.0, -0.3]);
        let frozen = freeze_document(&doc, "test-compiler 0", "tier2-1e-6")
            .expect("the cubic document freezes");
        let keys = frozen["channels"][0]["keys"].as_array().expect("keys");
        assert!((key_norm(&keys[0]) - 1.0).abs() <= 1e-12);
        assert_eq!(
            keys[0]["out_tangent"],
            serde_json::json!([0.0, 0.0, 0.0, 0.3]),
            "tangents are not rotations and are never scaled"
        );
        assert_eq!(
            keys[1]["in_tangent"],
            serde_json::json!([0.0, 0.0, 0.0, -0.3])
        );
    }

    #[test]
    fn wgsl_scan_finds_uniform_declarations() {
        let source =
            "var<uniform> tick: u32;\nvar<uniform>  param_Desire: f32;\nvar<storage> other: u32;";
        assert_eq!(
            wgsl_uniform_identifiers(source),
            vec!["tick".to_string(), "param_Desire".to_string()]
        );
    }
    #[test]
    fn spirv_emission_is_pinned_to_the_golden_stream_in_every_profile() {
        // The regression test for the profile twin: naga's
        // default SPIR-V options carry WriterFlags::DEBUG
        // only under debug_assertions, so the unpinned
        // emission hashed differently per build profile and
        // a debug-built freeze refused the recorded golden.
        // The pin removes the flag in every profile; this
        // test runs in the release gate as well as the debug
        // gate and would have failed pre-cure in the debug
        // profile on the hash leg.
        assert!(
            !spirv_options()
                .flags
                .contains(naga::back::spv::WriterFlags::DEBUG),
            "the pinned options never carry the DEBUG flag"
        );
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/golden/motion-clip-2/shader.clip.json"
        ))
        .expect("the shader golden reads");
        let golden: Value = serde_json::from_str(&text).expect("the shader golden parses");
        let source = golden["shaders"][0]["source"]
            .as_str()
            .expect("the golden carries its WGSL source");
        assert_eq!(
            shader_spirv_sha256(source).expect("the golden module emits"),
            "d030b3aebc8f8f8d42b19cef61d0a13d998c8837951a9cae2dc2cb4e5225797f",
            "the golden module reproduces its recorded SPIR-V hash in every profile"
        );
    }
}
