//! The in-place conversion for `torogao-motion-clip/2`
//! documents: per-axis root-motion removal, re-authored from
//! the In Placer add-on (author of record Fatih Pehlevan;
//! version of record 1.0.3, the newest of the three shipped
//! zips) under the run-2 walk's ADAPT ruling (2026-12-10).
//! Build record: `RUN2-INPLACER-PORT-RECORD-20261210.md` in
//! the gumroad programme workspace. Licence posture: no
//! licence recorded for the artefact (the estate's
//! NO-LICENCE STANDARD); the Python source was read as the
//! behavioural specification only — this module is an
//! original re-implementation, and no source text is copied.
//!
//! The original is a Blender operator set over a Mixamo
//! armature. Each operator walks every frame of the action's
//! frame range and keys the root channel's selected
//! components to a constant: zero for the removal axes, and
//! — for the object-space upward operator only — the
//! channel's own value at the frame the playhead sat on when
//! the operator ran. Two target shapes exist in the
//! original, reading different channels under different axis
//! conventions:
//!
//! - the armature OBJECT's location, when the armature
//!   object is named `root` (Blender object axes: X lateral,
//!   Y forward, Z up);
//! - the FIRST pose bone's location otherwise (the bone's
//!   local axes, under which the original removes local Z
//!   for forward, local X for lateral, local Y for upward).
//!
//! This module states the same transform over a clip's root
//! joint `translation` channel. The caller names the root
//! joint and the space ([`InPlaceSpace`]); the axis table in
//! [`component_fates`] is the original's, exactly. The one
//! adjustment the re-authoring makes: the original's
//! playhead-dependent pin becomes the explicit
//! [`InPlaceOptions::pin_frame`] (default: the clip's range
//! start), because a clip transform cannot read UI state and
//! stay deterministic (D-1397).
//!
//! The transform is specified by EVALUATED outcomes, not by
//! key placement. The original keys every frame; this op
//! rewrites the channel's existing keys — each pinned
//! component to its constant, that component's Hermite
//! tangents to zero — which makes the evaluated value the
//! constant at every instant, not only at keyed frames:
//! exactly, for a zero constant; to within Hermite basis
//! rounding (1e-12, a 1-ULP class effect — the basis
//! functions sum to 1 mathematically, not bitwise) for
//! the pin constant — and leaves the unpinned
//! components' keys and tangents untouched, so the pose
//! content evaluates bit-identically to the input.
//! Densifying keys to mimic the original's
//! document shape was rejected: it would destroy authored
//! key types and provenance to reproduce an artefact of the
//! Blender API, not a behaviour.
//!
//! Pipeline: the input document (frozen or working) is
//! validated by [`crate::motion_clip::validate_document`],
//! thawed, rewritten, given one op-log entry naming the
//! transform, and re-frozen through
//! [`crate::motion_clip::freeze_document`], so the output is
//! a frozen document whose freeze hash covers the transform.
//! The input is never mutated. Work is bounded by the
//! format's own validated limits (channels and keys per
//! channel, `crate::limits`): the rewrite is one pass over
//! the root channel's keys. Every refusal is a typed
//! [`TorogaoError`]: the op's own carry
//! `TG-CLIP-INPLACE-*` codes; the validator's and freeze's
//! refusals keep their codes verbatim.

use serde_json::Value;

use crate::error::{FormatResult, TorogaoError};
use crate::motion_clip::{ClipError, canonical_bytes, freeze_document, validate_document};
use crate::motion_clip_eval::{TargetKind, parse_clip2};

/// Which of the original's four operators to apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InPlaceVariant {
    /// Remove forward travel only
    /// (`object.mixamo_in_placer_forward`).
    Forward,
    /// Remove lateral travel only
    /// (`object.mixamo_in_placer_lateral`).
    Lateral,
    /// Remove upward motion only
    /// (`object.mixamo_in_placer_upward`).
    Upward,
    /// Remove forward and lateral travel together
    /// (`object.mixamo_in_placer_forward_and_lateral`).
    ForwardAndLateral,
}

impl InPlaceVariant {
    /// The variant's name as the op log and reports carry it.
    fn name(self) -> &'static str {
        match self {
            InPlaceVariant::Forward => "forward",
            InPlaceVariant::Lateral => "lateral",
            InPlaceVariant::Upward => "upward",
            InPlaceVariant::ForwardAndLateral => "forward-and-lateral",
        }
    }
}

