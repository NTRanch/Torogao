//! torogao-meshfit — the image/video → animatable-mesh
//! conversion middle (PIPELINE-DESIGN, 2026-11-29).
//!
//! The estate had the two ends of this pipeline — generation
//! (TRELLIS.2) and the destination (canonical base, A10.1/A10.2
//! gates, the torogao rig stack) — and not the middle. This
//! crate is the middle, in six stages:
//!
//! - **S0** intake & freeze ([`census`]): fail-closed GLB
//!   census; the frozen input is the run's named identity.
//! - **S1** topology disposition ([`disposition`]): per-part
//!   conform / repair-and-keep / reject; a silent whole-mesh
//!   keep is refused by construction. Conform *execution* is
//!   this crate's ([`conform`]); the S1 shrinkwrap stage route
//!   is native too ([`stages::conform_shrinkwrap`]).
//! - **S1 segmentation** ([`segmentation`]): classical
//!   Shape Diameter Function part segmentation emitting
//!   `partmap/1` part maps — boundary-respecting parts plus
//!   per-part thickness evidence (mean SDF) for the S1
//!   disposition; agglomerative merging only (the graph-cut
//!   refinement pass is a named, unimplemented follow-on;
//!   see the module docs for the known-limit numbers).
//! - **Semantic selectors** ([`selector`]): named /
//!   directional / rim / extremal selectors as pure functions
//!   over mesh geometry and topology, with a parsed string
//!   form — mesh operations address elements by meaning, not
//!   by raw index.
//! - **S2** canonical skeleton fitting ([`skeleton`]): the
//!   65-joint Mixamo-compatible skeleton placed by hash-bound
//!   anchor sets, with per-bone residuals.
//! - **Anchor derivation** ([`anchors`]): the TG-4 cure —
//!   anchor sets are a crate product (centroid reproduction
//!   and the pivot method) with a derivation record, never
//!   a lane script's output.
//! - **Fitting review** ([`review`]): the hand surface over
//!   the S1/S2 inputs — a hash-bound fitting record whose
//!   adjustment log is a command stack, so a hand adjustment
//!   to a fit lands in the same record the code path produces
//!   instead of in Blender, outside it.
//! - **S3** weight transfer ([`transfer`]): from the canonical
//!   base through the Wrap W-5 hash-bound correspondence.
//! - **S4** morph carry-over ([`morphs`]): the 28 canonical
//!   expressions re-derived as shape keys — blend, don't swap.
//! - **Invariant certificates** ([`cert`]): every part may
//!   carry a `meshfit-cert/1` certificate — a geometry
//!   fingerprint plus manifold / self-intersection proofs
//!   verified at certification time, voided automatically by
//!   any edit — and the S5 battery judges certificate state
//!   (M0) instead of recomputing proofs unconditionally.
//! - **Construction ops** ([`ops`], [`csg`]): boolean
//!   union / cut / intersect, bevel, solidify (shell), and
//!   array over welded primitives, targeted with the
//!   semantic selector vocabulary ([`selector`]). Every
//!   op output carries a B1 certificate ([`cert`]) or the
//!   op refuses — a failed certificate is a failed op.
//! - **S5/S6** gate battery & gated export ([`gates`],
//!   [`pipeline`]): M1-C donor ceiling (pre-conform,
//!   mandatory — [`ceiling`]), M1-F identity fidelity,
//!   M2-Cov coverage / M2-Pose pose residual, M2-CAS
//!   comparison readout (report-only, [`cas_chamfer`]), M3
//!   deformation (Blender-stage), M4 export census, M5
//!   twin-run determinism. No gate, no ship.
//!
//! - **Unreal-bound export conventions** ([`uecheck`]): the
//!   deterministic checker for the conventions the estate's
//!   Unreal exports must satisfy (collision/socket naming and
//!   binding, ground-pivot, FBX axis frame and unit scale),
//!   derived from the GamePrep 3D demo files and the Unreal
//!   Exporter add-on (Owner rulings 2026-12-10).
//!
//! Front ends: [`generate`] (torogao-owned TRELLIS.2 native
//! runner, `trellis2-native/1`, per the Owner's 2026-11-29
//! ruling), [`frameselect`] (video route 1: frames as view
//! donors), [`photogrammetry`] (video route 2: Meshroom, rigid
//! subjects only).
//!
//! Recursive subdivision ([`recsubdiv`]): the deterministic
//! fractal-mesh generator re-authored from the run-2
//! `rec_subdivision` Geometry Nodes group - a bounded repeat
//! loop of random quad bisections under an explicit
//! depth/seed contract (same mesh + depth + seed, same
//! output), with the source's `iter_fact` stamp and output
//! merge.
//!
//! Quad retopo stage ([`quadretopo`]): the Charakuru G2
//! build-out — a quad-dominant remesh at a named character
//! face budget (~100k) over a generator-density donor,
//! chained after [`generate`]. It builds the whole-donor
//! occupancy field through the remesh stage's own field
//! construction and extracts surface nets in their native
//! quad form, reporting quad fraction, face count, and the
//! M1/M2 deviation figures against the donor.
//!
//! Guided retopo ([`retopo`]): the stroke-data patch-fill
//! stage — a `guided-retopo-strokes/1` document (surface
//! anchors, side chains, corner marks, pattern assignment)
//! fills to a welded all-quad mesh with patch-boundary UV
//! seams, fail-closed with named refusal codes. Only the
//! `grid` pattern is implemented; `triangle`/`strip` refuse
//! as specified-but-unimplemented.
//!
//! **UV unwrap** ([`unwrap`]): the OptCuts stage — a
//! vendored binary (`tools/optcuts`, MIT; Triangle excised and
//! replaced by the estate `meshfit-triangulate` crate, see
//! `tools/optcuts/PATCHES.md`) wrapped with the study stage's
//! validation refusals and per-component invocation.
//!
//! **Texture stage** ([`texture`]): the charakuru G1 stage,
//! chained after [`generate`] — real UVs (deterministic box
//! charts) and a texture baked from the part's locked design
//! views for position-only generated parts, with voxel-oriented
//! normals. The `meshfit-texture` bin is its hand surface.
//!
//! **Remesh stage** ([`remesh`]): the route-C surface-nets
//! remesher with the sheet-split — the donor's thick body is
//! remeshed to the finish bars while its sheet structures
//! (hair mass, sheet clothing) are carried through verbatim
//! as a separate class with preservation gates.
//!
//! **Mesh repair** ([`repair`]): the FillMesh operator set
//! (hole detection and fill, quad-notch repair, vertex
//! snapping) re-implemented as deterministic polygon-mesh
//! operations — the repair execution surface S1's
//! repair-and-keep disposition delegates to.
//!
//! Determinism contract: generator output is frozen and hashed
//! at S0; every step after the freeze is byte-reproducible,
//! and [`pipeline::twin_check`] is the standing proof.
//!
//! Intake law is lumen's Wrap contract (W-1…W-10) unmodified:
//! named interchange switches, numeric pre-alignment, named
//! sets only, geometry-hash-bound correspondence (W-5),
//! correction layers as shape keys (W-8), blend-don't-swap
//! (W-10).

#![forbid(unsafe_code)]

pub mod anchors;
pub mod battery;
pub mod stages;
pub mod cas_chamfer;
pub mod ceiling;
pub mod census;
pub mod cert;
pub mod conform;
pub mod csg;
pub mod density;
pub mod disposition;
pub mod error;
pub mod export_contract;
pub mod facestate;
pub mod frameselect;
pub mod gates;
pub mod generate;
pub mod genstudio;
pub mod geom;
pub mod glb;
pub mod glb_build;
pub mod hash;
pub mod lod;
pub mod lsystem;
pub mod measure;
pub mod morphs;
pub mod ops;
pub mod photogrammetry;
pub mod pipeline;
pub mod proc;
pub mod quadretopo;
pub mod recsubdiv;
pub mod reffit;
pub mod refine;
pub mod regions;
pub mod register;
pub mod remesh;
pub mod repair;
pub mod retopo;
pub mod review;
pub mod segmentation;
pub mod selector;
pub mod separate;
pub mod skeleton;
pub mod spatial;
pub mod surface;
pub mod targetset;
pub mod test_fixtures;
pub mod texture;
pub mod transfer;
pub mod uecheck;
pub mod unwrap;
