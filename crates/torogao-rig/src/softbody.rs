//! The softbody system: model-declared spring-bone regions,
//! colliders, garments, and impulse profiles (estate `EXT_SECT`
//! extension `ai.qompass.torogao.softbody`), plus the
//! deterministic fixed-step solver that evaluates them.
//!
//! The declaration is one version-1 JSON payload with two
//! carriers: an INP model's `EXT_SECT` section (parsed by
//! `inp::load_inp` through [`parse_softbody_payload`] +
//! [`resolve_softbody`]) and a GLB's `extensions` object under
//! the same id (the GLB runtime resolves it against the GLB
//! skeleton through the same two functions). Validation is
//! loud, in the estate extension family: malformed payloads and
//! out-of-range values refuse as TRG-EXT-001, unresolved
//! references as TRG-EXT-002, semantic violations as
//! TRG-EXT-003 — never counted drops.
//!
//! The solver is a world-space Verlet chain integrator,
//! parameter-compatible with the VRM SpringBone vocabulary
//! (the estate's interop reference of record), with the two
//! deliberate determinism deviations the PLAN records: a fixed
//! step of [`FIXED_STEP`] seconds instead of per-frame delta
//! time, and declaration order as the chain/joint/collider
//! iteration order where the reference leaves order undefined.
//! All state evolution is a pure function of the step count and
//! the tick-tagged inputs (posed world matrices, queued impulse
//! events): the same script run twice produces bit-identical
//! joint outputs.
//!
//! Solver contract for callers: each step reads the posed world
//! matrix of every node the declaration references (chain roots'
//! parents and collider nodes) from the caller's slice, indexed
//! by the same node arena the declaration resolved against.
//! Colliders ride *posed* nodes; a collider bound to a chain
//! joint reads that joint's posed (pre-softbody) matrix.

use std::ops::{Add, Mul, Sub};

use serde_json::Value;

use crate::error::RigError;
use crate::math::{Mat4, Quat, Vec3};
use crate::model::{
    ColliderGroup, DentSpec, FluidParams, GarmentEnvelope, GarmentSet, ImpulseProfile,
    ImpulseTarget, LactationDecl, PsdLink, ReactionDecl, ReactionProfile, RegionKind, RegionParams,
    SoftbodyChain, SoftbodyCollider, SoftbodyDecl, SoftbodyRegion, SwapGroup,
};

/// The estate softbody extension section name, in the same
/// `EXT_SECT` namespace as the swap-group and constraints
/// sections: `ai.qompass.torogao.softbody`.
pub const SOFTBODY_EXTENSION: &str = "ai.qompass.torogao.softbody";

/// Region count cap.
const REGIONS_MAX: usize = 64;
/// Chains-per-region cap.
const CHAINS_PER_REGION_MAX: usize = 16;
/// Joints-per-chain cap.
const JOINTS_PER_CHAIN_MAX: usize = 32;
/// Collider-group count cap.
const COLLIDER_GROUPS_MAX: usize = 32;
/// Colliders-per-group cap.
const COLLIDERS_PER_GROUP_MAX: usize = 64;
/// Garment count cap.
const GARMENTS_MAX: usize = 64;
/// Impulse-profile count cap.
const IMPULSE_PROFILES_MAX: usize = 32;
/// Push-out depth (metres) at which a region's contact factor
/// saturates.
const CONTACT_DEPTH_REF: f32 = 0.01;
/// Impulse magnitude (m/s) at which a dent reaches weight 1
/// before its profile scale.
const DENT_MAGNITUDE_REF: f32 = 2.0;

// ---------------------------------------------------------------------
// Name-stage declaration (parsed, not yet resolved)
// ---------------------------------------------------------------------

/// A softbody declaration as parsed from the payload: every
/// reference is still a name. [`resolve_softbody`] binds the
/// names against a skeleton.
#[derive(Debug, Clone, PartialEq)]
pub struct SoftbodyDeclNames {
    /// Regions, in declaration order.
    pub regions: Vec<RegionNames>,
    /// Collider groups, in declaration order.
    pub collider_groups: Vec<ColliderGroupNames>,
    /// Garments, in declaration order.
    pub garments: Vec<GarmentNames>,
    /// Impulse profiles, in declaration order.
    pub impulse_profiles: Vec<ImpulseProfileNames>,
    /// The lactation block, when present.
    pub lactation: Option<LactationNames>,
    /// The reaction block, when present.
    pub reaction: Option<ReactionDecl>,
}

/// One region at the name stage.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionNames {
    /// Region name.
    pub name: String,
    /// Region kind.
    pub kind: RegionKind,
    /// Chains, in declaration order.
    pub chains: Vec<ChainNames>,
    /// Authored parameter block (defaults filled per kind).
    pub params: RegionParams,
    /// Optional per-joint stiffness multipliers.
    pub stiffness_curve: Option<Vec<f32>>,
    /// Optional per-joint drag multipliers.
    pub drag_curve: Option<Vec<f32>>,
    /// Collider group names this region collides with.
    pub collider_groups: Vec<String>,
    /// Size scalar in [0, 1].
    pub size_norm: f32,
    /// Firmness scalar in [0, 1].
    pub firmness: f32,
    /// PSD links (tranche 2), when the region declares them.
    pub psd: Option<PsdLink>,
}

/// One chain at the name stage.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainNames {
    /// Chain name (unique per region).
    pub name: String,
    /// Joint node names, root first.
    pub joints: Vec<String>,
    /// The last joint's tail offset in its local space.
    pub end_offset: Vec3,
}

/// One collider group at the name stage.
#[derive(Debug, Clone, PartialEq)]
pub struct ColliderGroupNames {
    /// Group name.
    pub name: String,
    /// Colliders, in declaration order.
    pub colliders: Vec<ColliderNames>,
}

/// One collider at the name stage.
#[derive(Debug, Clone, PartialEq)]
pub enum ColliderNames {
    /// Sphere on a named node.
    Sphere {
        /// Node name.
        node: String,
        /// Centre offset, node-local.
        offset: Vec3,
        /// Radius, metres.
        radius: f32,
    },
    /// Capsule on a named node.
    Capsule {
        /// Node name.
        node: String,
        /// Segment start, node-local.
        offset: Vec3,
        /// Segment end, node-local.
        tail: Vec3,
        /// Radius, metres.
        radius: f32,
    },
    /// Half-space plane on a named node.
    Plane {
        /// Node name.
        node: String,
        /// A point on the plane, node-local.
        offset: Vec3,
        /// Plane normal, node-local (unit length).
        normal: Vec3,
    },
}

/// One garment at the name stage.
#[derive(Debug, Clone, PartialEq)]
pub struct GarmentNames {
    /// Garment name.
    pub name: String,
    /// Swap-group name, when bound.
    pub swap_group: Option<String>,
    /// Member index within the swap group, when bound.
    pub member: Option<usize>,
    /// True for the unbound default garment.
    pub default: bool,
    /// Envelopes, in declaration order.
    pub envelopes: Vec<EnvelopeNames>,
}

/// One garment envelope at the name stage.
#[derive(Debug, Clone, PartialEq)]
pub struct EnvelopeNames {
    /// Target region name, when named.
    pub region: Option<String>,
    /// Target region kind, when kind-wide.
    pub region_kind: Option<RegionKind>,
    /// Limit-angle multiplier.
    pub amplitude: f32,
    /// Stiffness multiplier.
    pub stiffness: f32,
    /// Drag multiplier.
    pub damping: f32,
}

/// One impulse profile at the name stage.
#[derive(Debug, Clone, PartialEq)]
pub struct ImpulseProfileNames {
    /// Profile name.
    pub name: String,
    /// Kick targets.
    pub targets: Vec<TargetNames>,
    /// Dent entries.
    pub dent: Vec<DentNames>,
}

/// One impulse target at the name stage.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetNames {
    /// Target region name, when named.
    pub region: Option<String>,
    /// Target region kind, when kind-wide.
    pub region_kind: Option<RegionKind>,
    /// Kick scale.
    pub scale: f32,
}

/// One dent entry at the name stage.
#[derive(Debug, Clone, PartialEq)]
pub struct DentNames {
    /// Target region name, when named.
    pub region: Option<String>,
    /// Target region kind, when kind-wide.
    pub region_kind: Option<RegionKind>,
    /// Dent weight scale.
    pub scale: f32,
    /// Decay span, seconds.
    pub decay_s: f32,
}

/// The lactation block at the name stage.
#[derive(Debug, Clone, PartialEq)]
pub struct LactationNames {
    /// Left anchor node name.
    pub anchor_left: String,
    /// Right anchor node name.
    pub anchor_right: String,
    /// Fullness morph name.
    pub fullness_morph: String,
    /// Letdown morph name.
    pub letdown_morph: String,
    /// Droplet morph name.
    pub droplet_morph: String,
    /// Wetness channel name.
    pub wetness_channel: String,
    /// Fluid parameters (defaults filled).
    pub fluid: FluidParams,
}

// ---------------------------------------------------------------------
// Payload parsing (TRG-EXT-001 discipline; no model access)
// ---------------------------------------------------------------------

fn malformed(why: String) -> RigError {
    RigError::new("TRG-EXT-001", format!("softbody payload: {why}"))
}

fn semantic(why: String) -> RigError {
    RigError::new("TRG-EXT-003", format!("softbody declaration: {why}"))
}

fn as_object<'a>(
    value: &'a Value,
    what: &str,
) -> Result<&'a serde_json::Map<String, Value>, RigError> {
    value
        .as_object()
        .ok_or_else(|| malformed(format!("{what} is not an object")))
}

fn req_str(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<String, RigError> {
    obj.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| malformed(format!("{what} without a non-empty \"{key}\"")))
}

fn opt_str(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Option<String>, RigError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| malformed(format!("{what} \"{key}\" must be a non-empty string"))),
    }
}

