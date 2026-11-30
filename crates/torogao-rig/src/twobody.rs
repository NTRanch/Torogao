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

/// The estate-default penetration tolerance, millimetres:
/// proposed by the runtime two-body lane 2026-11-29 and
/// RATIFIED by the Owner 2026-11-30 as the default for
/// two-body contact of this class (derivation and the
/// ratification record: the lane's BUILD-LOG.md).
pub const ESTATE_DEFAULT_PENETRATION_TOLERANCE_MM: f32 = 2.0;

impl PenetrationTolerance {
    /// The estate default:
    /// [`ESTATE_DEFAULT_PENETRATION_TOLERANCE_MM`] at
    /// [`ToleranceStatus::Ratified`]. For authors adopting the
    /// default explicitly; a scene's declared tolerance is
    /// data and is never replaced by this value.
    pub fn estate_default() -> Self {
        Self {
            value_mm: ESTATE_DEFAULT_PENETRATION_TOLERANCE_MM,
            status: ToleranceStatus::Ratified,
        }
    }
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

// ---------------------------------------------------------------------
// Lane B: inter-rig contact instrument (piece 4) + scene-level
// two-body solve in one tick (piece 2).
//
// Measurement space: the instrument works in millimetres in a
// shared scene space. Each model's evaluated geometry (model
// units) is converted with the model's own `pixels_per_meter`
// (mm = units * 1000 / pixels_per_meter; both Fleet-A fixtures
// carry 1000, so 1 unit = 1 mm there). Placement translations
// are millimetres in scene space; placement rotation is applied
// about the model origin as in `render::Placement`. Anchor
// local offsets are the artefact's `offset_mm` (x, y used; the
// INP model space is 2D, so the z component is carried by the
// declaration but has no component in this space).
//
// Surface normal derivation: the normal at a pair is the
// outward normal of the receiving anchor geometry's closest
// edge to the source anchor point — the perpendicular of the
// closest triangle edge, oriented AWAY from that triangle's
// interior (the sign is fixed by the edge's opposite vertex,
// never by the source position, so a source already inside the
// surface still reads the outward normal and push-out exits
// through the closest face). Fallbacks, in order: when the
// receiving anchor carries no triangles, the normal is the
// normalized (source - receiving) direction; when the two
// anchor points coincide, it is (0, 1). Both fallbacks are
// deterministic and are the documented degradation for
// geometry-less anchors (group-only synthetic puppets).
//
// Penetration: the C2 instrument of `scene.rs` adapted
// cross-model — the minimum `tri_signed_distance` over the
// placed triangle sets of the two anchor subtrees (the anchor
// node itself when it is a part, else its descendant parts).
// Negative = penetration; depth = max(0, -margin). When either
// anchor carries no triangles, the margin degrades to the
// point-plane signed distance of the source anchor point
// against the receiving anchor plane (point + normal).
// ---------------------------------------------------------------------

use std::ops::{Add, Mul, Sub};

use crate::eval::Evaluator;
use crate::model::NodeKind;
use crate::softbody::{FIXED_STEP, psd_weights};

/// The two-body solve's fixed step, seconds: the softbody
/// solver's step (`softbody::FIXED_STEP`, 1/60), so a two-body
/// tick and a softbody step share one clock.
pub const TWO_BODY_FIXED_STEP: f32 = FIXED_STEP;
/// Declared maximum push-out correction applied to the source
/// rig's placement per pair per tick, millimetres. Residual
/// penetration beyond dent + this bound is NOT chased: it
/// remains in the tick's post-correction read, visible.
pub const MAX_PUSHOUT_MM_PER_TICK: f32 = 50.0;
/// Declared correction passes per tick: exactly one, in
/// declaration order. No convergence loop exists, so the tick
/// count of work is a pure function of the pair count.
pub const CORRECTION_PASSES: usize = 1;

/// Millimetres per model unit for one puppet.
fn mm_per_unit(puppet: &Puppet) -> f32 {
    if puppet.pixels_per_meter.is_finite() && puppet.pixels_per_meter > 0.0 {
        1000.0 / puppet.pixels_per_meter
    } else {
        1.0
    }
}

/// One anchor's world point in scene space (millimetres): the
/// node's absolute matrix applied to the anchor's local offset,
/// converted to millimetres, then placed.
fn anchor_point_mm(ev: &Evaluator, node: usize, offset_mm: Vec3, placement: Placement) -> Vec2 {
    let scale = mm_per_unit(ev.model());
    let local_units = Vec2::new(offset_mm.x / scale, offset_mm.y / scale);
    let world_units = ev.absolute_matrix(node).transform_point2(local_units);
    placement.apply(world_units.mul(scale))
}

/// Placed triangles of an anchor subtree, in scene space
/// (millimetres), shifted by `shift_mm` (the dent displacement
/// of the receiving surface; zero for the source side).
fn anchor_triangles_mm(
    ev: &Evaluator,
    node: usize,
    placement: Placement,
    shift_mm: Vec2,
) -> Vec<[Vec2; 3]> {
    let scale = mm_per_unit(ev.model());
    let mut out = Vec::new();
    let mut stack = vec![node];
    while let Some(index) = stack.pop() {
        let model_node = &ev.model().nodes[index];
        if let NodeKind::Part(part) = &model_node.kind {
            let world = ev.world_vertices(index);
            for tri in part.mesh.indices.chunks_exact(3) {
                out.push([
                    place(world[tri[0] as usize], scale, placement, shift_mm),
                    place(world[tri[1] as usize], scale, placement, shift_mm),
                    place(world[tri[2] as usize], scale, placement, shift_mm),
                ]);
            }
        }
        for child in model_node.children.iter().rev() {
            stack.push(*child);
        }
    }
    out
}

fn place(p: Vec2, scale: f32, placement: Placement, shift_mm: Vec2) -> Vec2 {
    placement.apply(p.mul(scale)).add(shift_mm)
}

fn tri_aabb(t: [Vec2; 3]) -> [f32; 4] {
    let mut aabb = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for v in t {
        aabb[0] = aabb[0].min(v.x);
        aabb[1] = aabb[1].min(v.y);
        aabb[2] = aabb[2].max(v.x);
        aabb[3] = aabb[3].max(v.y);
    }
    aabb
}

fn aabb_gap(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let dx = (a[0] - b[2]).max(b[0] - a[2]).max(0.0);
    let dy = (a[1] - b[3]).max(b[1] - a[3]).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// Minimum signed distance over two placed triangle sets (the
/// `scene.rs` C2 aggregation): the most negative signed
/// distance when any pair penetrates, else the smallest
/// positive separation.
fn sets_signed_margin(source: &[[Vec2; 3]], receiving: &[[Vec2; 3]]) -> f32 {
    let source_aabbs: Vec<[f32; 4]> = source.iter().map(|t| tri_aabb(*t)).collect();
    let receiving_aabbs: Vec<[f32; 4]> = receiving.iter().map(|t| tri_aabb(*t)).collect();
    let mut best_signed = f32::MAX;
    let mut best_unsigned = f32::MAX;
    for (i, tri_a) in source.iter().enumerate() {
        for (j, tri_b) in receiving.iter().enumerate() {
            let gap = aabb_gap(&source_aabbs[i], &receiving_aabbs[j]);
            if gap > 0.0 && gap >= best_unsigned {
                continue;
            }
            let d = tri_signed_distance(*tri_a, *tri_b);
            if d >= 0.0 {
                best_unsigned = best_unsigned.min(d);
            } else {
                best_signed = best_signed.min(d);
                best_unsigned = 0.0;
            }
        }
    }
    if best_signed != f32::MAX {
        best_signed
    } else {
        best_unsigned
    }
}

/// The receiving surface normal at a pair (see the module
/// section header for the derivation and fallbacks).
fn surface_normal(source_point: Vec2, receiving_point: Vec2, receiving_tris: &[[Vec2; 3]]) -> Vec2 {
    let mut best = f32::MAX;
    let mut normal = Vec2::ZERO;
    for tri in receiving_tris {
        for edge in edges(*tri) {
            let (d, closest) = point_seg_distance_and_closest(source_point, edge);
            if d < best {
                best = d;
                let dir = edge[1].sub(edge[0]);
                let mut n = Vec2::new(-dir.y, dir.x);
                let len = n.length();
                if len > 0.0 {
                    n = n.mul(1.0 / len);
                    // Orient away from the triangle interior:
                    // the edge's opposite vertex must lie on
                    // the negative side.
                    let opposite = tri
                        .iter()
                        .copied()
                        .find(|v| *v != edge[0] && *v != edge[1])
                        .unwrap_or(tri[0]);
                    if dot(n, opposite.sub(closest)) > 0.0 {
                        n = n.mul(-1.0);
                    }
                    normal = n;
                }
            }
        }
    }
    if best != f32::MAX {
        return normal;
    }
    let radial = source_point.sub(receiving_point);
    let len = radial.length();
    if len > 0.0 {
        radial.mul(1.0 / len)
    } else {
        Vec2::new(0.0, 1.0)
    }
}

fn dot(a: Vec2, b: Vec2) -> f32 {
    a.x * b.x + a.y * b.y
}

// The 2D signed-triangle-distance instrument, adapted from
// `scene.rs` (whose copies are private to that module).

fn edges(t: [Vec2; 3]) -> [[Vec2; 2]; 3] {
    [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]
}

fn cross2(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

fn point_in_tri(p: Vec2, t: [Vec2; 3]) -> bool {
    let d0 = cross2(t[1].sub(t[0]), p.sub(t[0]));
    let d1 = cross2(t[2].sub(t[1]), p.sub(t[1]));
    let d2 = cross2(t[0].sub(t[2]), p.sub(t[2]));
    let any_neg = d0 < 0.0 || d1 < 0.0 || d2 < 0.0;
    let any_pos = d0 > 0.0 || d1 > 0.0 || d2 > 0.0;
    !(any_neg && any_pos)
}

fn triangles_overlap(a: [Vec2; 3], b: [Vec2; 3]) -> bool {
    for ea in edges(a) {
        for eb in edges(b) {
            if segments_intersect(ea, eb) {
                return true;
            }
        }
    }
    point_in_tri(a[0], b) || point_in_tri(b[0], a)
}

fn segments_intersect(a: [Vec2; 2], b: [Vec2; 2]) -> bool {
    let d1 = cross2(b[1].sub(b[0]), a[0].sub(b[0]));
    let d2 = cross2(b[1].sub(b[0]), a[1].sub(b[0]));
    let d3 = cross2(a[1].sub(a[0]), b[0].sub(a[0]));
    let d4 = cross2(a[1].sub(a[0]), b[1].sub(a[0]));
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

fn point_seg_distance_and_closest(p: Vec2, seg: [Vec2; 2]) -> (f32, Vec2) {
    let ab = seg[1].sub(seg[0]);
    let len2 = ab.x * ab.x + ab.y * ab.y;
    let t = if len2 == 0.0 {
        0.0
    } else {
        ((p.x - seg[0].x) * ab.x + (p.y - seg[0].y) * ab.y) / len2
    }
    .clamp(0.0, 1.0);
    let closest = seg[0].add(ab.mul(t));
    (p.distance(closest), closest)
}

fn point_seg_distance(p: Vec2, seg: [Vec2; 2]) -> f32 {
    point_seg_distance_and_closest(p, seg).0
}

fn point_tri_boundary_distance(p: Vec2, t: [Vec2; 3]) -> f32 {
    edges(t)
        .iter()
        .map(|e| point_seg_distance(p, *e))
        .fold(f32::MAX, f32::min)
}

fn point_tri_distance(p: Vec2, t: [Vec2; 3]) -> f32 {
    if point_in_tri(p, t) {
        0.0
    } else {
        point_tri_boundary_distance(p, t)
    }
}

fn seg_seg_distance(a: [Vec2; 2], b: [Vec2; 2]) -> f32 {
    if segments_intersect(a, b) {
        return 0.0;
    }
    point_seg_distance(a[0], b)
        .min(point_seg_distance(a[1], b))
        .min(point_seg_distance(b[0], a))
        .min(point_seg_distance(b[1], a))
}

/// Signed 2D distance between two triangles: the minimum
/// segment-segment / vertex-triangle distance when disjoint;
/// when they overlap, the negative of the smallest distance
/// from an interior vertex of either triangle to the other's
/// boundary (0 when edges merely cross). The `scene.rs` C2
/// instrument definition, carried verbatim in meaning.
fn tri_signed_distance(a: [Vec2; 3], b: [Vec2; 3]) -> f32 {
    let mut dmin = f32::MAX;
    for ea in edges(a) {
        for eb in edges(b) {
            dmin = dmin.min(seg_seg_distance(ea, eb));
        }
    }
    for v in a {
        dmin = dmin.min(point_tri_distance(v, b));
    }
    for v in b {
        dmin = dmin.min(point_tri_distance(v, a));
    }
    if dmin > 0.0 {
        return dmin;
    }
    if !triangles_overlap(a, b) {
        return 0.0;
    }
    let mut pen = f32::MAX;
    for v in a {
        if point_in_tri(v, b) {
            pen = pen.min(point_tri_boundary_distance(v, b));
        }
    }
    for v in b {
        if point_in_tri(v, a) {
            pen = pen.min(point_tri_boundary_distance(v, a));
        }
    }
    if pen == f32::MAX { 0.0 } else { -pen }
}

/// One pair's instrument read for one frame: the runtime
/// analogue of the two-body proof's binder measurements.
#[derive(Debug, Clone, PartialEq)]
pub struct PairRead {
    /// Pair name (declaration order is the frame's pair order).
    pub name: String,
    /// Source anchor world point, scene space, millimetres.
    pub source_point_mm: Vec2,
    /// Receiving surface point, scene space, millimetres: the
    /// receiving anchor world point displaced by the pair's
    /// dent along -normal (zero dent = the anchor point).
    pub receiving_point_mm: Vec2,
    /// Receiving surface normal (unit, scene space).
    pub normal: Vec2,
    /// Contact target point: receiving surface point +
    /// normal * the pair's `target_offset_mm`.
    pub target_point_mm: Vec2,
    /// Contact error: |source point - target point|, mm.
    pub contact_error_mm: f32,
    /// Signed inter-rig margin at the pair, mm: positive
    /// separation, negative penetration.
    pub signed_margin_mm: f32,
    /// Penetration depth: max(0, -margin), mm.
    pub penetration_depth_mm: f32,
}

/// One frame's instrument read over every resolved pair, in
/// declaration order. Pure measurement: produced from two posed
/// evaluators, the resolved scene, placements, and per-pair
/// dent displacements; it mutates nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameRead {
    /// Per-pair reads, parallel to the resolved pair list.
    pub pairs: Vec<PairRead>,
}

/// Measure one pair. `dent_mm` displaces the effective
/// receiving surface along -normal (the PSD compliance leg's
/// output; 0 when compliance is off or absent).
fn measure_pair(
    source: &Evaluator,
    receiving: &Evaluator,
    pair: &ResolvedContactPair,
    placements: [Placement; 2],
    dent_mm: f32,
) -> PairRead {
    let source_point = anchor_point_mm(
        source,
        pair.source_node,
        pair.pair.source.offset_mm,
        placements[0],
    );
    let receiving_point = anchor_point_mm(
        receiving,
        pair.receiving_node,
        pair.pair.receiving.offset_mm,
        placements[1],
    );
    let receiving_tris_raw =
        anchor_triangles_mm(receiving, pair.receiving_node, placements[1], Vec2::ZERO);
    let normal = surface_normal(source_point, receiving_point, &receiving_tris_raw);
    let dent_shift = normal.mul(-dent_mm);
    let surface_point = receiving_point.add(dent_shift);
    let target_point = surface_point.add(normal.mul(pair.pair.target_offset_mm));
    let source_tris = anchor_triangles_mm(source, pair.source_node, placements[0], Vec2::ZERO);
    let receiving_tris: Vec<[Vec2; 3]> = receiving_tris_raw
        .iter()
        .map(|t| {
            [
                t[0].add(dent_shift),
                t[1].add(dent_shift),
                t[2].add(dent_shift),
            ]
        })
        .collect();
    let signed_margin_mm = if !source_tris.is_empty() && !receiving_tris.is_empty() {
        sets_signed_margin(&source_tris, &receiving_tris)
    } else {
        // Geometry-less anchor on either side: point-plane
        // signed distance against the receiving anchor plane.
        dot(source_point.sub(surface_point), normal)
    };
    PairRead {
        name: pair.pair.name.clone(),
        source_point_mm: source_point,
        receiving_point_mm: surface_point,
        normal,
        target_point_mm: target_point,
        contact_error_mm: source_point.distance(target_point),
        signed_margin_mm,
        penetration_depth_mm: (-signed_margin_mm).max(0.0),
    }
}

/// The inter-rig contact instrument: measure every resolved
/// pair over two posed evaluators. Callable with the solve OFF
/// (placements as staged, dents zero — the before-read) and ON
/// (the sim's post-correction placements and dents — the
/// after-read). Never mutates pose state.
pub fn measure_frame(
    source: &Evaluator,
    receiving: &Evaluator,
    resolved: &[ResolvedContactPair],
    placements: [Placement; 2],
    dent_mm: &[f32],
) -> FrameRead {
    let pairs = resolved
        .iter()
        .enumerate()
        .map(|(i, pair)| {
            measure_pair(
                source,
                receiving,
                pair,
                placements,
                dent_mm.get(i).copied().unwrap_or(0.0),
            )
        })
        .collect();
    FrameRead { pairs }
}

/// Per-pair summary over a run of frames.
#[derive(Debug, Clone, PartialEq)]
pub struct PairSummary {
    /// Pair name.
    pub name: String,
    /// Frames the pair was read in.
    pub frames: usize,
    /// Mean contact error, mm.
    pub contact_mean_mm: f32,
    /// Maximum contact error, mm.
    pub contact_max_mm: f32,
    /// Mean penetration depth, mm.
    pub penetration_mean_mm: f32,
    /// Maximum penetration depth, mm.
    pub penetration_max_mm: f32,
}

/// A run report: the per-pair per-frame series plus its
/// summary. Serializable deterministically (`to_bytes` /
/// `digest`) for a lane record, in the artefact writer's
/// discipline (fixed field order, shortest-round-trip f32).
#[derive(Debug, Clone, PartialEq)]
pub struct RunReport {
    /// The frame series the summary aggregates.
    pub frames: Vec<FrameRead>,
    /// Per-pair summaries, in declaration order.
    pub pairs: Vec<PairSummary>,
    /// Mean contact error over all pairs and frames, mm.
    pub contact_mean_mm: f32,
    /// Maximum contact error over all pairs and frames, mm.
    pub contact_max_mm: f32,
    /// Mean penetration depth over all pairs and frames, mm.
    pub penetration_mean_mm: f32,
    /// Maximum penetration depth over all pairs and frames, mm.
    pub penetration_max_mm: f32,
    /// Index of the worst frame (the frame holding the maximum
    /// penetration depth; the first such frame on a tie), or
    /// `None` for an empty run.
    pub worst_frame: Option<usize>,
}

impl RunReport {
    /// Aggregate a frame series into a run report.
    pub fn from_frames(frames: Vec<FrameRead>) -> RunReport {
        let pair_count = frames.first().map_or(0, |f| f.pairs.len());
        let mut pairs: Vec<PairSummary> = Vec::with_capacity(pair_count);
        for i in 0..pair_count {
            let mut contact_sum = 0.0f32;
            let mut contact_max = 0.0f32;
            let mut pen_sum = 0.0f32;
            let mut pen_max = 0.0f32;
            for frame in &frames {
                let read = &frame.pairs[i];
                contact_sum += read.contact_error_mm;
                contact_max = contact_max.max(read.contact_error_mm);
                pen_sum += read.penetration_depth_mm;
                pen_max = pen_max.max(read.penetration_depth_mm);
            }
            let n = frames.len() as f32;
            pairs.push(PairSummary {
                name: frames[0].pairs[i].name.clone(),
                frames: frames.len(),
                contact_mean_mm: contact_sum / n,
                contact_max_mm: contact_max,
                penetration_mean_mm: pen_sum / n,
                penetration_max_mm: pen_max,
            });
        }
        let total = (frames.len() * pair_count) as f32;
        let (mut c_sum, mut c_max, mut p_sum, mut p_max) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut worst_frame = None;
        for (fi, frame) in frames.iter().enumerate() {
            for read in &frame.pairs {
                c_sum += read.contact_error_mm;
                c_max = c_max.max(read.contact_error_mm);
                p_sum += read.penetration_depth_mm;
                if read.penetration_depth_mm > p_max {
                    p_max = read.penetration_depth_mm;
                    worst_frame = Some(fi);
                }
            }
        }
        let (contact_mean_mm, penetration_mean_mm) = if total > 0.0 {
            (c_sum / total, p_sum / total)
        } else {
            (0.0, 0.0)
        };
        RunReport {
            frames,
            pairs,
            contact_mean_mm,
            contact_max_mm: c_max,
            penetration_mean_mm,
            penetration_max_mm: p_max,
            worst_frame,
        }
    }

    /// Deterministic serialization of the whole report.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = String::new();
        out.push_str("{\n  \"format\": \"two-body-run-report/1\",\n  \"summary\": {");
        out.push_str(&format!(
            "\"contact_mean_mm\": {}, \"contact_max_mm\": {}, \"penetration_mean_mm\": {}, \"penetration_max_mm\": {}, \"worst_frame\": {}",
            fmt_f32(self.contact_mean_mm),
            fmt_f32(self.contact_max_mm),
            fmt_f32(self.penetration_mean_mm),
            fmt_f32(self.penetration_max_mm),
            match self.worst_frame {
                Some(i) => i.to_string(),
                None => "null".to_owned(),
            }
        ));
        out.push_str("},\n  \"pairs\": [");
        for (i, pair) in self.pairs.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str("{\"name\": ");
            push_json_string(&mut out, &pair.name);
            out.push_str(&format!(
                ", \"frames\": {}, \"contact_mean_mm\": {}, \"contact_max_mm\": {}, \"penetration_mean_mm\": {}, \"penetration_max_mm\": {}}}",
                pair.frames,
                fmt_f32(pair.contact_mean_mm),
                fmt_f32(pair.contact_max_mm),
                fmt_f32(pair.penetration_mean_mm),
                fmt_f32(pair.penetration_max_mm)
            ));
        }
        out.push_str("],\n  \"frames\": [\n");
        for (fi, frame) in self.frames.iter().enumerate() {
            if fi > 0 {
                out.push_str(",\n");
            }
            out.push_str("    {\"pairs\": [");
            for (i, read) in frame.pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                push_pair_read(&mut out, read);
            }
            out.push_str("]}");
        }
        out.push_str("\n  ]\n}\n");
        out.into_bytes()
    }

