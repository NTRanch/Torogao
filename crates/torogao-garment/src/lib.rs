//! torogao-garment — torogao's reader and binder for the
//! character garment/hair template formats
//! (`garment-template/1`, `hair-template/1`,
//! `body-parameters/1`).
//!
//! Garments, undergarments, and hair are recurring
//! character requirements; this crate holds them as
//! parametric pattern data — panels and hair geometry as
//! measurements relative to a body, never meshes — with a
//! pure deterministic binding to resolved measurements
//! and catalogue reading with freeze verification.
//! Materials and hair colour are style references into
//! `lumen-style-table/1` documents; templates carry no
//! colours of their own.
//!
//! The formats are a shared contract with lumen: the
//! shared-core implementation is the `lumen-garment`
//! crate, and this crate is torogao's own implementation
//! of the same documents (the estate dual-implementation
//! pattern). Equivalence is proven by
//! cross-implementation agreement checks on the seed
//! templates — the Lux catalogue in this crate resolves
//! byte-identically under both implementations. Neither
//! engine depends on the other; each bundles the format
//! on its own.
//!
//! Torogao's character template catalogues live in this
//! crate (`catalogue/`), because character content is
//! NTRanch-side: the format is shared mechanism, the cast
//! content is not.

#![forbid(unsafe_code)]

pub mod canonical;
pub mod pattern;
pub mod catalogue;
pub mod template;

pub use canonical::{sha256_hex, to_canonical_json};
pub use catalogue::{Catalogue, CatalogueEntry, Census};
pub use pattern::{
    BendCheck, GarmentClass, GarmentPatternSpec, GarmentPiece, PatternPanel, PieceDecision,
    SewnMesh, bend_at_joint, bend_check, sew_pair,
};
pub use template::{
    Body, GarmentError, GarmentResult, GarmentTemplate, HairTemplate, Measurement, Panel,
    Parameter, Provenance, PullResponse, Scale, Template, resolve,
};
