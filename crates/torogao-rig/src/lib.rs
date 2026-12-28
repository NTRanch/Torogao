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
//! - Sprite bindings from the estate `EXT_SECT` extension
//!   (`ai.qompass.torogao.sprites`, JSON version 1): a binding
//!   ties a node to an atlas sheet whose cell is selected per
//!   frame by a parameter's x component, under the lumen
//!   extract's selection rule and grid math (see
//!   `crate::sprite`). Selections are a pure function of the
//!   frame's parameter values, recomputed at the visibility
//!   refresh and read through `Evaluator::sprite_selections`;
//!   models without the section evaluate exactly as before.
//!   The draw path consumes those selections: atlas textures
//!   registered in `render::SpriteAtlases` are sampled for a
//!   bound node through the frame's selected cell
//!   (`render_frame_with_sprites`); unregistered atlases and
//!   unbound nodes draw exactly as before.
//!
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
//! - Grid cloth (`cloth`, gap B9): a verlet particle grid
//!   with structural constraints, pin sets, and world-space
//!   sphere/capsule collider response, stepped at the softbody
//!   fixed step with a SHA-256 state hash as the twin-run
//!   determinism gate. This is the corpus-proven MagicaCloth
//!   subset; self-collision, wind fields, and surface-based
//!   push are named residuals, not built.
//!
//! - The IK-pose seam gate (`ik_seam`, GAP-09): constant poses
//!   drive a vec2 IK-target parameter to its extremes and every
//!   named seam window over an arm-chain junction is measured
//!   in its own moving frame (the mean displacement of the two
//!   partner parts' world-vertex centroids — the F4 method), so
//!   a seam that opens only under IK posing is gated
//!   mechanically at the 0.5 opaque-ratio floor of record
//!   instead of by eye. Hostile gate inputs refuse with typed
//!   `TRG-SEAM-*` errors.
//!
//! - Cross-model two-body contact (runtime two-body lane A):
//!   `twobody` declares contact pairs between two models
//!   (anchors resolved against both node tables, compliance
//!   bound to the tranche-2 PSD machinery) and freezes them in
//!   the versioned `two-body-scene/1` artefact — deterministic
//!   serialization, content hash, refusal discipline
//!   TRG-TWB-001/002/003. Lane B adds the inter-rig contact
//!   instrument (`measure_frame`: per-pair contact error and
//!   C2-style signed penetration over two posed evaluators,
//!   callable with the solve off or on) and the scene-level
//!   two-body solve (`TwoBodySim`: one fixed-step tick drives
//!   both evaluators, then resolves contacts in declaration
//!   order - PSD compliance dent from the tranche-2
//!   `psd_weights` law, then bounded residual push-out of the
//!   source rig's placement - and re-measures in the same
//!   tick, recording the dent/push-out split per pair). Lane C
//!   adds the frozen drive format (`two-body-clip-pair/1`: two
//!   synchronized per-rig INP parameter tracks plus an optional
//!   per-tick source placement track at the fixed step, played
//!   into `TwoBodySim` tick by tick) and the runtime contact
//!   gate (`contact_gate`: a run report judged per pair against
//!   the proof's SHOULD contact bands and the scene's declared
//!   penetration tolerance, whose ratification status is
//!   carried into the verdict).
//!
//! Bounds: input size, node/param/texture counts, mesh sizes, and
//! recursion depth are all capped by named constants in the importer;
//! violations are typed errors, never panics or truncation.

#![forbid(unsafe_code)]

pub mod automesh;
pub mod cloth;
pub mod contract;
pub mod error;
pub mod estate;
pub mod estate_render;
#[cfg(test)]
pub mod estate_rig;
pub mod estate_rigger;
pub mod eval;
pub mod fluid;
pub mod ik_seam;
pub mod inp;
pub mod math;
pub mod model;
pub mod reaction;
pub mod render;
pub mod scene;
pub mod skin;
pub mod softbody;
pub mod sprite;
pub mod texture;
pub mod twobody;

pub use error::RigError;
pub use eval::Evaluator;
pub use ik_seam::{
    IK_SEAM_MIN_RATIO, IkSeamGateConfig, IkSeamReport, IkSeamRow, IkSeamWindow, IkTargetPose,
    ik_seam_gate,
};
pub use inp::load_inp;
pub use model::{
    BoneWeight, Constraint, FluidParams, IkConstraint, IkTarget, LactationDecl, PartSet,
    PartSetCollection, PartSkin, Puppet, ReactionProfile, RideConstraint, SkinDecl, SoftbodyDecl,
    SpriteBinding, SwapGroup,
};
pub use render::{
    Canvas, FalloffCurve, Light2d, LightScene, Placement, SpotCone, SpriteAtlases,
    apply_light_scene, render_frame, render_frame_lit, render_frame_with_sprites, render_onto,
    render_onto_with_sprites,
};
pub use sprite::{CellRect, SpriteSelection, cell_rect, select_cell};
pub use twobody::{
    ContactGateReport, ContactPair, FrameRead, GateStatus, ModelRef, PairCorrection, PairGate,
    PairRead, RunReport, TickReport, TwoBodyClipPair, TwoBodyScene, TwoBodySim, contact_gate,
    measure_frame,
};
