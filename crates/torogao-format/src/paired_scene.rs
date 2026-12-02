//! The `torogao-paired-scene/1` validator and freeze pipeline
//! (animation quality-gap programme, Lane GA, G-A items A1+A2;
//! the format's specification of record is this crate's
//! `FORMATS.md`).
//!
//! A paired scene is the multi-rig extension the motion-clip
//! format never had: `torogao-motion-clip/2` names exactly one
//! rig in its `rig` field and carries no notion of a second
//! body. A paired scene names two or more rig *instances*,
//! embeds each instance's own frozen `/2` clip, places each
//! instance in scene space, and carries a **contact sheet**:
//! named contact pairs between joints of two instances, each
//! with an integer-frame interval, a target separation band,
//! and a stiffness class (`locked` / `resting` / `sliding`).
//!
//! The freeze discipline is the clip discipline, unchanged:
//! the canonical form is this crate's canonical JSON writer
//! over the document with the freeze block removed, and the
//! freeze hash is the lowercase hex SHA-256 of those bytes
//! (the same `canonical_bytes` / `freeze_hash` the clip format
//! uses — a scene freeze and a clip freeze are the same act).
//! At scene freeze, every embedded clip is frozen first, by
//! the clip pipeline itself, so a frozen scene contains only
//! frozen clips.
//!
//! A contact may carry a **waiver** — a named reason recorded
//! as data. The validator counts waivers in its report; the
//! contact census (A2, `tools/contact_census.py`) is the
//! surface that refuses to call a scene green while a contact
//! is red and unwaived. Waivers never live in prose.
//!
//! Checks run in specification order and stop at the first
//! failure. Invalid input is a typed [`SceneError`], never a
//! repair.

use std::collections::BTreeSet;
use std::fmt;

use serde_json::Value;

use crate::limits::{
    CLIP_NAME_BYTES_MAX, CLIP_OP_LOG_MAX, SCENE_CONTACTS_MAX, SCENE_INSTANCES_MAX,
    SCENE_JOINT_BYTES_MAX, SCENE_WAIVER_BYTES_MAX,
};
use crate::motion_clip::{freeze_document as freeze_clip_document, freeze_hash, validate_document};

/// The format stamp. This constant is the one match site for
/// the token; every comparison goes through it.
pub const PAIRED_SCENE_FORMAT: &str = "torogao-paired-scene/1";

/// The closed list of contact stiffness classes, in the order
/// the specification names them.
pub const CONTACT_STIFFNESS: [&str; 3] = ["locked", "resting", "sliding"];

/// The closed list of op-log actors (the clip format's list).
pub const SCENE_ACTORS: [&str; 3] = ["human", "converter", "agent"];

/// A typed refusal from the paired-scene validator: a stable
/// `TG-SCENE-` code plus a human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneError {
    code: String,
    message: String,
}

impl SceneError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> SceneError {
        SceneError {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `TG-SCENE-RIG-MISMATCH`).
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SceneError {}

/// The result type every paired-scene operation returns.
pub type SceneResult<T> = Result<T, SceneError>;

/// What a successful validation established about the scene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneReport {
    /// The scene's name.
    pub name: String,
    /// Instance ids, in document order.
    pub instances: Vec<String>,
    /// Contact names, in document order.
    pub contacts: Vec<String>,
    /// How many contacts carry an explicit waiver.
    pub waivers: usize,
    /// The freeze hash, when the document is frozen.
    pub freeze_sha256: Option<String>,
}

fn err<T>(code: &str, message: impl Into<String>) -> SceneResult<T> {
    Err(SceneError::new(code, message))
}

fn as_object<'a>(
    value: &'a Value,
    code: &str,
    what: &str,
) -> SceneResult<&'a serde_json::Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| SceneError::new(code, format!("{what} is not an object")))
}

fn required_string(
    object: &serde_json::Map<String, Value>,
    field: &str,
    max_bytes: usize,
    code: &str,
    what: &str,
) -> SceneResult<String> {
    match object.get(field).and_then(Value::as_str) {
        Some(text) if !text.is_empty() && text.len() <= max_bytes => Ok(text.to_string()),
        Some(_) => err(
            code,
            format!("{what} field {field} is empty or over {max_bytes} bytes"),
        ),
        None => err(code, format!("{what} is missing string field {field}")),
    }
}