    /// SHA-256 of the deterministic serialization: the run's
    /// instrument digest.
    pub fn digest(&self) -> String {
        sha256_hex(&self.to_bytes())
    }
}

fn push_pair_read(out: &mut String, read: &PairRead) {
    out.push_str("{\"name\": ");
    push_json_string(out, &read.name);
    out.push_str(&format!(
        ", \"source_point_mm\": [{}, {}], \"receiving_point_mm\": [{}, {}], \"normal\": [{}, {}], \"target_point_mm\": [{}, {}], \"contact_error_mm\": {}, \"signed_margin_mm\": {}, \"penetration_depth_mm\": {}}}",
        fmt_f32(read.source_point_mm.x),
        fmt_f32(read.source_point_mm.y),
        fmt_f32(read.receiving_point_mm.x),
        fmt_f32(read.receiving_point_mm.y),
        fmt_f32(read.normal.x),
        fmt_f32(read.normal.y),
        fmt_f32(read.target_point_mm.x),
        fmt_f32(read.target_point_mm.y),
        fmt_f32(read.contact_error_mm),
        fmt_f32(read.signed_margin_mm),
        fmt_f32(read.penetration_depth_mm)
    ));
}

/// One pair's correction split for one tick: how much of the
/// measured penetration the PSD compliance leg absorbed as
/// dent, and how much the residual push-out leg corrected by
/// translating the source rig. The contact-vs-penetration
/// tradeoff is these numbers plus the tick's pre/post reads.
#[derive(Debug, Clone, PartialEq)]
pub struct PairCorrection {
    /// Pair name.
    pub name: String,
    /// PSD weight in [0, 1] from the `psd_weights` law (0 when
    /// the pair carries no binding or no depth).
    pub psd_weight: f32,
    /// Dent depth, mm: the compliance leg's displacement of
    /// the effective receiving surface along -normal. Exactly
    /// 0 when the pair's `psd` is null.
    pub dent_mm: f32,
    /// Envelope excess, mm: how far the measured depth ran
    /// past the PSD envelope (0 in envelope; reported, never
    /// silent).
    pub envelope_excess_mm: f32,
    /// Push-out applied to the source rig's placement along
    /// the contact normal, mm (bounded by
    /// `MAX_PUSHOUT_MM_PER_TICK`).
    pub pushout_mm: f32,
    /// True when the residual exceeded the push-out bound and
    /// the uncorrected remainder was left in the post read.
    pub correction_capped: bool,
}

