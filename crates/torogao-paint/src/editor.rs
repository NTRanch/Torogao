//! The sequence editor session: a [`CelSequence`] plus
//! its onion-skin view state, mutated only through named
//! commands on an inspectable stack.
//!
//! This is the estate editor command-stack standard
//! (Fyrox walk F4/C4) applied to the cel-sequence mode:
//! **all mutations flow through named commands; no
//! direct-mutation path exists.** A command is data —
//! targets, before-values, after-values, parameters —
//! never a closure. Executing a command applies it;
//! undoing restores the exact prior state (for sequence
//! commands, by the sequence log's own cursor walk; for
//! view commands, by restoring the recorded before-value);
//! a multi-step act groups into one composite command
//! that undoes as a single step. The stack is inspectable
//! ([`SequenceEditor::stack_view`]): what changed is
//! answered by reading the stack, not by diffing state.
//!
//! Two command families share the one stack:
//! - **Sequence commands** carry a [`SeqOp`] and apply it
//!   to the document. Each is exactly one frame op on the
//!   sequence log, so command undo/redo and log undo/redo
//!   can never drift apart.
//! - **View commands** carry onion-skin before/after
//!   values. They touch only the view state — the
//!   document's hashes are invariant under them, which
//!   the tests prove rather than assume.
//!
//! The surface crates (the paint editor) consume this
//! session core the way they consume the document core;
//! nothing here touches a window, a GPU, or a clock.

use crate::color::Rgba;
use crate::error::PaintResult;
use crate::onion::OnionSettings;
use crate::sequence::{CelSequence, SeqOp};

/// One editor command: a named, self-contained unit of
/// edit holding only data.
#[derive(Clone)]
pub enum EditorCommand {
    /// Apply one frame op to the sequence document.
    Sequence {
        /// The frame op to apply.
        op: SeqOp,
    },
    /// Set the overlay's enabled flag.
    SetOnionEnabled {
        /// The value before.
        before: bool,
        /// The value after.
        after: bool,
    },
    /// Set the overlay's per-direction ranges.
    SetOnionRange {
        /// (previous, next) before.
        before: (u32, u32),
        /// (previous, next) after.
        after: (u32, u32),
    },
    /// Set the overlay's opacity ceiling.
    SetOnionOpacity {
        /// The value before.
        before: u8,
        /// The value after.
        after: u8,
    },
    /// Set the overlay's tints and tint strength.
    SetOnionTints {
        /// (previous tint, next tint, tint mix) before.
        before: (Rgba, Rgba, u8),
        /// (previous tint, next tint, tint mix) after.
        after: (Rgba, Rgba, u8),
    },
    /// A composite command: one user-level act made of
    /// several commands, one stack entry, one undo step.
    Group {
        /// The act's display name.
        name: String,
        /// The commands composing it, in apply order.
        commands: Vec<EditorCommand>,
    },
}

impl EditorCommand {
    /// The command's stable, human-readable name (the
    /// standard's public surface: stack viewer, briefs,
    /// session logs).
    pub fn name(&self) -> String {
        match self {
            EditorCommand::Sequence { op } => op.name().to_string(),
            EditorCommand::SetOnionEnabled { .. } => "set-onion-enabled".to_string(),
            EditorCommand::SetOnionRange { .. } => "set-onion-range".to_string(),
            EditorCommand::SetOnionOpacity { .. } => "set-onion-opacity".to_string(),
            EditorCommand::SetOnionTints { .. } => "set-onion-tints".to_string(),
            EditorCommand::Group { name, .. } => name.clone(),
        }
    }
}

/// One stack entry as the stack viewer shows it: the
/// command's name and whether it is currently applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackEntry {
    /// The command's name.
    pub name: String,
    /// True when the command is at or below the undo
    /// cursor (its effect is live).
    pub applied: bool,
}

/// A cel-sequence editing session: the document, the
/// view state, and the one stack through which both
/// change.
pub struct SequenceEditor {
    seq: CelSequence,
    onion: OnionSettings,
    stack: Vec<EditorCommand>,
    cursor: usize,
    truncated_commands: u32,
}

