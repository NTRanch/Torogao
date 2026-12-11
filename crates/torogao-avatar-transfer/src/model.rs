//! The `avatar-transfer/1` plain-data scene model.
//!
//! A [`Scene`] owns one node tree (an arena: node 0 is the root,
//! every parent precedes its children). Meshes, animator controllers
//! and animation clips live in the shared [`AssetLibrary`] — the
//! project asset universe both avatars draw from, so a component
//! copied from the source scene references the same assets when it
//! lands in the target scene. Controllers and clips cloned during a
//! transfer are appended to the library, never mutated in place.
//!
//! Node references inside components are indices into the scene
//! that owns the component. A freshly copied component still holds
//! source-scene indices until the remap pass rewrites them; that
//! intermediate state is intentional and mirrors the mechanism.

use crate::error::TransferError;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Maximum nodes in one scene.
pub const NODE_COUNT_MAX: usize = 100_000;
/// Maximum assets in one library table (meshes, controllers, clips).
pub const ASSET_COUNT_MAX: usize = 100_000;
/// Maximum components on one node.
pub const COMPONENTS_PER_NODE_MAX: usize = 4_096;
/// Maximum fields on one generic component.
pub const FIELDS_PER_COMPONENT_MAX: usize = 4_096;
/// Maximum blendshape weights on one skinned renderer.
pub const BLENDSHAPE_WEIGHTS_MAX: usize = 10_000;
/// Maximum bones in one skinned renderer's bone list.
pub const BONES_PER_RENDERER_MAX: usize = 10_000;
/// Maximum curve bindings on one clip.
pub const BINDINGS_PER_CLIP_MAX: usize = 100_000;
/// Maximum states in one state machine (all layers, recursive).
pub const STATES_PER_CONTROLLER_MAX: usize = 100_000;

/// Index of a node in its scene's arena.
pub type NodeId = usize;
/// Index of a mesh in the asset library.
pub type MeshId = usize;
/// Index of a controller in the asset library.
pub type ControllerId = usize;
/// Index of a clip in the asset library.
pub type ClipId = usize;

/// A node's local transform. Rotation is a quaternion in
/// `(x, y, z, w)` order. Values are `f64` so transfers are exact:
/// copying a transform never rounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalTransform {
    /// Local position `(x, y, z)`.
    pub position: [f64; 3],
    /// Local rotation quaternion `(x, y, z, w)`.
    pub rotation_xyzw: [f64; 4],
    /// Local scale `(x, y, z)`.
    pub scale: [f64; 3],
}

impl Default for LocalTransform {
    fn default() -> Self {
        LocalTransform {
            position: [0.0; 3],
            rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        }
    }
}

/// A mesh asset: identity, its blendshape names (weights on a
/// renderer align with this list), and the model file it came from,
/// if any. The file path is what the source-geometry filter tests.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshAsset {
    /// Asset name.
    pub name: String,
    /// Blendshape names, in mesh order.
    pub blendshape_names: Vec<String>,
    /// Path of the model file this mesh belongs to, if known.
    pub fbx_path: Option<String>,
}

/// A reference to a component on a node: the node, the component's
/// type name, and its ordinal among same-type components on that
/// node (the identity the remap pass resolves).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ComponentRef {
    /// Node owning the referenced component.
    pub node: NodeId,
    /// The component's type name.
    pub type_name: String,
    /// Index among same-type components on that node.
    pub ordinal: usize,
}

/// An object-reference value in a generic component's fields.
#[derive(Clone, Debug, PartialEq)]
pub enum RefValue {
    /// No reference.
    None,
    /// A reference to a node (a transform reference).
    Node(NodeId),
    /// A reference to a node's game object as a whole.
    GameObject(NodeId),
    /// A reference to one component on a node.
    Component(ComponentRef),
    /// A reference to a non-node asset, by name. Never remapped.
    Asset(String),
}

