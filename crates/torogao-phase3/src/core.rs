//! The Phase 3 Step 1 mesh command stack (SPEC §2.1):
//! every mesh mutation is a named command executed
//! through this stack, which owns the document, the
//! undo/redo history, and the op-log. The op-log is a
//! persistent artefact: written by one process, it can
//! be loaded by a second, separate process, which
//! replays it to the identical document and can undo
//! commands the first process executed (cross-process
//! op-log continuity, the Phase 2 discipline).
//!
//! The cost law (SPEC §2.2.2) is structural here:
//! - undo records are DELTA records (§2.2.1): the
//!   before-image of the touched set only — vertex
//!   indices + old positions / mask values — never a
//!   document clone (the one exception is `mesh.new`,
//!   whose touched set is the whole document it
//!   replaces);
//! - document identity is a per-section INCREMENTAL
//!   digest (§2.2.3) under torogao's definition-
//!   preserving rule (Phase 2 C-1 as landed in this
//!   tree): per-section canonical fragments are cached
//!   and recomputed only for sections a command
//!   dirties, then recomposed into the document hash —
//!   the recomposition is the document's canonical
//!   bytes byte for byte, so the incremental hash
//!   equals `MeshDoc::hash` at every point (pinned by
//!   test);
//! - the touched set is located through a spatial grid
//!   maintained incrementally (only touched vertices
//!   change cells), so a stroke command's search cost
//!   follows the touched set, not the document; grid
//!   candidates are sorted into index order before any
//!   use, so hash-map iteration never influences
//!   geometry, ordering, or accumulation (§3.3).
//!
//! Bounds (Tiger Style, SPEC §2.2.4): history is
//! capped at [`MAX_HISTORY`] delta records; the op-log
//! at [`MAX_OP_LOG`] entries; both refuse by name.

use std::collections::HashMap;

use crate::brush::apply_stroke;
use crate::doc::{
    DirtySections, MeshDoc, MeshRefusal, SECTION_ALL, SECTION_HEADER, SECTION_MASK,
    SECTION_POSITIONS, SECTION_TOPOLOGY, SECTION_UV, SECTION_WEIGHTS,
};
use crate::stroke::{MAX_TOUCHED, Stroke, Symmetry, Tool};
use crate::{canonical_json, sha256_hex};

/// The Step 1 capability census: the named commands
/// every face (code / CLI / TUI / GUI / MCP) must
/// carry, identically.
pub const CAPABILITIES: [&str; 12] = [
    "mesh.new",
    "mesh.draw",
    "mesh.smooth",
    "mesh.grab",
    "mesh.pinch",
    "mesh.inflate",
    "mesh.scrape",
    "mesh.mask",
    "mesh.undo",
    "mesh.redo",
    "mesh.export",
    "mesh.viewport.describe",
];

/// The undo/redo history bound, in delta records
/// (the Phase 2 bound, now bounding deltas).
pub const MAX_HISTORY: usize = 256;

/// The op-log bound, in entries.
pub const MAX_OP_LOG: usize = 100_000;

/// One named command against the mesh stack.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    MeshNew(MeshDoc),
    Sculpt(Stroke),
    Undo,
    Redo,
    Export,
    ViewportDescribe,
}