/// One tick's full record: the pre-correction instrument read
/// (solve OFF view of the posed frame), the per-pair
/// correction split, the post-correction read (re-measured in
/// the same tick after every correction), and the source
/// placement the corrections left behind.
#[derive(Debug, Clone, PartialEq)]
pub struct TickReport {
    /// Tick index (0-based, the sim's own counter).
    pub tick: u64,
    /// Instrument read before any correction this tick.
    pub pre: FrameRead,
    /// Per-pair correction split, declaration order.
    pub corrections: Vec<PairCorrection>,
    /// Instrument read after all corrections this tick.
    pub post: FrameRead,
    /// Source rig placement after this tick's corrections.
    pub source_placement: Placement,
}

impl TickReport {
    /// Deterministic serialization of the tick record.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = String::new();
        out.push_str(&format!(
            "{{\"tick\": {}, \"source_placement\": [{}, {}, {}], \"pre\": [",
            self.tick,
            fmt_f32(self.source_placement.translation.x),
            fmt_f32(self.source_placement.translation.y),
            fmt_f32(self.source_placement.rotation)
        ));
        for (i, read) in self.pre.pairs.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            push_pair_read(&mut out, read);
        }
        out.push_str("], \"corrections\": [");
        for (i, c) in self.corrections.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str("{\"name\": ");
            push_json_string(&mut out, &c.name);
            out.push_str(&format!(
                ", \"psd_weight\": {}, \"dent_mm\": {}, \"envelope_excess_mm\": {}, \"pushout_mm\": {}, \"correction_capped\": {}}}",
                fmt_f32(c.psd_weight),
                fmt_f32(c.dent_mm),
                fmt_f32(c.envelope_excess_mm),
                fmt_f32(c.pushout_mm),
                c.correction_capped
            ));
        }
        out.push_str("], \"post\": [");
        for (i, read) in self.post.pairs.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            push_pair_read(&mut out, read);
        }
        out.push_str("]}\n");
        out.into_bytes()
    }
}

