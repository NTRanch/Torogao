//! INP1 container and payload import.
//!
//! Container layout: magic `TRNSRTS\0`, a big-endian u32 JSON
//! length and the JSON payload, then `TEX_SECT` with a big-endian
//! u32 texture count and per-texture (length, encoding byte, bytes),
//! then an optional `EXT_SECT` of vendor entries.
//!
//! Import is validating and loud: structural violations are typed
//! errors. The reference payload parser's *drop* behaviors are kept
//! as counted drops, never silent ones: bindings whose interpolation
//! mode is neither Linear nor Nearest are dropped (the corpus's
//! cubic-interpolated bindings take this path), bindings with an
//! unknown `param_name` or target node are skipped, and non-albedo
//! texture slots carrying the null marker are counted as dropped.

use serde_json::{Map, Value};

use crate::error::RigError;
use crate::math::{Vec2, Vec3};
use crate::model::{
    Binding, BindingKind, BindingValues, BoneWeight, Composite, Constraint, Drawable, IkConstraint,
    IkTarget, InterpolateMode, Mask, MaskMode, Mesh, Node, NodeKind, Param, Part, PartSet,
    PartSetCollection, PartSkin, PhysicsMapMode, PhysicsNode, Puppet, RideConstraint, SkinDecl,
    SoftbodyDecl, SpriteBinding, SwapGroup, TransformOffset,
};
use crate::skin::{MAX_INFLUENCES_PER_VERTEX, WEIGHT_SUM_TOLERANCE};
use crate::softbody::{NodeInfo, parse_softbody_payload, resolve_softbody};
use crate::texture::{DecodeStats, decode_texture};

/// Whole-input cap (512 MiB): records are puppets, not archives.
const INPUT_BYTES_MAX: usize = 512 * 1024 * 1024;
/// Texture count cap.
const TEXTURES_MAX: usize = 4096;
/// Single-texture payload cap (64 MiB).
const TEXTURE_BYTES_MAX: usize = 64 * 1024 * 1024;
/// Node count cap.
const NODES_MAX: usize = 65_536;
/// Node tree depth cap (recursion guard).
const NODE_DEPTH_MAX: usize = 128;
/// Parameter count cap.
const PARAMS_MAX: usize = 4096;
/// Vertices per mesh cap.
const VERTS_MAX: usize = 1 << 20;

/// Load a puppet from `.inx` bytes.
pub fn load_inp(bytes: &[u8]) -> Result<Puppet, RigError> {
    if bytes.len() > INPUT_BYTES_MAX {
        return Err(RigError::new("TRG-INP-002", "input exceeds the size cap"));
    }
    if bytes.len() < 12 || &bytes[0..8] != b"TRNSRTS\0" {
        return Err(RigError::new(
            "TRG-INP-001",
            "missing TRNSRTS\\0 container magic",
        ));
    }
    let json_len = be_u32(bytes, 8)? as usize;
    let json_end = 12usize
        .checked_add(json_len)
        .filter(|&end| end <= bytes.len())
        .ok_or_else(|| RigError::new("TRG-INP-002", "JSON payload length overruns input"))?;
    let payload: Value = serde_json::from_slice(&bytes[12..json_end])
        .map_err(|e| RigError::new("TRG-INP-003", format!("payload JSON invalid: {e}")))?;

    let mut cursor = json_end;
    let (textures, stats) = read_textures(bytes, &mut cursor)?;
    let extension_data = read_extensions(bytes, &mut cursor)?;
    let extensions: Vec<String> = extension_data
        .iter()
        .map(|(name, _)| name.clone())
        .collect();

    let root = payload
        .as_object()
        .ok_or_else(|| RigError::new("TRG-INP-006", "payload root is not an object"))?;
    let mut builder = Builder {
        textures_len: textures.len(),
        ..Builder::default()
    };
    let mut nodes = builder.parse_nodes(root)?;
    let params = builder.parse_params(root, &nodes)?;
    builder.apply_pending(&mut nodes, &params)?;
    let swap_groups = parse_swap_groups(&extension_data, &nodes, &params)?;
    let constraints = parse_constraints(&extension_data, &nodes, &params)?;
    let skin = parse_skinning(&extension_data, &nodes)?;
    let part_sets = parse_part_sets(&extension_data, &params, &swap_groups)?;
    let softbody = parse_softbody(&extension_data, &nodes, &swap_groups, &constraints)?;
    let sprites = parse_sprites(&extension_data, &nodes, &params)?;

    let (name, version) = parse_meta(root);
    let (pixels_per_meter, gravity) = parse_physics_globals(root);
    Ok(Puppet {
        name,
        version,
        pixels_per_meter,
        gravity,
        nodes,
        params,
        textures,
        extensions,
        swap_groups,
        constraints,
        softbody,
        skin,
        part_sets,
        sprites,
        dropped_texture_slots: builder.dropped_texture_slots,
        dropped_unsupported_bindings: builder.dropped_unsupported_bindings,
        skipped_bindings: builder.skipped_bindings,
        tga_rle_line_crossings: stats.rle_line_crossings,
    })
}

/// Read a big-endian u32 at `at`.
fn be_u32(bytes: &[u8], at: usize) -> Result<u32, RigError> {
    let slice = bytes
        .get(at..at + 4)
        .ok_or_else(|| RigError::new("TRG-INP-002", "input truncated at a length field"))?;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Read the TEX_SECT section starting at `cursor`.
fn read_textures(
    bytes: &[u8],
    cursor: &mut usize,
) -> Result<(Vec<crate::texture::Texture>, DecodeStats), RigError> {
    if bytes.get(*cursor..*cursor + 8) != Some(b"TEX_SECT") {
        return Err(RigError::new("TRG-INP-002", "TEX_SECT magic missing"));
    }
    *cursor += 8;
    let count = be_u32(bytes, *cursor)? as usize;
    *cursor += 4;
    if count > TEXTURES_MAX {
        return Err(RigError::new("TRG-INP-002", "texture count exceeds cap"));
    }
    let mut stats = DecodeStats::default();
    let mut textures = Vec::with_capacity(count);
    for _ in 0..count {
        let len = be_u32(bytes, *cursor)? as usize;
        *cursor += 4;
        if len > TEXTURE_BYTES_MAX {
            return Err(RigError::new("TRG-INP-002", "texture payload exceeds cap"));
        }
        let encoding = *bytes
            .get(*cursor)
            .ok_or_else(|| RigError::new("TRG-INP-002", "texture encoding byte missing"))?;
        *cursor += 1;
        let end = cursor
            .checked_add(len)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| RigError::new("TRG-INP-002", "texture payload overruns input"))?;
        let texture = decode_texture(&bytes[*cursor..end], encoding, &mut stats)?;
        textures.push(texture);
        *cursor = end;
    }
    Ok((textures, stats))
}

/// Read the optional EXT_SECT section, returning (name,
/// payload) pairs in file order. Vendor payloads are carried
/// verbatim; only the estate sections are interpreted (see
/// `parse_swap_groups` and `parse_constraints`).
fn read_extensions(bytes: &[u8], cursor: &mut usize) -> Result<Vec<(String, Vec<u8>)>, RigError> {
    if bytes.get(*cursor..*cursor + 8) != Some(b"EXT_SECT") {
        return Ok(Vec::new());
    }
    *cursor += 8;
    let count = be_u32(bytes, *cursor)? as usize;
    *cursor += 4;
    let mut entries = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let name_len = be_u32(bytes, *cursor)? as usize;
        *cursor += 4;
        let name_end = cursor
            .checked_add(name_len)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| RigError::new("TRG-INP-002", "extension name overruns input"))?;
        let name = String::from_utf8_lossy(&bytes[*cursor..name_end]).into_owned();
        *cursor = name_end;
        let payload_len = be_u32(bytes, *cursor)? as usize;
        *cursor += 4;
        let payload_end = cursor
            .checked_add(payload_len)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| RigError::new("TRG-INP-002", "extension payload overruns input"))?;
        entries.push((name, bytes[*cursor..payload_end].to_vec()));
        *cursor = payload_end;
    }
    Ok(entries)
}

/// The estate swap-group extension section name. EXT_SECT
/// vendor names are reverse-domain in the corpus
/// (`com.inochi2d.creator.FlipConfig`); the estate's is
/// `ai.qompass.torogao.swap-groups`.
pub const SWAP_GROUPS_EXTENSION: &str = "ai.qompass.torogao.swap-groups";
/// Swap-group count cap.
const SWAP_GROUPS_MAX: usize = 256;
/// Members-per-group cap.
const SWAP_GROUP_MEMBERS_MAX: usize = 1024;

