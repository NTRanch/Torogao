//! The Phase 2 editor command stack (DESIGN §3.1, §6
//! Phase 2): every editor mutation is a named command
//! executed through this stack, which owns the document,
//! the undo/redo history, and the op-log. The op-log is
//! a persistent artefact: written by one process, it can
//! be loaded by a second, separate process, which
//! replays it to the identical document and can undo
//! commands the first process executed (cross-process
//! op-log continuity, Phase 1 residual 5).
//!
//! Cure C-1 (Phase 2 grill, closure-completing): the
//! history stores DELTA records — each command's minimal
//! before-image of the fields it touches — not document
//! clones, and the document identity is an INCREMENTAL
//! digest: per-section canonical bytes (rig / weights /
//! correctives / IK / blend, plus the header) are cached
//! and recomputed only for the sections a command
//! dirties, then recomposed into the document hash. The
//! digest DEFINITION is unchanged — the hash is still
//! SHA-256 over the document's canonical bytes, byte for
//! byte — only its computation cost changed, so every
//! hash in the landed battery, continuity, and op-log
//! evidence reproduces byte-identically under this path.
//!
//! Bounds (Tiger Style): history is capped at
//! [`MAX_HISTORY`] delta records; the op-log at
//! [`MAX_OP_LOG`] entries; both caps refuse by name
//! rather than growing without bound.

use torogao_phase1::blend::{BlendSpec, IkConstraint};

use crate::doc::{
    BlendRetime, Corrective, DirtySections, EditorDoc, EditorRefusal, GizmoMove, RigVariant,
    SECTION_ALL, SECTION_BLEND, SECTION_CORRECTIVES, SECTION_HEADER, SECTION_IK, SECTION_RIG,
    SECTION_WEIGHTS, WeightsPaint, bones_canonical_bytes, vertices_canonical_bytes,
};
use crate::register_bind::{RegisterBind, bind};
use crate::{canonical_json, sha256_hex};

/// The Phase 2 capability census: the named commands
/// every face (code / CLI / TUI / GUI / MCP) must carry,
/// identically.
pub const CAPABILITIES: [&str; 12] = [
    "doc.new",
    "rig.variant",
    "gizmo.move",
    "weights.paint",
    "corrective.author",
    "ik.author",
    "blend.retime",
    "register.bind",
    "doc.undo",
    "doc.redo",
    "doc.export",
    "viewport.describe",
];

/// The undo/redo history bound, in delta records
/// (cure C-1(a): the bound stands, now bounding deltas).
pub const MAX_HISTORY: usize = 256;

/// The op-log bound, in entries.
pub const MAX_OP_LOG: usize = 100_000;

/// One named command against the editor stack.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    DocNew(EditorDoc),
    RigVariant(RigVariant),
    GizmoMove(GizmoMove),
    WeightsPaint(WeightsPaint),
    CorrectiveAuthor(Corrective),
    IkAuthor(IkConstraint),
    BlendRetime(BlendRetime),
    RegisterBind(RegisterBind),
    Undo,
    Redo,
    Export,
    ViewportDescribe,
}

