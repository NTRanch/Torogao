#![forbid(unsafe_code)]
//! torogao-expression — facial-expression authoring mechanisms,
//! re-authored estate-side in Rust from the behavioural spec of the
//! Dayzuke Facial Expression Creator, as settled by the decompile
//! census of record (RUN2-DAYZUKE-DECOMPILE-CENSUS-20261210.md).
//!
//! The census refuted the premise the item was first rejected on —
//! the shipped DLLs are managed .NET assemblies that decompile to
//! complete, readable C# — and the Owner re-ruled the item ADAPT
//! from that decompiled spec (Matt, 2026-12-10). This crate is an
//! original implementation of the portable mechanisms; no vendor
//! code is transcribed, and the vendor's TrialManager licensing
//! machinery appears nowhere in the spec or here.
//!
//! The three mechanisms:
//!
//! - [`thumbnail`] — blendshape thumbnail masks: per-vertex weights,
//!   a barycentric rasterizer, the affected viewport rect, the
//!   shading factor, and the disk-cache key.
//! - [`matrix`] — the 8x8 gesture matrix: import from an existing
//!   controller, mirror autofix, and generation of a fresh layer.
//! - [`menu`] and [`locks`] — expression-menu capacity with its
//!   overflow law, and the bool / int expression locks.
//!
//! All three operate over the [`model`] types — the
//! `torogao-expression/1` data model generated as part of this
//! build, there being no estate controller-graph representation
//! before it. Evaluation is deterministic: equal inputs serialize
//! byte-identically (D-1397).

pub mod error;
pub mod locks;
pub mod matrix;
pub mod menu;
pub mod model;
pub mod thumbnail;

pub use error::{ExpressionError, Result};
pub use matrix::GestureMatrix;
pub use model::{
    AnimationClip, BlendChild, BlendTree, BlendTreeKind, Condition, ConditionMode, Control,
    ControlKind, Controller, Layer, MODEL_FORMAT, Menu, Motion, Parameter, ParameterKind, State,
    StateMachine, Transition,
};
