//! The `estate-scene-spec/1` receiver (TG-SCENE): parses the
//! scene documents the Godot data-leg census emits
//! (`census_godot_project` in fathom; contract
//! `estate-scene-spec/1`) into torogao's arena-form scene
//! representation — one flat node vector in file order,
//! parents and children as arena indices, transforms lowered
//! toward [`crate::Transform`], properties carried losslessly.
//!
//! Field-strict in the estate style: every object refuses
//! unknown keys, every count is bounded, every refusal carries
//! a named `TG-SPEC-*` code. The loader validates structure
//! and internal consistency only; the one ground-truth check
//! (a reference's claimed resolution class against a project
//! file inventory) is the separate [`validate_resolutions`]
//! pass, mirroring the emitter's own resolution rules.
//!
//! Determinism: [`SceneSpec::canonical_json`] serialises the
//! arena in a fixed key order with recursively sorted
//! property keys, so two loads of the same document produce
//! byte-identical text, and [`freeze_hash_set`] hashes a
//! whole loaded set in source order.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::math::{Vec2, Vec3};
use crate::transform::Transform;

/// The format token this receiver accepts.
pub const SCENE_SPEC_FORMAT: &str = "estate-scene-spec/1";

/// Whole-document byte cap.
pub const DOC_BYTES_MAX: usize = 64 * 1024 * 1024;
/// Node cap per document (the emitter's own census cap).
pub const NODES_MAX: usize = 1_000_000;
/// External-resource cap per document.
pub const EXT_RESOURCES_MAX: usize = 65_536;
/// Property-key cap per object (node, resource body).
pub const PROPERTIES_MAX: usize = 8_192;
/// Argument cap for one decoded constructor call.
pub const CALL_ARGS_MAX: usize = 64;
/// Byte cap for names and paths.
pub const TEXT_BYTES_MAX: usize = 16_384;
/// Recursion cap for the property reference walk.
pub const REF_WALK_DEPTH_MAX: usize = 64;

// ---------------------------------------------------------------------
// Errors.
// ---------------------------------------------------------------------

/// A named refusal: a stable `TG-SPEC-*` code plus the detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneSpecError {
    /// The stable refusal code.
    pub code: &'static str,
    /// What was refused, in words.
    pub message: String,
}

impl SceneSpecError {
    fn new(code: &'static str, message: String) -> SceneSpecError {
        SceneSpecError { code, message }
    }
}

impl fmt::Display for SceneSpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SceneSpecError {}

/// The loader's result type.
pub type SceneSpecResult<T> = Result<T, SceneSpecError>;

fn refuse<T>(code: &'static str, message: impl Into<String>) -> SceneSpecResult<T> {
    Err(SceneSpecError::new(code, message.into()))
}

// ---------------------------------------------------------------------
// The document model.
// ---------------------------------------------------------------------

/// Document kind: a `.tscn` scene or a `.tres` resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneKind {
    /// `"scene"`.
    Scene,
    /// `"resource"`.
    Resource,
}

impl SceneKind {
    fn token(self) -> &'static str {
        match self {
            SceneKind::Scene => "scene",
            SceneKind::Resource => "resource",
        }
    }
}

/// The resolution class of one external reference, exactly as
/// the emitter derives it against the project tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// The referenced file exists in the project.
    Resolved,
    /// Only its `.import` remap or an imported product exists.
    ResolvedViaImport,
    /// A `.gd` reference whose shipped `.gdc` form exists.
    ResolvedViaBytecode,
    /// A `res://` reference with no file behind it.
    Dangling,
    /// A non-`res://` path (outside the project).
    External,
    /// The reference carries no path at all.
    Unresolved,
}

impl Resolution {
    fn token(self) -> &'static str {
        match self {
            Resolution::Resolved => "resolved",
            Resolution::ResolvedViaImport => "resolved-via-import",
            Resolution::ResolvedViaBytecode => "resolved-via-bytecode",
            Resolution::Dangling => "dangling",
            Resolution::External => "external",
            Resolution::Unresolved => "unresolved",
        }
    }

    fn from_token(token: &str) -> Option<Resolution> {
        Some(match token {
            "resolved" => Resolution::Resolved,
            "resolved-via-import" => Resolution::ResolvedViaImport,
            "resolved-via-bytecode" => Resolution::ResolvedViaBytecode,
            "dangling" => Resolution::Dangling,
            "external" => Resolution::External,
            "unresolved" => Resolution::Unresolved,
            _ => return None,
        })
    }
}

/// One entry of a document's `ext_resources` table.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtResource {
    /// The table id references name (`ExtResource("id")`).
    pub id: String,
    /// The resource type as authored (`Script`, `Texture2D`, …).
    pub res_type: String,
    /// The referenced path, when the reference carries one.
    pub path: Option<String>,
    /// The referenced uid, when carried.
    pub uid: Option<String>,
    /// The resolution class the emitter derived.
    pub resolution: Resolution,
}

/// One authored transform field, in spec form (lossless):
/// a decoded constructor call, a bare number, or the raw
/// spelling the decoder could not type.
#[derive(Debug, Clone, PartialEq)]
pub enum TransformField {
    /// `{"call": name, "args": [numbers]}`.
    Call {
        /// Constructor name (`Vector2`, `Vector3`, …).
        name: String,
        /// Constructor arguments, all finite.
        args: Vec<f64>,
    },
    /// A bare JSON number (a scalar rotation, as authored).
    Scalar(f64),
    /// `{"raw": "…"}` — carried, never guessed.
    Raw(String),
}

/// A node's transform block, present only when the node
/// carries a `position` property (Control layout stays in
/// properties, per the contract).
#[derive(Debug, Clone, PartialEq)]
pub struct SpecTransform {
    /// The position field, always present in the block.
    pub position: TransformField,
    /// The rotation field, when authored.
    pub rotation: Option<TransformField>,
    /// The scale field, when authored.
    pub scale: Option<TransformField>,
}

/// One node of the arena, in file order.
#[derive(Debug, Clone, PartialEq)]
pub struct SpecNode {
    /// Arena index; equals the node's position in the arena.
    pub index: usize,
    /// Node name as authored.
    pub name: String,
    /// Full path, root name prefixed (`Root/Child/Leaf`).
    pub path: String,
    /// Godot node type; `None` for PackedScene instances.
    pub node_type: Option<String>,
    /// Parent arena index. `None` for the root, and for a
    /// detached node (see `detached`).
    pub parent: Option<usize>,
    /// Whether this node is detached: an override node
    /// whose parent lives inside an instanced PackedScene
    /// and is not a node of this document (Godot writes
    /// such nodes with a `parent=` path into the instance;
    /// the emitter cannot resolve it to an arena index and
    /// carries `parent: null`). Derived at load; the
    /// document itself carries only the null.
    pub detached: bool,
    /// Child arena indices, in file order.
    pub children: Vec<usize>,
    /// The PackedScene this node instances, when it does.
    pub instance_of: Option<String>,
    /// The attached script's path, when attached.
    pub script: Option<String>,
    /// The transform block, when the node carries one.
    pub transform: Option<SpecTransform>,
    /// Every authored property, decoded losslessly.
    pub properties: Map<String, Value>,
}

