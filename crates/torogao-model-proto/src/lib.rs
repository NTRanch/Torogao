//! Prototype mechanisms for the torogao modeling surface.
//!
//! Two mechanisms, adapted clean-room from a design study of
//! external agent-native modelers (lane `sculta-re-20261215`):
//!
//! 1. **Semantic selector resolution** ([`selector`]): editing
//!    operations address geometry by predicate — orientation
//!    class, rim/boundary/sharpness class, or a propagated tag —
//!    resolved against the mesh's current state at execution
//!    time, never by stored indices. An empty resolution is a
//!    named refusal, never a silent no-op.
//! 2. **Transactional command stack** ([`command`], [`tx`]): the
//!    document is a store of immutable values behind shared
//!    pointers, so a snapshot costs O(1). A pipe (source, then
//!    stages, then bind) runs against a working copy, passes a
//!    structural invariant gate, and commits as exactly one
//!    composite command on the stack — or aborts and publishes
//!    nothing. This is the estate editor command-stack standard
//!    (named, data-carrying commands; execute/undo/redo; one
//!    stack entry per user-level act) with transactions composed
//!    through it, never around it: named checkpoints live beside
//!    the stack, and restoring one is itself a stack command.
//!
//! Prototype grade: triangle meshes only, one extrude operation,
//! no persistence. The mechanisms are the deliverable, not the
//! geometry kernel.

pub mod command;
pub mod document;
pub mod mesh;
pub mod selector;
pub mod tx;

pub use command::{Command, Stack};
pub use document::Document;
pub use mesh::{Face, Mesh};
pub use selector::Selector;
pub use tx::{Pipe, Session, Source, Stage, TxError};
