//! torogao-avatar-transfer: avatar-to-avatar transfer for
//! Torogao, implemented in-tree.
//!
//! # Shape (engine-separation doctrine, Owner 2026-12-19)
//!
//! Torogao gets its own implementation of the avatar transfer
//! capability inside its own tree — no dependency on any
//! cross-org shared core. The transfer model and pipeline
//! (`model`, `matching`, `transfer`, `humanoid`) implement the
//! recovered specification (SPEC.md in the programme record
//! `dayzuke-dat-adapt-20261219`): hierarchy matching by path
//! with a unique-name fallback, structural reconciliation with
//! rig protection, transform / active-state / component
//! transfer with target-binding preservation, renderer and
//! blendshape transfer by name, reference remapping, animation
//! controller/clip cloning with binding-path remapping, and a
//! humanoid rig autofix driven by the recovered 100/50/1
//! name-scoring ladder. The GLB binding (`import`, `export`,
//! `autofix`) connects that model to Torogao's avatar surface.
//!
//! # Fit
//!
//! Torogao holds its 3D avatars as GLB/glTF 2.0 — the surface
//! `torogao-vrm` parses, censuses, and writes (VRM 1.0 is a
//! glTF extension family, and Torogao publishes its cast as
//! VRM). glTF carries every concept the transfer model operates
//! on:
//!
//! - **Nodes**: the glTF scene graph — named nodes in a tree,
//!   each with a local translation/rotation/scale. Core paths
//!   are the name-joined paths of this tree.
//! - **Components**: a glTF node decomposes into the model's
//!   component kinds — a node with a mesh yields a `MeshFilter`
//!   plus a `MeshRenderer`, or a `SkinnedMeshRenderer` when the
//!   node also carries a skin. Non-structural components (the
//!   host's own component classes) ride in the node's `extras`
//!   under the `torogao_avatar_transfer` key, as `Generic`
//!   components.
//! - **Renderers / blendshapes**: mesh morph targets are named
//!   in `meshes[].extras.targetNames`; a node's `weights` are
//!   the renderer's blendshape weights, aligned to those
//!   names — the name-based weight copy applies directly.
//! - **Bindings**: a skin's `joints` are the renderer's bone
//!   list and its `skeleton` the root bone — the values the
//!   component copy preserves on the target and whose nodes
//!   form the rig-protected set for extra-node removal.
//! - **Controllers**: glTF has no state machines. The binding
//!   presents a file's `animations` as one flat controller
//!   (one layer, one state per animation, each state's motion
//!   the animation as a clip whose bindings are node paths),
//!   worn by an `Animator` component on the root. Controller
//!   adaptation then clones and path-remaps those clips; the
//!   exporter writes the clones back as glTF animations.
//! - **Humanoid mapping**: `VRMC_vrm.humanoid.humanBones` is
//!   the source mapping; the target's automatic mapping is
//!   derived from the `torogao-vrm` bone crosswalk (VRM name ↔
//!   torogao-humanoid/1 name) resolved against target node
//!   names. See [`autofix::autofix_humanoid`].
//!
//! # Binding rules and residuals
//!
//! - **Mesh origin**: a mesh defined in an avatar's own file
//!   is that avatar's base asset, so every imported mesh is
//!   `MeshOrigin::SourceBase`. Under SPEC §6 a geometry
//!   component is then never *created* on a created node —
//!   the source base's geometry stays in the source file, and
//!   the exporter never has to merge binary geometry across
//!   files.
//! - **Materials** are shared across the pair by *name*: the
//!   import registers both files' materials in one name-keyed
//!   table, so the material copy moves name identities; the
//!   exporter resolves each name back to the target file's
//!   index, appending a clone of the material JSON when the
//!   target file lacks the name. (glTF material data is pure
//!   JSON, so this merge is exact.)
//! - **Clip payloads are opaque**: sampler/accessor data stays
//!   in the file that owns the animation. A clip in the model
//!   carries its bindings (node path + channel path); the
//!   exporter clones the owning file's animation JSON and
//!   re-points each channel at the node the (possibly
//!   remapped) binding path names in the output tree.
//! - **Active state**: glTF nodes have no active flag;
//!   imported nodes are active and the flag is not written
//!   back.
//! - **Cameras and lights** on nodes are not modelled as
//!   components; their JSON passes through untouched on nodes
//!   that survive the transfer.
//! - A scene with several roots is imported under a synthetic
//!   root node; on export the synthetic root is unwrapped back
//!   into scene roots (its own transform is dropped — the
//!   single-root form, which VRM avatars use, is exact).

