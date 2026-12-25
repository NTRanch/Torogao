//! 2D skeletal compositor for torogao — the shared-core Spine
//! consumption layer (consumer-coverage programme flagship,
//! 2026-12-08).
//!
//! Before this crate, the estate's Spine pipeline was a one-way
//! bake with no consumer: spine-transcode evaluated poses itself
//! and emitted clips, rigs and sidecars that nothing read. This
//! crate is the consumer. It binds a skeleton — directly from the
//! pose model, or from a `torogao-spine-rig/1` rig document plus
//! its `torogao-motion-clip/2` clip and
//! `torogao-spine-clip-sidecar/1` sidecar — and emits per-frame
//! [`FrameGeometry`]: ordered draw items with world vertices,
//! uvs, indices, light + dark colours and clip ids, plus the
//! frame's event stream.
//!
//! Renderer-agnostic by design: pixels belong to engine surfaces.
//! The bundled inspection CLI renders a software-raster preview
//! itself so the mechanism is inspectable by hand (dual-usability
//! doctrine) without coupling the crate to any renderer.
//!
//! The gate tooling lives here too: [`ref_registry`] registers
//! reference-target sheets (face angles, expressions, gesture key
//! poses) as data with provenance and hashes; [`clip_events`]
//! mines a candidate's measure data into a timestamped event index
//! and measures transition dynamics; [`ref_audit`] scores a
//! candidate against the registry and emits motion-bar-shaped rows
//! — including the `missing` rows a presupposed bar cannot derive.
//! The `ref_audit_inspect` CLI is the human surface of all three.
//!
//! Bundled-copy discipline (independence ruling, 2026-12-01): this
//! crate is torogao's copy of the shared mechanism; lumen carries
//! its own. Neither engine depends on the other at runtime.

pub mod atlas;
pub mod bind;
pub mod clip_events;
pub mod compositor;
pub mod png;
pub mod ref_audit;
pub mod ref_registry;
pub mod sequence;

pub use atlas::{Atlas, AtlasPage, AtlasRegion, PageImage};
pub use bind::{
    bind_rig, bind_skeleton, sidecar_from_json, skeleton_from_rig, BoundClip, BoundSkeleton,
    Channel, ClipDeform, ClipEvent, ClipSequence, SidecarData, SlotColorTrack, SwapGroup,
};
pub use clip_events::{
    held_fraction, mine_events, transition_dynamics, ChannelSeries, ClipEventKind, ClipEvents,
    ClipMeasure, DrawOrderSeries, MeasureError, MineParams, StateSeries, TransitionDynamics,
};
pub use compositor::{Compositor, DrawItem, FrameEvent, FrameGeometry};
pub use ref_audit::{audit, AuditCounts, AuditError, AuditOptions, AuditReport, AuditRow, Verdict};
pub use ref_registry::{
    Adoption, ExpressionSheet, ExpressionState, FaceAngleSheet, FaceAngleTarget, FeatureDelta,
    GesturePose, GestureSheet, RegisteredQuantity, RegisteredTransition, Registry, RegistryError,
    SourceRef, Tolerance,
};
pub use sequence::{active_key, sequence_frame, sequence_name, SequenceKey};
