//! camera-track-adapter: legacy camera-tracker script exports
//! -> frozen torogao-motion-clip/2 camera clips.
//!
//! The adapter is built around a dialect seam: a dialect
//! (`dialect::Dialect`) decodes one export family into the
//! shared IR (`track::CameraTrack`); the emitter (`emit`) turns
//! any IR into the same deterministic clip form. The first
//! dialect is Voodoo (Blender 2.5x script exports). A Blender
//! movie-clip dialect or a COLMAP dialect plugs into the seam
//! without touching the emitter.
//!
//! Zero dependencies; deterministic: the same input bytes yield
//! a byte-identical frozen clip across runs.

#![forbid(unsafe_code)]

pub mod decompose;
pub mod dialect;
pub mod djson;
pub mod emit;
pub mod sha256;
pub mod track;
pub mod voodoo;

pub use dialect::{DecodeError, decode_auto};
pub use emit::{ConversionReport, Rate, emit, report_json};
pub use track::CameraTrack;
