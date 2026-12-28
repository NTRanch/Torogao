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
//! and this typed API are the code surface. The `loft`
//! subcommand (module `handloft`) is the native replacement
//! for the retired Blender hand driver
//! (`tools/blender/garment_fit.py`, class-5 bench
//! replacement, 2026-12-28): it builds the identical simple
//! loft from the same `garment-draft/1`, with parity
//! measured as hand-measure agreement against the Blender
//! oracle's recorded outputs.

pub mod body;
pub mod build;
pub mod canonical;
pub mod draft;
pub mod handloft;
pub mod error;
pub mod inputs;
pub mod scaffold;

pub use error::{GwbError, GwbResult};
