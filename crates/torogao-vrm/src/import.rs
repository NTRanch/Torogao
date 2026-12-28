//! VRM 1.0 import: the consumption side of this crate.
//!
//! Export writes VRM; until this module, nothing in the estate
//! *consumed* it — a VRM arriving from outside rode the generic
//! GLB seam, which carries extension payloads as opaque JSON, so
//! the spring-bone and meta data were dropped semantically (the
//! read-back validator in [`crate::validate`] checks them and
//! then discards them). Import is the reader that keeps them:
//!
//! - `VRMC_vrm.meta` is carried into the import record
//!   **verbatim** — the parsed JSON object, unaltered. Licence
//!   and permission fields are data here; interpreting them is
//!   not the importer's act.
//! - `VRMC_vrm.humanoid` is reconciled against the model with
//!   the same rule the validator applies (required bones
//!   present, node in range, node name resolves to the claimed
//!   bone) and returned as (VRM name, node, node name) triples.
//! - `VRMC_springBone` is parsed into a checked record (the
//!   same ranges and chain-ancestry rule the exporter enforces)
//!   and **mapped onto torogao's landed physics form**: the
//!   torogao-rig softbody declaration (`ai.qompass.torogao.
//!   softbody`, version 1), whose solver is parameter-compatible
//!   with the VRM SpringBone vocabulary. The mapping:
//!   one VRM spring chain → one softbody region (kind `other` —
//!   VRM carries no region-kind vocabulary) holding that chain;
//!   the region's base parameters are the chain's first joint's
//!   values; per-joint stiffness/drag variation rides the
//!   region's `stiffness_curve` / `drag_curve` multipliers when
//!   representable in the curve range [0, 4]. The chain
//!   `end_offset` the softbody form requires (VRM has no such
//!   field) is derived by the VRM dummy-tail rule: the last
//!   joint's first child node's rest translation, else the last
//!   joint's own rest translation, else the import refuses by
//!   name rather than inventing a tail. The softbody form also
//!   requires each chain to be a direct parent/child run, where
//!   VRM requires only ancestry: a chain that skips levels is
//!   named in the mapping notes and not projected (its data
//!   stays in the verbatim spring record). What the softbody
//!   form cannot express — per-joint gravity and hit-radius
//!   variation, a chain `center`, variation outside the curve
//!   range — is likewise named in [`ImportedVrm::mapping_notes`]
//!   and the values themselves stay in the verbatim spring
//!   record: carried as data, never dropped.
//! - Extensions this importer does not consume are refused by
//!   name, never silently dropped. VRM 0.x (the `VRM`
//!   extension) is refused by name: this crate is VRM 1.0.

use serde_json::{Map, Value};

use crate::bones::{BONE_DEFS, resolve_source_node, torogao_for_vrm};
use crate::error::{VrmError, VrmResult};
use crate::export::VRM_SPEC_VERSION;
use crate::glb::{Census, census, is_ancestor, node_parents, parse_glb};
use crate::spring::RawShape;

/// Extensions this importer consumes. Any other extension named
/// by the file refuses the import by name.
const KNOWN_EXTENSIONS: [&str; 2] = ["VRMC_vrm", "VRMC_springBone"];

/// Softbody target-form bounds (torogao-rig `softbody.rs`):
/// regions in one declaration.
const REGIONS_MAX: usize = 64;
/// Joints in one softbody chain.
const JOINTS_PER_CHAIN_MAX: usize = 32;
/// Collider groups in one softbody declaration.
const COLLIDER_GROUPS_MAX: usize = 32;
/// Colliders in one softbody group.
const COLLIDERS_PER_GROUP_MAX: usize = 64;
/// Largest stiffness / gravity power the softbody form admits.
const SOFTBODY_FORCE_MAX: f32 = 100.0;
/// Largest hit radius the softbody form admits, in metres.
const SOFTBODY_HIT_RADIUS_MAX: f32 = 1.0;
/// Largest per-joint curve multiplier the softbody form admits.
const CURVE_MAX: f32 = 4.0;

/// One imported spring joint: node resolved, parameters checked
/// against the VRM spec's ranges.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedJoint {
    /// The joint's node index.
    pub node: usize,
    /// The joint's node name.
    pub node_name: String,
    /// Collision sphere radius in metres (>= 0).
    pub hit_radius: f32,
    /// Return-to-pose force (>= 0).
    pub stiffness: f32,
    /// Gravitational acceleration scale (>= 0).
    pub gravity_power: f32,
    /// Gravity direction, a 3-vector.
    pub gravity_dir: [f32; 3],
    /// Resistance to velocity (spec range 0.0..=1.0).
    pub drag_force: f32,
}