fn opt_f32(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Option<f32>, RigError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let v = value
                .as_f64()
                .ok_or_else(|| malformed(format!("{what} \"{key}\" must be a number")))?;
            let v = v as f32;
            if v.is_finite() {
                Ok(Some(v))
            } else {
                Err(malformed(format!("{what} \"{key}\" must be finite")))
            }
        }
    }
}

fn req_f32(obj: &serde_json::Map<String, Value>, key: &str, what: &str) -> Result<f32, RigError> {
    opt_f32(obj, key, what)?.ok_or_else(|| malformed(format!("{what} without a \"{key}\"")))
}

fn opt_vec3(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Option<Vec3>, RigError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let arr = value.as_array().filter(|a| a.len() == 3).ok_or_else(|| {
                malformed(format!("{what} \"{key}\" must be an array of 3 numbers"))
            })?;
            let mut c = [0.0f32; 3];
            for (i, component) in arr.iter().enumerate() {
                let v = component.as_f64().ok_or_else(|| {
                    malformed(format!("{what} \"{key}\" must be an array of 3 numbers"))
                })?;
                let v = v as f32;
                if !v.is_finite() {
                    return Err(malformed(format!("{what} \"{key}\" must be finite")));
                }
                c[i] = v;
            }
            Ok(Some(Vec3::new(c[0], c[1], c[2])))
        }
    }
}

fn opt_curve(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Option<Vec<f32>>, RigError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let arr = value.as_array().ok_or_else(|| {
                malformed(format!("{what} \"{key}\" must be an array of numbers"))
            })?;
            let mut out = Vec::with_capacity(arr.len());
            for component in arr {
                let v = component.as_f64().ok_or_else(|| {
                    malformed(format!("{what} \"{key}\" must be an array of numbers"))
                })?;
                let v = v as f32;
                if !v.is_finite() || !(0.0..=4.0).contains(&v) {
                    return Err(malformed(format!(
                        "{what} \"{key}\" entries must be finite and within [0, 4]"
                    )));
                }
                out.push(v);
            }
            Ok(Some(out))
        }
    }
}

fn check_range(value: f32, min: f32, max: f32, what: &str, key: &str) -> Result<f32, RigError> {
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(malformed(format!(
            "{what} \"{key}\" {value} outside [{min}, {max}]"
        )))
    }
}

/// Parse the softbody payload (the bytes of the `EXT_SECT`
/// section, or of the GLB `extensions` value) into the
/// name-stage declaration. Only payload-local validation runs
/// here: structure, types, ranges, closed vocabularies, and
/// curve/chain length agreement. Reference resolution is
/// [`resolve_softbody`]'s.
pub fn parse_softbody_payload(payload: &[u8]) -> Result<SoftbodyDeclNames, RigError> {
    let text = std::str::from_utf8(payload).map_err(|e| malformed(format!("not UTF-8: {e}")))?;
    let doc: Value = serde_json::from_str(text).map_err(|e| malformed(format!("not JSON: {e}")))?;
    let doc = as_object(&doc, "softbody payload root")?;
    match doc.get("version").and_then(Value::as_u64) {
        Some(1) => {}
        _ => return Err(malformed("\"version\" must be 1".to_owned())),
    }
    let regions = parse_regions(doc)?;
    let collider_groups = parse_collider_groups(doc)?;
    let garments = parse_garments(doc)?;
    let impulse_profiles = parse_impulse_profiles(doc)?;
    let lactation = parse_lactation(doc)?;
    let reaction = parse_reaction(doc)?;
    Ok(SoftbodyDeclNames {
        regions,
        collider_groups,
        garments,
        impulse_profiles,
        lactation,
        reaction,
    })
}

fn parse_regions(doc: &serde_json::Map<String, Value>) -> Result<Vec<RegionNames>, RigError> {
    let values = doc
        .get("regions")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("\"regions\" must be an array".to_owned()))?;
    if values.len() > REGIONS_MAX {
        return Err(malformed("region count exceeds cap".to_owned()));
    }
    let mut regions: Vec<RegionNames> = Vec::with_capacity(values.len());
    for value in values {
        let obj = as_object(value, "region")?;
        let name = req_str(obj, "name", "region")?;
        if regions.iter().any(|r| r.name == name) {
            return Err(malformed(format!("duplicate region name '{name}'")));
        }
        let kind_name = req_str(obj, "kind", "region")?;
        let kind = RegionKind::from_name(&kind_name)
            .ok_or_else(|| malformed(format!("region '{name}' has unknown kind '{kind_name}'")))?;
        let what = format!("region '{name}'");
        let chain_values = obj
            .get("chains")
            .and_then(Value::as_array)
            .ok_or_else(|| malformed(format!("{what} without a \"chains\" array")))?;
        if chain_values.is_empty() || chain_values.len() > CHAINS_PER_REGION_MAX {
            return Err(malformed(format!(
                "{what} chain count outside [1, {CHAINS_PER_REGION_MAX}]"
            )));
        }
        let mut chains: Vec<ChainNames> = Vec::with_capacity(chain_values.len());
        for chain_value in chain_values {
            let cobj = as_object(chain_value, "chain")?;
            let chain_name = req_str(cobj, "name", "chain")?;
            if chains.iter().any(|c| c.name == chain_name) {
                return Err(malformed(format!(
                    "{what} duplicate chain name '{chain_name}'"
                )));
            }
            let joint_values = cobj
                .get("joints")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    malformed(format!("chain '{chain_name}' without a \"joints\" array"))
                })?;
            if joint_values.is_empty() || joint_values.len() > JOINTS_PER_CHAIN_MAX {
                return Err(malformed(format!(
                    "chain '{chain_name}' joint count outside [1, {JOINTS_PER_CHAIN_MAX}]"
                )));
            }
            let mut joints = Vec::with_capacity(joint_values.len());
            for joint_value in joint_values {
                let joint = joint_value
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        malformed(format!("chain '{chain_name}' joint is not a node name"))
                    })?;
                joints.push(joint.to_owned());
            }
            let end_offset = opt_vec3(cobj, "end_offset", "chain")?.ok_or_else(|| {
                malformed(format!("chain '{chain_name}' without an \"end_offset\""))
            })?;
            if end_offset.length() < 1e-9 {
                return Err(semantic(format!(
                    "chain '{chain_name}' has a zero-length end_offset"
                )));
            }
            chains.push(ChainNames {
                name: chain_name,
                joints,
                end_offset,
            });
        }
        let mut params = kind.default_params();
        if let Some(params_value) = obj.get("params") {
            let pobj = as_object(params_value, "region params")?;
            if let Some(v) = opt_f32(pobj, "stiffness", &what)? {
                params.stiffness = check_range(v, 0.0, 100.0, &what, "stiffness")?;
            }
            if let Some(v) = opt_f32(pobj, "drag", &what)? {
                params.drag = check_range(v, 0.0, 1.0, &what, "drag")?;
            }
            if let Some(v) = opt_f32(pobj, "gravity_power", &what)? {
                params.gravity_power = check_range(v, 0.0, 100.0, &what, "gravity_power")?;
            }
            if let Some(v) = opt_vec3(pobj, "gravity_dir", &what)? {
                if v.length() < 1e-9 {
                    return Err(semantic(format!("{what} has a zero gravity_dir")));
                }
                params.gravity_dir = v.normalize();
            }
            if let Some(v) = opt_f32(pobj, "hit_radius", &what)? {
                params.hit_radius = check_range(v, 0.0, 1.0, &what, "hit_radius")?;
            }
            if let Some(v) = opt_f32(pobj, "limit_angle_deg", &what)? {
                params.limit_angle_deg = check_range(v, 0.01, 180.0, &what, "limit_angle_deg")?;
            }
            if let Some(v) = opt_f32(pobj, "inert", &what)? {
                params.inert = check_range(v, 0.0, 1.0, &what, "inert")?;
            }
        }
        let stiffness_curve = opt_curve(obj, "stiffness_curve", &what)?;
        let drag_curve = opt_curve(obj, "drag_curve", &what)?;
        for (curve, key) in [
            (&stiffness_curve, "stiffness_curve"),
            (&drag_curve, "drag_curve"),
        ] {
            if let Some(curve) = curve {
                if chains.iter().any(|c| c.joints.len() != curve.len()) {
                    return Err(malformed(format!(
                        "{what} \"{key}\" length {} must equal every chain's joint count",
                        curve.len()
                    )));
                }
            }
        }
        let mut collider_groups = Vec::new();
        if let Some(group_values) = obj.get("collider_groups") {
            let group_values = group_values.as_array().ok_or_else(|| {
                malformed(format!(
                    "{what} \"collider_groups\" must be an array of names"
                ))
            })?;
            for group_value in group_values {
                let group = group_value
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| malformed(format!("{what} collider group is not a name")))?;
                collider_groups.push(group.to_owned());
            }
        }
        let size_norm = match opt_f32(obj, "size_norm", &what)? {
            Some(v) => check_range(v, 0.0, 1.0, &what, "size_norm")?,
            None => 0.5,
        };
        let firmness = match opt_f32(obj, "firmness", &what)? {
            Some(v) => check_range(v, 0.0, 1.0, &what, "firmness")?,
            None => 0.5,
        };
        let psd = parse_psd(obj, &what)?;
        regions.push(RegionNames {
            name,
            kind,
            chains,
            params,
            stiffness_curve,
            drag_curve,
            collider_groups,
            size_norm,
            firmness,
            psd,
        });
    }
    Ok(regions)
}