/// A skinned mesh renderer. `blendshape_weights` aligns with the
/// referenced mesh's blendshape names and may be shorter; missing
/// entries read as 0.0.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinnedMeshRenderer {
    /// The rendered mesh, if bound.
    pub mesh: Option<MeshId>,
    /// The root bone node, if bound.
    pub root_bone: Option<NodeId>,
    /// The bone nodes, in skinning order; entries may be unbound.
    pub bones: Vec<Option<NodeId>>,
    /// Per-blendshape weights, aligned with the mesh's names.
    pub blendshape_weights: Vec<f64>,
    /// Material asset names, in slot order.
    pub materials: Vec<String>,
    /// Whether the renderer is enabled.
    pub enabled: bool,
}

/// An animator component: the rig avatar asset it plays, the
/// controller asset it runs, and root-motion behaviour.
#[derive(Clone, Debug, PartialEq)]
pub struct Animator {
    /// Avatar asset name, if bound. Target-owned: a transfer never
    /// overwrites the target animator's avatar.
    pub avatar: Option<String>,
    /// Controller asset, if bound.
    pub controller: Option<ControllerId>,
    /// Whether root motion is applied.
    pub apply_root_motion: bool,
}

/// A user component: a type name plus its serializable fields.
/// Object-reference fields are what the remap pass rewrites; all
/// other data travels as [`RefValue::Asset`] or [`RefValue::None`]
/// placeholders in this model.
#[derive(Clone, Debug, PartialEq)]
pub struct GenericComponent {
    /// The component's type name.
    pub type_name: String,
    /// `(field name, value)` pairs, in field order.
    pub fields: Vec<(String, RefValue)>,
}

/// One component on a node. The transform is not a component in
/// this model; it is a node field.
#[derive(Clone, Debug, PartialEq)]
pub enum Component {
    /// A skinned mesh renderer (avatar geometry).
    SkinnedMeshRenderer(SkinnedMeshRenderer),
    /// A mesh filter (avatar geometry): binds a mesh to the node.
    MeshFilter {
        /// The bound mesh, if any.
        mesh: Option<MeshId>,
    },
    /// A mesh renderer (avatar geometry): materials for a filter.
    MeshRenderer {
        /// Material asset names, in slot order.
        materials: Vec<String>,
        /// Whether the renderer is enabled.
        enabled: bool,
    },
    /// A mesh collider (avatar geometry).
    MeshCollider {
        /// The bound mesh, if any.
        mesh: Option<MeshId>,
        /// Whether the collider is convex.
        convex: bool,
        /// Whether the collider is a trigger.
        is_trigger: bool,
    },
    /// An animator.
    Animator(Animator),
    /// A user component with reference fields.
    Generic(GenericComponent),
    /// A component whose script is missing. Never copied; counted
    /// and (optionally) removed by the transfer.
    MissingScript,
}

impl Component {
    /// The type name used for same-type matching during copy.
    pub fn type_name(&self) -> &str {
        match self {
            Component::SkinnedMeshRenderer(_) => "SkinnedMeshRenderer",
            Component::MeshFilter { .. } => "MeshFilter",
            Component::MeshRenderer { .. } => "MeshRenderer",
            Component::MeshCollider { .. } => "MeshCollider",
            Component::Animator(_) => "Animator",
            Component::Generic(generic) => &generic.type_name,
            Component::MissingScript => "",
        }
    }

    /// Whether this component class carries avatar geometry
    /// (renderer, mesh filter, or mesh collider in the source
    /// taxonomy). Geometry components are the ones the copy filter
    /// and the extra-component removal treat specially.
    pub fn is_avatar_geometry(&self) -> bool {
        matches!(
            self,
            Component::SkinnedMeshRenderer(_)
                | Component::MeshFilter { .. }
                | Component::MeshRenderer { .. }
                | Component::MeshCollider { .. }
        )
    }

