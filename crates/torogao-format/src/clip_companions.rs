//! Companion documents for `torogao-motion-clip/2` clips
//! (Character Capability Build-Out T2, GAP-03..06).
//!
//! The corpus standards study (MOTION S-M1/S-M4/S-M5,
//! FACE-REACTION STD-F3) is explicit about what does NOT belong
//! in the clip: segment chains are a sequencing layer *above*
//! the clip, pin declarations are an authoring/freeze-path
//! record, secondary motion is a component layer *beside* the
//! clip, and per-line lip-sync assets are a companion asset
//! class indexed by line id. Those four shapes live here, each
//! as its own canonical JSON document with its own format
//! stamp, validated in the same loud-error style as the clip
//! itself: checks run in specification order, stop at the
//! first failure, and refuse by name — nothing is repaired,
//! dropped, or clamped.
//!
//! This module is specification + validators only. No player,
//! sequencer, or solver lives here; playback is another lane's
//! work.

use std::fmt;

use serde_json::Value;

use crate::jsonfmt::to_d_json;
use crate::limits::{
    COMPANION_ANCHORS_MAX, COMPANION_BONES_PER_CHAIN_MAX, COMPANION_COLLIDERS_MAX,
    COMPANION_COMPONENTS_MAX, COMPANION_LINES_MAX, COMPANION_NAME_BYTES_MAX,
    COMPANION_SEGMENTS_MAX, INPUT_BYTES_MAX,
};
use crate::motion_clip::{ClipError, validate_document};

/// Format stamp of the segment manifest (GAP-03).
pub const SEGMENT_MANIFEST_FORMAT: &str = "torogao-segment-manifest/1";
/// Format stamp of the pin declaration record (GAP-04).
pub const PIN_DECLARATION_FORMAT: &str = "torogao-pin-declaration/1";
/// Format stamp of the secondary-motion sidecar (GAP-05).
pub const SECONDARY_MOTION_FORMAT: &str = "torogao-secondary-motion/1";
/// Format stamp of the facestate-lipsync binding (GAP-06).
pub const LIPSYNC_BINDING_FORMAT: &str = "torogao-facestate-lipsync-binding/1";

/// The closed per-segment loop-mode vocabulary (GAP-03). The
/// corpus shape (MOTION S-M2): looping is a playback property
/// of the segment, declared here — never a clip flag.
pub const LOOP_MODES: [&str; 3] = ["once", "loop", "ping_pong"];

/// The closed collider-shape vocabulary (GAP-05).
pub const COLLIDER_SHAPES: [&str; 2] = ["sphere", "capsule"];

/// The closed per-vertex attribute-class vocabulary of the
/// secondary-motion census (CLOTHING S3: Fixed/Move selection).
pub const ATTRIBUTE_CLASSES: [&str; 2] = ["fixed", "move"];

/// The closed secondary-motion component-kind vocabulary.
pub const COMPONENT_KINDS: [&str; 3] = ["spring", "cloth", "chain"];

/// The closed per-line lip-sync asset-class vocabulary
/// (FACE-REACTION §2: the three shipped shapes, and no fourth).
pub const LIPSYNC_ASSET_CLASSES: [&str; 3] =
    ["baked_per_line", "runtime_viseme", "discrete_picture_id"];

/// A typed refusal from a companion validator: a stable
/// `TG-COMP-` code plus a human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionError {
    code: &'static str,
    message: String,
}

impl CompanionError {
    fn new(code: &'static str, message: impl Into<String>) -> CompanionError {
        CompanionError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for CompanionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for CompanionError {}

/// A clip-side refusal, carried into the companion
/// vocabulary: the companion check cannot proceed on an
/// invalid clip, and the clip's own typed refusal rides in
/// the message.
fn clip_refusal(error: ClipError) -> CompanionError {
    CompanionError::new("TG-COMP-CLIP-INVALID", error.to_string())
}

/// The result type every companion operation returns.
pub type CompanionResult<T> = Result<T, CompanionError>;

/// The canonical byte form of a companion document: the estate
/// canonical JSON writer, so a companion is byte-identical on
/// every target and round-trips through parse + re-serialise.
pub fn canonical_bytes(doc: &Value) -> String {
    to_d_json(doc)
}

fn prefix(error: CompanionError, context: &str) -> CompanionError {
    CompanionError::new(error.code, format!("{context}: {}", error.message))
}

fn parse_document(bytes: &[u8], what: &str) -> CompanionResult<Value> {
    if bytes.len() > INPUT_BYTES_MAX {
        return Err(CompanionError::new(
            "TG-COMP-TOO-LARGE",
            format!(
                "{what} is {} bytes, over the {INPUT_BYTES_MAX} byte limit",
                bytes.len()
            ),
        ));
    }
    serde_json::from_slice(bytes).map_err(|error| {
        CompanionError::new("TG-COMP-NOT-JSON", format!("{what} is not JSON: {error}"))
    })
}

fn root_object<'a>(
    doc: &'a Value,
    what: &str,
) -> CompanionResult<&'a serde_json::Map<String, Value>> {
    doc.as_object().ok_or_else(|| {
        CompanionError::new(
            "TG-COMP-NOT-OBJECT",
            format!("the {what} root is not an object"),
        )
    })
}

