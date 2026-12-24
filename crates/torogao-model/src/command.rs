//! Commands and the stack, per the estate editor command-stack
//! standard: every mutation is a named command carrying its
//! data as plain values (before-images and after-images — with
//! immutable part values these are shared pointers, so exact
//! undo costs O(1) per part, never a recompute). No closures,
//! no references into live state; the stack is inspectable and
//! serialisable in principle.
//!
//! Transactions (see [`crate::tx`]) do not appear here as a
//! special case: a committed transaction is a
//! [`Command::Composite`] holding its stage commands, exactly
//! one stack entry. A checkpoint restore is a
//! [`Command::RestoreCheckpoint`], so returning to a snapshot
//! is itself an undoable, visible edit — snapshots never write
//! the document except through this stack.

use std::sync::Arc;

use crate::document::{Document, VarValue};
use crate::mesh::Mesh;
use crate::skin::{Animation, Skeleton};
use crate::texture::{GlbImage, GlbSampler};

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Bind a part name to a mesh value (create or replace).
    BindPart {
        name: String,
        before: Option<Arc<Mesh>>,
        after: Arc<Mesh>,
    },
    /// Remove a part binding.
    RemovePart { name: String, before: Arc<Mesh> },
    /// One pipe stage applied to a target binding: the value
    /// the stage produced, recorded with the stage's own
    /// description so the stack viewer shows the pipe's steps,
    /// not just its result. Execute/undo behave as a bind of
    /// `after` / `before`.
    ApplyStage {
        target: String,
        stage: String,
        before: Option<Arc<Mesh>>,
        after: Arc<Mesh>,
    },
    /// Set a scalar variable.
    SetScalar {
        key: String,
        before: Option<f64>,
        after: f64,
    },
    /// Set a typed script variable (see `Document::vars`).
    SetVar {
        key: String,
        before: Option<VarValue>,
        after: VarValue,
    },
    /// Remove a typed script variable.
    RemoveVar { key: String, before: VarValue },
    /// Replace the document's texture tables (image table +
    /// sampler table) wholesale — the before/after-image act
    /// for `image()` binds and GLB imports landing in a
    /// script, so a texture bind undoes exactly.
    SetTextureTables {
        before_images: Vec<GlbImage>,
        before_samplers: Vec<GlbSampler>,
        after_images: Vec<GlbImage>,
        after_samplers: Vec<GlbSampler>,
    },
    /// Replace the document's skeleton table wholesale — the
    /// before/after-image act for `skeleton()` binds and GLB
    /// imports landing in a script, so a skeleton bind undoes
    /// exactly.
    SetSkeletonTables {
        before: Vec<Skeleton>,
        after: Vec<Skeleton>,
    },
    /// Replace the document's animation table wholesale —
    /// the before/after-image act for `animate()` binds and
    /// GLB imports landing in a script.
    SetAnimations {
        before: Vec<Animation>,
        after: Vec<Animation>,
    },
    /// One user-level act made of several commands: a single
    /// stack entry, a single undo step.
    Composite {
        label: String,
        children: Vec<Command>,
    },
    /// Restore the document to a named checkpoint. Carries the
    /// pre-restore document as its before-image, so the restore
    /// itself undoes cleanly.
    RestoreCheckpoint {
        tag: String,
        before: Document,
        after: Document,
    },
}

impl Command {
    /// The stable, human-readable name shown in the stack
    /// viewer and cited in logs.
    pub fn name(&self) -> String {
        match self {
            Command::BindPart { name, .. } => format!("bind-part:{name}"),
            Command::RemovePart { name, .. } => format!("remove-part:{name}"),
            Command::ApplyStage { target, stage, .. } => {
                format!("apply-stage:{stage} on {target}")
            }
            Command::SetScalar { key, .. } => format!("set-scalar:{key}"),
            Command::SetVar { key, .. } => format!("set-var:{key}"),
            Command::RemoveVar { key, .. } => format!("remove-var:{key}"),
            Command::SetTextureTables { .. } => "set-texture-tables".to_string(),
            Command::SetSkeletonTables { .. } => "set-skeleton-tables".to_string(),
            Command::SetAnimations { .. } => "set-animations".to_string(),
            Command::Composite { label, .. } => format!("composite:{label}"),
            Command::RestoreCheckpoint { tag, .. } => format!("restore-checkpoint:{tag}"),
        }
    }