/// Parse and validate the estate swap-group declarations,
/// resolving member node names and the selector parameter name
/// to arena indices. The payload is JSON:
///
/// ```json
/// {"version": 1, "groups": [{"name": "face",
///   "selector": "ParamFace",
///   "members": ["face01", "face02", null]}]}
/// ```
///
/// A `null` member is the declared empty member (selecting it
/// shows no member). Unknown JSON keys are ignored, so the
/// payload can grow additively inside version 1. Validation
/// is loud, per the importer's discipline: malformed payloads
/// (TRG-EXT-001), unresolved member/selector references
/// (TRG-EXT-002), and semantic violations — a vec2 selector,
/// a node claimed by two groups (TRG-EXT-003) — are typed
/// refusals, never counted drops: a swap group is estate
/// machinery, not reference data.
fn parse_swap_groups(
    extension_data: &[(String, Vec<u8>)],
    nodes: &[Node],
    params: &[Param],
) -> Result<Vec<SwapGroup>, RigError> {
    let mut payloads = extension_data
        .iter()
        .filter(|(name, _)| name == SWAP_GROUPS_EXTENSION);
    let Some((_, payload)) = payloads.next() else {
        return Ok(Vec::new());
    };
    if payloads.next().is_some() {
        return Err(RigError::new(
            "TRG-EXT-001",
            "duplicate ai.qompass.torogao.swap-groups section",
        ));
    }
    let malformed =
        |why: String| RigError::new("TRG-EXT-001", format!("swap-groups payload: {why}"));
    let text = std::str::from_utf8(payload).map_err(|e| malformed(format!("not UTF-8: {e}")))?;
    let doc: Value = serde_json::from_str(text).map_err(|e| malformed(format!("not JSON: {e}")))?;
    let doc = doc
        .as_object()
        .ok_or_else(|| malformed("root is not an object".to_owned()))?;
    match doc.get("version").and_then(Value::as_u64) {
        Some(1) => {}
        _ => return Err(malformed("\"version\" must be 1".to_owned())),
    }
    let group_values = doc
        .get("groups")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("\"groups\" must be an array".to_owned()))?;
    if group_values.len() > SWAP_GROUPS_MAX {
        return Err(malformed("group count exceeds cap".to_owned()));
    }
    let mut groups: Vec<SwapGroup> = Vec::with_capacity(group_values.len());
    // Node arena index -> claiming group index.
    let mut claimed: Vec<Option<usize>> = vec![None; nodes.len()];
    for group_value in group_values {
        let group_obj = group_value
            .as_object()
            .ok_or_else(|| malformed("group is not an object".to_owned()))?;
        let name = group_obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| malformed("group without a non-empty \"name\"".to_owned()))?;
        if groups.iter().any(|g| g.name == name) {
            return Err(malformed(format!("duplicate group name '{name}'")));
        }
        let selector_name = group_obj
            .get("selector")
            .and_then(Value::as_str)
            .ok_or_else(|| malformed(format!("group '{name}' without a \"selector\"")))?;
        let selector = params
            .iter()
            .position(|p| p.name == selector_name)
            .ok_or_else(|| {
                RigError::new(
                    "TRG-EXT-002",
                    format!("swap group '{name}' selector param '{selector_name}' not found"),
                )
            })?;
        if params[selector].is_vec2 {
            return Err(RigError::new(
                "TRG-EXT-003",
                format!(
                    "swap group '{name}' selector param '{selector_name}' is vec2; \
                     selectors are scalar"
                ),
            ));
        }
        let member_values = group_obj
            .get("members")
            .and_then(Value::as_array)
            .ok_or_else(|| malformed(format!("group '{name}' without a \"members\" array")))?;
        if member_values.len() < 2 {
            return Err(malformed(format!(
                "group '{name}' has fewer than two members"
            )));
        }
        if member_values.len() > SWAP_GROUP_MEMBERS_MAX {
            return Err(malformed(format!(
                "group '{name}' member count exceeds cap"
            )));
        }
        let group_index = groups.len();
        let mut members: Vec<Option<usize>> = Vec::with_capacity(member_values.len());
        for member_value in member_values {
            if member_value.is_null() {
                members.push(None);
                continue;
            }
            let member_name = member_value.as_str().ok_or_else(|| {
                malformed(format!(
                    "group '{name}' member is neither a node name nor null"
                ))
            })?;
            let node = nodes
                .iter()
                .position(|n| n.name == member_name)
                .ok_or_else(|| {
                    RigError::new(
                        "TRG-EXT-002",
                        format!("swap group '{name}' member node '{member_name}' not found"),
                    )
                })?;
            if claimed[node].is_some() {
                return Err(RigError::new(
                    "TRG-EXT-003",
                    format!("node '{member_name}' is claimed by more than one swap group"),
                ));
            }
            claimed[node] = Some(group_index);
            members.push(Some(node));
        }
        groups.push(SwapGroup {
            name: name.to_owned(),
            selector,
            members,
        });
    }
    Ok(groups)
}

/// The estate sprite extension section name, in the same
/// `EXT_SECT` namespace as the swap-group section:
/// `ai.qompass.torogao.sprites`.
pub const SPRITES_EXTENSION: &str = "ai.qompass.torogao.sprites";
/// Sprite binding count cap (the lumen rig's SPRITES_MAX).
const SPRITES_MAX: usize = 64;
/// Atlas path byte cap (the lumen rig's PATH_BYTES_MAX).
const ATLAS_PATH_BYTES_MAX: usize = 256;

/// Parse and validate the estate sprite-binding declarations,
/// resolving node and cell-parameter names to arena indices.
/// The payload is JSON:
///
/// ```json
/// {"version": 1, "sprites": [{"node": "sheet",
///   "atlas": "atlas/sheet.png", "cell_parameter": "ParamCell",
///   "cells": 24, "columns": 6}]}
/// ```
///
/// Field semantics mirror the lumen rig extract: `cells`
/// defaults to 24 and must lie in 1..=4096; the cell parameter
/// may be vec2 (its x component selects, as in lumen). The
/// torogao binding also carries the atlas grid's `columns`
/// (lumen registers columns with the atlas at render time);
/// omitted, it defaults to `cells` -- a single row. Validation
/// is loud, in the swap-group error family: malformed payloads
/// (TRG-EXT-001), unresolved node/parameter references
/// (TRG-EXT-002), and the semantic violation of a grid whose
/// columns do not divide its cells (TRG-EXT-003) are typed
/// refusals, never counted drops. Unknown JSON keys are
/// ignored, so the payload can grow additively inside
/// version 1.
fn parse_sprites(
    extension_data: &[(String, Vec<u8>)],
    nodes: &[Node],
    params: &[Param],
) -> Result<Vec<SpriteBinding>, RigError> {
    let mut payloads = extension_data
        .iter()
        .filter(|(name, _)| name == SPRITES_EXTENSION);
    let Some((_, payload)) = payloads.next() else {
        return Ok(Vec::new());
    };
    if payloads.next().is_some() {
        return Err(RigError::new(
            "TRG-EXT-001",
            "duplicate ai.qompass.torogao.sprites section",
        ));
    }
    let malformed = |why: String| RigError::new("TRG-EXT-001", format!("sprites payload: {why}"));
    let text = std::str::from_utf8(payload).map_err(|e| malformed(format!("not UTF-8: {e}")))?;
    let doc: Value = serde_json::from_str(text).map_err(|e| malformed(format!("not JSON: {e}")))?;
    let doc = doc
        .as_object()
        .ok_or_else(|| malformed("root is not an object".to_owned()))?;
    match doc.get("version").and_then(Value::as_u64) {
        Some(1) => {}
        _ => return Err(malformed("\"version\" must be 1".to_owned())),
    }
    let binding_values = doc
        .get("sprites")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("\"sprites\" must be an array".to_owned()))?;
    if binding_values.len() > SPRITES_MAX {
        return Err(malformed("sprite binding count exceeds cap".to_owned()));
    }
    let mut sprites: Vec<SpriteBinding> = Vec::with_capacity(binding_values.len());
    for binding_value in binding_values {
        let obj = binding_value
            .as_object()
            .ok_or_else(|| malformed("sprite binding is not an object".to_owned()))?;
        let node_name = obj
            .get("node")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| malformed("sprite binding without a non-empty \"node\"".to_owned()))?;
        let node = nodes
            .iter()
            .position(|n| n.name == node_name)
            .ok_or_else(|| {
                RigError::new(
                    "TRG-EXT-002",
                    format!("sprite binding node '{node_name}' not found"),
                )
            })?;
        let atlas = obj
            .get("atlas")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && s.len() <= ATLAS_PATH_BYTES_MAX)
            .ok_or_else(|| {
                malformed(
                    "sprite binding without a non-empty \"atlas\" path within the byte cap"
                        .to_owned(),
                )
            })?;
        let param_name = obj
            .get("cell_parameter")
            .and_then(Value::as_str)
            .ok_or_else(|| malformed("sprite binding without a \"cell_parameter\"".to_owned()))?;
        let cell_parameter = params
            .iter()
            .position(|p| p.name == param_name)
            .ok_or_else(|| {
                RigError::new(
                    "TRG-EXT-002",
                    format!("sprite binding cell_parameter '{param_name}' not found"),
                )
            })?;
        let cells = match obj.get("cells") {
            None => crate::sprite::CELLS_DEFAULT,
            Some(v) => v
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n >= 1 && *n <= crate::sprite::CELLS_MAX)
                .ok_or_else(|| {
                    malformed("sprite \"cells\" is not an integer in 1..=4096".to_owned())
                })?,
        };
        let columns = match obj.get("columns") {
            None => cells,
            Some(v) => v
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n >= 1 && *n <= crate::sprite::COLUMNS_MAX)
                .ok_or_else(|| {
                    malformed("sprite \"columns\" is not an integer in 1..=1024".to_owned())
                })?,
        };
        if cells % columns != 0 {
            return Err(RigError::new(
                "TRG-EXT-003",
                format!(
                    "sprite binding on node '{node_name}': grid of {columns} columns \
                     does not divide its {cells} cells"
                ),
            ));
        }
        sprites.push(SpriteBinding {
            node,
            atlas: atlas.to_owned(),
            cell_parameter,
            cells,
            columns,
        });
    }
    Ok(sprites)
}