    /// The mesh this component references, if it is a geometry
    /// component that binds one.
    pub fn referenced_mesh(&self) -> Option<MeshId> {
        match self {
            Component::SkinnedMeshRenderer(renderer) => renderer.mesh,
            Component::MeshFilter { mesh } => *mesh,
            Component::MeshCollider { mesh, .. } => *mesh,
            _ => None,
        }
    }
}

/// One node of a scene tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Node name. Paths are built from names; sibling names need
    /// not be unique (the path map resolves duplicates by visit
    /// order, as the mechanism does).
    pub name: String,
    /// Parent node; `None` only for node 0, the root.
    pub parent: Option<NodeId>,
    /// Child nodes, in order.
    pub children: Vec<NodeId>,
    /// Local transform.
    pub transform: LocalTransform,
    /// Whether the node is active.
    pub active: bool,
    /// Layer index (copied when an object is added by a transfer).
    pub layer: u32,
    /// Static flag (copied when an object is added by a transfer).
    pub is_static: bool,
    /// Tag (copied when an object is added by a transfer).
    pub tag: String,
    /// Components on this node, in order.
    pub components: Vec<Component>,
}

impl Node {
    /// A node with default transform, active, layer 0, untagged.
    pub fn new(name: &str) -> Node {
        Node {
            name: name.to_string(),
            parent: None,
            children: Vec::new(),
            transform: LocalTransform::default(),
            active: true,
            layer: 0,
            is_static: false,
            tag: String::new(),
            components: Vec::new(),
        }
    }
}

/// One curve binding on a clip: which node path it drives, which
/// property, and the curve payload (opaque to the transfer — only
/// the path is ever rewritten).
#[derive(Clone, Debug, PartialEq)]
pub struct CurveBinding {
    /// Transform path relative to the avatar root ("" = root).
    pub path: String,
    /// The animated property's name.
    pub property_name: String,
    /// Whether this is an object-reference curve (rewritten by the
    /// same path rule as float curves).
    pub is_object_reference: bool,
    /// Opaque curve payload, preserved verbatim by cloning.
    pub payload: String,
}

/// An animation clip asset.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// Clip name.
    pub name: String,
    /// Curve bindings, in order.
    pub bindings: Vec<CurveBinding>,
}

/// A motion in a state: a clip, or a blend tree of child motions.
#[derive(Clone, Debug, PartialEq)]
pub enum Motion {
    /// A single clip.
    Clip(ClipId),
    /// A blend tree; children are remapped recursively.
    BlendTree {
        /// Child motions, in order.
        children: Vec<Motion>,
    },
}

/// One state in a state machine.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// State name.
    pub name: String,
    /// The state's motion, if any.
    pub motion: Option<Motion>,
}

/// A state machine: states plus nested child state machines.
#[derive(Clone, Debug, PartialEq)]
pub struct StateMachine {
    /// States, in order.
    pub states: Vec<State>,
    /// Child state machines, in order.
    pub children: Vec<StateMachine>,
}

/// One controller layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// Layer name.
    pub name: String,
    /// The layer's root state machine.
    pub state_machine: StateMachine,
}

/// What kind of controller an asset is.
#[derive(Clone, Debug, PartialEq)]
pub enum ControllerKind {
    /// A plain controller: a stack of layers.
    Base {
        /// Layers, in order.
        layers: Vec<Layer>,
    },
    /// An override controller: a base controller plus clip
    /// replacements `(original clip, replacement clip)`.
    Override {
        /// The base controller asset.
        base: ControllerId,
        /// Clip overrides, in order.
        overrides: Vec<(ClipId, Option<ClipId>)>,
    },
}

/// An animator controller asset.
#[derive(Clone, Debug, PartialEq)]
pub struct Controller {
    /// Controller name.
    pub name: String,
    /// Base or override.
    pub kind: ControllerKind,
}

/// The shared asset universe: meshes, controllers, clips.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssetLibrary {
    /// Mesh assets.
    pub meshes: Vec<MeshAsset>,
    /// Controller assets.
    pub controllers: Vec<Controller>,
    /// Clip assets.
    pub clips: Vec<Clip>,
}