fn check_format(root: &serde_json::Map<String, Value>, expected: &str) -> CompanionResult<()> {
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == expected => Ok(()),
        Some(token) => Err(CompanionError::new(
            "TG-COMP-FORMAT",
            format!("format stamp is {token:?}, not {expected:?}"),
        )),
        None => Err(CompanionError::new(
            "TG-COMP-FORMAT",
            "the format field is missing or not a string",
        )),
    }
}

fn required_string(
    parent: &serde_json::Map<String, Value>,
    field: &str,
) -> CompanionResult<String> {
    match parent.get(field) {
        Some(Value::String(text)) => {
            if text.is_empty() {
                Err(CompanionError::new(
                    "TG-COMP-MISSING-FIELD",
                    format!("{field} is empty"),
                ))
            } else if text.len() > COMPANION_NAME_BYTES_MAX {
                Err(CompanionError::new(
                    "TG-COMP-FIELD-TOO-LONG",
                    format!(
                        "{field} is {} bytes, over the {COMPANION_NAME_BYTES_MAX} limit",
                        text.len()
                    ),
                ))
            } else {
                Ok(text.clone())
            }
        }
        Some(_) => Err(CompanionError::new(
            "TG-COMP-WRONG-TYPE",
            format!("{field} is not a string"),
        )),
        None => Err(CompanionError::new(
            "TG-COMP-MISSING-FIELD",
            format!("required field {field} is missing"),
        )),
    }
}

fn optional_string(
    parent: &serde_json::Map<String, Value>,
    field: &str,
) -> CompanionResult<Option<String>> {
    match parent.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => required_string(parent, field).map(Some),
    }
}

fn required_array<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
) -> CompanionResult<&'a Vec<Value>> {
    match parent.get(field) {
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(CompanionError::new(
            "TG-COMP-WRONG-TYPE",
            format!("{field} is not an array"),
        )),
        None => Err(CompanionError::new(
            "TG-COMP-MISSING-FIELD",
            format!("required field {field} is missing"),
        )),
    }
}

fn required_bool(parent: &serde_json::Map<String, Value>, field: &str) -> CompanionResult<bool> {
    match parent.get(field) {
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(CompanionError::new(
            "TG-COMP-WRONG-TYPE",
            format!("{field} is not a boolean"),
        )),
        None => Err(CompanionError::new(
            "TG-COMP-MISSING-FIELD",
            format!("required field {field} is missing"),
        )),
    }
}

/// A finite JSON number, read as f64. Companion documents carry
/// measured quantities (millimetres, drift) as numbers; a
/// non-number or a non-finite value refuses.
fn required_number(parent: &serde_json::Map<String, Value>, field: &str) -> CompanionResult<f64> {
    match parent.get(field) {
        Some(value) => match value.as_f64() {
            Some(number) if number.is_finite() => Ok(number),
            _ => Err(CompanionError::new(
                "TG-COMP-NUMBER",
                format!("{field} is not a finite number"),
            )),
        },
        None => Err(CompanionError::new(
            "TG-COMP-MISSING-FIELD",
            format!("required field {field} is missing"),
        )),
    }
}

fn required_nonnegative_number(
    parent: &serde_json::Map<String, Value>,
    field: &str,
) -> CompanionResult<f64> {
    let number = required_number(parent, field)?;
    if number < 0.0 {
        return Err(CompanionError::new(
            "TG-COMP-NUMBER",
            format!("{field} is {number}, below zero"),
        ));
    }
    Ok(number)
}

fn item_object<'a>(
    item: &'a Value,
    context: &str,
) -> CompanionResult<&'a serde_json::Map<String, Value>> {
    item.as_object().ok_or_else(|| {
        CompanionError::new("TG-COMP-WRONG-TYPE", format!("{context} is not an object"))
    })
}