/// Which of the original's two target shapes the clip's
/// root channel follows. The space selects the axis table,
/// nothing else: in both spaces the transformed channel is
/// the named root joint's `translation` channel, whose
/// components are read in the channel's own axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InPlaceSpace {
    /// The armature object's location (the original's
    /// armature-named-`root` branch): X lateral, Y forward,
    /// Z up. Its upward operator PINS Z to the channel's
    /// value at the pin frame instead of zeroing it.
    Object,
    /// The first pose bone's local location (the original's
    /// other branch): local Z forward, local X lateral,
    /// local Y up. Every removal here zeroes.
    RootBone,
}

impl InPlaceSpace {
    /// The space's name as the op log and reports carry it.
    fn name(self) -> &'static str {
        match self {
            InPlaceSpace::Object => "object",
            InPlaceSpace::RootBone => "root-bone",
        }
    }
}

/// The in-place conversion's inputs. No positional booleans:
/// the variant and the space are enums, the pin frame is an
/// explicit option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InPlaceOptions {
    /// The root joint whose `translation` channel is
    /// transformed (the original's first pose bone, or its
    /// armature object, by name). The clip must carry exactly
    /// that channel — the validator already refuses two
    /// channels addressing one target; a clip carrying none
    /// is refused `TG-CLIP-INPLACE-NO-ROOT-CHANNEL`.
    pub root_joint: String,
    /// Which of the four operators to apply.
    pub variant: InPlaceVariant,
    /// Which axis table applies.
    pub space: InPlaceSpace,
    /// The frame whose evaluated value pins the channel —
    /// meaningful only for the object-space upward operator
    /// (the original read the playhead frame). `None`
    /// resolves to the clip's range start. Supplying a pin
    /// frame for any other (variant, space) pair, or one
    /// outside the clip range, is refused
    /// `TG-CLIP-INPLACE-PIN-FRAME`.
    pub pin_frame: Option<i64>,
    /// The op-log session the transform records itself
    /// under (provenance, as the freeze records its own).
    pub session: String,
    /// The freeze compiler string for the re-freeze.
    pub compiler: String,
    /// The freeze band for the re-freeze.
    pub band: String,
}

/// What a successful conversion established.
#[derive(Debug, Clone, PartialEq)]
pub struct InPlaceReport {
    /// The root joint that was transformed.
    pub root_joint: String,
    /// The operator applied.
    pub variant: InPlaceVariant,
    /// The axis table applied.
    pub space: InPlaceSpace,
    /// The constant each component was pinned to, in
    /// `[x, y, z]` order; `None` marks a component the
    /// transform preserved exactly as authored.
    pub pinned_values: [Option<f64>; 3],
    /// The resolved pin frame, when a component was pinned
    /// to a frame's value (object-space upward only).
    pub pin_frame: Option<i64>,
    /// Keys in which at least one pinned component's value
    /// or tangent actually changed.
    pub keys_rewritten: usize,
    /// The output document's freeze hash (lowercase hex
    /// SHA-256).
    pub freeze_sha256: String,
}

/// One component's fate under the transform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ComponentFate {
    /// Left exactly as authored, value and tangents.
    Preserve,
    /// Set to 0.0 at every key; its tangents zeroed.
    Zero,
    /// Set to the channel's evaluated value at the pin
    /// frame, at every key; its tangents zeroed.
    PinToFrame,
}

/// The per-component fates, in `[x, y, z]` order, that a
/// (variant, space) pair applies — the original's axis
/// table, transcribed from its four operators' two branches
/// each. This table is the whole mechanism; the rest of the
/// module is plumbing that applies it exactly.
fn component_fates(variant: InPlaceVariant, space: InPlaceSpace) -> [ComponentFate; 3] {
    use ComponentFate::{PinToFrame, Preserve, Zero};
    use InPlaceSpace::{Object, RootBone};
    use InPlaceVariant::{Forward, ForwardAndLateral, Lateral, Upward};
    match (space, variant) {
        (Object, Forward) => [Preserve, Zero, Preserve],
        (Object, Lateral) => [Zero, Preserve, Preserve],
        (Object, Upward) => [Preserve, Preserve, PinToFrame],
        (Object, ForwardAndLateral) => [Zero, Zero, Preserve],
        (RootBone, Forward) => [Preserve, Preserve, Zero],
        (RootBone, Lateral) => [Zero, Preserve, Preserve],
        (RootBone, Upward) => [Preserve, Zero, Preserve],
        (RootBone, ForwardAndLateral) => [Zero, Preserve, Zero],
    }
}

/// Shorthand for a refusal in the in-place vocabulary.
fn refuse<T>(code: &'static str, message: String) -> FormatResult<T> {
    Err(TorogaoError::new(code, message))
}

/// Carries a motion-clip refusal across the boundary with
/// its code and message unchanged (the crate's standing
/// conversion, as the validator performs in reverse for the
/// exposure and event censuses).
fn clip_refusal(error: ClipError) -> TorogaoError {
    TorogaoError::new(error.code().to_string(), error.message().to_string())
}

