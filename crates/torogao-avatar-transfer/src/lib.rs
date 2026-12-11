//! torogao-avatar-transfer: migrate a configured avatar onto a
//! different base model.
//!
//! The crate implements the portable core of an avatar data
//! transfer tool over a plain-data scene model (`avatar-transfer/1`):
//!
//! - [`matching`]: transform-path maps of both hierarchies, exact
//!   path matching with a unique-name fallback, adding missing
//!   objects, and removing extra objects with rig transforms (and
//!   their ancestors) protected from deletion.
//! - [`components`]: per-node component copy — values pasted onto
//!   same-type components with the target's own geometry bindings
//!   (mesh, root bone, bones, materials, blendshape weights)
//!   preserved; new components pasted in except avatar-geometry
//!   components, which are filtered by whether they reference the
//!   source model's meshes; blendshape weights copied by name;
//!   missing-script components removed or counted; copied
//!   components' object references remapped into the target
//!   hierarchy.
//! - [`animation`]: animator controllers and clips referenced by
//!   copied components are cloned and their curve-binding paths
//!   rewritten from source paths to target paths.
//! - [`humanoid`]: Humanoid rig autofix — rebuild a valid bone
//!   mapping for the target skeleton by scoring the source mapping
//!   (normalized-name equality 100, containment 50, otherwise 1),
//!   highest score first, each target bone claimed once; plus the
//!   armature file-scale (convert-units) autofix.
//! - [`transfer`]: the pipeline that runs the stages in order and
//!   returns a [`TransferReport`].
//!
//! Placement: a standalone crate in the Torogao set, on the
//! `torogao-vrm` precedent — the mechanism operates on a
//! Unity-shaped scene graph (nodes, components, animator assets)
//! that no existing crate models, and it depends on nothing outside
//! `std`, so each consumer can bundle it independently. Meshes,
//! controllers and clips live in a shared [`AssetLibrary`] (the
//! project asset universe), while scenes own only their node trees.
//!
//! Determinism (D-1397): every map that influences output is a
//! `BTreeMap` or an insertion-ordered vector, all iteration orders
//! are stated in the module docs, and [`Scene::to_canonical`]
//! serializes a scene plus the asset library in a fixed text form —
//! two runs of the same transfer over the same inputs produce
//! byte-identical canonical output.
//!
//! Provenance: this is an estate-original implementation written
//! from a behavioural specification of the mechanism (recovered by
//! static decompilation census of a purchased tool, held as a study
//! artefact). No third-party code text is reproduced, and the
//! vendor's trial/licensing machinery is deliberately absent: it is
//! not part of the mechanism and is never referenced here.

#![forbid(unsafe_code)]

pub mod animation;
pub mod components;
pub mod error;
pub mod humanoid;
pub mod matching;
pub mod model;
pub mod transfer;

pub use error::TransferError;
pub use model::{AssetLibrary, Scene};
pub use transfer::{TransferOptions, TransferReport, apply_transfer};
