//! The cel-sequence document mode (OpenToonz adaptation
//! Item 10, INVENTORY SS2.10): a paint document as an
//! ordered sequence of frames, for hand-authored raster
//! frame animation.
//!
//! The design lifts [`Document`]'s own discipline one
//! level. A frame is a full paint document — its own base,
//! layer stack, and op log, replayed bit-identically by
//! the document core's existing rules. The sequence adds
//! a second log of *frame operations* ([`SeqOp`]) that is
//! the sequence's source of truth: the frame list always
//! equals the replay of `seq_ops[..cursor]` over an empty
//! sequence, exactly as a document's layer stack equals
//! the replay of its ops. Mutations validate completely
//! before touching anything, so a refused op leaves the
//! sequence bit-identical; undo and redo move the cursor
//! and re-derive the frames by log-walking.
//!
//! Each frame also carries a *hold*: the number of
//! timeline slots it is exposed for. The expanded timeline
//! is a derived view ([`CelSequence::timeline`]), never
//! stored.
//!
//! Memory discipline: each frame document keeps the
//! document core's own resident-memory cap (a paint op
//! that would breach it is refused inside the frame,
//! atomically, before the sequence log moves). Structural
//! growth is bounded twice over: [`FRAMES_MAX`] frames,
//! and a sequence-wide resident cap enforced at insert
//! and duplicate time from the frames' measured resident
//! bytes.
//!
//! The container format is `torogao-paint-seq/1`: a
//! directory holding `header.ron` (the commit point,
//! written last), `sequence.ron` (the frame-op log),
//! `frames/frame-NNNN/` (one ordinary `torogao-paint/1`
//! container per frame, cross-checked against replay at
//! load), and `bases/<sha256>.png` (every raster base the
//! log references, named by its pixel hash). Strict
//! parsing throughout, in the document format's style.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::document::{BaseRaster, Document, MEMORY_CAP_BYTES};
use crate::error::{PaintError, PaintResult};
use crate::format::read_bounded;
use crate::hash::{from_hex, sha256_bytes, to_hex};
use crate::ops::Op;

/// Frame count ceiling for one sequence.
pub const FRAMES_MAX: usize = 512;
/// Frame-op log length ceiling (mirrors the document
/// core's `OPS_MAX` reasoning: bounds replay work).
pub const SEQ_OPS_MAX: usize = 100_000;
/// Hold ceiling: one frame may occupy at most this many
/// timeline slots.
pub const HOLD_MAX: u32 = 4096;
/// Sequence-wide resident-memory cap in bytes, enforced
/// at frame insert/duplicate (the document cap, applied
/// to the sequence as a whole).
pub const SEQUENCE_MEMORY_CAP_BYTES: u64 = MEMORY_CAP_BYTES;

/// The sequence format tag written in every header.
pub const SEQ_FORMAT_TAG: &str = "torogao-paint-seq/1";
/// The sequence format major version this build reads.
pub const SEQ_FORMAT_MAJOR: u32 = 1;
/// The sequence format minor version.
pub const SEQ_FORMAT_MINOR: u32 = 0;
/// Ceiling on `sequence.ron` bytes.
pub const SEQUENCE_FILE_BYTES_MAX: usize = 1024 * 1024 * 1024;

/// One frame operation: a verb-shaped record, fully
/// parameterized and replayable without session state,
/// in the op log's style. Paint edits are routed through
/// [`SeqOp::Paint`], so one log orders every change a
/// sequence ever undergoes. (No `Debug`: the base raster
/// type does not derive it.)
#[derive(Clone)]
pub enum SeqOp {
    /// Insert a new frame at `at` (0..=frame count),
    /// starting from `base` with the given hold. The
    /// frame's paint history begins empty.
    FrameInsert {
        /// Insertion index.
        at: usize,
        /// The new frame's base raster.
        base: BaseRaster,
        /// Timeline slots the frame is exposed for.
        hold: u32,
    },
    /// Remove the frame at `at` and its paint history.
    FrameRemove {
        /// Frame index.
        at: usize,
    },
    /// Duplicate the frame at `at`, inserting the copy
    /// directly after it. The copy is independent: later
    /// paint on either frame never touches the other.
    FrameDuplicate {
        /// Frame index.
        at: usize,
    },
    /// Move the frame at `from` to index `to`.
    FrameMove {
        /// Source index.
        from: usize,
        /// Destination index.
        to: usize,
    },
    /// Set the frame at `at`'s hold (timeline slots).
    FrameSetHold {
        /// Frame index.
        at: usize,
        /// New hold, 1..=[`HOLD_MAX`].
        hold: u32,
    },
    /// Apply one paint op to the frame at `frame`. The
    /// op is validated and applied by that frame's own
    /// document, under its rules; a refusal refuses the
    /// whole sequence op atomically.
    Paint {
        /// Frame index.
        frame: usize,
        /// The paint op to apply to the frame.
        op: Op,
    },
}