/// The scene-level two-body solve: two evaluators plus the
/// resolved scene, stepped on the fixed step. One tick drives
/// both evaluators' frames from the caller's per-tick parameter
/// sets, ends both frames, then resolves contacts in
/// declaration order (PSD compliance, then residual push-out),
/// then exposes the tick's instrument reads.
///
/// Per-tick drive format (the contract lane C's clip pair
/// targets): for each rig, a slice of `(parameter name,
/// value)` pairs — exactly the evaluator's `set_param` surface
/// (`begin_frame` resets to defaults first, so a tick's slice
/// is the frame's complete non-default drive; an unknown name
/// refuses with the evaluator's TRG-EVAL-001 and the tick does
/// not count). Placement staging between ticks is the caller's
/// through `set_placements` / `set_source_placement`; the solve
/// itself only ever translates the SOURCE placement.
pub struct TwoBodySim {
    source: Evaluator,
    receiving: Evaluator,
    resolved: Vec<ResolvedContactPair>,
    placements: [Placement; 2],
    tick: u64,
    history: Vec<TickReport>,
}

impl TwoBodySim {
    /// Build the sim: evaluators over the two puppets, the
    /// scene resolved against them (slot + pinned-hash checks
    /// as in `TwoBodyScene::resolve`), placements staged from
    /// the artefact.
    pub fn new(
        source: Puppet,
        receiving: Puppet,
        scene: &TwoBodyScene,
        source_sha256: Option<&str>,
        receiving_sha256: Option<&str>,
    ) -> Result<TwoBodySim, RigError> {
        let resolved = scene.resolve(
            SceneModelInstance {
                slot: &scene.models[0].slot,
                puppet: &source,
                sha256: source_sha256,
            },
            SceneModelInstance {
                slot: &scene.models[1].slot,
                puppet: &receiving,
                sha256: receiving_sha256,
            },
        )?;
        Ok(TwoBodySim {
            source: Evaluator::new(source),
            receiving: Evaluator::new(receiving),
            resolved,
            placements: [scene.placements[0], scene.placements[1]],
            tick: 0,
            history: Vec::new(),
        })
    }

