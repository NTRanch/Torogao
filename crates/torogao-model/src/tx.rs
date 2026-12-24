//! Pipes, transactions, checkpoints: a [`Session`] owns the
//! document, the command stack, and the named checkpoints.
//!
//! A [`Pipe`] is the evaluation unit — a source, a chain of
//! stages, and a target name to bind. Running one is a
//! transaction:
//!
//! 1. Clone the document into a working copy (cheap: parts are
//!    shared `Arc` values).
//! 2. Run the stages against the working value. Any failure —
//!    a selector that matches nothing, an operation refusal —
//!    aborts: the working copy is dropped, the real document is
//!    the *same values* as before (never a reconstruction), and
//!    the stack gains nothing. Zero partial mutations, by
//!    construction rather than by cleanup.
//! 3. In strict mode (the default), run the invariant gate
//!    over the result; a failing gate aborts the same way.
//! 4. On success, swap the working copy in and record exactly
//!    one composite command. The whole pipe is one undo step.
//!
//! Checkpoints are named document snapshots held beside the
//! stack. Setting one mutates nothing. Restoring one goes
//! through the stack as a `restore-checkpoint` command, so the
//! restore is visible, undoable, and redoable.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use crate::command::{Command, Stack};
use crate::document::{Document, OpError, extrude_faces, tag_faces};
use crate::mesh::{Mesh, check_invariants};
use crate::selector::{Selector, resolve_faces};

/// Where a pipe's working value comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// A fresh axis-aligned box centred at the origin.
    NewBox { size: [f64; 3] },
    /// The current value of a named part.
    Part(String),
}

/// One stage of a pipe. Stages are data: a stage carries its
/// selector as a predicate, resolved when the stage runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Translate { delta: [f64; 3] },
    Scale { factor: [f64; 3] },
    Extrude { selector: Selector, distance: f64 },
    Tag { selector: Selector, tag: String },
}

impl Stage {
    fn apply(&self, mesh: &Mesh) -> Result<Mesh, OpError> {
        match self {
            Stage::Translate { delta } => Ok(mesh.translated(*delta)),
            Stage::Scale { factor } => Ok(mesh.scaled(*factor)),
            Stage::Extrude { selector, distance } => {
                let faces = resolve_faces(mesh, selector)?;
                extrude_faces(mesh, &faces, *distance)
            }
            Stage::Tag { selector, tag } => {
                let faces = resolve_faces(mesh, selector)?;
                Ok(tag_faces(mesh, &faces, tag))
            }
        }
    }

    fn describe(&self) -> String {
        match self {
            Stage::Translate { delta } => format!("translate{delta:?}"),
            Stage::Scale { factor } => format!("scale{factor:?}"),
            Stage::Extrude { selector, distance } => format!("extrude({selector}, {distance})"),
            Stage::Tag { selector, tag } => format!("tag({selector}, {tag})"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pipe {
    pub target: String,
    pub source: Source,
    pub stages: Vec<Stage>,
}

/// What a committed pipe reports back.
#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    pub target: String,
    pub stages_run: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TxError {
    /// The pipe's source part does not exist.
    UnknownPart { name: String },
    /// A stage failed; the transaction aborted and the
    /// document and stack are untouched.
    Stage {
        index: usize,
        stage: String,
        source: OpError,
    },
    /// The strict invariant gate rejected the result; the
    /// transaction aborted the same way.
    Invariant { failures: Vec<String> },
    /// A checkpoint restore named a checkpoint that was
    /// never set.
    UnknownCheckpoint { tag: String },
}

impl fmt::Display for TxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TxError::UnknownPart { name } => write!(f, "pipe source part {name} does not exist"),
            TxError::Stage {
                index,
                stage,
                source,
            } => write!(
                f,
                "stage {index} ({stage}) failed: {source}; transaction aborted"
            ),
            TxError::Invariant { failures } => {
                write!(
                    f,
                    "invariant gate refused the result: {}",
                    failures.join("; ")
                )
            }
            TxError::UnknownCheckpoint { tag } => {
                write!(f, "checkpoint {tag} was never set; refusing to restore")
            }
        }
    }
}

impl std::error::Error for TxError {}

#[derive(Clone, Debug)]
pub struct Session {
    doc: Document,
    stack: Stack,
    checkpoints: BTreeMap<String, Document>,
    strict: bool,
    /// The session's display unit symbol (see
    /// `crate::export::unit_from` for the accepted set).
    /// Geometry is stored in scene units; the symbol scales
    /// exports to meters and names 3MF/STEP units.
    unit: String,
}

impl Default for Session {
    fn default() -> Session {
        Session::new()
    }
}

impl Session {
    /// A session with the strict invariant gate on.
    pub fn new() -> Session {
        Session {
            doc: Document::new(),
            stack: Stack::new(),
            checkpoints: BTreeMap::new(),
            strict: true,
            unit: "m".to_string(),
        }
    }