impl SeqOp {
    /// The command-vocabulary name of this op (the
    /// editor command-stack standard's stable identifier
    /// for the mutation it performs).
    pub fn name(&self) -> &'static str {
        match self {
            SeqOp::FrameInsert { .. } => "insert-frame",
            SeqOp::FrameRemove { .. } => "remove-frame",
            SeqOp::FrameDuplicate { .. } => "duplicate-frame",
            SeqOp::FrameMove { .. } => "move-frame",
            SeqOp::FrameSetHold { .. } => "set-frame-hold",
            SeqOp::Paint { .. } => "paint-frame",
        }
    }
}

/// One frame of a sequence: a paint document plus its
/// hold. The document's own cursor is always at its log's
/// end — frame-level history is the sequence log's job.
struct FrameState {
    hold: u32,
    doc: Document,
}

/// A cel sequence: an ordered list of paint-document
/// frames under a frame-op log. See the module docs for
/// the invariant this type maintains.
pub struct CelSequence {
    width: u32,
    height: u32,
    frames: Vec<FrameState>,
    ops: Vec<SeqOp>,
    cursor: usize,
    truncated_ops: u32,
}

impl CelSequence {
    /// A new, empty sequence on a `width` x `height`
    /// canvas (the canvas bounds are the document core's).
    pub fn new(width: u32, height: u32) -> PaintResult<CelSequence> {
        // The document core owns the canvas bounds; an
        // empty document is the cheapest way to ask it.
        Document::new_empty(width, height)?;
        Ok(CelSequence {
            width,
            height,
            frames: Vec::new(),
            ops: Vec::new(),
            cursor: 0,
            truncated_ops: 0,
        })
    }

    /// Rebuild a sequence from its frame-op log,
    /// replaying with full validation (the loader's
    /// constructor, mirroring `Document::from_parts`).
    pub fn from_parts(
        width: u32,
        height: u32,
        ops: Vec<SeqOp>,
        truncated_ops: u32,
    ) -> PaintResult<CelSequence> {
        let mut seq = CelSequence::new(width, height)?;
        seq.truncated_ops = truncated_ops;
        for op in ops {
            seq.apply_seq_op(op)?;
        }
        Ok(seq)
    }

    /// Canvas width in px.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Canvas height in px.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Frames currently in the sequence.
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// One frame's document, by index.
    pub fn frame(&self, at: usize) -> Option<&Document> {
        self.frames.get(at).map(|frame| &frame.doc)
    }

    /// One frame's hold (timeline slots), by index.
    pub fn hold(&self, at: usize) -> Option<u32> {
        self.frames.get(at).map(|frame| frame.hold)
    }

    /// The full frame-op log (including any redo tail).
    pub fn ops(&self) -> &[SeqOp] {
        &self.ops
    }

    /// How many frame ops are currently applied.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// True when there is an applied frame op to undo.
    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    /// True when there is an undone frame op to redo.
    pub fn can_redo(&self) -> bool {
        self.cursor < self.ops.len()
    }

    /// Frame ops dropped by redo-tail truncation,
    /// cumulative (provenance, as in the document core).
    pub fn truncated_ops(&self) -> u32 {
        self.truncated_ops
    }

    /// Resident bytes now: the sum of the frames'
    /// resident bytes.
    pub fn resident_bytes(&self) -> u64 {
        self.frames
            .iter()
            .map(|frame| frame.doc.resident_bytes())
            .sum()
    }

    /// Per-frame composite hashes, in sequence order:
    /// the replay gate's per-frame evidence.
    pub fn frame_hashes(&self) -> Vec<[u8; 32]> {
        self.frames
            .iter()
            .map(|frame| frame.doc.composite_hash())
            .collect()
    }

    /// SHA-256 over the sequence's identity: dimensions,
    /// and per frame its hold, paint-op count, truncated
    /// count, and composite hash. Two sequences with the
    /// same hash agree on every frame's pixels and log
    /// shape.
    pub fn sequence_hash(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(self.width.to_le_bytes());
        hasher.update(self.height.to_le_bytes());
        hasher.update((self.frames.len() as u64).to_le_bytes());
        for frame in &self.frames {
            hasher.update(frame.hold.to_le_bytes());
            hasher.update((frame.doc.ops().len() as u64).to_le_bytes());
            hasher.update(frame.doc.truncated_ops().to_le_bytes());
            hasher.update(frame.doc.composite_hash());
        }
        hasher.finalize().into()
    }

    /// The expanded timeline: one frame index per slot,
    /// each frame repeated `hold` times, in order.
    pub fn timeline(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for (index, frame) in self.frames.iter().enumerate() {
            for _ in 0..frame.hold {
                out.push(index);
            }
        }
        out
    }

