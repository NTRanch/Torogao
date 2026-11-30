//! Cross-model two-body contact: pair declarations and the
//! frozen two-rig scene artefact (`two-body-scene/1`).
//!
//! Lane A of the runtime two-body build (Owner commission
//! 2026-11-29). This module is the foundation only: it declares
//! contact pairs between two models, validates them against the
//! two models' node tables (the `resolve_softbody` pattern), and
//! freezes a two-rig scene as a versioned, deterministic,
//! loadable artefact. It does NOT solve contact (piece 2), drive
//! either evaluator (piece 4), or measure contact (piece 5) —
//! those are later lanes. Like `scene.rs`, contact here is
//! DECLARED, never solved.
//!
//! Units: all offsets, bands, and tolerances in this module are
//! millimetres (the two-body proof's unit; RECORD 2026-11-29).
//! Anchor local offsets are 3D (`Vec3`) because the declaration
//! is model-space agnostic: the 3D proof rigs name mixamorig
//! joints, the INP puppets name 2D nodes; resolution only needs
//! the node NAME to exist in the model's node table, and the
//! offset is carried verbatim for the solver lane.
//!
//! Error discipline (new family, documented here because the
//! EXT family is scoped to EXT_SECT payloads and the SCENE
//! family to the staged acceptance run):
//! - `TRG-TWB-001` — artefact structure: bad JSON, wrong or
//!   missing `format` version, missing/empty required fields,
//!   malformed hashes, counts over the caps below.
//! - `TRG-TWB-002` — unresolved reference at resolve time: an
//!   anchor node name absent from the model's node table, a
//!   declared model content hash missing or mismatched on the
//!   supplied instance, a slot mismatch, or a PSD region name
//!   absent from the receiving model's softbody declaration.
//! - `TRG-TWB-003` — semantic violation: duplicate pair (name or
//!   anchor pairing), a self-pair, a zero/degenerate offset or
//!   band, a non-finite number, or a PSD family the named region
//!   carries no morph for.
//!
//! Determinism: serialization is a hand-written writer with a
//! fixed field order and Rust's shortest-round-trip `f32`
//! formatting, so save → load → save is byte-identical and the
//! artefact's content hash (SHA-256 of the serialized bytes,
//! implemented here with std only — the crate has no hash
//! dependency) is stable across processes.

use serde_json::Value;

use crate::error::RigError;
use crate::math::{Vec2, Vec3};
use crate::model::{PsdLink, Puppet};
use crate::render::Placement;

/// The artefact format identifier, version 1.
pub const TWO_BODY_SCENE_FORMAT: &str = "two-body-scene/1";
/// Cap on declared pairs in one artefact (bounded work).
pub const MAX_CONTACT_PAIRS: usize = 64;
/// Cap on free-text notes in one artefact.
pub const MAX_SCENE_NOTES: usize = 32;

/// Which tranche-2 PSD family governs compliance on the
/// receiving surface (see `model::PsdLink` / `softbody::psd_weights`:
/// press is sphere/capsule contact, seat is plane contact).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PsdFamily {
    /// Press family (`PsdLink::press_morph`).
    Press,
    /// Seat family (`PsdLink::seat_morph`).
    Seat,
}

impl PsdFamily {
    /// The family's artefact spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            PsdFamily::Press => "press",
            PsdFamily::Seat => "seat",
        }
    }

    /// The morph name this family drives on a PSD link, if any.
    fn morph_of(self, link: &PsdLink) -> &Option<String> {
        match self {
            PsdFamily::Press => &link.press_morph,
            PsdFamily::Seat => &link.seat_morph,
        }
    }
}

/// Ratification status of a penetration tolerance. A tolerance
/// is data, never a hidden floor: an unratified value travels
/// through the artefact explicitly marked `proposed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToleranceStatus {
    /// Proposed by an authoring lane; NOT ratified.
    Proposed,
    /// Ratified by the Owner.
    Ratified,
}

impl ToleranceStatus {
    /// The status's artefact spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            ToleranceStatus::Proposed => "proposed",
            ToleranceStatus::Ratified => "ratified",
        }
    }
}

/// A penetration tolerance in millimetres plus its explicit
/// ratification status.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PenetrationTolerance {
    /// Tolerance value, millimetres (>= 0).
    pub value_mm: f32,
    /// Whether the value is ratified or merely proposed.
    pub status: ToleranceStatus,
}