impl SequenceEditor {
    /// A session over `seq` with default view settings
    /// and an empty stack.
    pub fn new(seq: CelSequence) -> SequenceEditor {
        SequenceEditor {
            seq,
            onion: OnionSettings::default(),
            stack: Vec::new(),
            cursor: 0,
            truncated_commands: 0,
        }
    }

    /// The sequence document (read-only: it changes only
    /// through commands).
    pub fn sequence(&self) -> &CelSequence {
        &self.seq
    }

    /// The current view settings.
    pub fn onion(&self) -> &OnionSettings {
        &self.onion
    }

    /// Commands dropped by redo-tail truncation,
    /// cumulative (provenance, as in the document core).
    pub fn truncated_commands(&self) -> u32 {
        self.truncated_commands
    }

    /// The stack as the viewer shows it: every command's
    /// name, in order, with the applied flag marking
    /// where the undo cursor sits.
    pub fn stack_view(&self) -> Vec<StackEntry> {
        self.stack
            .iter()
            .enumerate()
            .map(|(index, command)| StackEntry {
                name: command.name(),
                applied: index < self.cursor,
            })
            .collect()
    }

    /// True when there is an applied command to undo.
    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    /// True when there is an undone command to redo.
    pub fn can_redo(&self) -> bool {
        self.cursor < self.stack.len()
    }

    /// Execute one command: validate it completely,
    /// truncate any redo tail, apply it, and record it.
    /// A command the document or the settings' domains
    /// refuse is itself refused — nothing is applied,
    /// nothing is recorded, and the redo tails survive,
    /// exactly as a refused op leaves a document
    /// bit-identical.
    pub fn execute(&mut self, command: EditorCommand) -> PaintResult<()> {
        self.validate_command(&command)?;
        if self.cursor < self.stack.len() {
            let dropped = (self.stack.len() - self.cursor) as u32;
            self.truncated_commands = self.truncated_commands.saturating_add(dropped);
            self.stack.truncate(self.cursor);
            // The sequence log's tail goes with the
            // stack's: the two correspond one-to-one.
            self.seq.truncate_redo_tail();
        }
        self.apply(&command)?;
        self.stack.push(command);
        self.cursor += 1;
        Ok(())
    }

    /// Validate a command against the current state
    /// without touching it: sequence commands are
    /// dry-run against a scratch replay of the sequence
    /// log (so a group is validated as the composite it
    /// is, against the state its own earlier members
    /// build), and view commands against a scratch copy
    /// of the settings.
    fn validate_command(&self, command: &EditorCommand) -> PaintResult<()> {
        let mut scratch = CelSequence::from_parts(
            self.seq.width(),
            self.seq.height(),
            self.seq.ops()[..self.seq.cursor()].to_vec(),
            0,
        )?;
        let mut onion = self.onion;
        validate_against(command, &mut scratch, &mut onion)
    }

    /// Undo the most recent applied command, restoring
    /// the exact prior state. False when there is
    /// nothing to undo.
    pub fn undo(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        let command = self.stack[self.cursor].clone();
        self.revert(&command);
        true
    }