fn is_hex64(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// An integer frame or range bound. A JSON float — even an
/// integral one — is refused: time is integer frames.
fn required_int(
    object: &serde_json::Map<String, Value>,
    field: &str,
    code: &str,
    what: &str,
) -> SceneResult<i64> {
    match object.get(field) {
        Some(value) => value.as_i64().ok_or_else(|| {
            SceneError::new(code, format!("{what} field {field} is not an integer"))
        }),
        None => err(code, format!("{what} is missing integer field {field}")),
    }
}

fn required_f64(
    object: &serde_json::Map<String, Value>,
    field: &str,
    code: &str,
    what: &str,
) -> SceneResult<f64> {
    match object.get(field).and_then(Value::as_f64) {
        Some(v) if v.is_finite() => Ok(v),
        _ => err(code, format!("{what} field {field} is not a finite number")),
    }
}

fn vec_of_f64(value: &Value, len: usize, code: &str, what: &str) -> SceneResult<Vec<f64>> {
    let items = value
        .as_array()
        .ok_or_else(|| SceneError::new(code, format!("{what} is not an array")))?;
    if items.len() != len {
        return err(
            code,
            format!("{what} has {} components, expected {len}", items.len()),
        );
    }
    let mut out = Vec::with_capacity(len);
    for item in items {
        match item.as_f64() {
            Some(v) if v.is_finite() => out.push(v),
            _ => return err(code, format!("{what} carries a non-finite component")),
        }
    }
    Ok(out)
}

/// Validates a paired-scene document from its bytes. A
/// document carrying a freeze block is held to the frozen
/// rules (embedded clips frozen, hash reproduces); one
/// without, to the working rules.
pub fn validate_scene(bytes: &[u8]) -> SceneResult<SceneReport> {
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        SceneError::new(
            "TG-SCENE-NOT-JSON",
            format!("document is not JSON: {error}"),
        )
    })?;
    validate_scene_document(&doc)
}

