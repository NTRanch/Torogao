//! torogao-dialogue: the estate dialogue-graph surface (G1).
//!
//! Torogao-general: a frozen dialogue document format, a closed
//! typed effect/gate vocabulary, and a deterministic interpreter.
//! Titles supply their own frozen documents (produced by their
//! importers), their own gate oracles over their game state, and
//! their own Localization tables; this crate carries no
//! title-specific content.
//!
//! Clean-room provenance: the format and vocabulary shapes are
//! specified by the estate's own extraction and adaptation records
//! (programme home: hypnosis-master-build-20261219); no
//! studied-game assets, text, or code appear in this crate — the
//! vocabulary names and parameter roles are census facts, and the
//! handful of code-side semantics are cited to the banked
//! hot-update decompile in the S1 stage record.

#![forbid(unsafe_code)]

pub mod document;
pub mod interpret;
pub mod vocabulary;

pub use document::{DialogueDocument, Edge, Node, NodeKind, OptionChoice, SCHEMA, fnv1a_hex};
pub use interpret::{AllowAll, DenyAll, GateOracle, TraceEvent, trace_canonical_json, traverse};
pub use vocabulary::{Effect, GateCondition};
