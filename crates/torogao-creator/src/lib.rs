//! Torogao character creator — the `torogao-creator/1`
//! profile over `torogao-character/1` (DESIGN 2026-11-28).
//!
//! A character is a text record. Every part is a named
//! catalogue entry plus bounded parameters, with a default
//! for every field ([`catalogue`]); the fill layers the
//! catalogue onto the record ([`profile`]) with total
//! defaults and refuse-don't-clamp validation; every
//! medium is a deterministic emitter from the filled
//! record (E3 lands as the `sprite` module in tranche
//! T4; E1's bake and E2's emitter are tools over the same
//! record, in `tools/`). No
//! emitter calls a diffusion model, a GPU, or the network.
//!
//! The garment library is catalogue data with per-medium
//! coverage and the relief-vs-surface classification
//! ([`garments`]).

#![forbid(unsafe_code)]

pub mod catalogue;
pub mod garments;
pub mod profile;

pub use profile::fill_profile;
