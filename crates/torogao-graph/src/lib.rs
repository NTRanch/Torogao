//! torogao-graph — Torogao's native node-graph
//! executor and model registry (ComfyUI independence
//! Phase A).
//!
//! The estate's generation graphs were authored against
//! ComfyUI's node surface; this crate executes those
//! same graph documents natively, on torogao-gen's SDXL
//! core, with every weight resolved through the
//! sha256-pinned model registry under `models/` — an
//! unregistered artefact does not load, and a graph
//! naming one does not run. The registry and the
//! executor are separate modules on purpose: the
//! registry is the identity layer (what exists, where it
//! lives, what its bytes hash to), the executor is the
//! semantics layer (what a graph means), and neither
//! improvises the other's job.

#![deny(unsafe_code)]
#![deny(missing_docs)]

pub mod corpus;
pub mod detail;
pub mod error;
pub mod exec;
pub mod facedet;
pub mod graph;
pub mod registry;

pub use detail::{CropPlan, FaceBox};
pub use error::{GraphError, Result};
pub use exec::{Executor, RunReport};
pub use facedet::FaceDetector;
pub use graph::Graph;
pub use registry::Registry;