impl Command {
    pub fn name(&self) -> &'static str {
        match self {
            Command::MeshNew(_) => "mesh.new",
            Command::Sculpt(stroke) => stroke.tool.command_name(),
            Command::Undo => "mesh.undo",
            Command::Redo => "mesh.redo",
            Command::Export => "mesh.export",
            Command::ViewportDescribe => "mesh.viewport.describe",
        }
    }

    /// The command's payload as canonical JSON text
    /// (empty for payload-free commands). This is the
    /// text the op-log records, so a replay re-issues
    /// the identical command.
    pub fn payload_text(&self) -> String {
        let value = match self {
            Command::MeshNew(p) => serde_json::to_value(p),
            Command::Sculpt(p) => serde_json::to_value(p),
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
            "mesh.new" => Ok(Command::MeshNew(parse(payload)?)),
            "mesh.undo" => Ok(Command::Undo),
            "mesh.redo" => Ok(Command::Redo),
            "mesh.export" => Ok(Command::Export),
            "mesh.viewport.describe" => Ok(Command::ViewportDescribe),
            _ => match Tool::from_command_name(name) {
                Some(tool) => {
                    let stroke: Stroke = parse(payload)?;
                    if stroke.tool != tool {
                        return Err(format!(
                            "ToolMismatch: command {name} carries a stroke for tool {}",
                            stroke.tool.command_name()
                        ));
                    }
                    Ok(Command::Sculpt(stroke))
                }
                None => Err(format!("unknown command: {name}")),
            },
        }
    }

    fn is_mutation(&self) -> bool {
        matches!(self, Command::MeshNew(_) | Command::Sculpt(_))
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

/// The minimal before-image of the elements one
/// command touches (SPEC §2.2.1). Undo applies the
/// before-image; redo re-executes the recorded command,
/// which is deterministic, so no after-image is stored.
#[derive(Debug, Clone)]
enum BeforeImage {
    /// `mesh.new` replaces the whole document: the
    /// before-image is the previous document (or none).
    WholeDoc(Option<MeshDoc>),
    /// A sculpt command's touched set: old positions
    /// (geometry brushes) and old mask values (the
    /// Mask brush). One of the two is empty per stroke.
    Sculpt {
        positions: Vec<(u32, [f32; 3])>,
        mask: Vec<(u32, f32)>,
    },
}

/// The serialised size of a delta record, in bytes:
/// 16 per position entry (index + f32x3), 8 per mask
/// entry (index + f32). This is the number the
/// delta-bound gate measures — it scales with the
/// touched set, never with the document.
fn delta_bytes_of(positions: usize, mask: usize) -> usize {
    positions * 16 + mask * 8
}

/// One delta history record: the command, its
/// before-image, the sections it dirtied, and its
/// delta size.
#[derive(Debug, Clone)]
struct HistoryEntry {
    cmd: Command,
    before: BeforeImage,
    dirty: DirtySections,
    delta_bytes: usize,
}

/// The incremental document digest (SPEC §2.2.3):
/// the canonical fragment (`"key":value`) of each
/// top-level document key, cached per section and
/// recomposed into the document hash. Recomposition
/// concatenates the cached fragments in sorted-key
/// order — the document's canonical bytes exactly —
/// so the hash equals `MeshDoc::hash` by construction.
#[derive(Debug, Clone)]
struct MeshDigest {
    /// Fragments in sorted-key order: faces, format,
    /// level, mask, name, positions, uv, weights.
    frag: [Vec<u8>; 8],
    hash: String,
}

const KEY_ORDER: [&str; 8] = [
    "faces", "format", "level", "mask", "name", "positions", "uv", "weights",
];

impl MeshDigest {
    fn build(doc: &MeshDoc) -> MeshDigest {
        let mut digest = MeshDigest {
            frag: std::array::from_fn(|i| doc.section_fragment(KEY_ORDER[i])),
            hash: String::new(),
        };
        digest.recompose();
        digest
    }

    /// Recompute only the dirtied sections' fragments,
    /// then recompose the document hash from the cache.
    fn refresh(&mut self, doc: &MeshDoc, dirty: DirtySections) {
        if dirty & SECTION_HEADER != 0 {
            self.frag[1] = doc.section_fragment("format");
            self.frag[2] = doc.section_fragment("level");
            self.frag[4] = doc.section_fragment("name");
        }
        if dirty & SECTION_POSITIONS != 0 {
            self.frag[5] = doc.section_fragment("positions");
        }
        if dirty & SECTION_TOPOLOGY != 0 {
            self.frag[0] = doc.section_fragment("faces");
        }
        if dirty & SECTION_UV != 0 {
            self.frag[6] = doc.section_fragment("uv");
        }
        if dirty & SECTION_MASK != 0 {
            self.frag[3] = doc.section_fragment("mask");
        }
        if dirty & SECTION_WEIGHTS != 0 {
            self.frag[7] = doc.section_fragment("weights");
        }
        self.recompose();
    }

    fn recompose(&mut self) {
        let mut out = Vec::new();
        out.push(b'{');
        for (i, frag) in self.frag.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            out.extend_from_slice(frag);
        }
        out.push(b'}');
        self.hash = sha256_hex(&out);
    }
}

/// A uniform spatial grid over the document's current
/// positions, maintained incrementally: a sculpt
/// command updates only its touched vertices' cells.
/// Query results are collected from the cells the
/// query sphere overlaps and sorted into index order
/// by the caller before any use.
#[derive(Debug, Clone)]
struct GridIndex {
    cell_size: f32,
    cell_of: Vec<(i32, i32, i32)>,
    cells: HashMap<(i32, i32, i32), Vec<u32>>,
}