/// One imported collider: a node plus its shape.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedCollider {
    /// The collider's node index.
    pub node: usize,
    /// The collider's node name.
    pub node_name: String,
    /// The collider shape (sphere or capsule).
    pub shape: RawShape,
}

/// One imported collider group: indices into the spring
/// record's collider list.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedColliderGroup {
    /// The group's name, when the file states one.
    pub name: Option<String>,
    /// Indices into [`ImportedSpring::colliders`].
    pub colliders: Vec<usize>,
}

/// One imported spring chain, joints root first.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedChain {
    /// The chain's name, when the file states one.
    pub name: Option<String>,
    /// The center node index, when the chain declares one.
    pub center: Option<usize>,
    /// Indices into [`ImportedSpring::collider_groups`].
    pub collider_groups: Vec<usize>,
    /// The joints, root first.
    pub joints: Vec<ImportedJoint>,
}

/// The checked `VRMC_springBone` record, verbatim in structure:
/// every value the file stated is here, whether or not the
/// softbody projection below can express it.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedSpring {
    /// The colliders, in file order.
    pub colliders: Vec<ImportedCollider>,
    /// The collider groups, in file order.
    pub collider_groups: Vec<ImportedColliderGroup>,
    /// The spring chains, in file order.
    pub chains: Vec<ImportedChain>,
}

/// One reconciled humanoid bone.
#[derive(Clone, Debug, PartialEq)]
pub struct HumanoidBone {
    /// The VRM `humanBones` key.
    pub vrm: String,
    /// The node index the bone binds.
    pub node: usize,
    /// That node's name in the model.
    pub node_name: String,
}

/// A consumed VRM 1.0 file: the avatar record import produces.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedVrm {
    /// The file's structural census.
    pub census: Census,
    /// Extensions the file declares used, in file order.
    pub extensions_used: Vec<String>,
    /// `VRMC_vrm.meta`, carried verbatim.
    pub meta: Value,
    /// The reconciled humanoid mapping, in file order.
    pub humanoid: Vec<HumanoidBone>,
    /// The checked spring record, when the file carries one.
    pub spring: Option<ImportedSpring>,
    /// The torogao-rig softbody declaration (payload version 1)
    /// the spring record maps onto, when the file carries one.
    pub softbody_payload: Option<Value>,
    /// What the softbody projection could not express, named
    /// one note per loss, in chain order. The values themselves
    /// are in [`ImportedVrm::spring`], verbatim.
    pub mapping_notes: Vec<String>,
}

/// Import a VRM 1.0 file. Refuses, each by name: VRM 0.x, a
/// `specVersion` other than 1.0, any extension this importer
/// does not consume, a meta missing a spec-required field, an
/// unreconciled humanoid, and any spring value outside the
/// ranges the exporter itself enforces.
pub fn import_vrm(bytes: &[u8]) -> VrmResult<ImportedVrm> {
    let glb = parse_glb(bytes)?;
    let report_census = census(&glb);
    let parents = node_parents(&glb.json);
    let node_names = node_names(&glb.json);
    let extensions_used = check_extensions(&glb.json)?;
    let vrm = glb
        .json
        .pointer("/extensions/VRMC_vrm")
        .ok_or_else(|| import_parse("extensions.VRMC_vrm is absent"))?;
    if vrm.get("specVersion").and_then(Value::as_str) != Some(VRM_SPEC_VERSION) {
        let found = vrm
            .get("specVersion")
            .and_then(Value::as_str)
            .unwrap_or("<absent>")
            .to_string();
        return Err(VrmError::UnsupportedVrmVersion { found });
    }
    let meta = check_meta(vrm)?;
    let humanoid = check_humanoid(vrm, &glb.json, &node_names)?;
    let spring = match glb.json.pointer("/extensions/VRMC_springBone") {
        Some(block) => Some(parse_spring(block, &parents, &node_names)?),
        None => None,
    };
    let (softbody_payload, mapping_notes) = match &spring {
        Some(spring) => map_softbody(spring, &glb.json, &parents)?,
        None => (None, Vec::new()),
    };
    Ok(ImportedVrm {
        census: report_census,
        extensions_used,
        meta,
        humanoid,
        spring,
        softbody_payload,
        mapping_notes,
    })
}

/// The importer's structural refusal, one constructor so the
/// wording stays uniform.
fn import_parse(detail: impl Into<String>) -> VrmError {
    VrmError::ImportParse {
        detail: detail.into(),
    }
}

