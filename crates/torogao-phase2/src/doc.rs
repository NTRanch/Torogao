//! The editor document (`torogao-editor-doc/1`): the
//! data the Phase 2 editor commands mutate. A rig
//! (bones), a mesh's authoring-relevant vertices
//! (positions + skin weights), corrective shapes, IK
//! constraints (the Phase 1 compiler-solved forms), and
//! an embedded Phase 1 blend spec the editor can retime.
//! All values are integer milli-units, like the Phase 1
//! blending core, so an exported artefact is exact.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use torogao_phase1::blend::{BlendSpec, IkConstraint};

pub const DOC_FORMAT: &str = "torogao-editor-doc/1";

/// Bounded work (Tiger Style): the document's size caps.
pub const MAX_BONES: usize = 4096;
pub const MAX_VERTICES: usize = 1_048_576;
pub const MAX_CORRECTIVES: usize = 4096;

/// One rig bone: a name, an optional parent bone name,
/// and a length in milli-units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bone {
    pub name: String,
    pub parent: Option<String>,
    pub len_milli: i64,
}

/// One authoring vertex: position in milli-units and
/// skin weights (bone name -> weight milli, 0..=1000).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vertex {
    pub name: String,
    pub region: String,
    pub pos_milli: [i64; 3],
    pub weights: BTreeMap<String, i64>,
}

/// One corrective shape: for a named pose, a channel's
/// delta in milli-units (Phase 2 corrective authoring).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Corrective {
    pub name: String,
    pub pose: String,
    pub channel: String,
    pub delta_milli: i64,
}

/// The editor document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditorDoc {
    pub format: String,
    pub name: String,
    pub bones: Vec<Bone>,
    pub vertices: Vec<Vertex>,
    #[serde(default)]
    pub correctives: Vec<Corrective>,
    #[serde(default)]
    pub ik: Vec<IkConstraint>,
    #[serde(default)]
    pub blend: Option<BlendSpec>,
}

/// A refusal by name from the editor core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorRefusal {
    pub kind: &'static str,
    pub message: String,
}

impl EditorRefusal {
    pub fn new(kind: &'static str, message: String) -> Self {
        EditorRefusal { kind, message }
    }
}

impl std::fmt::Display for EditorRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "REFUSED {}: {}", self.kind, self.message)
    }
}

impl std::error::Error for EditorRefusal {}

impl EditorDoc {
    pub fn parse(text: &str) -> Result<EditorDoc, EditorRefusal> {
        let doc: EditorDoc = serde_json::from_str(text).map_err(|e| {
            EditorRefusal::new("MalformedDoc", format!("not a {DOC_FORMAT} document: {e}"))
        })?;
        if doc.format != DOC_FORMAT {
            return Err(EditorRefusal::new(
                "MalformedDoc",
                format!("format is {:?}, expected {DOC_FORMAT:?}", doc.format),
            ));
        }
        doc.validate()?;
        Ok(doc)
    }

    pub fn validate(&self) -> Result<(), EditorRefusal> {
        if self.bones.len() > MAX_BONES {
            return Err(EditorRefusal::new(
                "DocTooLarge",
                format!("{} bones exceeds the {MAX_BONES} bound", self.bones.len()),
            ));
        }
        if self.vertices.len() > MAX_VERTICES {
            return Err(EditorRefusal::new(
                "DocTooLarge",
                format!(
                    "{} vertices exceeds the {MAX_VERTICES} bound",
                    self.vertices.len()
                ),
            ));
        }
        if self.correctives.len() > MAX_CORRECTIVES {
            return Err(EditorRefusal::new(
                "DocTooLarge",
                format!(
                    "{} correctives exceeds the {MAX_CORRECTIVES} bound",
                    self.correctives.len()
                ),
            ));
        }
        let mut bone_names: Vec<&str> = Vec::new();
        for bone in &self.bones {
            if bone_names.contains(&bone.name.as_str()) {
                return Err(EditorRefusal::new(
                    "DuplicateBone",
                    format!("bone {:?} is declared twice", bone.name),
                ));
            }
            if bone.len_milli <= 0 {
                return Err(EditorRefusal::new(
                    "InvalidBone",
                    format!("bone {:?}: length must be positive", bone.name),
                ));
            }
            if let Some(parent) = &bone.parent {
                if !bone_names.contains(&parent.as_str()) {
                    return Err(EditorRefusal::new(
                        "UnknownParent",
                        format!(
                            "bone {:?}: parent {parent:?} is not declared before it",
                            bone.name
                        ),
                    ));
                }
            }
            bone_names.push(bone.name.as_str());
        }
        let mut vertex_names: Vec<&str> = Vec::new();
        for vertex in &self.vertices {
            if vertex_names.contains(&vertex.name.as_str()) {
                return Err(EditorRefusal::new(
                    "DuplicateVertex",
                    format!("vertex {:?} is declared twice", vertex.name),
                ));
            }
            vertex_names.push(vertex.name.as_str());
            for (bone, weight) in &vertex.weights {
                if !bone_names.contains(&bone.as_str()) {
                    return Err(EditorRefusal::new(
                        "UnknownWeightBone",
                        format!(
                            "vertex {:?}: weight names unknown bone {bone:?}",
                            vertex.name
                        ),
                    ));
                }
                if !(0..=1000).contains(weight) {
                    return Err(EditorRefusal::new(
                        "WeightOutOfRange",
                        format!(
                            "vertex {:?}: weight {weight} for {bone:?} is outside 0..=1000",
                            vertex.name
                        ),
                    ));
                }
            }
        }
        let mut corrective_names: Vec<&str> = Vec::new();
        for corrective in &self.correctives {
            if corrective_names.contains(&corrective.name.as_str()) {
                return Err(EditorRefusal::new(
                    "DuplicateCorrective",
                    format!("corrective {:?} is declared twice", corrective.name),
                ));
            }
            corrective_names.push(corrective.name.as_str());
        }
        if let Some(blend) = &self.blend {
            blend.validate().map_err(|r| {
                EditorRefusal::new("InvalidBlend", format!("embedded blend spec: {r}"))
            })?;
        }
        Ok(())
    }