fn is_lower_hex(text: &str, digits: usize) -> bool {
    text.len() == digits
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The names declared on a clip document's event track, in
/// track order (empty when the optional section is absent).
/// Companion cross-checks resolve event references against
/// this list; the caller validates the clip first.
fn clip_event_names(doc: &Value) -> Vec<String> {
    let mut names = Vec::new();
    if let Some(events) = doc.get("events").and_then(Value::as_array) {
        for event in events {
            if let Some(name) = event.get("name").and_then(Value::as_str) {
                if !names.iter().any(|known: &String| known == name) {
                    names.push(name.to_string());
                }
            }
        }
    }
    names
}

// ----------------------------------------------------------------
// GAP-03 — the segment manifest.

/// What a successful manifest validation established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestReport {
    /// The manifest's name.
    pub name: String,
    /// The clip name the manifest sequences.
    pub clip: String,
    /// Segment names, in chain order.
    pub segments: Vec<String>,
    /// How many segments declare a JumpTo.
    pub jumps: usize,
    /// How many segments are state carriers.
    pub state_carriers: usize,
}

/// Validates a segment manifest from its bytes.
pub fn validate_segment_manifest(bytes: &[u8]) -> CompanionResult<ManifestReport> {
    let doc = parse_document(bytes, "segment manifest")?;
    validate_segment_manifest_document(&doc)
}

/// Validates an already-parsed segment manifest.
///
/// Shape (FORMATS.md, `torogao-segment-manifest/1`): chain
/// order is the `segments` array order; each segment names its
/// clip, a loop mode from the closed [`LOOP_MODES`]
/// vocabulary, its state-carrier semantics, the clip event
/// names it synchronises on, and optionally a `jump_to` naming
/// another segment of the same manifest. A JumpTo to a segment
/// the manifest does not declare is refused by name — a chain
/// that jumps nowhere is an authoring error, not a runtime
/// surprise.
pub fn validate_segment_manifest_document(doc: &Value) -> CompanionResult<ManifestReport> {
    let root = root_object(doc, "segment manifest")?;
    check_format(root, SEGMENT_MANIFEST_FORMAT)?;
    let name = required_string(root, "name")?;
    let clip = required_string(root, "clip")?;

    let segments = required_array(root, "segments")?;
    if segments.is_empty() {
        return Err(CompanionError::new(
            "TG-SEGMAN-SEGMENTS-EMPTY",
            "the manifest declares no segments; a chain has at least one",
        ));
    }
    if segments.len() > COMPANION_SEGMENTS_MAX {
        return Err(CompanionError::new(
            "TG-SEGMAN-TOO-MANY-SEGMENTS",
            format!(
                "{} segments, over the {COMPANION_SEGMENTS_MAX} limit",
                segments.len()
            ),
        ));
    }

    // First pass: names, so JumpTo targets resolve against the
    // whole chain regardless of declaration order.
    let mut names: Vec<String> = Vec::with_capacity(segments.len());
    for (index, segment) in segments.iter().enumerate() {
        let context = format!("segment {index}");
        let segment = item_object(segment, &context)?;
        let segment_name =
            required_string(segment, "name").map_err(|error| prefix(error, &context))?;
        if names.contains(&segment_name) {
            return Err(CompanionError::new(
                "TG-SEGMAN-DUP-SEGMENT",
                format!("segment name {segment_name:?} is declared twice"),
            ));
        }
        names.push(segment_name);
    }

    if let Some(entry) = optional_string(root, "entry")? {
        if !names.contains(&entry) {
            return Err(CompanionError::new(
                "TG-SEGMAN-ENTRY",
                format!("entry names segment {entry:?}, which the manifest does not declare"),
            ));
        }
    }

    let mut jumps = 0usize;
    let mut state_carriers = 0usize;
    for (index, segment) in segments.iter().enumerate() {
        let context = format!("segment {index}");
        let segment = item_object(segment, &context)?;
        let segment_name =
            required_string(segment, "name").map_err(|error| prefix(error, &context))?;
        required_string(segment, "clip").map_err(|error| prefix(error, &context))?;
        let loop_mode =
            required_string(segment, "loop_mode").map_err(|error| prefix(error, &context))?;
        if !LOOP_MODES.contains(&loop_mode.as_str()) {
            return Err(CompanionError::new(
                "TG-SEGMAN-LOOP-MODE",
                format!(
                    "{context} ({segment_name:?}) loop_mode {loop_mode:?} is not one of {}",
                    LOOP_MODES.join(", ")
                ),
            ));
        }
        // State-carrier semantics (MOTION S-M1, the Spine
        // 0.0 s state animations): a state carrier declares a
        // state, it does not play time — so it cannot loop.
        let state_carrier = match segment.get("state_carrier") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => {
                return Err(CompanionError::new(
                    "TG-COMP-WRONG-TYPE",
                    format!("{context} state_carrier is not a boolean"),
                ));
            }
        };
        if state_carrier {
            state_carriers += 1;
            if loop_mode != "once" {
                return Err(CompanionError::new(
                    "TG-SEGMAN-STATE-CARRIER",
                    format!(
                        "{context} ({segment_name:?}) is a state carrier with loop_mode {loop_mode:?}; a state carrier plays no time and its loop mode is once"
                    ),
                ));
            }
        }
        if let Some(target) =
            optional_string(segment, "jump_to").map_err(|error| prefix(error, &context))?
        {
            jumps += 1;
            if !names.contains(&target) {
                return Err(CompanionError::new(
                    "TG-SEGMAN-JUMP-TARGET",
                    format!(
                        "{context} ({segment_name:?}) jumps to segment {target:?}, which the manifest does not declare"
                    ),
                ));
            }
        }
        if let Some(events) = segment.get("sync_events") {
            let events = events.as_array().ok_or_else(|| {
                CompanionError::new(
                    "TG-COMP-WRONG-TYPE",
                    format!("{context} sync_events is not an array"),
                )
            })?;
            for event in events {
                if event.as_str().is_none() {
                    return Err(CompanionError::new(
                        "TG-COMP-WRONG-TYPE",
                        format!("{context} sync_events carries a non-string entry"),
                    ));
                }
            }
        }
    }

    Ok(ManifestReport {
        name,
        clip,
        segments: names,
        jumps,
        state_carriers,
    })
}