impl GridIndex {
    fn build(doc: &MeshDoc) -> GridIndex {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &doc.positions {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        let diag = crate::doc::dist(min, max);
        let cell_size = if diag > 0.0 { diag / 64.0 } else { 1.0 };
        let mut grid = GridIndex {
            cell_size,
            cell_of: Vec::with_capacity(doc.positions.len()),
            cells: HashMap::new(),
        };
        for (i, p) in doc.positions.iter().enumerate() {
            let cell = grid.cell(*p);
            grid.cell_of.push(cell);
            grid.cells.entry(cell).or_default().push(i as u32);
        }
        grid
    }

    fn cell(&self, p: [f32; 3]) -> (i32, i32, i32) {
        (
            (p[0] / self.cell_size).floor() as i32,
            (p[1] / self.cell_size).floor() as i32,
            (p[2] / self.cell_size).floor() as i32,
        )
    }

    /// Record a vertex's new position, moving it
    /// between cells if it crossed a boundary.
    fn update(&mut self, index: u32, new_pos: [f32; 3]) {
        let new_cell = self.cell(new_pos);
        let old_cell = self.cell_of[index as usize];
        if new_cell == old_cell {
            return;
        }
        if let Some(vec) = self.cells.get_mut(&old_cell) {
            vec.retain(|&v| v != index);
        }
        self.cells.entry(new_cell).or_default().push(index);
        self.cell_of[index as usize] = new_cell;
    }

    /// All vertices in cells overlapping the sphere,
    /// sorted into index order, deduplicated.
    fn query(&self, centre: [f32; 3], radius: f32) -> Vec<u32> {
        let lo = self.cell([
            centre[0] - radius,
            centre[1] - radius,
            centre[2] - radius,
        ]);
        let hi = self.cell([
            centre[0] + radius,
            centre[1] + radius,
            centre[2] + radius,
        ]);
        let mut out: Vec<u32> = Vec::new();
        for x in lo.0..=hi.0 {
            for y in lo.1..=hi.1 {
                for z in lo.2..=hi.2 {
                    if let Some(vec) = self.cells.get(&(x, y, z)) {
                        out.extend_from_slice(vec);
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// The one mesh stack. All faces drive a `MeshStack`;
/// none mutates a document directly.
#[derive(Debug, Default)]
pub struct MeshStack {
    doc: Option<MeshDoc>,
    digest: Option<MeshDigest>,
    grid: Option<GridIndex>,
    /// Cached derived state. Topology is fixed under
    /// sculpt commands, so neighbours and face adjacency
    /// are built once per document; normals are
    /// refreshed incrementally after a stroke for
    /// exactly the vertices whose adjacent faces the
    /// stroke's touched set can have changed — the
    /// refreshed values are the cold computation's,
    /// byte for byte (`MeshDoc::normal_for`).
    neighbours: Option<Vec<Vec<u32>>>,
    vertex_faces: Option<Vec<Vec<u32>>>,
    normals: Option<Vec<[f32; 3]>>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    op_log: Vec<OpEntry>,
    last_delta_bytes: usize,
}

impl MeshStack {
    pub fn new() -> Self {
        MeshStack::default()
    }

    pub fn capabilities(&self) -> [&'static str; 12] {
        CAPABILITIES
    }

    pub fn document(&self) -> Option<&MeshDoc> {
        self.doc.as_ref()
    }

    /// The current document hash from the incremental
    /// digest (empty when no document exists). Equal to
    /// `document().hash()` at every point; the digest-
    /// equality gate pins that.
    pub fn doc_hash(&self) -> String {
        self.digest
            .as_ref()
            .map(|d| d.hash.clone())
            .unwrap_or_default()
    }

    /// The serialised size of the most recent command's
    /// delta record (0 before any mutation).
    pub fn last_delta_bytes(&self) -> usize {
        self.last_delta_bytes
    }

    /// The exported artefact bytes (canonical document
    /// JSON), or a refusal when no document exists.
    pub fn artefact_bytes(&self) -> Result<Vec<u8>, MeshRefusal> {
        match &self.doc {
            Some(doc) => Ok(doc.canonical_bytes()),
            None => Err(no_doc()),
        }
    }

    fn require_doc(&self) -> Result<&MeshDoc, MeshRefusal> {
        self.doc.as_ref().ok_or_else(no_doc)
    }

    /// (Re)build the derived-state caches from the
    /// current document (mesh.new and whole-document
    /// undo are the only routes that replace a
    /// document; sculpt commands refresh incrementally).
    fn rebuild_caches(&mut self) {
        match &self.doc {
            Some(doc) => {
                let (neighbours, vertex_faces) = doc.adjacency();
                self.neighbours = Some(neighbours);
                self.vertex_faces = Some(vertex_faces);
                self.normals = Some(doc.vertex_normals());
                self.grid = Some(GridIndex::build(doc));
            }
            None => {
                self.neighbours = None;
                self.vertex_faces = None;
                self.normals = None;
                self.grid = None;
            }
        }
    }

    /// Refresh cached normals after positions changed
    /// for `touched`: a vertex's normal can change only
    /// if one of its adjacent faces moved, i.e. it is
    /// touched or a topological neighbour of a touched
    /// vertex.
    fn refresh_normals(&mut self, touched: &[u32]) {
        let (Some(doc), Some(neighbours), Some(vertex_faces), Some(normals)) = (
            &self.doc,
            &self.neighbours,
            &self.vertex_faces,
            &mut self.normals,
        ) else {
            return;
        };
        let mut affected: Vec<u32> = Vec::new();
        for &v in touched {
            affected.push(v);
            affected.extend_from_slice(&neighbours[v as usize]);
        }
        affected.sort_unstable();
        affected.dedup();
        for v in affected {
            normals[v as usize] = doc.normal_for(vertex_faces, v as usize);
        }
    }

    fn refresh_digest(&mut self, dirty: DirtySections) {
        match (&self.doc, &mut self.digest) {
            (Some(doc), Some(digest)) => digest.refresh(doc, dirty),
            (Some(doc), None) => self.digest = Some(MeshDigest::build(doc)),
            (None, _) => self.digest = None,
        }
    }

    /// Execute one named command through the stack.
    pub fn execute(&mut self, cmd: &Command) -> Result<Outcome, MeshRefusal> {
        if self.op_log.len() >= MAX_OP_LOG {
            return Err(MeshRefusal::new(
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

    fn apply(&mut self, cmd: &Command) -> Result<Outcome, MeshRefusal> {
        match cmd {
            Command::Undo => {
                let entry = self.undo.pop().ok_or_else(|| {
                    MeshRefusal::new("NothingToUndo", "the undo history is empty".to_string())
                })?;
                self.last_delta_bytes = entry.delta_bytes;
                self.apply_before(&entry.before);
                let dirty = entry.dirty;
                self.redo.push(entry);
                self.refresh_digest(dirty);
                Ok(self.doc_outcome(cmd))
            }
            Command::Redo => {
                let entry = self.redo.pop().ok_or_else(|| {
                    MeshRefusal::new("NothingToRedo", "the redo history is empty".to_string())
                })?;
                let (before, dirty, delta_bytes) = self.mutate(&entry.cmd)?;
                self.last_delta_bytes = delta_bytes;
                self.undo.push(HistoryEntry {
                    before,
                    dirty,
                    ..entry
                });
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
                let (before, dirty, delta_bytes) = self.mutate(cmd)?;
                self.last_delta_bytes = delta_bytes;
                self.push_history(HistoryEntry {
                    cmd: cmd.clone(),
                    before,
                    dirty,
                    delta_bytes,
                });
                self.refresh_digest(dirty);
                Ok(self.doc_outcome(cmd))
            }
        }
    }

    /// Apply one mutation command in place, returning
    /// its delta before-image, dirtied sections, and
    /// delta size. Every refusal check runs before any
    /// field is touched, so a refused command leaves
    /// the document byte-identical.
    fn mutate(
        &mut self,
        cmd: &Command,
    ) -> Result<(BeforeImage, DirtySections, usize), MeshRefusal> {
        match cmd {
            Command::MeshNew(new_doc) => {
                new_doc.validate()?;
                let before = BeforeImage::WholeDoc(self.doc.take());
                self.doc = Some(new_doc.clone());
                self.rebuild_caches();
                let delta = new_doc.canonical_bytes().len();
                Ok((before, SECTION_ALL, delta))
            }
            Command::Sculpt(stroke) => {
                let doc = self.require_doc()?;
                stroke.validate(doc.level)?;
                let grid = self.grid.as_ref().expect("grid built with the document");
                // Locate the touched-set candidates
                // through the grid: every sample's sphere
                // (Grab: the anchor's sphere only — its
                // touched set is bound to the anchor).
                let mut candidates: Vec<u32> = Vec::new();
                let sample_indices: Vec<usize> = if stroke.tool == Tool::Grab {
                    vec![0]
                } else {
                    (0..stroke.samples.len()).collect()
                };
                for &i in &sample_indices {
                    let (radius, _) = stroke.effective(i);
                    let centre = stroke.samples[i].pos;
                    candidates.extend(grid.query(centre, radius));
                    if stroke.symmetry == Symmetry::MirrorX {
                        let mirrored = [-centre[0], centre[1], centre[2]];
                        candidates.extend(grid.query(mirrored, radius));
                    }
                }
                candidates.sort_unstable();
                candidates.dedup();
                if candidates.len() > MAX_TOUCHED {
                    return Err(MeshRefusal::new(
                        "TouchedSetTooLarge",
                        format!(
                            "the stroke's touched set of {} elements exceeds the bound of {MAX_TOUCHED}",
                            candidates.len()
                        ),
                    ));
                }
                let effect = apply_stroke(
                    doc,
                    stroke,
                    &candidates,
                    self.normals.as_deref().unwrap_or(&[]),
                    self.neighbours.as_deref().unwrap_or(&[]),
                );
                let before = BeforeImage::Sculpt {
                    positions: effect
                        .positions
                        .iter()
                        .map(|&(idx, _)| (idx, doc.positions[idx as usize]))
                        .collect(),
                    mask: effect
                        .mask
                        .iter()
                        .map(|&(idx, _)| (idx, doc.mask[idx as usize]))
                        .collect(),
                };
                let delta = delta_bytes_of(effect.positions.len(), effect.mask.len());
                let dirty = if stroke.tool == Tool::Mask {
                    SECTION_MASK
                } else {
                    SECTION_POSITIONS
                };
                let doc = self.doc.as_mut().expect("document checked above");
                for &(idx, new_mask) in &effect.mask {
                    doc.mask[idx as usize] = new_mask;
                }
                let mut grid_updates: Vec<(u32, [f32; 3])> = Vec::new();
                for &(idx, new_pos) in &effect.positions {
                    doc.positions[idx as usize] = new_pos;
                    grid_updates.push((idx, new_pos));
                }
                if let Some(grid) = &mut self.grid {
                    for (idx, new_pos) in &grid_updates {
                        grid.update(*idx, *new_pos);
                    }
                }
                let touched: Vec<u32> =
                    grid_updates.iter().map(|&(idx, _)| idx).collect();
                self.refresh_normals(&touched);
                Ok((before, dirty, delta))
            }
            _ => Err(MeshRefusal::new(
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
                self.rebuild_caches();
            }
            BeforeImage::Sculpt { positions, mask } => {
                let mut touched: Vec<u32> = Vec::new();
                if let Some(doc) = &mut self.doc {
                    for &(idx, old) in mask {
                        doc.mask[idx as usize] = old;
                    }
                    let mut updates: Vec<(u32, [f32; 3])> = Vec::new();
                    for &(idx, old) in positions {
                        doc.positions[idx as usize] = old;
                        updates.push((idx, old));
                    }
                    if let Some(grid) = &mut self.grid {
                        for (idx, pos) in &updates {
                            grid.update(*idx, *pos);
                        }
                    }
                    touched = updates.iter().map(|&(idx, _)| idx).collect();
                }
                if !touched.is_empty() {
                    self.refresh_normals(&touched);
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
    /// document at viewport-model level — counts, level,
    /// bounds, and the masked-vertex count. This is the
    /// Phase 2 GUI class; the rasterised viewport is
    /// Step 4 and is not claimed (ledger residual).
    pub fn viewport_model(&self) -> Result<ViewportModel, MeshRefusal> {
        let doc = self.require_doc()?;
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &doc.positions {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        Ok(ViewportModel {
            doc_name: doc.name.clone(),
            doc_hash: self.doc_hash(),
            level: doc.level,
            vertex_count: doc.positions.len(),
            face_count: doc.faces.len(),
            quad_count: doc.faces.iter().filter(|f| f.len() == 4).count(),
            triangle_count: doc.faces.iter().filter(|f| f.len() == 3).count(),
            masked_count: doc.mask.iter().filter(|&&m| m > 0.0).count(),
            bounds_min: min,
            bounds_max: max,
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
    pub fn resume(op_log_text: &str) -> Result<MeshStack, String> {
        let mut stack = MeshStack::new();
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

fn no_doc() -> MeshRefusal {
    MeshRefusal::new(
        "NoDocument",
        "no document on the stack; mesh.new must execute first".to_string(),
    )
}

/// The viewport model (see [`MeshStack::viewport_model`]).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ViewportModel {
    pub doc_name: String,
    pub doc_hash: String,
    pub level: u8,
    pub vertex_count: usize,
    pub face_count: usize,
    pub quad_count: usize,
    pub triangle_count: usize,
    pub masked_count: usize,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
}
