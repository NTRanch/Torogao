//! Puppet build contract: the no-regression gate for puppet builds.
//!
//! A build emits a [`ContractManifest`] — the puppet's parts, axes,
//! gestures, and physics outputs, each entry named and carrying a
//! SHA-256 content hash — and registers it. A later build's manifest
//! is checked against the registered one with [`check_contract`]: any
//! entry that was present in the registered build and is absent in
//! the new one is a refusal, named by class and item. Additions and
//! content changes under a surviving name are not refusals; they are
//! visible in the manifest diff, which is the point of carrying the
//! hashes. The gate exists so a rebuild cannot silently lose a part,
//! an axis, a gesture, or a physics output — the failure shape the
//! estate's puppet lanes previously caught only by re-verifying
//! everything by hand.
//!
//! Mechanism adapted clean-room from the contract-gate idea in the
//! image-to-Live2D evaluation (estate record
//! `image-to-live2d-eval-20261215`, mechanism M6 gate leg, Owner
//! ruling 2026-12-15). The class mapping onto this crate's [`Puppet`]
//! is the estate's own:
//! - **parts** — drawable nodes (`Part` and `Composite` kinds);
//! - **axes** — parameter components (a scalar parameter is one
//!   axis, a vec2 parameter is two: `name.x`, `name.y`);
//! - **gestures** — the model's named selectable states: part sets
//!   (`collection/set`) and swap groups;
//! - **physics outputs** — simple-physics nodes, keyed by the
//!   parameter they drive.
//!
//! All identity is by declared name, never by arena index, so a
//! build that reorders its arenas does not trip the gate. Content
//! hashes likewise resolve every arena reference (mask sources,
//! driven parameters, group members) to names before hashing.

use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::RigError;
use crate::model::{BlendMode, MaskMode, Node, NodeKind, Param, PhysicsMapMode, Puppet};

/// Manifest format tag; a manifest with any other tag is refused.
pub const CONTRACT_FORMAT: &str = "torogao-puppet-contract/1";
/// Per-class entry cap: a puppet's contract is a census, not an archive.
pub const ENTRIES_MAX: usize = 65_536;
/// Entry-name byte cap.
pub const NAME_BYTES_MAX: usize = 256;
/// Serialized manifest byte cap (16 MiB).
pub const MANIFEST_BYTES_MAX: usize = 16 * 1024 * 1024;

/// One named, content-hashed contract entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractEntry {
    /// Declared name (the identity the gate compares).
    pub name: String,
    /// Lowercase hex SHA-256 of the entry's canonical content.
    pub content_hash: String,
}

/// One parameter-component axis entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AxisEntry {
    /// `param` for a scalar parameter, `param.x` / `param.y` for vec2.
    pub name: String,
    /// Number of authored keyform points on this axis component.
    pub keyforms: u32,
    /// Lowercase hex SHA-256 of the axis's canonical content.
    pub content_hash: String,
}

/// Per-class entry counts, mirroring the manifest's vectors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractCounts {
    /// Drawable node count.
    pub parts: usize,
    /// Parameter component count.
    pub axes: usize,
    /// Part-set plus swap-group count.
    pub gestures: usize,
    /// Simple-physics node count.
    pub physics_outputs: usize,
}

/// The contract a puppet build emits and registers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractManifest {
    /// Format tag; always [`CONTRACT_FORMAT`].
    pub format: String,
    /// Puppet meta name (empty when the record carries none).
    pub puppet: String,
    /// Per-class counts.
    pub counts: ContractCounts,
    /// Parts, sorted by name.
    pub parts: Vec<ContractEntry>,
    /// Axes, sorted by name.
    pub axes: Vec<AxisEntry>,
    /// Gestures, sorted by name.
    pub gestures: Vec<ContractEntry>,
    /// Physics outputs, sorted by name.
    pub physics_outputs: Vec<ContractEntry>,
}

impl ContractManifest {
    /// Serialize deterministically (struct field order, sorted
    /// vectors, pretty JSON for hand inspection).
    pub fn to_json(&self) -> Result<String, RigError> {
        serde_json::to_string_pretty(self)
            .map_err(|e| RigError::new("TRG-CON-001", format!("manifest serialize: {e}")))
    }