    /// The resolved pairs the sim solves, declaration order.
    pub fn resolved(&self) -> &[ResolvedContactPair] {
        &self.resolved
    }

    /// Current placements (source first).
    pub fn placements(&self) -> [Placement; 2] {
        self.placements
    }

    /// Stage both placements (caller staging between ticks).
    pub fn set_placements(&mut self, placements: [Placement; 2]) {
        self.placements = placements;
    }

    /// Stage the source placement only.
    pub fn set_source_placement(&mut self, placement: Placement) {
        self.placements[0] = placement;
    }

    /// The source evaluator (posed state of the latest tick).
    pub fn source(&self) -> &Evaluator {
        &self.source
    }

    /// The receiving evaluator (posed state of the latest tick).
    pub fn receiving(&self) -> &Evaluator {
        &self.receiving
    }

    /// Ticks completed.
    pub fn tick_count(&self) -> u64 {
        self.tick
    }

    /// The instrument read of the current posed state with the
    /// solve OFF (no dent, current placements): the before-read
    /// a caller takes without stepping the solve.
    pub fn measure_current(&self) -> FrameRead {
        measure_frame(
            &self.source,
            &self.receiving,
            &self.resolved,
            self.placements,
            &[],
        )
    }

    /// One tick: drive both frames, end both frames on the
    /// fixed step, resolve contacts in declaration order,
    /// re-measure, and record the tick.
    pub fn tick(
        &mut self,
        source_params: &[(&str, Vec2)],
        receiving_params: &[(&str, Vec2)],
    ) -> Result<TickReport, RigError> {
        self.source.begin_frame();
        for (name, value) in source_params {
            self.source.set_param(name, *value)?;
        }
        self.receiving.begin_frame();
        for (name, value) in receiving_params {
            self.receiving.set_param(name, *value)?;
        }
        self.source.end_frame(TWO_BODY_FIXED_STEP);
        self.receiving.end_frame(TWO_BODY_FIXED_STEP);

        let zeros: Vec<f32> = vec![0.0; self.resolved.len()];
        let pre = measure_frame(
            &self.source,
            &self.receiving,
            &self.resolved,
            self.placements,
            &zeros,
        );

        // Resolution, declaration order, exactly
        // CORRECTION_PASSES pass. Each pair reads its current
        // state (earlier pairs' corrections included), splits
        // compliance from push-out, and applies its push-out
        // to the source placement immediately.
        let mut dents = zeros.clone();
        let mut corrections = Vec::with_capacity(self.resolved.len());
        for _pass in 0..CORRECTION_PASSES {
            for i in 0..self.resolved.len() {
                let current = measure_pair(
                    &self.source,
                    &self.receiving,
                    &self.resolved[i],
                    self.placements,
                    dents[i],
                );
                let depth_mm = current.penetration_depth_mm;
                // (1) PSD compliance on the receiving surface.
                let (psd_weight, dent_mm, envelope_excess_mm) = self.compliance(i, depth_mm);
                dents[i] = dent_mm;
                // (2) Residual push-out of the source rig.
                let residual_mm = (depth_mm - dent_mm).max(0.0);
                let pushout_mm = residual_mm.min(MAX_PUSHOUT_MM_PER_TICK);
                let correction_capped = residual_mm > MAX_PUSHOUT_MM_PER_TICK;
                if pushout_mm > 0.0 {
                    let shift = current.normal.mul(pushout_mm);
                    self.placements[0].translation = self.placements[0].translation.add(shift);
                }
                if _pass == CORRECTION_PASSES - 1 {
                    corrections.push(PairCorrection {
                        name: self.resolved[i].pair.name.clone(),
                        psd_weight,
                        dent_mm,
                        envelope_excess_mm,
                        pushout_mm,
                        correction_capped,
                    });
                }
            }
        }

        let post = measure_frame(
            &self.source,
            &self.receiving,
            &self.resolved,
            self.placements,
            &dents,
        );
        let report = TickReport {
            tick: self.tick,
            pre,
            corrections,
            post,
            source_placement: self.placements[0],
        };
        self.tick += 1;
        self.history.push(report.clone());
        Ok(report)
    }

