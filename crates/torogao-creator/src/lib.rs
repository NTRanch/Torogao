//! Torogao character creator — the `torogao-creator/1`
//! profile over `torogao-character/1` (DESIGN 2026-11-28).
//!
//! A character is a text record. Every part is a named
//! catalogue entry plus bounded parameters, with a default
//! for every field ([`catalogue`]); the fill layers the
//! catalogue onto the record ([`profile`]) with total
//! defaults and refuse-don't-clamp validation; every
//! medium is a deterministic emitter from the filled
//! record ([`sprite`] is E3; E1's bake and E2's emitter
//! are tools over the same record, in `tools/`). No
//! emitter calls a diffusion model, a GPU, or the network.
//!
//! The garment library is catalogue data with per-medium
//! coverage and the relief-vs-surface classification
//! ([`garments`]).
//!
//! Strand physics is declared per strand — geometry,
//! geometry-capped travel, period, pins — and compiled to
//! INP `SimplePhysics` constants ([`strand_physics`]),
//! with periods seedable from measured feature timers.

#![forbid(unsafe_code)]

pub mod catalogue;
pub mod garments;
pub mod live2d;
pub mod profile;
pub mod sprite;
pub mod strand_physics;

pub use profile::fill_profile;