/// Cross-checks a manifest against the clip it sequences:
/// every `sync_events` name a segment declares must exist on
/// the clip's event track (GAP-02). A name the clip does not
/// carry is refused by name — the manifest and the clip are
/// separate documents, and this link is where they meet.
pub fn check_manifest_against_clip(
    manifest: &Value,
    clip: &Value,
) -> CompanionResult<ManifestReport> {
    let report = validate_segment_manifest_document(manifest)?;
    validate_document(clip).map_err(clip_refusal)?;
    let known = clip_event_names(clip);
    let root = root_object(manifest, "segment manifest")?;
    let segments = required_array(root, "segments")?;
    for (index, segment) in segments.iter().enumerate() {
        let segment = item_object(segment, &format!("segment {index}"))?;
        if let Some(events) = segment.get("sync_events").and_then(Value::as_array) {
            for event in events {
                let event_name = event.as_str().expect("validated as strings above");
                if !known.iter().any(|known| known == event_name) {
                    return Err(CompanionError::new(
                        "TG-SEGMAN-SYNC-EVENT",
                        format!(
                            "segment {:?} syncs on event {event_name:?}, which the clip's event track does not declare",
                            report.segments[index]
                        ),
                    ));
                }
            }
        }
    }
    Ok(report)
}

// ----------------------------------------------------------------
// GAP-04 — the pin declaration record.

/// What a successful pin-record validation established.
#[derive(Debug, Clone, PartialEq)]
pub struct PinReport {
    /// The record's name.
    pub name: String,
    /// Anchor names, in document order.
    pub anchors: Vec<String>,
    /// The largest post-freeze drift over the anchors, in mm.
    pub max_drift_mm: f64,
    /// How many anchors ride over their gate under a waiver.
    pub waived: usize,
}

/// Validates a pin declaration record from its bytes.
pub fn validate_pin_declaration(bytes: &[u8]) -> CompanionResult<PinReport> {
    let doc = parse_document(bytes, "pin declaration record")?;
    validate_pin_declaration_document(&doc)
}

