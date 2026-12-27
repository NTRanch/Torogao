//! torogao-avatar-transfer-glb: the GLB/VRM binding for
//! Torogao's avatar transfer core.
//!
//! The core (`torogao-avatar-transfer`) is deliberately
//! format-agnostic: a plain-data scene model over `std` only.
//! This adapter connects that model to Torogao's actual avatar
//! surface — GLB/glTF 2.0, the format `torogao-vrm` parses,
//! censuses, and writes (VRM 1.0 is a glTF extension family, and
//! Torogao publishes its cast as VRM). It is a port of the
//! binding layer of the seat-era coupled crate (branch
//! `pax/avatar-transfer-adapter-20261219`) onto the clean-room
//! core that superseded that crate's own core; the binding is
//! re-expressed against the core's model throughout, and the
//! core is never modified.
//!
//! # Fit
//!
//! glTF carries every concept the transfer model operates on:
//!
//! - **Nodes**: the glTF scene graph — named nodes in a tree,
//!   each with a local translation/rotation/scale. Core paths
//!   are the name-joined paths of this tree. A scene with
//!   several roots is imported under a synthetic root node; on
//!   export the synthetic root is unwrapped back into scene
//!   roots (its own transform is dropped — the single-root
//!   form, which VRM avatars use, is exact).
//! - **Components**: a glTF node decomposes into the core's
//!   component kinds — a node with a mesh yields a `MeshFilter`
//!   plus a `MeshRenderer`, or a `SkinnedMeshRenderer` when the
//!   node also carries a skin. Non-structural components (the
//!   host's own component classes) ride in the node's `extras`
//!   under the `torogao_avatar_transfer` key, as `Generic`
//!   components.
//! - **Renderers / blendshapes**: mesh morph targets are named
//!   in `meshes[].extras.targetNames`; a node's `weights` are
//!   the renderer's blendshape weights, aligned to those
//!   names — the core's name-based weight copy applies
//!   directly.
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
//!   is that avatar's base asset. The binding marks every
//!   source-file mesh with the [`SOURCE_FBX_PATH`] sentinel as
//!   its `fbx_path` and forces `TransferOptions::source_fbx_path`
//!   to the same sentinel, so the core's source-geometry filter
//!   gives the seat-era rule: a geometry component is never
//!   *created* on a created node — the source base's geometry
//!   stays in the source file, and the exporter never has to
//!   merge binary geometry across files.
//! - **Materials** are shared across the pair by *name*: both
//!   files' materials are registered in one name-keyed table
//!   at import, components carry the names (the core's material
//!   form), and the exporter resolves each name back to the
//!   target file's index, appending a clone of the material
//!   JSON when the target file lacks the name. (glTF material
//!   data is pure JSON, so this merge is exact.) Unnamed
//!   materials take a file-unique synthetic name so they never
//!   merge with anything.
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
//! - **Node identity across a transfer is the path.** The core
//!   rebuilds its arena when it removes extra objects, so node
//!   indices are not stable across `apply_transfer`; the
//!   binding's side tables are keyed by node path, the identity
//!   the mechanism itself keys on. (The seat-era binding keyed
//!   its tables by core node id, which its tombstoned arena
//!   kept stable.)
//! - **Plain field values**: the core's generic-component
//!   fields carry references only, with non-reference data
//!   riding as `RefValue::Asset` placeholders (the core's own
//!   stated convention). The binding encodes the extras scalar
//!   forms (`$int`, numbers, booleans, text, `$refs`) as tagged
//!   `Asset` strings under the `glb-field:` namespace and
//!   decodes them back exactly. Two honest losses ride along:
//!   `$refs` lists are carried opaquely, so node references
//!   inside them are not path-remapped by the core; and the
//!   core's `Node`/`GameObject` reference distinction collapses
//!   to the single `$node` form glTF has.
//! - **Structural extras fields** (plain fields an extras entry
//!   attaches to a structural component kind) have no home on
//!   the core's structural components, which carry no field
//!   list. They ride on a companion `Generic` component per
//!   (kind, occurrence), under the reserved type name
//!   `torogao-avatar-transfer-glb:fields/<kind>`, so the core's
//!   own component copy moves them; the exporter merges them
//!   back into the structural entry. One divergence from the
//!   seat-era copy: when the source node carries no such fields,
//!   the target's survive (the core pastes a companion only
//!   when the source has one), where the seat-era wholesale
//!   field replacement cleared them.
//! - **Missing components**: an extras entry flagged `missing`
//!   is not imported. The core expresses missingness only as a
//!   fieldless `MissingScript` placeholder; a missing generic
//!   component is copy-invisible in both models, so transfer
//!   outcomes are unchanged — but the flag does not round-trip,
//!   the core's missing-component count mode does not count
//!   dropped entries, and a `missing` flag on a *structural*
//!   entry does not suppress that component's copy.
//! - **Report names**: the core's `TransferReport` is counts
//!   only. The deleted/created node names in
//!   [`GlbTransferReport`] are reconstructed by the binding as
//!   the before/after path-set difference (a path deleted and
//!   re-created in one transfer appears in neither list), and
//!   the armature scale diagnosis (SPEC §11), which the core
//!   does not compute, is the binding's own, over the core's
//!   scene model.