/// One avatar scene: a name and its node tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// Scene (avatar) name.
    pub name: String,
    /// Node arena; node 0 is the root, parents precede children.
    pub nodes: Vec<Node>,
}

impl Scene {
    /// An empty scene with a single root node of the given name.
    pub fn new(name: &str) -> Scene {
        Scene {
            name: name.to_string(),
            nodes: vec![Node::new(name)],
        }
    }

    /// Append a child node under `parent` and return its id.
    /// The caller keeps the arena invariant (parents first) by
    /// construction: children are always appended after parents.
    pub fn add_node(&mut self, parent: NodeId, node: Node) -> NodeId {
        let id = self.nodes.len();
        let mut node = node;
        node.parent = Some(parent);
        self.nodes.push(node);
        self.nodes[parent].children.push(id);
        id
    }

    /// Check every invariant the transfer relies on: arena shape,
    /// link agreement, named limits, and that every reference
    /// (nodes, meshes, controllers, clips) resolves.
    pub fn validate(&self, assets: &AssetLibrary) -> Result<(), TransferError> {
        if self.nodes.len() > NODE_COUNT_MAX {
            return Err(TransferError::LimitExceeded {
                limit: "NODE_COUNT_MAX",
                value: self.nodes.len(),
                max: NODE_COUNT_MAX,
            });
        }
        if self.nodes.is_empty() || self.nodes[0].parent.is_some() {
            return Err(TransferError::RootShapeInvalid { node: 0 });
        }
        for (id, node) in self.nodes.iter().enumerate() {
            self.validate_node_links(id, node)?;
            self.validate_node_refs(node, assets)?;
        }
        Ok(())
    }

    fn validate_node_links(&self, id: NodeId, node: &Node) -> Result<(), TransferError> {
        if id != 0 {
            let parent = match node.parent {
                Some(parent) => parent,
                None => return Err(TransferError::RootShapeInvalid { node: id }),
            };
            if parent >= id {
                return Err(TransferError::ParentNotBeforeChild { node: id, parent });
            }
            if !self.nodes[parent].children.contains(&id) {
                return Err(TransferError::ChildParentMismatch { parent, child: id });
            }
        }
        for &child in &node.children {
            if child >= self.nodes.len() {
                return Err(TransferError::NodeIndexOutOfRange {
                    node: child,
                    node_count: self.nodes.len(),
                });
            }
            if self.nodes[child].parent != Some(id) {
                return Err(TransferError::ChildParentMismatch { parent: id, child });
            }
        }
        Ok(())
    }

    fn validate_node_refs(&self, node: &Node, assets: &AssetLibrary) -> Result<(), TransferError> {
        if node.components.len() > COMPONENTS_PER_NODE_MAX {
            return Err(TransferError::LimitExceeded {
                limit: "COMPONENTS_PER_NODE_MAX",
                value: node.components.len(),
                max: COMPONENTS_PER_NODE_MAX,
            });
        }
        for component in &node.components {
            validate_component_refs(component, self.nodes.len(), assets)?;
        }
        Ok(())
    }

    /// Serialize the scene plus the asset library in the fixed
    /// canonical text form. Byte-identity of this output across two
    /// runs is the crate's determinism claim (D-1397).
    pub fn to_canonical(&self, assets: &AssetLibrary) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "avatar-transfer/1 scene {:?}", self.name);
        for (id, node) in self.nodes.iter().enumerate() {
            write_node(&mut out, id, node);
        }
        let _ = writeln!(out, "meshes {}", assets.meshes.len());
        for (id, mesh) in assets.meshes.iter().enumerate() {
            let _ = writeln!(
                out,
                "mesh {id} {:?} blendshapes {:?} fbx {:?}",
                mesh.name, mesh.blendshape_names, mesh.fbx_path
            );
        }
        for (id, clip) in assets.clips.iter().enumerate() {
            let _ = writeln!(out, "clip {id} {:?}", clip.name);
            for binding in &clip.bindings {
                let _ = writeln!(
                    out,
                    " binding {:?} {:?} objref {} payload {:?}",
                    binding.path,
                    binding.property_name,
                    binding.is_object_reference,
                    binding.payload
                );
            }
        }
        for (id, controller) in assets.controllers.iter().enumerate() {
            write_controller(&mut out, id, controller);
        }
        out
    }
}

