//! The Phase 3 Step 1–2 mesh command stack (SPEC §2.1,
//! §4 for the Step 2 multiresolution level stack):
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
use std::hash::{BuildHasherDefault, Hasher};

/// A cheap multiply-xor hasher for the spatial grid's
/// cell map (Step 2 cure, gate (v)): the default
/// SipHash cost ~52k cell lookups per stroke several
/// milliseconds at subdivided sizes. The hasher choice
/// cannot influence geometry, ordering, or
/// accumulation: grid candidates are epoch-marked into
/// a set and sorted into index order before any use
/// (SPEC §3.3), so this is a pure performance choice.
#[derive(Default)]
struct FxHasher {
    hash: u64,
}

impl FxHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.hash = (self.hash.rotate_left(5) ^ word).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut buf = [0u8; 8];
            buf[..chunk.len()].copy_from_slice(chunk);
            self.add(u64::from_le_bytes(buf));
        }
    }

    #[inline]
    fn write_i32(&mut self, n: i32) {
        self.add(n as i64 as u64);
    }

    #[inline]
    fn write_u32(&mut self, n: u32) {
        self.add(n as u64);
    }

    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }

    #[inline]
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }
}

type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

use crate::brush::apply_stroke;
use crate::doc::{
    DirtySections, MeshDoc, MeshRefusal, SECTION_DONORS, SECTION_HEADER, SECTION_MASK,
    SECTION_POSITIONS, SECTION_SEAMS, SECTION_TOPOLOGY, SECTION_UV, SECTION_WEIGHTS,
};
use crate::stroke::{MAX_TOUCHED, Stroke, Symmetry, Tool};
use crate::{canonical_json, sha256_hex};

/// The capability census: the named commands every
/// face (code / CLI / TUI / GUI / MCP) must carry,
/// identically. Step 2 added `mesh.sculpt.set_level`
/// to the Step 1 census; Step 3 adds the bounded
/// repair set, the retopo session commands and the
/// UV commands (SPEC §5/§6), in spec-table order.
pub const CAPABILITIES: [&str; 30] = [
    "mesh.new",
    "mesh.draw",
    "mesh.smooth",
    "mesh.grab",
    "mesh.pinch",
    "mesh.inflate",
    "mesh.scrape",
    "mesh.mask",
    "mesh.sculpt.set_level",
    "mesh.repair.merge_duplicates",
    "mesh.repair.weld",
    "mesh.repair.fill_holes",
    "mesh.repair.remove_degenerate",
    "mesh.repair.fix_normals",
    "mesh.repair.make_manifold",
    "mesh.retopo.begin",
    "mesh.retopo.project",
    "mesh.retopo.quad_patch",
    "mesh.retopo.quad_extend",
    "mesh.retopo.relax",
    "mesh.retopo.commit",
    "mesh.uv.seam_mark",
    "mesh.uv.seam_clear",
    "mesh.uv.unwrap",
    "mesh.uv.pack",
    "mesh.uv.repair",
    "mesh.undo",
    "mesh.redo",
    "mesh.export",
    "mesh.viewport.describe",
];