impl Command {
    pub fn name(&self) -> &'static str {
        match self {
            Command::DocNew(_) => "doc.new",
            Command::RigVariant(_) => "rig.variant",
            Command::GizmoMove(_) => "gizmo.move",
            Command::WeightsPaint(_) => "weights.paint",
            Command::CorrectiveAuthor(_) => "corrective.author",
            Command::IkAuthor(_) => "ik.author",
            Command::BlendRetime(_) => "blend.retime",
            Command::RegisterBind(_) => "register.bind",
            Command::Undo => "doc.undo",
            Command::Redo => "doc.redo",
            Command::Export => "doc.export",
            Command::ViewportDescribe => "viewport.describe",
        }
    }

    /// The command's payload as canonical JSON text
    /// (empty for payload-free commands). This is the
    /// text the op-log records, so a replay re-issues
    /// the identical command.
    pub fn payload_text(&self) -> String {
        let value = match self {
            Command::DocNew(p) => serde_json::to_value(p),
            Command::RigVariant(p) => serde_json::to_value(p),
            Command::GizmoMove(p) => serde_json::to_value(p),
            Command::WeightsPaint(p) => serde_json::to_value(p),
            Command::CorrectiveAuthor(p) => serde_json::to_value(p),
            Command::IkAuthor(p) => serde_json::to_value(p),
            Command::BlendRetime(p) => serde_json::to_value(p),
            Command::RegisterBind(p) => serde_json::to_value(p),
            Command::Undo | Command::Redo | Command::Export | Command::ViewportDescribe => {
                return String::new();
            }
        };
        match value {
            Ok(v) => String::from_utf8(canonical_json(&v)).unwrap_or_default(),
            Err(_) => String::new(),
        }
    }

    /// Rebuild a command from its census name and its
    /// recorded payload text (the op-log replay route).
    pub fn from_name_payload(name: &str, payload: &str) -> Result<Command, String> {
        fn parse<T: serde::de::DeserializeOwned>(payload: &str) -> Result<T, String> {
            serde_json::from_str(payload).map_err(|e| format!("malformed payload for command: {e}"))
        }
        match name {
            "doc.new" => Ok(Command::DocNew(parse(payload)?)),
            "rig.variant" => Ok(Command::RigVariant(parse(payload)?)),
            "gizmo.move" => Ok(Command::GizmoMove(parse(payload)?)),
            "weights.paint" => Ok(Command::WeightsPaint(parse(payload)?)),
            "corrective.author" => Ok(Command::CorrectiveAuthor(parse(payload)?)),
            "ik.author" => Ok(Command::IkAuthor(parse(payload)?)),
            "blend.retime" => Ok(Command::BlendRetime(parse(payload)?)),
            "register.bind" => Ok(Command::RegisterBind(parse(payload)?)),
            "doc.undo" => Ok(Command::Undo),
            "doc.redo" => Ok(Command::Redo),
            "doc.export" => Ok(Command::Export),
            "viewport.describe" => Ok(Command::ViewportDescribe),
            _ => Err(format!("unknown command: {name}")),
        }
    }

    fn is_mutation(&self) -> bool {
        !matches!(
            self,
            Command::Export
                | Command::ViewportDescribe
                | Command::RegisterBind(_)
                | Command::Undo
                | Command::Redo
        )
    }
}

/// The outcome of one command: its capability name, a
/// digest, and the canonical one-line rendering every
/// face prints.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub capability: &'static str,
    pub digest: String,
    pub line: String,
}

/// One op-log entry: sequence, command name, payload
/// text, and the document hash after execution (empty
/// when no document exists yet).
#[derive(Debug, Clone, PartialEq)]
pub struct OpEntry {
    pub seq: u64,
    pub name: String,
    pub payload: String,
    pub doc_hash: String,
}

/// The minimal before-image of the fields one command
/// touches (cure C-1(a)). Undo applies the before-image;
/// redo re-executes the recorded command, which is
/// deterministic, so no after-image is stored.
#[derive(Debug, Clone)]
enum BeforeImage {
    /// `doc.new` replaces the whole document: the
    /// before-image is the previous document (or none).
    WholeDoc(Option<EditorDoc>),
    RigVariant {
        old_name: String,
        added_bone_index: Option<usize>,
        scaled_bone: Option<(usize, i64)>,
    },
    GizmoMove {
        old_positions: Vec<(usize, [i64; 3])>,
    },
    WeightsPaint {
        bone: String,
        old_weights: Vec<(usize, Option<i64>)>,
    },
    CorrectiveAuthor {
        index: usize,
    },
    IkAuthor {
        index: usize,
    },
    /// `blend.retime` rewrites the blend section's
    /// timebase: the before-image is the previous blend
    /// spec (the section it touches, nothing else).
    BlendRetime {
        old_blend: Option<BlendSpec>,
    },
}