fn validate_component_refs(
    component: &Component,
    node_count: usize,
    assets: &AssetLibrary,
) -> Result<(), TransferError> {
    match component {
        Component::SkinnedMeshRenderer(renderer) => {
            if renderer.bones.len() > BONES_PER_RENDERER_MAX {
                return Err(TransferError::LimitExceeded {
                    limit: "BONES_PER_RENDERER_MAX",
                    value: renderer.bones.len(),
                    max: BONES_PER_RENDERER_MAX,
                });
            }
            if renderer.blendshape_weights.len() > BLENDSHAPE_WEIGHTS_MAX {
                return Err(TransferError::LimitExceeded {
                    limit: "BLENDSHAPE_WEIGHTS_MAX",
                    value: renderer.blendshape_weights.len(),
                    max: BLENDSHAPE_WEIGHTS_MAX,
                });
            }
            check_mesh(renderer.mesh, assets)?;
            check_node(renderer.root_bone, node_count)?;
            for bone in &renderer.bones {
                check_node(*bone, node_count)?;
            }
        }
        Component::MeshFilter { mesh } | Component::MeshCollider { mesh, .. } => {
            check_mesh(*mesh, assets)?;
        }
        Component::Animator(animator) => {
            if let Some(controller) = animator.controller {
                if controller >= assets.controllers.len() {
                    return Err(TransferError::ControllerIndexOutOfRange {
                        controller,
                        controller_count: assets.controllers.len(),
                    });
                }
            }
        }
        Component::Generic(generic) => {
            if generic.fields.len() > FIELDS_PER_COMPONENT_MAX {
                return Err(TransferError::LimitExceeded {
                    limit: "FIELDS_PER_COMPONENT_MAX",
                    value: generic.fields.len(),
                    max: FIELDS_PER_COMPONENT_MAX,
                });
            }
            for (_, value) in &generic.fields {
                check_ref_value(value, node_count)?;
            }
        }
        Component::MeshRenderer { .. } | Component::MissingScript => {}
    }
    Ok(())
}

fn check_node(node: Option<NodeId>, node_count: usize) -> Result<(), TransferError> {
    match node {
        Some(node) if node >= node_count => {
            Err(TransferError::NodeIndexOutOfRange { node, node_count })
        }
        _ => Ok(()),
    }
}

fn check_mesh(mesh: Option<MeshId>, assets: &AssetLibrary) -> Result<(), TransferError> {
    match mesh {
        Some(mesh) if mesh >= assets.meshes.len() => Err(TransferError::MeshIndexOutOfRange {
            mesh,
            mesh_count: assets.meshes.len(),
        }),
        _ => Ok(()),
    }
}

fn check_ref_value(value: &RefValue, node_count: usize) -> Result<(), TransferError> {
    match value {
        RefValue::Node(node) | RefValue::GameObject(node) => check_node(Some(*node), node_count),
        RefValue::Component(reference) => check_node(Some(reference.node), node_count),
        RefValue::None | RefValue::Asset(_) => Ok(()),
    }
}