/// The estate constraints extension section name, in the same
/// `EXT_SECT` namespace as the swap-group section:
/// `ai.qompass.torogao.constraints`.
pub const CONSTRAINTS_EXTENSION: &str = "ai.qompass.torogao.constraints";
/// Constraint count cap (rides + IK chains together).
const CONSTRAINTS_MAX: usize = 1024;

/// Parse and validate the estate constraint declarations,
/// resolving node and parameter names to arena indices. The
/// payload is JSON, one ordered list for both kinds:
///
/// ```json
/// {"version": 1, "constraints": [
///   {"kind": "ride", "name": "mouth-ride", "node": "mouth",
///    "source": "face_center", "translate": 1.0, "rotate": 1.0,
///    "scale": 1.0},
///   {"kind": "ik", "name": "arm-l", "root": "arm_L_U",
///    "mid": "arm_L_D", "end": "hand_L",
///    "target_param": "ParamArmTarget", "pole": [0.0, -1.0]}]}
/// ```
///
/// A ride's mix weights default to 1.0 (full copy) when absent.
/// An IK entry carries exactly one of `target_param` /
/// `target_node`. Unknown JSON keys are ignored, so the payload
/// can grow additively inside version 1. Validation is loud,
/// in the swap-group error family: malformed payloads and
/// out-of-range values (TRG-EXT-001), unresolved references
/// (TRG-EXT-002), and semantic violations (TRG-EXT-003) — a
/// node claimed as the subject of two constraints, a ride of a
/// node onto itself, a scalar IK target parameter, an IK chain
/// whose joints are not direct parent/child, coincident rest
/// joint origins (a zero-length bone), a zero pole vector, and
/// any dependency cycle through the constraint graph (a rider
/// may not ride its own descendant, directly or through other
/// constraints: file-order evaluation must never resolve a
/// cycle by ordering luck).
fn parse_constraints(
    extension_data: &[(String, Vec<u8>)],
    nodes: &[Node],
    params: &[Param],
) -> Result<Vec<Constraint>, RigError> {
    let mut payloads = extension_data
        .iter()
        .filter(|(name, _)| name == CONSTRAINTS_EXTENSION);
    let Some((_, payload)) = payloads.next() else {
        return Ok(Vec::new());
    };
    if payloads.next().is_some() {
        return Err(RigError::new(
            "TRG-EXT-001",
            "duplicate ai.qompass.torogao.constraints section",
        ));
    }
    let malformed =
        |why: String| RigError::new("TRG-EXT-001", format!("constraints payload: {why}"));
    let text = std::str::from_utf8(payload).map_err(|e| malformed(format!("not UTF-8: {e}")))?;
    let doc: Value = serde_json::from_str(text).map_err(|e| malformed(format!("not JSON: {e}")))?;
    let doc = doc
        .as_object()
        .ok_or_else(|| malformed("root is not an object".to_owned()))?;
    match doc.get("version").and_then(Value::as_u64) {
        Some(1) => {}
        _ => return Err(malformed("\"version\" must be 1".to_owned())),
    }
    let entries = doc
        .get("constraints")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("\"constraints\" must be an array".to_owned()))?;
    if entries.len() > CONSTRAINTS_MAX {
        return Err(malformed("constraint count exceeds cap".to_owned()));
    }
    let resolve_node = |name: &str, what: &str| -> Result<usize, RigError> {
        nodes.iter().position(|n| n.name == name).ok_or_else(|| {
            RigError::new(
                "TRG-EXT-002",
                format!("constraint {what} node '{name}' not found"),
            )
        })
    };
    // Node arena index -> claiming constraint index. A node may
    // be the *subject* of at most one constraint (a ride's rider,
    // or one IK chain's root/mid/end); sources and targets are
    // shared freely.
    let mut claimed: Vec<Option<usize>> = vec![None; nodes.len()];
    let claim = |claimed: &mut Vec<Option<usize>>,
                 node: usize,
                 constraint_index: usize,
                 name: &str|
     -> Result<(), RigError> {
        if claimed[node].is_some() {
            return Err(RigError::new(
                "TRG-EXT-003",
                format!(
                    "node '{}' is the subject of more than one constraint \
                     (constraint '{name}')",
                    nodes[node].name
                ),
            ));
        }
        claimed[node] = Some(constraint_index);
        Ok(())
    };
    let mut constraints: Vec<Constraint> = Vec::with_capacity(entries.len());
    for entry in entries {
        let index = constraints.len();
        let obj = entry
            .as_object()
            .ok_or_else(|| malformed("constraint is not an object".to_owned()))?;
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| malformed("constraint without a non-empty \"name\"".to_owned()))?;
        if constraints.iter().any(|c| c.name() == name) {
            return Err(malformed(format!("duplicate constraint name '{name}'")));
        }
        let name = name.to_owned();
        match obj.get("kind").and_then(Value::as_str) {
            Some("ride") => {
                let node_name = obj
                    .get("node")
                    .and_then(Value::as_str)
                    .ok_or_else(|| malformed(format!("ride '{name}' without a \"node\"")))?;
                let source_name = obj
                    .get("source")
                    .and_then(Value::as_str)
                    .ok_or_else(|| malformed(format!("ride '{name}' without a \"source\"")))?;
                let node = resolve_node(node_name, "ride")?;
                let source = resolve_node(source_name, "ride source")?;
                if node == source {
                    return Err(RigError::new(
                        "TRG-EXT-003",
                        format!("ride '{name}' rides node '{node_name}' onto itself"),
                    ));
                }
                let mix = |key: &str| -> Result<f32, RigError> {
                    match obj.get(key) {
                        None => Ok(1.0),
                        Some(value) => {
                            let v = value.as_f64().ok_or_else(|| {
                                malformed(format!("ride '{name}' mix \"{key}\" is not a number"))
                            })? as f32;
                            if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                                return Err(malformed(format!(
                                    "ride '{name}' mix \"{key}\" is outside [0, 1]"
                                )));
                            }
                            Ok(v)
                        }
                    }
                };
                let translate = mix("translate")?;
                let rotate = mix("rotate")?;
                let scale = mix("scale")?;
                claim(&mut claimed, node, index, &name)?;
                constraints.push(Constraint::Ride(RideConstraint {
                    name,
                    node,
                    source,
                    translate,
                    rotate,
                    scale,
                }));
            }
            Some("ik") => {
                let joint = |key: &str| -> Result<usize, RigError> {
                    let joint_name = obj
                        .get(key)
                        .and_then(Value::as_str)
                        .ok_or_else(|| malformed(format!("ik '{name}' without a \"{key}\"")))?;
                    resolve_node(joint_name, "ik")
                };
                let root = joint("root")?;
                let mid = joint("mid")?;
                let end = joint("end")?;
                let target = match (obj.get("target_param"), obj.get("target_node")) {
                    (Some(param_value), None) => {
                        let param_name = param_value.as_str().ok_or_else(|| {
                            malformed(format!("ik '{name}' \"target_param\" is not a name"))
                        })?;
                        let param = params
                            .iter()
                            .position(|p| p.name == param_name)
                            .ok_or_else(|| {
                                RigError::new(
                                    "TRG-EXT-002",
                                    format!("ik '{name}' target param '{param_name}' not found"),
                                )
                            })?;
                        if !params[param].is_vec2 {
                            return Err(RigError::new(
                                "TRG-EXT-003",
                                format!(
                                    "ik '{name}' target param '{param_name}' is scalar; \
                                     IK targets are vec2 (a position in model space)"
                                ),
                            ));
                        }
                        IkTarget::Param(param)
                    }
                    (None, Some(node_value)) => {
                        let node_name = node_value.as_str().ok_or_else(|| {
                            malformed(format!("ik '{name}' \"target_node\" is not a name"))
                        })?;
                        IkTarget::Node(resolve_node(node_name, "ik target")?)
                    }
                    _ => {
                        return Err(malformed(format!(
                            "ik '{name}' must carry exactly one of \
                             \"target_param\" / \"target_node\""
                        )));
                    }
                };
                let pole_raw = obj
                    .get("pole")
                    .and_then(Value::as_array)
                    .filter(|items| items.len() == 2)
                    .ok_or_else(|| {
                        malformed(format!("ik '{name}' without a \"pole\" [x, y] pair"))
                    })?;
                let pole = Vec2::new(
                    pole_raw[0].as_f64().unwrap_or(f64::NAN) as f32,
                    pole_raw[1].as_f64().unwrap_or(f64::NAN) as f32,
                );
                if !pole.x.is_finite() || !pole.y.is_finite() {
                    return Err(malformed(format!(
                        "ik '{name}' pole components must be finite numbers"
                    )));
                }
                if pole == Vec2::ZERO {
                    return Err(RigError::new(
                        "TRG-EXT-003",
                        format!(
                            "ik '{name}' pole is the zero vector; the bend side must be authored"
                        ),
                    ));
                }
                if nodes[mid].parent != Some(root) || nodes[end].parent != Some(mid) {
                    return Err(RigError::new(
                        "TRG-EXT-003",
                        format!(
                            "ik '{name}' chain is not root -> mid -> end in direct \
                             parent/child steps"
                        ),
                    ));
                }
                if nodes[mid].offset.translation.xy().length() == 0.0
                    || nodes[end].offset.translation.xy().length() == 0.0
                {
                    return Err(RigError::new(
                        "TRG-EXT-003",
                        format!(
                            "ik '{name}' has a zero-length bone at rest \
                             (coincident joint origins)"
                        ),
                    ));
                }
                claim(&mut claimed, root, index, &name)?;
                claim(&mut claimed, mid, index, &name)?;
                claim(&mut claimed, end, index, &name)?;
                constraints.push(Constraint::Ik(IkConstraint {
                    name,
                    root,
                    mid,
                    end,
                    target,
                    pole,
                }));
            }
            _ => {
                return Err(malformed(format!(
                    "constraint '{name}' has a missing or unknown \"kind\" \
                     (want \"ride\" or \"ik\")"
                )));
            }
        }
    }
    check_constraint_cycles(nodes, &constraints)?;
    Ok(constraints)
}