    /// Parse and validate a manifest. Invalid input is a typed
    /// error, never a panic: wrong format tag, an over-cap class,
    /// an empty or over-long name, or a malformed hash all refuse.
    pub fn from_json(bytes: &[u8]) -> Result<Self, RigError> {
        if bytes.len() > MANIFEST_BYTES_MAX {
            return Err(RigError::new(
                "TRG-CON-002",
                "manifest exceeds the size cap",
            ));
        }
        let manifest: ContractManifest = serde_json::from_slice(bytes)
            .map_err(|e| RigError::new("TRG-CON-003", format!("manifest JSON invalid: {e}")))?;
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<(), RigError> {
        if self.format != CONTRACT_FORMAT {
            return Err(RigError::new(
                "TRG-CON-004",
                format!(
                    "manifest format {:?} is not {CONTRACT_FORMAT:?}",
                    self.format
                ),
            ));
        }
        for entries in [
            self.parts.len(),
            self.axes.len(),
            self.gestures.len(),
            self.physics_outputs.len(),
        ] {
            if entries > ENTRIES_MAX {
                return Err(RigError::new(
                    "TRG-CON-005",
                    "manifest class exceeds the entry cap",
                ));
            }
        }
        for entry in &self.parts {
            validate_entry(&entry.name, &entry.content_hash)?;
        }
        for entry in &self.gestures {
            validate_entry(&entry.name, &entry.content_hash)?;
        }
        for entry in &self.physics_outputs {
            validate_entry(&entry.name, &entry.content_hash)?;
        }
        for axis in &self.axes {
            validate_entry(&axis.name, &axis.content_hash)?;
        }
        Ok(())
    }
}

fn validate_entry(name: &str, content_hash: &str) -> Result<(), RigError> {
    if name.is_empty() || name.len() > NAME_BYTES_MAX {
        return Err(RigError::new(
            "TRG-CON-006",
            "manifest entry name empty or over cap",
        ));
    }
    let hash_ok = content_hash.len() == 64
        && content_hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !hash_ok {
        return Err(RigError::new(
            "TRG-CON-007",
            format!("manifest entry {name:?} carries a malformed content hash"),
        ));
    }
    Ok(())
}

/// A named contract refusal: one registered entry absent in the
/// new build. The gate returns every refusal it finds, sorted by
/// class then name, so a single run reports the whole loss.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContractRefusal {
    /// A drawable node present in the registered build is absent.
    MissingPart {
        /// The part's declared name.
        name: String,
    },
    /// A parameter component present in the registered build is absent.
    MissingAxis {
        /// The axis name (`param` or `param.x` / `param.y`).
        name: String,
    },
    /// A part set or swap group present in the registered build is absent.
    MissingGesture {
        /// The gesture's declared name.
        name: String,
    },
    /// A physics output present in the registered build is absent.
    MissingPhysicsOutput {
        /// The driven parameter's name (qualified by node on collision).
        name: String,
    },
}

impl ContractRefusal {
    /// The refusal class word, for grouped reporting.
    pub fn class(&self) -> &'static str {
        match self {
            ContractRefusal::MissingPart { .. } => "part",
            ContractRefusal::MissingAxis { .. } => "axis",
            ContractRefusal::MissingGesture { .. } => "gesture",
            ContractRefusal::MissingPhysicsOutput { .. } => "physics output",
        }
    }

    /// The missing entry's name.
    pub fn name(&self) -> &str {
        match self {
            ContractRefusal::MissingPart { name }
            | ContractRefusal::MissingAxis { name }
            | ContractRefusal::MissingGesture { name }
            | ContractRefusal::MissingPhysicsOutput { name } => name,
        }
    }
}

impl fmt::Display for ContractRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {:?} present in the registered build is absent in the new build",
            self.class(),
            self.name()
        )
    }
}

