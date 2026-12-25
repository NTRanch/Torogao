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
//! Bounds (Tiger Style): history is capped at
//! [`MAX_HISTORY`] snapshots; the op-log at
//! [`MAX_OP_LOG`] entries; both caps refuse by name
//! rather than growing without bound.

use torogao_phase1::blend::{BlendSpec, IkConstraint};

use crate::doc::{
    BlendRetime, Corrective, EditorDoc, EditorRefusal, GizmoMove, RigVariant, WeightsPaint,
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

/// The undo/redo history bound, in snapshots.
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
            Command::Export | Command::ViewportDescribe | Command::RegisterBind(_)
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

/// The one editor stack. All faces drive an
/// `EditorStack`; none mutates a document directly.
#[derive(Debug, Default)]
pub struct EditorStack {
    doc: Option<EditorDoc>,
    undo: Vec<Option<EditorDoc>>,
    redo: Vec<Option<EditorDoc>>,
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
            doc_hash: self.doc.as_ref().map(EditorDoc::hash).unwrap_or_default(),
        });
        Ok(outcome)
    }

    fn apply(&mut self, cmd: &Command) -> Result<Outcome, EditorRefusal> {
        match cmd {
            Command::DocNew(new_doc) => {
                new_doc.validate()?;
                self.push_history();
                self.doc = Some(new_doc.clone());
                Ok(self.doc_outcome(cmd))
            }
            Command::RigVariant(p) => {
                let mut doc = self.require_doc()?.clone();
                doc.name = format!("{}{}", doc.name, p.suffix);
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
                    doc.bones.push(bone.clone());
                }
                if let Some(scale) = &p.scale_bone {
                    let bone = doc
                        .bones
                        .iter_mut()
                        .find(|b| b.name == scale.name)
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
                    bone.len_milli = scale.len_milli;
                }
                doc.validate()?;
                self.push_history();
                self.doc = Some(doc);
                Ok(self.doc_outcome(cmd))
            }
            Command::GizmoMove(p) => {
                let mut doc = self.require_doc()?.clone();
                let mut moved = 0_usize;
                for vertex in doc.vertices.iter_mut() {
                    if vertex.region == p.region {
                        for i in 0..3 {
                            vertex.pos_milli[i] += p.delta_milli[i];
                        }
                        moved += 1;
                    }
                }
                if moved == 0 {
                    return Err(EditorRefusal::new(
                        "EmptyRegion",
                        format!("no vertices in region {:?}", p.region),
                    ));
                }
                self.push_history();
                self.doc = Some(doc);
                Ok(self.doc_outcome(cmd))
            }
            Command::WeightsPaint(p) => {
                if !(0..=1000).contains(&p.weight_milli) {
                    return Err(EditorRefusal::new(
                        "WeightOutOfRange",
                        format!("weight {} is outside 0..=1000", p.weight_milli),
                    ));
                }
                let mut doc = self.require_doc()?.clone();
                if doc.bone(&p.bone).is_none() {
                    return Err(EditorRefusal::new(
                        "UnknownBone",
                        format!("paint names unknown bone {:?}", p.bone),
                    ));
                }
                let mut painted = 0_usize;
                for vertex in doc.vertices.iter_mut() {
                    if vertex.region == p.region {
                        vertex.weights.insert(p.bone.clone(), p.weight_milli);
                        painted += 1;
                    }
                }
                if painted == 0 {
                    return Err(EditorRefusal::new(
                        "EmptyRegion",
                        format!("no vertices in region {:?}", p.region),
                    ));
                }
                self.push_history();
                self.doc = Some(doc);
                Ok(self.doc_outcome(cmd))
            }
            Command::CorrectiveAuthor(p) => {
                let mut doc = self.require_doc()?.clone();
                if doc.correctives.iter().any(|c| c.name == p.name) {
                    return Err(EditorRefusal::new(
                        "DuplicateCorrective",
                        format!("corrective {:?} already exists", p.name),
                    ));
                }
                doc.correctives.push(p.clone());
                doc.validate()?;
                self.push_history();
                self.doc = Some(doc);
                Ok(self.doc_outcome(cmd))
            }
            Command::IkAuthor(p) => {
                // The constraint is authored only if the
                // Phase 1 compiler-solved form validates
                // and solves: reuse the blend spec's own
                // validation by compiling a probe spec.
                let mut doc = self.require_doc()?.clone();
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
                doc.ik.push(p.clone());
                self.push_history();
                self.doc = Some(doc);
                Ok(self.doc_outcome(cmd))
            }
            Command::BlendRetime(p) => {
                if p.factor_milli <= 0 {
                    return Err(EditorRefusal::new(
                        "InvalidRetimeFactor",
                        format!("factor {} milli must be positive", p.factor_milli),
                    ));
                }
                let mut doc = self.require_doc()?.clone();
                let blend = doc.blend.as_mut().ok_or_else(|| {
                    EditorRefusal::new(
                        "NoBlendSpec",
                        "the document carries no embedded blend spec to retime".to_string(),
                    )
                })?;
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
                // The retimed spec must still compile
                // under the Phase 1 contract.
                blend.compile().map_err(|r| {
                    EditorRefusal::new("InvalidBlend", format!("retimed blend spec: {r}"))
                })?;
                doc.validate()?;
                self.push_history();
                self.doc = Some(doc);
                Ok(self.doc_outcome(cmd))
            }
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
                let previous = self.undo.pop().ok_or_else(|| {
                    EditorRefusal::new("NothingToUndo", "the undo history is empty".to_string())
                })?;
                let current = self.doc.take();
                self.redo.push(current);
                self.doc = previous;
                Ok(self.doc_outcome(cmd))
            }
            Command::Redo => {
                let next = self.redo.pop().ok_or_else(|| {
                    EditorRefusal::new("NothingToRedo", "the redo history is empty".to_string())
                })?;
                let current = self.doc.take();
                self.undo.push(current);
                self.doc = next;
                Ok(self.doc_outcome(cmd))
            }
            Command::Export => {
                let doc = self.require_doc()?;
                let digest = doc.hash();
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
        }
    }

    fn doc_outcome(&self, cmd: &Command) -> Outcome {
        let digest = self.doc.as_ref().map(EditorDoc::hash).unwrap_or_default();
        Outcome {
            capability: cmd.name(),
            digest: digest.clone(),
            line: format!("{} {digest}", cmd.name()),
        }
    }

    fn push_history(&mut self) {
        if self.undo.len() >= MAX_HISTORY {
            self.undo.remove(0);
        }
        self.undo.push(self.doc.clone());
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
            doc_hash: doc.hash(),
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
            let replayed_hash = stack.doc.as_ref().map(EditorDoc::hash).unwrap_or_default();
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