/// Validates an already-parsed pin declaration record
/// (MOTION S-M4): contact is declared as named pins solved at
/// authoring time — each anchor names its chain and host bone,
/// its bind error, and its post-freeze drift, all in
/// millimetres. An anchor whose drift exceeds the record's
/// declared `drift_gate_mm` refuses, unless the anchor carries
/// a named `waiver` — an over-gate drift is a decision someone
/// signs, never a silent pass.
pub fn validate_pin_declaration_document(doc: &Value) -> CompanionResult<PinReport> {
    let root = root_object(doc, "pin declaration record")?;
    check_format(root, PIN_DECLARATION_FORMAT)?;
    let name = required_string(root, "name")?;
    let gate = required_number(root, "drift_gate_mm")?;
    if gate <= 0.0 {
        return Err(CompanionError::new(
            "TG-PIN-GATE",
            format!("drift_gate_mm is {gate}; a gate is a positive number of millimetres"),
        ));
    }

    let anchors = required_array(root, "anchors")?;
    if anchors.is_empty() {
        return Err(CompanionError::new(
            "TG-PIN-ANCHORS-EMPTY",
            "the record declares no anchors; a pin record with no pins is not a record",
        ));
    }
    if anchors.len() > COMPANION_ANCHORS_MAX {
        return Err(CompanionError::new(
            "TG-PIN-TOO-MANY-ANCHORS",
            format!(
                "{} anchors, over the {COMPANION_ANCHORS_MAX} limit",
                anchors.len()
            ),
        ));
    }

    let mut names: Vec<String> = Vec::with_capacity(anchors.len());
    let mut max_drift_mm = 0.0f64;
    let mut waived = 0usize;
    for (index, anchor) in anchors.iter().enumerate() {
        let context = format!("anchor {index}");
        let anchor = item_object(anchor, &context)?;
        let anchor_name =
            required_string(anchor, "name").map_err(|error| prefix(error, &context))?;
        if names.contains(&anchor_name) {
            return Err(CompanionError::new(
                "TG-PIN-DUP-ANCHOR",
                format!("anchor name {anchor_name:?} is declared twice"),
            ));
        }
        names.push(anchor_name.clone());
        required_string(anchor, "chain").map_err(|error| prefix(error, &context))?;
        required_string(anchor, "host_bone").map_err(|error| prefix(error, &context))?;
        required_nonnegative_number(anchor, "bind_error_mm")
            .map_err(|error| prefix(error, &context))?;
        let drift = required_nonnegative_number(anchor, "drift_mm")
            .map_err(|error| prefix(error, &context))?;
        if drift > max_drift_mm {
            max_drift_mm = drift;
        }
        let waiver = optional_string(anchor, "waiver").map_err(|error| prefix(error, &context))?;
        if drift > gate {
            match waiver {
                Some(_) => waived += 1,
                None => {
                    return Err(CompanionError::new(
                        "TG-PIN-DRIFT-GATE",
                        format!(
                            "anchor {anchor_name:?} drift {drift} mm exceeds the declared gate {gate} mm and carries no waiver"
                        ),
                    ));
                }
            }
        }
    }

    Ok(PinReport {
        name,
        anchors: names,
        max_drift_mm,
        waived,
    })
}

// ----------------------------------------------------------------
// GAP-05 — the secondary-motion sidecar.

/// What a successful sidecar validation established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecondaryReport {
    /// The sidecar's name.
    pub name: String,
    /// Component count.
    pub components: usize,
    /// Collider count.
    pub colliders: usize,
    /// Total bones across all component chains.
    pub bones: usize,
}

/// Validates a secondary-motion sidecar from its bytes.
pub fn validate_secondary_sidecar(bytes: &[u8]) -> CompanionResult<SecondaryReport> {
    let doc = parse_document(bytes, "secondary-motion sidecar")?;
    validate_secondary_sidecar_document(&doc)
}