/// One delta history record: the command, its
/// before-image, and the sections it dirtied (so undo
/// and redo refresh exactly those digest sections).
#[derive(Debug, Clone)]
struct HistoryEntry {
    cmd: Command,
    before: BeforeImage,
    dirty: DirtySections,
}

/// The incremental document digest (cure C-1(b)): the
/// canonical bytes of each top-level document key,
/// cached per section and recomposed into the document
/// hash. Recomposition concatenates the cached section
/// bytes in sorted-key order — the document's canonical
/// bytes exactly — so the hash equals
/// `EditorDoc::hash` by construction.
#[derive(Debug, Clone)]
struct DocDigest {
    blend: Vec<u8>,
    bones: Vec<u8>,
    correctives: Vec<u8>,
    format: Vec<u8>,
    ik: Vec<u8>,
    name: Vec<u8>,
    vertices: Vec<u8>,
    hash: String,
}

fn value_bytes<T: serde::Serialize>(value: &T) -> Vec<u8> {
    let value = serde_json::to_value(value).unwrap_or(serde_json::Value::Null);
    canonical_json(&value)
}

impl DocDigest {
    fn build(doc: &EditorDoc) -> DocDigest {
        let mut digest = DocDigest {
            blend: value_bytes(&doc.blend),
            bones: bones_canonical_bytes(&doc.bones),
            correctives: value_bytes(&doc.correctives),
            format: value_bytes(&doc.format),
            ik: value_bytes(&doc.ik),
            name: value_bytes(&doc.name),
            vertices: vertices_canonical_bytes(&doc.vertices),
            hash: String::new(),
        };
        digest.recompose();
        digest
    }

    /// Recompute only the dirtied sections' bytes, then
    /// recompose the document hash from the cache.
    fn refresh(&mut self, doc: &EditorDoc, dirty: DirtySections) {
        if dirty & SECTION_HEADER != 0 {
            self.format = value_bytes(&doc.format);
            self.name = value_bytes(&doc.name);
        }
        if dirty & SECTION_RIG != 0 {
            self.bones = bones_canonical_bytes(&doc.bones);
        }
        if dirty & SECTION_WEIGHTS != 0 {
            self.vertices = vertices_canonical_bytes(&doc.vertices);
        }
        if dirty & SECTION_CORRECTIVES != 0 {
            self.correctives = value_bytes(&doc.correctives);
        }
        if dirty & SECTION_IK != 0 {
            self.ik = value_bytes(&doc.ik);
        }
        if dirty & SECTION_BLEND != 0 {
            self.blend = value_bytes(&doc.blend);
        }
        self.recompose();
    }

    fn recompose(&mut self) {
        let mut out = Vec::new();
        out.push(b'{');
        out.extend_from_slice(b"\"blend\":");
        out.extend_from_slice(&self.blend);
        out.extend_from_slice(b",\"bones\":");
        out.extend_from_slice(&self.bones);
        out.extend_from_slice(b",\"correctives\":");
        out.extend_from_slice(&self.correctives);
        out.extend_from_slice(b",\"format\":");
        out.extend_from_slice(&self.format);
        out.extend_from_slice(b",\"ik\":");
        out.extend_from_slice(&self.ik);
        out.extend_from_slice(b",\"name\":");
        out.extend_from_slice(&self.name);
        out.extend_from_slice(b",\"vertices\":");
        out.extend_from_slice(&self.vertices);
        out.push(b'}');
        self.hash = sha256_hex(&out);
    }
}

/// The one editor stack. All faces drive an
/// `EditorStack`; none mutates a document directly.
#[derive(Debug, Default)]
pub struct EditorStack {
    doc: Option<EditorDoc>,
    digest: Option<DocDigest>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    op_log: Vec<OpEntry>,
}

impl EditorStack {
    pub fn new() -> Self {
        EditorStack::default()
    }

    pub fn capabilities(&self) -> [&'static str; 12] {
        CAPABILITIES
    }

    pub fn document(&self) -> Option<&EditorDoc> {
        self.doc.as_ref()
    }