    /// The canonical artefact bytes of this document.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let value = serde_json::to_value(self).unwrap_or(serde_json::Value::Null);
        crate::canonical_json(&value)
    }

    /// The artefact identity: SHA-256 over the canonical
    /// bytes. Byte-identical documents hash identically
    /// on every face and in every process.
    pub fn hash(&self) -> String {
        crate::sha256_hex(&self.canonical_bytes())
    }

    pub fn bone(&self, name: &str) -> Option<&Bone> {
        self.bones.iter().find(|b| b.name == name)
    }
}

/// The document's digest sections (cure C-1(b)): the
/// document hash is recomposed from per-section
/// canonical bytes, and a command recomputes only the
/// sections it dirties. The section set is the grill's
/// naming: header (format + name), rig (bones), weights
/// (vertices — positions and skin weights live on the
/// vertex records), correctives, IK, blend layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocSection {
    Header,
    Rig,
    Weights,
    Correctives,
    Ik,
    Blend,
}

/// Dirty-section bitmask over [`DocSection`].
pub type DirtySections = u8;

pub const SECTION_HEADER: DirtySections = 1 << 0;
pub const SECTION_RIG: DirtySections = 1 << 1;
pub const SECTION_WEIGHTS: DirtySections = 1 << 2;
pub const SECTION_CORRECTIVES: DirtySections = 1 << 3;
pub const SECTION_IK: DirtySections = 1 << 4;
pub const SECTION_BLEND: DirtySections = 1 << 5;
pub const SECTION_ALL: DirtySections = SECTION_HEADER
    | SECTION_RIG
    | SECTION_WEIGHTS
    | SECTION_CORRECTIVES
    | SECTION_IK
    | SECTION_BLEND;

impl DocSection {
    pub fn bit(self) -> DirtySections {
        match self {
            DocSection::Header => SECTION_HEADER,
            DocSection::Rig => SECTION_RIG,
            DocSection::Weights => SECTION_WEIGHTS,
            DocSection::Correctives => SECTION_CORRECTIVES,
            DocSection::Ik => SECTION_IK,
            DocSection::Blend => SECTION_BLEND,
        }
    }
}

fn json_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// Canonical bytes of the bones array, written directly
/// from the typed records (keys sorted at every depth,
/// no insignificant whitespace) — byte-identical to
/// `canonical_json(to_value(bones))`, without building
/// the intermediate value tree. Pinned by the C-1
/// digest-equality test in `tests/gates.rs`.
pub(crate) fn bones_canonical_bytes(bones: &[Bone]) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(b'[');
    for (i, bone) in bones.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"len_milli\":");
        out.extend_from_slice(bone.len_milli.to_string().as_bytes());
        out.extend_from_slice(b",\"name\":");
        out.extend_from_slice(json_string(&bone.name).as_bytes());
        out.extend_from_slice(b",\"parent\":");
        match &bone.parent {
            Some(parent) => out.extend_from_slice(json_string(parent).as_bytes()),
            None => out.extend_from_slice(b"null"),
        }
        out.push(b'}');
    }
    out.push(b']');
    out
}

/// Canonical bytes of the vertices array; same contract
/// as [`bones_canonical_bytes`]. Vertex keys sorted:
/// name, pos_milli, region, weights (the weights map is
/// a `BTreeMap`, already key-sorted).
pub(crate) fn vertices_canonical_bytes(vertices: &[Vertex]) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(b'[');
    for (i, vertex) in vertices.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"name\":");
        out.extend_from_slice(json_string(&vertex.name).as_bytes());
        out.extend_from_slice(b",\"pos_milli\":[");
        for (j, component) in vertex.pos_milli.iter().enumerate() {
            if j > 0 {
                out.push(b',');
            }
            out.extend_from_slice(component.to_string().as_bytes());
        }
        out.extend_from_slice(b"],\"region\":");
        out.extend_from_slice(json_string(&vertex.region).as_bytes());
        out.extend_from_slice(b",\"weights\":{");
        for (j, (bone, weight)) in vertex.weights.iter().enumerate() {
            if j > 0 {
                out.push(b',');
            }
            out.extend_from_slice(json_string(bone).as_bytes());
            out.push(b':');
            out.extend_from_slice(weight.to_string().as_bytes());
        }
        out.extend_from_slice(b"}}");
    }
    out.push(b']');
    out
}

/// `rig.variant` payload: name a variant, optionally add
/// a bone, optionally rescale one bone's length.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RigVariant {
    pub suffix: String,
    #[serde(default)]
    pub add_bone: Option<Bone>,
    #[serde(default)]
    pub scale_bone: Option<ScaleBone>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScaleBone {
    pub name: String,
    pub len_milli: i64,
}

/// `gizmo.move` payload: translate every vertex of a
/// region by a milli-unit delta — the viewport mesh
/// gizmo as a named command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GizmoMove {
    pub region: String,
    pub delta_milli: [i64; 3],
}

/// `weights.paint` payload: set one bone's weight on
/// every vertex of a region — interactive weight
/// painting as a named command (a stroke is data).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeightsPaint {
    pub bone: String,
    pub region: String,
    pub weight_milli: i64,
}

/// `blend.retime` payload: scale the embedded blend
/// spec's timebase by `factor_milli / 1000`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlendRetime {
    pub factor_milli: i64,
}