/// Validate the library itself: table limits and that controller
/// and clip cross-references resolve.
pub fn validate_library(assets: &AssetLibrary) -> Result<(), TransferError> {
    if assets.meshes.len() > ASSET_COUNT_MAX {
        return Err(TransferError::LimitExceeded {
            limit: "ASSET_COUNT_MAX",
            value: assets.meshes.len(),
            max: ASSET_COUNT_MAX,
        });
    }
    if assets.controllers.len() > ASSET_COUNT_MAX || assets.clips.len() > ASSET_COUNT_MAX {
        return Err(TransferError::LimitExceeded {
            limit: "ASSET_COUNT_MAX",
            value: assets.controllers.len().max(assets.clips.len()),
            max: ASSET_COUNT_MAX,
        });
    }
    for clip in &assets.clips {
        if clip.bindings.len() > BINDINGS_PER_CLIP_MAX {
            return Err(TransferError::LimitExceeded {
                limit: "BINDINGS_PER_CLIP_MAX",
                value: clip.bindings.len(),
                max: BINDINGS_PER_CLIP_MAX,
            });
        }
    }
    for controller in &assets.controllers {
        validate_controller_refs(controller, assets)?;
    }
    Ok(())
}

fn validate_controller_refs(
    controller: &Controller,
    assets: &AssetLibrary,
) -> Result<(), TransferError> {
    match &controller.kind {
        ControllerKind::Base { layers } => {
            let mut states = 0usize;
            for layer in layers {
                count_states(&layer.state_machine, &mut states, assets)?;
            }
            Ok(())
        }
        ControllerKind::Override { base, overrides } => {
            if *base >= assets.controllers.len() {
                return Err(TransferError::ControllerIndexOutOfRange {
                    controller: *base,
                    controller_count: assets.controllers.len(),
                });
            }
            for (original, replacement) in overrides {
                check_clip(Some(*original), assets)?;
                check_clip(*replacement, assets)?;
            }
            Ok(())
        }
    }
}

fn count_states(
    machine: &StateMachine,
    count: &mut usize,
    assets: &AssetLibrary,
) -> Result<(), TransferError> {
    for state in &machine.states {
        *count += 1;
        if *count > STATES_PER_CONTROLLER_MAX {
            return Err(TransferError::LimitExceeded {
                limit: "STATES_PER_CONTROLLER_MAX",
                value: *count,
                max: STATES_PER_CONTROLLER_MAX,
            });
        }
        if let Some(motion) = &state.motion {
            check_motion(motion, assets)?;
        }
    }
    for child in &machine.children {
        count_states(child, count, assets)?;
    }
    Ok(())
}

fn check_motion(motion: &Motion, assets: &AssetLibrary) -> Result<(), TransferError> {
    match motion {
        Motion::Clip(clip) => check_clip(Some(*clip), assets),
        Motion::BlendTree { children } => {
            for child in children {
                check_motion(child, assets)?;
            }
            Ok(())
        }
    }
}

fn check_clip(clip: Option<ClipId>, assets: &AssetLibrary) -> Result<(), TransferError> {
    match clip {
        Some(clip) if clip >= assets.clips.len() => Err(TransferError::ClipIndexOutOfRange {
            clip,
            clip_count: assets.clips.len(),
        }),
        _ => Ok(()),
    }
}

fn fmt_f64(value: f64) -> String {
    // `Debug` for f64 prints the shortest string that round-trips,
    // which is exact and platform-stable: canonical output must not
    // depend on a lossy display format.
    format!("{value:?}")
}

fn fmt_vec3(values: [f64; 3]) -> String {
    format!(
        "({},{},{})",
        fmt_f64(values[0]),
        fmt_f64(values[1]),
        fmt_f64(values[2])
    )
}

fn fmt_vec4(values: [f64; 4]) -> String {
    format!(
        "({},{},{},{})",
        fmt_f64(values[0]),
        fmt_f64(values[1]),
        fmt_f64(values[2]),
        fmt_f64(values[3])
    )
}

fn write_node(out: &mut String, id: NodeId, node: &Node) {
    let _ = writeln!(
        out,
        "node {id} {:?} parent {:?} children {:?} active {} layer {} static {} tag {:?}",
        node.name, node.parent, node.children, node.active, node.layer, node.is_static, node.tag
    );
    let _ = writeln!(
        out,
        " transform pos {} rot {} scale {}",
        fmt_vec3(node.transform.position),
        fmt_vec4(node.transform.rotation_xyzw),
        fmt_vec3(node.transform.scale)
    );
    for component in &node.components {
        write_component(out, component);
    }
}