/// The body of a `resource`-kind document.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceBody {
    /// The resource's script path, when it carries one.
    pub script: Option<String>,
    /// Every authored property, decoded losslessly.
    pub properties: Map<String, Value>,
}

/// One loaded `estate-scene-spec/1` document: a flat node
/// arena plus its resource table.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneSpec {
    /// The document's own path (`res://…`).
    pub source: String,
    /// Scene or resource.
    pub kind: SceneKind,
    /// The Godot text format version.
    pub format: u64,
    /// The document uid, when carried.
    pub uid: Option<String>,
    /// The `.tres` resource type header, when carried.
    pub resource_type: Option<String>,
    /// The `.tres` script class header, when carried.
    pub script_class: Option<String>,
    /// The external-resource table.
    pub ext_resources: Vec<ExtResource>,
    /// Sub-resource count (bodies are not carried in /1).
    pub sub_resources: u64,
    /// The node arena, in file order.
    pub nodes: Vec<SpecNode>,
    /// The root arena index, when the document has nodes.
    pub root: Option<usize>,
    /// The resource body (`resource`-kind documents only).
    pub resource: Option<ResourceBody>,
    /// Signal-connection count (endpoints not carried in /1).
    pub connections: u64,
}

// ---------------------------------------------------------------------
// Parsing helpers (the estate's field-strict idiom).
// ---------------------------------------------------------------------

fn check_keys(obj: &Map<String, Value>, allowed: &[&str], what: &str) -> SceneSpecResult<()> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return refuse(
                "TG-SPEC-UNKNOWN-KEY",
                format!("{what} carries unknown key {key:?}"),
            );
        }
    }
    Ok(())
}

fn object_of<'a>(value: &'a Value, what: &str) -> SceneSpecResult<&'a Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| SceneSpecError::new("TG-SPEC-SHAPE", format!("{what} is not an object")))
}

fn required<'a>(obj: &'a Map<String, Value>, key: &str, what: &str) -> SceneSpecResult<&'a Value> {
    obj.get(key).ok_or_else(|| {
        SceneSpecError::new("TG-SPEC-SHAPE", format!("{what} carries no {key:?} field"))
    })
}

fn text_of(value: &Value, what: &str) -> SceneSpecResult<String> {
    match value.as_str() {
        Some(text) if text.len() <= TEXT_BYTES_MAX => Ok(text.to_string()),
        Some(_) => refuse(
            "TG-SPEC-VALUE",
            format!("{what} is over the {TEXT_BYTES_MAX} byte limit"),
        ),
        None => refuse("TG-SPEC-SHAPE", format!("{what} is not a string")),
    }
}

fn text_opt(value: &Value, what: &str) -> SceneSpecResult<Option<String>> {
    if value.is_null() {
        return Ok(None);
    }
    text_of(value, what).map(Some)
}

fn count_of(value: &Value, what: &str) -> SceneSpecResult<u64> {
    value.as_u64().ok_or_else(|| {
        SceneSpecError::new(
            "TG-SPEC-VALUE",
            format!("{what} is not a non-negative integer"),
        )
    })
}

fn array_of<'a>(value: &'a Value, what: &str, max: usize) -> SceneSpecResult<&'a Vec<Value>> {
    let items = match value {
        Value::Array(items) => items,
        _ => return refuse("TG-SPEC-SHAPE", format!("{what} is not an array")),
    };
    if items.len() > max {
        return refuse(
            "TG-SPEC-COUNT",
            format!("{what} has {} entries; the limit is {max}", items.len()),
        );
    }
    Ok(items)
}

fn properties_of(value: &Value, what: &str) -> SceneSpecResult<Map<String, Value>> {
    let obj = object_of(value, what)?;
    if obj.len() > PROPERTIES_MAX {
        return refuse(
            "TG-SPEC-COUNT",
            format!(
                "{what} has {} properties; the limit is {PROPERTIES_MAX}",
                obj.len()
            ),
        );
    }
    Ok(obj.clone())
}

fn finite(value: &Value, what: &str) -> SceneSpecResult<f64> {
    match value.as_f64() {
        Some(v) if v.is_finite() => Ok(v),
        _ => refuse("TG-SPEC-VALUE", format!("{what} is not a finite number")),
    }
}

// ---------------------------------------------------------------------
// The document parser.
// ---------------------------------------------------------------------

/// Parses one `estate-scene-spec/1` document from its bytes.
pub fn parse_scene_spec(bytes: &[u8]) -> SceneSpecResult<SceneSpec> {
    if bytes.len() > DOC_BYTES_MAX {
        return refuse(
            "TG-SPEC-TOO-LARGE",
            format!(
                "document is {} bytes, over the {DOC_BYTES_MAX} byte limit",
                bytes.len()
            ),
        );
    }
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        SceneSpecError::new("TG-SPEC-NOT-JSON", format!("document is not JSON: {error}"))
    })?;
    scene_spec_from_value(&doc)
}