    /// The PSD compliance leg for one pair at one measured
    /// depth: (weight, dent mm, envelope excess mm) from the
    /// tranche-2 `psd_weights` law against the pair's family
    /// envelope. No binding, no region, or no link reads
    /// exactly (0, 0, 0) — the whole correction falls to
    /// push-out and the dent is reported as 0, never an error.
    fn compliance(&self, pair_index: usize, depth_mm: f32) -> (f32, f32, f32) {
        let resolved = &self.resolved[pair_index];
        let Some(region_index) = resolved.psd_region else {
            return (0.0, 0.0, 0.0);
        };
        let Some(decl) = self.receiving.model().softbody.as_ref() else {
            return (0.0, 0.0, 0.0);
        };
        let Some(region) = decl.regions.get(region_index) else {
            return (0.0, 0.0, 0.0);
        };
        let Some(link) = region.psd.as_ref() else {
            return (0.0, 0.0, 0.0);
        };
        let depth_m = depth_mm / 1000.0;
        let (press_depth_m, seat_depth_m, envelope_mm) =
            match resolved.pair.psd.as_ref().map(|b| b.family) {
                Some(PsdFamily::Press) => (depth_m, 0.0, link.press_max_depth_m * 1000.0),
                Some(PsdFamily::Seat) => (0.0, depth_m, link.seat_max_depth_m * 1000.0),
                None => return (0.0, 0.0, 0.0),
            };
        let (press_weight, seat_weight, excess_mm) =
            psd_weights(Some(link), press_depth_m, seat_depth_m);
        let weight = match resolved.pair.psd.as_ref().map(|b| b.family) {
            Some(PsdFamily::Press) => press_weight,
            Some(PsdFamily::Seat) => seat_weight,
            None => 0.0,
        };
        // dent = weight * envelope, evaluated in its exact
        // form: in envelope the weight law gives depth itself,
        // saturated it gives the envelope. (The literal product
        // weight * envelope_mm carries a float residue against
        // depth that would leak into the push-out leg.)
        let dent_mm = if depth_mm <= envelope_mm {
            depth_mm
        } else {
            envelope_mm
        };
        (weight, dent_mm, excess_mm)
    }

    /// Every tick record so far, in tick order.
    pub fn history(&self) -> &[TickReport] {
        &self.history
    }

    /// The run report over the post-correction reads of every
    /// tick so far (the after-read series).
    pub fn run_report(&self) -> RunReport {
        RunReport::from_frames(self.history.iter().map(|t| t.post.clone()).collect())
    }

    /// Deterministic bytes of the full tick history: the
    /// twin-run digest source (byte-identical across twin runs
    /// of the same drive).
    pub fn history_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for tick in &self.history {
            out.extend_from_slice(&tick.to_bytes());
        }
        out
    }

    /// SHA-256 of `history_bytes`.
    pub fn history_digest(&self) -> String {
        sha256_hex(&self.history_bytes())
    }
}

// ---------------------------------------------------------------------
// Lane C: two-body clip pair (piece 5a) + runtime contact gate
// (piece 5b).
//
// Clip pair format (`two-body-clip-pair/1`): two synchronized
// per-rig INP parameter tracks plus an optional per-tick source
// placement track (the staging / sway carrier). A tick's param
// list is that tick's COMPLETE non-default drive for its rig
// (`TwoBodySim::tick` resets to defaults first); names are the
// model's own INP parameter names and an unknown name refuses
// with the evaluator's TRG-EVAL-001 at play time. The step rate
// is fixed at `TWO_BODY_FIXED_STEP` (1/60 s, 60 Hz) — the format
// carries the rate as data and refuses any other value, so a
// clip pair can never silently run on a different clock than
// the solve it drives.
//
// Serialization follows the lane-A artefact discipline:
// hand-written deterministic writer (fixed field order,
// shortest-round-trip f32, -0.0 normalized), save -> load ->
// save byte-identical, content hash = SHA-256 of the bytes.
// Refusals stay in the TRG-TWB family: 001 for structure
// (version, track-length mismatch, malformed entries), 003 for
// semantic violations (non-finite values, duplicate parameter
// in one tick).
//
// The contact gate is a pure library function over a
// `RunReport` plus the scene's declared bands: per pair,
// contact mean <= 2 mm AND contact max <= 5 mm (the two-body
// proof's SHOULD gate-1 bands), and penetration max <= the
// pair's declared `PenetrationTolerance` value. The tolerance's
// ratification status is carried into the verdict: a run that
// passes every criterion against a PROPOSED tolerance reports
// `PassAgainstProposed`, never a ratified `Pass`.
// ---------------------------------------------------------------------

/// The clip-pair artefact format identifier, version 1.
pub const TWO_BODY_CLIP_PAIR_FORMAT: &str = "two-body-clip-pair/1";
/// The clip pair's fixed step rate, Hz (the step is
/// `TWO_BODY_FIXED_STEP` = 1/60 s).
pub const CLIP_PAIR_STEP_RATE_HZ: u32 = 60;
/// Cap on ticks in one clip pair (bounded work).
pub const MAX_CLIP_PAIR_TICKS: usize = 10_000;
/// Cap on driven parameters for one rig in one tick.
pub const MAX_CLIP_PARAMS_PER_TICK: usize = 256;
/// Gate band: maximum allowed mean contact error, mm (the
/// proof's SHOULD gate-1 mean band).
pub const GATE_CONTACT_MEAN_MAX_MM: f32 = 2.0;
/// Gate band: maximum allowed maximum contact error, mm (the
/// proof's SHOULD gate-1 max band).
pub const GATE_CONTACT_MAX_MAX_MM: f32 = 5.0;

/// One tick's drive for one rig: ordered (parameter name,
/// value) pairs — exactly the `TwoBodySim::tick` slice content.
pub type ClipTickParams = Vec<(String, Vec2)>;

/// A frozen two-body clip pair (`two-body-clip-pair/1`): two
/// synchronized per-rig INP parameter tracks of equal length,
/// plus an optional per-tick source placement track.
#[derive(Debug, Clone, PartialEq)]
pub struct TwoBodyClipPair {
    /// Clip-pair name.
    pub name: String,
    /// Source rig's per-tick parameter drive.
    pub source_track: Vec<ClipTickParams>,
    /// Receiving rig's per-tick parameter drive (same length
    /// as `source_track`; a mismatch refuses at parse).
    pub receiving_track: Vec<ClipTickParams>,
    /// Optional per-tick source placement track (the staging /
    /// sway carrier): one entry per tick, `None` entries leave
    /// the source placement as the previous tick left it.
    pub source_placements: Option<Vec<Option<Placement>>>,
}

impl TwoBodyClipPair {
    /// Number of ticks in the clip pair (the loop length).
    pub fn tick_count(&self) -> usize {
        self.source_track.len()
    }