fn write_component(out: &mut String, component: &Component) {
    match component {
        Component::SkinnedMeshRenderer(renderer) => {
            let weights: Vec<String> = renderer
                .blendshape_weights
                .iter()
                .map(|w| fmt_f64(*w))
                .collect();
            let _ = writeln!(
                out,
                " comp SkinnedMeshRenderer mesh {:?} root {:?} bones {:?} weights [{}] materials {:?} enabled {}",
                renderer.mesh,
                renderer.root_bone,
                renderer.bones,
                weights.join(","),
                renderer.materials,
                renderer.enabled
            );
        }
        Component::MeshFilter { mesh } => {
            let _ = writeln!(out, " comp MeshFilter mesh {mesh:?}");
        }
        Component::MeshRenderer { materials, enabled } => {
            let _ = writeln!(
                out,
                " comp MeshRenderer materials {materials:?} enabled {enabled}"
            );
        }
        Component::MeshCollider {
            mesh,
            convex,
            is_trigger,
        } => {
            let _ = writeln!(
                out,
                " comp MeshCollider mesh {mesh:?} convex {convex} trigger {is_trigger}"
            );
        }
        Component::Animator(animator) => {
            let _ = writeln!(
                out,
                " comp Animator avatar {:?} controller {:?} rootmotion {}",
                animator.avatar, animator.controller, animator.apply_root_motion
            );
        }
        Component::Generic(generic) => {
            let _ = writeln!(out, " comp Generic {:?}", generic.type_name);
            for (field, value) in &generic.fields {
                let _ = writeln!(out, "  field {field:?} = {}", fmt_ref_value(value));
            }
        }
        Component::MissingScript => {
            let _ = writeln!(out, " comp MissingScript");
        }
    }
}

fn fmt_ref_value(value: &RefValue) -> String {
    match value {
        RefValue::None => "none".to_string(),
        RefValue::Node(node) => format!("node {node}"),
        RefValue::GameObject(node) => format!("gameobject {node}"),
        RefValue::Component(reference) => {
            format!(
                "component {} {:?} #{}",
                reference.node, reference.type_name, reference.ordinal
            )
        }
        RefValue::Asset(name) => format!("asset {name:?}"),
    }
}

fn write_controller(out: &mut String, id: ControllerId, controller: &Controller) {
    match &controller.kind {
        ControllerKind::Base { layers } => {
            let _ = writeln!(out, "controller {id} {:?} base", controller.name);
            for layer in layers {
                let _ = writeln!(out, " layer {:?}", layer.name);
                write_state_machine(out, &layer.state_machine, 1);
            }
        }
        ControllerKind::Override { base, overrides } => {
            let _ = writeln!(
                out,
                "controller {id} {:?} override base {base} overrides {overrides:?}",
                controller.name
            );
        }
    }
}

fn write_state_machine(out: &mut String, machine: &StateMachine, depth: usize) {
    let indent = "  ".repeat(depth);
    for state in &machine.states {
        let motion = match &state.motion {
            None => "none".to_string(),
            Some(motion) => fmt_motion(motion),
        };
        let _ = writeln!(out, "{indent}state {:?} motion {motion}", state.name);
    }
    for child in &machine.children {
        write_state_machine(out, child, depth + 1);
    }
}

fn fmt_motion(motion: &Motion) -> String {
    match motion {
        Motion::Clip(clip) => format!("clip {clip}"),
        Motion::BlendTree { children } => {
            let parts: Vec<String> = children.iter().map(fmt_motion).collect();
            format!("blendtree [{}]", parts.join(","))
        }
    }
}

/// A path→node map type shared by the matching stage: keys are
/// transform paths relative to the root (root = `""`).
pub type PathMap = BTreeMap<String, NodeId>;