/// Parses one `estate-scene-spec/1` document from a decoded
/// JSON value (the form a census finding carries inline).
pub fn scene_spec_from_value(doc: &Value) -> SceneSpecResult<SceneSpec> {
    let root = object_of(doc, "the document root")?;
    check_keys(
        root,
        &[
            "spec",
            "source",
            "kind",
            "format",
            "uid",
            "resource_type",
            "script_class",
            "ext_resources",
            "sub_resources",
            "nodes",
            "resource",
            "connections",
        ],
        "the document",
    )?;
    match root.get("spec").and_then(Value::as_str) {
        Some(token) if token == SCENE_SPEC_FORMAT => {}
        Some(token) => {
            return refuse(
                "TG-SPEC-FORMAT",
                format!("spec is {token:?}, not {SCENE_SPEC_FORMAT:?}"),
            );
        }
        None => return refuse("TG-SPEC-FORMAT", "the document carries no spec token"),
    }
    let source = text_of(
        required(root, "source", "the document")?,
        "the document source",
    )?;
    if !source.starts_with("res://") {
        return refuse(
            "TG-SPEC-VALUE",
            format!("the document source {source:?} is not a res:// path"),
        );
    }
    let kind = match root.get("kind").and_then(Value::as_str) {
        Some("scene") => SceneKind::Scene,
        Some("resource") => SceneKind::Resource,
        _ => {
            return refuse(
                "TG-SPEC-SHAPE",
                "the document kind is neither \"scene\" nor \"resource\"",
            );
        }
    };
    let format = count_of(
        required(root, "format", "the document")?,
        "the document format",
    )?;
    let uid = text_opt(required(root, "uid", "the document")?, "the document uid")?;
    let resource_type = text_opt(
        required(root, "resource_type", "the document")?,
        "the document resource_type",
    )?;
    let script_class = text_opt(
        required(root, "script_class", "the document")?,
        "the document script_class",
    )?;
    let ext_resources = parse_ext_resources(required(root, "ext_resources", "the document")?)?;
    let sub_resources = count_of(
        required(root, "sub_resources", "the document")?,
        "the document sub_resources",
    )?;
    let connections = count_of(
        required(root, "connections", "the document")?,
        "the document connections",
    )?;
    let resource = parse_resource_body(required(root, "resource", "the document")?, kind)?;
    let mut nodes = parse_nodes(required(root, "nodes", "the document")?)?;
    let root_index = validate_arena(&mut nodes, kind, &source)?;
    // Referential integrity runs over the finished arena: the
    // script / instance paths must name table entries, and
    // every {"ref": "ext"} property value must name a table id.
    let ext_paths: BTreeSet<&str> = ext_resources
        .iter()
        .filter_map(|e| e.path.as_deref())
        .collect();
    let ext_ids: BTreeSet<&str> = ext_resources.iter().map(|e| e.id.as_str()).collect();
    for node in &nodes {
        check_path_membership(node.script.as_deref(), &ext_paths, "script", &node.path)?;
        check_path_membership(
            node.instance_of.as_deref(),
            &ext_paths,
            "instance_of",
            &node.path,
        )?;
        for value in node.properties.values() {
            check_refs(value, &ext_ids, 0, &node.path)?;
        }
    }
    if let Some(body) = &resource {
        check_path_membership(body.script.as_deref(), &ext_paths, "script", &source)?;
        for value in body.properties.values() {
            check_refs(value, &ext_ids, 0, &source)?;
        }
    }
    Ok(SceneSpec {
        source,
        kind,
        format,
        uid,
        resource_type,
        script_class,
        ext_resources,
        sub_resources,
        nodes,
        root: root_index,
        resource,
        connections,
    })
}

fn parse_ext_resources(value: &Value) -> SceneSpecResult<Vec<ExtResource>> {
    let items = array_of(value, "ext_resources", EXT_RESOURCES_MAX)?;
    let mut out = Vec::with_capacity(items.len());
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for item in items {
        let obj = object_of(item, "an ext_resource entry")?;
        check_keys(
            obj,
            &["id", "type", "path", "uid", "resolution"],
            "an ext_resource entry",
        )?;
        let id = text_of(
            required(obj, "id", "an ext_resource entry")?,
            "an ext_resource id",
        )?;
        if id.is_empty() {
            return refuse("TG-SPEC-VALUE", "an ext_resource id is empty");
        }
        if !seen.insert(id.clone()) {
            return refuse(
                "TG-SPEC-REF",
                format!("ext_resource id {id:?} appears twice; references would be ambiguous"),
            );
        }
        let res_type = text_of(
            required(obj, "type", "an ext_resource entry")?,
            "an ext_resource type",
        )?;
        let path = text_opt(
            required(obj, "path", "an ext_resource entry")?,
            "an ext_resource path",
        )?;
        let uid = text_opt(
            required(obj, "uid", "an ext_resource entry")?,
            "an ext_resource uid",
        )?;
        let resolution = match required(obj, "resolution", "an ext_resource entry")?.as_str() {
            Some(token) => Resolution::from_token(token).ok_or_else(|| {
                SceneSpecError::new(
                    "TG-SPEC-RESOLUTION",
                    format!("resolution {token:?} is not a known class"),
                )
            })?,
            None => {
                return refuse(
                    "TG-SPEC-SHAPE",
                    "an ext_resource resolution is not a string",
                );
            }
        };
        // The emitter's own consistency law: the class is a
        // function of the path. A document that breaks it is
        // self-contradictory (e.g. an unresolved reference
        // marked resolved) and refuses here, before any
        // ground-truth pass.
        match (&path, resolution) {
            (None, Resolution::Unresolved) => {}
            (None, _) => {
                return refuse(
                    "TG-SPEC-RESOLUTION",
                    format!(
                        "ext_resource {id:?} carries no path but claims resolution {:?}",
                        resolution.token()
                    ),
                );
            }
            (Some(_), Resolution::Unresolved) => {
                return refuse(
                    "TG-SPEC-RESOLUTION",
                    format!("ext_resource {id:?} carries a path but claims \"unresolved\""),
                );
            }
            (Some(p), Resolution::External) if p.starts_with("res://") => {
                return refuse(
                    "TG-SPEC-RESOLUTION",
                    format!("ext_resource {id:?} is a res:// path but claims \"external\""),
                );
            }
            (Some(p), _) if !p.starts_with("res://") && resolution != Resolution::External => {
                return refuse(
                    "TG-SPEC-RESOLUTION",
                    format!(
                        "ext_resource {id:?} is not a res:// path but claims {:?}",
                        resolution.token()
                    ),
                );
            }
            _ => {}
        }
        out.push(ExtResource {
            id,
            res_type,
            path,
            uid,
            resolution,
        });
    }
    Ok(out)
}

fn parse_resource_body(value: &Value, kind: SceneKind) -> SceneSpecResult<Option<ResourceBody>> {
    if value.is_null() {
        if kind == SceneKind::Resource {
            return refuse(
                "TG-SPEC-SHAPE",
                "a resource document carries no resource body",
            );
        }
        return Ok(None);
    }
    if kind == SceneKind::Scene {
        return refuse("TG-SPEC-SHAPE", "a scene document carries a resource body");
    }
    let obj = object_of(value, "the resource body")?;
    check_keys(obj, &["script", "properties"], "the resource body")?;
    let script = text_opt(
        required(obj, "script", "the resource body")?,
        "the resource script",
    )?;
    let properties = properties_of(
        required(obj, "properties", "the resource body")?,
        "the resource properties",
    )?;
    Ok(Some(ResourceBody { script, properties }))
}

fn parse_transform(value: &Value, what: &str) -> SceneSpecResult<SpecTransform> {
    let obj = object_of(value, what)?;
    check_keys(obj, &["position", "rotation", "scale"], what)?;
    let position = parse_transform_field(required(obj, "position", what)?, "a transform position")?;
    let rotation = match obj.get("rotation") {
        Some(v) => Some(parse_transform_field(v, "a transform rotation")?),
        None => None,
    };
    let scale = match obj.get("scale") {
        Some(v) => Some(parse_transform_field(v, "a transform scale")?),
        None => None,
    };
    Ok(SpecTransform {
        position,
        rotation,
        scale,
    })
}

fn parse_transform_field(value: &Value, what: &str) -> SceneSpecResult<TransformField> {
    if value.is_number() {
        return Ok(TransformField::Scalar(finite(value, what)?));
    }
    let obj = object_of(value, what)?;
    if let Some(raw) = obj.get("raw") {
        if obj.len() == 1 {
            return Ok(TransformField::Raw(text_of(raw, "a raw transform field")?));
        }
        return refuse(
            "TG-SPEC-SHAPE",
            format!("{what} mixes \"raw\" with other keys"),
        );
    }
    check_keys(obj, &["call", "args"], what)?;
    let name = text_of(required(obj, "call", what)?, "a transform call name")?;
    let args_value = array_of(
        required(obj, "args", what)?,
        "transform call args",
        CALL_ARGS_MAX,
    )?;
    let mut args = Vec::with_capacity(args_value.len());
    for arg in args_value {
        args.push(finite(arg, "a transform call argument")?);
    }
    Ok(TransformField::Call { name, args })
}

