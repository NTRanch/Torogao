//! The `decomp-spec/1` format (design gate section 3): one
//! authored text file per run. JSON with closed key sets
//! (`deny_unknown_fields`); shapes are decoded manually so an
//! unknown shape key is a named refusal, not a silent ignore.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Result, read_file, refuse, sha256_hex};

pub const SPEC_FORMAT: &str = "estate-layer-decomp/1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Add,
    Subtract,
}

impl Op {
    pub fn is_add(&self) -> bool {
        matches!(self, Op::Add)
    }
}

/// One shape in a shape set. Coordinates are source pixels,
/// x right, y down, origin top-left.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Polygon {
        op: Op,
        points: Vec<[f64; 2]>,
    },
    Rect {
        op: Op,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    Circle {
        op: Op,
        cx: f64,
        cy: f64,
        r: f64,
    },
    Mask {
        op: Op,
        path: String,
        sha256: String,
    },
}

fn shape_key_check(obj: &serde_json::Map<String, Value>, allowed: &[&str]) -> Result<()> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return refuse("SPEC_SHAPE_KEY", format!("unknown shape key '{key}'"));
        }
    }
    Ok(())
}

fn shape_op(obj: &serde_json::Map<String, Value>) -> Result<Op> {
    match obj.get("op").and_then(Value::as_str) {
        Some("add") => Ok(Op::Add),
        Some("subtract") => Ok(Op::Subtract),
        other => refuse(
            "SPEC_SHAPE_OP",
            format!("shape op must be add|subtract, got {other:?}"),
        ),
    }
}

fn shape_num(obj: &serde_json::Map<String, Value>, key: &str) -> Result<f64> {
    obj.get(key).and_then(Value::as_f64).map_or_else(
        || {
            refuse(
                "SPEC_SHAPE_FIELD",
                format!("shape field '{key}' must be a number"),
            )
        },
        Ok,
    )
}

fn shape_str(obj: &serde_json::Map<String, Value>, key: &str) -> Result<String> {
    obj.get(key).and_then(Value::as_str).map_or_else(
        || {
            refuse(
                "SPEC_SHAPE_FIELD",
                format!("shape field '{key}' must be a string"),
            )
        },
        |s| Ok(s.to_string()),
    )
}

impl Shape {
    pub fn decode(value: &Value) -> Result<Shape> {
        let obj = value.as_object().ok_or_else(|| {
            crate::Refusal("SPEC_SHAPE_KIND: a shape must be a JSON object".to_string())
        })?;
        let kind = obj
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| crate::Refusal("SPEC_SHAPE_KIND: shape has no 'kind'".to_string()))?;
        let op = shape_op(obj)?;
        match kind {
            "polygon" => {
                shape_key_check(obj, &["kind", "op", "points"])?;
                let raw = obj.get("points").and_then(Value::as_array).ok_or_else(|| {
                    crate::Refusal(
                        "SPEC_SHAPE_FIELD: polygon 'points' must be an array".to_string(),
                    )
                })?;
                let mut points = Vec::with_capacity(raw.len());
                for point in raw {
                    let pair = point.as_array().ok_or_else(|| {
                        crate::Refusal("SPEC_SHAPE_FIELD: polygon point must be [x, y]".to_string())
                    })?;
                    if pair.len() != 2 {
                        return refuse("SPEC_SHAPE_FIELD", "polygon point must be [x, y]");
                    }
                    let x = pair[0].as_f64().ok_or_else(|| {
                        crate::Refusal(
                            "SPEC_SHAPE_FIELD: polygon point x must be a number".to_string(),
                        )
                    })?;
                    let y = pair[1].as_f64().ok_or_else(|| {
                        crate::Refusal(
                            "SPEC_SHAPE_FIELD: polygon point y must be a number".to_string(),
                        )
                    })?;
                    points.push([x, y]);
                }
                if points.len() < 3 {
                    return refuse("SPEC_SHAPE_FIELD", "polygon needs at least 3 points");
                }
                Ok(Shape::Polygon { op, points })
            }
            "rect" => {
                shape_key_check(obj, &["kind", "op", "x", "y", "w", "h"])?;
                Ok(Shape::Rect {
                    op,
                    x: shape_num(obj, "x")?,
                    y: shape_num(obj, "y")?,
                    w: shape_num(obj, "w")?,
                    h: shape_num(obj, "h")?,
                })
            }
            "circle" => {
                shape_key_check(obj, &["kind", "op", "cx", "cy", "r"])?;
                Ok(Shape::Circle {
                    op,
                    cx: shape_num(obj, "cx")?,
                    cy: shape_num(obj, "cy")?,
                    r: shape_num(obj, "r")?,
                })
            }
            "mask" => {
                shape_key_check(obj, &["kind", "op", "path", "sha256"])?;
                Ok(Shape::Mask {
                    op,
                    path: shape_str(obj, "path")?,
                    sha256: shape_str(obj, "sha256")?,
                })
            }
            other => refuse("SPEC_SHAPE_KIND", format!("unknown shape kind '{other}'")),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Shape::Polygon { op, points } => serde_json::json!({
                "kind": "polygon",
                "op": op_str(*op),
                "points": points.iter().map(|p| serde_json::json!([p[0], p[1]])).collect::<Vec<_>>(),
            }),
            Shape::Rect { op, x, y, w, h } => serde_json::json!({
                "kind": "rect", "op": op_str(*op), "x": x, "y": y, "w": w, "h": h,
            }),
            Shape::Circle { op, cx, cy, r } => serde_json::json!({
                "kind": "circle", "op": op_str(*op), "cx": cx, "cy": cy, "r": r,
            }),
            Shape::Mask { op, path, sha256 } => serde_json::json!({
                "kind": "mask", "op": op_str(*op), "path": path, "sha256": sha256,
            }),
        }
    }
}