/// Parse one region's optional `psd` block (tranche 2, additive
/// inside version 1: payloads without it parse exactly as
/// before). A present block must name at least one morph;
/// envelopes are metres in (0, 0.2] and default to the fleet
/// starting envelopes (press 40 mm, seat 30 mm) when a family
/// names a morph without stating its envelope.
fn parse_psd(
    obj: &serde_json::Map<String, Value>,
    what: &str,
) -> Result<Option<PsdLink>, RigError> {
    let Some(value) = obj.get("psd") else {
        return Ok(None);
    };
    let pobj = as_object(value, "region psd")?;
    let press_morph = opt_str(pobj, "press_morph", what)?;
    let seat_morph = opt_str(pobj, "seat_morph", what)?;
    if press_morph.is_none() && seat_morph.is_none() {
        return Err(malformed(format!(
            "{what} \"psd\" block names no morph (press_morph / seat_morph)"
        )));
    }
    let press_max_depth_m = match opt_f32(pobj, "press_max_depth_m", what)? {
        Some(v) => check_range(v, 0.001, 0.2, what, "press_max_depth_m")?,
        None => 0.04,
    };
    let seat_max_depth_m = match opt_f32(pobj, "seat_max_depth_m", what)? {
        Some(v) => check_range(v, 0.001, 0.2, what, "seat_max_depth_m")?,
        None => 0.03,
    };
    Ok(Some(PsdLink {
        press_morph,
        seat_morph,
        press_max_depth_m,
        seat_max_depth_m,
    }))
}