fn parse_nodes(value: &Value) -> SceneSpecResult<Vec<SpecNode>> {
    let items = array_of(value, "nodes", NODES_MAX)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let obj = object_of(item, "a node")?;
        check_keys(
            obj,
            &[
                "index",
                "name",
                "path",
                "type",
                "parent",
                "instance_of",
                "script",
                "transform",
                "properties",
            ],
            "a node",
        )?;
        let index = count_of(required(obj, "index", "a node")?, "a node index")?;
        let index = usize::try_from(index).map_err(|_| {
            SceneSpecError::new(
                "TG-SPEC-VALUE",
                "a node index does not fit usize".to_string(),
            )
        })?;
        let name = text_of(required(obj, "name", "a node")?, "a node name")?;
        if name.is_empty() {
            return refuse("TG-SPEC-VALUE", "a node name is empty");
        }
        let path = text_of(required(obj, "path", "a node")?, "a node path")?;
        let node_type = text_opt(required(obj, "type", "a node")?, "a node type")?;
        let parent = match required(obj, "parent", "a node")? {
            Value::Null => None,
            v => {
                let p = count_of(v, "a node parent")?;
                Some(usize::try_from(p).map_err(|_| {
                    SceneSpecError::new(
                        "TG-SPEC-VALUE",
                        "a node parent does not fit usize".to_string(),
                    )
                })?)
            }
        };
        let instance_of = text_opt(
            required(obj, "instance_of", "a node")?,
            "a node instance_of",
        )?;
        let script = text_opt(required(obj, "script", "a node")?, "a node script")?;
        let transform = match required(obj, "transform", "a node")? {
            Value::Null => None,
            v => Some(parse_transform(v, "a node transform")?),
        };
        let properties = properties_of(required(obj, "properties", "a node")?, "node properties")?;
        out.push(SpecNode {
            index,
            name,
            path,
            node_type,
            parent,
            detached: false,
            children: Vec::new(),
            instance_of,
            script,
            transform,
            properties,
        });
    }
    Ok(out)
}

/// Validates the arena's structure — indices, parents,
/// paths — and derives children lists and the root index.
fn validate_arena(
    nodes: &mut [SpecNode],
    kind: SceneKind,
    source: &str,
) -> SceneSpecResult<Option<usize>> {
    if nodes.is_empty() {
        if kind == SceneKind::Scene {
            return refuse(
                "TG-SPEC-SHAPE",
                format!("scene document {source:?} carries no nodes"),
            );
        }
        return Ok(None);
    }
    for (position, node) in nodes.iter().enumerate() {
        if node.index != position {
            return refuse(
                "TG-SPEC-VALUE",
                format!(
                    "node at arena position {position} claims index {}",
                    node.index
                ),
            );
        }
    }
    if nodes[0].parent.is_some() {
        return refuse(
            "TG-SPEC-PARENT",
            "the root node (index 0) carries a parent".to_string(),
        );
    }
    if nodes[0].path != nodes[0].name {
        return refuse(
            "TG-SPEC-PATH",
            format!(
                "root path {:?} is not its name {:?}",
                nodes[0].path, nodes[0].name
            ),
        );
    }
    // Paths of instanced nodes: a detached node's missing
    // parent chain lives inside one of these.
    let instanced_paths: Vec<String> = nodes
        .iter()
        .filter(|n| n.instance_of.is_some())
        .map(|n| n.path.clone())
        .collect();
    for i in 1..nodes.len() {
        let parent = match nodes[i].parent {
            Some(p) => p,
            None => {
                // A null parent away from the root is a
                // detached override node iff its (absent)
                // parent path sits at or below an instanced
                // node's path in the same document.
                let (under_instance, well_formed) = {
                    let node = &nodes[i];
                    let parent_path = node.path.rsplit_once('/').map(|(head, _)| head);
                    let under_instance = parent_path.is_some_and(|pp| {
                        instanced_paths
                            .iter()
                            .any(|ip| pp == ip.as_str() || pp.starts_with(&format!("{ip}/")))
                    });
                    let well_formed = node.path.starts_with(&format!("{}/", nodes[0].path))
                        && node.path.rsplit('/').next() == Some(node.name.as_str());
                    (under_instance, well_formed)
                };
                if !under_instance || !well_formed {
                    return refuse(
                        "TG-SPEC-PARENT",
                        format!(
                            "node {i} ({:?}) carries no parent but is not the root,                              and its path does not descend from an instanced node",
                            nodes[i].name
                        ),
                    );
                }
                nodes[i].detached = true;
                continue;
            }
        };
        if parent >= nodes.len() || parent == i {
            return refuse(
                "TG-SPEC-PARENT",
                format!(
                    "node {i} ({:?}) has parent {parent}, outside the arena of {} nodes",
                    nodes[i].name,
                    nodes.len()
                ),
            );
        }
        let expected = format!("{}/{}", nodes[parent].path, nodes[i].name);
        if nodes[i].path != expected {
            return refuse(
                "TG-SPEC-PATH",
                format!(
                    "node {i} path {:?} is not its parent path plus its name ({expected:?})",
                    nodes[i].path
                ),
            );
        }
    }
    // Acyclicity, linear: three-state walk over the parent
    // pointers (0 = unvisited, 1 = on the current walk,
    // 2 = settled). State 1 exists only inside one walk, so
    // meeting it means the walk reached itself: a cycle.
    let mut state = vec![0u8; nodes.len()];
    let mut walk: Vec<usize> = Vec::new();
    for start in 0..nodes.len() {
        if state[start] == 2 {
            continue;
        }
        walk.clear();
        let mut cursor = start;
        loop {
            match state[cursor] {
                1 => {
                    return refuse(
                        "TG-SPEC-PARENT",
                        format!(
                            "node {start} reaches itself through its parent chain (cycle at node {cursor})"
                        ),
                    );
                }
                2 => break,
                _ => {
                    state[cursor] = 1;
                    walk.push(cursor);
                    match nodes[cursor].parent {
                        Some(p) => cursor = p,
                        None => break,
                    }
                }
            }
        }
        for &node in &walk {
            state[node] = 2;
        }
    }
    for i in 1..nodes.len() {
        if let Some(parent) = nodes[i].parent {
            nodes[parent].children.push(i);
        }
    }
    Ok(Some(0))
}

fn check_path_membership(
    path: Option<&str>,
    ext_paths: &BTreeSet<&str>,
    what: &str,
    owner: &str,
) -> SceneSpecResult<()> {
    if let Some(p) = path
        && !ext_paths.contains(p)
    {
        return refuse(
            "TG-SPEC-REF",
            format!("{owner}: {what} path {p:?} names no ext_resource of its document"),
        );
    }
    Ok(())
}

