//! Lanhua (藍華絢濫) clean-room runtime.
//!
//! This crate is the deterministic event interpreter for the
//! lanhua-xuanlan reimplementation in torogao (DESIGN.md §3):
//!
//! - [`state`] — game state: variable/string banks, runtime
//!   database copies, map position, picture table, and the native
//!   `LHSV` save format (DESIGN.md §4).
//! - [`program`] — per-list compiled form: block jump tables and
//!   label tables derived from the corpus's indent grammar,
//!   validated at compile time.
//! - [`interp`] — the machine: an explicit call stack of event
//!   instances executing the proven command tiers. Anything the
//!   adaptation leg could not prove is a *named stub*: it logs the
//!   code, its arguments, its dictionary entry, and the event
//!   context, and halts that event — it never silently skips.
//! - [`text`] — the text-code resolver (`\v[]`, `\cself[]`,
//!   `\udb[t:r:f]`, presentation escapes) used by message, branch,
//!   and label handling.
//! - [`walk`] — the headless corpus walk: every common event plus
//!   a representative map-event set, executed against the leg-1
//!   bundle, producing the coverage report the leg gates on.
//! - [`host`] — the hosted-core adapter: the interpreter behind
//!   torogao-runtime's `GameCore` contract (G-T1), so session
//!   discipline, the save envelope, and replay come from the
//!   runtime instead of being re-derived here.
//!
//! Everything is bounded (per-instance step fuel, call-depth cap),
//! checked, and panic-free on corpus input.

#![forbid(unsafe_code)]

pub mod dict;
pub mod error;
pub mod host;
pub mod interp;
pub mod program;
pub mod state;
pub mod text;
pub mod walk;

pub use error::{RuntimeError, RuntimeResult};
pub use host::LanhuaCore;
pub use interp::{ChoiceRecord, Coverage, Invocation, Machine, RunOutcome};
pub use state::State;
pub use walk::{WalkConfig, WalkOutcome, WalkReport, walk};
