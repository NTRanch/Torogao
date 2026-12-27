//! torogao-live2d: Live2D Cubism runtime and editing for
//! Torogao (commissioned 2026-12-27; design: hatch
//! `~/workspace/live2d-engines-20261227/TOROGAO-DESIGN.md`).
//!
//! The crate loads a Cubism model set (`.moc3` version 5 +
//! `.model3.json` + textures + companions), evaluates the rig
//! (parameter values → per-keyform geometry, opacity, and draw
//! order), renders the evaluated rig through a measurement-grade
//! CPU rasterizer, and authors/edits rigs in the estate flat-rig
//! spec form, emitting model sets from its own in-tree writer.
//!
//! The format map is the estate's recovered moc3 v5 census
//! (fathom's reader/writer evidence), re-implemented here in
//! torogao's own tree — no Live2D SDK code, no dependency on
//! fathom or on any other engine tree. One recovery extension is
//! this crate's own: binding key values live in offset-table
//! entry 77 (f32), indexed by entry 75 (per-binding key begins,
//! cumulative over entry 76's key counts) — verified
//! arithmetically against atomholly (36 bindings, 106 keys).
//!
//! Honesty contract — what this crate does NOT do, and why:
//!
//! - **Deformers are refused by name in editing and not applied
//!   in the runtime.** The deformer keyform *data* sections are
//!   not identified by the recovered evidence (the warp/rotation
//!   keyform begin arrays are known; the arrays they index are
//!   not). The reader censuses shipped files' deformer tables;
//!   drawables parented to a deformer evaluate at their art-mesh
//!   keyform positions with the deformer transform not applied,
//!   and the evaluation report counts them.
//! - **Shipped-file binding targets** follow the commercial
//!   editor's target space, which the recovered evidence does
//!   not fully identify (in atomholly the targets are not
//!   drawable indices — the product test fails on every
//!   target). Bindings apply under the estate convention
//!   (target = drawable, keyform begin = the drawable's own,
//!   key values present); the rest are recovered and reported
//!   as unapplied, never silently dropped.
//! - **Clipping masks** are parsed; the v1 rasterizer does not
//!   apply them (affected drawables render unmasked and are
//!   counted in the evaluation report).
//! - **Physics and motion playback** are not simulated in v1:
//!   companions are parsed and carried, parameters are set
//!   directly. Named follow-ons.
//! - **Commercial-runtime loadability** of emitted files is
//!   unverified estate-wide (no Live2D runtime exists on the
//!   estate); the gate of record is round-trip through
//!   fathom's reader plus this crate's reader agreeing.
//! - **`.cmo3`** (Cubism Editor project form) is not read or
//!   emitted: no recovered evidence exists for it.

pub mod error;
pub mod eval;
pub mod moc3;
pub mod model;
pub mod render;
pub mod spec;
pub mod write;

pub use error::{Live2dError, Result};
pub use eval::{EvaluatedDrawable, Evaluation, evaluate};
pub use moc3::Moc3;
pub use model::Model;
pub use render::{Canvas, Texture};
pub use spec::Spec;
