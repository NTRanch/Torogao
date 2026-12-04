#![forbid(unsafe_code)]
//! `cinematic-segments` — mechanism only (Bloch law): the
//! `segment-manifest/1` document format and a deterministic,
//! generic multi-actor scene player / evaluator extending the
//! cinematic-core line (cinematic-shot/1 is one shot; this is
//! the missing segment-grammar tranche). No scene content, no
//! assets; fixtures are neutral mechanism fixtures.

pub mod canonical;
pub mod error;
pub mod model;
pub mod player;
pub mod validate;

pub use canonical::{canonical_bytes, canonical_hash, serialize_canonical, sha256_hex};
pub use error::{SegError, SegResult};
pub use model::freeze_document;
pub use player::{play, PlayInputs, Trace};
pub use validate::validate;