fn op_str(op: Op) -> &'static str {
    match op {
        Op::Add => "add",
        Op::Subtract => "subtract",
    }
}

fn decode_shapes(value: Option<&Value>, what: &str) -> Result<Vec<Shape>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let arr = value.as_array().ok_or_else(|| {
        crate::Refusal(format!(
            "SPEC_SHAPE_FIELD: {what} must be an array of shapes"
        ))
    })?;
    arr.iter().map(Shape::decode).collect()
}

fn shapes_to_value(shapes: &[Shape]) -> Value {
    Value::Array(shapes.iter().map(Shape::to_value).collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerClass {
    Identity,
    Standard,
    Plate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionPolicy {
    None,
    Routed,
    Extend,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSpec {
    pub path: String,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Zone {
    pub name: String,
    pub shapes: Vec<Shape>,
}

impl Zone {
    fn decode(value: &Value) -> Result<Zone> {
        let obj = value.as_object().ok_or_else(|| {
            crate::Refusal("SPEC_ZONE: an identity zone must be an object".to_string())
        })?;
        for key in obj.keys() {
            if !["name", "shapes"].contains(&key.as_str()) {
                return refuse(
                    "SPEC_ZONE_KEY",
                    format!("unknown identity zone key '{key}'"),
                );
            }
        }
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| crate::Refusal("SPEC_ZONE: zone needs a 'name'".to_string()))?
            .to_string();
        let shapes = decode_shapes(obj.get("shapes"), "zone shapes")?;
        Ok(Zone { name, shapes })
    }

    fn to_value(&self) -> Value {
        serde_json::json!({ "name": self.name, "shapes": shapes_to_value(&self.shapes) })
    }
}

#[derive(Debug, Clone)]
pub struct AlphaSpec {
    pub shapes: Option<Vec<Shape>>,
    pub mask: Option<MaskRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskRef {
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct OverrideSpec {
    pub add: Vec<Shape>,
    pub subtract: Vec<Shape>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshSpec {
    pub cell_px: u32,
    pub pivot: [f64; 2],
}

#[derive(Debug, Clone)]
pub struct LayerSpec {
    pub id: String,
    pub group: String,
    pub class: LayerClass,
    pub footprint: Vec<Shape>,
    pub alpha: Option<AlphaSpec>,
    pub observed_override: Option<OverrideSpec>,
    pub completion: CompletionPolicy,
    pub margin_px: u32,
    pub swap_set: Option<String>,
    pub mesh: MeshSpec,
    pub prompt: Option<String>,
}

/// The scalar half of a layer (everything but the shape
/// lists), parsed with a closed key set.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LayerScalars {
    id: String,
    group: String,
    class: LayerClass,
    completion: CompletionPolicy,
    #[serde(default)]
    margin_px: u32,
    #[serde(default)]
    swap_set: Option<String>,
    mesh: MeshSpec,
    #[serde(default)]
    prompt: Option<String>,
}

// LayerSpec carries Shape lists, which serde cannot derive
// through the manual codec; decode/encode via Value instead.
impl LayerSpec {
    fn decode(value: &Value) -> Result<LayerSpec> {
        let mut obj = value
            .as_object()
            .ok_or_else(|| crate::Refusal("SPEC_LAYER: a layer must be an object".to_string()))?
            .clone();
        let footprint = decode_shapes(obj.remove("footprint").as_ref(), "footprint")?;
        let alpha = match obj.remove("alpha") {
            None | Some(Value::Null) => None,
            Some(v) => Some(decode_alpha(&v)?),
        };
        let observed_override = match obj.remove("observed_override") {
            None | Some(Value::Null) => None,
            Some(v) => Some(decode_override(&v)?),
        };
        let scalars: LayerScalars = serde_json::from_value(Value::Object(obj))
            .map_err(|e| crate::Refusal(format!("SPEC_LAYER: layer does not parse: {e}")))?;
        Ok(LayerSpec {
            id: scalars.id,
            group: scalars.group,
            class: scalars.class,
            footprint,
            alpha,
            observed_override,
            completion: scalars.completion,
            margin_px: scalars.margin_px,
            swap_set: scalars.swap_set,
            mesh: scalars.mesh,
            prompt: scalars.prompt,
        })
    }

    fn to_value(&self) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("id".to_string(), Value::String(self.id.clone()));
        obj.insert("group".to_string(), Value::String(self.group.clone()));
        obj.insert(
            "class".to_string(),
            serde_json::to_value(self.class).unwrap_or(Value::Null),
        );
        obj.insert("footprint".to_string(), shapes_to_value(&self.footprint));
        if let Some(alpha) = &self.alpha {
            obj.insert("alpha".to_string(), alpha_to_value(alpha));
        }
        if let Some(over) = &self.observed_override {
            obj.insert(
                "observed_override".to_string(),
                serde_json::json!({
                    "add": shapes_to_value(&over.add),
                    "subtract": shapes_to_value(&over.subtract),
                }),
            );
        }
        obj.insert(
            "completion".to_string(),
            serde_json::to_value(self.completion).unwrap_or(Value::Null),
        );
        obj.insert("margin_px".to_string(), Value::from(self.margin_px));
        if let Some(swap) = &self.swap_set {
            obj.insert("swap_set".to_string(), Value::String(swap.clone()));
        }
        obj.insert(
            "mesh".to_string(),
            serde_json::json!({
                "cell_px": self.mesh.cell_px,
                "pivot": [self.mesh.pivot[0], self.mesh.pivot[1]],
            }),
        );
        if let Some(prompt) = &self.prompt {
            obj.insert("prompt".to_string(), Value::String(prompt.clone()));
        }
        Value::Object(obj)
    }
}

fn decode_alpha(value: &Value) -> Result<AlphaSpec> {
    let mut obj = value
        .as_object()
        .ok_or_else(|| crate::Refusal("SPEC_ALPHA: alpha must be an object".to_string()))?
        .clone();
    for key in obj.keys() {
        if !["shapes", "mask"].contains(&key.as_str()) {
            return refuse("SPEC_ALPHA_KEY", format!("unknown alpha key '{key}'"));
        }
    }
    let shapes = match obj.remove("shapes") {
        None | Some(Value::Null) => None,
        Some(v) => Some(decode_shapes(Some(&v), "alpha shapes")?),
    };
    let mask = match obj.remove("mask") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            serde_json::from_value::<MaskRef>(v)
                .map_err(|e| crate::Refusal(format!("SPEC_ALPHA: mask ref does not parse: {e}")))?,
        ),
    };
    Ok(AlphaSpec { shapes, mask })
}

fn alpha_to_value(alpha: &AlphaSpec) -> Value {
    let mut obj = serde_json::Map::new();
    if let Some(shapes) = &alpha.shapes {
        obj.insert("shapes".to_string(), shapes_to_value(shapes));
    }
    if let Some(mask) = &alpha.mask {
        obj.insert(
            "mask".to_string(),
            serde_json::json!({ "path": mask.path, "sha256": mask.sha256 }),
        );
    }
    Value::Object(obj)
}

fn decode_override(value: &Value) -> Result<OverrideSpec> {
    let obj = value.as_object().ok_or_else(|| {
        crate::Refusal("SPEC_OVERRIDE: observed_override must be an object".to_string())
    })?;
    for key in obj.keys() {
        if !["add", "subtract"].contains(&key.as_str()) {
            return refuse("SPEC_OVERRIDE_KEY", format!("unknown override key '{key}'"));
        }
    }
    Ok(OverrideSpec {
        add: decode_shapes(obj.get("add"), "override add")?,
        subtract: decode_shapes(obj.get("subtract"), "override subtract")?,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompletionCfg {
    #[serde(default = "default_travel")]
    pub max_travel_px: u32,
    #[serde(default = "default_exclusion_dilation")]
    pub exclusion_dilation_px: u32,
}

fn default_travel() -> u32 {
    24
}

fn default_exclusion_dilation() -> u32 {
    4
}

impl Default for CompletionCfg {
    fn default() -> Self {
        CompletionCfg {
            max_travel_px: default_travel(),
            exclusion_dilation_px: default_exclusion_dilation(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DecompSpec {
    pub source: SourceSpec,
    pub identity_zones: Vec<Zone>,
    pub ignore: Vec<Shape>,
    pub completion: CompletionCfg,
    pub layers: Vec<LayerSpec>,
    /// SHA-256 of the exact spec bytes this was parsed from.
    pub spec_sha256: String,
}

impl DecompSpec {
    /// Parse a spec from its exact bytes (closed key sets).
    pub fn parse(bytes: &[u8]) -> Result<DecompSpec> {
        let spec_sha256 = sha256_hex(bytes);
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|e| crate::Refusal(format!("SPEC_PARSE: spec is not valid JSON: {e}")))?;
        let obj = value
            .as_object()
            .ok_or_else(|| crate::Refusal("SPEC_PARSE: spec must be a JSON object".to_string()))?;
        for key in obj.keys() {
            if ![
                "format",
                "source",
                "identity_zones",
                "ignore",
                "completion",
                "layers",
            ]
            .contains(&key.as_str())
            {
                return refuse("SPEC_KEY", format!("unknown spec key '{key}'"));
            }
        }
        match obj.get("format").and_then(Value::as_str) {
            Some(SPEC_FORMAT) => {}
            other => {
                return refuse(
                    "SPEC_FORMAT",
                    format!("spec format must be '{SPEC_FORMAT}', got {other:?}"),
                );
            }
        }
        let source: SourceSpec =
            serde_json::from_value(obj.get("source").cloned().unwrap_or(Value::Null))
                .map_err(|e| crate::Refusal(format!("SPEC_SOURCE: source does not parse: {e}")))?;
        let identity_zones = match obj.get("identity_zones") {
            None => Vec::new(),
            Some(Value::Array(items)) => {
                items.iter().map(Zone::decode).collect::<Result<Vec<_>>>()?
            }
            _ => return refuse("SPEC_ZONE", "identity_zones must be an array"),
        };
        let ignore = decode_shapes(obj.get("ignore"), "ignore")?;
        let completion: CompletionCfg = match obj.get("completion") {
            None => CompletionCfg::default(),
            Some(v) => serde_json::from_value(v.clone()).map_err(|e| {
                crate::Refusal(format!(
                    "SPEC_COMPLETION: completion config does not parse: {e}"
                ))
            })?,
        };
        let layers_raw = obj
            .get("layers")
            .and_then(Value::as_array)
            .ok_or_else(|| crate::Refusal("SPEC_LAYER: spec needs a 'layers' array".to_string()))?;
        let layers = layers_raw
            .iter()
            .map(LayerSpec::decode)
            .collect::<Result<Vec<_>>>()?;
        Ok(DecompSpec {
            source,
            identity_zones,
            ignore,
            completion,
            layers,
            spec_sha256,
        })
    }

    /// Read and parse a spec file.
    pub fn load(path: &Path) -> Result<DecompSpec> {
        let bytes = read_file(path, "spec")?;
        DecompSpec::parse(&bytes)
    }

    /// The canonical JSON form (used by `init`,
    /// `import-layersplit`, and the TUI's write-back).
    pub fn to_value(&self) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("format".to_string(), Value::String(SPEC_FORMAT.to_string()));
        obj.insert(
            "source".to_string(),
            serde_json::to_value(&self.source).unwrap_or(Value::Null),
        );
        obj.insert(
            "identity_zones".to_string(),
            Value::Array(self.identity_zones.iter().map(Zone::to_value).collect()),
        );
        obj.insert("ignore".to_string(), shapes_to_value(&self.ignore));
        obj.insert(
            "completion".to_string(),
            serde_json::json!({
                "max_travel_px": self.completion.max_travel_px,
                "exclusion_dilation_px": self.completion.exclusion_dilation_px,
            }),
        );
        obj.insert(
            "layers".to_string(),
            Value::Array(self.layers.iter().map(LayerSpec::to_value).collect()),
        );
        Value::Object(obj)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = serde_json::to_string_pretty(&self.to_value()).unwrap_or_default();
        bytes.push('\n');
        bytes.into_bytes()
    }

    /// Structural validation that needs no raster (the
    /// raster-dependent refusals live in compile).
    pub fn validate(&self) -> Result<()> {
        if self.layers.is_empty() {
            return refuse("SPEC_NO_LAYERS", "spec names no layers");
        }
        let mut ids = BTreeSet::new();
        for layer in &self.layers {
            if layer.id.is_empty()
                || !layer
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            {
                return refuse(
                    "SPEC_LAYER_ID",
                    format!("layer id '{}' must match [a-z0-9_]+", layer.id),
                );
            }
            if !ids.insert(layer.id.clone()) {
                return refuse(
                    "SPEC_LAYER_ID",
                    format!("layer id '{}' is duplicated", layer.id),
                );
            }
            if layer.mesh.cell_px == 0 {
                return refuse(
                    "SPEC_CELL_PX",
                    format!("layer '{}' cell_px must be >= 1", layer.id),
                );
            }
            if layer.footprint.is_empty() {
                return refuse(
                    "SPEC_FOOTPRINT",
                    format!("layer '{}' has an empty footprint", layer.id),
                );
            }
            match (layer.completion, &layer.prompt) {
                (CompletionPolicy::Routed, None) => {
                    return refuse(
                        "SPEC_PROMPT_MISSING",
                        format!("routed layer '{}' names no completion prompt", layer.id),
                    );
                }
                (CompletionPolicy::Routed, Some(_)) => {}
                (_, Some(_)) => {
                    return refuse(
                        "SPEC_PROMPT_ON_NONROUTED",
                        format!("layer '{}' carries a prompt but is not routed", layer.id),
                    );
                }
                (_, None) => {}
            }
            if layer.class == LayerClass::Identity && layer.completion == CompletionPolicy::Routed {
                return refuse(
                    "COMPLETION_ON_IDENTITY",
                    format!(
                        "identity layer '{}' may not be routed for completion",
                        layer.id
                    ),
                );
            }
            if layer.class == LayerClass::Identity && layer.completion == CompletionPolicy::Extend {
                return refuse(
                    "EXTENSION_ON_IDENTITY",
                    format!(
                        "identity layer '{}' may not take extension pixels",
                        layer.id
                    ),
                );
            }
        }
        let mut zone_names = BTreeSet::new();
        for zone in &self.identity_zones {
            if !zone_names.insert(zone.name.clone()) {
                return refuse(
                    "SPEC_ZONE",
                    format!("identity zone '{}' is duplicated", zone.name),
                );
            }
            if zone.shapes.is_empty() {
                return refuse(
                    "SPEC_ZONE",
                    format!("identity zone '{}' has no shapes", zone.name),
                );
            }
        }
        Ok(())
    }
}