#![forbid(unsafe_code)]

pub mod autofix;
pub mod export;
pub mod import;

pub use autofix::autofix_humanoid;
pub use export::export_target;
pub use import::{GlbBinding, ImportedPair, import_pair};
pub use torogao_vrm::glb::GlbFile;

pub use torogao_avatar_transfer::model::{AssetLibrary, Scene};
use torogao_avatar_transfer::transfer::{TransferOptions, TransferReport, apply_transfer};
use torogao_avatar_transfer::{TransferError, matching};

use std::collections::BTreeSet;
use std::fmt;

/// The sentinel `fbx_path` the binding stamps on every mesh
/// that came from the source file, and forces into
/// `TransferOptions::source_fbx_path`. The NUL prefix makes a
/// collision with a real model-file path impossible; the GLB
/// pair has no file paths of its own, so the source file's
/// identity is the binding's to name.
pub(crate) const SOURCE_FBX_PATH: &str = "\u{0}torogao-avatar-transfer-glb/source";

/// The outcome of a [`transfer_glb`] run: the core's count
/// report, plus the name-level facts the core does not carry
/// (see the crate docs, "Report names").
#[derive(Clone, Debug, PartialEq)]
pub struct GlbTransferReport {
    /// The core transfer's own report (counts).
    pub core: TransferReport,
    /// Paths of target nodes the transfer deleted, sorted.
    pub deleted_nodes: Vec<String>,
    /// Paths of target nodes the transfer created, sorted.
    pub created_nodes: Vec<String>,
    /// The armature scale diagnosis (SPEC §11), when it fires.
    pub scale_diagnosis: Option<ScaleDiagnosis>,
}

/// SPEC §11 armature scale diagnosis: the pair is flagged when
/// the two armatures' |scale.x| ratio is at least 10.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleDiagnosis {
    /// The source armature's local scale.x.
    pub source_scale_x: f64,
    /// The target armature's local scale.x.
    pub target_scale_x: f64,
    /// max(|sx|, |tx|) / min(|sx|, |tx|).
    pub ratio: f64,
}

/// The armature of a scene: starting from the first skinned
/// renderer's root bone (depth-first order), walk up until the
/// node's parent is the root.
fn find_armature(scene: &Scene) -> Option<usize> {
    for (_, id) in dfs_order(scene) {
        for component in &scene.nodes[id].components {
            if let torogao_avatar_transfer::model::Component::SkinnedMeshRenderer(renderer) =
                component
            {
                let mut current = renderer.root_bone?;
                loop {
                    let parent = scene.nodes[current].parent?;
                    if parent == 0 {
                        return Some(current);
                    }
                    current = parent;
                }
            }
        }
    }
    None
}