/// Validates an already-parsed secondary-motion sidecar
/// (MOTION S-M5, CLOTHING S3): secondary motion is a component
/// layer, never clip data, and its declaration is a parameter
/// census — components with bone chains, per-vertex attribute
/// classes and connection distances, plus the collider set.
/// A sidecar that claims simulation (`sim_claimed`) while
/// censusing zero components or zero colliders is refused by
/// name: the claim and the census contradict each other.
pub fn validate_secondary_sidecar_document(doc: &Value) -> CompanionResult<SecondaryReport> {
    let root = root_object(doc, "secondary-motion sidecar")?;
    check_format(root, SECONDARY_MOTION_FORMAT)?;
    let name = required_string(root, "name")?;
    required_string(root, "solver")?;
    let sim_claimed = required_bool(root, "sim_claimed")?;

    let components = required_array(root, "components")?;
    if components.len() > COMPANION_COMPONENTS_MAX {
        return Err(CompanionError::new(
            "TG-SECONDARY-TOO-MANY-COMPONENTS",
            format!(
                "{} components, over the {COMPANION_COMPONENTS_MAX} limit",
                components.len()
            ),
        ));
    }
    let colliders = required_array(root, "colliders")?;
    if colliders.len() > COMPANION_COLLIDERS_MAX {
        return Err(CompanionError::new(
            "TG-SECONDARY-TOO-MANY-COLLIDERS",
            format!(
                "{} colliders, over the {COMPANION_COLLIDERS_MAX} limit",
                colliders.len()
            ),
        ));
    }
    if sim_claimed && components.is_empty() {
        return Err(CompanionError::new(
            "TG-SECONDARY-EMPTY-SIM",
            format!(
                "sidecar {name:?} claims simulation but censuses zero components; a sim claim with no components is refused"
            ),
        ));
    }
    if sim_claimed && colliders.is_empty() {
        return Err(CompanionError::new(
            "TG-SECONDARY-EMPTY-SIM",
            format!(
                "sidecar {name:?} claims simulation but censuses zero colliders; a sim claim with no colliders is refused"
            ),
        ));
    }

    let mut component_names: Vec<String> = Vec::with_capacity(components.len());
    let mut bones = 0usize;
    for (index, component) in components.iter().enumerate() {
        let context = format!("component {index}");
        let component = item_object(component, &context)?;
        let component_name =
            required_string(component, "name").map_err(|error| prefix(error, &context))?;
        if component_names.contains(&component_name) {
            return Err(CompanionError::new(
                "TG-SECONDARY-DUP-COMPONENT",
                format!("component name {component_name:?} is declared twice"),
            ));
        }
        component_names.push(component_name);
        let kind = required_string(component, "kind").map_err(|error| prefix(error, &context))?;
        if !COMPONENT_KINDS.contains(&kind.as_str()) {
            return Err(CompanionError::new(
                "TG-SECONDARY-KIND",
                format!(
                    "{context} kind {kind:?} is not one of {}",
                    COMPONENT_KINDS.join(", ")
                ),
            ));
        }
        required_string(component, "root_bone").map_err(|error| prefix(error, &context))?;
        let chain =
            required_array(component, "bone_chain").map_err(|error| prefix(error, &context))?;
        if chain.is_empty() {
            return Err(CompanionError::new(
                "TG-SECONDARY-CHAIN-EMPTY",
                format!("{context} bone_chain is empty; a component rides at least one bone"),
            ));
        }
        if chain.len() > COMPANION_BONES_PER_CHAIN_MAX {
            return Err(CompanionError::new(
                "TG-SECONDARY-CHAIN-TOO-LONG",
                format!(
                    "{context} bone_chain carries {} bones, over the {COMPANION_BONES_PER_CHAIN_MAX} limit",
                    chain.len()
                ),
            ));
        }
        for bone in chain {
            if bone.as_str().is_none() {
                return Err(CompanionError::new(
                    "TG-COMP-WRONG-TYPE",
                    format!("{context} bone_chain carries a non-string entry"),
                ));
            }
        }
        bones += chain.len();
        let classes = required_array(component, "attribute_classes")
            .map_err(|error| prefix(error, &context))?;
        if classes.is_empty() {
            return Err(CompanionError::new(
                "TG-SECONDARY-ATTRIBUTES-EMPTY",
                format!(
                    "{context} declares no attribute classes; the census names a class per component"
                ),
            ));
        }
        for class in classes {
            match class.as_str() {
                Some(class) if ATTRIBUTE_CLASSES.contains(&class) => {}
                _ => {
                    return Err(CompanionError::new(
                        "TG-SECONDARY-ATTRIBUTE-CLASS",
                        format!(
                            "{context} attribute class {class:?} is not one of {}",
                            ATTRIBUTE_CLASSES.join(", ")
                        ),
                    ));
                }
            }
        }
        // Connection distances join consecutive bones of the
        // chain: a chain of n bones has exactly n-1 connections.
        let distances = required_array(component, "connection_distances_mm")
            .map_err(|error| prefix(error, &context))?;
        if distances.len() + 1 != chain.len() {
            return Err(CompanionError::new(
                "TG-SECONDARY-CONNECTION-COUNT",
                format!(
                    "{context} carries {} connection distances for a {}-bone chain; a chain of n bones has exactly n-1 connections",
                    distances.len(),
                    chain.len()
                ),
            ));
        }
        for distance in distances {
            match distance.as_f64() {
                Some(value) if value.is_finite() && value >= 0.0 => {}
                _ => {
                    return Err(CompanionError::new(
                        "TG-COMP-NUMBER",
                        format!(
                            "{context} connection distance {distance} is not a finite, non-negative number"
                        ),
                    ));
                }
            }
        }
    }

    let mut collider_names: Vec<String> = Vec::with_capacity(colliders.len());
    for (index, collider) in colliders.iter().enumerate() {
        let context = format!("collider {index}");
        let collider = item_object(collider, &context)?;
        let collider_name =
            required_string(collider, "name").map_err(|error| prefix(error, &context))?;
        if collider_names.contains(&collider_name) {
            return Err(CompanionError::new(
                "TG-SECONDARY-DUP-COLLIDER",
                format!("collider name {collider_name:?} is declared twice"),
            ));
        }
        collider_names.push(collider_name);
        let shape = required_string(collider, "shape").map_err(|error| prefix(error, &context))?;
        if !COLLIDER_SHAPES.contains(&shape.as_str()) {
            return Err(CompanionError::new(
                "TG-SECONDARY-COLLIDER-SHAPE",
                format!(
                    "{context} shape {shape:?} is not one of {}",
                    COLLIDER_SHAPES.join(", ")
                ),
            ));
        }
        required_string(collider, "bone").map_err(|error| prefix(error, &context))?;
        let radius =
            required_number(collider, "radius_mm").map_err(|error| prefix(error, &context))?;
        if radius <= 0.0 {
            return Err(CompanionError::new(
                "TG-COMP-NUMBER",
                format!("{context} radius_mm is {radius}; a collider radius is positive"),
            ));
        }
    }

    Ok(SecondaryReport {
        name,
        components: components.len(),
        colliders: colliders.len(),
        bones,
    })
}