/// The PSD weight law (PLAN SS9.2 as adopted, tranche-2 binding):
/// per family, `weight = clamp(measured_depth / max_depth)`;
/// the envelope excess is the largest per-family overshoot in
/// millimetres, 0 when in envelope. Pure and deterministic;
/// the sim's region state and the proof gates share it. A
/// region without a PSD link (or without a morph for the
/// family) reads weight 0 and contributes no excess.
pub fn psd_weights(
    link: Option<&PsdLink>,
    press_depth_m: f32,
    seat_depth_m: f32,
) -> (f32, f32, f32) {
    let Some(link) = link else {
        return (0.0, 0.0, 0.0);
    };
    let mut excess_m = 0.0f32;
    let press_weight = if link.press_morph.is_some() {
        excess_m = excess_m.max(press_depth_m - link.press_max_depth_m);
        (press_depth_m / link.press_max_depth_m).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let seat_weight = if link.seat_morph.is_some() {
        excess_m = excess_m.max(seat_depth_m - link.seat_max_depth_m);
        (seat_depth_m / link.seat_max_depth_m).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (press_weight, seat_weight, excess_m.max(0.0) * 1000.0)
}

/// Resolve a declaration's PSD morph names against a GLB
/// carrier's morph target names (the GLB-side reference rule of
/// PLAN SS3: morph names are carried in the declaration and
/// resolved by the GLB runtime). An unresolvable name refuses
/// as TRG-EXT-002, naming the region and the morph.
pub fn validate_psd_morphs(decl: &SoftbodyDeclNames, morph_names: &[&str]) -> Result<(), RigError> {
    for region in &decl.regions {
        let Some(link) = &region.psd else {
            continue;
        };
        for morph in [&link.press_morph, &link.seat_morph].into_iter().flatten() {
            if !morph_names.contains(&morph.as_str()) {
                return Err(RigError::new(
                    "TRG-EXT-002",
                    format!(
                        "softbody region '{}' PSD morph '{morph}' not found in carrier morph targets",
                        region.name
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn parse_collider_groups(
    doc: &serde_json::Map<String, Value>,
) -> Result<Vec<ColliderGroupNames>, RigError> {
    let Some(values) = doc.get("collider_groups") else {
        return Ok(Vec::new());
    };
    let values = values
        .as_array()
        .ok_or_else(|| malformed("\"collider_groups\" must be an array".to_owned()))?;
    if values.len() > COLLIDER_GROUPS_MAX {
        return Err(malformed("collider group count exceeds cap".to_owned()));
    }
    let mut groups: Vec<ColliderGroupNames> = Vec::with_capacity(values.len());
    for value in values {
        let obj = as_object(value, "collider group")?;
        let name = req_str(obj, "name", "collider group")?;
        if groups.iter().any(|g| g.name == name) {
            return Err(malformed(format!("duplicate collider group name '{name}'")));
        }
        let what = format!("collider group '{name}'");
        let collider_values = obj
            .get("colliders")
            .and_then(Value::as_array)
            .ok_or_else(|| malformed(format!("{what} without a \"colliders\" array")))?;
        if collider_values.len() > COLLIDERS_PER_GROUP_MAX {
            return Err(malformed(format!("{what} collider count exceeds cap")));
        }
        let mut colliders = Vec::with_capacity(collider_values.len());
        for collider_value in collider_values {
            let cobj = as_object(collider_value, "collider")?;
            let kind = req_str(cobj, "kind", "collider")?;
            let node = req_str(cobj, "node", "collider")?;
            let offset = opt_vec3(cobj, "offset", "collider")?.unwrap_or(Vec3::ZERO);
            let collider = match kind.as_str() {
                "sphere" => {
                    let radius = req_f32(cobj, "radius", "sphere collider")?;
                    check_range(radius, 0.000_001, 10.0, "sphere collider", "radius")?;
                    ColliderNames::Sphere {
                        node,
                        offset,
                        radius,
                    }
                }
                "capsule" => {
                    let radius = req_f32(cobj, "radius", "capsule collider")?;
                    check_range(radius, 0.000_001, 10.0, "capsule collider", "radius")?;
                    let tail = opt_vec3(cobj, "tail", "capsule collider")?.ok_or_else(|| {
                        malformed("capsule collider without a \"tail\"".to_owned())
                    })?;
                    if tail.sub(offset).length() < 1e-9 {
                        return Err(semantic(
                            "capsule collider has a zero-length segment".to_owned(),
                        ));
                    }
                    ColliderNames::Capsule {
                        node,
                        offset,
                        tail,
                        radius,
                    }
                }
                "plane" => {
                    let normal = opt_vec3(cobj, "normal", "plane collider")?.ok_or_else(|| {
                        malformed("plane collider without a \"normal\"".to_owned())
                    })?;
                    if normal.length() < 1e-9 {
                        return Err(semantic("plane collider has a zero normal".to_owned()));
                    }
                    ColliderNames::Plane {
                        node,
                        offset,
                        normal: normal.normalize(),
                    }
                }
                _ => return Err(malformed(format!("unknown collider kind '{kind}'"))),
            };
            colliders.push(collider);
        }
        groups.push(ColliderGroupNames { name, colliders });
    }
    Ok(groups)
}

fn parse_target_ref(
    obj: &serde_json::Map<String, Value>,
    what: &str,
) -> Result<(Option<String>, Option<RegionKind>), RigError> {
    let region = opt_str(obj, "region", what)?;
    let kind =
        match opt_str(obj, "region_kind", what)? {
            Some(kind_name) => Some(RegionKind::from_name(&kind_name).ok_or_else(|| {
                malformed(format!("{what} has unknown region_kind '{kind_name}'"))
            })?),
            None => None,
        };
    if region.is_some() == kind.is_some() {
        return Err(malformed(format!(
            "{what} must name exactly one of \"region\" / \"region_kind\""
        )));
    }
    Ok((region, kind))
}

fn parse_garments(doc: &serde_json::Map<String, Value>) -> Result<Vec<GarmentNames>, RigError> {
    let Some(values) = doc.get("garments") else {
        return Ok(Vec::new());
    };
    let values = values
        .as_array()
        .ok_or_else(|| malformed("\"garments\" must be an array".to_owned()))?;
    if values.len() > GARMENTS_MAX {
        return Err(malformed("garment count exceeds cap".to_owned()));
    }
    let mut garments: Vec<GarmentNames> = Vec::with_capacity(values.len());
    for value in values {
        let obj = as_object(value, "garment")?;
        let name = req_str(obj, "name", "garment")?;
        if garments.iter().any(|g| g.name == name) {
            return Err(malformed(format!("duplicate garment name '{name}'")));
        }
        let what = format!("garment '{name}'");
        let swap_group = opt_str(obj, "swap_group", &what)?;
        let member = match obj.get("member") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .ok_or_else(|| malformed(format!("{what} \"member\" must be a member index")))?
                    as usize,
            ),
        };
        if swap_group.is_some() != member.is_some() {
            return Err(malformed(format!(
                "{what} must carry \"swap_group\" and \"member\" together"
            )));
        }
        let default = match obj.get("default") {
            None | Some(Value::Null) => false,
            Some(value) => value
                .as_bool()
                .ok_or_else(|| malformed(format!("{what} \"default\" must be a boolean")))?,
        };
        if default && swap_group.is_some() {
            return Err(malformed(format!(
                "{what} is bound to a swap group and cannot be the default"
            )));
        }
        let mut envelopes = Vec::new();
        if let Some(envelope_values) = obj.get("envelopes") {
            let envelope_values = envelope_values
                .as_array()
                .ok_or_else(|| malformed(format!("{what} \"envelopes\" must be an array")))?;
            for envelope_value in envelope_values {
                let eobj = as_object(envelope_value, "garment envelope")?;
                let (region, region_kind) = parse_target_ref(eobj, "garment envelope")?;
                let amplitude = match opt_f32(eobj, "amplitude", "garment envelope")? {
                    Some(v) => check_range(v, 0.0, 4.0, "garment envelope", "amplitude")?,
                    None => 1.0,
                };
                let stiffness = match opt_f32(eobj, "stiffness", "garment envelope")? {
                    Some(v) => check_range(v, 0.0, 4.0, "garment envelope", "stiffness")?,
                    None => 1.0,
                };
                let damping = match opt_f32(eobj, "damping", "garment envelope")? {
                    Some(v) => check_range(v, 0.0, 4.0, "garment envelope", "damping")?,
                    None => 1.0,
                };
                envelopes.push(EnvelopeNames {
                    region,
                    region_kind,
                    amplitude,
                    stiffness,
                    damping,
                });
            }
        }
        garments.push(GarmentNames {
            name,
            swap_group,
            member,
            default,
            envelopes,
        });
    }
    Ok(garments)
}

fn parse_impulse_profiles(
    doc: &serde_json::Map<String, Value>,
) -> Result<Vec<ImpulseProfileNames>, RigError> {
    let Some(values) = doc.get("impulse_profiles") else {
        return Ok(Vec::new());
    };
    let values = values
        .as_array()
        .ok_or_else(|| malformed("\"impulse_profiles\" must be an array".to_owned()))?;
    if values.len() > IMPULSE_PROFILES_MAX {
        return Err(malformed("impulse profile count exceeds cap".to_owned()));
    }
    let mut profiles: Vec<ImpulseProfileNames> = Vec::with_capacity(values.len());
    for value in values {
        let obj = as_object(value, "impulse profile")?;
        let name = req_str(obj, "name", "impulse profile")?;
        if profiles.iter().any(|p| p.name == name) {
            return Err(malformed(format!(
                "duplicate impulse profile name '{name}'"
            )));
        }
        let what = format!("impulse profile '{name}'");
        let mut targets = Vec::new();
        if let Some(target_values) = obj.get("targets") {
            let target_values = target_values
                .as_array()
                .ok_or_else(|| malformed(format!("{what} \"targets\" must be an array")))?;
            for target_value in target_values {
                let tobj = as_object(target_value, "impulse target")?;
                let (region, region_kind) = parse_target_ref(tobj, "impulse target")?;
                let scale = match opt_f32(tobj, "scale", "impulse target")? {
                    Some(v) => check_range(v, 0.0, 100.0, "impulse target", "scale")?,
                    None => 1.0,
                };
                targets.push(TargetNames {
                    region,
                    region_kind,
                    scale,
                });
            }
        }
        let mut dent = Vec::new();
        if let Some(dent_values) = obj.get("dent") {
            let dent_values = dent_values
                .as_array()
                .ok_or_else(|| malformed(format!("{what} \"dent\" must be an array")))?;
            for dent_value in dent_values {
                let dobj = as_object(dent_value, "dent entry")?;
                let (region, region_kind) = parse_target_ref(dobj, "dent entry")?;
                let scale = match opt_f32(dobj, "scale", "dent entry")? {
                    Some(v) => check_range(v, 0.0, 100.0, "dent entry", "scale")?,
                    None => 1.0,
                };
                let decay_s = match opt_f32(dobj, "decay_s", "dent entry")? {
                    Some(v) => check_range(v, 0.01, 10.0, "dent entry", "decay_s")?,
                    None => 0.3,
                };
                dent.push(DentNames {
                    region,
                    region_kind,
                    scale,
                    decay_s,
                });
            }
        }
        if targets.is_empty() && dent.is_empty() {
            return Err(malformed(format!(
                "{what} declares neither targets nor dent"
            )));
        }
        profiles.push(ImpulseProfileNames {
            name,
            targets,
            dent,
        });
    }
    Ok(profiles)
}

fn parse_lactation(
    doc: &serde_json::Map<String, Value>,
) -> Result<Option<LactationNames>, RigError> {
    let Some(value) = doc.get("lactation") else {
        return Ok(None);
    };
    let obj = as_object(value, "lactation")?;
    let anchors = obj
        .get("anchors")
        .ok_or_else(|| malformed("lactation without \"anchors\"".to_owned()))?;
    let anchors = as_object(anchors, "lactation anchors")?;
    let morphs = obj
        .get("morphs")
        .ok_or_else(|| malformed("lactation without \"morphs\"".to_owned()))?;
    let morphs = as_object(morphs, "lactation morphs")?;
    Ok(Some(LactationNames {
        anchor_left: req_str(anchors, "left", "lactation anchors")?,
        anchor_right: req_str(anchors, "right", "lactation anchors")?,
        fullness_morph: req_str(morphs, "fullness", "lactation morphs")?,
        letdown_morph: req_str(morphs, "letdown", "lactation morphs")?,
        droplet_morph: req_str(morphs, "droplet", "lactation morphs")?,
        wetness_channel: req_str(obj, "wetness_channel", "lactation")?,
        fluid: parse_fluid_params(obj)?,
    }))
}

fn parse_fluid_params(
    lactation_obj: &serde_json::Map<String, Value>,
) -> Result<FluidParams, RigError> {
    let mut fluid = FluidParams::default();
    let Some(value) = lactation_obj.get("fluid") else {
        return Ok(fluid);
    };
    let obj = as_object(value, "lactation fluid")?;
    if let Some(v) = obj.get("pool_capacity") {
        let n = v.as_u64().ok_or_else(|| {
            malformed("lactation fluid \"pool_capacity\" must be an integer".to_owned())
        })?;
        if !(1..=16_384).contains(&n) {
            return Err(malformed(format!(
                "lactation fluid \"pool_capacity\" {n} outside [1, 16384]"
            )));
        }
        fluid.pool_capacity = n as usize;
    }
    if let Some(v) = opt_f32(obj, "fullness_threshold", "lactation fluid")? {
        fluid.fullness_threshold =
            check_range(v, 0.0, 1.0, "lactation fluid", "fullness_threshold")?;
    }
    if let Some(v) = opt_f32(obj, "depletion_per_particle", "lactation fluid")? {
        fluid.depletion_per_particle =
            check_range(v, 0.0, 0.1, "lactation fluid", "depletion_per_particle")?;
    }
    if let Some(v) = opt_f32(obj, "gravity_mps2", "lactation fluid")? {
        fluid.gravity_mps2 = check_range(v, -30.0, 0.0, "lactation fluid", "gravity_mps2")?;
    }
    if let Some(v) = opt_f32(obj, "drag_per_s", "lactation fluid")? {
        fluid.drag_per_s = check_range(v, 0.0, 10.0, "lactation fluid", "drag_per_s")?;
    }
    if let Some(v) = opt_f32(obj, "wetness_decay_per_tick", "lactation fluid")? {
        fluid.wetness_decay_per_tick =
            check_range(v, 0.5, 1.0, "lactation fluid", "wetness_decay_per_tick")?;
    }
    if let Some(v) = opt_f32(obj, "wetness_per_landing", "lactation fluid")? {
        fluid.wetness_per_landing =
            check_range(v, 0.0, 1.0, "lactation fluid", "wetness_per_landing")?;
    }
    if let Some(v) = opt_f32(obj, "patch_size_m", "lactation fluid")? {
        fluid.patch_size_m = check_range(v, 0.1, 10.0, "lactation fluid", "patch_size_m")?;
    }
    Ok(fluid)
}

/// One optional f64 key of the reaction `"profile"` object,
/// range-checked as TRG-EXT-001 (the reaction engine is f64;
/// see `ReactionProfile`).
fn profile_f64(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    min: f64,
    max: f64,
    default: f64,
) -> Result<f64, RigError> {
    match obj.get(key) {
        None => Ok(default),
        Some(value) => {
            let v = value
                .as_f64()
                .ok_or_else(|| malformed(format!("reaction profile \"{key}\" is not a number")))?;
            if !(min..=max).contains(&v) {
                return Err(malformed(format!(
                    "reaction profile \"{key}\" {v} outside [{min}, {max}]"
                )));
            }
            Ok(v)
        }
    }
}

/// Parse the additive `"profile"` object of a reaction block.
/// Absent object or absent keys take the fleet defaults
/// (`ReactionProfile::default`); unknown keys are ignored.
fn parse_reaction_profile(
    obj: &serde_json::Map<String, Value>,
) -> Result<ReactionProfile, RigError> {
    let defaults = ReactionProfile::default();
    let Some(value) = obj.get("profile") else {
        return Ok(defaults);
    };
    let p = as_object(value, "reaction profile")?;
    Ok(ReactionProfile {
        sensitivity: profile_f64(p, "sensitivity", 0.0, 4.0, defaults.sensitivity)?,
        event_gain: profile_f64(p, "event_gain", 0.0, 4.0, defaults.event_gain)?,
        decay_tau_s: profile_f64(p, "decay_tau_s", 0.05, 10.0, defaults.decay_tau_s)?,
        face_gain: profile_f64(p, "face_gain", 0.0, 4.0, defaults.face_gain)?,
        body_gain: profile_f64(p, "body_gain", 0.0, 4.0, defaults.body_gain)?,
        tremor_scale: profile_f64(p, "tremor_scale", 0.0, 4.0, defaults.tremor_scale)?,
        arch_gain: profile_f64(p, "arch_gain", 0.0, 4.0, defaults.arch_gain)?,
        recoil_gain: profile_f64(p, "recoil_gain", 0.0, 4.0, defaults.recoil_gain)?,
        material_gain: profile_f64(p, "material_gain", 0.0, 4.0, defaults.material_gain)?,
    })
}

fn parse_reaction(doc: &serde_json::Map<String, Value>) -> Result<Option<ReactionDecl>, RigError> {
    let Some(value) = doc.get("reaction") else {
        return Ok(None);
    };
    let obj = as_object(value, "reaction")?;
    let state_param = req_str(obj, "state_param", "reaction")?;
    let tier_values = obj
        .get("tiers")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("reaction without a \"tiers\" array".to_owned()))?;
    let mut tiers = Vec::with_capacity(tier_values.len());
    for tier_value in tier_values {
        let v = tier_value
            .as_f64()
            .ok_or_else(|| malformed("reaction tier is not a number".to_owned()))?
            as f32;
        check_range(v, 0.001, 0.999, "reaction", "tiers")?;
        if tiers.last().is_some_and(|&last: &f32| v <= last) {
            return Err(malformed(
                "reaction \"tiers\" must be strictly ascending".to_owned(),
            ));
        }
        tiers.push(v);
    }
    if tiers.is_empty() {
        return Err(malformed("reaction \"tiers\" must not be empty".to_owned()));
    }
    let tremor = obj
        .get("tremor")
        .ok_or_else(|| malformed("reaction without \"tremor\"".to_owned()))?;
    let tremor = as_object(tremor, "reaction tremor")?;
    let arch = obj
        .get("arch")
        .ok_or_else(|| malformed("reaction without \"arch\"".to_owned()))?;
    let arch = as_object(arch, "reaction arch")?;
    let recoil = obj
        .get("recoil")
        .ok_or_else(|| malformed("reaction without \"recoil\"".to_owned()))?;
    let recoil = as_object(recoil, "reaction recoil")?;
    Ok(Some(ReactionDecl {
        state_param,
        tiers,
        tremor_channel: req_str(tremor, "channel", "reaction tremor")?,
        tremor_max_amplitude: match opt_f32(tremor, "max_amplitude", "reaction tremor")? {
            Some(v) => check_range(v, 0.0, 1.0, "reaction tremor", "max_amplitude")?,
            None => 0.01,
        },
        tremor_frequency_hz: match opt_f32(tremor, "frequency_hz", "reaction tremor")? {
            Some(v) => check_range(v, 0.1, 60.0, "reaction tremor", "frequency_hz")?,
            None => 9.0,
        },
        arch_channel: req_str(arch, "channel", "reaction arch")?,
        arch_gain: opt_f32(arch, "gain", "reaction arch")?.unwrap_or(1.0),
        recoil_profile: req_str(recoil, "profile", "reaction recoil")?,
        recoil_gain: opt_f32(recoil, "gain", "reaction recoil")?.unwrap_or(0.6),
        profile: parse_reaction_profile(obj)?,
    }))
}

// ---------------------------------------------------------------------
// Resolution (TRG-EXT-002 / TRG-EXT-003 discipline)
// ---------------------------------------------------------------------

/// The skeleton facts resolution needs: a node's name, its
/// parent's index, and its rest local translation (for bone
/// length checks). Both carriers build this from their own
/// node tables.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeInfo {
    /// Node name.
    pub name: String,
    /// Parent arena index; `None` for a root.
    pub parent: Option<usize>,
    /// Rest local translation.
    pub rest_translation: Vec3,
}

/// Resolve a parsed declaration against a skeleton: joint,
/// collider, anchor, and swap-group names bind to arena
/// indices; chain structure and claim discipline are checked.
/// `swap_groups` parallels the carrier's swap-group table
/// (name + member count); a GLB carrier without swap groups
/// passes an empty slice, and bound garments then refuse as
/// unresolved, as they should.
pub fn resolve_softbody(
    names: SoftbodyDeclNames,
    nodes: &[NodeInfo],
    swap_groups: &[SwapGroup],
) -> Result<SoftbodyDecl, RigError> {
    let resolve_node = |name: &str, what: &str| -> Result<usize, RigError> {
        nodes.iter().position(|n| n.name == name).ok_or_else(|| {
            RigError::new(
                "TRG-EXT-002",
                format!("softbody {what} node '{name}' not found"),
            )
        })
    };
    let resolve_region =
        |regions: &[SoftbodyRegion], name: &str, what: &str| -> Result<usize, RigError> {
            regions.iter().position(|r| r.name == name).ok_or_else(|| {
                RigError::new(
                    "TRG-EXT-002",
                    format!("softbody {what} region '{name}' not found"),
                )
            })
        };

    // Collider groups first: regions reference them.
    let mut collider_groups: Vec<ColliderGroup> = Vec::with_capacity(names.collider_groups.len());
    for group in &names.collider_groups {
        let mut colliders = Vec::with_capacity(group.colliders.len());
        for collider in &group.colliders {
            colliders.push(match collider {
                ColliderNames::Sphere {
                    node,
                    offset,
                    radius,
                } => SoftbodyCollider::Sphere {
                    node: resolve_node(node, "collider")?,
                    offset: *offset,
                    radius: *radius,
                },
                ColliderNames::Capsule {
                    node,
                    offset,
                    tail,
                    radius,
                } => SoftbodyCollider::Capsule {
                    node: resolve_node(node, "collider")?,
                    offset: *offset,
                    tail: *tail,
                    radius: *radius,
                },
                ColliderNames::Plane {
                    node,
                    offset,
                    normal,
                } => SoftbodyCollider::Plane {
                    node: resolve_node(node, "collider")?,
                    offset: *offset,
                    normal: *normal,
                },
            });
        }
        collider_groups.push(ColliderGroup {
            name: group.name.clone(),
            colliders,
        });
    }

    // Regions and chains, with the claim discipline: a joint
    // belongs to one chain, chains are direct parent/child
    // runs, bones are non-zero at rest, and no chain joint is
    // an ancestor of another chain's joint (write-back order
    // must be unambiguous).
    let mut claimed: Vec<Option<usize>> = vec![None; nodes.len()];
    let mut regions: Vec<SoftbodyRegion> = Vec::with_capacity(names.regions.len());
    for region in &names.regions {
        let mut chains: Vec<SoftbodyChain> = Vec::with_capacity(region.chains.len());
        for chain in &region.chains {
            let mut joints = Vec::with_capacity(chain.joints.len());
            for joint_name in &chain.joints {
                let joint = resolve_node(joint_name, "chain joint")?;
                if claimed[joint].is_some() {
                    return Err(semantic(format!(
                        "node '{joint_name}' is claimed by more than one softbody chain"
                    )));
                }
                claimed[joint] = Some(regions.len());
                joints.push(joint);
            }
            for pair in joints.windows(2) {
                if nodes[pair[1]].parent != Some(pair[0]) {
                    return Err(semantic(format!(
                        "chain '{}' joints '{}' and '{}' are not direct parent/child",
                        chain.name, nodes[pair[0]].name, nodes[pair[1]].name
                    )));
                }
                if nodes[pair[1]].rest_translation.length() < 1e-9 {
                    return Err(semantic(format!(
                        "chain '{}' has a zero-length rest bone at '{}'",
                        chain.name, nodes[pair[1]].name
                    )));
                }
            }
            chains.push(SoftbodyChain {
                name: chain.name.clone(),
                joints,
                end_offset: chain.end_offset,
            });
        }
        let mut groups = Vec::with_capacity(region.collider_groups.len());
        for group_name in &region.collider_groups {
            let group = collider_groups
                .iter()
                .position(|g| g.name == *group_name)
                .ok_or_else(|| {
                    RigError::new(
                        "TRG-EXT-002",
                        format!(
                            "softbody region '{}' collider group '{group_name}' not found",
                            region.name
                        ),
                    )
                })?;
            groups.push(group);
        }
        regions.push(SoftbodyRegion {
            name: region.name.clone(),
            kind: region.kind,
            chains,
            params: region.params,
            stiffness_curve: region.stiffness_curve.clone(),
            drag_curve: region.drag_curve.clone(),
            collider_groups: groups,
            size_norm: region.size_norm,
            firmness: region.firmness,
            psd: region.psd.clone(),
        });
    }
    // Ancestor cross-check between chains (within one chain the
    // parent/child run is the point; across chains it would
    // make write-back order matter).
    let joint_set: Vec<bool> = claimed.iter().map(|c| c.is_some()).collect();
    for region in &regions {
        for chain in &region.chains {
            for &joint in &chain.joints {
                let mut ancestor = nodes[joint].parent;
                while let Some(a) = ancestor {
                    if joint_set[a] && !chain.joints.contains(&a) {
                        return Err(semantic(format!(
                            "softbody chain joint '{}' descends from another chain's joint '{}'",
                            nodes[joint].name, nodes[a].name
                        )));
                    }
                    ancestor = nodes[a].parent;
                }
            }
        }
    }

    let mut garments: Vec<GarmentSet> = Vec::with_capacity(names.garments.len());
    let mut bound_claims: Vec<(usize, usize)> = Vec::new();
    let mut defaults = 0usize;
    for garment in &names.garments {
        let (swap_group, member) = match (&garment.swap_group, garment.member) {
            (Some(group_name), Some(member)) => {
                let group = swap_groups
                    .iter()
                    .position(|g| g.name == *group_name)
                    .ok_or_else(|| {
                        RigError::new(
                            "TRG-EXT-002",
                            format!(
                                "softbody garment '{}' swap group '{group_name}' not found",
                                garment.name
                            ),
                        )
                    })?;
                if member >= swap_groups[group].members.len() {
                    return Err(malformed(format!(
                        "garment '{}' member {member} outside swap group '{group_name}' ({} members)",
                        garment.name,
                        swap_groups[group].members.len()
                    )));
                }
                if bound_claims.contains(&(group, member)) {
                    return Err(semantic(format!(
                        "two garments claim member {member} of swap group '{group_name}'"
                    )));
                }
                bound_claims.push((group, member));
                (Some(group), Some(member))
            }
            _ => (None, None),
        };
        if garment.default {
            defaults += 1;
            if defaults > 1 {
                return Err(semantic("more than one default garment".to_owned()));
            }
        }
        let mut envelopes = Vec::with_capacity(garment.envelopes.len());
        for envelope in &garment.envelopes {
            envelopes.push(GarmentEnvelope {
                region: match &envelope.region {
                    Some(region_name) => {
                        Some(resolve_region(&regions, region_name, "garment envelope")?)
                    }
                    None => None,
                },
                region_kind: envelope.region_kind,
                amplitude: envelope.amplitude,
                stiffness: envelope.stiffness,
                damping: envelope.damping,
            });
        }
        garments.push(GarmentSet {
            name: garment.name.clone(),
            swap_group,
            member,
            default: garment.default,
            envelopes,
        });
    }

    let mut impulse_profiles: Vec<ImpulseProfile> =
        Vec::with_capacity(names.impulse_profiles.len());
    for profile in &names.impulse_profiles {
        let mut targets = Vec::with_capacity(profile.targets.len());
        for target in &profile.targets {
            targets.push(ImpulseTarget {
                region: match &target.region {
                    Some(region_name) => {
                        Some(resolve_region(&regions, region_name, "impulse target")?)
                    }
                    None => None,
                },
                region_kind: target.region_kind,
                scale: target.scale,
            });
        }
        let mut dent = Vec::with_capacity(profile.dent.len());
        for entry in &profile.dent {
            dent.push(DentSpec {
                region: match &entry.region {
                    Some(region_name) => Some(resolve_region(&regions, region_name, "dent entry")?),
                    None => None,
                },
                region_kind: entry.region_kind,
                scale: entry.scale,
                decay_s: entry.decay_s,
            });
        }
        impulse_profiles.push(ImpulseProfile {
            name: profile.name.clone(),
            targets,
            dent,
        });
    }

    let lactation = match &names.lactation {
        Some(lact) => Some(LactationDecl {
            anchor_left: resolve_node(&lact.anchor_left, "lactation anchor")?,
            anchor_right: resolve_node(&lact.anchor_right, "lactation anchor")?,
            fullness_morph: lact.fullness_morph.clone(),
            letdown_morph: lact.letdown_morph.clone(),
            droplet_morph: lact.droplet_morph.clone(),
            wetness_channel: lact.wetness_channel.clone(),
            fluid: lact.fluid,
        }),
        None => None,
    };

    if let Some(reaction) = &names.reaction {
        if !impulse_profiles
            .iter()
            .any(|p| p.name == reaction.recoil_profile)
        {
            return Err(RigError::new(
                "TRG-EXT-002",
                format!(
                    "softbody reaction recoil profile '{}' not found",
                    reaction.recoil_profile
                ),
            ));
        }
    }

    Ok(SoftbodyDecl {
        regions,
        collider_groups,
        garments,
        impulse_profiles,
        lactation,
        reaction: names.reaction.clone(),
    })
}

// ---------------------------------------------------------------------
// Parameter derivation (PLAN §5)
// ---------------------------------------------------------------------

/// Derive a region's effective base parameters from its
/// authored block and its `size_norm` / `firmness` scalars.
/// Returns (stiffness, drag, gravity_power). The mapping is
/// the PLAN's §5 derivation, identical everywhere it runs:
/// larger regions are heavier (lower stiffness, more gravity),
/// firmer regions stiffer (firmness acts through the
/// stiffness channel alone; drag does not see it).
pub fn derive_region_params(
    params: &RegionParams,
    size_norm: f32,
    firmness: f32,
) -> (f32, f32, f32) {
    let mass_proxy = 0.4 + 1.1 * size_norm;
    // Firmness factor (0.5 + 1.0 * firmness), widened
    // 2026-11-30 (fix design: firmness sensitivity): the
    // earlier (0.75 + 0.5 * f) span compressed the dial's
    // whole range into a 1.29x stiffness ratio, and a 5x
    // mis-authoring (x0.2) moved the breast step response by
    // 0.67 pt against a 1.0 pt visibility bar — firmness was
    // effectively decorative. The widened span is a 2.33x
    // ratio; at the fleet default f = 0.5 both factors are
    // exactly 1.0, so default-firmness numbers are
    // bit-identical across the change.
    let stiffness = params.stiffness / mass_proxy * (0.5 + 1.0 * firmness);
    let drag = (params.drag + 0.08 * size_norm).clamp(0.0, 0.95);
    let gravity = params.gravity_power * (0.7 + 0.6 * size_norm);
    (stiffness, drag, gravity)
}

// ---------------------------------------------------------------------
// The solver
// ---------------------------------------------------------------------

/// The solver's fixed step, seconds. Callers advance whole
/// steps only; a frame's step count is a pure function of its
/// dt, so no accumulator residue exists to diverge.
pub const FIXED_STEP: f32 = 1.0 / 60.0;

/// One joint's rest data, supplied by the caller from its
/// skeleton at simulation construction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointRest {
    /// Rest local translation (the joint's offset from its
    /// parent).
    pub local_translation: Vec3,
    /// Rest local rotation.
    pub local_rotation: Quat,
    /// Rest world position.
    pub world_position: Vec3,
    /// Rest world rotation.
    pub world_rotation: Quat,
}

/// One joint's simulated output for the latest step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointOutput {
    /// The joint node's arena index.
    pub node: usize,
    /// The joint's world position this step.
    pub world_position: Vec3,
    /// The joint's world rotation this step.
    pub world_rotation: Quat,
    /// The joint's local rotation this step (relative to its
    /// parent's world rotation).
    pub local_rotation: Quat,
    /// The joint's simulated tail position (the next joint's
    /// origin; for the last joint, the authored tip).
    pub tail_position: Vec3,
}

/// A region's runtime state for the latest step: what the
/// morph / reaction layers bind to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegionState {
    /// Contact factor in [0, 1]: driven by measured collider
    /// push-out depth, decaying when free.
    pub contact_factor: f32,
    /// Current dent weight in [0, 1] (0 when no dent is live).
    pub dent_weight: f32,
    /// The live dent's axis (the impulse direction); zero when
    /// no dent is live.
    pub dent_axis: Vec3,
    /// PSD press weight in [0, 1] for the latest step:
    /// `clamp(measured press depth / press envelope)`.
    pub press_weight: f32,
    /// PSD seat weight in [0, 1] for the latest step.
    pub seat_weight: f32,
    /// Envelope excess for the latest step, millimetres: how
    /// far the measured contact depth ran past the region's
    /// PSD envelope (0 in envelope). Deformation clamps at
    /// weight 1; the excess is reported, never silent.
    pub envelope_excess_mm: f32,
    /// Deepest press-family penetration this tick, metres
    /// (F2: the reaction extractor's per-region depth
    /// baselines read this; 0 when no press contact).
    pub press_depth_m: f32,
    /// Deepest seat-family penetration this tick, metres.
    pub seat_depth_m: f32,
}

#[derive(Debug, Clone, Copy)]
struct JointRt {
    node: usize,
    parent_node: Option<usize>,
    rest_local_translation: Vec3,
    rest_local_rotation: Quat,
    bone_axis: Vec3,
    bone_length: f32,
    prev: Vec3,
    curr: Vec3,
    stiffness: f32,
    drag: f32,
    limit_rad: f32,
    hit_radius: f32,
    output: JointOutput,
}

#[derive(Debug, Clone)]
struct ChainRt {
    region: usize,
    joints: Vec<JointRt>,
    prev_root_pos: Vec3,
}

#[derive(Debug, Clone, Copy, Default)]
struct RegionRt {
    contact_factor: f32,
    dent_weight0: f32,
    dent_axis: Vec3,
    dent_age: f32,
    dent_tau: f32,
    /// Latest step's measured press depth (sphere/capsule
    /// push-out), metres.
    press_depth: f32,
    /// Latest step's measured seat depth (plane push-out),
    /// metres.
    seat_depth: f32,
}

/// The softbody simulation: declaration + per-joint Verlet
/// state. Constructed from a resolved declaration and the
/// caller's rest data; stepped against posed world matrices.
pub struct SoftbodySim {
    decl: SoftbodyDecl,
    chains: Vec<ChainRt>,
    regions: Vec<RegionRt>,
    garment: Option<usize>,
    queue: Vec<(usize, Vec3, f32)>,
    tick: u64,
}

impl SoftbodySim {
    /// Build a simulation from a resolved declaration. `nodes`
    /// is the skeleton's node table (parent lookup) and `rest`
    /// supplies each joint node's rest data; `rest` is only
    /// called for nodes the declaration claims as joints.
    /// The initial garment is the declaration's default.
    pub fn new(
        decl: SoftbodyDecl,
        nodes: &[NodeInfo],
        rest: &dyn Fn(usize) -> JointRest,
    ) -> SoftbodySim {
        let mut chains = Vec::new();
        for (region_index, region) in decl.regions.iter().enumerate() {
            for chain in &region.chains {
                let mut joints = Vec::with_capacity(chain.joints.len());
                for (j, &node) in chain.joints.iter().enumerate() {
                    let jr = rest(node);
                    // The tail of joint j is joint j+1's origin
                    // (its local translation is expressed in
                    // joint j's frame); the last joint's tail is
                    // the authored end offset.
                    let (tail_offset, tail_rest) = if j + 1 < chain.joints.len() {
                        let next = rest(chain.joints[j + 1]);
                        (next.local_translation, next.world_position)
                    } else {
                        (
                            chain.end_offset,
                            jr.world_rotation
                                .rotate(chain.end_offset)
                                .add(jr.world_position),
                        )
                    };
                    joints.push(JointRt {
                        node,
                        parent_node: nodes[node].parent,
                        rest_local_translation: jr.local_translation,
                        rest_local_rotation: jr.local_rotation,
                        bone_axis: tail_offset.normalize(),
                        bone_length: tail_offset.length(),
                        prev: tail_rest,
                        curr: tail_rest,
                        stiffness: 0.0,
                        drag: 0.0,
                        limit_rad: 0.0,
                        hit_radius: region.params.hit_radius,
                        output: JointOutput {
                            node,
                            world_position: jr.world_position,
                            world_rotation: jr.world_rotation,
                            local_rotation: jr.local_rotation,
                            tail_position: tail_rest,
                        },
                    });
                }
                let root_rest = rest(chain.joints[0]).world_position;
                chains.push(ChainRt {
                    region: region_index,
                    joints,
                    prev_root_pos: root_rest,
                });
            }
        }
        let regions = vec![RegionRt::default(); decl.regions.len()];
        let mut sim = SoftbodySim {
            decl,
            chains,
            regions,
            garment: None,
            queue: Vec::new(),
            tick: 0,
        };
        let default = sim.decl.default_garment();
        sim.garment = default;
        sim.refresh_effective_params();
        sim
    }

    /// The declaration this simulation runs.
    pub fn decl(&self) -> &SoftbodyDecl {
        &self.decl
    }

    /// Steps taken since construction.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// The active garment's index, when one is active.
    pub fn active_garment(&self) -> Option<usize> {
        self.garment
    }

    /// Switch the active garment. Only parameters re-derive;
    /// simulation state (tail positions, dent, contact) is
    /// never reset by a garment change — a swap mid-swing
    /// re-tunes the swing, it does not teleport it.
    pub fn set_garment(&mut self, garment: Option<usize>) {
        if garment == self.garment {
            return;
        }
        debug_assert!(garment.is_none_or(|g| g < self.decl.garments.len()));
        self.garment = garment;
        self.refresh_effective_params();
    }

    /// Queue an impulse event for delivery at the next step:
    /// a velocity kick through the named profile (index into
    /// the declaration's impulse profiles), in the given world
    /// direction (normalized by the solver) at the given
    /// magnitude in m/s. Events apply in queue order at the
    /// first step after queueing — tick-tagged by construction.
    pub fn queue_impulse(&mut self, profile: usize, direction: Vec3, magnitude: f32) {
        debug_assert!(profile < self.decl.impulse_profiles.len());
        if direction.length() < 1e-9 || !magnitude.is_finite() || magnitude < 0.0 {
            return;
        }
        self.queue.push((profile, direction.normalize(), magnitude));
    }

    /// Recompute every joint's effective parameters from the
    /// declaration, the derivation, and the active garment's
    /// envelopes.
    fn refresh_effective_params(&mut self) {
        // Per-region garment multipliers (amplitude, stiffness,
        // damping), defaulting to 1.0.
        let mut multipliers: Vec<(f32, f32, f32)> = vec![(1.0, 1.0, 1.0); self.decl.regions.len()];
        if let Some(garment) = self.garment {
            for envelope in &self.decl.garments[garment].envelopes {
                for (index, region) in self.decl.regions.iter().enumerate() {
                    let hits =
                        envelope.region == Some(index) || envelope.region_kind == Some(region.kind);
                    if hits {
                        let m = &mut multipliers[index];
                        m.0 *= envelope.amplitude;
                        m.1 *= envelope.stiffness;
                        m.2 *= envelope.damping;
                    }
                }
            }
        }
        for chain in &mut self.chains {
            let region = &self.decl.regions[chain.region];
            let (stiffness, drag, _gravity) =
                derive_region_params(&region.params, region.size_norm, region.firmness);
            let (_, env_stiffness, env_damping) = multipliers[chain.region];
            let env_amplitude = multipliers[chain.region].0;
            for (j, joint) in chain.joints.iter_mut().enumerate() {
                let curve_s = region
                    .stiffness_curve
                    .as_ref()
                    .map_or(1.0, |c| c[j.min(c.len() - 1)]);
                let curve_d = region
                    .drag_curve
                    .as_ref()
                    .map_or(1.0, |c| c[j.min(c.len() - 1)]);
                joint.stiffness = stiffness * curve_s * env_stiffness;
                joint.drag = (drag * curve_d * env_damping).clamp(0.0, 0.98);
                joint.limit_rad = region.params.limit_angle_deg.to_radians() * env_amplitude;
            }
        }
    }

    /// Deliver all queued impulse events now (called at the
    /// start of a step): each profile's targets kick their
    /// regions' chains, and its dent entries raise the target
    /// regions' dent state.
    fn deliver_impulses(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        let events = std::mem::take(&mut self.queue);
        // Garment amplitude per region (dent weight scales with
        // it, like the limit angle).
        let mut amplitude: Vec<f32> = vec![1.0; self.decl.regions.len()];
        if let Some(garment) = self.garment {
            for envelope in &self.decl.garments[garment].envelopes {
                for (index, region) in self.decl.regions.iter().enumerate() {
                    if envelope.region == Some(index) || envelope.region_kind == Some(region.kind) {
                        amplitude[index] *= envelope.amplitude;
                    }
                }
            }
        }
        for (profile_index, direction, magnitude) in events {
            let profile = self.decl.impulse_profiles[profile_index].clone();
            for target in &profile.targets {
                for chain in &mut self.chains {
                    let region = &self.decl.regions[chain.region];
                    if target.region != Some(chain.region)
                        && target.region_kind != Some(region.kind)
                    {
                        continue;
                    }
                    let count = chain.joints.len() as f32;
                    for (j, joint) in chain.joints.iter_mut().enumerate() {
                        let depth_weight = (j + 1) as f32 / count;
                        joint.curr = joint.curr.add(
                            direction.mul(magnitude * target.scale * depth_weight * FIXED_STEP),
                        );
                    }
                }
            }
            for entry in &profile.dent {
                for (index, region) in self.decl.regions.iter().enumerate() {
                    if entry.region != Some(index) && entry.region_kind != Some(region.kind) {
                        continue;
                    }
                    let rt = &mut self.regions[index];
                    rt.dent_weight0 = (magnitude / DENT_MAGNITUDE_REF).clamp(0.0, 1.0)
                        * entry.scale
                        * amplitude[index];
                    rt.dent_axis = direction;
                    rt.dent_age = 0.0;
                    rt.dent_tau = entry.decay_s / 3.0;
                }
            }
        }
    }

    /// Advance one fixed step against the posed world matrices.
    /// `world` is indexed by the same node arena the
    /// declaration resolved against; only the matrices of chain
    /// roots' parents and collider nodes are read.
    pub fn step(&mut self, world: &[Mat4]) {
        self.tick += 1;
        self.deliver_impulses();
        let dt = FIXED_STEP;
        // Per-region contact depth measured this step, split
        // by family: plane push-out is seat depth, sphere and
        // capsule push-out is press depth.
        let mut contact_depth = vec![0.0f32; self.decl.regions.len()];
        let mut press_depth = vec![0.0f32; self.decl.regions.len()];
        let mut seat_depth = vec![0.0f32; self.decl.regions.len()];
        for chain_index in 0..self.chains.len() {
            let region_index = self.chains[chain_index].region;
            let region = &self.decl.regions[region_index];
            let derived_gravity =
                derive_region_params(&region.params, region.size_norm, region.firmness).2;
            let gravity_vec = region.params.gravity_dir.mul(derived_gravity * dt);
            let inert = region.params.inert;
            let contact = self.regions[region_index].contact_factor;
            let chain = &mut self.chains[chain_index];
            // Root joint world position from its parent's posed
            // matrix; root delta drives the inert term.
            let root = &chain.joints[0];
            let root_pos = match root.parent_node {
                Some(parent) => world[parent].transform_point3(root.rest_local_translation),
                None => root.rest_local_translation,
            };
            let root_delta = root_pos.sub(chain.prev_root_pos);
            chain.prev_root_pos = root_pos;
            let mut parent_pos = root_pos;
            let mut parent_rot = match root.parent_node {
                Some(parent) => Quat::from_mat4(world[parent]),
                None => Quat::IDENTITY,
            };
            for j in 0..chain.joints.len() {
                let joint = &mut chain.joints[j];
                let w = parent_pos;
                let rest_world_rot = parent_rot.compose(joint.rest_local_rotation);
                let rest_dir = rest_world_rot.rotate(joint.bone_axis);
                // Contact suppression: the limit tightens and
                // drag rises with measured contact.
                let limit = joint.limit_rad * (1.0 - 0.7 * contact);
                let drag = joint.drag + (1.0 - joint.drag) * 0.5 * contact;
                let inertia = joint
                    .curr
                    .sub(joint.prev)
                    .mul(1.0 - drag)
                    .sub(root_delta.mul(inert));
                let mut next = joint
                    .curr
                    .add(inertia)
                    .add(rest_dir.mul(joint.stiffness * dt))
                    .add(gravity_vec);
                next = constrain_length(next, w, joint.bone_length, rest_dir);
                next = constrain_angle(next, w, rest_dir, limit);
                // Colliders, in group/declaration order. The
                // push-out has the final word within the step
                // (the reference algorithm's order): the next
                // step's length pass re-seats the bone, and the
                // write-back reads direction only, so a
                // push-out's bounded length error never reaches
                // the pose.
                for &group_index in &region.collider_groups {
                    for collider in &self.decl.collider_groups[group_index].colliders {
                        let (pushed, depth) = push_out(next, collider, world, joint.hit_radius);
                        if depth > 0.0 {
                            contact_depth[region_index] = contact_depth[region_index].max(depth);
                            if matches!(collider, SoftbodyCollider::Plane { .. }) {
                                seat_depth[region_index] = seat_depth[region_index].max(depth);
                            } else {
                                press_depth[region_index] = press_depth[region_index].max(depth);
                            }
                            next = pushed;
                        }
                    }
                }
                let dir_vec = next.sub(w);
                let world_dir = if dir_vec.length() < 1e-9 {
                    rest_dir
                } else {
                    dir_vec.normalize()
                };
                let world_rot = Quat::from_to(rest_dir, world_dir).compose(rest_world_rot);
                let local_rot = parent_rot.inverse().compose(world_rot);
                joint.prev = joint.curr;
                joint.curr = next;
                joint.output = JointOutput {
                    node: joint.node,
                    world_position: w,
                    world_rotation: world_rot,
                    local_rotation: local_rot,
                    tail_position: next,
                };
                parent_pos = next;
                parent_rot = world_rot;
            }
        }
        // Region runtime: contact factor chases the measured
        // depth; dent ages.
        for (index, rt) in self.regions.iter_mut().enumerate() {
            rt.press_depth = press_depth[index];
            rt.seat_depth = seat_depth[index];
            let target = (contact_depth[index] / CONTACT_DEPTH_REF).clamp(0.0, 1.0);
            let rate = (dt * 18.0).min(1.0);
            rt.contact_factor += (target - rt.contact_factor) * rate;
            if rt.dent_tau > 0.0 {
                rt.dent_age += dt;
            }
        }
    }

    /// Advance `steps` fixed steps against the same posed world
    /// matrices (a held pose).
    pub fn advance(&mut self, world: &[Mat4], steps: u32) {
        for _ in 0..steps {
            self.step(world);
        }
    }

    /// All joint outputs, chain-major in declaration order.
    pub fn joint_outputs(&self) -> impl Iterator<Item = JointOutput> + '_ {
        self.chains
            .iter()
            .flat_map(|c| c.joints.iter().map(|j| j.output))
    }

    /// One region's runtime state.
    pub fn region_state(&self, region: usize) -> RegionState {
        let rt = &self.regions[region];
        let dent_weight = if rt.dent_tau > 0.0 {
            rt.dent_weight0 * (-rt.dent_age / rt.dent_tau).exp()
        } else {
            0.0
        };
        let (press_weight, seat_weight, envelope_excess_mm) = psd_weights(
            self.decl.regions[region].psd.as_ref(),
            rt.press_depth,
            rt.seat_depth,
        );
        RegionState {
            contact_factor: rt.contact_factor,
            dent_weight: if dent_weight > 0.001 {
                dent_weight
            } else {
                0.0
            },
            dent_axis: if dent_weight > 0.001 {
                rt.dent_axis
            } else {
                Vec3::ZERO
            },
            press_weight,
            seat_weight,
            envelope_excess_mm,
            press_depth_m: rt.press_depth,
            seat_depth_m: rt.seat_depth,
        }
    }

    /// A region's chain tip positions (the last joint's tail
    /// per chain), in chain order.
    pub fn region_tips(&self, region: usize) -> Vec<Vec3> {
        self.chains
            .iter()
            .filter(|c| c.region == region)
            .map(|c| {
                c.joints
                    .last()
                    .map_or(Vec3::ZERO, |j| j.output.tail_position)
            })
            .collect()
    }
}

/// Pull `next` back onto the sphere of `length` about `w`
/// (the length constraint). A degenerate direction falls back
/// to the rest direction.
fn constrain_length(next: Vec3, w: Vec3, length: f32, rest_dir: Vec3) -> Vec3 {
    let d = next.sub(w);
    if d.length() < 1e-9 {
        return w.add(rest_dir.mul(length));
    }
    w.add(d.normalize().mul(length))
}

/// Clamp the angle between (`next` − `w`) and `rest_dir` to
/// `limit` radians, rotating the direction toward the rest
/// direction by the excess (exact slerp-form clamp).
fn constrain_angle(next: Vec3, w: Vec3, rest_dir: Vec3, limit: f32) -> Vec3 {
    if limit >= std::f32::consts::PI {
        return next;
    }
    let d = next.sub(w);
    let len = d.length();
    if len < 1e-9 {
        return next;
    }
    let dir = d.normalize();
    let cos = dir.dot(rest_dir).clamp(-1.0, 1.0);
    let angle = cos.acos();
    if angle <= limit || angle < 1e-9 {
        return next;
    }
    let t = limit / angle;
    let sin = angle.sin();
    let a = ((1.0 - t) * angle).sin() / sin;
    let b = (t * angle).sin() / sin;
    let clamped = rest_dir.mul(a).add(dir.mul(b));
    w.add(clamped.mul(len))
}

/// Push a joint tail out of one collider. Returns the (possibly
/// moved) point and the penetration depth resolved (0 when no
/// contact). Sphere/capsule keep the point *outside* the shape
/// (expanded by the joint's hit radius); plane keeps it on the
/// normal's side, offset by the hit radius.
fn push_out(
    point: Vec3,
    collider: &SoftbodyCollider,
    world: &[Mat4],
    hit_radius: f32,
) -> (Vec3, f32) {
    match collider {
        SoftbodyCollider::Sphere {
            node,
            offset,
            radius,
        } => {
            let center = world[*node].transform_point3(*offset);
            push_out_of_sphere(point, center, radius + hit_radius)
        }
        SoftbodyCollider::Capsule {
            node,
            offset,
            tail,
            radius,
        } => {
            let a = world[*node].transform_point3(*offset);
            let b = world[*node].transform_point3(*tail);
            let ab = b.sub(a);
            let len2 = ab.dot(ab);
            let t = if len2 < 1e-12 {
                0.0
            } else {
                (point.sub(a).dot(ab) / len2).clamp(0.0, 1.0)
            };
            let center = a.add(ab.mul(t));
            push_out_of_sphere(point, center, radius + hit_radius)
        }
        SoftbodyCollider::Plane {
            node,
            offset,
            normal,
        } => {
            let m = world[*node];
            let origin = m.transform_point3(*offset);
            let world_normal = Quat::from_mat4(m).rotate(*normal);
            let signed = point.sub(origin).dot(world_normal);
            if signed < hit_radius {
                (
                    point.add(world_normal.mul(hit_radius - signed)),
                    hit_radius - signed,
                )
            } else {
                (point, 0.0)
            }
        }
    }
}

fn push_out_of_sphere(point: Vec3, center: Vec3, radius: f32) -> (Vec3, f32) {
    let d = point.sub(center);
    let dist = d.length();
    if dist >= radius {
        return (point, 0.0);
    }
    if dist < 1e-9 {
        // Degenerate: push along +Y deterministically.
        return (center.add(Vec3::new(0.0, radius, 0.0)), radius);
    }
    (center.add(d.normalize().mul(radius)), radius - dist)
}

/// A step-response measurement against the trace's own measured
/// equilibrium (F3 instrument, 2026-11-30). The historical
/// instrument measured axial error against the authored kinematic
/// rest position, which a chain whose equilibrium is displaced
/// (gravity sag, collider push-out) can never reach: such traces
/// read "never settles" while sitting at a constant offset with
/// zero tail variance. This instrument generalises the settled-
/// window convention already used by `calibrate_rest` and by the
/// admitted-rig clip harness.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepResponse {
    /// Largest excursion past the equilibrium along the step
    /// axis, as a percentage of the step size.
    pub overshoot_pct: f32,
    /// First index after which the axial error vs equilibrium
    /// stays within the band for the remainder of the trace
    /// (the trace length when it never settles).
    pub settle_steps: usize,
    /// Component-wise mean of the trace over its final
    /// `STEP_RESPONSE_WINDOW` ticks.
    pub equilibrium: Vec3,
    /// Standard deviation (mm) of the axial coordinate over the
    /// equilibrium window.
    pub tail_std_mm: f32,
    /// Honesty field: the equilibrium window is actually settled
    /// (tail std within half the settle band). When false,
    /// `settle_steps` is the trace length and the trace was
    /// still moving — distinguishable from a wrong target.
    pub equilibrium_stable: bool,
}