/// The estate skinning extension section name, in the same
/// `EXT_SECT` namespace as the swap-group section:
/// `ai.qompass.torogao.skinning`.
pub const SKINNING_EXTENSION: &str = "ai.qompass.torogao.skinning";
/// Declared-bone count cap.
const SKIN_BONES_MAX: usize = 256;
/// Skinned-part count cap.
const SKIN_PARTS_MAX: usize = 256;

/// Parse and validate the estate skinning declaration,
/// resolving bone and part names to arena indices. The
/// payload is JSON:
///
/// ```json
/// {"version": 1,
///  "bones": ["bone_root", "bone_tip"],
///  "parts": [{"part": "arm_mesh",
///             "weights": [[["bone_root", 0.75], ["bone_tip", 0.25]]]}]}
/// ```
///
/// `weights` is per-vertex (parallel to the part's mesh
/// verts); each vertex entry carries
/// 1..=[`MAX_INFLUENCES_PER_VERTEX`] `[bone name, weight]`
/// pairs. Validation is loud, in the swap-group error family:
/// malformed payloads, bad shapes, out-of-range weights and
/// weight sums off 1.0 by more than
/// [`WEIGHT_SUM_TOLERANCE`] (TRG-EXT-001, no silent
/// renormalization), unresolved bone/part names
/// (TRG-EXT-002), and semantic violations (TRG-EXT-003): a
/// part named twice is a malformed duplicate (TRG-EXT-001,
/// mirroring duplicate group names), while a skinned target
/// that is not a part node, an influence naming a bone outside
/// the declared bone list, and the cycle rule — a declared
/// bone that is a skinned part's own node or a descendant of
/// any skinned part (see `crate::skin` for the rule's
/// statement) — are TRG-EXT-003.
fn parse_skinning(
    extension_data: &[(String, Vec<u8>)],
    nodes: &[Node],
) -> Result<Option<SkinDecl>, RigError> {
    let mut payloads = extension_data
        .iter()
        .filter(|(name, _)| name == SKINNING_EXTENSION);
    let Some((_, payload)) = payloads.next() else {
        return Ok(None);
    };
    if payloads.next().is_some() {
        return Err(RigError::new(
            "TRG-EXT-001",
            "duplicate ai.qompass.torogao.skinning section",
        ));
    }
    let malformed = |why: String| RigError::new("TRG-EXT-001", format!("skinning payload: {why}"));
    let text = std::str::from_utf8(payload).map_err(|e| malformed(format!("not UTF-8: {e}")))?;
    let doc: Value = serde_json::from_str(text).map_err(|e| malformed(format!("not JSON: {e}")))?;
    let doc = doc
        .as_object()
        .ok_or_else(|| malformed("root is not an object".to_owned()))?;
    match doc.get("version").and_then(Value::as_u64) {
        Some(1) => {}
        _ => return Err(malformed("\"version\" must be 1".to_owned())),
    }
    let resolve_node = |name: &str, what: &str| -> Result<usize, RigError> {
        nodes.iter().position(|n| n.name == name).ok_or_else(|| {
            RigError::new(
                "TRG-EXT-002",
                format!("skinning {what} node '{name}' not found"),
            )
        })
    };
    let bone_values = doc
        .get("bones")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("\"bones\" must be an array".to_owned()))?;
    if bone_values.is_empty() || bone_values.len() > SKIN_BONES_MAX {
        return Err(malformed(format!(
            "bone count {} is outside 1..={SKIN_BONES_MAX}",
            bone_values.len()
        )));
    }
    let mut bones: Vec<usize> = Vec::with_capacity(bone_values.len());
    for bone_value in bone_values {
        let bone_name = bone_value
            .as_str()
            .ok_or_else(|| malformed("bone entry is not a node name".to_owned()))?;
        let bone = resolve_node(bone_name, "bone")?;
        if bones.contains(&bone) {
            return Err(malformed(format!("duplicate bone name '{bone_name}'")));
        }
        bones.push(bone);
    }
    let part_values = doc
        .get("parts")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("\"parts\" must be an array".to_owned()))?;
    if part_values.is_empty() || part_values.len() > SKIN_PARTS_MAX {
        return Err(malformed(format!(
            "skinned part count {} is outside 1..={SKIN_PARTS_MAX}",
            part_values.len()
        )));
    }
    let mut parts: Vec<PartSkin> = Vec::with_capacity(part_values.len());
    for part_value in part_values {
        let part_obj = part_value
            .as_object()
            .ok_or_else(|| malformed("skinned part is not an object".to_owned()))?;
        let part_name = part_obj
            .get("part")
            .and_then(Value::as_str)
            .ok_or_else(|| malformed("skinned part without a \"part\" name".to_owned()))?;
        let part = resolve_node(part_name, "part")?;
        if parts.iter().any(|p| p.part == part) {
            return Err(malformed(format!("part '{part_name}' named twice")));
        }
        let vertex_count = match &nodes[part].kind {
            NodeKind::Part(part_node) => part_node.mesh.verts.len(),
            _ => {
                return Err(RigError::new(
                    "TRG-EXT-003",
                    format!("skinning part '{part_name}' is not a part node"),
                ));
            }
        };
        let weight_values = part_obj
            .get("weights")
            .and_then(Value::as_array)
            .ok_or_else(|| malformed(format!("part '{part_name}' without a \"weights\" array")))?;
        if weight_values.len() != vertex_count {
            return Err(malformed(format!(
                "part '{part_name}' weight count {} does not match its vertex count {vertex_count}",
                weight_values.len()
            )));
        }
        let mut influences: Vec<Vec<BoneWeight>> = Vec::with_capacity(vertex_count);
        for (vertex, vertex_value) in weight_values.iter().enumerate() {
            let entries = vertex_value.as_array().ok_or_else(|| {
                malformed(format!(
                    "part '{part_name}' vertex {vertex} influences are not an array"
                ))
            })?;
            if entries.is_empty() {
                return Err(malformed(format!(
                    "part '{part_name}' vertex {vertex} has an empty influence list"
                )));
            }
            if entries.len() > MAX_INFLUENCES_PER_VERTEX {
                return Err(malformed(format!(
                    "part '{part_name}' vertex {vertex} has {} influences, over the cap {MAX_INFLUENCES_PER_VERTEX}",
                    entries.len()
                )));
            }
            let mut vertex_influences: Vec<BoneWeight> = Vec::with_capacity(entries.len());
            let mut sum = 0.0f32;
            for entry in entries {
                let pair = entry
                    .as_array()
                    .filter(|items| items.len() == 2)
                    .ok_or_else(|| {
                        malformed(format!(
                            "part '{part_name}' vertex {vertex} influence is not a [bone, weight] pair"
                        ))
                    })?;
                let bone_name = pair[0].as_str().ok_or_else(|| {
                    malformed(format!(
                        "part '{part_name}' vertex {vertex} influence bone is not a name"
                    ))
                })?;
                let bone = resolve_node(bone_name, "influence bone")?;
                if !bones.contains(&bone) {
                    return Err(RigError::new(
                        "TRG-EXT-003",
                        format!(
                            "part '{part_name}' vertex {vertex} influence bone '{bone_name}' \
                             is not in the declared bones list"
                        ),
                    ));
                }
                if vertex_influences.iter().any(|i| i.bone == bone) {
                    return Err(malformed(format!(
                        "part '{part_name}' vertex {vertex} names bone '{bone_name}' twice"
                    )));
                }
                let weight = pair[1].as_f64().ok_or_else(|| {
                    malformed(format!(
                        "part '{part_name}' vertex {vertex} weight is not a number"
                    ))
                })? as f32;
                if !weight.is_finite() || !(0.0..=1.0).contains(&weight) {
                    return Err(malformed(format!(
                        "part '{part_name}' vertex {vertex} weight {weight} is outside [0, 1]"
                    )));
                }
                sum += weight;
                vertex_influences.push(BoneWeight { bone, weight });
            }
            if (sum - 1.0).abs() > WEIGHT_SUM_TOLERANCE {
                return Err(malformed(format!(
                    "part '{part_name}' vertex {vertex} weights sum to {sum}, not 1 \
                     (tolerance {WEIGHT_SUM_TOLERANCE}); no renormalization is applied"
                )));
            }
            influences.push(vertex_influences);
        }
        parts.push(PartSkin { part, influences });
    }
    // The cycle rule (see `crate::skin`): no declared bone may
    // be a skinned part's own node or lie in any skinned
    // part's subtree.
    for &bone in &bones {
        for part_skin in &parts {
            if bone == part_skin.part || is_descendant(nodes, bone, part_skin.part) {
                return Err(RigError::new(
                    "TRG-EXT-003",
                    format!(
                        "skinning bone '{}' is skinned part '{}' or one of its descendants; \
                         bones may not live inside a skinned part's subtree",
                        nodes[bone].name, nodes[part_skin.part].name
                    ),
                ));
            }
        }
    }
    Ok(Some(SkinDecl { bones, parts }))
}

