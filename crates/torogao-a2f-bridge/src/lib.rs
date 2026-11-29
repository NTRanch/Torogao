//! torogao-a2f-bridge: the editor-neutral half of the
//! Audio2Face-3D bridge.
//!
//! NVIDIA Audio2Face-3D (SDK MIT; models under the NVIDIA Open
//! Model License — see this crate's NOTICE.md) is a neural
//! proposer: it analyses a sentence WAV and emits per-frame facial
//! weights. Under estate doctrine nothing neural ships. This crate
//! is the deterministic half of the pair, in the shape of
//! torogao-viseme: it converts SDK output into a frozen
//! `torogao-facecurves/1` document (FORMAT.md), and the editors
//! (Blender first; Unreal and Unity adapters beside it) bake that
//! document — and only that document — onto a rig.
//!
//! Same input bytes in, byte-identical document out: channels are
//! sorted, no clocks are embedded, and the test suite proves the
//! double-run hash. Channel discipline is the crate's law: a
//! channel is mapped through the registry/alias table, renamed
//! with the rename on record, or reported unmapped — never
//! silently dropped (see `import`).
//!
//! Audio is handled as files, never played (the audio silence
//! rule). This crate synthesises no speech and runs no model; the
//! SDK run happens upstream, at authoring time.

#![forbid(unsafe_code)]

pub mod census;
pub mod curves;
pub mod error;
pub mod fixture;
pub mod import;

pub use census::{CensusReport, census};
pub use curves::{Channel, ChannelKind, CurveSet, FORMAT_ID, Provenance};
pub use error::BridgeError;
pub use import::{ImportReport, import_a2f_json};