#![forbid(unsafe_code)]

pub mod autofix;
pub mod export;
pub mod humanoid;
pub mod import;
pub mod matching;
pub mod model;
pub mod transfer;

pub use humanoid::{
    AutofixResult, HumanEntry, ScaleDiagnosis, armature_scale_diagnosis, build_valid_human_mapping,
    find_armature, mapping_score, normalize_bone_name,
};
pub use matching::{Matches, build_matches};
pub use model::{
    Assets, Avatar, Binding, Binding as ClipBinding, Clip, CompKind, Component, Controller,
    FieldValue, Layer, Mesh, MeshOrigin, Motion, Node, Ref, State, StateMachine,
};
pub use transfer::{Options, TransferReport, transfer};

pub use autofix::autofix_humanoid;
pub use export::export_target;
pub use import::{GlbBinding, ImportedPair, import_pair};
pub use torogao_vrm::glb::GlbFile;

use std::fmt;

/// Run the whole pipeline over a GLB pair: import both files
/// into the transfer model, transfer source → target, and
/// export the target back to GLB. Returns the exported GLB
/// plus the transferred target avatar, the shared asset table,
/// and the transfer report, so callers can inspect every stage.
pub fn transfer_glb(
    source: &GlbFile,
    target: &GlbFile,
    options: &Options,
) -> Result<(GlbFile, Avatar, Assets, TransferReport), AdapterError> {
    let mut pair = import_pair(source, target)?;
    let report = transfer(&pair.source, &mut pair.target, &mut pair.assets, options);
    let out = export_target(source, target, &pair.target, &pair.assets, &pair.binding)?;
    Ok((out, pair.target, pair.assets, report))
}

/// Everything that can go wrong binding glTF to the transfer
/// model. Each variant names the structure that failed to bind.
#[derive(Debug)]
pub enum AdapterError {
    /// The glTF document has no scene, or the scene names no
    /// root nodes: there is no avatar tree to import.
    MissingScene,
    /// A structural index (node, mesh, skin, material) points
    /// outside its array.
    IndexOutOfRange {
        /// Which array: "nodes", "meshes", "skins", ...
        array: &'static str,
        /// The offending index.
        index: usize,
    },
    /// An extras-carried reference names a node path that does
    /// not exist in its own avatar.
    UnresolvableRef {
        /// The path that did not resolve.
        path: String,
    },
    /// A component on an exported node binds a mesh that lives
    /// in the other file. Unreachable under the binding rules
    /// (SPEC §6 never creates such a component); an error, not
    /// a silent drop, if a caller hand-builds the model.
    CrossFileMesh {
        /// Path of the node carrying the component.
        node_path: String,
    },
    /// A skin joint's node was deleted by the transfer. The
    /// pipeline's rig protection keeps every joint of the
    /// target's own skins alive, so this means the model was
    /// edited outside the pipeline.
    DeletedSkinJoint {
        /// The skin's index in the target file.
        skin: usize,
        /// The glTF node index of the deleted joint.
        node: usize,
    },
    /// An adapted clip's binding path names no node in the
    /// output tree.
    UnresolvableAnimPath {
        /// The clip's name.
        clip: String,
        /// The binding path that did not resolve.
        path: String,
    },
    /// The underlying GLB reader/writer refused the document.
    Vrm(torogao_vrm::VrmError),
}

impl fmt::Display for AdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdapterError::MissingScene => {
                write!(f, "glTF document has no scene roots to import")
            }
            AdapterError::IndexOutOfRange { array, index } => {
                write!(f, "glTF {array} index {index} is out of range")
            }
            AdapterError::UnresolvableRef { path } => {
                write!(f, "extras reference names unknown node path {path:?}")
            }
            AdapterError::CrossFileMesh { node_path } => {
                write!(
                    f,
                    "node {node_path:?} binds a mesh from the other file; \
                     cross-file geometry is outside the binding"
                )
            }
            AdapterError::DeletedSkinJoint { skin, node } => {
                write!(f, "skin {skin} joint node {node} was deleted")
            }
            AdapterError::UnresolvableAnimPath { clip, path } => {
                write!(
                    f,
                    "clip {clip:?} binding path {path:?} names no output node"
                )
            }
            AdapterError::Vrm(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for AdapterError {}

impl From<torogao_vrm::VrmError> for AdapterError {
    fn from(err: torogao_vrm::VrmError) -> Self {
        AdapterError::Vrm(err)
    }
}

/// Which file of the pair a structure came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Source,
    Target,
}