    /// The current document hash from the incremental
    /// digest (empty when no document exists). Equal to
    /// `document().hash()` at every point; the C-1
    /// digest-equality test pins that.
    pub fn doc_hash(&self) -> String {
        self.digest
            .as_ref()
            .map(|d| d.hash.clone())
            .unwrap_or_default()
    }

    /// The exported artefact bytes (canonical document
    /// JSON), or a refusal when no document exists.
    pub fn artefact_bytes(&self) -> Result<Vec<u8>, EditorRefusal> {
        match &self.doc {
            Some(doc) => Ok(doc.canonical_bytes()),
            None => Err(no_doc()),
        }
    }

    fn require_doc(&self) -> Result<&EditorDoc, EditorRefusal> {
        self.doc.as_ref().ok_or_else(no_doc)
    }

    fn refresh_digest(&mut self, dirty: DirtySections) {
        match (&self.doc, &mut self.digest) {
            (Some(doc), Some(digest)) => digest.refresh(doc, dirty),
            (Some(doc), None) => self.digest = Some(DocDigest::build(doc)),
            (None, _) => self.digest = None,
        }
    }

    /// Execute one named command through the stack.
    pub fn execute(&mut self, cmd: &Command) -> Result<Outcome, EditorRefusal> {
        if self.op_log.len() >= MAX_OP_LOG {
            return Err(EditorRefusal::new(
                "OpLogFull",
                format!("the op-log bound of {MAX_OP_LOG} entries is reached"),
            ));
        }
        let outcome = self.apply(cmd)?;
        let seq = self.op_log.len() as u64 + 1;
        self.op_log.push(OpEntry {
            seq,
            name: cmd.name().to_string(),
            payload: cmd.payload_text(),
            doc_hash: self.doc_hash(),
        });
        Ok(outcome)
    }

    fn apply(&mut self, cmd: &Command) -> Result<Outcome, EditorRefusal> {
        match cmd {
            Command::RegisterBind(p) => {
                let record = bind(p)?;
                let value = serde_json::to_value(&record).unwrap_or(serde_json::Value::Null);
                let digest = sha256_hex(&canonical_json(&value));
                Ok(Outcome {
                    capability: cmd.name(),
                    digest: digest.clone(),
                    line: format!("{} {digest}", cmd.name()),
                })
            }
            Command::Undo => {
                let entry = self.undo.pop().ok_or_else(|| {
                    EditorRefusal::new("NothingToUndo", "the undo history is empty".to_string())
                })?;
                self.apply_before(&entry.before);
                let dirty = entry.dirty;
                self.redo.push(entry);
                self.refresh_digest(dirty);
                Ok(self.doc_outcome(cmd))
            }
            Command::Redo => {
                let entry = self.redo.pop().ok_or_else(|| {
                    EditorRefusal::new("NothingToRedo", "the redo history is empty".to_string())
                })?;
                let (_, dirty) = self.mutate(&entry.cmd)?;
                self.undo.push(entry);
                self.refresh_digest(dirty);
                Ok(self.doc_outcome(cmd))
            }
            Command::Export => {
                self.require_doc()?;
                let digest = self.doc_hash();
                Ok(Outcome {
                    capability: cmd.name(),
                    digest: digest.clone(),
                    line: format!("{} {digest}", cmd.name()),
                })
            }
            Command::ViewportDescribe => {
                let model = self.viewport_model()?;
                let value = serde_json::to_value(&model).unwrap_or(serde_json::Value::Null);
                let digest = sha256_hex(&canonical_json(&value));
                Ok(Outcome {
                    capability: cmd.name(),
                    digest: digest.clone(),
                    line: format!("{} {digest}", cmd.name()),
                })
            }
            _ => {
                debug_assert!(cmd.is_mutation());
                let (before, dirty) = self.mutate(cmd)?;
                self.push_history(HistoryEntry {
                    cmd: cmd.clone(),
                    before,
                    dirty,
                });
                self.refresh_digest(dirty);
                Ok(self.doc_outcome(cmd))
            }
        }
    }