/// Emit the contract manifest for a built puppet. Pure and
/// deterministic: the same puppet always yields the same manifest,
/// byte for byte.
pub fn contract_manifest(puppet: &Puppet) -> ContractManifest {
    let parts = part_entries(puppet);
    let axes = axis_entries(puppet);
    let gestures = gesture_entries(puppet);
    let physics_outputs = physics_entries(puppet);
    ContractManifest {
        format: CONTRACT_FORMAT.to_string(),
        puppet: puppet.name.clone().unwrap_or_default(),
        counts: ContractCounts {
            parts: parts.len(),
            axes: axes.len(),
            gestures: gestures.len(),
            physics_outputs: physics_outputs.len(),
        },
        parts,
        axes,
        gestures,
        physics_outputs,
    }
}

/// The gate: diff a new build's manifest against the registered
/// one. Returns every refusal found; an empty vector is a pass.
/// Comparison is by name with multiset semantics, so a class that
/// shrinks from two same-named entries to one refuses once.
pub fn check_contract(
    registered: &ContractManifest,
    new: &ContractManifest,
) -> Vec<ContractRefusal> {
    let mut refusals = Vec::new();
    diff_names(
        registered.parts.iter().map(|e| e.name.as_str()),
        new.parts.iter().map(|e| e.name.as_str()),
        |name| ContractRefusal::MissingPart { name },
        &mut refusals,
    );
    diff_names(
        registered.axes.iter().map(|e| e.name.as_str()),
        new.axes.iter().map(|e| e.name.as_str()),
        |name| ContractRefusal::MissingAxis { name },
        &mut refusals,
    );
    diff_names(
        registered.gestures.iter().map(|e| e.name.as_str()),
        new.gestures.iter().map(|e| e.name.as_str()),
        |name| ContractRefusal::MissingGesture { name },
        &mut refusals,
    );
    diff_names(
        registered.physics_outputs.iter().map(|e| e.name.as_str()),
        new.physics_outputs.iter().map(|e| e.name.as_str()),
        |name| ContractRefusal::MissingPhysicsOutput { name },
        &mut refusals,
    );
    refusals
}

/// [`check_contract`] as a `Result`: `Err` carries the refusals.
pub fn gate_contract(
    registered: &ContractManifest,
    new: &ContractManifest,
) -> Result<(), Vec<ContractRefusal>> {
    let refusals = check_contract(registered, new);
    if refusals.is_empty() {
        Ok(())
    } else {
        Err(refusals)
    }
}

fn diff_names<'a>(
    registered: impl Iterator<Item = &'a str>,
    new: impl Iterator<Item = &'a str>,
    mut refusal: impl FnMut(String) -> ContractRefusal,
    refusals: &mut Vec<ContractRefusal>,
) {
    let mut available: HashMap<&str, usize> = HashMap::new();
    for name in new {
        *available.entry(name).or_insert(0) += 1;
    }
    for name in registered {
        match available.get_mut(name) {
            Some(count) if *count > 0 => *count -= 1,
            _ => refusals.push(refusal(name.to_string())),
        }
    }
}

/// Length-prefixed field writer over SHA-256, so concatenated
/// fields can never alias each other.
struct FieldDigest {
    inner: Sha256,
}

impl FieldDigest {
    fn new(tag: &str) -> Self {
        let mut digest = FieldDigest {
            inner: Sha256::new(),
        };
        digest.text(tag);
        digest
    }