    /// The session's unit symbol (default `"m"`).
    pub fn unit_symbol(&self) -> &str {
        &self.unit
    }

    pub(crate) fn set_unit_symbol(&mut self, symbol: String) {
        self.unit = symbol;
    }

    /// Whether the strict invariant gate is on.
    pub fn is_strict(&self) -> bool {
        self.strict
    }

    /// Names of the checkpoints currently set, in order.
    pub fn checkpoint_names(&self) -> Vec<&str> {
        self.checkpoints.keys().map(|k| k.as_str()).collect()
    }

    /// Commit a transaction staged on a working copy: swap the
    /// working document in and record the composite as one
    /// stack entry. The pipe DSL's evaluator stages its work
    /// this way (its stage set is larger than [`Stage`]).
    pub(crate) fn commit_working(&mut self, working: Document, composite: Command) {
        self.doc = working;
        self.stack.push_committed(composite);
    }

    /// A session with the invariant gate off, for intermediate
    /// constructions that are not yet closed solids. Aborts on
    /// stage failure still apply.
    pub fn non_strict() -> Session {
        Session {
            strict: false,
            ..Session::new()
        }
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    pub fn stack(&self) -> &Stack {
        &self.stack
    }

    /// Run a pipe as one transaction (see the module docs).
    /// The committed composite holds one `ApplyStage` child
    /// per step — the source bind plus each stage — so the
    /// stack shows the pipe's steps and undo walks them back
    /// exactly, in reverse.
    pub fn run_pipe(&mut self, pipe: &Pipe) -> Result<Receipt, TxError> {
        let mut working = self.doc.clone();
        let mut children: Vec<Command> = Vec::with_capacity(pipe.stages.len() + 1);
        let mut current: Option<Arc<Mesh>> = working.part(&pipe.target);
        let stage_child = |children: &mut Vec<Command>,
                           current: &mut Option<Arc<Mesh>>,
                           stage: String,
                           value: Mesh| {
            let after = Arc::new(value);
            children.push(Command::ApplyStage {
                target: pipe.target.clone(),
                stage,
                before: current.clone(),
                after: after.clone(),
            });
            *current = Some(after);
        };
        match &pipe.source {
            Source::NewBox { size } => {
                stage_child(
                    &mut children,
                    &mut current,
                    format!("source:box{size:?}"),
                    Mesh::box_at(*size, [0.0, 0.0, 0.0]),
                );
            }
            Source::Part(name) => match working.part(name) {
                Some(part) => {
                    let value = (*part).clone();
                    stage_child(
                        &mut children,
                        &mut current,
                        format!("source:part({name})"),
                        value,
                    );
                }
                None => {
                    return Err(TxError::UnknownPart { name: name.clone() });
                }
            },
        }
        for (index, stage) in pipe.stages.iter().enumerate() {
            let input = (*current.as_ref().expect("source stage ran")).clone();
            let value = stage.apply(&input).map_err(|source| TxError::Stage {
                index,
                stage: stage.describe(),
                source,
            })?;
            stage_child(&mut children, &mut current, stage.describe(), value);
        }
        let result = current.expect("source stage ran");
        if self.strict {
            let report = check_invariants(&result);
            if !report.ok() {
                return Err(TxError::Invariant {
                    failures: report.failures,
                });
            }
        }
        for child in &children {
            child.execute(&mut working);
        }
        let composite = Command::Composite {
            label: format!("pipe:{}", pipe.target),
            children,
        };
        self.doc = working;
        self.stack.push_committed(composite);
        Ok(Receipt {
            target: pipe.target.clone(),
            stages_run: pipe.stages.len(),
        })
    }

    /// Set a scalar through the stack (an ordinary command,
    /// not a transaction).
    pub fn set_scalar(&mut self, key: &str, value: f64) {
        let cmd = Command::SetScalar {
            key: key.to_string(),
            before: self.doc.scalar(key),
            after: value,
        };
        self.stack.execute(cmd, &mut self.doc);
    }

    /// Snapshot the current document under `tag`. Mutates
    /// nothing in the document; stays off the stack.
    pub fn checkpoint(&mut self, tag: &str) {
        self.checkpoints.insert(tag.to_string(), self.doc.clone());
    }

    /// Restore the document to a checkpoint — as a stack
    /// command, so the restore is visible and undoable.
    pub fn restore_checkpoint(&mut self, tag: &str) -> Result<(), TxError> {
        let snapshot = match self.checkpoints.get(tag) {
            Some(doc) => doc.clone(),
            None => {
                return Err(TxError::UnknownCheckpoint {
                    tag: tag.to_string(),
                });
            }
        };
        let cmd = Command::RestoreCheckpoint {
            tag: tag.to_string(),
            before: Box::new(self.doc.clone()),
            after: Box::new(snapshot),
        };
        self.stack.execute(cmd, &mut self.doc);
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        self.stack.undo(&mut self.doc)
    }

    pub fn redo(&mut self) -> bool {
        self.stack.redo(&mut self.doc)
    }
}