    /// Redo the most recently undone command. False when
    /// there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        if self.cursor >= self.stack.len() {
            return false;
        }
        let command = self.stack[self.cursor].clone();
        // Redo re-applies a command that already applied
        // cleanly once against this exact state; the
        // sequence log's redo is the same walk.
        self.apply(&command)
            .expect("redo of an applied command applies");
        self.cursor += 1;
        true
    }

    /// Render the onion-skin view of `current` under the
    /// session's view settings. Display only: no state
    /// of any kind changes.
    pub fn render_onion(&self, current: usize) -> PaintResult<Vec<u8>> {
        crate::onion::render_onion(&self.seq, current, &self.onion)
    }

    /// Apply a command's effect (the execute direction).
    fn apply(&mut self, command: &EditorCommand) -> PaintResult<()> {
        match command {
            EditorCommand::Sequence { op } => self.apply_sequence(op),
            EditorCommand::SetOnionEnabled { after, .. } => {
                self.onion.enabled = *after;
                self.onion.validate()
            }
            EditorCommand::SetOnionRange { after, .. } => {
                let candidate = OnionSettings {
                    prev_frames: after.0,
                    next_frames: after.1,
                    ..self.onion
                };
                candidate.validate()?;
                self.onion = candidate;
                Ok(())
            }
            EditorCommand::SetOnionOpacity { after, .. } => {
                self.onion.opacity = *after;
                Ok(())
            }
            EditorCommand::SetOnionTints { after, .. } => {
                self.onion.prev_tint = after.0;
                self.onion.next_tint = after.1;
                self.onion.tint_mix = after.2;
                Ok(())
            }
            EditorCommand::Group { commands, .. } => {
                for inner in commands {
                    self.apply(inner)?;
                }
                Ok(())
            }
        }
    }

    /// Apply one frame op in the execute direction. When
    /// the sequence log's cursor sits behind its end —
    /// the redo case — the op is the log's next entry by
    /// construction (commands and log entries correspond
    /// one-to-one, in order), so the log's own redo is
    /// the exact re-application. Otherwise it is a fresh
    /// apply.
    fn apply_sequence(&mut self, op: &SeqOp) -> PaintResult<()> {
        if self.seq.can_redo() {
            let walked = self.seq.redo();
            debug_assert!(walked);
            Ok(())
        } else {
            self.seq.apply_seq_op(op.clone())
        }
    }

    /// Revert a command's effect (the undo direction).
    fn revert(&mut self, command: &EditorCommand) {
        match command {
            EditorCommand::Sequence { .. } => {
                let walked = self.seq.undo();
                debug_assert!(walked, "a sequence command's op is on the log");
            }
            EditorCommand::SetOnionEnabled { before, .. } => {
                self.onion.enabled = *before;
            }
            EditorCommand::SetOnionRange { before, .. } => {
                self.onion.prev_frames = before.0;
                self.onion.next_frames = before.1;
            }
            EditorCommand::SetOnionOpacity { before, .. } => {
                self.onion.opacity = *before;
            }
            EditorCommand::SetOnionTints { before, .. } => {
                self.onion.prev_tint = before.0;
                self.onion.next_tint = before.1;
                self.onion.tint_mix = before.2;
            }
            EditorCommand::Group { commands, .. } => {
                for inner in commands.iter().rev() {
                    self.revert(inner);
                }
            }
        }
    }
}