    /// Apply one mutation command in place, returning
    /// its delta before-image and dirtied sections.
    /// Every refusal check runs before any field is
    /// touched, so a refused command leaves the document
    /// byte-identical (the pre-C-1 clone-and-validate
    /// order is preserved as check-then-mutate).
    fn mutate(&mut self, cmd: &Command) -> Result<(BeforeImage, DirtySections), EditorRefusal> {
        match cmd {
            Command::DocNew(new_doc) => {
                new_doc.validate()?;
                let before = BeforeImage::WholeDoc(self.doc.take());
                self.doc = Some(new_doc.clone());
                Ok((before, SECTION_ALL))
            }
            Command::RigVariant(p) => {
                let doc = self.require_doc()?;
                if let Some(bone) = &p.add_bone {
                    if doc.bone(&bone.name).is_some() {
                        return Err(EditorRefusal::new(
                            "DuplicateBone",
                            format!("bone {:?} already exists", bone.name),
                        ));
                    }
                    if let Some(parent) = &bone.parent {
                        if doc.bone(parent).is_none() {
                            return Err(EditorRefusal::new(
                                "UnknownParent",
                                format!("add_bone parent {parent:?} is not in the rig"),
                            ));
                        }
                    }
                    if bone.len_milli <= 0 {
                        return Err(EditorRefusal::new(
                            "InvalidBone",
                            format!("bone {:?}: length must be positive", bone.name),
                        ));
                    }
                }
                let mut scaled_bone = None;
                if let Some(scale) = &p.scale_bone {
                    let index = doc
                        .bones
                        .iter()
                        .position(|b| b.name == scale.name)
                        .ok_or_else(|| {
                            EditorRefusal::new(
                                "UnknownBone",
                                format!("scale_bone names unknown bone {:?}", scale.name),
                            )
                        })?;
                    if scale.len_milli <= 0 {
                        return Err(EditorRefusal::new(
                            "InvalidBone",
                            format!("bone {:?}: length must be positive", scale.name),
                        ));
                    }
                    scaled_bone = Some((index, doc.bones[index].len_milli));
                }
                let old_name = doc.name.clone();
                let new_name = format!("{}{}", doc.name, p.suffix);
                let doc = self.doc.as_mut().expect("document checked above");
                doc.name = new_name;
                let mut added_bone_index = None;
                if let Some(bone) = &p.add_bone {
                    doc.bones.push(bone.clone());
                    added_bone_index = Some(doc.bones.len() - 1);
                }
                if let (Some((index, _)), Some(scale)) = (scaled_bone, &p.scale_bone) {
                    doc.bones[index].len_milli = scale.len_milli;
                }
                Ok((
                    BeforeImage::RigVariant {
                        old_name,
                        added_bone_index,
                        scaled_bone,
                    },
                    SECTION_HEADER | SECTION_RIG,
                ))
            }
            Command::GizmoMove(p) => {
                let doc = self.require_doc()?;
                let mut old_positions: Vec<(usize, [i64; 3])> = Vec::new();
                for (index, vertex) in doc.vertices.iter().enumerate() {
                    if vertex.region == p.region {
                        old_positions.push((index, vertex.pos_milli));
                    }
                }
                if old_positions.is_empty() {
                    return Err(EditorRefusal::new(
                        "EmptyRegion",
                        format!("no vertices in region {:?}", p.region),
                    ));
                }
                let doc = self.doc.as_mut().expect("document checked above");
                for (index, _) in &old_positions {
                    let vertex = &mut doc.vertices[*index];
                    for i in 0..3 {
                        vertex.pos_milli[i] += p.delta_milli[i];
                    }
                }
                Ok((
                    BeforeImage::GizmoMove { old_positions },
                    SECTION_WEIGHTS,
                ))
            }
            Command::WeightsPaint(p) => {
                if !(0..=1000).contains(&p.weight_milli) {
                    return Err(EditorRefusal::new(
                        "WeightOutOfRange",
                        format!("weight {} is outside 0..=1000", p.weight_milli),
                    ));
                }
                let doc = self.require_doc()?;
                if doc.bone(&p.bone).is_none() {
                    return Err(EditorRefusal::new(
                        "UnknownBone",
                        format!("paint names unknown bone {:?}", p.bone),
                    ));
                }
                let mut old_weights: Vec<(usize, Option<i64>)> = Vec::new();
                for (index, vertex) in doc.vertices.iter().enumerate() {
                    if vertex.region == p.region {
                        old_weights.push((index, vertex.weights.get(&p.bone).copied()));
                    }
                }
                if old_weights.is_empty() {
                    return Err(EditorRefusal::new(
                        "EmptyRegion",
                        format!("no vertices in region {:?}", p.region),
                    ));
                }
                let doc = self.doc.as_mut().expect("document checked above");
                for (index, _) in &old_weights {
                    doc.vertices[*index]
                        .weights
                        .insert(p.bone.clone(), p.weight_milli);
                }
                Ok((
                    BeforeImage::WeightsPaint {
                        bone: p.bone.clone(),
                        old_weights,
                    },
                    SECTION_WEIGHTS,
                ))
            }
            Command::CorrectiveAuthor(p) => {
                let doc = self.require_doc()?;
                if doc.correctives.iter().any(|c| c.name == p.name) {
                    return Err(EditorRefusal::new(
                        "DuplicateCorrective",
                        format!("corrective {:?} already exists", p.name),
                    ));
                }
                let index = doc.correctives.len();
                self.doc
                    .as_mut()
                    .expect("document checked above")
                    .correctives
                    .push(p.clone());
                Ok((BeforeImage::CorrectiveAuthor { index }, SECTION_CORRECTIVES))
            }
            Command::IkAuthor(p) => {
                // The constraint is authored only if the
                // Phase 1 compiler-solved form validates
                // and solves: reuse the blend spec's own
                // validation by compiling a probe spec.
                let doc = self.require_doc()?;
                let name = match p {
                    IkConstraint::TwoBone { name, .. } => name.clone(),
                    IkConstraint::Chain { name, .. } => name.clone(),
                };
                let exists = doc.ik.iter().any(|c| match c {
                    IkConstraint::TwoBone { name: n, .. } => *n == name,
                    IkConstraint::Chain { name: n, .. } => *n == name,
                });
                if exists {
                    return Err(EditorRefusal::new(
                        "DuplicateIkConstraint",
                        format!("IK constraint {name:?} already exists"),
                    ));
                }
                let probe = BlendSpec {
                    format: torogao_phase1::blend::BLEND_FORMAT.to_string(),
                    duration_us: 10_000,
                    clips: Vec::new(),
                    tracks: Vec::new(),
                    ik: vec![p.clone()],
                };
                probe
                    .compile()
                    .map_err(|r| EditorRefusal::new("InvalidIkConstraint", r.to_string()))?;
                let index = doc.ik.len();
                self.doc
                    .as_mut()
                    .expect("document checked above")
                    .ik
                    .push(p.clone());
                Ok((BeforeImage::IkAuthor { index }, SECTION_IK))
            }
            Command::BlendRetime(p) => {
                if p.factor_milli <= 0 {
                    return Err(EditorRefusal::new(
                        "InvalidRetimeFactor",
                        format!("factor {} milli must be positive", p.factor_milli),
                    ));
                }
                let doc = self.require_doc()?;
                let old_blend = doc.blend.clone().ok_or_else(|| {
                    EditorRefusal::new(
                        "NoBlendSpec",
                        "the document carries no embedded blend spec to retime".to_string(),
                    )
                })?;
                // Retime a copy of the blend section only;
                // the document swaps only once the retimed
                // spec compiles under the Phase 1 contract.
                let mut blend = old_blend.clone();
                let scale =
                    |t: i64| -> i64 { (i128::from(t) * i128::from(p.factor_milli) / 1000) as i64 };
                blend.duration_us = scale(blend.duration_us);
                for clip in blend.clips.iter_mut() {
                    for curve in clip.channels.values_mut() {
                        for key in curve.iter_mut() {
                            key.t_us = scale(key.t_us);
                        }
                    }
                }
                for track in blend.tracks.iter_mut() {
                    track.start_us = scale(track.start_us);
                    for key in track.weight.iter_mut() {
                        key.t_us = scale(key.t_us);
                    }
                    if let Some(transition) = &mut track.transition {
                        transition.window_us = scale(transition.window_us);
                        for key in transition.curve.iter_mut() {
                            key.t_us = scale(key.t_us);
                        }
                    }
                }
                blend.compile().map_err(|r| {
                    EditorRefusal::new("InvalidBlend", format!("retimed blend spec: {r}"))
                })?;
                self.doc.as_mut().expect("document checked above").blend = Some(blend);
                Ok((
                    BeforeImage::BlendRetime {
                        old_blend: Some(old_blend),
                    },
                    SECTION_BLEND,
                ))
            }
            _ => Err(EditorRefusal::new(
                "NotAMutation",
                format!("{} is not a mutation command", cmd.name()),
            )),
        }
    }