// ----------------------------------------------------------------
// GAP-06 — the facestate-lipsync binding.

/// What a successful binding validation established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LipsyncReport {
    /// The binding's name.
    pub name: String,
    /// Line ids, in document order.
    pub lines: Vec<String>,
}

/// Validates a facestate-lipsync binding from its bytes.
pub fn validate_lipsync_binding(bytes: &[u8]) -> CompanionResult<LipsyncReport> {
    let doc = parse_document(bytes, "facestate-lipsync binding")?;
    validate_lipsync_binding_document(&doc)
}

/// Validates an already-parsed facestate-lipsync binding
/// (GAP-06, FACE-REACTION STD-F3): lip-sync ships as per-line
/// assets consumed by a dumb player; this binding is the index
/// — one row per line, keyed by line id, naming the line's
/// asset class and the clip event that is its sync point. The
/// binding is a spec surface only; resolving a line to its
/// event is a lookup here, and playing it is another lane's
/// work.
pub fn validate_lipsync_binding_document(doc: &Value) -> CompanionResult<LipsyncReport> {
    let root = root_object(doc, "facestate-lipsync binding")?;
    check_format(root, LIPSYNC_BINDING_FORMAT)?;
    let name = required_string(root, "name")?;

    let lines = required_array(root, "lines")?;
    if lines.is_empty() {
        return Err(CompanionError::new(
            "TG-LIPSYNC-LINES-EMPTY",
            "the binding indexes no lines; an empty index binds nothing",
        ));
    }
    if lines.len() > COMPANION_LINES_MAX {
        return Err(CompanionError::new(
            "TG-LIPSYNC-TOO-MANY-LINES",
            format!(
                "{} lines, over the {COMPANION_LINES_MAX} limit",
                lines.len()
            ),
        ));
    }

    let mut ids: Vec<String> = Vec::with_capacity(lines.len());
    for (index, line) in lines.iter().enumerate() {
        let context = format!("line {index}");
        let line = item_object(line, &context)?;
        let line_id = required_string(line, "line_id").map_err(|error| prefix(error, &context))?;
        if ids.contains(&line_id) {
            return Err(CompanionError::new(
                "TG-LIPSYNC-DUP-LINE",
                format!("line id {line_id:?} is bound twice; a line id indexes exactly one asset"),
            ));
        }
        ids.push(line_id);
        let asset_class =
            required_string(line, "asset_class").map_err(|error| prefix(error, &context))?;
        if !LIPSYNC_ASSET_CLASSES.contains(&asset_class.as_str()) {
            return Err(CompanionError::new(
                "TG-LIPSYNC-ASSET-CLASS",
                format!(
                    "{context} asset_class {asset_class:?} is not one of {}",
                    LIPSYNC_ASSET_CLASSES.join(", ")
                ),
            ));
        }
        required_string(line, "asset_id").map_err(|error| prefix(error, &context))?;
        if let Some(hash) = line.get("asset_sha256") {
            match hash.as_str() {
                Some(text) if is_lower_hex(text, 64) => {}
                _ => {
                    return Err(CompanionError::new(
                        "TG-LIPSYNC-ASSET-HASH",
                        format!("{context} asset_sha256 is not a 64-digit lowercase hex digest"),
                    ));
                }
            }
        }
        required_string(line, "sync_event").map_err(|error| prefix(error, &context))?;
    }

    Ok(LipsyncReport { name, lines: ids })
}

