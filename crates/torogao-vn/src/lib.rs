//! torogao-vn: the VN presentation runtime for the Ren'Py class
//! (gap G-T3 of the corpus build-gap census).
//!
//! Two halves, one frozen seam between them:
//!
//! - the **importer** ([`import`]) reads a Ren'Py title's `.rpy`
//!   source tree and produces a **`torogao-vn/1`** script document
//!   ([`format`]). The statement and expression sets are bounded
//!   and closed — derived from the estate's census of what corpus
//!   titles actually use — and anything outside them refuses the
//!   import by name. No Ren'Py code is used or reproduced; the
//!   mechanisms are census facts.
//! - the **core** ([`core`]) interprets a script document as a
//!   [`torogao_runtime::GameCore`]: dialogue and narration,
//!   choices, scene/show/hide staging, audio channel state, the
//!   phone-message channel, rollback over a bounded snapshot ring,
//!   and saves bound to the script's content hash. All sim state
//!   is Tier 1 (integers, strings, bools — no floats), so runs are
//!   bit-for-bit reproducible and the runtime's replay harness
//!   verifies them.
//!
//! [`render`] is the deterministic CPU rasterizer shells and
//! gates use to read back what a stage state looks like; it is
//! presentation only and never feeds the sim.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
// The script enums are externally tagged on purpose:
// internally tagged serde enums over the recursive
// `Expr`/`Stmt` trees make the derive instantiate
// `TaggedSerializer` without bound at codegen time.

pub mod core;
pub mod expr;
pub mod format;
pub mod import;
pub mod render;

pub use core::{VnCore, VnFault};
pub use format::{SCRIPT_FORMAT, Script};
pub use import::{ImportCensus, import_tree};
