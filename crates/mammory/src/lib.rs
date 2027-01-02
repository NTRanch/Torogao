//! mammory: a reduced-order FEM surface sway model for adult
//! characters — 19 named surface points displaced in 3D by thorax
//! motion, parameterised by single-side volume (mL) and garment
//! condition.
//!
//! Mechanism (adapted clean-room from NatuPy v0.1.0 via the
//! openoppai port; see `THIRD_PARTY_NOTICES.md` in this crate):
//! five generalized modal coordinates are integrated under
//! fictitious forces (Euler, centrifugal, Coriolis) derived from
//! the thorax drive vector, with FEM-fitted stiffness/damping,
//! twelve unilateral strap springs, and a radial soft stop. Three
//! readout layers turn modal state into surface displacements: a
//! bend-limited modal map, a drive-history lag-filter feature
//! layer, and — for the 400 mL / bra entry only — an energy-gated
//! memory layer. The 36 coefficient sets (9 volumes × 4 garment
//! conditions) are upstream FEM-derived data, carried verbatim as
//! MIT-licensed data; the decoder, dynamics, readouts, drive
//! derivation, and subdivision in this crate are the estate
//! implementation of that mechanism.
//!
//! Units are SI (`m`, `s`, `rad`) in the thorax frame
//! (`x = left`, `y = up`, `z = forward`).
//!
//! Determinism contract: the step path is pure f64 arithmetic
//! with a fixed substep rule (≤ 2 ms) and no clock, RNG, or IO;
//! the same parameter set and drive sequence produce
//! bit-identical displacements on every run on one platform.
//!
//! Adult gate: this model describes adult bodies only.
//! [`SwayModel::new`] refuses construction unless the caller
//! passes `adult = true`.
//!
//! Placement: this crate is the runtime sway model. It is a
//! complement to, not a replacement for, the render3d jiggle
//! stage (per-region skeletal spring lag): jiggle answers how a
//! region lags its anchor bone; this model answers how a
//! measured tissue surface moves when the thorax moves, under a
//! named garment. Consumers integrate through the crate API;
//! `mammory-trial` (this crate's bin) is the by-hand surface.
//!
//! The crate also carries the OpenOPPAI 2D lab adapted from
//! the same programme: [`physics`] (the dual-dome
//! volume-preserving spring-damper lab), [`gesture`] (the
//! pinch and freehand landmark recognizers), and, behind the
//! `render` feature, [`render`] (the tiny-skia lab renderer).
//! [`compat`] is the estate compatibility surface: the jiggle
//! ζ/response contract, ardor's authoring shapes, ache's
//! pattern shape, and the take-shaped document smoulder's
//! seam reads.

#![forbid(unsafe_code)]

use std::fmt;

mod coeffs;
pub mod compat;
pub mod drive;
pub mod gesture;
pub mod model;
pub mod physics;
#[cfg(feature = "render")]
pub mod render;
pub mod subdiv;

pub use compat::{
    AuthoringParams, JiggleRun, JiggleSet, MammoryTake, MotionFrame, MotionTracker, SpringParams,
    TakeFrame, V3,
};
pub use drive::{ARM_SWING_DEG, arm_swing, drive_from_poses};
pub use gesture::{FreehandRecognizer, PinchRecognizer};
pub use model::{
    AT_REST, BreastSide, CONDITIONS, Condition, DAMPING_RANGE, GRAVITY, MAX_CALL_DT_SEC,
    MAX_VOLUME_ML, POINTS, SOFTNESS_RANGE, SurfacePoint, SwayModel, VOLUMES_ML,
};
pub use physics::LabPhysics;
pub use subdiv::{BASE_TRIANGLES, CONTROL_POINTS, MAX_SUBDIVISION, SubdividedMesh, mesh_for_level};

/// Named refusals of the sway model. Every fallible entry point
/// validates before mutating, so an `Err` leaves model state
/// untouched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwayError {
    /// Construction attempted without the adult attestation.
    NotAdult(String),
    /// A caller-supplied argument is out of range or malformed.
    InvalidArgument(String),
    /// The embedded coefficient data failed to decode (a build
    /// defect, never a runtime input problem).
    CorruptData(String),
    /// The lab renderer (feature `render`) refused or failed.
    RenderFailed(String),
}

impl fmt::Display for SwayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAdult(msg) => write!(f, "not-adult: {msg}"),
            Self::InvalidArgument(msg) => write!(f, "invalid-argument: {msg}"),
            Self::CorruptData(msg) => write!(f, "corrupt-data: {msg}"),
            Self::RenderFailed(msg) => write!(f, "render-failed: {msg}"),
        }
    }
}

impl std::error::Error for SwayError {}