/// Walks a property value recursively: every object shaped
/// like a reference must name a table entry. `{"ref": "ext"}`
/// ids resolve against the document's table; `{"ref": "sub"}`
/// ids are shape-checked only (bodies are not carried in /1).
fn check_refs(
    value: &Value,
    ext_ids: &BTreeSet<&str>,
    depth: usize,
    owner: &str,
) -> SceneSpecResult<()> {
    if depth > REF_WALK_DEPTH_MAX {
        return refuse(
            "TG-SPEC-VALUE",
            format!("{owner}: property values nest past the {REF_WALK_DEPTH_MAX} depth limit"),
        );
    }
    match value {
        Value::Object(obj) => {
            if let Some(kind) = obj.get("ref").and_then(Value::as_str) {
                let id = obj.get("id").and_then(Value::as_str);
                match (kind, id) {
                    ("ext", Some(id)) => {
                        if !ext_ids.contains(id) {
                            return refuse(
                                "TG-SPEC-REF",
                                format!("{owner}: ext reference id {id:?} names no ext_resource"),
                            );
                        }
                    }
                    ("ext", None) | ("sub", None) => {
                        return refuse(
                            "TG-SPEC-REF",
                            format!("{owner}: a {kind:?} reference carries no id string"),
                        );
                    }
                    ("sub", Some(_)) => {}
                    _ => {
                        return refuse(
                            "TG-SPEC-REF",
                            format!("{owner}: reference kind {kind:?} is not \"ext\" or \"sub\""),
                        );
                    }
                }
            }
            for v in obj.values() {
                check_refs(v, ext_ids, depth + 1, owner)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for v in items {
                check_refs(v, ext_ids, depth + 1, owner)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------
// Lowering toward the engine transform.
// ---------------------------------------------------------------------

impl SpecNode {
    /// Lowers the node's transform block to the engine
    /// [`Transform`] under the contract's mapping: a Vector2
    /// position becomes translation (x, y, 0), a scalar
    /// rotation becomes Euler (0, 0, θ), a Vector3 rotation
    /// stays Euler (x, y, z), a Vector2 scale stays (x, y).
    /// The integer constructors (Vector2i / Vector3i) lower
    /// identically — their arguments are exact.
    /// Returns `None` when the node carries no transform
    /// block, or when a field is in a form this lowering
    /// does not cover (a raw spelling, another constructor)
    /// — the spec form stays in the arena either way, and
    /// per-type lowering decisions belong to the consumer.
    pub fn lowered_transform(&self) -> Option<Transform> {
        let spec = self.transform.as_ref()?;
        let translation = match &spec.position {
            TransformField::Call { name, args }
                if (name == "Vector2" || name == "Vector2i") && args.len() == 2 =>
            {
                Vec3::new(args[0] as f32, args[1] as f32, 0.0)
            }
            TransformField::Call { name, args }
                if (name == "Vector3" || name == "Vector3i") && args.len() == 3 =>
            {
                Vec3::new(args[0] as f32, args[1] as f32, args[2] as f32)
            }
            _ => return None,
        };
        let rotation = match &spec.rotation {
            None => Vec3::ZERO,
            Some(TransformField::Scalar(theta)) => Vec3::new(0.0, 0.0, *theta as f32),
            Some(TransformField::Call { name, args })
                if (name == "Vector3" || name == "Vector3i") && args.len() == 3 =>
            {
                Vec3::new(args[0] as f32, args[1] as f32, args[2] as f32)
            }
            Some(_) => return None,
        };
        let scale = match &spec.scale {
            None => Vec2::ONE,
            Some(TransformField::Call { name, args })
                if (name == "Vector2" || name == "Vector2i") && args.len() == 2 =>
            {
                Vec2::new(args[0] as f32, args[1] as f32)
            }
            Some(_) => return None,
        };
        let mut transform = Transform {
            translation,
            rotation,
            scale,
            ..Transform::default()
        };
        transform.update();
        Some(transform)
    }
}

// ---------------------------------------------------------------------
// Canonical serialisation + freeze hash.
// ---------------------------------------------------------------------

/// Writes a JSON string literal with serde_json's escaping.
fn push_json_string(out: &mut String, text: &str) {
    out.push_str(&serde_json::to_string(text).expect("a string always serialises"));
}

/// Writes an f64 in serde_json's canonical (shortest
/// round-trip) form. Callers only pass finite values.
fn push_f64(out: &mut String, value: f64) {
    let number = serde_json::Number::from_f64(value).expect("finite checked by callers");
    out.push_str(&number.to_string());
}

/// Writes any property value canonically: object keys
/// sorted, no whitespace, numbers in serde_json's form.
fn push_canonical_value(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => push_json_string(out, s),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_canonical_value(out, item);
            }
            out.push(']');
        }
        Value::Object(obj) => {
            let mut keys: Vec<&String> = obj.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_json_string(out, key);
                out.push(':');
                push_canonical_value(out, &obj[*key]);
            }
            out.push('}');
        }
    }
}

fn push_opt_text(out: &mut String, value: &Option<String>) {
    match value {
        Some(text) => push_json_string(out, text),
        None => out.push_str("null"),
    }
}

fn push_transform_field(out: &mut String, field: &TransformField) {
    match field {
        TransformField::Scalar(v) => push_f64(out, *v),
        TransformField::Raw(raw) => {
            out.push_str("{\"raw\":");
            push_json_string(out, raw);
            out.push('}');
        }
        TransformField::Call { name, args } => {
            out.push_str("{\"args\":[");
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_f64(out, *arg);
            }
            out.push_str("],\"call\":");
            push_json_string(out, name);
            out.push('}');
        }
    }
}

fn push_properties(out: &mut String, properties: &Map<String, Value>) {
    push_canonical_value(out, &Value::Object(properties.clone()));
}

