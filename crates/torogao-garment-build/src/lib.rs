//! torogao-garment-build — the G-W1 clothing-foundry builder.
//!
//! Consumes a `resolved-garment/1` document (never a raw
//! template), a `body-parameters/1` document, a body surface
//! GLB, and an optional `garment-anchors/1` adapter document;
//! produces a fitted skinned garment GLB, a `garment-draft/1`
//! drafting document, and a `garment-fit-report/1`.
//! Pipeline: DRAFT → LOFT → TRANSFER → CENSUS → REPORT
//! (design §2). Any refusal aborts with no partial GLB.
//!
//! Dual usability (estate doctrine): the `garment-build` CLI
//! and this typed API are the code surface; the Blender
//! driver (`tools/blender/garment_fit.py`) building the
//! identical loft from the same `garment-draft/1` is the hand
//! surface, with parity measured as fit-report agreement.

pub mod body;
pub mod build;
pub mod canonical;
pub mod draft;
pub mod error;
pub mod inputs;
pub mod scaffold;

pub use error::{GwbError, GwbResult};