    /// Apply a delta record's before-image (undo).
    fn apply_before(&mut self, before: &BeforeImage) {
        match before {
            BeforeImage::WholeDoc(previous) => {
                self.doc = previous.clone();
            }
            BeforeImage::RigVariant {
                old_name,
                added_bone_index,
                scaled_bone,
            } => {
                if let Some(doc) = &mut self.doc {
                    doc.name = old_name.clone();
                    if let Some((index, len_milli)) = scaled_bone {
                        doc.bones[*index].len_milli = *len_milli;
                    }
                    if let Some(index) = added_bone_index {
                        doc.bones.remove(*index);
                    }
                }
            }
            BeforeImage::GizmoMove { old_positions } => {
                if let Some(doc) = &mut self.doc {
                    for (index, pos) in old_positions {
                        doc.vertices[*index].pos_milli = *pos;
                    }
                }
            }
            BeforeImage::WeightsPaint { bone, old_weights } => {
                if let Some(doc) = &mut self.doc {
                    for (index, old) in old_weights {
                        match old {
                            Some(weight) => {
                                doc.vertices[*index].weights.insert(bone.clone(), *weight);
                            }
                            None => {
                                doc.vertices[*index].weights.remove(bone);
                            }
                        }
                    }
                }
            }
            BeforeImage::CorrectiveAuthor { index } => {
                if let Some(doc) = &mut self.doc {
                    doc.correctives.remove(*index);
                }
            }
            BeforeImage::IkAuthor { index } => {
                if let Some(doc) = &mut self.doc {
                    doc.ik.remove(*index);
                }
            }
            BeforeImage::BlendRetime { old_blend } => {
                if let Some(doc) = &mut self.doc {
                    doc.blend = old_blend.clone();
                }
            }
        }
    }

