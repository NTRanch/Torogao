//! torogao-rig: INP1 puppet evaluation for the Torogao lane.
//!
//! This crate imports `.inx` puppet records (the INP1 container: a
//! `TRNSRTS\0` magic, a big-endian JSON payload, a `TEX_SECT` texture
//! section, and an optional `EXT_SECT` vendor section), evaluates them
//! with a fixed-step deterministic parameter/physics pipeline, and
//! rasterizes frames on the CPU at measurement grade.
//!
//! It is an independent implementation written for Torogao (D-876).
//! The only things shared with the lumen rig stack are the INP1 format
//! itself and the estate's gate/measurement conventions (frame
//! recipes, sweep protocol, comparison metric); no lumen code or crate
//! is used or copied.
//!
//! Evaluation contract (the production route, D-869):
//! - Every parameter applies at every value, including exactly
//!   `(0, 0)`; there is no rest-value skip.
//! - Frame lifecycle: reset working state, the driver sets parameter
//!   values, then `end_frame(dt)` applies all parameters, updates
//!   transforms, steps physics (when the record has physics nodes and
//!   `dt > 0`), resets working state again, writes the physics outputs
//!   back as parameter values, and applies everything a second time.
//! - Parameter application order is the record's file order, and all
//!   iteration in this crate is over vectors in file order, so two
//!   runs of the same scene in fresh processes are byte-identical.
//! - Visibility is driver state layered over the record: a per-node
//!   mask (default all-visible, persistent across frames) plus
//!   model-declared swap groups from the estate `EXT_SECT`
//!   extension (`ai.qompass.torogao.swap-groups`), whose selector
//!   parameters choose exactly one visible member per group. With
//!   no mask changes and no groups declared, evaluation and
//!   rendering are unchanged.
//! - Model-declared constraints from the estate `EXT_SECT`
//!   extension (`ai.qompass.torogao.constraints`) — copy/ride and
//!   analytic two-bone IK — run as a stateless pass after every
//!   transform update: a pure function of the frame's inputs, so
//!   seeking reproduces a frame exactly. With no constraints
//!   declared, evaluation is unchanged.
//! - Weighted skinning from the estate `EXT_SECT` extension
//!   (`ai.qompass.torogao.skinning`, JSON version 1): per-vertex
//!   bone influences (1–4 per vertex, weights in [0, 1] summing
//!   to 1 within 1e-4, checked at import — never renormalized)
//!   over bones that are ordinary group nodes in the existing
//!   tree. Bind inverses are captured once at evaluator
//!   construction from the rest evaluation; a skinned part's
//!   world vertices are `Σ_b w_b · (abs_b · inv_bind_b) ·
//!   (v + deform)` over the bones' final post-constraint
//!   matrices, and the part node's own absolute matrix is NOT
//!   applied (verts are authored in model/bind space) — the
//!   part node still carries draw order, visibility and
//!   drawable state. Unskinned parts take the exact prior path.
//! - Part sets from the estate `EXT_SECT` extension
//!   (`ai.qompass.torogao.part-sets`, JSON version 1): a
//!   collection's scalar selector chooses one named set with
//!   the swap-group selector's value-to-member semantics, and
//!   the set's selections drive every swap group the
//!   collection claims, atomically, inside the same visibility
//!   resolution that applies swap groups. Every set selects
//!   every claimed group (import refuses partial sets), so
//!   exactly-one-visible per group holds by construction.
//!   Groups no collection claims behave exactly as before.
//! - The softbody declaration (`ai.qompass.torogao.softbody`,
//!   JSON version 1) declares spring-bone regions — per-region
//!   physics parameters, chains, colliders, garment envelopes,
//!   impulse profiles, lactation and reaction blocks — resolved
//!   at import under the same TRG-EXT-001/002/003 discipline. A
//!   fixed-step Verlet solver runs in the post-pose stage (after
//!   the final constraint pass) and writes the simulated joint
//!   rotations back into the absolute transforms; impulse events
//!   are queued by profile name. Models without the section
//!   evaluate on the identical code path as before.
//!
//! Bounds: input size, node/param/texture counts, mesh sizes, and
//! recursion depth are all capped by named constants in the importer;
//! violations are typed errors, never panics or truncation.

#![forbid(unsafe_code)]

pub mod error;
pub mod eval;
pub mod fluid;
pub mod inp;
pub mod math;
pub mod model;
pub mod reaction;
pub mod render;
pub mod scene;
pub mod skin;
pub mod softbody;
pub mod texture;

pub use error::RigError;
pub use eval::Evaluator;
pub use inp::load_inp;
pub use model::{
    BoneWeight, Constraint, FluidParams, IkConstraint, IkTarget, LactationDecl, PartSet,
    PartSetCollection, PartSkin, Puppet, ReactionProfile, RideConstraint, SkinDecl, SoftbodyDecl,
    SwapGroup,
};
pub use render::{Canvas, Placement, render_frame, render_onto};