    /// Total timeline slots (the sum of the holds).
    pub fn timeline_len(&self) -> usize {
        self.frames.iter().map(|frame| frame.hold as usize).sum()
    }

    /// The frame exposed at timeline `slot`, if any.
    pub fn frame_at_slot(&self, slot: usize) -> Option<usize> {
        let mut base = 0usize;
        for (index, frame) in self.frames.iter().enumerate() {
            let end = base + frame.hold as usize;
            if slot < end {
                return Some(index);
            }
            base = end;
        }
        None
    }

    /// Insert a frame (a frame op; see [`SeqOp::FrameInsert`]).
    pub fn insert_frame(&mut self, at: usize, base: BaseRaster, hold: u32) -> PaintResult<()> {
        self.apply_seq_op(SeqOp::FrameInsert { at, base, hold })
    }

    /// Remove a frame (a frame op).
    pub fn remove_frame(&mut self, at: usize) -> PaintResult<()> {
        self.apply_seq_op(SeqOp::FrameRemove { at })
    }

    /// Duplicate a frame (a frame op).
    pub fn duplicate_frame(&mut self, at: usize) -> PaintResult<()> {
        self.apply_seq_op(SeqOp::FrameDuplicate { at })
    }

    /// Move a frame (a frame op).
    pub fn move_frame(&mut self, from: usize, to: usize) -> PaintResult<()> {
        self.apply_seq_op(SeqOp::FrameMove { from, to })
    }

    /// Set a frame's hold (a frame op).
    pub fn set_hold(&mut self, at: usize, hold: u32) -> PaintResult<()> {
        self.apply_seq_op(SeqOp::FrameSetHold { at, hold })
    }

    /// Apply a paint op to one frame (a frame op).
    pub fn paint(&mut self, frame: usize, op: Op) -> PaintResult<()> {
        self.apply_seq_op(SeqOp::Paint { frame, op })
    }

    /// Apply one frame op: validate fully, mutate the
    /// derived frame list, then record. A refused op
    /// leaves the sequence bit-identical (for
    /// [`SeqOp::Paint`], atomicity is the frame document's
    /// own guarantee, and it is applied before the log
    /// moves).
    pub fn apply_seq_op(&mut self, op: SeqOp) -> PaintResult<()> {
        if self.ops.len() >= SEQ_OPS_MAX {
            return Err(PaintError::limit(
                "sequence op log length",
                self.ops.len() as u64 + 1,
                SEQ_OPS_MAX as u64,
            ));
        }
        self.validate_seq_op(&op)?;
        match &op {
            SeqOp::Paint { frame, op: inner } => {
                // The frame document validates and applies
                // atomically; a refusal returns here with
                // the sequence untouched.
                self.frames[*frame].doc.apply_op(inner.clone())?;
            }
            _ => apply_seq_to_frames(&mut self.frames, &op, self.width, self.height),
        }
        self.truncate_redo_tail();
        self.ops.push(op);
        self.cursor += 1;
        Ok(())
    }

    /// Drop the redo tail, if any, counting the dropped
    /// ops as provenance. Saving does this too.
    pub fn truncate_redo_tail(&mut self) {
        if self.cursor < self.ops.len() {
            let dropped = (self.ops.len() - self.cursor) as u32;
            self.truncated_ops = self.truncated_ops.saturating_add(dropped);
            self.ops.truncate(self.cursor);
        }
    }