impl SceneSpec {
    /// The canonical serialisation of the loaded arena:
    /// fixed key order per the contract, property keys
    /// recursively sorted, no whitespace. Two loads of the
    /// same document produce byte-identical text.
    pub fn canonical_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\"spec\":");
        push_json_string(&mut out, SCENE_SPEC_FORMAT);
        out.push_str(",\"source\":");
        push_json_string(&mut out, &self.source);
        out.push_str(",\"kind\":");
        push_json_string(&mut out, self.kind.token());
        out.push_str(",\"format\":");
        out.push_str(&self.format.to_string());
        out.push_str(",\"uid\":");
        push_opt_text(&mut out, &self.uid);
        out.push_str(",\"resource_type\":");
        push_opt_text(&mut out, &self.resource_type);
        out.push_str(",\"script_class\":");
        push_opt_text(&mut out, &self.script_class);
        out.push_str(",\"ext_resources\":[");
        for (i, ext) in self.ext_resources.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"id\":");
            push_json_string(&mut out, &ext.id);
            out.push_str(",\"type\":");
            push_json_string(&mut out, &ext.res_type);
            out.push_str(",\"path\":");
            push_opt_text(&mut out, &ext.path);
            out.push_str(",\"uid\":");
            push_opt_text(&mut out, &ext.uid);
            out.push_str(",\"resolution\":");
            push_json_string(&mut out, ext.resolution.token());
            out.push('}');
        }
        out.push_str("],\"sub_resources\":");
        out.push_str(&self.sub_resources.to_string());
        out.push_str(",\"nodes\":[");
        for (i, node) in self.nodes.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"index\":");
            out.push_str(&node.index.to_string());
            out.push_str(",\"name\":");
            push_json_string(&mut out, &node.name);
            out.push_str(",\"path\":");
            push_json_string(&mut out, &node.path);
            out.push_str(",\"type\":");
            push_opt_text(&mut out, &node.node_type);
            out.push_str(",\"parent\":");
            match node.parent {
                Some(p) => out.push_str(&p.to_string()),
                None => out.push_str("null"),
            }
            out.push_str(",\"instance_of\":");
            push_opt_text(&mut out, &node.instance_of);
            out.push_str(",\"script\":");
            push_opt_text(&mut out, &node.script);
            out.push_str(",\"transform\":");
            match &node.transform {
                None => out.push_str("null"),
                Some(t) => {
                    out.push_str("{\"position\":");
                    push_transform_field(&mut out, &t.position);
                    if let Some(rotation) = &t.rotation {
                        out.push_str(",\"rotation\":");
                        push_transform_field(&mut out, rotation);
                    }
                    if let Some(scale) = &t.scale {
                        out.push_str(",\"scale\":");
                        push_transform_field(&mut out, scale);
                    }
                    out.push('}');
                }
            }
            out.push_str(",\"properties\":");
            push_properties(&mut out, &node.properties);
            out.push('}');
        }
        out.push_str("],\"resource\":");
        match &self.resource {
            None => out.push_str("null"),
            Some(body) => {
                out.push_str("{\"script\":");
                push_opt_text(&mut out, &body.script);
                out.push_str(",\"properties\":");
                push_properties(&mut out, &body.properties);
                out.push('}');
            }
        }
        out.push_str(",\"connections\":");
        out.push_str(&self.connections.to_string());
        out.push('}');
        out
    }
}

/// The freeze hash of a loaded set: SHA-256 over each
/// document's canonical serialisation in source order,
/// newline-terminated. The set's order does not matter;
/// the sources do (two documents sharing one source refuse,
/// as the set would be ambiguous).
pub fn freeze_hash_set(specs: &[SceneSpec]) -> SceneSpecResult<String> {
    let mut ordered: Vec<&SceneSpec> = specs.iter().collect();
    ordered.sort_by(|a, b| a.source.cmp(&b.source));
    for pair in ordered.windows(2) {
        if pair[0].source == pair[1].source {
            return refuse(
                "TG-SPEC-REF",
                format!("two documents share the source {:?}", pair[0].source),
            );
        }
    }
    let mut hasher = Sha256::new();
    for spec in ordered {
        hasher.update(spec.canonical_json().as_bytes());
        hasher.update(b"\n");
    }
    Ok(format!("{:x}", hasher.finalize()))
}

// ---------------------------------------------------------------------
// Ground-truth resolution validation.
// ---------------------------------------------------------------------

/// A project file inventory: project-relative paths
/// (`/` separated, no `res://` prefix), the ground truth a
/// document's claimed resolution classes are checked
/// against. Mirrors the emitter's `resolve_ref` rules.
#[derive(Debug, Clone, Default)]
pub struct ProjectInventory {
    files: BTreeSet<String>,
    imported_names: Vec<String>,
}

impl ProjectInventory {
    /// Builds an inventory from project-relative file paths.
    pub fn from_files<I: IntoIterator<Item = String>>(files: I) -> ProjectInventory {
        let files: BTreeSet<String> = files.into_iter().collect();
        let mut imported_names: Vec<String> = files
            .iter()
            .filter(|p| p.starts_with(".godot/imported/"))
            .filter_map(|p| p.rsplit('/').next().map(str::to_string))
            .collect();
        imported_names.sort();
        ProjectInventory {
            files,
            imported_names,
        }
    }

    /// Number of files in the inventory.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether the inventory is empty.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Derives the resolution class of one `res://` path
    /// against this inventory, by the emitter's rules.
    pub fn derive_resolution(&self, res_path: &str) -> Resolution {
        let rel = res_path.strip_prefix("res://").unwrap_or(res_path);
        if self.files.contains(rel) {
            return Resolution::Resolved;
        }
        if self.files.contains(&format!("{rel}.import")) {
            return Resolution::ResolvedViaImport;
        }
        if let Some(stem) = rel.strip_suffix(".gd")
            && self.files.contains(&format!("{stem}.gdc"))
        {
            return Resolution::ResolvedViaBytecode;
        }
        if let Some(name) = rel.rsplit('/').next() {
            let start = self.imported_names.partition_point(|n| n.as_str() < name);
            if let Some(candidate) = self.imported_names.get(start)
                && candidate.starts_with(name)
            {
                return Resolution::ResolvedViaImport;
            }
        }
        Resolution::Dangling
    }
}

/// Checks every `res://` reference in a document against
/// the inventory: the claimed class must equal the derived
/// class. This is the ground-truth form of the loader's
/// consistency law — a reference that is unresolved on disk
/// but marked resolved refuses here. External and
/// unresolved entries carry no `res://` claim and are
/// skipped (the parser already checked their shape).
pub fn validate_resolutions(spec: &SceneSpec, inventory: &ProjectInventory) -> SceneSpecResult<()> {
    for ext in &spec.ext_resources {
        let Some(path) = &ext.path else { continue };
        if !path.starts_with("res://") {
            continue;
        }
        let derived = inventory.derive_resolution(path);
        if derived != ext.resolution {
            return refuse(
                "TG-SPEC-RESOLUTION",
                format!(
                    "{}: ext_resource {:?} claims {:?} but the inventory derives {:?} for {path:?}",
                    spec.source,
                    ext.id,
                    ext.resolution.token(),
                    derived.token()
                ),
            );
        }
    }
    Ok(())
}

/// Aggregate counts over a loaded set, for census
/// reconciliation: documents, nodes, distinct node types,
/// distinct scene-script paths, node-level script
/// attachments, and ext_resources per resolution class.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetCounts {
    /// Documents loaded.
    pub documents: usize,
    /// Total nodes across all documents.
    pub nodes: usize,
    /// Distinct node type strings (null types excluded).
    pub node_types: BTreeSet<String>,
    /// Distinct paths of Script-typed ext_resources.
    pub scene_scripts: BTreeSet<String>,
    /// Node-level script attachments (nodes with a script).
    pub script_attachments: usize,
    /// Detached nodes (parent inside an instanced scene).
    pub detached_nodes: usize,
    /// Ext_resources per resolution class token.
    pub resolutions: BTreeMap<String, usize>,
    /// Total ext_resources.
    pub ext_resources: usize,
}

