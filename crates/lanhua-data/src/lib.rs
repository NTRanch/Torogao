//! Lanhua (藍華絢濫) clean-room data layer.
//!
//! This crate owns the corpus model and the packed bundle format
//! for the lanhua-xuanlan reimplementation in torogao:
//!
//! - [`model`] — the canonical types, mirroring wolfparse's
//!   parsed output field-for-field (the converter proves the
//!   mirror lossless over the whole corpus before writing).
//! - [`bundle`] — the deterministic `LHUA` bundle container:
//!   sectioned, SHA-256-verified, no timestamps, same corpus in
//!   -> same bytes out.
//! - [`text`] — the quad-lingual `Text/` corpus model, lossless
//!   by construction (parse -> render is byte-identical).
//! - [`lang`] — source-language classification for the embedded
//!   string table (B4), with the evidence for each call recorded
//!   beside it.
//! - [`validate`] — agreement checks between the decoded bundle,
//!   the embedded command/database dictionaries, and the META
//!   census.
//!
//! The converter (`lanhua-convert`) reads wolfparse's JSON; the
//! runtime never does. Everything here is bounded, checked, and
//! panic-free on untrusted input.

#![forbid(unsafe_code)]

pub mod bundle;
pub mod codec;
pub mod dict;
pub mod error;
pub mod lang;
pub mod model;
pub mod text;
pub mod validate;

pub use bundle::{FORMAT_VERSION, GameData, GameSection, MapTreeSection};
pub use error::{DataError, DataResult};
pub use model::DB_ORDER;
pub use validate::ValidationReport;