    /// Move the undo cursor back one frame op and
    /// re-derive the frames by log-walking. False when
    /// there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        self.rebuild_frames();
        true
    }

    /// Move the undo cursor forward one frame op and
    /// re-derive. False when there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        if self.cursor >= self.ops.len() {
            return false;
        }
        self.cursor += 1;
        self.rebuild_frames();
        true
    }

    /// Re-derive the frame list from `ops[..cursor]` (the
    /// log-walk behind undo and redo).
    fn rebuild_frames(&mut self) {
        let mut frames: Vec<FrameState> = Vec::new();
        for op in &self.ops[..self.cursor] {
            apply_seq_to_frames(&mut frames, op, self.width, self.height);
        }
        self.frames = frames;
    }

    /// Validate a frame op against the current frame
    /// list. Every sequence-level refusal path lives
    /// here, ahead of any mutation. (Paint ops are
    /// validated by the target frame's document.)
    fn validate_seq_op(&self, op: &SeqOp) -> PaintResult<()> {
        match op {
            SeqOp::FrameInsert { at, base, hold } => {
                if *at > self.frames.len() {
                    return Err(PaintError::invalid(format!(
                        "insert index {at} is past the {}-frame sequence",
                        self.frames.len()
                    )));
                }
                if self.frames.len() >= FRAMES_MAX {
                    return Err(PaintError::limit(
                        "frame count",
                        self.frames.len() as u64 + 1,
                        FRAMES_MAX as u64,
                    ));
                }
                validate_hold(*hold)?;
                if let BaseRaster::Raster { pixels, .. } = base {
                    let expected = (self.width as usize) * (self.height as usize) * 4;
                    if pixels.len() != expected {
                        return Err(PaintError::format(format!(
                            "frame base raster has {} bytes, canvas needs {expected}",
                            pixels.len()
                        )));
                    }
                }
                let resident = self.resident_bytes();
                let additional = base.resident_bytes();
                if resident + additional > SEQUENCE_MEMORY_CAP_BYTES {
                    return Err(PaintError::MemoryCap {
                        cap_bytes: SEQUENCE_MEMORY_CAP_BYTES,
                        resident_bytes: resident,
                        additional_bytes: additional,
                    });
                }
            }
            SeqOp::FrameRemove { at } => {
                self.require_frame(*at)?;
            }
            SeqOp::FrameDuplicate { at } => {
                self.require_frame(*at)?;
                if self.frames.len() >= FRAMES_MAX {
                    return Err(PaintError::limit(
                        "frame count",
                        self.frames.len() as u64 + 1,
                        FRAMES_MAX as u64,
                    ));
                }
                let resident = self.resident_bytes();
                let additional = self.frames[*at].doc.resident_bytes();
                if resident + additional > SEQUENCE_MEMORY_CAP_BYTES {
                    return Err(PaintError::MemoryCap {
                        cap_bytes: SEQUENCE_MEMORY_CAP_BYTES,
                        resident_bytes: resident,
                        additional_bytes: additional,
                    });
                }
            }
            SeqOp::FrameMove { from, to } => {
                self.require_frame(*from)?;
                self.require_frame(*to)?;
            }
            SeqOp::FrameSetHold { at, hold } => {
                self.require_frame(*at)?;
                validate_hold(*hold)?;
            }
            SeqOp::Paint { frame, .. } => {
                self.require_frame(*frame)?;
            }
        }
        Ok(())
    }

    fn require_frame(&self, at: usize) -> PaintResult<()> {
        if at >= self.frames.len() {
            return Err(PaintError::invalid(format!(
                "frame index {at} is outside the {}-frame sequence",
                self.frames.len()
            )));
        }
        Ok(())
    }
}

/// A hold is a positive slot count under the ceiling.
fn validate_hold(hold: u32) -> PaintResult<()> {
    if hold == 0 || hold > HOLD_MAX {
        return Err(PaintError::limit(
            "frame hold",
            u64::from(hold),
            u64::from(HOLD_MAX),
        ));
    }
    Ok(())
}

/// Apply a validated frame op to a frame list. Shared by
/// the live path and by replay, so the two can never
/// drift. Paint is applied here only on the replay path
/// (the live path applies it through the frame document
/// first, for atomic refusal); the result is identical.
fn apply_seq_to_frames(frames: &mut Vec<FrameState>, op: &SeqOp, width: u32, height: u32) {
    match op {
        SeqOp::FrameInsert { at, base, hold } => {
            let doc =
                Document::from_parts(width, height, base.clone(), Vec::new(), 0, Vec::new(), None)
                    .expect("validated frame base builds a document");
            frames.insert(*at, FrameState { hold: *hold, doc });
        }
        SeqOp::FrameRemove { at } => {
            frames.remove(*at);
        }
        SeqOp::FrameDuplicate { at } => {
            let source = &frames[*at];
            let doc = Document::from_parts(
                width,
                height,
                source.doc.base().clone(),
                source.doc.ops().to_vec(),
                source.doc.truncated_ops(),
                source.doc.sources().to_vec(),
                source.doc.palette_source().cloned(),
            )
            .expect("a held frame's parts rebuild the frame");
            let hold = source.hold;
            frames.insert(*at + 1, FrameState { hold, doc });
        }
        SeqOp::FrameMove { from, to } => {
            let frame = frames.remove(*from);
            frames.insert(*to, frame);
        }
        SeqOp::FrameSetHold { at, hold } => {
            frames[*at].hold = *hold;
        }
        SeqOp::Paint { frame, op: inner } => {
            frames[*frame]
                .doc
                .apply_op(inner.clone())
                .expect("replay of a validated paint op applies");
        }
    }
}

// ----------------------------------------------------------------
// The `torogao-paint-seq/1` container.
// ----------------------------------------------------------------

/// Parse RON text with the document format's strictness.
fn parse_ron<T: for<'de> Deserialize<'de>>(text: &[u8], what: &str) -> PaintResult<T> {
    let text = std::str::from_utf8(text)
        .map_err(|_| PaintError::format(format!("{what} is not UTF-8")))?;
    ron::from_str(text).map_err(|err| PaintError::format(format!("{what} parse failed: {err}")))
}