/// One surface anchor: a node/joint name in one model's node
/// table plus a local offset from that node, millimetres.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceAnchor {
    /// Node/joint name, resolved against the model's node table.
    pub node: String,
    /// Local offset from the node origin, millimetres.
    pub offset_mm: Vec3,
}

/// The receiving surface anchor: a surface anchor plus the
/// optional local band (half-extents around the offset point,
/// millimetres) over which contact with this surface counts.
#[derive(Debug, Clone, PartialEq)]
pub struct ReceivingAnchor {
    /// Node/joint name in the receiving model's node table.
    pub node: String,
    /// Local offset from the node origin, millimetres.
    pub offset_mm: Vec3,
    /// Band half-extents (x, y) around the offset point,
    /// millimetres; `None` means a point anchor.
    pub band_half_extents_mm: Option<[f32; 2]>,
}

/// The contact-model binding to the tranche-2 PSD machinery:
/// the receiving model's softbody region whose PSD envelope
/// governs compliance for this pair, and which family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PsdBinding {
    /// Softbody region name on the RECEIVING model.
    pub region: String,
    /// Which PSD family of that region governs.
    pub family: PsdFamily,
}

/// One cross-model contact pair declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactPair {
    /// Pair name, unique within the artefact.
    pub name: String,
    /// Source surface (e.g. a palm proxy on rig A).
    pub source: SurfaceAnchor,
    /// Receiving surface (e.g. a shoulder band on rig B).
    pub receiving: ReceivingAnchor,
    /// PSD compliance binding on the receiving surface, when
    /// the receiving model carries softbody regions.
    pub psd: Option<PsdBinding>,
    /// Target offset: the authored distance from the receiving
    /// surface point to the source proxy at contact,
    /// millimetres. Must be > 0 (the proof's palm offset is
    /// 15 mm); a zero target offset is degenerate and refuses.
    pub target_offset_mm: f32,
    /// Contact band, millimetres: |proxy − target| at or below
    /// this counts as contact (the proof's SHOULD gate-1 band
    /// is 5 mm max). Must be > 0.
    pub contact_band_mm: f32,
    /// Penetration tolerance, with explicit status.
    pub penetration: PenetrationTolerance,
}

/// One model reference in the artefact: a slot name, a free
/// reference string (path or identifier), and the model's
/// content SHA-256 where the carrier supports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRef {
    /// Slot name ("a" / "b" by convention), unique, non-empty.
    pub slot: String,
    /// Reference string naming the model (path or identifier).
    pub reference: String,
    /// Content SHA-256 (64 lowercase hex), when known.
    pub sha256: Option<String>,
}

/// A loaded two-rig scene artefact (`two-body-scene/1`).
#[derive(Debug, Clone, PartialEq)]
pub struct TwoBodyScene {
    /// Scene name.
    pub name: String,
    /// Exactly two model references, in slot order: pairs read
    /// source anchors against `models[0]`, receiving anchors
    /// against `models[1]`.
    pub models: Vec<ModelRef>,
    /// Placement of each model in shared scene space, parallel
    /// to `models` (the `scene.rs` staging pattern).
    pub placements: Vec<Placement>,
    /// Contact pair declarations, in declaration order.
    pub pairs: Vec<ContactPair>,
    /// Drive reference: the clip-pair identifier that would
    /// drive this scene. Format support only — the clip pair
    /// itself is a later lane and is never loaded here.
    pub drive_clip_pair: Option<String>,
    /// Free-text record notes (e.g. named substitutions).
    pub notes: Vec<String>,
}

/// One supplied model instance for resolution: the puppet, the
/// slot it claims, and its content hash when the caller has it.
#[derive(Debug, Clone, Copy)]
pub struct SceneModelInstance<'a> {
    /// Slot this instance fills (must equal the declared slot).
    pub slot: &'a str,
    /// The loaded puppet.
    pub puppet: &'a Puppet,
    /// Content SHA-256 of the model bytes, when known.
    pub sha256: Option<&'a str>,
}

/// One contact pair after resolution against both models.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedContactPair {
    /// The declaration, verbatim.
    pub pair: ContactPair,
    /// Source anchor node arena index in the source model.
    pub source_node: usize,
    /// Receiving anchor node arena index in the receiving model.
    pub receiving_node: usize,
    /// Receiving softbody region arena index, when a PSD
    /// binding was declared and resolved.
    pub psd_region: Option<usize>,
}

