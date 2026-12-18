//! torogao-vcam: a clean-room virtual-camera evaluator, adapted
//! from the design of Phantom Camera (MIT, © 2022 Marcus Skov —
//! see the crate `NOTICE`) under the estate's adapt-don't-host
//! ruling. Mechanism spec: the lane record
//! `phantom-camera-adaptation-20261212/DESIGN.md`, which cites the
//! studied source location for every carried semantic.
//!
//! The model in one paragraph: a scene declares **shots** (virtual
//! cameras) and **targets** (actors the caller animates). Each
//! frame, the host arbitrates among active, visible,
//! layer-eligible shots — the last-declared shot at the maximal
//! priority wins — evaluates the winner's follow and look-at modes,
//! tweens from the camera's current pose when the winner changes
//! (using the DESTINATION shot's tween spec), composes the winner's
//! seeded noise shake in camera-local space, and clamps the result
//! into the scene's optional camera bounds. The evaluator is a pure
//! state machine: identical scene + identical frame inputs give
//! identical outputs.
//!
//! Two surfaces, per the estate's dual-usability doctrine:
//! - **Code**: the typed API below (`SceneSpec`, `Host`,
//!   `FrameInput`, `FrameOutput`).
//! - **Hand**: the versioned text format (`format::parse` /
//!   `format::serialize`, format name `torogao-vcam`, version 1),
//!   line-oriented and diff-friendly.
//!
//! Deliberately NOT carried in v1 (DESIGN.md §8): physics-cast
//! third-person follow, velocity look-ahead, editor-only priority
//! overrides and per-pair tween overrides, randomized noise seeds
//! (non-determinism by design), standalone noise emitters, the 2D
//! variant, and camera attribute/environment tweening (fov IS
//! carried). Cross-platform bit-identity is NOT claimed: the
//! determinism contract is identical inputs -> identical outputs
//! for a fixed build on a fixed platform.

#![forbid(unsafe_code)]

pub mod easing;
pub mod eval;
pub mod format;
pub mod math;
pub mod noise;
pub mod spec;

pub use easing::{Ease, Transition};
pub use eval::{FrameError, FrameInput, FrameOutput, Host, HostMode, TargetPose, TransitionEvent};
pub use format::{FormatError, parse, serialize};
pub use math::{Pose, Quat, Vec3};
pub use spec::{
    AxisLock, CameraBounds, FORMAT_VERSION, FollowSpec, GroupDistance, LookAtSpec, NoiseSpec,
    SceneSpec, ShotSpec, SpecError, TweenSpec,
};
