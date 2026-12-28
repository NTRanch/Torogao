//! extraction-to-build-spec/1 toolchain (tools/build-spec), in Rust.
//!
//! Three tools, formerly the Python scripts in tools/build-spec/src/:
//! - `convert` — census JSON -> build-spec instance
//!   (binary: `build-spec-convert`)
//! - `measure_glb` — GLB bindpose proportion measurement + build-spec
//!   instance (binary: `build-spec-measure-glb`)
//! - `verify` — build-spec / part-spec verifier with planted-control
//!   selftests (binary: `build-spec-verify`)
//!
//! Deterministic: same input bytes in, byte-identical bytes out. The
//! `pyjson` module reproduces the Python originals' JSON canonical
//! form, float spelling and rounding, because the spec hash binding
//! and the differential gate are defined over those bytes.

pub mod common;
pub mod convert;
pub mod measure_glb;
pub mod pyjson;
pub mod verify;