/// True when `node` is a strict descendant of `ancestor` in
/// the node tree (parent-chain walk; depth is capped at
/// import, so the walk is bounded).
fn is_descendant(nodes: &[Node], node: usize, ancestor: usize) -> bool {
    let mut current = nodes[node].parent;
    while let Some(index) = current {
        if index == ancestor {
            return true;
        }
        current = nodes[index].parent;
    }
    false
}

/// The estate part-sets extension section name, in the same
/// `EXT_SECT` namespace: `ai.qompass.torogao.part-sets`.
pub const PART_SETS_EXTENSION: &str = "ai.qompass.torogao.part-sets";
/// Part-set collection count cap.
const PART_SET_COLLECTIONS_MAX: usize = 64;
/// Sets-per-collection cap.
const PART_SETS_PER_COLLECTION_MAX: usize = 1024;

/// Parse and validate the estate part-set declarations,
/// resolving selector parameter and swap-group names to arena
/// indices. The payload is JSON:
///
/// ```json
/// {"version": 1,
///  "collections": [{"name": "face", "selector": "ParamFaceSet",
///    "sets": [{"name": "face01", "select": {"eyes": 0, "mouth": 1}},
///             {"name": "face02", "select": {"eyes": 2, "mouth": 0}}]}]}
/// ```
///
/// A collection claims the union of the groups its sets name;
/// every set must select every claimed group (a partial set
/// refuses). Validation is loud, in the swap-group error
/// family: malformed payloads, duplicate names, zero sets
/// (TRG-EXT-001), unresolved selector/group references
/// (TRG-EXT-002), and semantic violations (TRG-EXT-003): a
/// vec2 selector, a member position out of range, a set
/// selecting the same group twice (detected on the raw text —
/// a parsed JSON object cannot represent the duplicate), a
/// partial set, and two collections claiming the same group.
fn parse_part_sets(
    extension_data: &[(String, Vec<u8>)],
    params: &[Param],
    swap_groups: &[SwapGroup],
) -> Result<Vec<PartSetCollection>, RigError> {
    let mut payloads = extension_data
        .iter()
        .filter(|(name, _)| name == PART_SETS_EXTENSION);
    let Some((_, payload)) = payloads.next() else {
        return Ok(Vec::new());
    };
    if payloads.next().is_some() {
        return Err(RigError::new(
            "TRG-EXT-001",
            "duplicate ai.qompass.torogao.part-sets section",
        ));
    }
    let malformed = |why: String| RigError::new("TRG-EXT-001", format!("part-sets payload: {why}"));
    let text = std::str::from_utf8(payload).map_err(|e| malformed(format!("not UTF-8: {e}")))?;
    if let Some(group) = duplicate_select_key(text) {
        return Err(RigError::new(
            "TRG-EXT-003",
            format!("a part set selects group '{group}' twice"),
        ));
    }
    let doc: Value = serde_json::from_str(text).map_err(|e| malformed(format!("not JSON: {e}")))?;
    let doc = doc
        .as_object()
        .ok_or_else(|| malformed("root is not an object".to_owned()))?;
    match doc.get("version").and_then(Value::as_u64) {
        Some(1) => {}
        _ => return Err(malformed("\"version\" must be 1".to_owned())),
    }
    let collection_values = doc
        .get("collections")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("\"collections\" must be an array".to_owned()))?;
    if collection_values.len() > PART_SET_COLLECTIONS_MAX {
        return Err(malformed("collection count exceeds cap".to_owned()));
    }
    // Swap group arena index -> claiming collection index.
    let mut claimed: Vec<Option<usize>> = vec![None; swap_groups.len()];
    let mut collections: Vec<PartSetCollection> = Vec::with_capacity(collection_values.len());
    for collection_value in collection_values {
        let collection_index = collections.len();
        let collection_obj = collection_value
            .as_object()
            .ok_or_else(|| malformed("collection is not an object".to_owned()))?;
        let name = collection_obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| malformed("collection without a non-empty \"name\"".to_owned()))?;
        if collections.iter().any(|c| c.name == name) {
            return Err(malformed(format!("duplicate collection name '{name}'")));
        }
        let name = name.to_owned();
        let selector_name = collection_obj
            .get("selector")
            .and_then(Value::as_str)
            .ok_or_else(|| malformed(format!("collection '{name}' without a \"selector\"")))?;
        let selector = params
            .iter()
            .position(|p| p.name == selector_name)
            .ok_or_else(|| {
                RigError::new(
                    "TRG-EXT-002",
                    format!(
                        "part-set collection '{name}' selector param '{selector_name}' not found"
                    ),
                )
            })?;
        if params[selector].is_vec2 {
            return Err(RigError::new(
                "TRG-EXT-003",
                format!(
                    "part-set collection '{name}' selector param '{selector_name}' is vec2; \
                     selectors are scalar"
                ),
            ));
        }
        let set_values = collection_obj
            .get("sets")
            .and_then(Value::as_array)
            .ok_or_else(|| malformed(format!("collection '{name}' without a \"sets\" array")))?;
        if set_values.is_empty() {
            return Err(malformed(format!("collection '{name}' has zero sets")));
        }
        if set_values.len() > PART_SETS_PER_COLLECTION_MAX {
            return Err(malformed(format!(
                "collection '{name}' set count exceeds cap"
            )));
        }
        let mut sets: Vec<PartSet> = Vec::with_capacity(set_values.len());
        // Groups this collection claims (union over its sets).
        let mut claims: Vec<usize> = Vec::new();
        for set_value in set_values {
            let set_obj = set_value
                .as_object()
                .ok_or_else(|| malformed("part set is not an object".to_owned()))?;
            let set_name = set_obj
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    malformed(format!(
                        "collection '{name}' has a set without a non-empty \"name\""
                    ))
                })?;
            if sets.iter().any(|s| s.name == set_name) {
                return Err(malformed(format!(
                    "duplicate set name '{set_name}' in collection '{name}'"
                )));
            }
            let select = set_obj
                .get("select")
                .and_then(Value::as_object)
                .ok_or_else(|| {
                    malformed(format!(
                        "set '{set_name}' in collection '{name}' without a \"select\" object"
                    ))
                })?;
            if select.is_empty() {
                return Err(malformed(format!(
                    "set '{set_name}' in collection '{name}' selects no groups"
                )));
            }
            let mut selections: Vec<(usize, usize)> = Vec::with_capacity(select.len());
            for (group_name, position_value) in select {
                let group = swap_groups
                    .iter()
                    .position(|g| &g.name == group_name)
                    .ok_or_else(|| {
                        RigError::new(
                            "TRG-EXT-002",
                            format!(
                                "set '{set_name}' in collection '{name}' names unknown \
                                 swap group '{group_name}'"
                            ),
                        )
                    })?;
                let position = position_value.as_u64().ok_or_else(|| {
                    malformed(format!(
                        "set '{set_name}' member position for group '{group_name}' \
                         is not a non-negative integer"
                    ))
                })?;
                let position = usize::try_from(position).map_err(|_| {
                    malformed(format!(
                        "set '{set_name}' member position for group '{group_name}' is out of range"
                    ))
                })?;
                if position >= swap_groups[group].members.len() {
                    return Err(RigError::new(
                        "TRG-EXT-003",
                        format!(
                            "set '{set_name}' selects member {position} of swap group \
                             '{group_name}', which has {} members",
                            swap_groups[group].members.len()
                        ),
                    ));
                }
                if selections.iter().any(|&(g, _)| g == group) {
                    return Err(RigError::new(
                        "TRG-EXT-003",
                        format!("set '{set_name}' selects group '{group_name}' twice"),
                    ));
                }
                selections.push((group, position));
                if !claims.contains(&group) {
                    claims.push(group);
                }
            }
            selections.sort_unstable();
            sets.push(PartSet {
                name: set_name.to_owned(),
                selections,
            });
        }
        // Completeness: every set selects every claimed group.
        claims.sort_unstable();
        for set in &sets {
            let selected: Vec<usize> = set.selections.iter().map(|&(g, _)| g).collect();
            if selected != claims {
                return Err(RigError::new(
                    "TRG-EXT-003",
                    format!(
                        "set '{}' in collection '{name}' is partial: it selects {} of the \
                         {} groups the collection claims (a set is a complete configuration)",
                        set.name,
                        selected.len(),
                        claims.len()
                    ),
                ));
            }
        }
        for &group in &claims {
            if claimed[group].is_some() {
                return Err(RigError::new(
                    "TRG-EXT-003",
                    format!(
                        "swap group '{}' is claimed by more than one part-set collection",
                        swap_groups[group].name
                    ),
                ));
            }
            claimed[group] = Some(collection_index);
        }
        collections.push(PartSetCollection {
            name,
            selector,
            sets,
        });
    }
    Ok(collections)
}

