//! torogao-bustphys — deterministic reduced-order (Tier R) breast
//! physics plus the Owner-named stimulation feature layer, driven by a
//! frozen `bustphys/1` spec (SHA-256 freeze hash, closed key set).
//!
//! Clean-room build from the evolved-bra census (hatch
//! `~/workspace/evolved-bra-re-20261229/CENSUS.md` + `DESIGN.md`): the
//! mechanism and published parameter values of the MIT-licensed source
//! are carried in reduced form; no third-party code is transplanted.
//! The feature layer (milking, areola stimulation/arousal, breast-based
//! orgasm) is new design work — it does not exist in the source.
//!
//! NTRanch side only (Bloch law): this crate lives in the torogao tree
//! and surfaces through ardor; no SFW counterpart exists by design.

pub mod drive;
pub mod features;
pub mod lattice;
pub mod materials;
pub mod paired;
pub mod reactions;
pub mod sim;
pub mod spec;

pub use features::SimEvent;
pub use sim::{BreastSummary, DropSummary, RunRecord, Sim, SimState};
pub use spec::{Class, Param, Spec, freeze_hash, parse_spec};