fn structural(why: impl Into<String>) -> RigError {
    RigError::new("TRG-TWB-001", format!("two-body scene: {}", why.into()))
}

fn unresolved(why: impl Into<String>) -> RigError {
    RigError::new("TRG-TWB-002", format!("two-body scene: {}", why.into()))
}

fn semantic(why: impl Into<String>) -> RigError {
    RigError::new("TRG-TWB-003", format!("two-body scene: {}", why.into()))
}

fn finite(value: f32, what: &str) -> Result<f32, RigError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(semantic(format!("{what} is not finite")))
    }
}

impl TwoBodyScene {
    /// Parse and structurally validate an artefact. Node-name
    /// and model-hash checks need the models themselves and
    /// happen in [`TwoBodyScene::resolve`].
    pub fn parse(bytes: &[u8]) -> Result<Self, RigError> {
        let text =
            std::str::from_utf8(bytes).map_err(|_| structural("artefact is not valid UTF-8"))?;
        let doc: Value = serde_json::from_str(text)
            .map_err(|e| structural(format!("artefact JSON invalid: {e}")))?;
        let root = doc
            .as_object()
            .ok_or_else(|| structural("artefact root is not an object"))?;
        let format = req_str(root, "format")?;
        if format != TWO_BODY_SCENE_FORMAT {
            return Err(structural(format!(
                "format '{format}' is not '{TWO_BODY_SCENE_FORMAT}' (version mismatch)"
            )));
        }
        let name = req_str(root, "name")?.to_owned();
        if name.is_empty() {
            return Err(structural("scene name is empty"));
        }
        let model_values = req_array(root, "models")?;
        if model_values.len() != 2 {
            return Err(structural(format!(
                "a two-body scene declares exactly 2 models, got {}",
                model_values.len()
            )));
        }
        let mut models = Vec::with_capacity(2);
        for value in model_values {
            let obj = value
                .as_object()
                .ok_or_else(|| structural("model entry is not an object"))?;
            let slot = req_str(obj, "slot")?.to_owned();
            let reference = req_str(obj, "reference")?.to_owned();
            if slot.is_empty() || reference.is_empty() {
                return Err(structural("model with an empty slot or reference"));
            }
            let sha256 = match obj.get("sha256") {
                None | Some(Value::Null) => None,
                Some(v) => {
                    let s = v
                        .as_str()
                        .ok_or_else(|| structural("model sha256 is not a string"))?;
                    if s.len() != 64
                        || !s
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    {
                        return Err(structural(format!(
                            "model '{slot}' sha256 is not 64 lowercase hex"
                        )));
                    }
                    Some(s.to_owned())
                }
            };
            models.push(ModelRef {
                slot,
                reference,
                sha256,
            });
        }
        if models[0].slot == models[1].slot {
            return Err(semantic(format!(
                "both models claim slot '{}'",
                models[0].slot
            )));
        }
        let placement_values = req_array(root, "placements")?;
        if placement_values.len() != 2 {
            return Err(structural(format!(
                "a two-body scene declares exactly 2 placements, got {}",
                placement_values.len()
            )));
        }
        let mut placements = Vec::with_capacity(2);
        for value in placement_values {
            let obj = value
                .as_object()
                .ok_or_else(|| structural("placement entry is not an object"))?;
            let t = req_vec2(obj, "translation")?;
            let rotation = req_f32(obj, "rotation")?;
            finite(rotation, "placement rotation")?;
            placements.push(Placement {
                rotation,
                translation: t,
            });
        }
        let pair_values = req_array(root, "pairs")?;
        if pair_values.is_empty() || pair_values.len() > MAX_CONTACT_PAIRS {
            return Err(structural(format!(
                "pair count {} outside 1..={MAX_CONTACT_PAIRS}",
                pair_values.len()
            )));
        }
        let mut pairs: Vec<ContactPair> = Vec::with_capacity(pair_values.len());
        for value in pair_values {
            let pair = parse_pair(value)?;
            if pairs.iter().any(|p: &ContactPair| p.name == pair.name) {
                return Err(semantic(format!("duplicate pair name '{}'", pair.name)));
            }
            if pairs.iter().any(|p: &ContactPair| {
                p.source.node == pair.source.node && p.receiving.node == pair.receiving.node
            }) {
                return Err(semantic(format!(
                    "duplicate pair: '{}' -> '{}' is already declared",
                    pair.source.node, pair.receiving.node
                )));
            }
            pairs.push(pair);
        }
        // Self-pair: both slots identify the same model content
        // and a pair anchors the same node on both sides.
        let same_model = match (&models[0].sha256, &models[1].sha256) {
            (Some(a), Some(b)) => a == b,
            _ => models[0].reference == models[1].reference,
        };
        if same_model {
            for pair in &pairs {
                if pair.source.node == pair.receiving.node {
                    return Err(semantic(format!(
                        "pair '{}' is a self-pair: node '{}' on the same model instance",
                        pair.name, pair.source.node
                    )));
                }
            }
        }
        let drive_clip_pair = match root.get("drive_clip_pair") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| structural("drive_clip_pair is not a string"))?
                    .to_owned(),
            ),
        };
        let mut notes = Vec::new();
        if let Some(values) = root.get("notes") {
            let values = values
                .as_array()
                .ok_or_else(|| structural("notes is not an array"))?;
            if values.len() > MAX_SCENE_NOTES {
                return Err(structural(format!(
                    "note count {} over the cap {MAX_SCENE_NOTES}",
                    values.len()
                )));
            }
            for value in values {
                notes.push(
                    value
                        .as_str()
                        .ok_or_else(|| structural("note is not a string"))?
                        .to_owned(),
                );
            }
        }
        Ok(Self {
            name,
            models,
            placements,
            pairs,
            drive_clip_pair,
            notes,
        })
    }

    /// Serialize deterministically: fixed field order, floats
    /// in Rust's shortest-round-trip form. `parse(to_bytes())`
    /// returns an equal scene and a second `to_bytes()` is
    /// byte-identical to the first.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = String::new();
        out.push_str("{\n");
        field_str(&mut out, 1, "format", TWO_BODY_SCENE_FORMAT, true);
        field_str(&mut out, 1, "name", &self.name, true);
        indent(&mut out, 1);
        out.push_str("\"models\": [");
        for (i, model) in self.models.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str("{\"slot\": ");
            push_json_string(&mut out, &model.slot);
            out.push_str(", \"reference\": ");
            push_json_string(&mut out, &model.reference);
            out.push_str(", \"sha256\": ");
            match &model.sha256 {
                Some(sha) => push_json_string(&mut out, sha),
                None => out.push_str("null"),
            }
            out.push('}');
        }
        out.push_str("],\n");
        indent(&mut out, 1);
        out.push_str("\"placements\": [");
        for (i, placement) in self.placements.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&format!(
                "{{\"translation\": [{}, {}], \"rotation\": {}}}",
                fmt_f32(placement.translation.x),
                fmt_f32(placement.translation.y),
                fmt_f32(placement.rotation)
            ));
        }
        out.push_str("],\n");
        indent(&mut out, 1);
        out.push_str("\"pairs\": [\n");
        for (i, pair) in self.pairs.iter().enumerate() {
            indent(&mut out, 2);
            out.push_str("{\n");
            field_str(&mut out, 3, "name", &pair.name, true);
            indent(&mut out, 3);
            out.push_str("\"source\": {\"node\": ");
            push_json_string(&mut out, &pair.source.node);
            out.push_str(", \"offset_mm\": ");
            push_vec3(&mut out, pair.source.offset_mm);
            out.push_str("},\n");
            indent(&mut out, 3);
            out.push_str("\"receiving\": {\"node\": ");
            push_json_string(&mut out, &pair.receiving.node);
            out.push_str(", \"offset_mm\": ");
            push_vec3(&mut out, pair.receiving.offset_mm);
            out.push_str(", \"band_half_extents_mm\": ");
            match pair.receiving.band_half_extents_mm {
                Some([x, y]) => out.push_str(&format!("[{}, {}]", fmt_f32(x), fmt_f32(y))),
                None => out.push_str("null"),
            }
            out.push_str("},\n");
            indent(&mut out, 3);
            out.push_str("\"psd\": ");
            match &pair.psd {
                Some(psd) => {
                    out.push_str("{\"region\": ");
                    push_json_string(&mut out, &psd.region);
                    out.push_str(", \"family\": ");
                    push_json_string(&mut out, psd.family.as_str());
                    out.push('}');
                }
                None => out.push_str("null"),
            }
            out.push_str(",\n");
            field_f32(&mut out, 3, "target_offset_mm", pair.target_offset_mm, true);
            field_f32(&mut out, 3, "contact_band_mm", pair.contact_band_mm, true);
            indent(&mut out, 3);
            out.push_str(&format!(
                "\"penetration\": {{\"value_mm\": {}, \"status\": \"{}\"}}\n",
                fmt_f32(pair.penetration.value_mm),
                pair.penetration.status.as_str()
            ));
            indent(&mut out, 2);
            out.push('}');
            if i + 1 < self.pairs.len() {
                out.push(',');
            }
            out.push('\n');
        }
        indent(&mut out, 1);
        out.push_str("],\n");
        indent(&mut out, 1);
        out.push_str("\"drive_clip_pair\": ");
        match &self.drive_clip_pair {
            Some(drive) => push_json_string(&mut out, drive),
            None => out.push_str("null"),
        }
        out.push_str(",\n");
        indent(&mut out, 1);
        out.push_str("\"notes\": [");
        for (i, note) in self.notes.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            push_json_string(&mut out, note);
        }
        out.push_str("]\n}\n");
        out.into_bytes()
    }

    /// Content hash of the artefact: SHA-256 hex of the
    /// deterministic serialized bytes.
    pub fn content_hash(&self) -> String {
        sha256_hex(&self.to_bytes())
    }

    /// Resolve every pair against the two supplied models
    /// (the `resolve_softbody` pattern): slot and content-hash
    /// checks first, then anchor node names against each
    /// model's node table, then PSD bindings against the
    /// receiving model's softbody declaration.
    pub fn resolve(
        &self,
        source: SceneModelInstance<'_>,
        receiving: SceneModelInstance<'_>,
    ) -> Result<Vec<ResolvedContactPair>, RigError> {
        self.check_instance(0, source)?;
        self.check_instance(1, receiving)?;
        if std::ptr::eq(source.puppet, receiving.puppet) {
            for pair in &self.pairs {
                if pair.source.node == pair.receiving.node {
                    return Err(semantic(format!(
                        "pair '{}' is a self-pair: node '{}' on the same model instance",
                        pair.name, pair.source.node
                    )));
                }
            }
        }
        let mut out = Vec::with_capacity(self.pairs.len());
        for pair in &self.pairs {
            let source_node = source.puppet.node_index(&pair.source.node).ok_or_else(|| {
                unresolved(format!(
                    "pair '{}' source node '{}' not found in model slot '{}'",
                    pair.name, pair.source.node, self.models[0].slot
                ))
            })?;
            let receiving_node = receiving
                .puppet
                .node_index(&pair.receiving.node)
                .ok_or_else(|| {
                    unresolved(format!(
                        "pair '{}' receiving node '{}' not found in model slot '{}'",
                        pair.name, pair.receiving.node, self.models[1].slot
                    ))
                })?;
            let psd_region = match &pair.psd {
                None => None,
                Some(psd) => {
                    let decl = receiving.puppet.softbody.as_ref().ok_or_else(|| {
                        unresolved(format!(
                            "pair '{}' PSD region '{}' not found: receiving model declares no softbody regions",
                            pair.name, psd.region
                        ))
                    })?;
                    let index = decl.region_index(&psd.region).ok_or_else(|| {
                        unresolved(format!(
                            "pair '{}' PSD region '{}' not found in receiving model",
                            pair.name, psd.region
                        ))
                    })?;
                    let region = &decl.regions[index];
                    let link = region.psd.as_ref().ok_or_else(|| {
                        semantic(format!(
                            "pair '{}' PSD region '{}' carries no PSD link",
                            pair.name, psd.region
                        ))
                    })?;
                    if psd.family.morph_of(link).is_none() {
                        return Err(semantic(format!(
                            "pair '{}' PSD region '{}' carries no {} morph",
                            pair.name,
                            psd.region,
                            psd.family.as_str()
                        )));
                    }
                    Some(index)
                }
            };
            out.push(ResolvedContactPair {
                pair: pair.clone(),
                source_node,
                receiving_node,
                psd_region,
            });
        }
        Ok(out)
    }

    fn check_instance(
        &self,
        index: usize,
        instance: SceneModelInstance<'_>,
    ) -> Result<(), RigError> {
        let declared = &self.models[index];
        if instance.slot != declared.slot {
            return Err(unresolved(format!(
                "model slot mismatch: artefact declares '{}', instance claims '{}'",
                declared.slot, instance.slot
            )));
        }
        if let Some(expected) = &declared.sha256 {
            match instance.sha256 {
                None => {
                    return Err(unresolved(format!(
                        "model slot '{}' is missing: artefact pins sha256 {expected}, instance supplies no hash",
                        declared.slot
                    )));
                }
                Some(actual) if actual != expected => {
                    return Err(unresolved(format!(
                        "model slot '{}' hash mismatch: artefact pins {expected}, instance is {actual}",
                        declared.slot
                    )));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn parse_pair(value: &Value) -> Result<ContactPair, RigError> {
    let obj = value
        .as_object()
        .ok_or_else(|| structural("pair entry is not an object"))?;
    let name = req_str(obj, "name")?.to_owned();
    if name.is_empty() {
        return Err(structural("pair with an empty name"));
    }
    let source_obj = req_object(obj, "source")?;
    let source = SurfaceAnchor {
        node: req_str(source_obj, "node")?.to_owned(),
        offset_mm: req_vec3(source_obj, "offset_mm")?,
    };
    if source.node.is_empty() {
        return Err(structural(format!("pair '{name}' source node is empty")));
    }
    let receiving_obj = req_object(obj, "receiving")?;
    let receiving_node = req_str(receiving_obj, "node")?.to_owned();
    if receiving_node.is_empty() {
        return Err(structural(format!("pair '{name}' receiving node is empty")));
    }
    let band_half_extents_mm = match receiving_obj.get("band_half_extents_mm") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let arr = v
                .as_array()
                .ok_or_else(|| structural(format!("pair '{name}' band is not an array")))?;
            if arr.len() != 2 {
                return Err(structural(format!(
                    "pair '{name}' band_half_extents_mm must have 2 components"
                )));
            }
            let x = as_f32(&arr[0], "band x")?;
            let y = as_f32(&arr[1], "band y")?;
            finite(x, "band half extent x")?;
            finite(y, "band half extent y")?;
            if x <= 0.0 || y <= 0.0 {
                return Err(semantic(format!(
                    "pair '{name}' band half-extents must be > 0, got [{x}, {y}]"
                )));
            }
            Some([x, y])
        }
    };
    let receiving = ReceivingAnchor {
        node: receiving_node,
        offset_mm: req_vec3(receiving_obj, "offset_mm")?,
        band_half_extents_mm,
    };
    for (what, offset) in [
        ("source", source.offset_mm),
        ("receiving", receiving.offset_mm),
    ] {
        finite(offset.x, &format!("pair '{name}' {what} offset x"))?;
        finite(offset.y, &format!("pair '{name}' {what} offset y"))?;
        finite(offset.z, &format!("pair '{name}' {what} offset z"))?;
    }
    let psd = match obj.get("psd") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let pobj = v
                .as_object()
                .ok_or_else(|| structural(format!("pair '{name}' psd is not an object")))?;
            let region = req_str(pobj, "region")?.to_owned();
            if region.is_empty() {
                return Err(structural(format!("pair '{name}' psd region is empty")));
            }
            let family = match req_str(pobj, "family")? {
                "press" => PsdFamily::Press,
                "seat" => PsdFamily::Seat,
                other => {
                    return Err(structural(format!(
                        "pair '{name}' psd family '{other}' is not press/seat"
                    )));
                }
            };
            Some(PsdBinding { region, family })
        }
    };
    let target_offset_mm = finite(req_f32(obj, "target_offset_mm")?, "target_offset_mm")?;
    if target_offset_mm <= 0.0 {
        return Err(semantic(format!(
            "pair '{name}' target_offset_mm must be > 0, got {target_offset_mm}"
        )));
    }
    let contact_band_mm = finite(req_f32(obj, "contact_band_mm")?, "contact_band_mm")?;
    if contact_band_mm <= 0.0 {
        return Err(semantic(format!(
            "pair '{name}' contact_band_mm must be > 0, got {contact_band_mm}"
        )));
    }
    let pen_obj = req_object(obj, "penetration")?;
    let pen_value = finite(req_f32(pen_obj, "value_mm")?, "penetration value_mm")?;
    if pen_value < 0.0 {
        return Err(semantic(format!(
            "pair '{name}' penetration value_mm must be >= 0, got {pen_value}"
        )));
    }
    let status = match req_str(pen_obj, "status")? {
        "proposed" => ToleranceStatus::Proposed,
        "ratified" => ToleranceStatus::Ratified,
        other => {
            return Err(structural(format!(
                "pair '{name}' penetration status '{other}' is not proposed/ratified"
            )));
        }
    };
    Ok(ContactPair {
        name,
        source,
        receiving,
        psd,
        target_offset_mm,
        contact_band_mm,
        penetration: PenetrationTolerance {
            value_mm: pen_value,
            status,
        },
    })
}