/// The validate half of execute, against scratch state:
/// the same effects as `apply`, on state that is thrown
/// away, so a refusal anywhere in a (possibly grouped)
/// command is known before anything real moves.
fn validate_against(
    command: &EditorCommand,
    scratch: &mut CelSequence,
    onion: &mut OnionSettings,
) -> PaintResult<()> {
    match command {
        EditorCommand::Sequence { op } => scratch.apply_seq_op(op.clone()),
        EditorCommand::SetOnionEnabled { after, .. } => {
            onion.enabled = *after;
            onion.validate()
        }
        EditorCommand::SetOnionRange { after, .. } => {
            let candidate = OnionSettings {
                prev_frames: after.0,
                next_frames: after.1,
                ..*onion
            };
            candidate.validate()?;
            *onion = candidate;
            Ok(())
        }
        EditorCommand::SetOnionOpacity { after, .. } => {
            onion.opacity = *after;
            Ok(())
        }
        EditorCommand::SetOnionTints { after, .. } => {
            onion.prev_tint = after.0;
            onion.next_tint = after.1;
            onion.tint_mix = after.2;
            Ok(())
        }
        EditorCommand::Group { commands, .. } => {
            for inner in commands {
                validate_against(inner, scratch, onion)?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::BaseRaster;
    use crate::layer::LayerId;
    use crate::ops::{Op, Rect};

    fn fill_op(color: [u8; 4]) -> Op {
        Op::FillRect {
            layer: LayerId(1),
            rect: Rect {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            },
            color,
        }
    }

    fn layer_op() -> Op {
        Op::LayerAdd {
            id: LayerId(1),
            name: "cel".to_string(),
            after: None,
        }
    }

    /// Build a two-frame sequence entirely through
    /// editor commands, including one grouped act.
    fn editor_built() -> SequenceEditor {
        let mut editor = SequenceEditor::new(CelSequence::new(8, 8).expect("seq"));
        editor
            .execute(EditorCommand::Sequence {
                op: SeqOp::FrameInsert {
                    at: 0,
                    base: BaseRaster::Empty,
                    hold: 1,
                },
            })
            .expect("insert a");
        editor
            .execute(EditorCommand::Group {
                name: "paint-frame-a".to_string(),
                commands: vec![
                    EditorCommand::Sequence {
                        op: SeqOp::Paint {
                            frame: 0,
                            op: layer_op(),
                        },
                    },
                    EditorCommand::Sequence {
                        op: SeqOp::Paint {
                            frame: 0,
                            op: fill_op([200, 0, 0, 255]),
                        },
                    },
                ],
            })
            .expect("group");
        editor
            .execute(EditorCommand::Sequence {
                op: SeqOp::FrameInsert {
                    at: 1,
                    base: BaseRaster::Empty,
                    hold: 2,
                },
            })
            .expect("insert b");
        editor
            .execute(EditorCommand::Sequence {
                op: SeqOp::Paint {
                    frame: 1,
                    op: layer_op(),
                },
            })
            .expect("layer b");
        editor
            .execute(EditorCommand::Sequence {
                op: SeqOp::Paint {
                    frame: 1,
                    op: fill_op([0, 0, 200, 255]),
                },
            })
            .expect("fill b");
        editor
    }

    #[test]
    fn doctrine_trial_data_and_editor_paths_build_the_identical_document() {
        // The data path: the same changes as bare frame ops.
        let mut seq = CelSequence::new(8, 8).expect("seq");
        seq.insert_frame(0, BaseRaster::Empty, 1).expect("insert a");
        seq.paint(0, layer_op()).expect("layer a");
        seq.paint(0, fill_op([200, 0, 0, 255])).expect("fill a");
        seq.insert_frame(1, BaseRaster::Empty, 2).expect("insert b");
        seq.paint(1, layer_op()).expect("layer b");
        seq.paint(1, fill_op([0, 0, 200, 255])).expect("fill b");
        // The editor path.
        let editor = editor_built();
        assert_eq!(
            editor.sequence().sequence_hash(),
            seq.sequence_hash(),
            "editor-authored and data-authored sequences are the same document"
        );
        assert_eq!(editor.sequence().frame_hashes(), seq.frame_hashes());
        for (edited, direct) in editor.sequence().ops().iter().zip(seq.ops().iter()) {
            match (edited, direct) {
                (SeqOp::Paint { frame: a, op: x }, SeqOp::Paint { frame: b, op: y }) => {
                    assert_eq!(a, b);
                    assert_eq!(x, y);
                }
                (
                    SeqOp::FrameInsert {
                        at: a, hold: h1, ..
                    },
                    SeqOp::FrameInsert {
                        at: b, hold: h2, ..
                    },
                ) => {
                    assert_eq!(a, b);
                    assert_eq!(h1, h2);
                }
                _ => panic!("op kinds diverged between the two paths"),
            }
        }
    }

    #[test]
    fn undo_redo_battery_covers_every_command_class() {
        let mut editor = editor_built();
        let full_hash = editor.sequence().sequence_hash();
        let names: Vec<String> = editor.stack_view().iter().map(|e| e.name.clone()).collect();
        assert_eq!(
            names,
            vec![
                "insert-frame".to_string(),
                "paint-frame-a".to_string(),
                "insert-frame".to_string(),
                "paint-frame".to_string(),
                "paint-frame".to_string(),
            ]
        );
        // Undo everything: the empty sequence returns.
        while editor.undo() {}
        assert_eq!(editor.sequence().frame_count(), 0);
        assert!(editor.stack_view().iter().all(|e| !e.applied));
        // Redo everything: the identical document returns.
        while editor.redo() {}
        assert_eq!(editor.sequence().sequence_hash(), full_hash);
        assert!(editor.stack_view().iter().all(|e| e.applied));

        // View commands round-trip exactly, one class at a time.
        let defaults = *editor.onion();
        for command in [
            EditorCommand::SetOnionEnabled {
                before: defaults.enabled,
                after: false,
            },
            EditorCommand::SetOnionRange {
                before: (defaults.prev_frames, defaults.next_frames),
                after: (3, 2),
            },
            EditorCommand::SetOnionOpacity {
                before: defaults.opacity,
                after: 200,
            },
            EditorCommand::SetOnionTints {
                before: (defaults.prev_tint, defaults.next_tint, defaults.tint_mix),
                after: ([1, 2, 3, 255], [4, 5, 6, 255], 42),
            },
        ] {
            let prior = *editor.onion();
            editor.execute(command).expect("view command");
            assert_ne!(*editor.onion(), prior);
            assert!(editor.undo());
            assert_eq!(*editor.onion(), prior, "undo restores the exact settings");
            assert!(editor.redo());
            assert_ne!(*editor.onion(), prior);
            assert!(editor.undo());
            assert_eq!(*editor.onion(), prior);
        }
    }

    #[test]
    fn group_undoes_as_a_single_step() {
        let mut editor = editor_built();
        let before_group = {
            let mut probe = SequenceEditor::new(CelSequence::new(8, 8).expect("seq"));
            probe
                .execute(EditorCommand::Sequence {
                    op: SeqOp::FrameInsert {
                        at: 0,
                        base: BaseRaster::Empty,
                        hold: 1,
                    },
                })
                .expect("insert");
            probe.sequence().sequence_hash()
        };
        // The group is stack entry 1: one undo removes
        // both of its paint ops at once.
        assert!(editor.undo(), "fill b");
        assert!(editor.undo(), "layer b");
        assert!(editor.undo(), "insert b");
        assert!(editor.undo(), "the group, as one step");
        assert_eq!(editor.sequence().sequence_hash(), before_group);
        assert_eq!(editor.sequence().frame_count(), 1);
        assert!(editor.redo(), "the group redoes as one step");
        assert_eq!(editor.sequence().frame_count(), 1);
        assert_ne!(editor.sequence().sequence_hash(), before_group);
    }

    #[test]
    fn overlay_commands_and_renders_never_touch_the_document() {
        let mut editor = editor_built();
        let hash = editor.sequence().sequence_hash();
        let frames = editor.sequence().frame_hashes();
        let defaults = *editor.onion();
        editor
            .execute(EditorCommand::SetOnionRange {
                before: (defaults.prev_frames, defaults.next_frames),
                after: (2, 2),
            })
            .expect("range");
        editor
            .execute(EditorCommand::SetOnionOpacity {
                before: defaults.opacity,
                after: 255,
            })
            .expect("opacity");
        for current in 0..editor.sequence().frame_count() {
            let _ = editor.render_onion(current).expect("render");
        }
        assert_eq!(editor.sequence().sequence_hash(), hash);
        assert_eq!(editor.sequence().frame_hashes(), frames);
        // Undo/redo churn over the view commands too.
        assert!(editor.undo());
        assert!(editor.undo());
        assert!(editor.redo());
        let _ = editor.render_onion(0).expect("render again");
        assert_eq!(editor.sequence().sequence_hash(), hash);
        assert_eq!(editor.sequence().frame_hashes(), frames);
    }

    #[test]
    fn refused_commands_are_not_recorded() {
        let mut editor = editor_built();
        let entries = editor.stack_view().len();
        let bad_range = EditorCommand::SetOnionRange {
            before: (1, 1),
            after: (crate::onion::ONION_RANGE_MAX + 1, 0),
        };
        assert!(editor.execute(bad_range).is_err());
        let bad_op = EditorCommand::Sequence {
            op: SeqOp::FrameRemove { at: 99 },
        };
        assert!(editor.execute(bad_op).is_err());
        assert_eq!(editor.stack_view().len(), entries);
        assert!(!editor.can_redo(), "a refused command leaves no redo tail");
    }
}