/// Node names in document order (empty string for unnamed).
fn node_names(json: &Value) -> Vec<String> {
    json.get("nodes")
        .and_then(Value::as_array)
        .map(|nodes| {
            nodes
                .iter()
                .map(|node| {
                    node.get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Enumerate every extension the file names — `extensionsUsed`,
/// `extensionsRequired`, and the root `extensions` object — and
/// refuse any this importer does not consume, by name. VRM 0.x
/// is refused as its own named case first.
fn check_extensions(json: &Value) -> VrmResult<Vec<String>> {
    let used: Vec<String> = json
        .get("extensionsUsed")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| entry.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut named: Vec<String> = used.clone();
    if let Some(required) = json.get("extensionsRequired").and_then(Value::as_array) {
        named.extend(
            required
                .iter()
                .filter_map(|e| e.as_str().map(str::to_string)),
        );
    }
    if let Some(object) = json.pointer("/extensions").and_then(Value::as_object) {
        named.extend(object.keys().cloned());
    }
    if named.iter().any(|name| name == "VRM") {
        return Err(VrmError::UnsupportedVrmVersion {
            found: "0.x (the `VRM` extension)".to_string(),
        });
    }
    for name in &named {
        if !KNOWN_EXTENSIONS.contains(&name.as_str()) {
            return Err(VrmError::UnknownExtension { name: name.clone() });
        }
    }
    if !used.iter().any(|name| name == "VRMC_vrm") {
        return Err(import_parse(
            "extensionsUsed does not list VRMC_vrm".to_string(),
        ));
    }
    Ok(used)
}

/// Meta: present, an object, and carrying the fields the VRM
/// spec itself requires. The object is returned verbatim.
fn check_meta(vrm: &Value) -> VrmResult<Value> {
    let meta = vrm
        .get("meta")
        .ok_or_else(|| import_parse("VRMC_vrm.meta is absent"))?;
    if !meta.is_object() {
        return Err(import_parse("VRMC_vrm.meta is not an object"));
    }
    for field in ["name", "authors", "licenseUrl"] {
        if meta.get(field).is_none() {
            return Err(import_parse(format!(
                "meta.{field} is absent (required by the VRM spec)"
            )));
        }
    }
    Ok(meta.clone())
}

/// Humanoid: every required bone present, every node in range,
/// and the node at each index resolving to the claimed bone —
/// the validator's rule, applied as an import refusal.
fn check_humanoid(
    vrm: &Value,
    json: &Value,
    node_names: &[String],
) -> VrmResult<Vec<HumanoidBone>> {
    let bones = vrm
        .pointer("/humanoid/humanBones")
        .and_then(Value::as_object)
        .ok_or_else(|| import_parse("humanoid.humanBones is absent or not an object"))?;
    if bones.is_empty() {
        return Err(import_parse("humanoid.humanBones is empty"));
    }
    let mut missing: Vec<String> = BONE_DEFS
        .iter()
        .filter(|def| def.required && !bones.contains_key(def.vrm))
        .map(|def| def.vrm.to_string())
        .collect();
    if !missing.is_empty() {
        missing.sort_unstable();
        return Err(VrmError::MissingRequiredBones { bones: missing });
    }
    let nodes_len = json
        .get("nodes")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let mut out: Vec<HumanoidBone> = Vec::with_capacity(bones.len());
    for (vrm_name, entry) in bones {
        let Some(torogao) = torogao_for_vrm(vrm_name) else {
            return Err(import_parse(format!(
                "`{vrm_name}` is not a VRM 1.0 humanoid bone name"
            )));
        };
        let node = entry
            .get("node")
            .and_then(Value::as_u64)
            .ok_or_else(|| import_parse(format!("humanoid bone `{vrm_name}` carries no node")))?;
        let node = usize::try_from(node).unwrap_or(usize::MAX);
        if node >= nodes_len {
            return Err(import_parse(format!(
                "humanoid bone `{vrm_name}` node {node} is out of range"
            )));
        }
        let node_name = node_names[node].clone();
        if resolve_source_node(&node_name) != Some(torogao) {
            return Err(import_parse(format!(
                "humanoid bone `{vrm_name}` points at node {node} (`{node_name}`), \
                 which does not resolve to that bone"
            )));
        }
        out.push(HumanoidBone {
            vrm: vrm_name.clone(),
            node,
            node_name,
        });
    }
    Ok(out)
}

/// Read a required f32 field of a spring object, finite-checked.
fn spring_f32(object: &Map<String, Value>, field: &str, owner: &str) -> VrmResult<f32> {
    let raw = object
        .get(field)
        .and_then(Value::as_f64)
        .ok_or_else(|| import_parse(format!("{owner} carries no {field}")))?;
    let value = raw as f32;
    if !raw.is_finite() || !value.is_finite() {
        return Err(VrmError::SpringValueOutOfRange {
            field: field.to_string(),
            owner: owner.to_string(),
            value: raw,
        });
    }
    Ok(value)
}

/// Check a spring scalar against its VRM range.
fn spring_range(value: f32, field: &str, owner: &str, max: Option<f32>) -> VrmResult<f32> {
    let in_range = value >= 0.0 && max.is_none_or(|max| value <= max);
    if !in_range {
        return Err(VrmError::SpringValueOutOfRange {
            field: field.to_string(),
            owner: owner.to_string(),
            value: f64::from(value),
        });
    }
    Ok(value)
}

/// Read a required 3-vector field of a spring object.
fn spring_vec3(object: &Map<String, Value>, field: &str, owner: &str) -> VrmResult<[f32; 3]> {
    let entries = object
        .get(field)
        .and_then(Value::as_array)
        .filter(|entries| entries.len() == 3)
        .ok_or_else(|| import_parse(format!("{owner} carries no {field} 3-vector")))?;
    let mut out = [0.0f32; 3];
    for (slot, entry) in out.iter_mut().zip(entries.iter()) {
        let raw = entry
            .as_f64()
            .ok_or_else(|| import_parse(format!("{owner} {field} carries a non-number")))?;
        let value = raw as f32;
        if !raw.is_finite() || !value.is_finite() {
            return Err(VrmError::SpringValueOutOfRange {
                field: field.to_string(),
                owner: owner.to_string(),
                value: raw,
            });
        }
        *slot = value;
    }
    Ok(out)
}

/// Read a node index field, range-checked against the model.
fn spring_node(object: &Map<String, Value>, owner: &str, nodes_len: usize) -> VrmResult<usize> {
    let raw = object
        .get("node")
        .and_then(Value::as_u64)
        .ok_or_else(|| import_parse(format!("{owner} carries no node index")))?;
    let node = usize::try_from(raw).unwrap_or(usize::MAX);
    if node >= nodes_len {
        return Err(import_parse(format!("{owner} node {node} is out of range")));
    }
    Ok(node)
}

/// Parse and check the whole `VRMC_springBone` block.
fn parse_spring(
    block: &Value,
    parents: &[Option<usize>],
    node_names: &[String],
) -> VrmResult<ImportedSpring> {
    if block.get("specVersion").and_then(Value::as_str) != Some(VRM_SPEC_VERSION) {
        let found = block
            .get("specVersion")
            .and_then(Value::as_str)
            .unwrap_or("<absent>")
            .to_string();
        return Err(VrmError::UnsupportedVrmVersion { found });
    }
    let colliders = parse_colliders(block, node_names)?;
    let collider_groups = parse_collider_groups(block, colliders.len())?;
    let chains = parse_chains(block, parents, node_names, collider_groups.len())?;
    Ok(ImportedSpring {
        colliders,
        collider_groups,
        chains,
    })
}

/// The spring block's colliders.
fn parse_colliders(block: &Value, node_names: &[String]) -> VrmResult<Vec<ImportedCollider>> {
    let Some(entries) = block.get("colliders") else {
        return Ok(Vec::new());
    };
    let entries = entries
        .as_array()
        .ok_or_else(|| import_parse("VRMC_springBone.colliders is not an array"))?;
    let mut out = Vec::with_capacity(entries.len());
    for (i, entry) in entries.iter().enumerate() {
        let owner = format!("collider {i}");
        let object = entry
            .as_object()
            .ok_or_else(|| import_parse(format!("{owner} is not an object")))?;
        let node = spring_node(object, &owner, node_names.len())?;
        let shape_object = object
            .get("shape")
            .and_then(Value::as_object)
            .ok_or_else(|| import_parse(format!("{owner} carries no shape")))?;
        let shape = parse_shape(shape_object, &owner)?;
        out.push(ImportedCollider {
            node,
            node_name: node_names[node].clone(),
            shape,
        });
    }
    Ok(out)
}

/// One collider's shape: exactly one of `sphere` / `capsule`.
fn parse_shape(shape_object: &Map<String, Value>, owner: &str) -> VrmResult<RawShape> {
    let sphere = shape_object.get("sphere").and_then(Value::as_object);
    let capsule = shape_object.get("capsule").and_then(Value::as_object);
    match (sphere, capsule) {
        (Some(shape), None) => Ok(RawShape::Sphere {
            offset: spring_vec3(shape, "offset", owner)?,
            radius: spring_range(spring_f32(shape, "radius", owner)?, "radius", owner, None)?,
        }),
        (None, Some(shape)) => Ok(RawShape::Capsule {
            offset: spring_vec3(shape, "offset", owner)?,
            radius: spring_range(spring_f32(shape, "radius", owner)?, "radius", owner, None)?,
            tail: spring_vec3(shape, "tail", owner)?,
        }),
        _ => Err(import_parse(format!(
            "{owner} shape must carry exactly one of `sphere` / `capsule`"
        ))),
    }
}

/// The spring block's collider groups.
fn parse_collider_groups(
    block: &Value,
    colliders_len: usize,
) -> VrmResult<Vec<ImportedColliderGroup>> {
    let Some(entries) = block.get("colliderGroups") else {
        return Ok(Vec::new());
    };
    let entries = entries
        .as_array()
        .ok_or_else(|| import_parse("VRMC_springBone.colliderGroups is not an array"))?;
    if entries.len() > COLLIDER_GROUPS_MAX {
        return Err(import_parse(format!(
            "collider group count {} exceeds the softbody form's {COLLIDER_GROUPS_MAX}",
            entries.len()
        )));
    }
    let mut out = Vec::with_capacity(entries.len());
    for (i, entry) in entries.iter().enumerate() {
        let owner = format!("collider group {i}");
        let object = entry
            .as_object()
            .ok_or_else(|| import_parse(format!("{owner} is not an object")))?;
        let name = match object.get("name") {
            None => None,
            Some(value) => Some(
                value
                    .as_str()
                    .ok_or_else(|| import_parse(format!("{owner} name is not a string")))?
                    .to_string(),
            ),
        };
        let members = object
            .get("colliders")
            .and_then(Value::as_array)
            .ok_or_else(|| import_parse(format!("{owner} carries no collider list")))?;
        if members.len() > COLLIDERS_PER_GROUP_MAX {
            return Err(import_parse(format!(
                "{owner} carries {} colliders, over the softbody form's \
                 {COLLIDERS_PER_GROUP_MAX} per group",
                members.len()
            )));
        }
        let mut colliders = Vec::with_capacity(members.len());
        for member in members {
            let index = member
                .as_u64()
                .and_then(|raw| usize::try_from(raw).ok())
                .ok_or_else(|| import_parse(format!("{owner} carries a non-index collider")))?;
            if index >= colliders_len {
                return Err(import_parse(format!(
                    "{owner} references collider {index} of {colliders_len}"
                )));
            }
            colliders.push(index);
        }
        out.push(ImportedColliderGroup { name, colliders });
    }
    Ok(out)
}

/// The spring block's chains, chain rule included.
fn parse_chains(
    block: &Value,
    parents: &[Option<usize>],
    node_names: &[String],
    groups_len: usize,
) -> VrmResult<Vec<ImportedChain>> {
    let entries = block
        .get("springs")
        .and_then(Value::as_array)
        .ok_or_else(|| import_parse("VRMC_springBone.springs is absent or not an array"))?;
    if entries.is_empty() || entries.len() > REGIONS_MAX {
        return Err(import_parse(format!(
            "spring chain count {} outside [1, {REGIONS_MAX}] (the softbody form's region bound)",
            entries.len()
        )));
    }
    let mut out = Vec::with_capacity(entries.len());
    for (chain_index, entry) in entries.iter().enumerate() {
        out.push(parse_chain(
            entry,
            chain_index,
            parents,
            node_names,
            groups_len,
        )?);
    }
    Ok(out)
}

/// One spring chain.
fn parse_chain(
    entry: &Value,
    chain_index: usize,
    parents: &[Option<usize>],
    node_names: &[String],
    groups_len: usize,
) -> VrmResult<ImportedChain> {
    let object = entry
        .as_object()
        .ok_or_else(|| import_parse(format!("spring {chain_index} is not an object")))?;
    let name = match object.get("name") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .ok_or_else(|| import_parse(format!("spring {chain_index} name is not a string")))?
                .to_string(),
        ),
    };
    let label = name
        .clone()
        .unwrap_or_else(|| format!("spring {chain_index}"));
    let joint_entries = object
        .get("joints")
        .and_then(Value::as_array)
        .ok_or_else(|| import_parse(format!("spring `{label}` carries no joints")))?;
    if joint_entries.is_empty() || joint_entries.len() > JOINTS_PER_CHAIN_MAX {
        return Err(import_parse(format!(
            "spring `{label}` joint count {} outside [1, {JOINTS_PER_CHAIN_MAX}] \
             (the softbody form's chain bound)",
            joint_entries.len()
        )));
    }
    let mut joints = Vec::with_capacity(joint_entries.len());
    for (joint_index, joint) in joint_entries.iter().enumerate() {
        joints.push(parse_joint(joint, &label, joint_index, node_names)?);
    }
    for (joint_index, joint) in joints.iter().enumerate().skip(1) {
        let has_ancestor = joints[..joint_index]
            .iter()
            .any(|earlier| is_ancestor(parents, earlier.node, joint.node));
        if !has_ancestor {
            return Err(VrmError::SpringChainOrder {
                bone: joint.node_name.clone(),
                chain: label.clone(),
            });
        }
    }
    let mut collider_groups = Vec::new();
    if let Some(groups) = object.get("colliderGroups") {
        let groups = groups.as_array().ok_or_else(|| {
            import_parse(format!("spring `{label}` colliderGroups is not an array"))
        })?;
        for group in groups {
            let index = group
                .as_u64()
                .and_then(|raw| usize::try_from(raw).ok())
                .ok_or_else(|| {
                    import_parse(format!(
                        "spring `{label}` carries a non-index collider group"
                    ))
                })?;
            if index >= groups_len {
                return Err(import_parse(format!(
                    "spring `{label}` references collider group {index} of {groups_len}"
                )));
            }
            collider_groups.push(index);
        }
    }
    let center = match object.get("center") {
        None => None,
        Some(value) => {
            let raw = value.as_u64().ok_or_else(|| {
                import_parse(format!("spring `{label}` center is not a node index"))
            })?;
            let node = usize::try_from(raw).unwrap_or(usize::MAX);
            if node >= node_names.len() {
                return Err(import_parse(format!(
                    "spring `{label}` center node {node} is out of range"
                )));
            }
            Some(node)
        }
    };
    Ok(ImportedChain {
        name,
        center,
        collider_groups,
        joints,
    })
}

/// One spring joint: every parameter required and ranged, as
/// the exporter requires of its own spring records.
fn parse_joint(
    entry: &Value,
    chain_label: &str,
    joint_index: usize,
    node_names: &[String],
) -> VrmResult<ImportedJoint> {
    let owner = format!("spring `{chain_label}` joint {joint_index}");
    let object = entry
        .as_object()
        .ok_or_else(|| import_parse(format!("{owner} is not an object")))?;
    let node = spring_node(object, &owner, node_names.len())?;
    Ok(ImportedJoint {
        node,
        node_name: node_names[node].clone(),
        hit_radius: spring_range(
            spring_f32(object, "hitRadius", &owner)?,
            "hitRadius",
            &owner,
            None,
        )?,
        stiffness: spring_range(
            spring_f32(object, "stiffness", &owner)?,
            "stiffness",
            &owner,
            None,
        )?,
        gravity_power: spring_range(
            spring_f32(object, "gravityPower", &owner)?,
            "gravityPower",
            &owner,
            None,
        )?,
        gravity_dir: spring_vec3(object, "gravityDir", &owner)?,
        drag_force: spring_range(
            spring_f32(object, "dragForce", &owner)?,
            "dragForce",
            &owner,
            Some(1.0),
        )?,
    })
}

/// A node's rest translation (zero when the node states none).
fn node_translation(json: &Value, node: usize) -> [f32; 3] {
    let mut out = [0.0f32; 3];
    if let Some(entries) = json
        .pointer(&format!("/nodes/{node}/translation"))
        .and_then(Value::as_array)
    {
        for (slot, entry) in out.iter_mut().zip(entries.iter()) {
            *slot = entry.as_f64().unwrap_or(0.0) as f32;
        }
    }
    out
}

/// The softbody dummy tail for a chain: the last joint's first
/// child's rest translation, else its own. Zero refuses by name.
fn end_offset(chain: &ImportedChain, json: &Value, label: &str) -> VrmResult<[f32; 3]> {
    let last = chain.joints.last().expect("chains are non-empty");
    let child_tail = json
        .pointer(&format!("/nodes/{}/children/0", last.node))
        .and_then(Value::as_u64)
        .and_then(|child| usize::try_from(child).ok())
        .map(|child| node_translation(json, child));
    let tail = child_tail.unwrap_or_else(|| node_translation(json, last.node));
    if tail.iter().all(|component| *component == 0.0) {
        return Err(import_parse(format!(
            "spring `{label}`: no softbody end_offset can be derived — the last joint \
             (`{}`) has no child node and no rest translation of its own",
            last.node_name
        )));
    }
    Ok(tail)
}

/// The per-joint curve for one parameter: multipliers against
/// the base (first joint) value. `None` when the variation is
/// flat (no curve needed) or unrepresentable — the caller
/// distinguishes by whether any joint differs from the base.
fn curve(values: &[f32], base: f32) -> Option<Vec<f32>> {
    if values.iter().all(|value| *value == base) {
        return None;
    }
    if base <= 0.0 {
        return None;
    }
    let ratios: Vec<f32> = values.iter().map(|value| value / base).collect();
    if ratios.iter().all(|ratio| (0.0..=CURVE_MAX).contains(ratio)) {
        Some(ratios)
    } else {
        None
    }
}

/// Project the checked spring record onto the softbody
/// declaration form. Returns the payload and the mapping notes.
fn map_softbody(
    spring: &ImportedSpring,
    json: &Value,
    parents: &[Option<usize>],
) -> VrmResult<(Option<Value>, Vec<String>)> {
    let mut notes: Vec<String> = Vec::new();
    let (groups_json, group_names) = map_collider_groups(spring, &mut notes)?;
    let mut regions = Vec::with_capacity(spring.chains.len());
    let mut used_region_names: Vec<String> = Vec::new();
    for (chain_index, chain) in spring.chains.iter().enumerate() {
        if let Some(region) = map_region(
            chain,
            chain_index,
            &group_names,
            json,
            parents,
            &mut used_region_names,
            &mut notes,
        )? {
            regions.push(region);
        }
    }
    if regions.is_empty() {
        notes.push(
            "no spring chain projected onto the softbody form; the spring record is \
             carried verbatim in this import alone"
                .to_string(),
        );
        return Ok((None, notes));
    }
    let payload = serde_json::json!({
        "version": 1,
        "regions": regions,
        "collider_groups": groups_json,
    });
    Ok((Some(payload), notes))
}

/// The payload's collider groups, with deterministic generated
/// names where the file left a group unnamed, and one generated
/// group collecting any collider no VRM group claims.
fn map_collider_groups(
    spring: &ImportedSpring,
    notes: &mut Vec<String>,
) -> VrmResult<(Vec<Value>, Vec<String>)> {
    let mut groups_json: Vec<Value> = Vec::with_capacity(spring.collider_groups.len() + 1);
    let mut names: Vec<String> = Vec::with_capacity(spring.collider_groups.len());
    let mut claimed: Vec<bool> = vec![false; spring.colliders.len()];
    for (i, group) in spring.collider_groups.iter().enumerate() {
        let name = match &group.name {
            Some(name) => name.clone(),
            None => {
                let generated = format!("vrm_collider_group_{i}");
                notes.push(format!(
                    "collider group {i} carries no name; the softbody form requires one — \
                     generated `{generated}`"
                ));
                generated
            }
        };
        for member in &group.colliders {
            claimed[*member] = true;
        }
        names.push(name.clone());
        groups_json.push(collider_group_json(name, &group.colliders, spring));
    }
    let ungrouped: Vec<usize> = claimed
        .iter()
        .enumerate()
        .filter(|(_, is_claimed)| !**is_claimed)
        .map(|(index, _)| index)
        .collect();
    if !ungrouped.is_empty() {
        if ungrouped.len() > COLLIDERS_PER_GROUP_MAX {
            return Err(import_parse(format!(
                "{} colliders belong to no VRM collider group, over the softbody form's \
                 {COLLIDERS_PER_GROUP_MAX} per group; they cannot be collected without loss",
                ungrouped.len()
            )));
        }
        notes.push(format!(
            "{} collider(s) belong to no VRM collider group; collected into the generated \
             softbody group `vrm_ungrouped_colliders` so none are dropped",
            ungrouped.len()
        ));
        names.push("vrm_ungrouped_colliders".to_string());
        groups_json.push(collider_group_json(
            "vrm_ungrouped_colliders".to_string(),
            &ungrouped,
            spring,
        ));
    }
    Ok((groups_json, names))
}

/// One payload collider group object.
fn collider_group_json(name: String, members: &[usize], spring: &ImportedSpring) -> Value {
    let colliders: Vec<Value> = members
        .iter()
        .map(|index| {
            let collider = &spring.colliders[*index];
            match collider.shape {
                RawShape::Sphere { offset, radius } => serde_json::json!({
                    "kind": "sphere",
                    "node": collider.node_name,
                    "offset": offset,
                    "radius": radius,
                }),
                RawShape::Capsule {
                    offset,
                    radius,
                    tail,
                } => serde_json::json!({
                    "kind": "capsule",
                    "node": collider.node_name,
                    "offset": offset,
                    "radius": radius,
                    "tail": tail,
                }),
            }
        })
        .collect();
    serde_json::json!({ "name": name, "colliders": colliders })
}

/// One chain → one softbody region, or `None` when the chain
/// is not a direct parent/child run (the softbody form's chain
/// rule, stricter than VRM's ancestry rule): the chain is then
/// named in the notes and carried verbatim, not projected.
#[allow(clippy::too_many_arguments)]
fn map_region(
    chain: &ImportedChain,
    chain_index: usize,
    group_names: &[String],
    json: &Value,
    parents: &[Option<usize>],
    used_region_names: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> VrmResult<Option<Value>> {
    let base = chain.joints.first().expect("chains are non-empty");
    let label = chain
        .name
        .clone()
        .unwrap_or_else(|| format!("spring {chain_index}"));
    for pair in chain.joints.windows(2) {
        if parents[pair[1].node] != Some(pair[0].node) {
            notes.push(format!(
                "spring `{label}`: joints `{}` and `{}` are not direct parent/child; \
                 the softbody form requires direct runs - the chain is carried \
                 verbatim in the spring record and not projected",
                pair[0].node_name, pair[1].node_name
            ));
            return Ok(None);
        }
    }
    let mut region_name = label.clone();
    if used_region_names.contains(&region_name) {
        region_name = format!("{label}_{chain_index}");
        notes.push(format!(
            "spring chain name `{label}` is used by more than one chain; this region is \
             named `{region_name}` (softbody region names are unique)"
        ));
    }
    used_region_names.push(region_name.clone());
    check_softbody_base(base, &label)?;
    let tail = end_offset(chain, json, &label)?;
    let joint_names: Vec<&str> = chain
        .joints
        .iter()
        .map(|joint| joint.node_name.as_str())
        .collect();
    let mut region = serde_json::json!({
        "name": region_name,
        "kind": "other",
        "chains": [{
            "name": label,
            "joints": joint_names,
            "end_offset": tail,
        }],
        "params": {
            "stiffness": base.stiffness,
            "drag": base.drag_force,
            "gravity_power": base.gravity_power,
            "gravity_dir": base.gravity_dir,
            "hit_radius": base.hit_radius,
        },
        "collider_groups": chain
            .collider_groups
            .iter()
            .map(|index| group_names[*index].clone())
            .collect::<Vec<String>>(),
    });
    map_curves(chain, base, &label, &mut region, notes);
    map_variation_notes(chain, base, &label, notes);
    Ok(Some(region))
}

/// The base (first-joint) values must fit the softbody form's
/// own ranges; out-of-form values refuse by name, never clamp.
fn check_softbody_base(base: &ImportedJoint, label: &str) -> VrmResult<()> {
    for (field, value, max) in [
        ("stiffness", base.stiffness, SOFTBODY_FORCE_MAX),
        ("gravity_power", base.gravity_power, SOFTBODY_FORCE_MAX),
        ("hit_radius", base.hit_radius, SOFTBODY_HIT_RADIUS_MAX),
    ] {
        if value > max {
            return Err(import_parse(format!(
                "spring `{label}` first-joint {field} {value} exceeds the softbody form's \
                 bound {max}; refused, not clamped"
            )));
        }
    }
    if base.gravity_dir.iter().all(|component| *component == 0.0) {
        return Err(import_parse(format!(
            "spring `{label}` first-joint gravity_dir is the zero vector; the softbody \
             form requires a direction"
        )));
    }
    Ok(())
}

/// Per-joint stiffness / drag variation → softbody curves, or
/// a named note when the curve form cannot represent it.
fn map_curves(
    chain: &ImportedChain,
    base: &ImportedJoint,
    label: &str,
    region: &mut Value,
    notes: &mut Vec<String>,
) {
    let stiffness: Vec<f32> = chain.joints.iter().map(|joint| joint.stiffness).collect();
    let drag: Vec<f32> = chain.joints.iter().map(|joint| joint.drag_force).collect();
    for (key, field, values, base_value) in [
        ("stiffness_curve", "stiffness", stiffness, base.stiffness),
        ("drag_curve", "drag_force", drag, base.drag_force),
    ] {
        match curve(&values, base_value) {
            Some(ratios) => {
                region[key] = serde_json::json!(ratios);
            }
            None if values.iter().any(|value| *value != base_value) => {
                notes.push(format!(
                    "spring `{label}`: per-joint {field} variation is not representable \
                     in the softbody curve range [0, {CURVE_MAX}] against base {base_value}; \
                     the base value is carried in the region params and the per-joint \
                     values stay in the verbatim spring record"
                ));
            }
            None => {}
        }
    }
}

/// Variation the softbody region form has no per-joint slot
/// for at all, plus the chain center: named, and carried
/// verbatim in the spring record.
fn map_variation_notes(
    chain: &ImportedChain,
    base: &ImportedJoint,
    label: &str,
    notes: &mut Vec<String>,
) {
    if chain.joints.iter().any(|joint| {
        joint.gravity_power != base.gravity_power || joint.gravity_dir != base.gravity_dir
    }) {
        notes.push(format!(
            "spring `{label}`: per-joint gravity variation has no softbody counterpart \
             (one gravity block per region); the first joint's values are carried in the \
             region params and every joint's values stay in the verbatim spring record"
        ));
    }
    if chain
        .joints
        .iter()
        .any(|joint| joint.hit_radius != base.hit_radius)
    {
        notes.push(format!(
            "spring `{label}`: per-joint hit_radius variation has no softbody counterpart \
             (one hit_radius per region); the first joint's value is carried in the region \
             params and every joint's values stay in the verbatim spring record"
        ));
    }
    if let Some(center) = chain.center {
        notes.push(format!(
            "spring `{label}`: center node {center} has no softbody counterpart; carried \
             verbatim in the spring record"
        ));
    }
}
