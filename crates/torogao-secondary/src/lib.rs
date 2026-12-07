//! torogao-secondary — secondary-bone + spring authoring
//! (GAP-15, tranche T11 of the Character Capability Build-Out
//! programme; Solenne G4 trial).
//!
//! The estate's 54-joint rigs carry no hair/cloth secondary bones
//! and no spring setup of record. This crate is the authoring
//! route: it censuses a plan's regions on the source geometry,
//! derives secondary chains from that geometry (bone positions
//! are segment centroids; spring parameters come from the
//! pendulum derivation over segment lengths — R-6 derive+probe,
//! never hand-tuned numbers without the derivation recorded),
//! appends the bones to a *candidate* GLB (the rig of record is
//! never modified), reweights by one stated deterministic rule,
//! and emits the GAP-05 `torogao-secondary-motion/1` sidecar
//! through the landed torogao-format validator.
//!
//! Append-only law: the candidate's original joints are identical
//! in name, order and bind data; original BIN bytes are an exact
//! prefix of the candidate's; outside the declared regions every
//! weight slot is bit-unchanged; inside a region only the host
//! (dominant) slot changes, by exactly the rule's amount.
//! Parent law: a chain's parent must be in its region's allowed
//! set *and* its derived first bone must lie within
//! [`plan::PARENT_PROXIMITY_MAX_MM`] of the parent joint — a
//! chain parented to a wrong joint is refused by the route
//! itself (gate 6).
//!
//! Mechanism only, SFW. No look claims: geometry/format gates
//! only; the Owner's eye is the visual gate.

#![forbid(unsafe_code)]

pub mod author;
pub mod error;
pub mod glb;
pub mod math;
pub mod plan;
pub mod probe;
pub mod verify;