/// Validates an already-parsed paired-scene document.
pub fn validate_scene_document(doc: &Value) -> SceneResult<SceneReport> {
    let root = as_object(doc, "TG-SCENE-NOT-OBJECT", "the document root")?;
    let frozen = root.contains_key("freeze");

    // The format stamp: the one match site.
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == PAIRED_SCENE_FORMAT => {}
        Some(token) => {
            return err(
                "TG-SCENE-FORMAT",
                format!("format stamp is {token:?}, expected {PAIRED_SCENE_FORMAT}"),
            );
        }
        None => return err("TG-SCENE-FORMAT", "document carries no format stamp"),
    }

    let name = required_string(root, "name", CLIP_NAME_BYTES_MAX, "TG-SCENE-NAME", "scene")?;

    // Declared rate: a rational of positive integers.
    let rate = as_object(
        root.get("rate")
            .ok_or_else(|| SceneError::new("TG-SCENE-RATE", "scene is missing its rate"))?,
        "TG-SCENE-RATE",
        "scene rate",
    )?;
    let rate_num = required_int(rate, "num", "TG-SCENE-RATE", "scene rate")?;
    let rate_den = required_int(rate, "den", "TG-SCENE-RATE", "scene rate")?;
    if rate_num <= 0 || rate_den <= 0 {
        return err("TG-SCENE-RATE", "scene rate must be a positive rational");
    }

    // Frame range: integer frames, start <= end.
    let range = as_object(
        root.get("range")
            .ok_or_else(|| SceneError::new("TG-SCENE-RANGE", "scene is missing its range"))?,
        "TG-SCENE-RANGE",
        "scene range",
    )?;
    let range_start = required_int(range, "start", "TG-SCENE-RANGE", "scene range")?;
    let range_end = required_int(range, "end", "TG-SCENE-RANGE", "scene range")?;
    if range_start < 0 || range_end < range_start {
        return err(
            "TG-SCENE-RANGE",
            "scene range must satisfy 0 <= start <= end",
        );
    }

    // Instances: two or more rig instances, each embedding
    // its own motion-clip/2 document.
    let instances = root
        .get("instances")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            SceneError::new("TG-SCENE-INSTANCES", "scene is missing its instances array")
        })?;
    if instances.len() < 2 || instances.len() > SCENE_INSTANCES_MAX {
        return err(
            "TG-SCENE-INSTANCES",
            format!(
                "scene names {} instances; a paired scene names 2..={SCENE_INSTANCES_MAX}",
                instances.len()
            ),
        );
    }
    let mut ids: BTreeSet<String> = BTreeSet::new();
    let mut instance_ids: Vec<String> = Vec::new();
    for (index, instance) in instances.iter().enumerate() {
        let what = format!("instance {index}");
        let object = as_object(instance, "TG-SCENE-INSTANCE", &what)?;
        let id = required_string(object, "id", 32, "TG-SCENE-INSTANCE-ID", &what)?;
        if !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        {
            return err(
                "TG-SCENE-INSTANCE-ID",
                format!("instance id {id:?} is not a lowercase slug"),
            );
        }
        if !ids.insert(id.clone()) {
            return err(
                "TG-SCENE-INSTANCE-ID",
                format!("instance id {id:?} is named twice"),
            );
        }
        let rig = required_string(object, "rig", 64, "TG-SCENE-RIG", &what)?;
        if !is_hex64(&rig) {
            return err(
                "TG-SCENE-RIG",
                format!("{what} rig identity is not a lowercase hex SHA-256"),
            );
        }
        let artefact = required_string(object, "artefact_sha256", 64, "TG-SCENE-ARTEFACT", &what)?;
        if !is_hex64(&artefact) {
            return err(
                "TG-SCENE-ARTEFACT",
                format!("{what} artefact_sha256 is not a lowercase hex SHA-256"),
            );
        }
        // Placement in scene space (glTF axes, metres).
        let placement = as_object(
            object.get("placement").ok_or_else(|| {
                SceneError::new(
                    "TG-SCENE-PLACEMENT",
                    format!("{what} is missing its placement"),
                )
            })?,
            "TG-SCENE-PLACEMENT",
            "instance placement",
        )?;
        let translation = placement.get("translation").ok_or_else(|| {
            SceneError::new(
                "TG-SCENE-PLACEMENT",
                format!("{what} placement is missing translation"),
            )
        })?;
        vec_of_f64(
            translation,
            3,
            "TG-SCENE-PLACEMENT",
            "instance placement translation",
        )?;
        let rotation = placement.get("rotation").ok_or_else(|| {
            SceneError::new(
                "TG-SCENE-PLACEMENT",
                format!("{what} placement is missing rotation"),
            )
        })?;
        let quat = vec_of_f64(
            rotation,
            4,
            "TG-SCENE-PLACEMENT",
            "instance placement rotation",
        )?;
        let norm = quat.iter().map(|c| c * c).sum::<f64>().sqrt();
        if norm < 1e-6 {
            return err(
                "TG-SCENE-PLACEMENT",
                format!("{what} placement rotation is the zero quaternion"),
            );
        }
        // The embedded clip: a full motion-clip/2 document,
        // validated by the clip pipeline itself.
        let clip = object
            .get("clip")
            .ok_or_else(|| SceneError::new("TG-SCENE-CLIP", format!("{what} embeds no clip")))?;
        let report = validate_document(clip).map_err(|clip_error| {
            SceneError::new(
                "TG-SCENE-CLIP",
                format!(
                    "{what} clip refuses: {}: {}",
                    clip_error.code(),
                    clip_error.message()
                ),
            )
        })?;
        if report.rig != rig {
            return err(
                "TG-SCENE-RIG-MISMATCH",
                format!(
                    "{what} names rig {rig} but its clip was authored against {}",
                    report.rig
                ),
            );
        }
        if report.rate_num != rate_num as u64 || report.rate_den != rate_den as u64 {
            return err(
                "TG-SCENE-RATE-MISMATCH",
                format!("{what} clip rate differs from the scene rate"),
            );
        }
        if report.range_start < range_start || report.range_end > range_end {
            return err(
                "TG-SCENE-CLIP-RANGE",
                format!("{what} clip range escapes the scene range"),
            );
        }
        if frozen && clip.get("freeze").is_none() {
            return err(
                "TG-SCENE-CLIP-NOT-FROZEN",
                format!("{what} clip is not frozen in a frozen scene"),
            );
        }
        instance_ids.push(id);
    }

    // The contact sheet.
    let sheet = root
        .get("contact_sheet")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            SceneError::new(
                "TG-SCENE-CONTACTS",
                "scene is missing its contact_sheet array",
            )
        })?;
    if sheet.is_empty() || sheet.len() > SCENE_CONTACTS_MAX {
        return err(
            "TG-SCENE-CONTACTS",
            format!(
                "contact sheet names {} contacts; a paired scene names 1..={SCENE_CONTACTS_MAX}",
                sheet.len()
            ),
        );
    }
    let mut contact_names: BTreeSet<String> = BTreeSet::new();
    let mut contacts: Vec<String> = Vec::new();
    let mut waivers = 0usize;
    for (index, contact) in sheet.iter().enumerate() {
        let what = format!("contact {index}");
        let object = as_object(contact, "TG-SCENE-CONTACT", &what)?;
        let cname = required_string(
            object,
            "name",
            CLIP_NAME_BYTES_MAX,
            "TG-SCENE-CONTACT-NAME",
            &what,
        )?;
        if !contact_names.insert(cname.clone()) {
            return err(
                "TG-SCENE-CONTACT-NAME",
                format!("contact name {cname:?} is named twice"),
            );
        }
        for side in ["a", "b"] {
            let endpoint = as_object(
                object.get(side).ok_or_else(|| {
                    SceneError::new(
                        "TG-SCENE-CONTACT-ENDPOINT",
                        format!("{what} is missing endpoint {side}"),
                    )
                })?,
                "TG-SCENE-CONTACT-ENDPOINT",
                "contact endpoint",
            )?;
            let instance =
                required_string(endpoint, "instance", 32, "TG-SCENE-CONTACT-ENDPOINT", &what)?;
            if !ids.contains(&instance) {
                return err(
                    "TG-SCENE-CONTACT-ENDPOINT",
                    format!("{what} endpoint {side} names unknown instance {instance:?}"),
                );
            }
            required_string(
                endpoint,
                "joint",
                SCENE_JOINT_BYTES_MAX,
                "TG-SCENE-CONTACT-ENDPOINT",
                &what,
            )?;
            let radius = required_f64(endpoint, "radius_m", "TG-SCENE-CONTACT-ENDPOINT", &what)?;
            if !(0.0..=0.5).contains(&radius) {
                return err(
                    "TG-SCENE-CONTACT-ENDPOINT",
                    format!("{what} endpoint {side} radius_m {radius} is outside 0..=0.5"),
                );
            }
        }
        let frames = as_object(
            object.get("frames").ok_or_else(|| {
                SceneError::new(
                    "TG-SCENE-CONTACT-FRAMES",
                    format!("{what} is missing its frames"),
                )
            })?,
            "TG-SCENE-CONTACT-FRAMES",
            "contact frames",
        )?;
        let f_start = required_int(frames, "start", "TG-SCENE-CONTACT-FRAMES", &what)?;
        let f_end = required_int(frames, "end", "TG-SCENE-CONTACT-FRAMES", &what)?;
        if f_start < range_start || f_end > range_end || f_end < f_start {
            return err(
                "TG-SCENE-CONTACT-FRAMES",
                format!("{what} frames escape the scene range or are inverted"),
            );
        }
        let band = as_object(
            object.get("band_m").ok_or_else(|| {
                SceneError::new(
                    "TG-SCENE-CONTACT-BAND",
                    format!("{what} is missing its band_m"),
                )
            })?,
            "TG-SCENE-CONTACT-BAND",
            "contact band",
        )?;
        let band_min = required_f64(band, "min", "TG-SCENE-CONTACT-BAND", &what)?;
        let band_max = required_f64(band, "max", "TG-SCENE-CONTACT-BAND", &what)?;
        if band_min < 0.0 || band_max < band_min || band_max > 2.0 {
            return err(
                "TG-SCENE-CONTACT-BAND",
                format!("{what} band must satisfy 0 <= min <= max <= 2 metres"),
            );
        }
        let stiffness =
            required_string(object, "stiffness", 16, "TG-SCENE-CONTACT-STIFFNESS", &what)?;
        if !CONTACT_STIFFNESS.contains(&stiffness.as_str()) {
            return err(
                "TG-SCENE-CONTACT-STIFFNESS",
                format!("{what} stiffness {stiffness:?} is not one of locked/resting/sliding"),
            );
        }
        // A locked contact may not carry a wide band: locked
        // means the surfaces hold, and the band is the hold's
        // tolerance. (Specification rule, FORMATS.md.)
        if stiffness == "locked" && band_max > 0.10 {
            return err(
                "TG-SCENE-CONTACT-STIFFNESS",
                format!(
                    "{what} is locked but its band max {band_max} exceeds the locked ceiling 0.10"
                ),
            );
        }
        match object.get("waiver") {
            None | Some(Value::Null) => {}
            Some(waiver) => {
                let waiver = as_object(waiver, "TG-SCENE-WAIVER", "contact waiver")?;
                required_string(
                    waiver,
                    "reason",
                    SCENE_WAIVER_BYTES_MAX,
                    "TG-SCENE-WAIVER",
                    &what,
                )?;
                waivers += 1;
            }
        }
        contacts.push(cname);
    }

    // The op log: the clip format's shape.
    let op_log = root
        .get("op_log")
        .and_then(Value::as_array)
        .ok_or_else(|| SceneError::new("TG-SCENE-OP-LOG", "scene is missing its op_log array"))?;
    if op_log.is_empty() || op_log.len() > CLIP_OP_LOG_MAX {
        return err(
            "TG-SCENE-OP-LOG",
            "scene op_log must carry 1..=100000 entries",
        );
    }
    for (index, entry) in op_log.iter().enumerate() {
        let what = format!("op_log entry {index}");
        let object = as_object(entry, "TG-SCENE-OP-LOG", &what)?;
        let seq = required_int(object, "seq", "TG-SCENE-OP-LOG", &what)?;
        if seq != index as i64 {
            return err(
                "TG-SCENE-OP-LOG",
                format!("{what} seq is {seq}, expected {index}"),
            );
        }
        let actor = required_string(object, "actor", 16, "TG-SCENE-OP-LOG", &what)?;
        if !SCENE_ACTORS.contains(&actor.as_str()) {
            return err(
                "TG-SCENE-OP-LOG",
                format!("{what} actor {actor:?} is not human/converter/agent"),
            );
        }
        required_string(
            object,
            "session",
            CLIP_NAME_BYTES_MAX,
            "TG-SCENE-OP-LOG",
            &what,
        )?;
        required_string(object, "op", 256, "TG-SCENE-OP-LOG", &what)?;
    }

    // The freeze block, when present, must reproduce.
    let mut freeze_sha256 = None;
    if let Some(freeze) = root.get("freeze") {
        let freeze = as_object(freeze, "TG-SCENE-FREEZE", "the freeze block")?;
        let sha = required_string(freeze, "sha256", 64, "TG-SCENE-FREEZE", "the freeze block")?;
        required_string(
            freeze,
            "compiler",
            CLIP_NAME_BYTES_MAX,
            "TG-SCENE-FREEZE",
            "the freeze block",
        )?;
        required_string(
            freeze,
            "band",
            CLIP_NAME_BYTES_MAX,
            "TG-SCENE-FREEZE",
            "the freeze block",
        )?;
        let actual = freeze_hash(doc);
        if sha != actual {
            return err(
                "TG-SCENE-FREEZE-MISMATCH",
                format!("freeze block claims {sha} but the document hashes to {actual}"),
            );
        }
        freeze_sha256 = Some(sha);
    }

    Ok(SceneReport {
        name,
        instances: instance_ids,
        contacts,
        waivers,
        freeze_sha256,
    })
}