/// Scan raw payload text for a duplicate key inside any
/// `"select"` object. A parsed `serde_json::Value` collapses
/// duplicate object keys (last wins), so the "set selects the
/// same group twice" refusal can only be checked on the text.
/// This is a structural tokenizer, not a JSON parser: it
/// tracks object/array nesting and string tokens (with escape
/// skipping), records the keys of objects that are the value
/// of a `"select"` key, and returns the first duplicated key.
/// Malformed text yields `None` here; the real parse that
/// follows refuses it as malformed.
fn duplicate_select_key(text: &str) -> Option<String> {
    #[derive(PartialEq)]
    enum ObjState {
        Key,
        Value,
        Comma,
    }
    struct ObjFrame {
        select: bool,
        state: ObjState,
        keys: Vec<String>,
        current_key: Option<String>,
    }
    enum Frame {
        Obj(ObjFrame),
        Arr,
    }
    let bytes = text.as_bytes();
    let mut stack: Vec<Frame> = Vec::new();
    let mut i = 0usize;
    // Read a string token starting at `bytes[i] == '"'`; returns
    // its raw inner text and advances past the closing quote.
    let read_string = |i: &mut usize| -> String {
        *i += 1;
        let start = *i;
        let mut end = start;
        while end < bytes.len() {
            match bytes[end] {
                b'\\' => end += 2,
                b'"' => break,
                _ => end += 1,
            }
        }
        let raw = String::from_utf8_lossy(&bytes[start..end.min(bytes.len())]).into_owned();
        *i = (end + 1).min(bytes.len());
        raw
    };
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let token = read_string(&mut i);
                if let Some(Frame::Obj(frame)) = stack.last_mut() {
                    match frame.state {
                        ObjState::Key => {
                            if frame.select && frame.keys.contains(&token) {
                                return Some(token);
                            }
                            frame.keys.push(token.clone());
                            frame.current_key = Some(token);
                            frame.state = ObjState::Value;
                        }
                        ObjState::Value => {
                            frame.state = ObjState::Comma;
                        }
                        ObjState::Comma => {}
                    }
                }
            }
            b'{' => {
                let select = matches!(
                    stack.last(),
                    Some(Frame::Obj(frame))
                        if frame.state == ObjState::Value
                            && frame.current_key.as_deref() == Some("select")
                );
                stack.push(Frame::Obj(ObjFrame {
                    select,
                    state: ObjState::Key,
                    keys: Vec::new(),
                    current_key: None,
                }));
                i += 1;
            }
            b'[' => {
                stack.push(Frame::Arr);
                i += 1;
            }
            b'}' | b']' => {
                stack.pop();
                if let Some(Frame::Obj(frame)) = stack.last_mut() {
                    if frame.state == ObjState::Value {
                        frame.state = ObjState::Comma;
                    }
                }
                i += 1;
            }
            b',' => {
                if let Some(Frame::Obj(frame)) = stack.last_mut() {
                    if frame.state == ObjState::Comma {
                        frame.state = ObjState::Key;
                    }
                }
                i += 1;
            }
            b'0'..=b'9' | b'-' | b't' | b'f' | b'n' => {
                // A scalar value token: consume to a delimiter.
                while i < bytes.len()
                    && !matches!(bytes[i], b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r')
                {
                    i += 1;
                }
                if let Some(Frame::Obj(frame)) = stack.last_mut() {
                    if frame.state == ObjState::Value {
                        frame.state = ObjState::Comma;
                    }
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// Parse and validate the estate softbody declaration,
/// resolving its names against the puppet's nodes and swap
/// groups. The payload is the version-1 JSON documented in
/// `crate::softbody`. Returns `None` when the section is
/// absent. One cross-extension rule runs here, where both
/// parses are in hand: a node claimed as the subject of a
/// constraint (a ride's rider, an IK chain's joints) may not
/// also be a softbody chain joint — the constraint pass and
/// the softbody write-back both move nodes, and a node with
/// two movers has no defined order (TRG-EXT-003).
fn parse_softbody(
    extension_data: &[(String, Vec<u8>)],
    nodes: &[Node],
    swap_groups: &[SwapGroup],
    constraints: &[Constraint],
) -> Result<Option<SoftbodyDecl>, RigError> {
    let mut payloads = extension_data
        .iter()
        .filter(|(name, _)| name == crate::softbody::SOFTBODY_EXTENSION);
    let Some((_, payload)) = payloads.next() else {
        return Ok(None);
    };
    if payloads.next().is_some() {
        return Err(RigError::new(
            "TRG-EXT-001",
            "duplicate ai.qompass.torogao.softbody section",
        ));
    }
    let names = parse_softbody_payload(payload)?;
    let node_info: Vec<NodeInfo> = nodes
        .iter()
        .map(|n| NodeInfo {
            name: n.name.clone(),
            parent: n.parent,
            rest_translation: n.offset.translation,
        })
        .collect();
    let decl = resolve_softbody(names, &node_info, swap_groups)?;
    for region in &decl.regions {
        for chain in &region.chains {
            for &joint in &chain.joints {
                let constrained = constraints.iter().any(|c| match c {
                    Constraint::Ride(ride) => ride.node == joint,
                    Constraint::Ik(ik) => ik.root == joint || ik.mid == joint || ik.end == joint,
                });
                if constrained {
                    return Err(RigError::new(
                        "TRG-EXT-003",
                        format!(
                            "softbody chain joint '{}' is also the subject of a constraint",
                            nodes[joint].name
                        ),
                    ));
                }
            }
        }
    }
    Ok(Some(decl))
}

/// Refuse dependency cycles through the constraint graph. The
/// graph's edges are: every node depends on its parent (the
/// structural transform dependency), a ride's rider depends on
/// its source, and an IK chain's joints depend on a node
/// target. Any cycle — a rider riding its own descendant, two
/// rides chasing each other, a chain targeting a node inside
/// itself — is a TRG-EXT-003 refusal: the pass evaluates in
/// declaration order and must never resolve a cycle by luck.
/// Kahn elimination, iterative (tree depth and constraint
/// chains are both bounded, but neither bounds a DFS stack).
fn check_constraint_cycles(nodes: &[Node], constraints: &[Constraint]) -> Result<(), RigError> {
    // dependents[d] = nodes that depend on d; open[x] = how
    // many dependencies of x are not yet eliminated.
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    let mut open = vec![0usize; nodes.len()];
    let edge = |dependents: &mut Vec<Vec<usize>>, open: &mut [usize], from: usize, to: usize| {
        dependents[to].push(from);
        open[from] += 1;
    };
    for (index, node) in nodes.iter().enumerate() {
        if let Some(parent) = node.parent {
            edge(&mut dependents, &mut open, index, parent);
        }
    }
    for constraint in constraints {
        match constraint {
            Constraint::Ride(ride) => edge(&mut dependents, &mut open, ride.node, ride.source),
            Constraint::Ik(ik) => {
                if let IkTarget::Node(target) = ik.target {
                    edge(&mut dependents, &mut open, ik.root, target);
                    edge(&mut dependents, &mut open, ik.mid, target);
                    edge(&mut dependents, &mut open, ik.end, target);
                }
            }
        }
    }
    let mut queue: Vec<usize> = (0..nodes.len()).filter(|&i| open[i] == 0).collect();
    let mut eliminated = 0usize;
    while let Some(node) = queue.pop() {
        eliminated += 1;
        for &dependent in &dependents[node] {
            open[dependent] -= 1;
            if open[dependent] == 0 {
                queue.push(dependent);
            }
        }
    }
    if eliminated != nodes.len() {
        return Err(RigError::new(
            "TRG-EXT-003",
            "constraint declarations form a dependency cycle \
             (a rider or chain depends on its own descendant)",
        ));
    }
    Ok(())
}

/// Meta fields: (name, version), both tolerant of absence.
fn parse_meta(root: &Map<String, Value>) -> (Option<String>, String) {
    let Some(meta) = root.get("meta").and_then(Value::as_object) else {
        return (None, String::new());
    };
    let name = meta.get("name").and_then(Value::as_str).map(str::to_owned);
    let version = match meta.get("version") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    (name, version)
}

/// Physics globals with the format's usual defaults.
fn parse_physics_globals(root: &Map<String, Value>) -> (f32, f32) {
    let Some(physics) = root.get("physics").and_then(Value::as_object) else {
        return (100.0, 1.0);
    };
    (
        get_f32(physics, "pixelsPerMeter").unwrap_or(100.0),
        get_f32(physics, "gravity").unwrap_or(1.0),
    )
}

/// Import scratch state: counters plus fix-ups that need the whole
/// record (mask sources, physics parameter targets).
#[derive(Default)]
struct Builder {
    dropped_texture_slots: usize,
    dropped_unsupported_bindings: usize,
    skipped_bindings: usize,
    textures_len: usize,
    pending_masks: Vec<(usize, u32, MaskMode)>,
    pending_physics: Vec<(usize, u32)>,
}

impl Builder {
    fn parse_nodes(&mut self, root: &Map<String, Value>) -> Result<Vec<Node>, RigError> {
        let root_value = root
            .get("nodes")
            .ok_or_else(|| RigError::new("TRG-INP-006", "payload has no nodes tree"))?;
        let mut nodes: Vec<Node> = Vec::new();
        let mut uuid_seen: Vec<u32> = Vec::new();
        self.parse_node(root_value, None, 0, &mut nodes, &mut uuid_seen)?;
        Ok(nodes)
    }

    fn parse_node(
        &mut self,
        value: &Value,
        parent: Option<usize>,
        depth: usize,
        nodes: &mut Vec<Node>,
        uuid_seen: &mut Vec<u32>,
    ) -> Result<usize, RigError> {
        if depth > NODE_DEPTH_MAX {
            return Err(RigError::new("TRG-INP-006", "node tree exceeds depth cap"));
        }
        if nodes.len() >= NODES_MAX {
            return Err(RigError::new("TRG-INP-006", "node count exceeds cap"));
        }
        let obj = value
            .as_object()
            .ok_or_else(|| RigError::new("TRG-INP-006", "node is not an object"))?;
        let uuid = get_u32(obj, "uuid")
            .ok_or_else(|| RigError::new("TRG-INP-006", "node without a uuid"))?;
        if uuid_seen.contains(&uuid) {
            return Err(RigError::new(
                "TRG-INP-007",
                format!("duplicate node uuid {uuid}"),
            ));
        }
        uuid_seen.push(uuid);
        let index = nodes.len();
        let kind = self.parse_kind(obj, index)?;
        nodes.push(Node {
            uuid,
            name: get_str(obj, "name").unwrap_or_default().to_owned(),
            enabled: get_bool(obj, "enabled").unwrap_or(true),
            zsort: get_f32(obj, "zsort").unwrap_or(0.0),
            offset: parse_transform(obj),
            lock_to_root: get_bool(obj, "lockToRoot").unwrap_or(false),
            parent,
            children: Vec::new(),
            kind,
        });
        if let Some(children) = obj.get("children").and_then(Value::as_array) {
            for child in children {
                let child_index =
                    self.parse_node(child, Some(index), depth + 1, nodes, uuid_seen)?;
                nodes[index].children.push(child_index);
            }
        }
        Ok(index)
    }

    fn parse_kind(&mut self, obj: &Map<String, Value>, index: usize) -> Result<NodeKind, RigError> {
        match get_str(obj, "type") {
            Some("Part") => Ok(NodeKind::Part(self.parse_part(obj, index)?)),
            Some("Composite") => Ok(NodeKind::Composite(Composite {
                drawable: self.parse_drawable(obj, index),
            })),
            Some("SimplePhysics") => {
                let param_uuid = get_u32(obj, "param").ok_or_else(|| {
                    RigError::new("TRG-INP-006", "SimplePhysics node without a param uuid")
                })?;
                self.pending_physics.push((index, param_uuid));
                Ok(NodeKind::Physics(PhysicsNode {
                    param: usize::MAX, // patched in finish_physics
                    spring: get_str(obj, "model_type") == Some("SpringPendulum"),
                    map_mode: match get_str(obj, "map_mode") {
                        Some("LengthAngle") => PhysicsMapMode::LengthAngle,
                        Some("XY") => PhysicsMapMode::Xy,
                        Some("YX") => PhysicsMapMode::Yx,
                        _ => PhysicsMapMode::AngleLength,
                    },
                    gravity: get_f32(obj, "gravity").unwrap_or(1.0),
                    length: get_f32(obj, "length").unwrap_or(0.0),
                    frequency: get_f32(obj, "frequency").unwrap_or(1.0),
                    angle_damping: get_f32(obj, "angle_damping").unwrap_or(0.0),
                    length_damping: get_f32(obj, "length_damping").unwrap_or(0.0),
                    output_scale: get_vec2(obj, "output_scale").unwrap_or(Vec2::new(1.0, 1.0)),
                    local_only: get_bool(obj, "local_only").unwrap_or(false),
                }))
            }
            Some("MeshGroup") => Ok(NodeKind::MeshGroup),
            _ => Ok(NodeKind::Group),
        }
    }

    fn parse_drawable(&mut self, obj: &Map<String, Value>, index: usize) -> Drawable {
        let drawable = Drawable {
            blend_mode: get_str(obj, "blend_mode")
                .and_then(crate::model::BlendMode::from_name)
                .unwrap_or(crate::model::BlendMode::Normal),
            tint: get_vec3(obj, "tint")
                .map(|v| [v.x, v.y, v.z])
                .unwrap_or([1.0, 1.0, 1.0]),
            screen_tint: get_vec3(obj, "screenTint")
                .map(|v| [v.x, v.y, v.z])
                .unwrap_or([0.0, 0.0, 0.0]),
            opacity: get_f32(obj, "opacity").unwrap_or(1.0),
            mask_threshold: get_f32(obj, "mask_threshold").unwrap_or(0.5),
            // Mask sources resolve in apply_pending, once every node
            // uuid is known.
            masks: Vec::new(),
        };
        if let Some(masks) = obj.get("masks").and_then(Value::as_array) {
            for mask in masks {
                let Some(mask_obj) = mask.as_object() else {
                    continue;
                };
                let Some(source) = get_u32(mask_obj, "source") else {
                    continue;
                };
                let mode = if get_str(mask_obj, "mode") == Some("DodgeMask") {
                    MaskMode::DodgeMask
                } else {
                    MaskMode::Mask
                };
                self.pending_masks.push((index, source, mode));
            }
        }
        drawable
    }

    fn parse_part(&mut self, obj: &Map<String, Value>, index: usize) -> Result<Part, RigError> {
        let drawable = self.parse_drawable(obj, index);
        let mut texture_slots = [None, None, None];
        if let Some(textures) = obj.get("textures").and_then(Value::as_array) {
            for (slot, value) in textures.iter().take(3).enumerate() {
                match value.as_u64() {
                    Some(raw) if raw == u64::from(u32::MAX) => {
                        if slot > 0 {
                            self.dropped_texture_slots += 1;
                        }
                    }
                    Some(raw) => {
                        let tex_index = usize::try_from(raw).map_err(|_| {
                            RigError::new("TRG-INP-006", "texture index out of range")
                        })?;
                        if tex_index >= self.textures_len {
                            return Err(RigError::new(
                                "TRG-INP-006",
                                "texture slot references a missing texture",
                            ));
                        }
                        texture_slots[slot] = Some(tex_index);
                    }
                    None => {}
                }
            }
        }
        let mesh = parse_mesh(obj)?;
        Ok(Part {
            mesh,
            drawable,
            texture_slots,
        })
    }

    fn parse_params(
        &mut self,
        root: &Map<String, Value>,
        nodes: &[Node],
    ) -> Result<Vec<Param>, RigError> {
        let Some(param_values) = root.get("param").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        if param_values.len() > PARAMS_MAX {
            return Err(RigError::new("TRG-INP-006", "parameter count exceeds cap"));
        }
        let mut params = Vec::with_capacity(param_values.len());
        for value in param_values {
            params.push(self.parse_param(value, nodes)?);
        }
        Ok(params)
    }

    fn parse_param(&mut self, value: &Value, nodes: &[Node]) -> Result<Param, RigError> {
        let obj = value
            .as_object()
            .ok_or_else(|| RigError::new("TRG-INP-006", "parameter is not an object"))?;
        let mut axis_points = [
            get_f32_list(obj, "axis_points", 0),
            get_f32_list(obj, "axis_points", 1),
        ];
        for axis in &mut axis_points {
            if axis.is_empty() {
                axis.push(0.0);
            }
        }
        let mut bindings = Vec::new();
        if let Some(binding_values) = obj.get("bindings").and_then(Value::as_array) {
            for binding_value in binding_values {
                match self.parse_binding(binding_value, nodes, &axis_points) {
                    Ok(Some(binding)) => bindings.push(binding),
                    Ok(None) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(Param {
            uuid: get_u32(obj, "uuid").unwrap_or(0),
            name: get_str(obj, "name").unwrap_or_default().to_owned(),
            is_vec2: get_bool(obj, "is_vec2").unwrap_or(false),
            min: get_vec2(obj, "min").unwrap_or(Vec2::ZERO),
            max: get_vec2(obj, "max").unwrap_or(Vec2::ZERO),
            defaults: get_vec2(obj, "defaults").unwrap_or(Vec2::ZERO),
            axis_points,
            bindings,
        })
    }

    fn parse_binding(
        &mut self,
        value: &Value,
        nodes: &[Node],
        axis_points: &[Vec<f32>; 2],
    ) -> Result<Option<Binding>, RigError> {
        let obj = value
            .as_object()
            .ok_or_else(|| RigError::new("TRG-INP-006", "binding is not an object"))?;
        let interpolate = match get_str(obj, "interpolate_mode") {
            Some("Linear") => InterpolateMode::Linear,
            Some("Nearest") => InterpolateMode::Nearest,
            _ => {
                // The reference payload parser drops bindings whose
                // interpolation mode it does not know (the corpus's
                // cubic bindings land here). Counted, not silent.
                self.dropped_unsupported_bindings += 1;
                return Ok(None);
            }
        };
        let Some(kind) = get_str(obj, "param_name").and_then(BindingKind::from_param_name) else {
            self.skipped_bindings += 1;
            return Ok(None);
        };
        let Some(node_uuid) = get_u32(obj, "node") else {
            self.skipped_bindings += 1;
            return Ok(None);
        };
        let Some(node_index) = nodes.iter().position(|n| n.uuid == node_uuid) else {
            self.skipped_bindings += 1;
            return Ok(None);
        };
        let grid = obj
            .get("values")
            .ok_or_else(|| RigError::new("TRG-INP-006", "binding without values"))?;
        let values = parse_binding_values(grid, kind, axis_points, nodes, node_index)?;
        let is_set = parse_is_set(obj);
        Ok(Some(Binding {
            node: node_index,
            kind,
            interpolate,
            values,
            is_set,
        }))
    }

    /// Apply the deferred fix-ups: physics nodes learn their
    /// parameter's index, and drawables learn their mask sources'
    /// arena indices. Unknown references are import errors, matching
    /// the reference route, which treats both as structural defects.
    fn apply_pending(&self, nodes: &mut [Node], params: &[Param]) -> Result<(), RigError> {
        for (node_index, param_uuid) in &self.pending_physics {
            let Some(param_index) = params.iter().position(|p| p.uuid == *param_uuid) else {
                return Err(RigError::new(
                    "TRG-INP-006",
                    format!("SimplePhysics node references unknown param uuid {param_uuid}"),
                ));
            };
            if let NodeKind::Physics(physics) = &mut nodes[*node_index].kind {
                physics.param = param_index;
            }
        }
        for (owner_index, source_uuid, mode) in &self.pending_masks {
            let Some(source_index) = nodes.iter().position(|n| n.uuid == *source_uuid) else {
                return Err(RigError::new(
                    "TRG-INP-006",
                    format!("mask references unknown node uuid {source_uuid}"),
                ));
            };
            let mask = Mask {
                source: source_index,
                mode: *mode,
            };
            match &mut nodes[*owner_index].kind {
                NodeKind::Part(part) => part.drawable.masks.push(mask),
                NodeKind::Composite(comp) => comp.drawable.masks.push(mask),
                _ => {
                    return Err(RigError::new(
                        "TRG-INP-006",
                        "mask declared on a non-drawable node",
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The `transform` object of a node.
fn parse_transform(obj: &Map<String, Value>) -> TransformOffset {
    let Some(transform) = obj.get("transform").and_then(Value::as_object) else {
        return TransformOffset::default();
    };
    TransformOffset {
        translation: get_vec3(transform, "trans").unwrap_or(Vec3::new(0.0, 0.0, 0.0)),
        rotation: get_vec3(transform, "rot").unwrap_or(Vec3::new(0.0, 0.0, 0.0)),
        scale: get_vec2(transform, "scale").unwrap_or(Vec2::new(1.0, 1.0)),
        pixel_snap: get_bool(transform, "pixel_snap").unwrap_or(false),
    }
}

/// A part's mesh object.
fn parse_mesh(obj: &Map<String, Value>) -> Result<Mesh, RigError> {
    let Some(mesh) = obj.get("mesh").and_then(Value::as_object) else {
        return Ok(Mesh::default());
    };
    let verts = parse_flat_vec2(mesh, "verts")?;
    if verts.len() > VERTS_MAX {
        return Err(RigError::new(
            "TRG-INP-006",
            "mesh vertex count exceeds cap",
        ));
    }
    let uvs = parse_flat_vec2(mesh, "uvs")?;
    if uvs.len() != verts.len() {
        return Err(RigError::new(
            "TRG-INP-006",
            "mesh uv count does not match vertex count",
        ));
    }
    let mut indices = Vec::new();
    if let Some(raw_indices) = mesh.get("indices").and_then(Value::as_array) {
        for raw in raw_indices {
            // The reference parser collects indices with map_while:
            // the first non-u32 value ends the list.
            match raw.as_u64() {
                Some(v) if v <= u64::from(u32::MAX) => indices.push(v as u32),
                _ => break,
            }
        }
    }
    if indices.len() % 3 != 0 {
        return Err(RigError::new(
            "TRG-INP-006",
            "mesh index count is not a multiple of 3",
        ));
    }
    if indices.iter().any(|&i| i as usize >= verts.len()) {
        return Err(RigError::new(
            "TRG-INP-006",
            "mesh index references a missing vertex",
        ));
    }
    Ok(Mesh {
        verts,
        uvs,
        indices,
        origin: get_vec2(mesh, "origin").unwrap_or(Vec2::ZERO),
    })
}

/// Parse a binding's value grid for its kind, validating the grid
/// shape against the parameter's axis points.
fn parse_binding_values(
    grid: &Value,
    kind: BindingKind,
    axis_points: &[Vec<f32>; 2],
    nodes: &[Node],
    node_index: usize,
) -> Result<BindingValues, RigError> {
    let rows = grid
        .as_array()
        .ok_or_else(|| RigError::new("TRG-INP-006", "binding values are not a grid"))?;
    if rows.len() != axis_points[0].len() {
        return Err(RigError::new(
            "TRG-INP-006",
            "binding grid x size does not match axis points",
        ));
    }
    match kind {
        BindingKind::Deform => {
            // Deform bindings may target any node (Inochi2D aims
            // them at MeshGroups as well as parts). Only a part's
            // stack is ever sampled, so the cell-length contract is
            // enforced for part targets and the values are carried
            // verbatim for the rest, as the reference parser does.
            let vertex_count = match &nodes[node_index].kind {
                NodeKind::Part(part) => Some(part.mesh.verts.len()),
                _ => None,
            };
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let cells = row_array(row, axis_points[1].len())?;
                let mut out_row = Vec::with_capacity(cells.len());
                for cell in cells {
                    let offsets = parse_vec2_list(cell)?;
                    if let Some(expected) = vertex_count {
                        if offsets.len() != expected {
                            return Err(RigError::new(
                                "TRG-INP-006",
                                "deform cell length does not match vertex count",
                            ));
                        }
                    }
                    out_row.push(offsets);
                }
                out.push(out_row);
            }
            Ok(BindingValues::Deforms(out))
        }
        kind if kind.is_vector() => {
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let cells = row_array(row, axis_points[1].len())?;
                let mut out_row = Vec::with_capacity(cells.len());
                for cell in cells {
                    out_row.push(value_as_vec2(cell).ok_or_else(|| {
                        RigError::new("TRG-INP-006", "vector binding cell is not a pair")
                    })?);
                }
                out.push(out_row);
            }
            Ok(BindingValues::Vectors(out))
        }
        _ => {
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let cells = row_array(row, axis_points[1].len())?;
                let mut out_row = Vec::with_capacity(cells.len());
                for cell in cells {
                    out_row.push(cell.as_f64().map(|v| v as f32).ok_or_else(|| {
                        RigError::new("TRG-INP-006", "scalar binding cell is not a number")
                    })?);
                }
                out.push(out_row);
            }
            Ok(BindingValues::Scalars(out))
        }
    }
}

/// One row of a binding grid, shape-checked.
fn row_array(row: &Value, expected: usize) -> Result<&Vec<Value>, RigError> {
    let cells = row
        .as_array()
        .ok_or_else(|| RigError::new("TRG-INP-006", "binding grid row is not an array"))?;
    if cells.len() != expected {
        return Err(RigError::new(
            "TRG-INP-006",
            "binding grid y size does not match axis points",
        ));
    }
    Ok(cells)
}

/// The `isSet` grid of a binding (carried, never consulted).
fn parse_is_set(obj: &Map<String, Value>) -> Vec<Vec<bool>> {
    let Some(rows) = obj.get("isSet").and_then(Value::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .map(|row| {
            row.as_array()
                .map(|cells| cells.iter().map(|c| c.as_bool().unwrap_or(false)).collect())
                .unwrap_or_default()
        })
        .collect()
}

/// A flat `[x, y, x, y, ...]` array as points.
fn parse_flat_vec2(obj: &Map<String, Value>, key: &str) -> Result<Vec<Vec2>, RigError> {
    let Some(values) = obj.get(key).and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    if values.len() % 2 != 0 {
        return Err(RigError::new(
            "TRG-INP-006",
            format!("{key} has an odd number of components"),
        ));
    }
    let mut out = Vec::with_capacity(values.len() / 2);
    for pair in values.chunks_exact(2) {
        let x = pair[0]
            .as_f64()
            .ok_or_else(|| RigError::new("TRG-INP-006", format!("{key} holds a non-number")))?
            as f32;
        let y = pair[1]
            .as_f64()
            .ok_or_else(|| RigError::new("TRG-INP-006", format!("{key} holds a non-number")))?
            as f32;
        out.push(Vec2::new(x, y));
    }
    Ok(out)
}

/// A JSON array of `[x, y]` pairs (deform cells).
fn parse_vec2_list(value: &Value) -> Result<Vec<Vec2>, RigError> {
    let Some(items) = value.as_array() else {
        return Err(RigError::new(
            "TRG-INP-006",
            "deform cell is not a list of pairs",
        ));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(
            value_as_vec2(item)
                .ok_or_else(|| RigError::new("TRG-INP-006", "deform offset is not a pair"))?,
        );
    }
    Ok(out)
}

/// A JSON value as a Vec2: `[x, y]`, or a bare number as `(n, 0)`.
fn value_as_vec2(value: &Value) -> Option<Vec2> {
    match value {
        Value::Array(items) if items.len() == 2 => Some(Vec2::new(
            items[0].as_f64()? as f32,
            items[1].as_f64()? as f32,
        )),
        Value::Number(n) => Some(Vec2::new(n.as_f64()? as f32, 0.0)),
        _ => None,
    }
}

fn get_str<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str)
}

fn get_bool(obj: &Map<String, Value>, key: &str) -> Option<bool> {
    obj.get(key).and_then(Value::as_bool)
}

fn get_f32(obj: &Map<String, Value>, key: &str) -> Option<f32> {
    obj.get(key).and_then(Value::as_f64).map(|v| v as f32)
}

fn get_u32(obj: &Map<String, Value>, key: &str) -> Option<u32> {
    obj.get(key)
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
}

fn get_vec2(obj: &Map<String, Value>, key: &str) -> Option<Vec2> {
    obj.get(key).and_then(value_as_vec2)
}

fn get_vec3(obj: &Map<String, Value>, key: &str) -> Option<Vec3> {
    let items = obj.get(key)?.as_array()?;
    if items.len() != 3 {
        return None;
    }
    Some(Vec3::new(
        items[0].as_f64()? as f32,
        items[1].as_f64()? as f32,
        items[2].as_f64()? as f32,
    ))
}

/// One axis of a parameter's `axis_points` (`axis` 0 = x, 1 = y).
fn get_f32_list(obj: &Map<String, Value>, key: &str, axis: usize) -> Vec<f32> {
    let Some(axes) = obj.get(key).and_then(Value::as_array) else {
        return Vec::new();
    };
    let Some(points) = axes.get(axis).and_then(Value::as_array) else {
        return Vec::new();
    };
    points
        .iter()
        .filter_map(|v| v.as_f64().map(|n| n as f32))
        .collect()
}