/// Resolves a binding against the clip it plays with: every
/// line's `sync_event` must name an event on the clip's event
/// track. Returns the index as `(line_id, sync_event)` pairs
/// in document order. A line whose sync point the clip does
/// not declare is refused by name — the dumb player of STD-F3
/// never has to guess where a line starts.
pub fn resolve_lipsync_lines(
    binding: &Value,
    clip: &Value,
) -> CompanionResult<Vec<(String, String)>> {
    let report = validate_lipsync_binding_document(binding)?;
    validate_document(clip).map_err(clip_refusal)?;
    let known = clip_event_names(clip);
    let root = root_object(binding, "facestate-lipsync binding")?;
    let lines = required_array(root, "lines")?;
    let mut resolved = Vec::with_capacity(lines.len());
    for (index, line) in lines.iter().enumerate() {
        let line = item_object(line, &format!("line {index}"))?;
        let sync_event = required_string(line, "sync_event")?;
        if !known.iter().any(|known| known == &sync_event) {
            return Err(CompanionError::new(
                "TG-LIPSYNC-SYNC-EVENT",
                format!(
                    "line {:?} syncs on event {sync_event:?}, which the clip's event track does not declare",
                    report.lines[index]
                ),
            ));
        }
        resolved.push((report.lines[index].clone(), sync_event));
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Value {
        serde_json::json!({
            "format": SEGMENT_MANIFEST_FORMAT,
            "name": "trial-chain",
            "clip": "trial-segment-chain",
            "segments": [
                {"name": "Intro", "clip": "trial-segment-chain", "loop_mode": "once"},
                {"name": "Loop", "clip": "trial-segment-chain", "loop_mode": "loop", "jump_to": "Outro"},
                {"name": "Outro", "clip": "trial-segment-chain", "loop_mode": "once"}
            ]
        })
    }

    #[test]
    fn manifest_validates_and_counts_jumps() {
        let report = validate_segment_manifest_document(&manifest()).expect("manifest validates");
        assert_eq!(report.segments.len(), 3);
        assert_eq!(report.jumps, 1);
    }

    #[test]
    fn manifest_refuses_a_jump_to_a_missing_segment_by_name() {
        let mut doc = manifest();
        doc["segments"][1]["jump_to"] = Value::String("Missing".to_string());
        let error = validate_segment_manifest_document(&doc).expect_err("jump must refuse");
        assert_eq!(error.code(), "TG-SEGMAN-JUMP-TARGET");
        assert!(error.message().contains("Missing"));
    }

    #[test]
    fn pin_record_refuses_drift_over_gate_without_a_waiver() {
        let doc = serde_json::json!({
            "format": PIN_DECLARATION_FORMAT,
            "name": "trial-pins",
            "drift_gate_mm": 2.0,
            "anchors": [{
                "name": "hand-pin", "chain": "arm_r", "host_bone": "Spine2",
                "bind_error_mm": 0.0, "drift_mm": 612.94
            }]
        });
        let error = validate_pin_declaration_document(&doc).expect_err("drift must refuse");
        assert_eq!(error.code(), "TG-PIN-DRIFT-GATE");
        assert!(error.message().contains("hand-pin"));
    }

    #[test]
    fn sidecar_refuses_a_sim_claim_with_zero_colliders() {
        let doc = serde_json::json!({
            "format": SECONDARY_MOTION_FORMAT,
            "name": "trial-secondary",
            "solver": "spring_bone",
            "sim_claimed": true,
            "components": [{
                "name": "hair", "kind": "spring", "root_bone": "Head",
                "bone_chain": ["HairA", "HairB"],
                "attribute_classes": ["move"],
                "connection_distances_mm": [42.0]
            }],
            "colliders": []
        });
        let error = validate_secondary_sidecar_document(&doc).expect_err("sim must refuse");
        assert_eq!(error.code(), "TG-SECONDARY-EMPTY-SIM");
        assert!(error.message().contains("trial-secondary"));
    }
}