/// Diagnose an armature scale mismatch between a source and a
/// target scene (SPEC §11). Computed by the binding: the core
/// has no equivalent (its humanoid module carries the
/// importer-flag form of the scale autofix instead).
pub fn armature_scale_diagnosis(source: &Scene, target: &Scene) -> Option<ScaleDiagnosis> {
    let source_arm = find_armature(source)?;
    let target_arm = find_armature(target)?;
    let sx = source.nodes[source_arm].transform.scale[0];
    let tx = target.nodes[target_arm].transform.scale[0];
    if sx == 0.0 || tx == 0.0 {
        return None;
    }
    let ratio = sx.abs().max(tx.abs()) / sx.abs().min(tx.abs());
    if ratio < 10.0 {
        return None;
    }
    Some(ScaleDiagnosis {
        source_scale_x: sx,
        target_scale_x: tx,
        ratio,
    })
}

/// Depth-first (pre-order, children in order) walk of a scene:
/// `(path, node id)` pairs, the order glTF node arrays are
/// written in and the walk both cores' path maps are built by.
pub(crate) fn dfs_order(scene: &Scene) -> Vec<(String, usize)> {
    let mut order: Vec<(String, usize)> = Vec::with_capacity(scene.nodes.len());
    let mut stack: Vec<(usize, String)> = vec![(0, String::new())];
    while let Some((id, path)) = stack.pop() {
        order.push((path.clone(), id));
        let node = &scene.nodes[id];
        for &child in node.children.iter().rev() {
            let child_path = if path.is_empty() {
                scene.nodes[child].name.clone()
            } else {
                format!("{path}/{}", scene.nodes[child].name)
            };
            stack.push((child, child_path));
        }
    }
    order
}

/// Run the whole pipeline over a GLB pair: import both files
/// into the core model, transfer source → target, and export
/// the target back to GLB. Returns the exported GLB plus the
/// transferred target scene, the shared asset library, and the
/// report, so callers can inspect every stage.
///
/// The binding owns `options.source_fbx_path`: whatever the
/// caller passes there is replaced by the binding's sentinel
/// (see the crate docs, "Mesh origin"). All other options pass
/// through to the core untouched.
pub fn transfer_glb(
    source: &GlbFile,
    target: &GlbFile,
    options: &TransferOptions,
) -> Result<(GlbFile, Scene, AssetLibrary, GlbTransferReport), AdapterError> {
    let mut pair = import_pair(source, target)?;
    let mut options = options.clone();
    options.source_fbx_path = SOURCE_FBX_PATH.to_string();
    let scale_diagnosis = armature_scale_diagnosis(&pair.source, &pair.target);
    let before: BTreeSet<String> = matching::build_path_map(&pair.target)
        .keys()
        .cloned()
        .collect();
    let core = apply_transfer(&pair.source, &mut pair.target, &mut pair.assets, &options)?;
    let after: BTreeSet<String> = matching::build_path_map(&pair.target)
        .keys()
        .cloned()
        .collect();
    let report = GlbTransferReport {
        core,
        deleted_nodes: before.difference(&after).cloned().collect(),
        created_nodes: after.difference(&before).cloned().collect(),
        scale_diagnosis,
    };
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
    /// A material name used by an exported renderer is in
    /// neither file's registry: a hand-built model named a
    /// material the binding never registered.
    UnknownMaterial {
        /// The unresolvable material name.
        name: String,
    },
    /// The underlying GLB reader/writer refused the document.
    Vrm(torogao_vrm::VrmError),
    /// The core refused the imported model (validation).
    Core(TransferError),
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
            AdapterError::UnknownMaterial { name } => {
                write!(f, "material name {name:?} is in neither file's registry")
            }
            AdapterError::Vrm(err) => write!(f, "{err}"),
            AdapterError::Core(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for AdapterError {}

impl From<torogao_vrm::VrmError> for AdapterError {
    fn from(err: torogao_vrm::VrmError) -> Self {
        AdapterError::Vrm(err)
    }
}

impl From<TransferError> for AdapterError {
    fn from(err: TransferError) -> Self {
        AdapterError::Core(err)
    }
}

/// Which file of the pair a structure came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Source,
    Target,
}