/// Serialize a record to deterministic RON text.
fn to_ron<T: Serialize>(value: &T, what: &str) -> PaintResult<String> {
    ron::ser::to_string_pretty(value, ron::ser::PrettyConfig::new())
        .map_err(|err| PaintError::format(format!("{what} serialize failed: {err}")))
}

/// Write a file, mapping failures into the typed error.
fn write_file(path: &Path, bytes: &[u8]) -> PaintResult<()> {
    std::fs::write(path, bytes).map_err(|err| PaintError::io("write", path, &err))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeqHeaderFile {
    format: String,
    major: u32,
    minor: u32,
    width: u32,
    height: u32,
    frame_count: usize,
    holds: Vec<u32>,
    frame_hashes: Vec<String>,
    created_by: String,
    crate_version: String,
    truncated_ops: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeqOpsFile {
    ops: Vec<SeqOpRecord>,
}

/// The frame-op log's serialized form: identical to
/// [`SeqOp`] except that a raster base is named by its
/// pixel hash, the pixels living under `bases/`.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op")]
enum SeqOpRecord {
    FrameInsert {
        at: usize,
        base: BaseRecord,
        hold: u32,
    },
    FrameRemove {
        at: usize,
    },
    FrameDuplicate {
        at: usize,
    },
    FrameMove {
        from: usize,
        to: usize,
    },
    FrameSetHold {
        at: usize,
        hold: u32,
    },
    Paint {
        frame: usize,
        paint: Op,
    },
}

/// A frame base's serialized form: a kind tag plus the
/// pixel hash when the kind is `raster`. A plain struct,
/// not an enum — a unit variant does not survive serde's
/// content buffering inside the internally tagged
/// [`SeqOpRecord`], which the round-trip test proves.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BaseRecord {
    kind: String,
    sha256: Option<String>,
}

/// Save a sequence into `dir` (created if needed). The
/// redo tail is truncated first, as in the document
/// format. Frame containers are written first, then the
/// bases the log references, then the log, and the
/// header last: it is the commit point.
pub fn save_sequence(seq: &mut CelSequence, dir: &Path) -> PaintResult<()> {
    seq.truncate_redo_tail();
    std::fs::create_dir_all(dir).map_err(|err| PaintError::io("create dir", dir, &err))?;
    // Per-frame containers, cross-checked at load.
    let frames_dir = dir.join("frames");
    std::fs::create_dir_all(&frames_dir)
        .map_err(|err| PaintError::io("create dir", &frames_dir, &err))?;
    for (index, frame) in seq.frames.iter_mut().enumerate() {
        let frame_dir = frames_dir.join(format!("frame-{index:04}"));
        crate::format::save_document(&mut frame.doc, &frame_dir)?;
    }
    // Every raster base the applied log references,
    // named by its pixel hash.
    let bases_dir = dir.join("bases");
    std::fs::create_dir_all(&bases_dir)
        .map_err(|err| PaintError::io("create dir", &bases_dir, &err))?;
    let mut written: Vec<[u8; 32]> = Vec::new();
    for op in seq.ops() {
        if let SeqOp::FrameInsert {
            base: BaseRaster::Raster { sha256, pixels },
            ..
        } = op
        {
            if written.contains(sha256) {
                continue;
            }
            written.push(*sha256);
            let png = crate::png_io::encode_png_rgba(seq.width, seq.height, pixels)?;
            write_file(&bases_dir.join(format!("{}.png", to_hex(sha256))), &png)?;
        }
    }
    // The log itself, bases by hash.
    let records: Vec<SeqOpRecord> = seq.ops().iter().map(seq_op_record).collect();
    let ops_text = to_ron(&SeqOpsFile { ops: records }, "sequence.ron")?;
    write_file(&dir.join("sequence.ron"), ops_text.as_bytes())?;
    // The header: the commit point.
    let header = SeqHeaderFile {
        format: SEQ_FORMAT_TAG.to_string(),
        major: SEQ_FORMAT_MAJOR,
        minor: SEQ_FORMAT_MINOR,
        width: seq.width,
        height: seq.height,
        frame_count: seq.frames.len(),
        holds: seq.frames.iter().map(|frame| frame.hold).collect(),
        frame_hashes: seq
            .frames
            .iter()
            .map(|frame| to_hex(&frame.doc.composite_hash()))
            .collect(),
        created_by: "torogao-paint".to_string(),
        crate_version: env!("CARGO_PKG_VERSION").to_string(),
        truncated_ops: seq.truncated_ops,
    };
    let header_text = to_ron(&header, "seq header.ron")?;
    write_file(&dir.join("header.ron"), header_text.as_bytes())?;
    Ok(())
}

/// The serialized form of one frame op.
fn seq_op_record(op: &SeqOp) -> SeqOpRecord {
    match op {
        SeqOp::FrameInsert { at, base, hold } => SeqOpRecord::FrameInsert {
            at: *at,
            base: match base {
                BaseRaster::Empty => BaseRecord {
                    kind: "empty".to_string(),
                    sha256: None,
                },
                BaseRaster::Raster { sha256, .. } => BaseRecord {
                    kind: "raster".to_string(),
                    sha256: Some(to_hex(sha256)),
                },
            },
            hold: *hold,
        },
        SeqOp::FrameRemove { at } => SeqOpRecord::FrameRemove { at: *at },
        SeqOp::FrameDuplicate { at } => SeqOpRecord::FrameDuplicate { at: *at },
        SeqOp::FrameMove { from, to } => SeqOpRecord::FrameMove {
            from: *from,
            to: *to,
        },
        SeqOp::FrameSetHold { at, hold } => SeqOpRecord::FrameSetHold {
            at: *at,
            hold: *hold,
        },
        SeqOp::Paint { frame, op: inner } => SeqOpRecord::Paint {
            frame: *frame,
            paint: inner.clone(),
        },
    }
}

/// Load a sequence from its container, replaying the
/// frame-op log with full validation and cross-checking
/// the per-frame containers against the replay.
pub fn load_sequence(dir: &Path) -> PaintResult<CelSequence> {
    let header_bytes = read_bounded(
        &dir.join("header.ron"),
        crate::format::HEADER_FILE_BYTES_MAX,
    )?;
    let header: SeqHeaderFile = parse_ron(&header_bytes, "seq header.ron")?;
    if header.format != SEQ_FORMAT_TAG {
        return Err(PaintError::format(format!(
            "format tag {:?} is not {SEQ_FORMAT_TAG:?}",
            header.format
        )));
    }
    if header.major != SEQ_FORMAT_MAJOR {
        return Err(PaintError::UnsupportedVersion {
            found: header.major,
        });
    }
    // Bases, keyed by the pixel hash their file is named
    // by; a file whose pixels do not hash to its name is
    // refused, as in the document format.
    let mut bases: Vec<([u8; 32], Vec<u8>)> = Vec::new();
    let bases_dir = dir.join("bases");
    if bases_dir.is_dir() {
        let mut names: Vec<PathBuf> = Vec::new();
        let entries = std::fs::read_dir(&bases_dir)
            .map_err(|err| PaintError::io("read dir", &bases_dir, &err))?;
        for entry in entries {
            let entry = entry.map_err(|err| PaintError::io("read dir", &bases_dir, &err))?;
            names.push(entry.path());
        }
        names.sort();
        for path in names {
            let Some(stem) = path.file_stem().and_then(|held| held.to_str()) else {
                continue;
            };
            let Some(digest) = from_hex(stem).filter(|held| held.len() == 32) else {
                continue;
            };
            let png = read_bounded(&path, crate::png_io::PNG_FILE_BYTES_MAX)?;
            let (base_w, base_h, pixels) = crate::png_io::decode_png_rgba(&png)?;
            if base_w != header.width || base_h != header.height {
                return Err(PaintError::format(format!(
                    "base {stem} is {base_w}x{base_h}, header records {}x{}",
                    header.width, header.height
                )));
            }
            if sha256_bytes(&pixels) != digest.as_slice() {
                return Err(PaintError::format(format!(
                    "base {stem} does not hash to its name"
                )));
            }
            let mut sha256 = [0u8; 32];
            sha256.copy_from_slice(&digest);
            bases.push((sha256, pixels));
        }
    }
    // The log, with bases resolved by hash.
    let ops_bytes = read_bounded(&dir.join("sequence.ron"), SEQUENCE_FILE_BYTES_MAX)?;
    let ops_file: SeqOpsFile = parse_ron(&ops_bytes, "sequence.ron")?;
    let mut ops: Vec<SeqOp> = Vec::with_capacity(ops_file.ops.len());
    for record in ops_file.ops {
        ops.push(seq_op_from_record(record, &bases)?);
    }
    let seq = CelSequence::from_parts(header.width, header.height, ops, header.truncated_ops)?;
    // Cross-check the per-frame containers against the
    // replay, exactly as layers.ron is cross-checked
    // against a document's replay.
    if seq.frame_count() != header.frame_count {
        return Err(PaintError::format(format!(
            "header records {} frames, replay produced {}",
            header.frame_count,
            seq.frame_count()
        )));
    }
    if header.holds.len() != header.frame_count || header.frame_hashes.len() != header.frame_count {
        return Err(PaintError::format(
            "header hold/hash lists do not match its frame count",
        ));
    }
    for (index, frame) in seq.frames.iter().enumerate() {
        if frame.hold != header.holds[index] {
            return Err(PaintError::format(format!(
                "header hold for frame {index} diverges from replay"
            )));
        }
        let frame_dir = dir.join("frames").join(format!("frame-{index:04}"));
        let held = crate::format::load_document(&frame_dir)?;
        if held.composite_hash() != frame.doc.composite_hash() {
            return Err(PaintError::format(format!(
                "frame {index} container diverges from replay"
            )));
        }
        if to_hex(&held.composite_hash()) != header.frame_hashes[index] {
            return Err(PaintError::format(format!(
                "header hash for frame {index} diverges from its container"
            )));
        }
    }
    Ok(seq)
}

/// Rebuild one frame op from its serialized form,
/// resolving a raster base by its pixel hash.
fn seq_op_from_record(record: SeqOpRecord, bases: &[([u8; 32], Vec<u8>)]) -> PaintResult<SeqOp> {
    Ok(match record {
        SeqOpRecord::FrameInsert { at, base, hold } => {
            let base = match (base.kind.as_str(), base.sha256) {
                ("empty", None) => BaseRaster::Empty,
                ("raster", Some(sha256)) => {
                    let digest = from_hex(&sha256)
                        .filter(|held| held.len() == 32)
                        .ok_or_else(|| PaintError::format("base hash is not 32-byte hex"))?;
                    let found = bases
                        .iter()
                        .find(|(held, _)| held.as_slice() == digest.as_slice())
                        .ok_or_else(|| {
                            PaintError::format(format!(
                                "sequence log references base {sha256}, which the container does not hold"
                            ))
                        })?;
                    BaseRaster::Raster {
                        sha256: found.0,
                        pixels: found.1.clone(),
                    }
                }
                (kind, _) => {
                    return Err(PaintError::format(format!(
                        "frame base kind {kind:?} is not a v1 value"
                    )));
                }
            };
            SeqOp::FrameInsert { at, base, hold }
        }
        SeqOpRecord::FrameRemove { at } => SeqOp::FrameRemove { at },
        SeqOpRecord::FrameDuplicate { at } => SeqOp::FrameDuplicate { at },
        SeqOpRecord::FrameMove { from, to } => SeqOp::FrameMove { from, to },
        SeqOpRecord::FrameSetHold { at, hold } => SeqOp::FrameSetHold { at, hold },
        SeqOpRecord::Paint { frame, paint } => SeqOp::Paint { frame, op: paint },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::Rect;

    fn fill(frame_color: [u8; 4]) -> Op {
        Op::FillRect {
            layer: crate::layer::LayerId(1),
            rect: Rect {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            },
            color: frame_color,
        }
    }

    /// A three-frame sequence: each frame a layer plus a
    /// full-canvas fill of a distinct colour, holds 2/1/3.
    fn sample_seq() -> CelSequence {
        let mut seq = CelSequence::new(8, 8).expect("seq");
        for (index, color) in [[200, 0, 0, 255], [0, 200, 0, 255], [0, 0, 200, 255]]
            .iter()
            .enumerate()
        {
            seq.insert_frame(index, BaseRaster::Empty, 1)
                .expect("insert");
            let layer = seq.frame(index).expect("frame").next_layer_id();
            seq.paint(
                index,
                Op::LayerAdd {
                    id: layer,
                    name: "cel".to_string(),
                    after: None,
                },
            )
            .expect("layer");
            seq.paint(index, fill(*color)).expect("fill");
        }
        seq.set_hold(0, 2).expect("hold a");
        seq.set_hold(2, 3).expect("hold c");
        seq
    }

    #[test]
    fn per_frame_replay_is_bit_identical() {
        let seq = sample_seq();
        // Rebuild from the bare log: the loader's path.
        let replayed = CelSequence::from_parts(8, 8, seq.ops().to_vec(), 0).expect("replay");
        assert_eq!(replayed.frame_hashes(), seq.frame_hashes());
        assert_eq!(replayed.sequence_hash(), seq.sequence_hash());
        // Twin-run: the same construction twice is identical.
        let twin = sample_seq();
        assert_eq!(twin.sequence_hash(), seq.sequence_hash());
        assert_eq!(twin.frame_hashes(), seq.frame_hashes());
    }

    #[test]
    fn timeline_expands_holds() {
        let seq = sample_seq();
        assert_eq!(seq.timeline(), vec![0, 0, 1, 2, 2, 2]);
        assert_eq!(seq.timeline_len(), 6);
        assert_eq!(seq.frame_at_slot(0), Some(0));
        assert_eq!(seq.frame_at_slot(1), Some(0));
        assert_eq!(seq.frame_at_slot(2), Some(1));
        assert_eq!(seq.frame_at_slot(5), Some(2));
        assert_eq!(seq.frame_at_slot(6), None);
    }

    #[test]
    fn frame_ops_validate_and_refuse_cleanly() {
        let mut seq = sample_seq();
        let before = seq.sequence_hash();
        let ops_before = seq.ops().len();
        assert!(seq.insert_frame(4, BaseRaster::Empty, 1).is_err());
        assert!(seq.remove_frame(3).is_err());
        assert!(seq.move_frame(0, 3).is_err());
        assert!(seq.set_hold(0, 0).is_err());
        assert!(seq.set_hold(9, 1).is_err());
        assert!(seq.paint(3, fill([1, 2, 3, 255])).is_err());
        // A paint op the frame document refuses (no such
        // layer) refuses the sequence op atomically.
        let ghost_fill = Op::FillRect {
            layer: crate::layer::LayerId(99),
            rect: Rect {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            },
            color: [1, 2, 3, 255],
        };
        assert!(seq.paint(0, ghost_fill).is_err());
        assert_eq!(
            seq.sequence_hash(),
            before,
            "refusals never move the sequence"
        );
        assert_eq!(
            seq.ops().len(),
            ops_before,
            "refused ops never enter the log"
        );
    }

    #[test]
    fn undo_redo_walks_the_sequence_log() {
        let mut seq = sample_seq();
        let full = seq.sequence_hash();
        assert!(seq.undo());
        assert!(seq.undo());
        let shorter = seq.sequence_hash();
        assert_ne!(shorter, full);
        assert!(seq.redo());
        assert!(seq.redo());
        assert_eq!(seq.sequence_hash(), full);
        // A new op mid-log truncates the redo tail.
        assert!(seq.undo());
        seq.set_hold(0, 4).expect("new op");
        assert_eq!(seq.truncated_ops(), 1);
        assert!(!seq.can_redo());
    }

    #[test]
    fn reorder_through_the_log_is_exact() {
        let mut seq = sample_seq();
        let hashes = seq.frame_hashes();
        seq.move_frame(0, 2).expect("move");
        assert_eq!(
            seq.frame_hashes(),
            vec![hashes[1], hashes[2], hashes[0]],
            "the frames themselves moved, unaltered"
        );
        assert!(seq.undo());
        assert_eq!(seq.frame_hashes(), hashes);
        assert!(seq.redo());
        assert_eq!(seq.frame_hashes(), vec![hashes[1], hashes[2], hashes[0]]);
    }

    #[test]
    fn duplicate_frame_is_independent() {
        let mut seq = sample_seq();
        let original = seq.frame_hashes()[0];
        seq.duplicate_frame(0).expect("duplicate");
        assert_eq!(seq.frame_count(), 4);
        assert_eq!(seq.frame_hashes()[1], original);
        // Painting the copy leaves the original untouched.
        seq.paint(1, fill([9, 9, 9, 255])).expect("paint copy");
        assert_eq!(seq.frame_hashes()[0], original);
        assert_ne!(seq.frame_hashes()[1], original);
    }

    #[test]
    fn save_load_round_trip_preserves_every_frame() {
        let dir = std::env::temp_dir().join(format!(
            "torogao-paint-seq-roundtrip-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut seq = sample_seq();
        // One frame over a raster base, so the bases/
        // side of the container is exercised.
        let pixels = vec![7u8; 8 * 8 * 4];
        let base = BaseRaster::Raster {
            sha256: sha256_bytes(&pixels),
            pixels,
        };
        seq.insert_frame(3, base, 1).expect("raster frame");
        let before = seq.sequence_hash();
        let hashes = seq.frame_hashes();
        save_sequence(&mut seq, &dir).expect("save");
        let loaded = load_sequence(&dir).expect("load");
        assert_eq!(loaded.sequence_hash(), before);
        assert_eq!(loaded.frame_hashes(), hashes);
        assert_eq!(loaded.timeline(), seq.timeline());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn adversarial_logs_and_containers_refuse() {
        // A log painting a frame that does not exist.
        let bad = CelSequence::from_parts(
            8,
            8,
            vec![SeqOp::Paint {
                frame: 0,
                op: fill([1, 1, 1, 255]),
            }],
            0,
        );
        assert!(bad.is_err());
        // A log inserting a raster of the wrong size.
        let bad = CelSequence::from_parts(
            8,
            8,
            vec![SeqOp::FrameInsert {
                at: 0,
                base: BaseRaster::Raster {
                    sha256: [0u8; 32],
                    pixels: vec![0u8; 16],
                },
                hold: 1,
            }],
            0,
        );
        assert!(bad.is_err());
        // A saved container whose header hash is forged.
        let dir =
            std::env::temp_dir().join(format!("torogao-paint-seq-forged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut seq = sample_seq();
        save_sequence(&mut seq, &dir).expect("save");
        let header = std::fs::read_to_string(dir.join("header.ron")).expect("read");
        let forged = header.replacen(&to_hex(&seq.frame_hashes()[0]), &to_hex(&[0u8; 32]), 1);
        assert_ne!(forged, header);
        std::fs::write(dir.join("header.ron"), forged).expect("write");
        assert!(load_sequence(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