    /// Parse and validate a clip-pair artefact.
    pub fn parse(bytes: &[u8]) -> Result<Self, RigError> {
        let text =
            std::str::from_utf8(bytes).map_err(|_| structural("clip pair is not valid UTF-8"))?;
        let doc: Value = serde_json::from_str(text)
            .map_err(|e| structural(format!("clip pair JSON invalid: {e}")))?;
        let root = doc
            .as_object()
            .ok_or_else(|| structural("clip pair root is not an object"))?;
        let format = req_str(root, "format")?;
        if format != TWO_BODY_CLIP_PAIR_FORMAT {
            return Err(structural(format!(
                "format '{format}' is not '{TWO_BODY_CLIP_PAIR_FORMAT}' (version mismatch)"
            )));
        }
        let name = req_str(root, "name")?.to_owned();
        if name.is_empty() {
            return Err(structural("clip pair name is empty"));
        }
        let rate = root
            .get("step_rate_hz")
            .and_then(Value::as_u64)
            .ok_or_else(|| structural("clip pair step_rate_hz missing or not an integer"))?;
        if rate != u64::from(CLIP_PAIR_STEP_RATE_HZ) {
            return Err(structural(format!(
                "clip pair step_rate_hz {rate} is not {CLIP_PAIR_STEP_RATE_HZ} (the fixed step)"
            )));
        }
        let ticks = root
            .get("ticks")
            .and_then(Value::as_u64)
            .ok_or_else(|| structural("clip pair ticks missing or not an integer"))?
            as usize;
        if ticks == 0 || ticks > MAX_CLIP_PAIR_TICKS {
            return Err(structural(format!(
                "clip pair tick count {ticks} outside 1..={MAX_CLIP_PAIR_TICKS}"
            )));
        }
        let source_track = parse_param_track(root, "source_track", ticks)?;
        let receiving_track = parse_param_track(root, "receiving_track", ticks)?;
        let source_placements = match root.get("source_placements") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let arr = v.as_array().ok_or_else(|| {
                    structural("clip pair source_placements is not an array or null")
                })?;
                if arr.len() != ticks {
                    return Err(structural(format!(
                        "clip pair source_placements length {} does not match tick count {ticks} (track-length mismatch)",
                        arr.len()
                    )));
                }
                let mut out = Vec::with_capacity(ticks);
                for value in arr {
                    if value.is_null() {
                        out.push(None);
                        continue;
                    }
                    let obj = value.as_object().ok_or_else(|| {
                        structural("clip pair placement entry is not an object or null")
                    })?;
                    let translation = req_vec2(obj, "translation")?;
                    let rotation = finite(req_f32(obj, "rotation")?, "placement rotation")?;
                    finite(translation.x, "placement translation x")?;
                    finite(translation.y, "placement translation y")?;
                    out.push(Some(Placement {
                        rotation,
                        translation,
                    }));
                }
                Some(out)
            }
        };
        Ok(Self {
            name,
            source_track,
            receiving_track,
            source_placements,
        })
    }

    /// Serialize deterministically: fixed field order, floats
    /// in Rust's shortest-round-trip form. `parse(to_bytes())`
    /// returns an equal clip pair and a second `to_bytes()` is
    /// byte-identical to the first.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = String::new();
        out.push_str("{\n");
        field_str(&mut out, 1, "format", TWO_BODY_CLIP_PAIR_FORMAT, true);
        field_str(&mut out, 1, "name", &self.name, true);
        indent(&mut out, 1);
        out.push_str(&format!("\"step_rate_hz\": {CLIP_PAIR_STEP_RATE_HZ},\n"));
        indent(&mut out, 1);
        out.push_str(&format!("\"ticks\": {},\n", self.tick_count()));
        push_param_track(&mut out, "source_track", &self.source_track, true);
        push_param_track(&mut out, "receiving_track", &self.receiving_track, true);
        indent(&mut out, 1);
        out.push_str("\"source_placements\": ");
        match &self.source_placements {
            None => out.push_str("null\n"),
            Some(placements) => {
                out.push_str("[\n");
                for (i, entry) in placements.iter().enumerate() {
                    indent(&mut out, 2);
                    match entry {
                        None => out.push_str("null"),
                        Some(p) => out.push_str(&format!(
                            "{{\"translation\": [{}, {}], \"rotation\": {}}}",
                            fmt_f32(p.translation.x),
                            fmt_f32(p.translation.y),
                            fmt_f32(p.rotation)
                        )),
                    }
                    if i + 1 < placements.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                indent(&mut out, 1);
                out.push_str("]\n");
            }
        }
        out.push_str("}\n");
        out.into_bytes()
    }

    /// Content hash of the clip pair: SHA-256 hex of the
    /// deterministic serialized bytes.
    pub fn content_hash(&self) -> String {
        sha256_hex(&self.to_bytes())
    }

    /// Play the clip pair into a sim, tick by tick: stage the
    /// tick's source placement (when the placement track
    /// carries one), then tick the sim with the tick's two
    /// parameter slices. Returns the sim's tick reports for
    /// this play (also retained in `sim.history()`).
    pub fn play(&self, sim: &mut TwoBodySim) -> Result<Vec<TickReport>, RigError> {
        let mut reports = Vec::with_capacity(self.tick_count());
        for tick in 0..self.tick_count() {
            if let Some(placements) = &self.source_placements {
                if let Some(placement) = placements[tick] {
                    sim.set_source_placement(placement);
                }
            }
            let source_params: Vec<(&str, Vec2)> = self.source_track[tick]
                .iter()
                .map(|(name, value)| (name.as_str(), *value))
                .collect();
            let receiving_params: Vec<(&str, Vec2)> = self.receiving_track[tick]
                .iter()
                .map(|(name, value)| (name.as_str(), *value))
                .collect();
            reports.push(sim.tick(&source_params, &receiving_params)?);
        }
        Ok(reports)
    }
}

fn parse_param_track(
    root: &serde_json::Map<String, Value>,
    key: &str,
    ticks: usize,
) -> Result<Vec<ClipTickParams>, RigError> {
    let arr = req_array(root, key)?;
    if arr.len() != ticks {
        return Err(structural(format!(
            "clip pair {key} length {} does not match tick count {ticks} (track-length mismatch)",
            arr.len()
        )));
    }
    let mut out = Vec::with_capacity(ticks);
    for (tick, value) in arr.iter().enumerate() {
        let entries = value
            .as_array()
            .ok_or_else(|| structural(format!("clip pair {key} tick {tick} is not an array")))?;
        if entries.len() > MAX_CLIP_PARAMS_PER_TICK {
            return Err(structural(format!(
                "clip pair {key} tick {tick} drives {} parameters, over the cap {MAX_CLIP_PARAMS_PER_TICK}",
                entries.len()
            )));
        }
        let mut params: ClipTickParams = Vec::with_capacity(entries.len());
        for entry in entries {
            let pair = entry.as_array().ok_or_else(|| {
                structural(format!(
                    "clip pair {key} tick {tick} parameter entry is not a [name, [x, y]] pair"
                ))
            })?;
            if pair.len() != 2 {
                return Err(structural(format!(
                    "clip pair {key} tick {tick} parameter entry must have 2 components"
                )));
            }
            let name = pair[0].as_str().ok_or_else(|| {
                structural(format!(
                    "clip pair {key} tick {tick} parameter name is not a string"
                ))
            })?;
            if name.is_empty() {
                return Err(structural(format!(
                    "clip pair {key} tick {tick} parameter name is empty"
                )));
            }
            let components = pair[1].as_array().ok_or_else(|| {
                structural(format!(
                    "clip pair {key} tick {tick} parameter '{name}' value is not a [x, y] pair"
                ))
            })?;
            if components.len() != 2 {
                return Err(structural(format!(
                    "clip pair {key} tick {tick} parameter '{name}' value must have 2 components"
                )));
            }
            let x = finite(
                as_f32(&components[0], "parameter value x")?,
                "parameter value x",
            )?;
            let y = finite(
                as_f32(&components[1], "parameter value y")?,
                "parameter value y",
            )?;
            if params.iter().any(|(n, _)| n == name) {
                return Err(semantic(format!(
                    "clip pair {key} tick {tick} drives parameter '{name}' twice"
                )));
            }
            params.push((name.to_owned(), Vec2::new(x, y)));
        }
        out.push(params);
    }
    Ok(out)
}

