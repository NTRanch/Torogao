//! torogao-l2d-intake — the intake side of Torogao's Live2D-class
//! puppet pipeline.
//!
//! Two mechanisms, adapted clean-room from the image-to-Live2D
//! evaluation (estate record `image-to-live2d-eval-20261215`, Owner
//! ruling 2026-12-15 accepting the stochastic legs as candidate-stage
//! routes under generator discipline):
//!
//! - **The intake-suitability checklist** ([`checklist`]): the
//!   evaluation's M1 intake checklist — full body, both eyes open,
//!   plain background, arms lowered — as a scored, deterministic
//!   gate with named failures. An illustration that fails is not
//!   rejected from the pipeline; it is routed to the redraw leg.
//! - **The generative candidate routes** ([`generate`],
//!   [`candidates`]): an A-pose redraw (M1) and a wide-surface
//!   completion (M4b), driven through the estate's local generation
//!   route of record. Every output is filed as construction-class
//!   candidate material beside the hash-pinned keeper anchor.
//!   Candidates never replace the anchor; canon changes only
//!   through the Owner's keeper verdict (identity lock Step 0).
//!
//! The checklist is classical image measurement, fully local and
//! deterministic. Generation is the only leg that leaves this
//! crate, and it leaves only through the [`generate::CandidateGenerator`]
//! interface to the estate's own local route — never to a hosted
//! API (estate no-spend rule: a paid-only capability does not count
//! as had).

#![forbid(unsafe_code)]

pub mod candidates;
pub mod checklist;
pub mod generate;
pub mod image;

pub use candidates::{CandidateRecord, CandidateRoute, StoreError, file_candidate};
pub use checklist::{ChecklistReport, evaluate_checklist};
pub use generate::{CandidateGenerator, GenError, QwenEditRoute};
pub use image::{ImageError, RgbaImage};
