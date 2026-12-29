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
//! - **Deformers are authored in the spec form** (Stage 1
//!   writer growth, 2026-12-28): warp + rotation deformers
//!   with keyforms and parameter bindings emit in the
//!   shipped keyform-binding layout, recovered under
//!   fathom's G-T5/deformer identification and evaluated
//!   through each drawable's parent chain (see `eval`).
//!   A spec naming no deformers emits the flat form, which
//!   carries no deformer layer. Files whose deformer
//!   sections do not reconcile evaluate with deformers
//!   counted as unapplied in the report, never silently
//!   dropped. The new-generation entry-60 records beyond
//!   the warp keyforms and entry-70 tail slots are
//!   counted, not interpreted.
//! - **Glue** (the moc3 glue layer, entries 90/94–100) is
//!   recovered under this crate's own identification
//!   (verified against Cubism Core 5.1.0 on atomholly:
//!   26 glues, 626 vertex pairs) and applied after the
//!   deformer chains (see `eval`). Files whose glue
//!   sections do not reconcile evaluate without glue;
//!   the applied pair count is reported, never silently
//!   dropped. The estate writer emits the glue layer for
//!   specs naming glue (single-keyform glues, one
//!   intensity each).
//! - **Shipped-file drawable binding targets** follow the
//!   commercial editor's target space, which the recovered
//!   evidence does not fully identify (in atomholly the
//!   targets are not drawable indices — the product test
//!   fails on every target). Drawable bindings apply under
//!   the estate convention (target = drawable, keyform
//!   begin = the drawable's own, key values present); the
//!   rest are recovered and reported as unapplied. (The
//!   keyform-binding layer the deformer stage reads is a
//!   different, fully identified table — see `moc3`.)
//! - **Clipping masks** apply in the rasterizer (see
//!   `render`); `RenderOptions` can switch them off for
//!   measurement.
//! - **Physics and motion playback** run in their own
//!   modules (`physics`, `motion`): physics3 strands
//!   simulate as a faithful port of the Cubism SDK
//!   Framework's physics evaluation, bit-identical to
//!   the recorded SDK specimen (atomholly, 600 steps,
//!   full parameter table) gated in `tests/gate.rs`, and
//!   motion3 clips play with fade ramps; PartOpacity and
//!   Model curves are counted unapplied with reasons.
//! - **Commercial-runtime loadability** of emitted files is
//!   unverified estate-wide (no Live2D runtime exists on the
//!   estate); the gate of record is round-trip through
//!   fathom's reader plus this crate's reader agreeing.
//! - **`.cmo3`** (Cubism Editor project form) is not read or
//!   emitted: no recovered evidence exists for it.

pub mod drive;
pub mod error;
pub mod eval;
pub mod moc3;
pub mod model;
pub mod motion;
pub mod physics;
pub mod render;
pub mod spec;
pub mod write;

pub use drive::{Drive, Session};
pub use error::{Live2dError, Result};
pub use eval::{EvaluatedDrawable, Evaluation, evaluate, evaluate_with};
pub use moc3::Moc3;
pub use model::Model;
pub use motion::{MotionClip, MotionPlayer};
pub use physics::{PhysicsRig, PhysicsSim};
pub use render::{Canvas, RenderOptions, Texture, render_with_options};
pub use spec::Spec;