    fn text(&mut self, value: &str) {
        self.inner.update((value.len() as u64).to_le_bytes());
        self.inner.update(value.as_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.inner.update(value.to_le_bytes());
    }

    fn f32(&mut self, value: f32) {
        self.inner.update(value.to_bits().to_le_bytes());
    }

    fn boolean(&mut self, value: bool) {
        self.inner.update([u8::from(value)]);
    }

    fn opt_index(&mut self, value: Option<usize>) {
        match value {
            None => self.u64(0),
            Some(index) => {
                self.u64(1);
                self.u64(index as u64);
            }
        }
    }

    fn finish(self) -> String {
        let bytes = self.inner.finalize();
        let mut hex = String::with_capacity(64);
        for byte in bytes {
            hex.push_str(&format!("{byte:02x}"));
        }
        hex
    }
}

fn node_name(puppet: &Puppet, index: usize) -> &str {
    puppet
        .nodes
        .get(index)
        .map(|node| node.name.as_str())
        .unwrap_or("")
}

fn param_name(puppet: &Puppet, index: usize) -> &str {
    puppet
        .params
        .get(index)
        .map(|param| param.name.as_str())
        .unwrap_or("")
}

fn part_entries(puppet: &Puppet) -> Vec<ContractEntry> {
    let mut entries = Vec::new();
    for node in &puppet.nodes {
        let hash = match &node.kind {
            NodeKind::Part(part) => {
                let mut digest = FieldDigest::new("torogao-contract/part");
                digest.text(&node.name);
                for vert in &part.mesh.verts {
                    digest.f32(vert.x);
                    digest.f32(vert.y);
                }
                for uv in &part.mesh.uvs {
                    digest.f32(uv.x);
                    digest.f32(uv.y);
                }
                for index in &part.mesh.indices {
                    digest.u64(u64::from(*index));
                }
                digest.f32(part.mesh.origin.x);
                digest.f32(part.mesh.origin.y);
                for slot in &part.texture_slots {
                    digest.opt_index(*slot);
                }
                hash_drawable(&mut digest, node, puppet);
                Some(digest.finish())
            }
            NodeKind::Composite(_) => {
                let mut digest = FieldDigest::new("torogao-contract/composite");
                digest.text(&node.name);
                hash_drawable(&mut digest, node, puppet);
                Some(digest.finish())
            }
            _ => None,
        };
        if let Some(content_hash) = hash {
            entries.push(ContractEntry {
                name: node.name.clone(),
                content_hash,
            });
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

fn hash_drawable(digest: &mut FieldDigest, node: &Node, puppet: &Puppet) {
    let Some(drawable) = node.drawable() else {
        return;
    };
    digest.text(blend_mode_name(drawable.blend_mode));
    for component in drawable.tint {
        digest.f32(component);
    }
    for component in drawable.screen_tint {
        digest.f32(component);
    }
    digest.f32(drawable.opacity);
    digest.f32(drawable.mask_threshold);
    digest.u64(drawable.masks.len() as u64);
    for mask in &drawable.masks {
        digest.text(node_name(puppet, mask.source));
        digest.text(mask_mode_name(mask.mode));
    }
}

fn blend_mode_name(mode: BlendMode) -> &'static str {
    match mode {
        BlendMode::Normal => "normal",
        BlendMode::Multiply => "multiply",
        BlendMode::ColorDodge => "color-dodge",
        BlendMode::LinearDodge => "linear-dodge",
        BlendMode::Screen => "screen",
        BlendMode::ClipToLower => "clip-to-lower",
        BlendMode::SliceFromLower => "slice-from-lower",
    }
}

fn mask_mode_name(mode: MaskMode) -> &'static str {
    match mode {
        MaskMode::Mask => "mask",
        MaskMode::DodgeMask => "dodge-mask",
    }
}

fn axis_entries(puppet: &Puppet) -> Vec<AxisEntry> {
    let mut entries = Vec::new();
    for param in &puppet.params {
        let components: &[(&str, usize)] = if param.is_vec2 {
            &[("x", 0), ("y", 1)]
        } else {
            &[("", 0)]
        };
        for &(suffix, component) in components {
            entries.push(axis_entry(param, suffix, component));
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

fn axis_entry(param: &Param, suffix: &str, component: usize) -> AxisEntry {
    let name = if suffix.is_empty() {
        param.name.clone()
    } else {
        format!("{}.{}", param.name, suffix)
    };
    let points = &param.axis_points[component];
    let (min, max, defaults) = component_values(param, component);
    let mut digest = FieldDigest::new("torogao-contract/axis");
    digest.text(&name);
    digest.f32(min);
    digest.f32(max);
    digest.f32(defaults);
    digest.u64(points.len() as u64);
    for point in points {
        digest.f32(*point);
    }
    digest.u64(param.bindings.len() as u64);
    AxisEntry {
        name,
        keyforms: points.len() as u32,
        content_hash: digest.finish(),
    }
}

fn component_values(param: &Param, component: usize) -> (f32, f32, f32) {
    if component == 0 {
        (param.min.x, param.max.x, param.defaults.x)
    } else {
        (param.min.y, param.max.y, param.defaults.y)
    }
}

fn gesture_entries(puppet: &Puppet) -> Vec<ContractEntry> {
    let mut entries = Vec::new();
    for group in &puppet.swap_groups {
        let mut digest = FieldDigest::new("torogao-contract/swap-group");
        digest.text(&group.name);
        digest.text(param_name(puppet, group.selector));
        for member in &group.members {
            match member {
                None => digest.text(""),
                Some(index) => digest.text(node_name(puppet, *index)),
            }
        }
        entries.push(ContractEntry {
            name: group.name.clone(),
            content_hash: digest.finish(),
        });
    }
    for collection in &puppet.part_sets {
        for set in &collection.sets {
            let mut digest = FieldDigest::new("torogao-contract/part-set");
            digest.text(&collection.name);
            digest.text(&set.name);
            digest.text(param_name(puppet, collection.selector));
            for &(group_index, position) in &set.selections {
                let group = puppet.swap_groups.get(group_index);
                digest.text(group.map(|g| g.name.as_str()).unwrap_or(""));
                digest.u64(position as u64);
                let member_name = group
                    .and_then(|g| g.members.get(position))
                    .copied()
                    .flatten()
                    .map(|index| node_name(puppet, index))
                    .unwrap_or("");
                digest.text(member_name);
            }
            entries.push(ContractEntry {
                name: format!("{}/{}", collection.name, set.name),
                content_hash: digest.finish(),
            });
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

fn physics_entries(puppet: &Puppet) -> Vec<ContractEntry> {
    let mut driven: Vec<(&Node, &str)> = Vec::new();
    for node in &puppet.nodes {
        if let NodeKind::Physics(physics) = &node.kind {
            driven.push((node, param_name(puppet, physics.param)));
        }
    }
    let mut entries = Vec::new();
    for (node, driven_name) in &driven {
        let NodeKind::Physics(physics) = &node.kind else {
            unreachable!("filtered to physics nodes above");
        };
        let collisions = driven
            .iter()
            .filter(|(_, name)| name == driven_name)
            .count();
        let entry_name = if collisions > 1 {
            format!("{driven_name}@{}", node.name)
        } else {
            (*driven_name).to_string()
        };
        let mut digest = FieldDigest::new("torogao-contract/physics");
        digest.text(&entry_name);
        digest.text(&node.name);
        digest.text(driven_name);
        digest.boolean(physics.spring);
        digest.text(map_mode_name(physics.map_mode));
        digest.f32(physics.gravity);
        digest.f32(physics.length);
        digest.f32(physics.frequency);
        digest.f32(physics.angle_damping);
        digest.f32(physics.length_damping);
        digest.f32(physics.output_scale.x);
        digest.f32(physics.output_scale.y);
        digest.boolean(physics.local_only);
        entries.push(ContractEntry {
            name: entry_name,
            content_hash: digest.finish(),
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

fn map_mode_name(mode: PhysicsMapMode) -> &'static str {
    match mode {
        PhysicsMapMode::AngleLength => "angle-length",
        PhysicsMapMode::LengthAngle => "length-angle",
        PhysicsMapMode::Xy => "xy",
        PhysicsMapMode::Yx => "yx",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Vec2;
    use crate::model::{
        Composite, Drawable, Mesh, Node, Param, Part, PartSet, PartSetCollection, PhysicsNode,
        SwapGroup, TransformOffset,
    };

    fn group_node(uuid: u32, name: &str) -> Node {
        Node {
            uuid,
            name: name.to_string(),
            enabled: true,
            zsort: 0.0,
            offset: TransformOffset::default(),
            lock_to_root: false,
            parent: None,
            children: Vec::new(),
            kind: NodeKind::Group,
        }
    }

    fn part_node(uuid: u32, name: &str, seed: f32) -> Node {
        let mut node = group_node(uuid, name);
        node.kind = NodeKind::Part(Part {
            mesh: Mesh {
                verts: vec![
                    Vec2 { x: seed, y: 0.0 },
                    Vec2 { x: 1.0, y: 0.0 },
                    Vec2 { x: 0.0, y: 1.0 },
                ],
                uvs: vec![
                    Vec2 { x: 0.0, y: 0.0 },
                    Vec2 { x: 1.0, y: 0.0 },
                    Vec2 { x: 0.0, y: 1.0 },
                ],
                indices: vec![0, 1, 2],
                origin: Vec2 { x: 0.0, y: 0.0 },
            },
            drawable: Drawable::default(),
            texture_slots: [None, None, None],
        });
        node
    }

    fn scalar_param(uuid: u32, name: &str, points: Vec<f32>) -> Param {
        Param {
            uuid,
            name: name.to_string(),
            is_vec2: false,
            min: Vec2 { x: -1.0, y: 0.0 },
            max: Vec2 { x: 1.0, y: 0.0 },
            defaults: Vec2 { x: 0.0, y: 0.0 },
            axis_points: [points, Vec::new()],
            bindings: Vec::new(),
        }
    }

    /// The fixture build: 3 parts, 4 axes, 2 gestures, 1 physics
    /// output. `with_body = false` is the build with the body part
    /// deleted — the puppet-level planted control.
    fn fixture_puppet(with_body: bool) -> Puppet {
        let mut nodes = vec![
            group_node(0, "root"),
            part_node(1, "hair_front", 0.0),
            part_node(2, "body", 0.5),
            group_node(3, "face_stack"),
            group_node(4, "hair_physics"),
        ];
        nodes[3].kind = NodeKind::Composite(Composite {
            drawable: Drawable::default(),
        });
        nodes[4].kind = NodeKind::Physics(PhysicsNode {
            param: 2,
            spring: true,
            map_mode: PhysicsMapMode::AngleLength,
            gravity: 1.0,
            length: 42.0,
            frequency: 1.6,
            angle_damping: 0.2,
            length_damping: 0.1,
            output_scale: Vec2 { x: 1.0, y: 1.0 },
            local_only: false,
        });
        if !with_body {
            nodes.remove(2);
        }
        let mut look = scalar_param(11, "look", vec![0.0, 1.0]);
        look.is_vec2 = true;
        look.axis_points[1] = vec![0.0, 0.5, 1.0];
        Puppet {
            name: Some("fixture".to_string()),
            version: "1".to_string(),
            pixels_per_meter: 100.0,
            gravity: 1.0,
            nodes,
            params: vec![
                scalar_param(10, "angle_x", vec![0.0, 0.5, 1.0]),
                look,
                scalar_param(12, "hair_sway", vec![0.0, 1.0]),
            ],
            textures: Vec::new(),
            extensions: Vec::new(),
            swap_groups: vec![SwapGroup {
                name: "outfit".to_string(),
                selector: 0,
                members: vec![Some(2), None],
            }],
            constraints: Vec::new(),
            softbody: None,
            skin: None,
            part_sets: vec![PartSetCollection {
                name: "face".to_string(),
                selector: 0,
                sets: vec![PartSet {
                    name: "face01".to_string(),
                    selections: vec![(0, 0)],
                }],
            }],
            sprites: Vec::new(),
            dropped_texture_slots: 0,
            dropped_unsupported_bindings: 0,
            skipped_bindings: 0,
            tga_rle_line_crossings: 0,
        }
    }

    #[test]
    fn manifest_counts_and_names() {
        let manifest = contract_manifest(&fixture_puppet(true));
        assert_eq!(manifest.format, CONTRACT_FORMAT);
        assert_eq!(manifest.puppet, "fixture");
        assert_eq!(
            manifest.counts,
            ContractCounts {
                parts: 3,
                axes: 4,
                gestures: 2,
                physics_outputs: 1
            }
        );
        let part_names: Vec<&str> = manifest.parts.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(part_names, ["body", "face_stack", "hair_front"]);
        let axis_names: Vec<&str> = manifest.axes.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(axis_names, ["angle_x", "hair_sway", "look.x", "look.y"]);
        let look_y = manifest
            .axes
            .iter()
            .find(|a| a.name == "look.y")
            .expect("look.y axis");
        assert_eq!(look_y.keyforms, 3);
        let gesture_names: Vec<&str> = manifest.gestures.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(gesture_names, ["face/face01", "outfit"]);
        assert_eq!(manifest.physics_outputs[0].name, "hair_sway");
        for entry in &manifest.parts {
            assert_eq!(entry.content_hash.len(), 64);
        }
    }

    #[test]
    fn manifest_is_deterministic() {
        let first = contract_manifest(&fixture_puppet(true))
            .to_json()
            .expect("json");
        let second = contract_manifest(&fixture_puppet(true))
            .to_json()
            .expect("json");
        assert_eq!(first, second);
    }

    #[test]
    fn identical_manifests_pass() {
        let manifest = contract_manifest(&fixture_puppet(true));
        assert!(check_contract(&manifest, &manifest).is_empty());
        assert!(gate_contract(&manifest, &manifest).is_ok());
    }

    #[test]
    fn planted_part_loss_at_puppet_level_trips() {
        let registered = contract_manifest(&fixture_puppet(true));
        let shrunk = contract_manifest(&fixture_puppet(false));
        let refusals = check_contract(&registered, &shrunk);
        assert_eq!(
            refusals,
            [ContractRefusal::MissingPart {
                name: "body".to_string()
            }]
        );
        assert_eq!(
            refusals[0].to_string(),
            "part \"body\" present in the registered build is absent in the new build"
        );
    }

    #[test]
    fn planted_part_loss_trips_named_refusal() {
        let registered = contract_manifest(&fixture_puppet(true));
        let mut new = registered.clone();
        new.parts.retain(|e| e.name != "hair_front");
        assert_eq!(
            check_contract(&registered, &new),
            [ContractRefusal::MissingPart {
                name: "hair_front".to_string()
            }]
        );
    }

    #[test]
    fn planted_axis_loss_trips_named_refusal() {
        let registered = contract_manifest(&fixture_puppet(true));
        let mut new = registered.clone();
        new.axes.retain(|e| e.name != "look.y");
        assert_eq!(
            check_contract(&registered, &new),
            [ContractRefusal::MissingAxis {
                name: "look.y".to_string()
            }]
        );
    }

    #[test]
    fn planted_gesture_loss_trips_named_refusal() {
        let registered = contract_manifest(&fixture_puppet(true));
        let mut new = registered.clone();
        new.gestures.retain(|e| e.name != "face/face01");
        assert_eq!(
            check_contract(&registered, &new),
            [ContractRefusal::MissingGesture {
                name: "face/face01".to_string()
            }]
        );
    }

    #[test]
    fn planted_physics_loss_trips_named_refusal() {
        let registered = contract_manifest(&fixture_puppet(true));
        let mut new = registered.clone();
        new.physics_outputs.clear();
        assert_eq!(
            check_contract(&registered, &new),
            [ContractRefusal::MissingPhysicsOutput {
                name: "hair_sway".to_string()
            }]
        );
    }

    #[test]
    fn additions_and_content_changes_are_not_refusals() {
        let registered = contract_manifest(&fixture_puppet(true));
        let mut new = registered.clone();
        new.parts.push(ContractEntry {
            name: "extra_prop".to_string(),
            content_hash: "0".repeat(64),
        });
        new.parts[0].content_hash = "f".repeat(64);
        assert!(check_contract(&registered, &new).is_empty());
    }

    #[test]
    fn json_roundtrip_preserves_the_gate() {
        let manifest = contract_manifest(&fixture_puppet(true));
        let json = manifest.to_json().expect("json");
        let parsed = ContractManifest::from_json(json.as_bytes()).expect("parse");
        assert_eq!(parsed, manifest);
        assert!(check_contract(&parsed, &manifest).is_empty());
    }

    #[test]
    fn malformed_manifests_refuse() {
        let manifest = contract_manifest(&fixture_puppet(true));
        let mut wrong_format = manifest.clone();
        wrong_format.format = "other/9".to_string();
        let json = wrong_format.to_json().expect("json");
        assert!(ContractManifest::from_json(json.as_bytes()).is_err());
        let mut bad_hash = manifest;
        bad_hash.parts[0].content_hash = "not-a-hash".to_string();
        let json = bad_hash.to_json().expect("json");
        assert!(ContractManifest::from_json(json.as_bytes()).is_err());
    }
}