fn push_param_track(out: &mut String, key: &str, track: &[ClipTickParams], comma: bool) {
    indent(out, 1);
    out.push_str(&format!("\"{key}\": [\n"));
    for (tick, params) in track.iter().enumerate() {
        indent(out, 2);
        out.push('[');
        for (i, (name, value)) in params.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push('[');
            push_json_string(out, name);
            out.push_str(&format!(", [{}, {}]]", fmt_f32(value.x), fmt_f32(value.y)));
        }
        out.push(']');
        if tick + 1 < track.len() {
            out.push(',');
        }
        out.push('\n');
    }
    indent(out, 1);
    out.push(']');
    if comma {
        out.push(',');
    }
    out.push('\n');
}

/// The contact gate's overall verdict. `PassAgainstProposed`
/// is a pass in every criterion whose penetration leg was
/// judged against a PROPOSED (unratified) tolerance — reported
/// distinctly, never as a ratified pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateStatus {
    /// Every criterion passed and every penetration tolerance
    /// consulted was ratified.
    Pass,
    /// Every criterion passed, but at least one pair's
    /// penetration tolerance is merely proposed.
    PassAgainstProposed,
    /// At least one criterion failed.
    Fail,
}

impl GateStatus {
    /// The verdict's record spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            GateStatus::Pass => "PASS",
            GateStatus::PassAgainstProposed => "PASS-AGAINST-PROPOSED",
            GateStatus::Fail => "FAIL",
        }
    }
}

/// One pair's gate outcome: the measured aggregates, the band
/// each was judged against, and the per-criterion results.
#[derive(Debug, Clone, PartialEq)]
pub struct PairGate {
    /// Pair name (declaration order).
    pub name: String,
    /// Measured mean contact error, mm.
    pub contact_mean_mm: f32,
    /// Measured maximum contact error, mm.
    pub contact_max_mm: f32,
    /// Measured maximum penetration depth, mm.
    pub penetration_max_mm: f32,
    /// Contact-mean criterion (<= `GATE_CONTACT_MEAN_MAX_MM`).
    pub contact_mean_ok: bool,
    /// Contact-max criterion (<= `GATE_CONTACT_MAX_MAX_MM`).
    pub contact_max_ok: bool,
    /// Penetration criterion (<= the pair's declared tolerance
    /// value).
    pub penetration_ok: bool,
    /// The penetration tolerance value judged against, mm.
    pub penetration_limit_mm: f32,
    /// The tolerance's ratification status, carried into the
    /// verdict.
    pub penetration_status: ToleranceStatus,
    /// First frame holding this pair's maximum contact error.
    pub worst_contact_frame: Option<usize>,
    /// First frame holding this pair's maximum penetration.
    pub worst_penetration_frame: Option<usize>,
    /// True when every criterion for this pair passed.
    pub passed: bool,
}

/// The contact gate's report over one run: per-pair outcomes
/// plus the overall verdict and the run's worst frame (the
/// frame holding the maximum penetration, from the run
/// report).
#[derive(Debug, Clone, PartialEq)]
pub struct ContactGateReport {
    /// Per-pair outcomes, in declaration order.
    pub pairs: Vec<PairGate>,
    /// Overall verdict (see `GateStatus`).
    pub status: GateStatus,
    /// The run's worst frame (maximum penetration; first such
    /// frame on a tie), or `None` for an empty run.
    pub worst_frame: Option<usize>,
}

/// The runtime contact gate: judge a run report against the
/// scene's declared bands. Per pair — contact mean <=
/// `GATE_CONTACT_MEAN_MAX_MM` and contact max <=
/// `GATE_CONTACT_MAX_MAX_MM` (the proof's SHOULD gate-1
/// bands), and penetration max <= the pair's declared
/// `PenetrationTolerance` value, whose status is carried into
/// the verdict. Pure: reads the report and the scene, mutates
/// nothing, and applies to any run report — a solve-OFF
/// before-read series or a solve-ON after-read series alike.
pub fn contact_gate(report: &RunReport, scene: &TwoBodyScene) -> ContactGateReport {
    let mut pairs = Vec::with_capacity(report.pairs.len());
    let mut any_fail = false;
    let mut any_proposed = false;
    for (i, summary) in report.pairs.iter().enumerate() {
        let declared = scene.pairs.iter().find(|p| p.name == summary.name);
        let (limit, status) = match declared {
            Some(pair) => (pair.penetration.value_mm, pair.penetration.status),
            // A summary with no matching declaration cannot be
            // judged against a declared tolerance: fail closed
            // with a zero limit rather than inventing one.
            None => (0.0, ToleranceStatus::Proposed),
        };
        if status == ToleranceStatus::Proposed {
            any_proposed = true;
        }
        let contact_mean_ok = summary.contact_mean_mm <= GATE_CONTACT_MEAN_MAX_MM;
        let contact_max_ok = summary.contact_max_mm <= GATE_CONTACT_MAX_MAX_MM;
        let penetration_ok = summary.penetration_max_mm <= limit;
        let passed = contact_mean_ok && contact_max_ok && penetration_ok;
        if !passed {
            any_fail = true;
        }
        let mut worst_contact_frame = None;
        let mut worst_penetration_frame = None;
        for (fi, frame) in report.frames.iter().enumerate() {
            if let Some(read) = frame.pairs.get(i) {
                if read.contact_error_mm >= summary.contact_max_mm && worst_contact_frame.is_none()
                {
                    worst_contact_frame = Some(fi);
                }
                if read.penetration_depth_mm >= summary.penetration_max_mm
                    && summary.penetration_max_mm > 0.0
                    && worst_penetration_frame.is_none()
                {
                    worst_penetration_frame = Some(fi);
                }
            }
        }
        pairs.push(PairGate {
            name: summary.name.clone(),
            contact_mean_mm: summary.contact_mean_mm,
            contact_max_mm: summary.contact_max_mm,
            penetration_max_mm: summary.penetration_max_mm,
            contact_mean_ok,
            contact_max_ok,
            penetration_ok,
            penetration_limit_mm: limit,
            penetration_status: status,
            worst_contact_frame,
            worst_penetration_frame,
            passed,
        });
    }
    let status = if any_fail {
        GateStatus::Fail
    } else if any_proposed {
        GateStatus::PassAgainstProposed
    } else {
        GateStatus::Pass
    };
    ContactGateReport {
        pairs,
        status,
        worst_frame: report.worst_frame,
    }
}
