//! Torogao prop system, tranche G-P1: prop formats, resolve,
//! and scene citizens (design of record:
//! `prop-system-design-20261201/DESIGN.md`, G-P0).
//!
//! One prop format with weapons as its first class:
//! `prop-record/1` (a named prop) and `prop-template/1` (a
//! parameterised template) — field-strict canonical JSON,
//! freeze-hash identity, an epistemic class on every value.
//! On top of the formats: a validator with typed `PRP-*`
//! refusals; pure `resolve()` binding templates against
//! `body-parameters/1` and records' grips against puppet
//! `GripAnchorL` / `GripAnchorR` anchors; scene citizens with
//! `sway`-channel evaluation on a deterministic frame clock;
//! the interim prop catalogue in boudoir's enrolment shape;
//! and the level-record prop home (registry `torogao-prop`)
//! implementing the landed founding rule — a placed prop id
//! resolves and freeze-matches, or the level load refuses by
//! name.
//!
//! The mechanism is SFW and lumen-consumable in shape
//! (independence rule: duplicated implementations, hash-pinned
//! agreement, never a shared runtime crate). G-P1 evaluates
//! sway only; `driven` / `constraint` / `deform` evaluation is
//! G-P2, the foundry is G-P3. MoonDeep weapon mechanics are
//! excluded by Owner ruling (D10) — nothing here is a combat
//! system.

#![forbid(unsafe_code)]

pub mod canon;
pub mod catalogue;
pub mod level;
pub mod refusal;
pub mod resolve;
pub mod scene;
pub mod sheet;
pub mod validate;

pub use refusal::{R, Refusal};
