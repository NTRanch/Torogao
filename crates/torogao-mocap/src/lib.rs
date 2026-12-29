//! torogao-mocap — the manifested, gated engine route for
//! video-reference motion capture (keeper-census item 8).
//!
//! Pipeline: frozen landmark stage (JSON) -> deterministic cleanup ->
//! analytic retarget onto the canonical162 rig -> `torogao-motion-clip/2`
//! draft + loss report. This crate is the Rust conversion of the estate
//! stages of the former `tools/mocap` Python pipeline; behaviour is
//! gated by a differential against the Python originals (see the lane
//! record). The pose-estimation stage was the conversion's named
//! residue until row 165 (2026-12-28): it now lives in
//! `crates/torogao-mocap-estimate`, driving MediaPipe's own task
//! runtime directly, and feeds this crate only through the frozen
//! stage document, so video stays reference-only and motion enters
//! the engine as deterministic rig/curve data.
//!
//! Bounds: landmark frames are capped at [`MAX_FRAMES`], landmarks per
//! frame are fixed at the BlazePose 33 by the stage contract, and all
//! smoothing windows are validated before any work is done.

#![forbid(unsafe_code)]

pub mod build_rig;
pub mod cleanup;
pub mod emit;
pub mod laplace;
pub mod pose_math;
pub mod retarget;
pub mod rig;
pub mod savgol;

/// Maximum frames in one stage document (bounded work, Tiger Style).
pub const MAX_FRAMES: usize = 1_000_000;
/// BlazePose landmark count, fixed by the stage contract.
pub const LANDMARKS: usize = 33;

/// A 3-vector in metres (world) or normalised image units.
pub type V3 = [f64; 3];
/// A quaternion in glTF order (x, y, z, w).
pub type Quat = [f64; 4];
/// A 3x3 rotation matrix, row-major: `m[row][col]`.
pub type Mat3 = [[f64; 3]; 3];

/// Errors returned by the mocap stages. Expected failures are typed
/// errors, never panics (Tiger Style).
#[derive(Debug)]
pub enum MocapError {
    /// Stage/config/rig input failed validation; message is bounded context.
    Invalid(String),
    /// An I/O or JSON failure on a named file.
    Io { path: String, message: String },
}

impl std::fmt::Display for MocapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MocapError::Invalid(m) => write!(f, "invalid input: {m}"),
            MocapError::Io { path, message } => write!(f, "io {path}: {message}"),
        }
    }
}

impl std::error::Error for MocapError {}

/// Convenience alias for stage results.
pub type Result<T> = std::result::Result<T, MocapError>;

pub(crate) fn invalid<T>(msg: impl Into<String>) -> Result<T> {
    Err(MocapError::Invalid(msg.into()))
}