/// Applies the in-place conversion to a motion-clip/2
/// document and returns the re-frozen document with its
/// report. The input is not mutated.
///
/// Contract: `doc` is a frozen or working
/// `torogao-motion-clip/2` document carrying a joint
/// `translation` channel for `options.root_joint`. The
/// output is the same clip, frozen, with the root channel's
/// pinned components constant at every evaluated instant
/// and every other channel — and every unpinned component —
/// evaluating bit-identically to the input.
pub fn in_place_document(
    doc: &Value,
    options: &InPlaceOptions,
) -> FormatResult<(Value, InPlaceReport)> {
    // The validator speaks first: a malformed document, a
    // freeze-hash mismatch, or any other format fault is the
    // validator's refusal, unchanged.
    validate_document(doc).map_err(clip_refusal)?;

    let fates = component_fates(options.variant, options.space);
    let wants_pin = fates.contains(&ComponentFate::PinToFrame);

    // Range, read from the validated document (its shape is
    // established): the pin frame must resolve inside it.
    let (range_start, range_end) = document_range(doc)?;
    let pin_frame = resolve_pin_frame(options, wants_pin, range_start, range_end)?;

    // Thaw: the transform edits a copy; the freeze block is
    // re-struck over the result by the freeze itself.
    let mut thawed = doc.clone();
    if let Some(root) = thawed.as_object_mut() {
        root.remove("freeze");
    }

    // The pin value is the channel's EVALUATED value at the
    // pin frame, taken by the deterministic evaluator of
    // record over the thawed document — never a raw key
    // lookup, so a pin frame between keys pins what the
    // clip actually plays there.
    let pin_value = if wants_pin {
        let frame = pin_frame.expect("a pin fate resolved its frame");
        Some(evaluated_root_component(&thawed, options, frame)?)
    } else {
        None
    };

    let mut pinned_values = [None, None, None];
    for (index, fate) in fates.iter().enumerate() {
        pinned_values[index] = match fate {
            ComponentFate::Preserve => None,
            ComponentFate::Zero => Some(0.0),
            ComponentFate::PinToFrame => pin_value,
        };
    }

    let keys_rewritten = rewrite_root_channel(&mut thawed, options, &fates, pin_value)?;
    append_in_place_op(&mut thawed, options, &pinned_values)?;

    let frozen =
        freeze_document(&thawed, &options.compiler, &options.band).map_err(clip_refusal)?;
    let freeze_sha256 = frozen
        .get("freeze")
        .and_then(|freeze| freeze.get("sha256"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    Ok((
        frozen,
        InPlaceReport {
            root_joint: options.root_joint.clone(),
            variant: options.variant,
            space: options.space,
            pinned_values,
            pin_frame,
            keys_rewritten,
            freeze_sha256,
        },
    ))
}

/// Reads `(start, end)` from a validated document's `range`.
fn document_range(doc: &Value) -> FormatResult<(i64, i64)> {
    let range = doc.get("range").and_then(Value::as_object);
    let start = range
        .and_then(|range| range.get("start"))
        .and_then(Value::as_i64);
    let end = range
        .and_then(|range| range.get("end"))
        .and_then(Value::as_i64);
    match (start, end) {
        (Some(start), Some(end)) => Ok((start, end)),
        _ => refuse(
            "TG-CLIP-INPLACE-RANGE",
            "the validated document carries no integer range; the validator should have refused it first".to_string(),
        ),
    }
}

/// Resolves the pin frame under the contract: a pin fate
/// requires one (defaulting to the range start) inside the
/// range; any other fate forbids one.
fn resolve_pin_frame(
    options: &InPlaceOptions,
    wants_pin: bool,
    range_start: i64,
    range_end: i64,
) -> FormatResult<Option<i64>> {
    match (wants_pin, options.pin_frame) {
        (true, Some(frame)) => {
            if (range_start..=range_end).contains(&frame) {
                Ok(Some(frame))
            } else {
                refuse(
                    "TG-CLIP-INPLACE-PIN-FRAME",
                    format!(
                        "pin frame {frame} is outside the clip range {range_start}..={range_end}"
                    ),
                )
            }
        }
        (true, None) => Ok(Some(range_start)),
        (false, Some(_)) => refuse(
            "TG-CLIP-INPLACE-PIN-FRAME",
            format!(
                "a pin frame is meaningful only for the object-space upward operator; variant {} in {} space pins nothing to a frame",
                options.variant.name(),
                options.space.name()
            ),
        ),
        (false, None) => Ok(None),
    }
}

/// The index of the channel addressing the root joint's
/// translation, or the op's named refusal. The validator
/// has already established that at most one channel
/// addresses any target.
fn root_channel_index(doc: &Value, root_joint: &str) -> FormatResult<usize> {
    let channels = doc
        .get("channels")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (index, channel) in channels.iter().enumerate() {
        let target = channel.get("target");
        let kind = target
            .and_then(|target| target.get("kind"))
            .and_then(Value::as_str);
        let name = target
            .and_then(|target| target.get("name"))
            .and_then(Value::as_str);
        let property = target
            .and_then(|target| target.get("property"))
            .and_then(Value::as_str);
        if kind == Some("joint") && name == Some(root_joint) && property == Some("translation") {
            return Ok(index);
        }
    }
    refuse(
        "TG-CLIP-INPLACE-NO-ROOT-CHANNEL",
        format!(
            "the clip carries no joint translation channel for root joint {root_joint:?}; the in-place conversion transforms that channel and invents none"
        ),
    )
}

/// The evaluated value of the root channel's Z component at
/// `frame`, by the deterministic evaluator of record
/// (D-1397) over the thawed document.
fn evaluated_root_component(
    doc: &Value,
    options: &InPlaceOptions,
    frame: i64,
) -> FormatResult<f64> {
    let bytes = canonical_bytes(doc);
    // The evaluator's error is the crate error: its refusal
    // propagates with its own TG-CLIP-EVAL-* code unchanged.
    let clip = parse_clip2(bytes.as_bytes())?;
    for channel in &clip.channels {
        if channel.target.kind == TargetKind::Joint
            && channel.target.name == options.root_joint
            && channel.target.property == "translation"
        {
            let sample = channel.sample(frame as f64);
            return sample.get(2).copied().ok_or_else(|| {
                TorogaoError::new(
                    "TG-CLIP-INPLACE-EVAL",
                    "the root channel evaluated to fewer than three components".to_string(),
                )
            });
        }
    }
    refuse(
        "TG-CLIP-INPLACE-NO-ROOT-CHANNEL",
        format!(
            "the evaluator found no joint translation channel for root joint {:?}",
            options.root_joint
        ),
    )
}

/// Rewrites the root channel's keys in the thawed document:
/// every pinned component takes its constant in the key
/// value and 0.0 in that component's tangents, so the
/// evaluated component is the constant at every instant.
/// Returns the number of keys actually changed.
fn rewrite_root_channel(
    doc: &mut Value,
    options: &InPlaceOptions,
    fates: &[ComponentFate; 3],
    pin_value: Option<f64>,
) -> FormatResult<usize> {
    let index = root_channel_index(doc, &options.root_joint)?;
    let mut constants = [0.0f64; 3];
    for (slot, fate) in constants.iter_mut().zip(fates.iter()) {
        *slot = match fate {
            ComponentFate::Preserve => 0.0,
            ComponentFate::Zero => 0.0,
            ComponentFate::PinToFrame => pin_value.expect("a pin fate resolved its value"),
        };
    }
    let channels = doc
        .get_mut("channels")
        .and_then(Value::as_array_mut)
        .expect("validated document carries a channels array");
    let channel = &mut channels[index];
    let keys = channel
        .get_mut("keys")
        .and_then(Value::as_array_mut)
        .expect("validated channel carries a keys array");
    let mut rewritten = 0usize;
    for key in keys.iter_mut() {
        if rewrite_key(key, fates, &constants)? {
            rewritten += 1;
        }
    }
    Ok(rewritten)
}

/// Applies the fates to one key's value and tangents.
/// Returns true when anything changed.
fn rewrite_key(
    key: &mut Value,
    fates: &[ComponentFate; 3],
    constants: &[f64; 3],
) -> FormatResult<bool> {
    let mut changed = false;
    let value = key
        .get_mut("value")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| {
            TorogaoError::new(
                "TG-CLIP-INPLACE-VALUE-SHAPE",
                "a root channel key value is not an array; the validator should have refused it first".to_string(),
            )
        })?;
    if value.len() != 3 {
        return refuse(
            "TG-CLIP-INPLACE-VALUE-SHAPE",
            format!(
                "a root channel key value carries {} components, not the translation three",
                value.len()
            ),
        );
    }
    for (component, fate) in fates.iter().enumerate() {
        if *fate == ComponentFate::Preserve {
            continue;
        }
        let slot = &mut value[component];
        let current = slot.as_f64().unwrap_or(f64::NAN);
        if current != constants[component] {
            *slot = serde_json::json!(constants[component]);
            changed = true;
        }
    }
    for field in ["in_tangent", "out_tangent"] {
        let Some(tangent) = key.get_mut(field) else {
            continue;
        };
        let components = tangent.as_array_mut().ok_or_else(|| {
            TorogaoError::new(
                "TG-CLIP-INPLACE-TANGENT-SHAPE",
                format!("a root channel key {field} is not an array; the validator should have refused it first"),
            )
        })?;
        if components.len() != 3 {
            return refuse(
                "TG-CLIP-INPLACE-TANGENT-SHAPE",
                format!(
                    "a root channel key {field} carries {} components, not the translation three",
                    components.len()
                ),
            );
        }
        for (component, fate) in fates.iter().enumerate() {
            if *fate == ComponentFate::Preserve {
                continue;
            }
            let slot = &mut components[component];
            if slot.as_f64().unwrap_or(f64::NAN) != 0.0 {
                *slot = serde_json::json!(0.0);
                changed = true;
            }
        }
    }
    Ok(changed)
}

/// Appends the transform's op-log entry, in the shape the
/// freeze's own renormalisation entry established: the
/// document names what was done to it, by whom, in which
/// session.
fn append_in_place_op(
    doc: &mut Value,
    options: &InPlaceOptions,
    pinned_values: &[Option<f64>; 3],
) -> FormatResult<()> {
    let axes = ["x", "y", "z"];
    let mut pinned: Vec<String> = Vec::new();
    for (component, value) in pinned_values.iter().enumerate() {
        if let Some(value) = value {
            pinned.push(format!("{}={value:.6}", axes[component]));
        }
    }
    let op_log = doc
        .get_mut("op_log")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| {
            TorogaoError::new(
                "TG-CLIP-INPLACE-OP-LOG",
                "the validated document carries no op_log array".to_string(),
            )
        })?;
    let seq = op_log.len() as i64;
    op_log.push(serde_json::json!({
        "actor": "agent",
        "op": format!(
            "in-place {} ({}) on root joint {:?}: pinned {}",
            options.variant.name(),
            options.space.name(),
            options.root_joint,
            pinned.join(", ")
        ),
        "seq": seq,
        "session": options.session,
    }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{InPlaceOptions, InPlaceSpace, InPlaceVariant, in_place_document};
    use crate::motion_clip::{canonical_bytes, freeze_document, freeze_hash, validate_document};
    use crate::motion_clip_eval::parse_clip2;
    use serde_json::{Value, json};

    /// The pin constant's sampled tolerance. The Hermite
    /// basis functions sum to 1 mathematically but not
    /// bitwise, so a non-zero constant evaluated through a
    /// cubic segment can land one ULP (~1e-16) off the
    /// constant; 1e-12 sits far above that wobble and far
    /// below any visible motion (the motion-clip-eval
    /// digest quantizes at 1e-6). Zero constants need no
    /// tolerance: 0.0 through any basis is exactly 0.0.
    const PIN_SAMPLE_TOLERANCE: f64 = 1e-12;

    /// A travelling walk cycle, authored as a working
    /// document: the Hips root translates forward (+Y) and
    /// bobs (+Z) over cubic segments with live tangents,
    /// drifts in X, and the loop sub-range closes in X and Z
    /// but travels in Y — the shape the conversion exists
    /// for. Spine and a morph channel ride as untouched
    /// controls; the Hips rotation keys are exact-unit
    /// quaternions so the freeze renormalises nothing.
    fn walk_clip() -> Value {
        json!({
            "format": "torogao-motion-clip/2",
            "name": "walk-cycle",
            "rig": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "rate": {"num": 24, "den": 1},
            "range": {"start": 0, "end": 30},
            "loop": {"start": 0, "end": 24},
            "channels": [
                {
                    "target": {"kind": "joint", "name": "Hips", "property": "translation"},
                    "keys": [
                        {"frame": 0, "interp": "cubic", "key_type": "keyframe",
                         "value": [0.0, 0.0, 0.9], "out_tangent": [0.02, 0.05, 0.01]},
                        {"frame": 12, "interp": "cubic", "key_type": "breakdown",
                         "value": [0.10, 0.60, 0.95],
                         "in_tangent": [0.02, 0.05, 0.01], "out_tangent": [0.02, 0.05, -0.01]},
                        {"frame": 24, "interp": "linear", "key_type": "keyframe",
                         "value": [0.0, 1.20, 0.90], "in_tangent": [0.02, 0.05, -0.01]},
                        {"frame": 30, "interp": "step", "key_type": "keyframe",
                         "value": [-0.05, 1.50, 0.92]}
                    ]
                },
                {
                    "target": {"kind": "joint", "name": "Hips", "property": "rotation"},
                    "keys": [
                        {"frame": 0, "interp": "linear", "key_type": "keyframe",
                         "value": [0.0, 0.0, 0.0, 1.0]},
                        {"frame": 30, "interp": "step", "key_type": "keyframe",
                         "value": [0.0, 0.0, 1.0, 0.0]}
                    ]
                },
                {
                    "target": {"kind": "joint", "name": "Spine", "property": "translation"},
                    "keys": [
                        {"frame": 0, "interp": "linear", "key_type": "keyframe",
                         "value": [0.0, 1.0, 0.0]},
                        {"frame": 30, "interp": "step", "key_type": "keyframe",
                         "value": [0.0, 1.05, 0.0]}
                    ]
                },
                {
                    "target": {"kind": "morph", "name": "Fac_Smile", "property": "weight"},
                    "keys": [
                        {"frame": 0, "interp": "linear", "key_type": "keyframe", "value": 0.25},
                        {"frame": 30, "interp": "step", "key_type": "keyframe", "value": 0.5}
                    ]
                }
            ],
            "op_log": [
                {"seq": 0, "actor": "human", "session": "test-authoring", "op": "author walk fixture"}
            ]
        })
    }

    fn frozen_walk() -> Value {
        freeze_document(&walk_clip(), "test-compiler 0", "tier2-1e-6").expect("the fixture freezes")
    }

    fn options(variant: InPlaceVariant, space: InPlaceSpace) -> InPlaceOptions {
        InPlaceOptions {
            root_joint: "Hips".to_string(),
            variant,
            space,
            pin_frame: None,
            session: "inplace-test".to_string(),
            compiler: "test-compiler 0".to_string(),
            band: "tier2-1e-6".to_string(),
        }
    }

    /// The root channel's evaluated samples at every integer
    /// frame of the fixture's range, by the evaluator of
    /// record.
    fn root_samples(doc: &Value) -> Vec<[f64; 3]> {
        root_samples_step(doc, 1.0)
    }

    fn root_samples_step(doc: &Value, step: f64) -> Vec<[f64; 3]> {
        let bytes = canonical_bytes(doc);
        let clip = parse_clip2(bytes.as_bytes()).expect("the document parses for evaluation");
        let channel = clip
            .channels
            .iter()
            .find(|channel| {
                channel.target.name == "Hips" && channel.target.property == "translation"
            })
            .expect("the root channel is present");
        let mut samples = Vec::new();
        let mut t = 0.0;
        while t <= 30.0 {
            let sample = channel.sample(t);
            samples.push([sample[0], sample[1], sample[2]]);
            t += step;
        }
        samples
    }

    fn root_sample_at(doc: &Value, t: f64) -> [f64; 3] {
        let bytes = canonical_bytes(doc);
        let clip = parse_clip2(bytes.as_bytes()).expect("the document parses for evaluation");
        let channel = clip
            .channels
            .iter()
            .find(|channel| {
                channel.target.name == "Hips" && channel.target.property == "translation"
            })
            .expect("the root channel is present");
        let sample = channel.sample(t);
        [sample[0], sample[1], sample[2]]
    }

    /// The parity assertion shared by every variant: the
    /// pinned components equal their constant at every
    /// sampled instant (integer and half frames, so cubic
    /// bulge between keys is covered), and every preserved
    /// component equals the input's evaluated value exactly.
    fn assert_parity(input: &Value, output: &Value, pinned: [Option<f64>; 3]) {
        let before = root_samples_step(input, 0.5);
        let after = root_samples_step(output, 0.5);
        assert_eq!(before.len(), after.len());
        for (index, (b, a)) in before.iter().zip(after.iter()).enumerate() {
            for component in 0..3 {
                match pinned[component] {
                    Some(constant) if constant != 0.0 => assert!(
                        (a[component] - constant).abs() <= PIN_SAMPLE_TOLERANCE,
                        "sample {index} component {component} must sit within                          {PIN_SAMPLE_TOLERANCE} of the pin {constant}, got {}",
                        a[component]
                    ),
                    Some(constant) => assert_eq!(
                        a[component], constant,
                        "sample {index} component {component} must be pinned"
                    ),
                    None => assert_eq!(
                        a[component], b[component],
                        "sample {index} component {component} must be preserved exactly"
                    ),
                }
            }
        }
    }

    #[test]
    fn forward_object_zeroes_y_at_every_instant() {
        let input = frozen_walk();
        let (output, report) = in_place_document(
            &input,
            &options(InPlaceVariant::Forward, InPlaceSpace::Object),
        )
        .expect("forward/object converts");
        assert_eq!(report.pinned_values, [None, Some(0.0), None]);
        assert_parity(&input, &output, report.pinned_values);
        // Every root key changed: three carry travel in Y,
        // the first carries it in its Y tangent alone.
        assert_eq!(report.keys_rewritten, 4);
    }

    #[test]
    fn forward_root_bone_zeroes_local_z() {
        let input = frozen_walk();
        let (output, report) = in_place_document(
            &input,
            &options(InPlaceVariant::Forward, InPlaceSpace::RootBone),
        )
        .expect("forward/root-bone converts");
        assert_eq!(report.pinned_values, [None, None, Some(0.0)]);
        assert_parity(&input, &output, report.pinned_values);
    }

    #[test]
    fn lateral_zeroes_x_in_both_spaces() {
        let input = frozen_walk();
        for space in [InPlaceSpace::Object, InPlaceSpace::RootBone] {
            let (output, report) =
                in_place_document(&input, &options(InPlaceVariant::Lateral, space))
                    .expect("lateral converts");
            assert_eq!(report.pinned_values, [Some(0.0), None, None]);
            assert_parity(&input, &output, report.pinned_values);
        }
    }

    #[test]
    fn forward_and_lateral_object_zeroes_x_and_y() {
        let input = frozen_walk();
        let (output, report) = in_place_document(
            &input,
            &options(InPlaceVariant::ForwardAndLateral, InPlaceSpace::Object),
        )
        .expect("forward-and-lateral/object converts");
        assert_eq!(report.pinned_values, [Some(0.0), Some(0.0), None]);
        assert_parity(&input, &output, report.pinned_values);
    }

    #[test]
    fn forward_and_lateral_root_bone_zeroes_x_and_local_z() {
        let input = frozen_walk();
        let (output, report) = in_place_document(
            &input,
            &options(InPlaceVariant::ForwardAndLateral, InPlaceSpace::RootBone),
        )
        .expect("forward-and-lateral/root-bone converts");
        assert_eq!(report.pinned_values, [Some(0.0), None, Some(0.0)]);
        assert_parity(&input, &output, report.pinned_values);
    }

    #[test]
    fn upward_root_bone_zeroes_local_y() {
        let input = frozen_walk();
        let (output, report) = in_place_document(
            &input,
            &options(InPlaceVariant::Upward, InPlaceSpace::RootBone),
        )
        .expect("upward/root-bone converts");
        assert_eq!(report.pinned_values, [None, Some(0.0), None]);
        assert_eq!(report.pin_frame, None);
        assert_parity(&input, &output, report.pinned_values);
    }

    #[test]
    fn upward_object_pins_z_to_the_pin_frames_value() {
        let input = frozen_walk();
        let mut opts = options(InPlaceVariant::Upward, InPlaceSpace::Object);
        opts.pin_frame = Some(12);
        let (output, report) = in_place_document(&input, &opts).expect("upward/object converts");
        // Frame 12 is a key: its Z is 0.95, distinct from the
        // range start's 0.90, so the pin source is visible.
        assert_eq!(report.pinned_values, [None, None, Some(0.95)]);
        assert_eq!(report.pin_frame, Some(12));
        assert_parity(&input, &output, report.pinned_values);
    }

    #[test]
    fn upward_object_default_pin_is_the_range_start() {
        let input = frozen_walk();
        let (output, report) = in_place_document(
            &input,
            &options(InPlaceVariant::Upward, InPlaceSpace::Object),
        )
        .expect("upward/object converts");
        assert_eq!(report.pinned_values, [None, None, Some(0.90)]);
        assert_eq!(report.pin_frame, Some(0));
        assert_parity(&input, &output, report.pinned_values);
    }

    #[test]
    fn upward_object_pin_between_keys_uses_the_evaluated_value() {
        let input = frozen_walk();
        let expected = root_sample_at(&input, 6.0)[2];
        assert!(expected != 0.90 && expected != 0.95);
        let mut opts = options(InPlaceVariant::Upward, InPlaceSpace::Object);
        opts.pin_frame = Some(6);
        let (output, report) = in_place_document(&input, &opts).expect("upward/object converts");
        assert_eq!(report.pinned_values, [None, None, Some(expected)]);
        assert_parity(&input, &output, report.pinned_values);
    }

    #[test]
    fn loop_closure_holds_after_conversion() {
        let input = frozen_walk();
        let (output, _) = in_place_document(
            &input,
            &options(InPlaceVariant::Forward, InPlaceSpace::Object),
        )
        .expect("forward/object converts");
        assert_eq!(output["loop"], input["loop"]);
        let samples = root_samples(&output);
        assert_eq!(
            samples[0], samples[24],
            "the loop seam must close on every component"
        );
    }

    #[test]
    fn twin_run_is_byte_identical() {
        let input = frozen_walk();
        let opts = options(InPlaceVariant::ForwardAndLateral, InPlaceSpace::RootBone);
        let (first, first_report) = in_place_document(&input, &opts).expect("first run converts");
        let (second, second_report) =
            in_place_document(&input, &opts).expect("second run converts");
        assert_eq!(canonical_bytes(&first), canonical_bytes(&second));
        assert_eq!(first_report.freeze_sha256, second_report.freeze_sha256);
        assert_eq!(first_report.keys_rewritten, second_report.keys_rewritten);
    }

    #[test]
    fn untouched_channels_and_key_structure_survive() {
        let input = frozen_walk();
        let (output, _) = in_place_document(
            &input,
            &options(InPlaceVariant::Forward, InPlaceSpace::Object),
        )
        .expect("forward/object converts");
        let before = input["channels"].as_array().expect("channels");
        let after = output["channels"].as_array().expect("channels");
        assert_eq!(before.len(), after.len());
        // Channels 1.. (rotation, Spine, morph) are untouched
        // as data, not merely as evaluated curves.
        assert_eq!(before[1..], after[1..]);
        // The root channel keeps its frames, interps, and key
        // types: only values and tangents were rewritten.
        let shape = |channel: &Value| -> Vec<(i64, String, String)> {
            channel["keys"]
                .as_array()
                .expect("keys")
                .iter()
                .map(|key| {
                    (
                        key["frame"].as_i64().expect("frame"),
                        key["interp"].as_str().expect("interp").to_string(),
                        key["key_type"].as_str().expect("key_type").to_string(),
                    )
                })
                .collect()
        };
        assert_eq!(shape(&before[0]), shape(&after[0]));
    }

    #[test]
    fn op_log_records_the_transform() {
        let input = frozen_walk();
        let (output, _) = in_place_document(
            &input,
            &options(InPlaceVariant::Forward, InPlaceSpace::Object),
        )
        .expect("forward/object converts");
        let log = output["op_log"].as_array().expect("op log");
        assert_eq!(log.len(), 2);
        assert_eq!(log[1]["seq"], json!(1));
        assert_eq!(log[1]["actor"], json!("agent"));
        assert_eq!(log[1]["session"], json!("inplace-test"));
        let op = log[1]["op"].as_str().expect("op text");
        assert!(
            op.contains("in-place forward (object)"),
            "op names the transform: {op}"
        );
        assert!(op.contains("Hips"), "op names the root joint: {op}");
    }

    #[test]
    fn output_is_frozen_and_valid() {
        let input = walk_clip();
        let (output, report) = in_place_document(
            &input,
            &options(InPlaceVariant::Lateral, InPlaceSpace::Object),
        )
        .expect("a working document converts");
        validate_document(&output).expect("the output validates");
        assert_eq!(output["freeze"]["sha256"], json!(report.freeze_sha256));
        assert_eq!(freeze_hash(&output), report.freeze_sha256);
    }

    #[test]
    fn refuses_a_root_joint_the_clip_does_not_carry() {
        let input = frozen_walk();
        let mut opts = options(InPlaceVariant::Forward, InPlaceSpace::Object);
        opts.root_joint = "NoSuchJoint".to_string();
        let error = in_place_document(&input, &opts).expect_err("an absent root channel refuses");
        assert_eq!(error.code(), "TG-CLIP-INPLACE-NO-ROOT-CHANNEL");
    }

    #[test]
    fn refuses_a_pin_frame_outside_the_range() {
        let input = frozen_walk();
        let mut opts = options(InPlaceVariant::Upward, InPlaceSpace::Object);
        opts.pin_frame = Some(31);
        let error = in_place_document(&input, &opts).expect_err("an out-of-range pin refuses");
        assert_eq!(error.code(), "TG-CLIP-INPLACE-PIN-FRAME");
    }

    #[test]
    fn refuses_a_pin_frame_for_a_zeroing_variant() {
        let input = frozen_walk();
        let mut opts = options(InPlaceVariant::Forward, InPlaceSpace::Object);
        opts.pin_frame = Some(3);
        let error = in_place_document(&input, &opts).expect_err("a stray pin frame refuses");
        assert_eq!(error.code(), "TG-CLIP-INPLACE-PIN-FRAME");
    }

    #[test]
    fn validator_refusals_propagate_with_their_codes() {
        let mut doc = walk_clip();
        doc["format"] = json!("torogao-motion-clip/9");
        let error = in_place_document(
            &doc,
            &options(InPlaceVariant::Forward, InPlaceSpace::Object),
        )
        .expect_err("a foreign format refuses");
        assert!(
            error.code().starts_with("TG-CLIP-"),
            "validator code: {}",
            error.code()
        );
        assert!(
            !error.code().contains("INPLACE"),
            "the refusal is the validator's, not the op's: {}",
            error.code()
        );
    }
}