    fn doc_outcome(&self, cmd: &Command) -> Outcome {
        let digest = self.doc_hash();
        Outcome {
            capability: cmd.name(),
            digest: digest.clone(),
            line: format!("{} {digest}", cmd.name()),
        }
    }

    fn push_history(&mut self, entry: HistoryEntry) {
        if self.undo.len() >= MAX_HISTORY {
            self.undo.remove(0);
        }
        self.undo.push(entry);
        self.redo.clear();
    }

    /// The viewport model: the GUI face's view of the
    /// document — per-bone gizmo positions from a simple
    /// forward-kinematics walk (each bone extends its
    /// parent along +X by its length), the vertex and
    /// corrective counts, and the region list a gizmo
    /// can select. This is the editor surface at
    /// viewport-model level; rasterisation is not
    /// claimed (ledger residual).
    pub fn viewport_model(&self) -> Result<ViewportModel, EditorRefusal> {
        let doc = self.require_doc()?;
        let mut gizmos: Vec<Gizmo> = Vec::with_capacity(doc.bones.len());
        for bone in &doc.bones {
            let base = bone
                .parent
                .as_ref()
                .and_then(|p| gizmos.iter().find(|g| &g.bone == p))
                .map(|g| g.tip_milli)
                .unwrap_or([0, 0, 0]);
            let tip = [base[0] + bone.len_milli, base[1], base[2]];
            gizmos.push(Gizmo {
                bone: bone.name.clone(),
                base_milli: base,
                tip_milli: tip,
            });
        }
        let mut regions: Vec<String> = Vec::new();
        for vertex in &doc.vertices {
            if !regions.contains(&vertex.region) {
                regions.push(vertex.region.clone());
            }
        }
        regions.sort();
        Ok(ViewportModel {
            doc_name: doc.name.clone(),
            doc_hash: self.doc_hash(),
            gizmos,
            vertex_count: doc.vertices.len(),
            corrective_count: doc.correctives.len(),
            ik_count: doc.ik.len(),
            regions,
        })
    }