/// Freezes a working paired-scene document: every embedded
/// clip is frozen by the clip pipeline (a clip that already
/// carries a freeze block is kept, after validation), each
/// instance placement rotation is renormalised to unit norm,
/// and the scene freeze block is inserted over the canonical
/// form. Returns the frozen document.
pub fn freeze_scene_document(doc: &Value, compiler: &str, band: &str) -> SceneResult<Value> {
    // Working rules first: a document that does not validate
    // does not freeze.
    validate_scene_document(doc)?;
    let mut frozen_doc = doc.clone();
    let root = frozen_doc.as_object_mut().ok_or_else(|| {
        SceneError::new("TG-SCENE-NOT-OBJECT", "the document root is not an object")
    })?;
    if root.contains_key("freeze") {
        return err(
            "TG-SCENE-ALREADY-FROZEN",
            "document already carries a freeze block; thaw it to re-freeze",
        );
    }
    let instances = root
        .get_mut("instances")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| {
            SceneError::new("TG-SCENE-INSTANCES", "scene is missing its instances array")
        })?;
    for instance in instances.iter_mut() {
        let object = instance
            .as_object_mut()
            .ok_or_else(|| SceneError::new("TG-SCENE-INSTANCE", "an instance is not an object"))?;
        // Renormalise the placement rotation.
        if let Some(placement) = object.get_mut("placement").and_then(Value::as_object_mut) {
            if let Some(rotation) = placement.get_mut("rotation").and_then(Value::as_array_mut) {
                let norm = rotation
                    .iter()
                    .filter_map(Value::as_f64)
                    .map(|c| c * c)
                    .sum::<f64>()
                    .sqrt();
                if norm >= 1e-6 {
                    for component in rotation.iter_mut() {
                        if let Some(v) = component.as_f64() {
                            *component = serde_json::json!(v / norm);
                        }
                    }
                }
            }
        }
        // Freeze the embedded clip with the clip pipeline.
        let clip = object
            .get("clip")
            .cloned()
            .ok_or_else(|| SceneError::new("TG-SCENE-CLIP", "an instance embeds no clip"))?;
        if clip.get("freeze").is_none() {
            let frozen_clip =
                freeze_clip_document(&clip, compiler, band).map_err(|clip_error| {
                    SceneError::new(
                        "TG-SCENE-CLIP",
                        format!(
                            "embedded clip refuses to freeze: {}: {}",
                            clip_error.code(),
                            clip_error.message()
                        ),
                    )
                })?;
            object.insert("clip".to_string(), frozen_clip);
        }
    }
    let hash = freeze_hash(&frozen_doc);
    let root = frozen_doc.as_object_mut().ok_or_else(|| {
        SceneError::new("TG-SCENE-NOT-OBJECT", "the document root is not an object")
    })?;
    root.insert(
        "freeze".to_string(),
        serde_json::json!({"sha256": hash, "compiler": compiler, "band": band}),
    );
    // The frozen document must validate under the frozen rules.
    validate_scene_document(&frozen_doc)?;
    Ok(frozen_doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_clip(rig: &str, name: &str) -> Value {
        serde_json::json!({
            "format": "torogao-motion-clip/2",
            "name": name,
            "rig": rig,
            "rate": {"num": 24, "den": 1},
            "range": {"start": 0, "end": 24},
            "loop": null,
            "channels": [{
                "target": {"kind": "joint", "name": "Hips", "property": "translation"},
                "keys": [
                    {"frame": 0, "interp": "step", "key_type": "keyframe", "value": [0.0, 1.0, 0.0]},
                    {"frame": 24, "interp": "step", "key_type": "keyframe", "value": [0.0, 1.0, 0.0]}
                ]
            }],
            "op_log": [{"seq": 0, "actor": "agent", "session": "lane-ga-tests", "op": "author minimal test clip"}]
        })
    }

    fn working_scene() -> Value {
        let rig_a = "a".repeat(64);
        let rig_b = "b".repeat(64);
        serde_json::json!({
            "format": PAIRED_SCENE_FORMAT,
            "name": "test-embrace",
            "rate": {"num": 24, "den": 1},
            "range": {"start": 0, "end": 24},
            "instances": [
                {"id": "prima", "rig": rig_a, "artefact_sha256": "c".repeat(64),
                 "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                 "clip": minimal_clip(&"a".repeat(64), "prima-clip")},
                {"id": "wrenna", "rig": rig_b, "artefact_sha256": "d".repeat(64),
                 "placement": {"translation": [0.4, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                 "clip": minimal_clip(&"b".repeat(64), "wrenna-clip")}
            ],
            "contact_sheet": [{
                "name": "hand-on-shoulder",
                "a": {"instance": "prima", "joint": "RightHand", "radius_m": 0.04},
                "b": {"instance": "wrenna", "joint": "LeftArm", "radius_m": 0.09},
                "frames": {"start": 12, "end": 24},
                "band_m": {"min": 0.0, "max": 0.05},
                "stiffness": "locked",
                "waiver": null
            }],
            "op_log": [{"seq": 0, "actor": "agent", "session": "lane-ga-tests", "op": "author test scene"}]
        })
    }

    #[test]
    fn working_scene_validates() {
        let report = validate_scene_document(&working_scene()).expect("working scene validates");
        assert_eq!(
            report.instances,
            vec!["prima".to_string(), "wrenna".to_string()]
        );
        assert_eq!(report.contacts.len(), 1);
        assert_eq!(report.waivers, 0);
        assert!(report.freeze_sha256.is_none());
    }

    #[test]
    fn freeze_is_deterministic_and_reproduces() {
        let frozen1 = freeze_scene_document(&working_scene(), "test-compiler 0", "tier2-1e-6")
            .expect("freeze 1");
        let frozen2 = freeze_scene_document(&working_scene(), "test-compiler 0", "tier2-1e-6")
            .expect("freeze 2");
        assert_eq!(frozen1, frozen2, "twin freezes must be identical documents");
        let report = validate_scene_document(&frozen1).expect("frozen scene validates");
        let hash = report
            .freeze_sha256
            .expect("frozen report carries the hash");
        assert_eq!(hash.len(), 64);
        // Both embedded clips froze with the scene.
        for instance in frozen1["instances"].as_array().unwrap() {
            assert!(
                instance["clip"].get("freeze").is_some(),
                "embedded clip is frozen"
            );
        }
    }

    #[test]
    fn tampered_frozen_scene_refuses() {
        let mut frozen = freeze_scene_document(&working_scene(), "test-compiler 0", "tier2-1e-6")
            .expect("freeze");
        frozen["contact_sheet"][0]["band_m"]["max"] = serde_json::json!(0.06);
        let refused = validate_scene_document(&frozen);
        assert!(refused.is_err(), "a tampered band must refuse");
        assert_eq!(refused.unwrap_err().code(), "TG-SCENE-FREEZE-MISMATCH");
    }

    #[test]
    fn rig_mismatch_refuses() {
        let mut scene = working_scene();
        scene["instances"][0]["rig"] = serde_json::json!("e".repeat(64));
        let refused = validate_scene_document(&scene);
        assert_eq!(refused.unwrap_err().code(), "TG-SCENE-RIG-MISMATCH");
    }

    #[test]
    fn unknown_contact_instance_refuses() {
        let mut scene = working_scene();
        scene["contact_sheet"][0]["a"]["instance"] = serde_json::json!("nobody");
        let refused = validate_scene_document(&scene);
        assert_eq!(refused.unwrap_err().code(), "TG-SCENE-CONTACT-ENDPOINT");
    }

    #[test]
    fn locked_band_ceiling_refuses() {
        let mut scene = working_scene();
        scene["contact_sheet"][0]["band_m"]["max"] = serde_json::json!(0.25);
        let refused = validate_scene_document(&scene);
        assert_eq!(refused.unwrap_err().code(), "TG-SCENE-CONTACT-STIFFNESS");
    }

    #[test]
    fn waiver_is_counted() {
        let mut scene = working_scene();
        scene["contact_sheet"][0]["waiver"] =
            serde_json::json!({"reason": "hair shell crosses the line at the hold"});
        let report = validate_scene_document(&scene).expect("waived scene validates");
        assert_eq!(report.waivers, 1);
    }

    #[test]
    fn single_instance_refuses() {
        let mut scene = working_scene();
        scene["instances"] = serde_json::json!([scene["instances"][0].clone()]);
        let refused = validate_scene_document(&scene);
        assert_eq!(refused.unwrap_err().code(), "TG-SCENE-INSTANCES");
    }
}