// ---------------------------------------------------------------------
// Parsing helpers (TRG-TWB-001 discipline)
// ---------------------------------------------------------------------

fn req_str<'a>(obj: &'a serde_json::Map<String, Value>, key: &str) -> Result<&'a str, RigError> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| structural(format!("missing or non-string field '{key}'")))
}

fn req_object<'a>(
    obj: &'a serde_json::Map<String, Value>,
    key: &str,
) -> Result<&'a serde_json::Map<String, Value>, RigError> {
    obj.get(key)
        .and_then(Value::as_object)
        .ok_or_else(|| structural(format!("missing or non-object field '{key}'")))
}

fn req_array<'a>(
    obj: &'a serde_json::Map<String, Value>,
    key: &str,
) -> Result<&'a Vec<Value>, RigError> {
    obj.get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| structural(format!("missing or non-array field '{key}'")))
}

fn as_f32(value: &Value, what: &str) -> Result<f32, RigError> {
    value
        .as_f64()
        .map(|v| v as f32)
        .ok_or_else(|| structural(format!("{what} is not a number")))
}

fn req_f32(obj: &serde_json::Map<String, Value>, key: &str) -> Result<f32, RigError> {
    let value = obj
        .get(key)
        .ok_or_else(|| structural(format!("missing field '{key}'")))?;
    as_f32(value, key)
}