    pub fn execute(&self, doc: &mut Document) {
        match self {
            Command::BindPart { name, after, .. } => doc.insert_part(name, after.clone()),
            Command::RemovePart { name, .. } => {
                doc.remove_part(name);
            }
            Command::ApplyStage { target, after, .. } => doc.insert_part(target, after.clone()),
            Command::SetScalar { key, after, .. } => doc.set_scalar(key, *after),
            Command::SetVar { key, after, .. } => doc.set_var(key, after.clone()),
            Command::RemoveVar { key, .. } => {
                doc.remove_var(key);
            }
            Command::SetTextureTables {
                after_images,
                after_samplers,
                ..
            } => doc.replace_texture_tables(after_images.clone(), after_samplers.clone()),
            Command::SetSkeletonTables { after, .. } => {
                doc.replace_skeleton_tables(after.clone())
            }
            Command::SetAnimations { after, .. } => doc.replace_animations(after.clone()),
            Command::Composite { children, .. } => {
                for child in children {
                    child.execute(doc);
                }
            }
            Command::RestoreCheckpoint { after, .. } => *doc = after.clone(),
        }
    }

    /// Restore the exact state that preceded `execute`.
    pub fn undo(&self, doc: &mut Document) {
        match self {
            Command::BindPart { name, before, .. } => match before {
                Some(mesh) => doc.insert_part(name, mesh.clone()),
                None => {
                    doc.remove_part(name);
                }
            },
            Command::RemovePart { name, before } => doc.insert_part(name, before.clone()),
            Command::ApplyStage { target, before, .. } => match before {
                Some(mesh) => doc.insert_part(target, mesh.clone()),
                None => {
                    doc.remove_part(target);
                }
            },
            Command::SetScalar { key, before, .. } => match before {
                Some(value) => doc.set_scalar(key, *value),
                None => {
                    doc.remove_scalar(key);
                }
            },
            Command::SetVar { key, before, .. } => match before {
                Some(value) => doc.set_var(key, value.clone()),
                None => {
                    doc.remove_var(key);
                }
            },
            Command::RemoveVar { key, before } => doc.set_var(key, before.clone()),
            Command::SetTextureTables {
                before_images,
                before_samplers,
                ..
            } => doc.replace_texture_tables(before_images.clone(), before_samplers.clone()),
            Command::SetSkeletonTables { before, .. } => {
                doc.replace_skeleton_tables(before.clone())
            }
            Command::SetAnimations { before, .. } => doc.replace_animations(before.clone()),
            Command::Composite { children, .. } => {
                for child in children.iter().rev() {
                    child.undo(doc);
                }
            }
            Command::RestoreCheckpoint { before, .. } => *doc = before.clone(),
        }
    }
}

/// The undo/redo stack. `entries[..cursor]` are applied;
/// `entries[cursor..]` are the redo tail. Executing a new
/// command drops the redo tail, as in every editor.
#[derive(Clone, Debug, Default)]
pub struct Stack {
    entries: Vec<Command>,
    cursor: usize,
}

impl Stack {
    pub fn new() -> Stack {
        Stack::default()
    }

    /// Execute a command against the document and record it.
    pub fn execute(&mut self, cmd: Command, doc: &mut Document) {
        cmd.execute(doc);
        self.push_committed(cmd);
    }

    /// Record a command whose effect is already reflected in
    /// the document (a transaction that staged its work on a
    /// working copy and swapped it in at commit). The command
    /// is on the stack exactly as if it had executed here.
    pub fn push_committed(&mut self, cmd: Command) {
        self.entries.truncate(self.cursor);
        self.entries.push(cmd);
        self.cursor += 1;
    }

    pub fn undo(&mut self, doc: &mut Document) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        self.entries[self.cursor].undo(doc);
        true
    }

    pub fn redo(&mut self, doc: &mut Document) -> bool {
        if self.cursor >= self.entries.len() {
            return false;
        }
        self.entries[self.cursor].execute(doc);
        self.cursor += 1;
        true
    }

    /// Number of applied entries — the undo depth.
    pub fn depth(&self) -> usize {
        self.cursor
    }

    /// Total recorded entries, including the redo tail.
    pub fn recorded(&self) -> usize {
        self.entries.len()
    }

    /// Names of all recorded entries, in order — the stack
    /// viewer's read-back.
    pub fn names(&self) -> Vec<String> {
        self.entries.iter().map(|c| c.name()).collect()
    }
}