/// The multiresolution level bound (SPEC §2.2.4,
/// Step 2): levels 0..=MAX_LEVEL may be built;
/// `mesh.sculpt.set_level` past the bound is refused
/// by name (`LevelOutOfBounds`).
pub const MAX_LEVEL: u8 = 4;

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
    /// `mesh.sculpt.set_level`: switch the active
    /// level, building every level up to the target by
    /// the deterministic 1-to-4 split (SPEC §4).
    SetLevel(u8),
    // Step 3: the bounded repair set (SPEC §6). Each
    // applies at the active level.
    RepairMergeDuplicates(crate::repair::MergeDuplicates),
    RepairWeld(crate::repair::Weld),
    RepairFillHoles(crate::repair::FillHoles),
    RepairRemoveDegenerate(crate::repair::RemoveDegenerate),
    RepairFixNormals,
    RepairMakeManifold,
    // Step 3: the retopo session (SPEC §5). The
    // session lives on the stack beside the level
    // stack; its commands are undoable like any
    // other.
    RetopoBegin(crate::retopo::Begin),
    RetopoProject,
    RetopoQuadPatch(crate::retopo::QuadPatch),
    RetopoQuadExtend(crate::retopo::QuadExtend),
    RetopoRelax(crate::retopo::Relax),
    RetopoCommit(crate::retopo::Commit),
    // Step 3: the UV commands (SPEC §6), at the
    // active level.
    UvSeamMark(crate::uv::SeamMark),
    UvSeamClear(crate::uv::SeamClear),
    UvUnwrap(crate::uv::Unwrap),
    UvPack(crate::uv::Pack),
    UvRepair(crate::uv::UvRepair),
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
            Command::SetLevel(_) => "mesh.sculpt.set_level",
            Command::RepairMergeDuplicates(_) => "mesh.repair.merge_duplicates",
            Command::RepairWeld(_) => "mesh.repair.weld",
            Command::RepairFillHoles(_) => "mesh.repair.fill_holes",
            Command::RepairRemoveDegenerate(_) => "mesh.repair.remove_degenerate",
            Command::RepairFixNormals => "mesh.repair.fix_normals",
            Command::RepairMakeManifold => "mesh.repair.make_manifold",
            Command::RetopoBegin(_) => "mesh.retopo.begin",
            Command::RetopoProject => "mesh.retopo.project",
            Command::RetopoQuadPatch(_) => "mesh.retopo.quad_patch",
            Command::RetopoQuadExtend(_) => "mesh.retopo.quad_extend",
            Command::RetopoRelax(_) => "mesh.retopo.relax",
            Command::RetopoCommit(_) => "mesh.retopo.commit",
            Command::UvSeamMark(_) => "mesh.uv.seam_mark",
            Command::UvSeamClear(_) => "mesh.uv.seam_clear",
            Command::UvUnwrap(_) => "mesh.uv.unwrap",
            Command::UvPack(_) => "mesh.uv.pack",
            Command::UvRepair(_) => "mesh.uv.repair",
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
            Command::SetLevel(level) => {
                Ok(serde_json::json!({ "level": level }))
            }
            Command::RepairMergeDuplicates(p) => serde_json::to_value(p),
            Command::RepairWeld(p) => serde_json::to_value(p),
            Command::RepairFillHoles(p) => serde_json::to_value(p),
            Command::RepairRemoveDegenerate(p) => serde_json::to_value(p),
            Command::RetopoBegin(p) => serde_json::to_value(p),
            Command::RetopoQuadPatch(p) => serde_json::to_value(p),
            Command::RetopoQuadExtend(p) => serde_json::to_value(p),
            Command::RetopoRelax(p) => serde_json::to_value(p),
            Command::RetopoCommit(p) => serde_json::to_value(p),
            Command::UvSeamMark(p) => serde_json::to_value(p),
            Command::UvSeamClear(p) => serde_json::to_value(p),
            Command::UvUnwrap(p) => serde_json::to_value(p),
            Command::UvPack(p) => serde_json::to_value(p),
            Command::UvRepair(p) => serde_json::to_value(p),
            Command::RepairFixNormals
            | Command::RepairMakeManifold
            | Command::RetopoProject
            | Command::Undo
            | Command::Redo
            | Command::Export
            | Command::ViewportDescribe => {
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
            "mesh.sculpt.set_level" => {
                let value: serde_json::Value = parse(payload)?;
                let level = value
                    .get("level")
                    .and_then(serde_json::Value::as_u64)
                    .ok_or_else(|| {
                        "mesh.sculpt.set_level payload carries no level".to_string()
                    })?;
                let level = u8::try_from(level)
                    .map_err(|_| "mesh.sculpt.set_level level out of range".to_string())?;
                Ok(Command::SetLevel(level))
            }
            // Step 3 commands. Struct payloads default
            // every field, so an empty payload text is
            // the all-defaults payload.
            "mesh.repair.merge_duplicates" => Ok(Command::RepairMergeDuplicates(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.repair.weld" => Ok(Command::RepairWeld(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.repair.fill_holes" => Ok(Command::RepairFillHoles(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.repair.remove_degenerate" => Ok(Command::RepairRemoveDegenerate(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.repair.fix_normals" => Ok(Command::RepairFixNormals),
            "mesh.repair.make_manifold" => Ok(Command::RepairMakeManifold),
            "mesh.retopo.begin" => Ok(Command::RetopoBegin(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.retopo.project" => Ok(Command::RetopoProject),
            "mesh.retopo.quad_patch" => Ok(Command::RetopoQuadPatch(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.retopo.quad_extend" => Ok(Command::RetopoQuadExtend(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.retopo.relax" => Ok(Command::RetopoRelax(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.retopo.commit" => Ok(Command::RetopoCommit(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.uv.seam_mark" => Ok(Command::UvSeamMark(parse(payload)?)),
            "mesh.uv.seam_clear" => Ok(Command::UvSeamClear(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.uv.unwrap" => Ok(Command::UvUnwrap(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.uv.pack" => Ok(Command::UvPack(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
            "mesh.uv.repair" => Ok(Command::UvRepair(
                parse(if payload.is_empty() { "{}" } else { payload })?,
            )),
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
        !matches!(
            self,
            Command::Undo | Command::Redo | Command::Export | Command::ViewportDescribe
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

/// The minimal before-image of the elements one
/// command touches (SPEC §2.2.1). Undo applies the
/// before-image; redo re-executes the recorded command,
/// which is deterministic, so no after-image is stored.
#[derive(Debug, Clone)]
enum BeforeImage {
    /// `mesh.new` replaces the whole level stack: the
    /// before-image is the previous stack's level
    /// documents and active level (or none).
    WholeStack(Option<(Vec<MeshDoc>, usize)>),
    /// A sculpt command's touched set at its recorded
    /// level: old positions (geometry brushes) and old
    /// mask values (the Mask brush). One of the two is
    /// empty per stroke. Undo applies the before-image
    /// to that level's buffer only — other levels'
    /// strokes are disjoint and stay intact (SPEC §4).
    Sculpt {
        level: u8,
        positions: Vec<(u32, [f32; 3])>,
        mask: Vec<(u32, f32)>,
    },
    /// `mesh.sculpt.set_level`: the previous active
    /// level and the number of built levels before the
    /// command. Undo restores the active level and
    /// truncates levels the command built (they are a
    /// deterministic function of the level below, so
    /// redo rebuilds them byte-identically).
    SetLevel {
        prev_active: usize,
        prev_built: usize,
    },
    /// Step 3: a whole-level replacement at one level
    /// (the topology-changing repair commands and
    /// `uv.unwrap`, whose touched set is the level's
    /// whole document). The before-image is that
    /// level's previous document; other levels are
    /// untouched.
    WholeLevel { level: u8, doc: MeshDoc },
    /// Step 3: `repair.remove_degenerate` — only the
    /// face buffer changed; the before-image is the
    /// level's previous faces.
    FacesOnly { level: u8, faces: Vec<Vec<u32>> },
    /// Step 3: `uv.pack` — only the UV section
    /// changed; the before-image is the level's
    /// previous UV buffer.
    UvOnly { level: u8, uv: Vec<[f32; 2]> },
    /// Step 3: the seam commands — only the seam list
    /// changed; the before-image is the level's
    /// previous seam list.
    SeamsOnly { level: u8, seams: Vec<[u32; 2]> },
    /// Step 3: `repair.fix_normals` validates the
    /// level and re-derives its normal cache; normals
    /// are derived state, so the document is unchanged
    /// and the before-image is empty.
    NoChange,
    /// Step 3: `retopo.begin` — the session the
    /// command replaced (usually none).
    SessionBegin(Option<crate::retopo::RetopoSession>),
    /// Step 3: a session command that rebuilt the
    /// target (patch / project / extend / relax) —
    /// the before-image is the previous target
    /// document. The source never changes inside a
    /// session, so it is not part of the image.
    SessionTarget(MeshDoc),
    /// Step 3: `retopo.commit` — the level stack and
    /// the session the commit consumed.
    CommitImage {
        levels: (Vec<MeshDoc>, usize),
        session: crate::retopo::RetopoSession,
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
/// before-image, and its delta size. (The dirtied
/// sections are consumed inside `mutate` /
/// `apply_before`, which refresh the affected level's
/// incremental digest before returning.)
#[derive(Debug, Clone)]
struct HistoryEntry {
    cmd: Command,
    before: BeforeImage,
    delta_bytes: usize,
}

/// The incremental document digest (SPEC §2.2.3):
/// the canonical fragment (`"key":value`) of each
/// top-level document key, cached per section and
/// recomposed into the document hash. Recomposition
/// concatenates the cached fragments in sorted-key
/// order — the document's canonical bytes exactly —
/// so the hash equals `MeshDoc::hash` by construction.
///
/// Step 2 cure (measured, gate (v)): at a subdivided
/// level the per-vertex sections are ~4x the base
/// level's, and re-serialising a whole section per
/// stroke cost 27.3 ms of a 28.4 ms stroke at 135k
/// verts (probe of record in the Step 2 landing
/// account) — the stroke mechanics were ~1 ms. The
/// per-vertex sections (positions / uv / mask /
/// weights) therefore cache PER-VERTEX fragments: a
/// section fragment is `"key":[` + the per-vertex
/// fragments joined by `,` + `]`, which is exactly
/// what serde_json's writer emits for the section
/// array (each element serialises identically alone
/// and in an array; no whitespace). A refresh
/// re-serialises only the touched vertices' fragments
/// and re-joins; the assembled bytes — and so the
/// digest definition and every Step 1 hash — are
/// unchanged, pinned by the digest-equality gate
/// (incremental == cold, whose cold path serialises
/// whole sections through `section_fragment`).
#[derive(Debug, Clone)]
struct MeshDigest {
    /// Fragments in sorted-key order: donors, faces,
    /// format, level, mask, name, positions, seams,
    /// uv, weights. The donors slot (A10 provenance)
    /// and the seams slot (Step 3) feed their
    /// fragments only when their lists are non-empty
    /// and feed nothing otherwise — exactly the
    /// canonical bytes' rule — so a document carrying
    /// neither list has the Step 1–2 digest stream
    /// byte for byte.
    frag: [Vec<u8>; 10],
    /// Per-vertex cached fragments for the mask,
    /// positions, uv and weights sections.
    mask_parts: Vec<Vec<u8>>,
    pos_parts: Vec<Vec<u8>>,
    uv_parts: Vec<Vec<u8>>,
    weight_parts: Vec<Vec<u8>>,
    /// SHA-256 mid-states: `prefix[i]` is the hasher
    /// state after feeding `{` + fragments 0..=i with
    /// their `,` separators (no trailing separator).
    /// A refresh that dirties fragment k resumes from
    /// `prefix[k-1]` and re-feeds only fragments k..=9
    /// plus the closing `}` — the hashed byte stream
    /// is the canonical bytes exactly, so the digest
    /// definition is unchanged; only the re-fed suffix
    /// is avoided for the unchanged prefix (Step 2
    /// cure, gate (v): a whole-document hash per stroke
    /// is the Phase 2 falsifier shape at subdivided
    /// sizes).
    prefix: Vec<sha2::Sha256>,
    hash: String,
}

/// Serialise one value exactly as serde_json's writer
/// emits it inside a section array. (`to_string` is
/// the measured-fast route to the same bytes —
/// `to_writer` into a fresh Vec per vertex cost ~2x
/// it at subdivided sizes, probe of record in the
/// Step 2 landing account.)
fn part_bytes<T: serde::Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_string(value)
        .map(|s| s.into_bytes())
        .unwrap_or_default()
}

/// Assemble a per-vertex section fragment from its
/// cached per-vertex fragments (cold paths only —
/// the per-stroke recompose feeds parts directly).
fn assemble_section(key: &str, parts: &[Vec<u8>]) -> Vec<u8> {
    let total: usize = parts.iter().map(|p| p.len() + 1).sum();
    let mut out = Vec::with_capacity(total + key.len() + 4);
    out.extend_from_slice(format!("\"{key}\":[").as_bytes());
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(part);
    }
    out.push(b']');
    out
}

/// Feed one per-vertex section into the digest
/// hasher from its cached per-vertex fragments:
/// `"key":[` + the fragments joined by `,` + `]` —
/// exactly the bytes serde_json's writer emits for
/// the section array.
fn feed_section(hasher: &mut sha2::Sha256, key: &str, parts: &[Vec<u8>]) {
    use sha2::Digest;
    hasher.update(format!("\"{key}\":[").as_bytes());
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            hasher.update(b",");
        }
        hasher.update(part);
    }
    hasher.update(b"]");
}

impl MeshDigest {
    fn build(doc: &MeshDoc) -> MeshDigest {
        let mask_parts: Vec<Vec<u8>> = doc.mask.iter().map(part_bytes).collect();
        let pos_parts: Vec<Vec<u8>> = doc.positions.iter().map(part_bytes).collect();
        let uv_parts: Vec<Vec<u8>> = doc.uv.iter().map(part_bytes).collect();
        let weight_parts: Vec<Vec<u8>> = doc.weights.iter().map(part_bytes).collect();
        let mut digest = MeshDigest {
            // Fragments 4/6 (mask / positions) are fed
            // from their per-vertex parts at recompose
            // time and are not materialised here.
            // Fragments 8/9 (uv / weights) are
            // materialised once per level build: no
            // stroke command dirties them, so feeding
            // the assembled fragment avoids 270k tiny
            // hasher updates per stroke recompose.
            // Fragments 0/7 (donors / seams) are
            // materialised when their lists are
            // non-empty and left empty otherwise (the
            // recompose skips them then).
            frag: [
                if doc.donors.is_empty() {
                    Vec::new()
                } else {
                    doc.section_fragment("donors")
                },
                doc.section_fragment("faces"),
                doc.section_fragment("format"),
                doc.section_fragment("level"),
                Vec::new(),
                doc.section_fragment("name"),
                Vec::new(),
                if doc.seams.is_empty() {
                    Vec::new()
                } else {
                    doc.section_fragment("seams")
                },
                doc.section_fragment("uv"),
                doc.section_fragment("weights"),
            ],
            mask_parts,
            pos_parts,
            uv_parts,
            weight_parts,
            prefix: Vec::new(),
            hash: String::new(),
        };
        digest.recompose_from(0);
        digest
    }

    /// Recompute only the dirtied sections' fragments
    /// — for per-vertex sections, only the `touched`
    /// vertices' fragments — then recompose the
    /// document hash from the cache.
    fn refresh(&mut self, doc: &MeshDoc, dirty: DirtySections, touched: &[u32]) {
        // The lowest fragment index any dirtied section
        // feeds; recomposition resumes there.
        let mut from = usize::MAX;
        if dirty & SECTION_DONORS != 0 {
            // The donors section is a whole-list
            // fragment (whole-document commands hand
            // whole lists); an empty list emits no
            // fragment at all.
            self.frag[0] = if doc.donors.is_empty() {
                Vec::new()
            } else {
                doc.section_fragment("donors")
            };
            from = 0;
        }
        if dirty & SECTION_HEADER != 0 {
            self.frag[2] = doc.section_fragment("format");
            self.frag[3] = doc.section_fragment("level");
            self.frag[5] = doc.section_fragment("name");
            from = from.min(2);
        }
        if dirty & SECTION_POSITIONS != 0 {
            for &idx in touched {
                self.pos_parts[idx as usize] = part_bytes(&doc.positions[idx as usize]);
            }
            from = from.min(6);
        }
        if dirty & SECTION_TOPOLOGY != 0 {
            self.frag[1] = doc.section_fragment("faces");
            from = from.min(1);
        }
        if dirty & SECTION_SEAMS != 0 {
            // The seams section is a whole-list
            // fragment (seam commands hand whole lists);
            // an empty list emits no fragment at all.
            self.frag[7] = if doc.seams.is_empty() {
                Vec::new()
            } else {
                doc.section_fragment("seams")
            };
            from = from.min(7);
        }
        if dirty & SECTION_UV != 0 {
            for &idx in touched {
                self.uv_parts[idx as usize] = part_bytes(&doc.uv[idx as usize]);
            }
            // No stroke command dirties UV; keep the
            // materialised fragment exact for any
            // future caller (cold path, cost irrelevant).
            self.frag[8] = assemble_section("uv", &self.uv_parts);
            from = from.min(8);
        }
        if dirty & SECTION_MASK != 0 {
            for &idx in touched {
                self.mask_parts[idx as usize] = part_bytes(&doc.mask[idx as usize]);
            }
            from = from.min(4);
        }
        if dirty & SECTION_WEIGHTS != 0 {
            for &idx in touched {
                self.weight_parts[idx as usize] =
                    part_bytes(&doc.weights[idx as usize]);
            }
            self.frag[9] = assemble_section("weights", &self.weight_parts);
            from = from.min(9);
        }
        if from == usize::MAX {
            from = 9;
        }
        self.recompose_from(from);
    }

    /// Recompose the document hash, resuming the
    /// SHA-256 stream from the cached prefix state
    /// before fragment `from` and re-feeding only
    /// fragments `from..=9` (recording their new prefix
    /// states) plus the closing `}`. The hashed byte
    /// stream is the canonical bytes exactly (`{` frag
    /// `,` frag ... `}`) — the same stream
    /// `MeshDoc::hash` hashes — so the digest equals
    /// the cold definition by construction. The donors
    /// and seams slots emit only when their fragments
    /// are non-empty; a non-emitting slot's prefix
    /// state is the unchanged stream state.
    fn recompose_from(&mut self, from: usize) {
        use sha2::Digest;
        let mut hasher = if from == 0 {
            let mut h = sha2::Sha256::new();
            h.update(b"{");
            h
        } else {
            self.prefix[from - 1].clone()
        };
        if self.prefix.len() < 10 {
            self.prefix = vec![sha2::Sha256::new(); 10];
        }
        // Whether any earlier slot has emitted bytes:
        // slot 1 (faces) always emits, so a resume at
        // slot 2 or later always has a predecessor; a
        // resume at slot 1 has one exactly when the
        // donors slot emitted; a resume at slot 0 has
        // none (the hasher holds only the `{`).
        let mut emitted = from >= 2 || (from == 1 && !self.frag[0].is_empty());
        for i in from..10 {
            let emits = (i != 0 || !self.frag[0].is_empty())
                && (i != 7 || !self.frag[7].is_empty());
            if emits {
                if emitted {
                    hasher.update(b",");
                }
                // Per-vertex sections are fed from their
                // cached parts: `"key":[` + parts joined
                // by `,` + `]` — the exact bytes of the
                // section fragment, without materialising
                // a section-sized copy per command.
                match i {
                    4 => feed_section(&mut hasher, "mask", &self.mask_parts),
                    6 => feed_section(&mut hasher, "positions", &self.pos_parts),
                    _ => hasher.update(&self.frag[i]),
                }
                emitted = true;
            }
            self.prefix[i] = hasher.clone();
        }
        hasher.update(b"}");
        let digest = hasher.finalize();
        let mut out = String::with_capacity(64);
        for byte in digest {
            out.push_str(&format!("{byte:02x}"));
        }
        self.hash = out;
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
    cells: FxMap<(i32, i32, i32), Vec<u32>>,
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
            cells: FxMap::default(),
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
            // Cell-internal order is irrelevant (the
            // gather epoch-marks and sorts), so
            // swap_remove is exact here.
            if let Some(pos) = vec.iter().position(|&v| v == index) {
                vec.swap_remove(pos);
            }
        }
        self.cells.entry(new_cell).or_default().push(index);
        self.cell_of[index as usize] = new_cell;
    }

    /// Extend `out` with all vertices in cells
    /// overlapping the sphere, in cell order,
    /// WITHOUT sorting or deduplication (the caller
    /// epoch-marks them into the unique candidate
    /// set — Step 2 cure, gate (v): sorting the raw
    /// per-sample lists, which carry every vertex
    /// once per sample that overlaps it, cost more
    /// than the brush itself at subdivided sizes).
    fn query_unsorted(&self, centre: [f32; 3], radius: f32, out: &mut Vec<u32>) {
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
        for x in lo.0..=hi.0 {
            for y in lo.1..=hi.1 {
                for z in lo.2..=hi.2 {
                    if let Some(vec) = self.cells.get(&(x, y, z)) {
                        out.extend_from_slice(vec);
                    }
                }
            }
        }
    }

}

/// One built multiresolution level: its vertex buffer
/// (a `MeshDoc` whose `level` field is its level
/// index) plus that level's own caches — incremental
/// digest, spatial grid, and derived state. Levels are
/// disjoint buffers (SPEC §4): a stroke at level L
/// reads and writes only level L's state, so it cannot
/// rewrite another level's buffer, and its undo record
/// names its level.
#[derive(Debug, Clone)]
struct LevelState {
    doc: MeshDoc,
    digest: MeshDigest,
    grid: GridIndex,
    /// Cached derived state. Topology is fixed under
    /// sculpt commands, so neighbours and face adjacency
    /// are built once per level; normals are refreshed
    /// incrementally after a stroke for exactly the
    /// vertices whose adjacent faces the stroke's
    /// touched set can have changed — the refreshed
    /// values are the cold computation's, byte for
    /// byte (`MeshDoc::normal_for`).
    neighbours: Vec<Vec<u32>>,
    vertex_faces: Vec<Vec<u32>>,
    normals: Vec<[f32; 3]>,
    /// Candidate-gathering scratch: `cand_mark[v]` is
    /// the epoch of the last stroke whose candidate
    /// set included `v` (see `gather_candidates`).
    cand_mark: Vec<u32>,
    cand_epoch: u32,
}

impl LevelState {
    fn build(doc: MeshDoc) -> LevelState {
        let digest = MeshDigest::build(&doc);
        let grid = GridIndex::build(&doc);
        let (neighbours, vertex_faces) = doc.adjacency();
        let normals = doc.vertex_normals();
        let cand_mark = vec![0; doc.positions.len()];
        LevelState {
            doc,
            digest,
            grid,
            neighbours,
            vertex_faces,
            normals,
            cand_mark,
            cand_epoch: 0,
        }
    }

    /// The unique candidate set for one stroke: the
    /// union over its samples' spheres (Grab: the
    /// anchor's sphere only; MirrorX adds the mirrored
    /// spheres), gathered by epoch-marking so each
    /// vertex is collected once, then sorted into
    /// index order — the §3.3 discipline (no hash-map
    /// iteration influences the set or its order).
    fn gather_candidates(&mut self, stroke: &Stroke) -> Vec<u32> {
        self.cand_epoch += 1;
        if self.cand_epoch == u32::MAX {
            self.cand_mark.iter_mut().for_each(|m| *m = 0);
            self.cand_epoch = 1;
        }
        let epoch = self.cand_epoch;
        let LevelState {
            grid, cand_mark, ..
        } = self;
        let mut raw: Vec<u32> = Vec::new();
        let mut out: Vec<u32> = Vec::new();
        let sample_indices: Vec<usize> = if stroke.tool == Tool::Grab {
            vec![0]
        } else {
            (0..stroke.samples.len()).collect()
        };
        for &i in &sample_indices {
            let (radius, _) = stroke.effective(i);
            let centre = stroke.samples[i].pos;
            raw.clear();
            grid.query_unsorted(centre, radius, &mut raw);
            if stroke.symmetry == Symmetry::MirrorX {
                let mirrored = [-centre[0], centre[1], centre[2]];
                grid.query_unsorted(mirrored, radius, &mut raw);
            }
            for &v in &raw {
                if cand_mark[v as usize] != epoch {
                    cand_mark[v as usize] = epoch;
                    out.push(v);
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// Refresh cached normals after positions changed
    /// for `touched`: a vertex's normal can change only
    /// if one of its adjacent faces moved, i.e. it is
    /// touched or a topological neighbour of a touched
    /// vertex.
    fn refresh_normals(&mut self, touched: &[u32]) {
        let mut affected: Vec<u32> = Vec::new();
        for &v in touched {
            affected.push(v);
            affected.extend_from_slice(&self.neighbours[v as usize]);
        }
        affected.sort_unstable();
        affected.dedup();
        // Step 2 cure (measured, gate (v)): at a
        // subdivided level a stroke's affected set
        // (touched + neighbours) can cover most of the
        // level, and per-vertex `normal_for` calls cost
        // far more than the cold whole-level computation
        // (which is one tight face-order pass). The two
        // computations are byte-identical per vertex
        // (same contributions in the same face order —
        // the Step 1 equivalence), so past half the
        // level the cold pass is used. The choice is a
        // pure function of the affected count, so the
        // result is deterministic either way.
        if affected.len() * 2 > self.normals.len() {
            self.normals = self.doc.vertex_normals();
            return;
        }
        for v in affected {
            self.normals[v as usize] = self.doc.normal_for(&self.vertex_faces, v as usize);
        }
    }

    fn refresh_digest(&mut self, dirty: DirtySections, touched: &[u32]) {
        self.digest.refresh(&self.doc, dirty, touched);
    }
}

/// The one mesh stack. All faces drive a `MeshStack`;
/// none mutates a document directly. Step 2: the stack
/// carries the multiresolution level stack — level 0
/// is the base mesh `mesh.new` installs; higher levels
/// are built by `mesh.sculpt.set_level` through the
/// deterministic 1-to-4 split (`MeshDoc::subdivided`).
/// Exactly one level is active; strokes apply at the
/// active level to that level's buffer only.
#[derive(Debug, Default)]
pub struct MeshStack {
    levels: Vec<LevelState>,
    active: usize,
    /// The Step 3 retopo session, when one is open.
    /// Session state is stack state: session commands
    /// are undoable, and the op-log replays them like
    /// any other command.
    retopo: Option<crate::retopo::RetopoSession>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    op_log: Vec<OpEntry>,
    last_delta_bytes: usize,
}

/// The combined identity of a multi-level stack
/// (Step 2 extension of the per-section digest,
/// SPEC §2.2.3): with one built level it IS that
/// level's document hash — the Step 1 definition,
/// unchanged. With more levels it is SHA-256 over
/// `active=<n>` and each level's document hash in
/// level order, so the identity names every level's
/// buffer and the active level. The incremental path
/// recomposes this from the per-level cached digests;
/// the cold path recomputes every level's hash from
/// its canonical bytes; the digest-equality gate pins
/// incremental == cold after every command.
fn combined_hash(active: usize, level_hashes: &[String]) -> String {
    if level_hashes.len() == 1 {
        return level_hashes[0].clone();
    }
    let mut text = format!("active={active}");
    for (i, h) in level_hashes.iter().enumerate() {
        text.push_str(&format!(";level{i}={h}"));
    }
    sha256_hex(text.as_bytes())
}

impl MeshStack {
    pub fn new() -> Self {
        MeshStack::default()
    }

    pub fn capabilities(&self) -> [&'static str; 30] {
        CAPABILITIES
    }

    /// The open retopo session's target document, if a
    /// session is open (Step 3).
    pub fn retopo_target(&self) -> Option<&MeshDoc> {
        self.retopo.as_ref().map(|s| &s.target)
    }

    /// The open retopo session's source document, if a
    /// session is open (Step 3).
    pub fn retopo_source(&self) -> Option<&MeshDoc> {
        self.retopo.as_ref().map(|s| &s.source)
    }

    /// Whether a retopo session is open (Step 3).
    pub fn in_retopo_session(&self) -> bool {
        self.retopo.is_some()
    }

    /// The active level's document.
    pub fn document(&self) -> Option<&MeshDoc> {
        self.levels.get(self.active).map(|l| &l.doc)
    }

    /// The document at `level`, if that level is built.
    pub fn level_document(&self, level: u8) -> Option<&MeshDoc> {
        self.levels.get(level as usize).map(|l| &l.doc)
    }

    /// The number of built levels (0 before `mesh.new`).
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// The active level index.
    pub fn active_level(&self) -> u8 {
        self.active as u8
    }

    /// One built level's document hash from its cached
    /// incremental digest (empty if unbuilt).
    pub fn level_hash(&self, level: u8) -> String {
        self.levels
            .get(level as usize)
            .map(|l| l.digest.hash.clone())
            .unwrap_or_default()
    }

    /// The stack's document hash, recomposed from the
    /// per-level incremental digests (empty when no
    /// document exists). Equal to `cold_doc_hash()` at
    /// every point; the digest-equality gate pins that
    /// after every command, including `set_level` and
    /// cross-level sequences.
    pub fn doc_hash(&self) -> String {
        if self.levels.is_empty() {
            return String::new();
        }
        let hashes: Vec<String> = self.levels.iter().map(|l| l.digest.hash.clone()).collect();
        combined_hash(self.active, &hashes)
    }

    /// The cold document hash: every level's hash
    /// recomputed from its canonical bytes, recomposed
    /// by the same rule as `doc_hash`.
    pub fn cold_doc_hash(&self) -> String {
        if self.levels.is_empty() {
            return String::new();
        }
        let hashes: Vec<String> = self.levels.iter().map(|l| l.doc.hash()).collect();
        combined_hash(self.active, &hashes)
    }

    /// The serialised size of the most recent command's
    /// delta record (0 before any mutation).
    pub fn last_delta_bytes(&self) -> usize {
        self.last_delta_bytes
    }

    /// The exported artefact bytes. With one built
    /// level these are exactly the Step 1 canonical
    /// document bytes. With more levels they are the
    /// canonical JSON object `{"active_level":<n>,
    /// "levels":[<each level's canonical document>]}` —
    /// the whole multiresolution document, level order
    /// fixed, so replay byte-identity compares every
    /// level's buffer.
    pub fn artefact_bytes(&self) -> Result<Vec<u8>, MeshRefusal> {
        if self.levels.is_empty() {
            return Err(no_doc());
        }
        if self.levels.len() == 1 {
            return Ok(self.levels[0].doc.canonical_bytes());
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"{\"active_level\":");
        out.extend_from_slice(self.active.to_string().as_bytes());
        out.extend_from_slice(b",\"levels\":[");
        for (i, level) in self.levels.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            out.extend_from_slice(&level.doc.canonical_bytes());
        }
        out.extend_from_slice(b"]}");
        Ok(out)
    }

    fn require_doc(&self) -> Result<&MeshDoc, MeshRefusal> {
        self.document().ok_or_else(no_doc)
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
                self.redo.push(entry);
                Ok(self.doc_outcome(cmd))
            }
            Command::Redo => {
                let entry = self.redo.pop().ok_or_else(|| {
                    MeshRefusal::new("NothingToRedo", "the redo history is empty".to_string())
                })?;
                let (before, delta_bytes) = self.mutate(&entry.cmd)?;
                self.last_delta_bytes = delta_bytes;
                self.undo.push(HistoryEntry { before, ..entry });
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
                let (before, delta_bytes) = self.mutate(cmd)?;
                self.last_delta_bytes = delta_bytes;
                self.push_history(HistoryEntry {
                    cmd: cmd.clone(),
                    before,
                    delta_bytes,
                });
                Ok(self.outcome_for(cmd))
            }
        }
    }

    /// Apply one mutation command in place, returning
    /// its delta before-image and delta size. The
    /// affected level's incremental digest is refreshed
    /// before returning. Every refusal check runs
    /// before any field is touched, so a refused
    /// command leaves every level byte-identical.
    fn mutate(&mut self, cmd: &Command) -> Result<(BeforeImage, usize), MeshRefusal> {
        match cmd {
            Command::MeshNew(new_doc) => {
                if new_doc.level != 0 {
                    return Err(MeshRefusal::new(
                        "LevelMismatch",
                        format!(
                            "mesh.new installs the base mesh at level 0; the document is at level {}",
                            new_doc.level
                        ),
                    ));
                }
                new_doc.validate()?;
                let before = BeforeImage::WholeStack(if self.levels.is_empty() {
                    None
                } else {
                    Some((
                        self.levels.iter().map(|l| l.doc.clone()).collect(),
                        self.active,
                    ))
                });
                let delta = new_doc.canonical_bytes().len();
                self.levels = vec![LevelState::build(new_doc.clone())];
                self.active = 0;
                Ok((before, delta))
            }
            Command::SetLevel(target) => {
                self.require_doc()?;
                if *target > MAX_LEVEL {
                    return Err(MeshRefusal::new(
                        "LevelOutOfBounds",
                        format!(
                            "level {target} exceeds the multiresolution bound of {MAX_LEVEL}"
                        ),
                    ));
                }
                let before = BeforeImage::SetLevel {
                    prev_active: self.active,
                    prev_built: self.levels.len(),
                };
                // Build every missing level up to the
                // target, in order, each a pure function
                // of the level below. Building is the
                // command's own work: its cost is
                // O(new level size), and its delta
                // record is the two counters above —
                // the built levels are reproducible by
                // re-execution, so no buffer is stored.
                while self.levels.len() <= *target as usize {
                    let next = self
                        .levels
                        .last()
                        .expect("base level exists")
                        .doc
                        .subdivided()?;
                    self.levels.push(LevelState::build(next));
                }
                self.active = *target as usize;
                Ok((before, 16))
            }
            Command::Sculpt(stroke) => {
                let active = self.active;
                let max_built = self.levels.len().saturating_sub(1) as u8;
                {
                    let doc = self.require_doc()?;
                    stroke.validate(doc.level, max_built)?;
                }
                // Locate the touched-set candidates
                // through the active level's grid
                // (epoch-marked gathering, sorted into
                // index order by the gather).
                let candidates = self.levels[active].gather_candidates(stroke);
                let level = &self.levels[active];
                let doc = &level.doc;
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
                    &level.normals,
                    &level.neighbours,
                );
                let before = BeforeImage::Sculpt {
                    level: stroke.level,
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
                let level = &mut self.levels[active];
                for &(idx, new_mask) in &effect.mask {
                    level.doc.mask[idx as usize] = new_mask;
                }
                let mut touched: Vec<u32> = Vec::new();
                for &(idx, new_pos) in &effect.positions {
                    level.doc.positions[idx as usize] = new_pos;
                    level.grid.update(idx, new_pos);
                    touched.push(idx);
                }
                level.refresh_normals(&touched);
                let digest_touched: Vec<u32> = if stroke.tool == Tool::Mask {
                    effect.mask.iter().map(|&(idx, _)| idx).collect()
                } else {
                    touched.clone()
                };
                level.refresh_digest(dirty, &digest_touched);
                Ok((before, delta))
            }
            // ---- Step 3: bounded repair (SPEC §6), at
            // the active level. Each operation is a
            // pure document-to-document function; the
            // stack wraps it with its before-image.
            Command::RepairMergeDuplicates(p) => {
                let cur = self.require_doc()?.clone();
                let (new_doc, _stats) = crate::repair::merge_duplicates(&cur, p)?;
                let delta = cur.canonical_bytes().len();
                let before = BeforeImage::WholeLevel {
                    level: self.active as u8,
                    doc: cur,
                };
                self.replace_active_doc(new_doc);
                Ok((before, delta))
            }
            Command::RepairWeld(p) => {
                let cur = self.require_doc()?.clone();
                let (new_doc, _stats) = crate::repair::weld(&cur, p)?;
                let delta = cur.canonical_bytes().len();
                let before = BeforeImage::WholeLevel {
                    level: self.active as u8,
                    doc: cur,
                };
                self.replace_active_doc(new_doc);
                Ok((before, delta))
            }
            Command::RepairFillHoles(p) => {
                let cur = self.require_doc()?.clone();
                let (new_doc, _filled) = crate::repair::fill_holes(&cur, p)?;
                let delta = cur.canonical_bytes().len();
                let before = BeforeImage::WholeLevel {
                    level: self.active as u8,
                    doc: cur,
                };
                self.replace_active_doc(new_doc);
                Ok((before, delta))
            }
            Command::RepairRemoveDegenerate(p) => {
                let cur = self.require_doc()?.clone();
                let (new_doc, removed) = crate::repair::remove_degenerate(&cur, p)?;
                let before = BeforeImage::FacesOnly {
                    level: self.active as u8,
                    faces: cur.faces.clone(),
                };
                let delta = removed * 16 + 16;
                self.replace_active_doc(new_doc);
                Ok((before, delta))
            }
            Command::RepairFixNormals => {
                let cur = self.require_doc()?.clone();
                let overfull = crate::repair::overfull_edges(&cur);
                if let Some(&(a, b)) = overfull.first() {
                    return Err(MeshRefusal::new(
                        "NonManifoldInput",
                        format!(
                            "{} edges carry more than two faces (first: ({a}, {b})); splitting them is mesh.repair.make_manifold's job",
                            overfull.len()
                        ),
                    ));
                }
                // Normals are derived state: the command
                // re-derives the active level's cache
                // from the cold definition. The document
                // itself is unchanged.
                let active = self.active;
                self.levels[active].normals = cur.vertex_normals();
                Ok((BeforeImage::NoChange, 0))
            }
            Command::RepairMakeManifold => {
                let cur = self.require_doc()?.clone();
                let new_doc = crate::repair::make_manifold(&cur)?;
                let delta = cur.canonical_bytes().len();
                let before = BeforeImage::WholeLevel {
                    level: self.active as u8,
                    doc: cur,
                };
                self.replace_active_doc(new_doc);
                Ok((before, delta))
            }
            // ---- Step 3: retopo session (SPEC §5).
            Command::RetopoBegin(p) => {
                self.require_doc()?;
                let source_level = p.source_level.unwrap_or(self.active as u8);
                let source = self
                    .level_document(source_level)
                    .ok_or_else(|| {
                        MeshRefusal::new(
                            "SourceLevelNotBuilt",
                            format!(
                                "retopo source level {source_level} is not built; the stack has {} level(s)",
                                self.levels.len()
                            ),
                        )
                    })?
                    .clone();
                let name = p
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("{}-retopo", source.name));
                let delta = source.positions.len() * 16;
                let before = BeforeImage::SessionBegin(self.retopo.clone());
                self.retopo = Some(crate::retopo::RetopoSession {
                    source,
                    target: crate::retopo::empty_target(&name),
                });
                Ok((before, delta))
            }
            Command::RetopoQuadPatch(p) => {
                let session = self.require_session()?.clone();
                if !session.target.positions.is_empty() {
                    return Err(MeshRefusal::new(
                        "RetopoTargetNotEmpty",
                        "quad_patch places a patch on an empty target; this session's target already has vertices"
                            .to_string(),
                    ));
                }
                let new_target =
                    crate::retopo::quad_patch(&session.source, &session.target.name, p)?;
                let delta = new_target.positions.len() * 16;
                let before = BeforeImage::SessionTarget(session.target.clone());
                if let Some(s) = &mut self.retopo {
                    s.target = new_target;
                }
                Ok((before, delta))
            }
            Command::RetopoProject => {
                let session = self.require_session()?.clone();
                if session.target.positions.is_empty() {
                    return Err(MeshRefusal::new(
                        "EmptyRetopoTarget",
                        "the retopo target has no vertices to project".to_string(),
                    ));
                }
                let new_target =
                    crate::retopo::project_target(&session.source, &session.target)?;
                let delta = new_target.positions.len() * 16;
                let before = BeforeImage::SessionTarget(session.target.clone());
                if let Some(s) = &mut self.retopo {
                    s.target = new_target;
                }
                Ok((before, delta))
            }
            Command::RetopoQuadExtend(p) => {
                let session = self.require_session()?.clone();
                if session.target.positions.is_empty() {
                    return Err(MeshRefusal::new(
                        "EmptyRetopoTarget",
                        "the retopo target has no patch to extend".to_string(),
                    ));
                }
                let new_target =
                    crate::retopo::quad_extend(&session.source, &session.target, p)?;
                let delta = new_target.positions.len() * 16;
                let before = BeforeImage::SessionTarget(session.target.clone());
                if let Some(s) = &mut self.retopo {
                    s.target = new_target;
                }
                Ok((before, delta))
            }
            Command::RetopoRelax(p) => {
                let session = self.require_session()?.clone();
                if session.target.positions.is_empty() {
                    return Err(MeshRefusal::new(
                        "EmptyRetopoTarget",
                        "the retopo target has no vertices to relax".to_string(),
                    ));
                }
                let new_target =
                    crate::retopo::relax_target(&session.source, &session.target, p)?;
                let delta = new_target.positions.len() * 16;
                let before = BeforeImage::SessionTarget(session.target.clone());
                if let Some(s) = &mut self.retopo {
                    s.target = new_target;
                }
                Ok((before, delta))
            }
            Command::RetopoCommit(p) => {
                let session = self.require_session()?.clone();
                let failing = crate::retopo::commit_checks(&session.target, p);
                if !failing.is_empty() {
                    return Err(MeshRefusal::new(
                        "CommitChecksFailed",
                        format!(
                            "retopo commit refused; failing checks: {}",
                            failing.join("; ")
                        ),
                    ));
                }
                let new_doc = session.target.clone();
                let delta = new_doc.canonical_bytes().len();
                let before = BeforeImage::CommitImage {
                    levels: (
                        self.levels.iter().map(|l| l.doc.clone()).collect(),
                        self.active,
                    ),
                    session,
                };
                self.levels = vec![LevelState::build(new_doc)];
                self.active = 0;
                self.retopo = None;
                Ok((before, delta))
            }
            // ---- Step 3: UV commands (SPEC §6), at
            // the active level.
            Command::UvSeamMark(p) => {
                let active = self.active;
                let cur = self.require_doc()?;
                let new_seams = crate::uv::seam_mark(cur, p)?;
                let before = BeforeImage::SeamsOnly {
                    level: active as u8,
                    seams: cur.seams.clone(),
                };
                let delta = p.edges.len() * 8;
                let level = &mut self.levels[active];
                level.doc.seams = new_seams;
                level.refresh_digest(SECTION_SEAMS, &[]);
                Ok((before, delta))
            }
            Command::UvSeamClear(p) => {
                let active = self.active;
                let cur = self.require_doc()?;
                let new_seams = crate::uv::seam_clear(cur, p)?;
                let before = BeforeImage::SeamsOnly {
                    level: active as u8,
                    seams: cur.seams.clone(),
                };
                let delta = p.edges.len() * 8;
                let level = &mut self.levels[active];
                level.doc.seams = new_seams;
                level.refresh_digest(SECTION_SEAMS, &[]);
                Ok((before, delta))
            }
            Command::UvUnwrap(p) => {
                let cur = self.require_doc()?.clone();
                let new_doc = crate::uv::unwrap(&cur, p)?;
                let delta = cur.canonical_bytes().len();
                let before = BeforeImage::WholeLevel {
                    level: self.active as u8,
                    doc: cur,
                };
                self.replace_active_doc(new_doc);
                Ok((before, delta))
            }
            Command::UvPack(p) => {
                let active = self.active;
                let cur = self.require_doc()?.clone();
                let new_doc = crate::uv::pack(&cur, p)?;
                let before = BeforeImage::UvOnly {
                    level: active as u8,
                    uv: cur.uv.clone(),
                };
                let delta = cur.uv.len() * 8;
                let touched: Vec<u32> = (0..cur.uv.len() as u32).collect();
                let level = &mut self.levels[active];
                level.doc.uv = new_doc.uv;
                level.refresh_digest(SECTION_UV, &touched);
                Ok((before, delta))
            }
            Command::UvRepair(p) => {
                let cur = self.require_doc()?.clone();
                let (new_doc, _report) = crate::uv::repair(&cur, p)?;
                let delta = cur.canonical_bytes().len();
                let before = BeforeImage::WholeLevel {
                    level: self.active as u8,
                    doc: cur,
                };
                self.replace_active_doc(new_doc);
                Ok((before, delta))
            }
            _ => Err(MeshRefusal::new(
                "NotAMutation",
                format!("{} is not a mutation command", cmd.name()),
            )),
        }
    }

    /// Apply a delta record's before-image (undo). A
    /// sculpt record applies to its own level's buffer
    /// only, whatever the active level is — strokes at
    /// other levels are disjoint and stay intact.
    fn apply_before(&mut self, before: &BeforeImage) {
        match before {
            BeforeImage::WholeStack(previous) => {
                match previous {
                    Some((docs, active)) => {
                        self.levels =
                            docs.iter().cloned().map(LevelState::build).collect();
                        self.active = *active;
                    }
                    None => {
                        self.levels = Vec::new();
                        self.active = 0;
                    }
                }
            }
            BeforeImage::SetLevel {
                prev_active,
                prev_built,
            } => {
                self.levels.truncate(*prev_built);
                self.active = *prev_active;
            }
            BeforeImage::WholeLevel { level, doc } => {
                if (*level as usize) < self.levels.len() {
                    self.levels[*level as usize] = LevelState::build(doc.clone());
                }
            }
            BeforeImage::FacesOnly { level, faces } => {
                if let Some(state) = self.levels.get(*level as usize) {
                    let mut doc = state.doc.clone();
                    doc.faces = faces.clone();
                    self.levels[*level as usize] = LevelState::build(doc);
                }
            }
            BeforeImage::UvOnly { level, uv } => {
                if let Some(state) = self.levels.get_mut(*level as usize) {
                    state.doc.uv = uv.clone();
                    let touched: Vec<u32> = (0..uv.len() as u32).collect();
                    state.refresh_digest(SECTION_UV, &touched);
                }
            }
            BeforeImage::SeamsOnly { level, seams } => {
                if let Some(state) = self.levels.get_mut(*level as usize) {
                    state.doc.seams = seams.clone();
                    state.refresh_digest(SECTION_SEAMS, &[]);
                }
            }
            BeforeImage::NoChange => {}
            BeforeImage::SessionBegin(previous) => {
                self.retopo = previous.clone();
            }
            BeforeImage::SessionTarget(previous_target) => {
                if let Some(session) = &mut self.retopo {
                    session.target = previous_target.clone();
                }
            }
            BeforeImage::CommitImage { levels, session } => {
                let (docs, active) = levels;
                self.levels = docs.iter().cloned().map(LevelState::build).collect();
                self.active = *active;
                self.retopo = Some(session.clone());
            }
            BeforeImage::Sculpt {
                level,
                positions,
                mask,
            } => {
                let Some(state) = self.levels.get_mut(*level as usize) else {
                    return;
                };
                for &(idx, old) in mask {
                    state.doc.mask[idx as usize] = old;
                }
                let mut touched: Vec<u32> = Vec::new();
                for &(idx, old) in positions {
                    state.doc.positions[idx as usize] = old;
                    state.grid.update(idx, old);
                    touched.push(idx);
                }
                state.refresh_normals(&touched);
                let (dirty, digest_touched): (DirtySections, Vec<u32>) =
                    if positions.is_empty() {
                        (SECTION_MASK, mask.iter().map(|&(idx, _)| idx).collect())
                    } else {
                        (SECTION_POSITIONS, touched.clone())
                    };
                state.refresh_digest(dirty, &digest_touched);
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

    /// The outcome of a mutation command. Retopo
    /// session commands (begin / patch / project /
    /// extend / relax) do not change the stack's
    /// document — their outcome digest is the session
    /// TARGET's document hash, the artefact those
    /// commands actually produce. `retopo.commit`
    /// installs the target as the document, so it
    /// reports the stack hash like every other
    /// document command.
    fn outcome_for(&self, cmd: &Command) -> Outcome {
        if matches!(
            cmd,
            Command::RetopoBegin(_)
                | Command::RetopoProject
                | Command::RetopoQuadPatch(_)
                | Command::RetopoQuadExtend(_)
                | Command::RetopoRelax(_)
        ) {
            if let Some(session) = &self.retopo {
                let digest = session.target.hash();
                return Outcome {
                    capability: cmd.name(),
                    digest: digest.clone(),
                    line: format!("{} {digest}", cmd.name()),
                };
            }
        }
        self.doc_outcome(cmd)
    }

    fn require_session(&self) -> Result<&crate::retopo::RetopoSession, MeshRefusal> {
        self.retopo.as_ref().ok_or_else(|| {
            MeshRefusal::new(
                "NoRetopoSession",
                "no retopo session is open; mesh.retopo.begin opens one".to_string(),
            )
        })
    }

    /// Replace the active level's document wholesale
    /// (Step 3's whole-level commands): the level's
    /// caches — digest, grid, adjacency, normals — are
    /// rebuilt from the new document, so the
    /// incremental digest equals the cold definition
    /// by the same construction as a level build.
    fn replace_active_doc(&mut self, new_doc: MeshDoc) {
        let active = self.active;
        self.levels[active] = LevelState::build(new_doc);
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
            built_levels: self.levels.len(),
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
    /// The number of built multiresolution levels.
    pub built_levels: usize,
    pub vertex_count: usize,
    pub face_count: usize,
    pub quad_count: usize,
    pub triangle_count: usize,
    pub masked_count: usize,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
}