fn req_vec3(obj: &serde_json::Map<String, Value>, key: &str) -> Result<Vec3, RigError> {
    let arr = obj
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| structural(format!("missing or non-array field '{key}'")))?;
    if arr.len() != 3 {
        return Err(structural(format!("'{key}' must have 3 components")));
    }
    Ok(Vec3::new(
        as_f32(&arr[0], key)?,
        as_f32(&arr[1], key)?,
        as_f32(&arr[2], key)?,
    ))
}

fn req_vec2(obj: &serde_json::Map<String, Value>, key: &str) -> Result<Vec2, RigError> {
    let arr = obj
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| structural(format!("missing or non-array field '{key}'")))?;
    if arr.len() != 2 {
        return Err(structural(format!("'{key}' must have 2 components")));
    }
    Ok(Vec2::new(as_f32(&arr[0], key)?, as_f32(&arr[1], key)?))
}

// ---------------------------------------------------------------------
// Deterministic serialization helpers
// ---------------------------------------------------------------------

fn indent(out: &mut String, level: usize) {
    for _ in 0..level {
        out.push_str("  ");
    }
}

fn fmt_f32(value: f32) -> String {
    if value == 0.0 {
        // Normalize -0.0 so the twin property cannot depend on
        // the sign of a zero the author typed.
        "0".to_owned()
    } else {
        format!("{value}")
    }
}