    /// The shared op-log, one line: `seq name hash`
    /// entries joined by `;`, in execution order.
    pub fn op_log(&self) -> String {
        self.op_log
            .iter()
            .map(|e| format!("{} {} {}", e.seq, e.name, e.doc_hash))
            .collect::<Vec<String>>()
            .join(";")
    }

    pub fn op_entries(&self) -> &[OpEntry] {
        &self.op_log
    }

    /// Serialise the op-log as JSON lines — the
    /// persistent form a second process resumes from.
    pub fn op_log_text(&self) -> String {
        let mut out = String::new();
        for entry in &self.op_log {
            let value = serde_json::json!({
                "seq": entry.seq,
                "name": entry.name,
                "payload": if entry.payload.is_empty() {
                    serde_json::Value::Null
                } else {
                    serde_json::from_str(&entry.payload)
                        .unwrap_or(serde_json::Value::Null)
                },
                "doc_hash": entry.doc_hash,
            });
            out.push_str(&String::from_utf8(canonical_json(&value)).unwrap_or_default());
            out.push('\n');
        }
        out
    }

    /// Resume from a serialised op-log: replay every
    /// entry through a fresh stack. The replayed stack's
    /// document, undo history, and op-log are identical
    /// to the writer's, so the resuming process can undo
    /// commands it did not itself execute.
    pub fn resume(op_log_text: &str) -> Result<EditorStack, String> {
        let mut stack = EditorStack::new();
        for (index, line) in op_log_text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let value: serde_json::Value = serde_json::from_str(line)
                .map_err(|e| format!("op-log line {}: {e}", index + 1))?;
            let name = value
                .get("name")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| format!("op-log line {}: no name", index + 1))?;
            let recorded_hash = value
                .get("doc_hash")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let payload_text = match value.get("payload") {
                Some(serde_json::Value::Null) | None => String::new(),
                Some(v) => String::from_utf8(canonical_json(v)).unwrap_or_default(),
            };
            let cmd = Command::from_name_payload(name, &payload_text)?;
            stack
                .execute(&cmd)
                .map_err(|r| format!("op-log line {}: replay refused: {r}", index + 1))?;
            let replayed_hash = stack.doc_hash();
            if replayed_hash != recorded_hash {
                return Err(format!(
                    "op-log line {}: replay hash {replayed_hash} != recorded {recorded_hash}",
                    index + 1
                ));
            }
        }
        Ok(stack)
    }
}

fn no_doc() -> EditorRefusal {
    EditorRefusal::new(
        "NoDocument",
        "no document on the stack; doc.new must execute first".to_string(),
    )
}

/// One bone's viewport gizmo: base and tip positions in
/// milli-units.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Gizmo {
    pub bone: String,
    pub base_milli: [i64; 3],
    pub tip_milli: [i64; 3],
}

/// The viewport model (see [`EditorStack::viewport_model`]).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ViewportModel {
    pub doc_name: String,
    pub doc_hash: String,
    pub gizmos: Vec<Gizmo>,
    pub vertex_count: usize,
    pub corrective_count: usize,
    pub ik_count: usize,
    pub regions: Vec<String>,
}