/// Settled-window length (ticks) for the step-response
/// equilibrium, matching the `calibrate_rest` convention.
pub const STEP_RESPONSE_WINDOW: usize = 60;

/// Settle band for the step-response instrument: the larger of
/// 2% of the step (continuity with the historical instrument)
/// and an absolute 0.5 mm floor, so small steps do not demand
/// sub-noise precision from an f32 solver.
pub fn step_response_band(step_size: f32) -> f32 {
    (0.02 * step_size).max(0.0005)
}

/// Measure a step response: given a tip position trace after a
/// step displacement of `step_size` along `axis`, measure
/// overshoot and settle against the trace's own equilibrium
/// (mean of the final `STEP_RESPONSE_WINDOW` ticks) rather than
/// an authored rest position. Pure function of the trace.
pub fn measure_step_response(trace: &[Vec3], axis: Vec3, step_size: f32) -> StepResponse {
    if trace.is_empty() || step_size <= 0.0 {
        return StepResponse {
            overshoot_pct: 0.0,
            settle_steps: 0,
            equilibrium: Vec3::new(0.0, 0.0, 0.0),
            tail_std_mm: 0.0,
            equilibrium_stable: false,
        };
    }
    let window = STEP_RESPONSE_WINDOW.min(trace.len());
    let tail = &trace[trace.len() - window..];
    let mut equilibrium = Vec3::new(0.0, 0.0, 0.0);
    for point in tail {
        equilibrium = equilibrium.add(*point);
    }
    equilibrium = equilibrium.mul(1.0 / window as f32);
    let eq_axial = equilibrium.dot(axis);
    let mean_dev: f32 = tail.iter().map(|p| p.dot(axis) - eq_axial).sum::<f32>() / window as f32;
    let var: f32 = tail
        .iter()
        .map(|p| {
            let d = p.dot(axis) - eq_axial - mean_dev;
            d * d
        })
        .sum::<f32>()
        / window as f32;
    let tail_std_mm = var.sqrt() * 1000.0;
    let band = step_response_band(step_size);
    let equilibrium_stable = tail_std_mm <= band * 500.0;
    let mut overshoot = 0.0f32;
    let mut settle = trace.len();
    if equilibrium_stable {
        for (i, point) in trace.iter().enumerate() {
            let axial = point.dot(axis) - eq_axial;
            overshoot = overshoot.max(axial);
            if axial.abs() <= band {
                let tail_ok = trace[i..]
                    .iter()
                    .all(|p| (p.dot(axis) - eq_axial).abs() <= band);
                if tail_ok {
                    settle = i;
                    break;
                }
            }
        }
    } else {
        for point in trace {
            overshoot = overshoot.max(point.dot(axis) - eq_axial);
        }
    }
    StepResponse {
        overshoot_pct: overshoot / step_size * 100.0,
        settle_steps: settle,
        equilibrium,
        tail_std_mm,
        equilibrium_stable,
    }
}