fn push_json_string(out: &mut String, value: &str) {
    // serde_json's string escaping is deterministic.
    out.push_str(&serde_json::to_string(value).expect("string serialization cannot fail"));
}

fn push_vec3(out: &mut String, v: Vec3) {
    out.push_str(&format!(
        "[{}, {}, {}]",
        fmt_f32(v.x),
        fmt_f32(v.y),
        fmt_f32(v.z)
    ));
}

fn field_str(out: &mut String, level: usize, key: &str, value: &str, comma: bool) {
    indent(out, level);
    out.push_str(&format!("\"{key}\": "));
    push_json_string(out, value);
    if comma {
        out.push(',');
    }
    out.push('\n');
}

fn field_f32(out: &mut String, level: usize, key: &str, value: f32, comma: bool) {
    indent(out, level);
    out.push_str(&format!("\"{key}\": {}", fmt_f32(value)));
    if comma {
        out.push(',');
    }
    out.push('\n');
}

// ---------------------------------------------------------------------
// SHA-256 (std-only; the crate carries no hash dependency)
// ---------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 of `bytes` as lowercase hex. Used for artefact
/// content hashes and for verifying model content hashes the
/// artefact pins.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (bytes.len() as u64).wrapping_mul(8);
    let mut msg = bytes.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}