/// Counts a loaded set for reconciliation against a census
/// of record.
pub fn count_set(specs: &[SceneSpec]) -> SetCounts {
    let mut counts = SetCounts {
        documents: specs.len(),
        ..SetCounts::default()
    };
    for spec in specs {
        counts.nodes += spec.nodes.len();
        for node in &spec.nodes {
            if let Some(t) = &node.node_type {
                counts.node_types.insert(t.clone());
            }
            if node.script.is_some() {
                counts.script_attachments += 1;
            }
            if node.detached {
                counts.detached_nodes += 1;
            }
        }
        for ext in &spec.ext_resources {
            counts.ext_resources += 1;
            *counts
                .resolutions
                .entry(ext.resolution.token().to_string())
                .or_default() += 1;
            if ext.res_type == "Script"
                && let Some(p) = &ext.path
            {
                counts.scene_scripts.insert(p.clone());
            }
        }
    }
    counts
}

// ---------------------------------------------------------------------
// Tests.
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const SCENE_DOC: &str = r#"{
        "spec": "estate-scene-spec/1",
        "source": "res://scenes/main.tscn",
        "kind": "scene",
        "format": 3,
        "uid": "uid://abc123",
        "resource_type": null,
        "script_class": null,
        "ext_resources": [
            {"id": "1", "type": "Script", "path": "res://scripts/main.gd",
             "uid": null, "resolution": "resolved-via-bytecode"}
        ],
        "sub_resources": 0,
        "nodes": [
            {"index": 0, "name": "Root", "path": "Root", "type": "Node2D",
             "parent": null, "instance_of": null, "script": null,
             "transform": null, "properties": {}},
            {"index": 1, "name": "Sprite", "path": "Root/Sprite", "type": "Sprite2D",
             "parent": 0, "instance_of": null, "script": "res://scripts/main.gd",
             "transform": {
                 "position": {"call": "Vector2", "args": [5.0, -3.0]},
                 "rotation": 0.5,
                 "scale": {"call": "Vector2", "args": [2.0, 2.0]}
             },
             "properties": {
                 "position": {"call": "Vector2", "args": [5.0, -3.0]},
                 "rotation": 0.5,
                 "script": {"ref": "ext", "id": "1"},
                 "modulate": {"call": "Color", "args": [1.0, 1.0, 1.0, 1.0]}
             }}
        ],
        "resource": null,
        "connections": 0
    }"#;

    const RESOURCE_DOC: &str = r#"{
        "spec": "estate-scene-spec/1",
        "source": "res://data/words.tres",
        "kind": "resource",
        "format": 3,
        "uid": null,
        "resource_type": "Resource",
        "script_class": null,
        "ext_resources": [],
        "sub_resources": 1,
        "nodes": [],
        "resource": {"script": null, "properties": {"text": "hello", "lines": 3}},
        "connections": 0
    }"#;

    fn parse(text: &str) -> SceneSpecResult<SceneSpec> {
        parse_scene_spec(text.as_bytes())
    }

    fn tweaked(base: &str, tweak: impl Fn(&mut Value)) -> SceneSpecResult<SceneSpec> {
        let mut value: Value = serde_json::from_str(base).expect("fixture is JSON");
        tweak(&mut value);
        parse_scene_spec(
            serde_json::to_string(&value)
                .expect("serialises")
                .as_bytes(),
        )
    }

    fn code_of(result: SceneSpecResult<SceneSpec>) -> &'static str {
        result.expect_err("must refuse").code
    }

    #[test]
    fn parses_a_scene_into_the_arena() {
        let spec = parse(SCENE_DOC).expect("the fixture scene parses");
        assert_eq!(spec.source, "res://scenes/main.tscn");
        assert_eq!(spec.kind, SceneKind::Scene);
        assert_eq!(spec.root, Some(0));
        assert_eq!(spec.nodes.len(), 2);
        assert_eq!(spec.nodes[0].children, vec![1]);
        assert_eq!(spec.nodes[1].parent, Some(0));
        assert_eq!(
            spec.nodes[1].script.as_deref(),
            Some("res://scripts/main.gd")
        );
        let counts = count_set(std::slice::from_ref(&spec));
        assert_eq!(counts.nodes, 2);
        assert_eq!(counts.node_types.len(), 2);
        assert_eq!(counts.scene_scripts.len(), 1);
        assert_eq!(counts.script_attachments, 1);
        assert_eq!(counts.resolutions["resolved-via-bytecode"], 1);
    }

    #[test]
    fn parses_a_resource_document() {
        let spec = parse(RESOURCE_DOC).expect("the fixture resource parses");
        assert_eq!(spec.kind, SceneKind::Resource);
        assert_eq!(spec.root, None);
        let body = spec.resource.expect("resource body present");
        assert_eq!(body.properties["text"], Value::from("hello"));
    }

    #[test]
    fn lowers_the_transform_by_the_contract_mapping() {
        let spec = parse(SCENE_DOC).expect("parses");
        let lowered = spec.nodes[1].lowered_transform().expect("lowerable");
        assert_eq!(lowered.translation, Vec3::new(5.0, -3.0, 0.0));
        assert_eq!(lowered.rotation, Vec3::new(0.0, 0.0, 0.5));
        assert_eq!(lowered.scale, Vec2::new(2.0, 2.0));
        assert!(spec.nodes[0].lowered_transform().is_none());
    }

    #[test]
    fn lowers_integer_vector_constructors() {
        let spec = tweaked(SCENE_DOC, |v| {
            v["nodes"][1]["transform"]["position"] =
                serde_json::json!({"call": "Vector2i", "args": [7.0, 9.0]});
        })
        .expect("the Vector2i fixture parses");
        let lowered = spec.nodes[1].lowered_transform().expect("lowerable");
        assert_eq!(lowered.translation, Vec3::new(7.0, 9.0, 0.0));
    }

    #[test]
    fn canonical_serialisation_is_deterministic() {
        let a = parse(SCENE_DOC).expect("parses").canonical_json();
        let b = parse(SCENE_DOC).expect("parses").canonical_json();
        assert_eq!(a, b);
        // Property key order in the source text does not
        // reach the canonical form.
        let shuffled = tweaked(SCENE_DOC, |v| {
            v["nodes"][1]["properties"] = serde_json::json!({
                "script": {"id": "1", "ref": "ext"},
                "rotation": 0.5,
                "position": {"args": [5.0, -3.0], "call": "Vector2"},
                "modulate": {"args": [1.0, 1.0, 1.0, 1.0], "call": "Color"}
            });
        })
        .expect("the shuffled fixture still parses");
        assert_eq!(a, shuffled.canonical_json());
    }

    #[test]
    fn freeze_hash_is_order_independent_and_hex() {
        let scene = parse(SCENE_DOC).expect("parses");
        let resource = parse(RESOURCE_DOC).expect("parses");
        let forward = freeze_hash_set(&[scene.clone(), resource.clone()]).expect("hashes");
        let reversed = freeze_hash_set(&[resource, scene]).expect("hashes");
        assert_eq!(forward, reversed);
        assert_eq!(forward.len(), 64);
        assert!(forward.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn refuses_a_truncated_document() {
        let bytes = SCENE_DOC.as_bytes();
        let cut = &bytes[..bytes.len() / 2];
        assert_eq!(code_of(parse_scene_spec(cut)), "TG-SPEC-NOT-JSON");
    }

    #[test]
    fn refuses_unknown_keys_at_every_level() {
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["bogus"] = Value::from(1);
            })),
            "TG-SPEC-UNKNOWN-KEY"
        );
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["nodes"][0]["bogus"] = Value::from(1);
            })),
            "TG-SPEC-UNKNOWN-KEY"
        );
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["ext_resources"][0]["bogus"] = Value::from(1);
            })),
            "TG-SPEC-UNKNOWN-KEY"
        );
    }

    #[test]
    fn refuses_bad_parent_indices() {
        // Out of range.
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["nodes"][1]["parent"] = Value::from(99);
            })),
            "TG-SPEC-PARENT"
        );
        // Self-parent.
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["nodes"][1]["parent"] = Value::from(1);
            })),
            "TG-SPEC-PARENT"
        );
        // Null parent away from the root.
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["nodes"][1]["parent"] = Value::Null;
            })),
            "TG-SPEC-PARENT"
        );
        // A parent on the root.
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["nodes"][0]["parent"] = Value::from(0);
            })),
            "TG-SPEC-PARENT"
        );
    }

    #[test]
    fn refuses_an_unresolved_reference_marked_resolved() {
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["ext_resources"][0]["path"] = Value::Null;
                v["nodes"][1]["script"] = Value::Null;
                v["nodes"][1]["properties"]["script"] =
                    serde_json::json!({"ref": "sub", "id": "x"});
            })),
            "TG-SPEC-RESOLUTION"
        );
        // And the mirror image: a path claiming "unresolved".
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["ext_resources"][0]["resolution"] = Value::from("unresolved");
            })),
            "TG-SPEC-RESOLUTION"
        );
        // And a class outside the six.
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["ext_resources"][0]["resolution"] = Value::from("found");
            })),
            "TG-SPEC-RESOLUTION"
        );
    }

    #[test]
    fn refuses_dangling_reference_values() {
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["nodes"][1]["properties"]["script"] =
                    serde_json::json!({"ref": "ext", "id": "nope"});
            })),
            "TG-SPEC-REF"
        );
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["nodes"][1]["script"] = Value::from("res://scripts/other.gd");
            })),
            "TG-SPEC-REF"
        );
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["ext_resources"].as_array_mut().expect("array").push(
                    serde_json::json!({"id": "1", "type": "Texture2D", "path": null,
                                        "uid": null, "resolution": "unresolved"}),
                );
            })),
            "TG-SPEC-REF"
        );
    }

    #[test]
    fn refuses_a_wrong_spec_token_and_shape() {
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["spec"] = Value::from("estate-scene-spec/2");
            })),
            "TG-SPEC-FORMAT"
        );
        assert_eq!(
            code_of(tweaked(SCENE_DOC, |v| {
                v["kind"] = Value::from("scenery");
            })),
            "TG-SPEC-SHAPE"
        );
    }

    const DETACHED_DOC: &str = r#"{
        "spec": "estate-scene-spec/1",
        "source": "res://scenes/with_instance.tscn",
        "kind": "scene",
        "format": 3,
        "uid": null,
        "resource_type": null,
        "script_class": null,
        "ext_resources": [
            {"id": "1", "type": "PackedScene", "path": "res://scenes/actor.tscn",
             "uid": null, "resolution": "resolved"}
        ],
        "sub_resources": 0,
        "nodes": [
            {"index": 0, "name": "Root", "path": "Root", "type": "Node2D",
             "parent": null, "instance_of": null, "script": null,
             "transform": null, "properties": {}},
            {"index": 1, "name": "Actor", "path": "Root/Actor", "type": null,
             "parent": 0, "instance_of": "res://scenes/actor.tscn", "script": null,
             "transform": null, "properties": {}},
            {"index": 2, "name": "Body", "path": "Root/Actor/Holder/Sprite/Body", "type": null,
             "parent": null, "instance_of": null, "script": null,
             "transform": null, "properties": {}}
        ],
        "resource": null,
        "connections": 0
    }"#;

    #[test]
    fn parses_a_detached_override_node() {
        let spec = parse(DETACHED_DOC).expect("the detached fixture parses");
        assert!(!spec.nodes[0].detached);
        assert!(!spec.nodes[1].detached);
        assert!(spec.nodes[2].detached);
        assert_eq!(spec.nodes[1].children, Vec::<usize>::new());
        let counts = count_set(std::slice::from_ref(&spec));
        assert_eq!(counts.detached_nodes, 1);
    }

    #[test]
    fn refuses_a_null_parent_not_under_an_instance() {
        // The same shape, but the middle node instances
        // nothing: the null parent is unexplained.
        let result = tweaked(DETACHED_DOC, |v| {
            v["nodes"][1]["instance_of"] = Value::Null;
        });
        assert_eq!(code_of(result), "TG-SPEC-PARENT");
    }

    #[test]
    fn inventory_derivation_mirrors_the_emitter() {
        let inventory = ProjectInventory::from_files([
            "scripts/main.gd".to_string(),
            "art/hero.png.import".to_string(),
            "scripts/byte.gdc".to_string(),
            ".godot/imported/hero.png-abc123.ctex".to_string(),
        ]);
        assert_eq!(
            inventory.derive_resolution("res://scripts/main.gd"),
            Resolution::Resolved
        );
        assert_eq!(
            inventory.derive_resolution("res://art/hero.png"),
            Resolution::ResolvedViaImport
        );
        assert_eq!(
            inventory.derive_resolution("res://scripts/byte.gd"),
            Resolution::ResolvedViaBytecode
        );
        assert_eq!(
            inventory.derive_resolution("res://art/missing.png"),
            Resolution::Dangling
        );
    }

    #[test]
    fn inventory_validation_catches_a_marked_resolved() {
        let spec = parse(SCENE_DOC).expect("parses");
        // The script exists only as bytecode: the claimed
        // class agrees and the pass is clean.
        let agreeing = ProjectInventory::from_files(["scripts/main.gdc".to_string()]);
        validate_resolutions(&spec, &agreeing).expect("agreeing inventory validates");
        // An empty inventory derives "dangling": the claim
        // of resolved-via-bytecode refuses.
        let empty = ProjectInventory::default();
        let error = validate_resolutions(&spec, &empty).expect_err("must refuse");
        assert_eq!(error.code, "TG-SPEC-RESOLUTION");
    }
}
