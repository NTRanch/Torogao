//! # blosm — estate-native real-world level geometry
//!
//! A clean-room Rust re-authoring of the three mechanisms recorded
//! in `BLOSM-READ.md` (the source-level read of Blosm 2.9.0,
//! prochitecture, GPL-3.0-or-later): OSM way/relation → geometry,
//! SRTM terrain heightfield import, and 3D Tiles traversal +
//! placement. Mechanisms and facts transferred; no Python code was
//! copied. This crate's own licence is GPL-3.0-or-later, matching
//! the read's provenance discipline.
//!
//! **Purpose (Owner steering, 2026-12-09 07:10 PT):** a native
//! capability of the estate's game-making/animation tooling — real-
//! world terrain, city massing, and ways as level-construction
//! input for lumen/torogao/meister surfaces. The primary output is
//! the estate's own level data: an `env-set/1`-shaped set package
//! ([`set_package`]) that `level-record/1` records compose under
//! the set anchor profile. The Blender adapter ([`blender`]) is a
//! first-class import/export target at equal rank behind the sink
//! boundary (Owner steering 2, 2026-12-09 07:12 PT) — assets move
//! between the estate tooling and Blender through it — but no
//! design decision is shaped by Blender's needs at the expense of
//! the estate-native shape; where the two conflict, the estate
//! shape wins and the adapter absorbs the conversion.
//!
//! Module map (the read's §7.1 port modules):
//!
//! - [`osm_record`] + [`pbf`] — `osm-record`: XML/PBF readers, one
//!   record stream, snapshot ordering.
//! - [`osm_model`] — `osm-model`: records, way validity, spherical
//!   Transverse Mercator, multipolygon stitching.
//! - [`osm_select`] — `osm-select`: bounds selection semantics.
//! - [`osm_dispatch`] — `osm-dispatch`: the tag-condition table.
//! - [`osm_geometry`] — `osm-geometry`: geometry facts, the height
//!   chain, roof dispatch, building solids.
//! - [`terrain_grid`] — `terrain-grid`: SRTM grid construction.
//! - [`tiles_core`] — `tiles-core`: ECEF frame, BV tests, traversal.
//! - [`tiles_place`] — `tiles-place`: placement math.
//! - [`set_package`] — the estate-native output model + sink trait.
//! - [`blender`] — the Blender adapter (import + export).
//! - [`pipeline`] — records → package composition.
//!
//! Non-inheritance (of record): no unverified-TLS download path
//! exists in this crate — the core contains no network code at all;
//! the vendored pygeos/bpypolyskel trees are not ported (dead
//! weight, §7.2); the provably incomplete box-overlap test is kept
//! as the parity test of record with the correct SAT test beside
//! it as the named better-than-parity allowance.

#![forbid(unsafe_code)]

pub mod blender;
pub mod hash;
pub mod json;
pub mod math;
pub mod osm_dispatch;
pub mod osm_geometry;
pub mod osm_model;
pub mod osm_record;
pub mod osm_select;
pub mod pbf;
pub mod pipeline;
pub mod set_package;
pub mod terrain_grid;
pub mod tiles_core;
pub mod tiles_place;
