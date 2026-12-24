//! torogao-model: the estate's agent-native polyhedral
//! modeling surface — a small, composable function surface for
//! building watertight solids, grown from the
//! `torogao-model-proto` mechanisms crate and built clean-room
//! from a design study of external agent-native modelers
//! (lane `sculta-full-adaptation-20261215`).
//!
//! The mechanisms of record:
//!
//! 1. **Semantic selector resolution** ([`selector`]): editing
//!    operations address geometry by predicate — orientation
//!    class, rim/boundary/sharpness class, or a propagated tag —
//!    resolved against the mesh's current state at execution
//!    time, never by stored indices. An empty resolution is a
//!    named refusal, never a silent no-op.
//! 2. **Transactional command stack** ([`command`], [`tx`]):
//!    the document is a store of immutable values behind shared
//!    pointers, so a snapshot costs O(1). A program runs against
//!    a working copy, passes a structural invariant gate, and
//!    commits as exactly one composite command on the stack —
//!    or aborts and publishes nothing. This is the estate
//!    editor command-stack standard with transactions composed
//!    through it, never around it.
//! 3. **A polyhedral kernel** ([`prims`], [`ops`], [`csg`]):
//!    primitives, transforms, bevel/shell/subsurf, and BSP-tree
//!    booleans — every result gated by [`mesh::check_invariants`]
//!    before it may commit.
//! 4. **A pipe DSL** ([`dsl`]): the text surface — assignments,
//!    pipes, comprehensions, macros — where one script is one
//!    transaction. The same session drives the CLI
//!    (`torogao-model`), the REPL, and the MCP face
//!    (`torogao-model-mcp`), so the surface is drivable to
//!    surgical precision through code and by a human by hand.
//! 5. **Formats and self-checks** ([`export`], [`import`],
//!    [`render`]): STL / OBJ / GLB / 3MF / STEP out, OBJ / STL /
//!    GLB in, and a GPU-free software renderer producing
//!    four-view proof renders — no GPU, no external service.

pub mod command;
pub mod csg;
pub mod document;
pub mod dsl;
pub mod export;
pub mod import;
pub mod material;
pub mod mesh;
pub mod ops;
pub mod prims;
pub mod render;
pub mod selector;
pub mod skin;
pub mod texture;
pub mod tx;

pub use command::{Command, Stack};
pub use csg::{BoolOp, boolean};
pub use document::{Document, OpError, VarValue};
pub use dsl::{EvalError, EvalReport};
pub use export::UnitScale;
pub use import::ImportedScene;
pub use material::Material;
pub use mesh::{Face, Mesh, MorphTarget, check_invariants};
pub use ops::UvProjection;
pub use selector::Selector;
pub use skin::{
    AnimPath, AnimTarget, AnimValues, Animation, Channel, Interpolation, Joint, Skeleton,
};
pub use texture::{GlbImage, GlbSampler, TextureRef};
pub use tx::{Pipe, Session, Source, Stage, TxError};
