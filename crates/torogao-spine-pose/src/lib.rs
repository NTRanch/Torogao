//! Spine estate-model pose consumer: the shared-core Spine
//! runtime mechanism, bundled into this engine.
//!
//! Provenance: `model.rs`, `pose.rs`, and `read_json.rs` are
//! bundled copies of the estate-authored mechanism from the
//! `spine-transcode` crate of record (clean-room; semantics from
//! Esoteric's published format documentation, verified against
//! corpus data by that crate's verdict record). The copies in
//! the torogao and lumen trees are kept byte-identical apart
//! from this crate header — the bundled-copy pattern (combat-data
//! precedent) that lets each engine bundle the shared core and
//! stay usable alone (independence ruling, 2026-12-01).
//!
//! What this consumer does: parse a Spine JSON export into the
//! estate model (`SkeletonData`) with [`read_json::read_json`],
//! or a Spine 4.2 binary (`.skel`) export with
//! [`read_binary::read_binary`], then evaluate an animation at a time with
//! [`pose::Evaluator::evaluate`], producing per-bone world
//! transforms. Known limits, inherited from the mechanism's own
//! loss ledger: physics is carried in the model; since B2
//! (2026-12-27) the evaluator applies it deterministically via
//! [`pose::Evaluator::evaluate_physics`] (fixed-step replay from
//! t=0), while [`pose::Evaluator::evaluate`] remains the
//! carried-only baseline. The bake still refuses physics by
//! name (bake-time sim lives in the transcoder). Path
//! constraints ARE applied (consumer-coverage
//! flagship slice 2, 2026-12-08).
//!
//! Commissioned by the consumer-coverage programme
//! (2026-12-08): before this crate, the Spine estate model had
//! no consumer in either engine.

pub mod model;
pub mod pose;
pub mod read_binary;
pub mod read_json;

pub use model::SkeletonData;
pub use pose::{Evaluator, PoseFrame};
pub use read_binary::{read_binary, read_binary_counted, BinaryCarriage};
pub use read_json::read_json;
