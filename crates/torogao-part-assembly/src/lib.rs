//! torogao-part-assembly — the separable-part assembly builder
//! (commission C7 of the extraction→creation adaptation,
//! 2026-12-06; home ruled torogao-land, Owner item T7).
//!
//! The estate's parts doctrine: a character is authored as
//! **separable pieces assembled into a whole** — every piece
//! with a named pivot or seam, a draw order among its
//! neighbours, palette/material anchors, and a proportion
//! reference. C6 built the spec shapes that carry those
//! fields; this crate is the builder that consumes them:
//!
//! - [`leg3d`] — `extraction-to-build-spec/1` (3D: parts bound
//!   to skeleton anchors, stations cross-checked against the
//!   anchor set they were measured from).
//! - [`leg2d`] — `cubism-creation-handoff/1` (Live2D-class:
//!   parts → drawables → deformers, render order cross-checked
//!   against the moc3 draw-order table).
//! - [`legflat`] — `part-spec/1` (flat 2D: pivots, palette
//!   subsets, declared total draw order).
//! - [`legpixel`] — the C9 pixel manifest shape of
//!   `part-spec/1` (grid parts with pixels: composite assembly
//!   + seam continuity + manifest round-trip).
//! - [`cutspec`] — `part-cut-spec/1` (raster cutting:
//!   declarative vector paths cut a source image into
//!   nested parts, the holes completed by the named
//!   [`complete`] modes, the whole judged by the
//!   [`recompose`] gate — partition exactness plus a
//!   bounded completion perturbation).
//!
//! Every leg runs the **dual gates**: per-part gates (pivot
//! resolves and is placed, palette anchors exact, the part is
//! drawn complete under its overlaps) and whole-assembly
//! gates (draw order total and in agreement with the source's
//! own order evidence, seam continuity, silhouette /
//! proportion reconciliation). An assembly that passes per
//! part but fails whole is a FAIL, reported as such.
//!
//! Determinism contract: the assembly document is canonical
//! JSON (sorted keys, compact separators) with a W-5-style
//! self-hash; the same spec assembles to the same bytes on
//! every run — the twin-run test in this crate is the standing
//! proof.
//!
//! Dual usability: the CLI (`part-assembly`) drives the
//! builder to surgical precision from code; by hand, the spec
//! documents themselves are the surface — a human authors or
//! edits the JSON, runs `verify`, reads the gate report, and
//! runs `assemble` / `show`. No hidden state either way; see
//! this crate's README.

#![forbid(unsafe_code)]

pub mod assemble;
pub mod common;
pub mod complete;
pub mod cutpath;
pub mod cutspec;
pub mod gates;
pub mod leg2d;
pub mod leg3d;
pub mod legflat;
pub mod legpixel;
pub mod raster;
pub mod recompose;
