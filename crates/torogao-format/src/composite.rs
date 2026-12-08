//! The `torogao-composite/1` layered 2D composite frame-graph:
//! validator, freeze pipeline, and deterministic pure-function
//! evaluator over RGBA frames.
//!
//! Commission: consumer-coverage follow-on 3 (2026-12-08). The
//! census (CENSUS.md section 7) and the tranche-2 record named
//! the residual gap this module closes: torogao had paired
//! scenes (validator + freeze, no frame evaluation), a
//! multiplane resolver (per-layer placements, no pixels, no
//! blending), an exposure table (asset selection, no pixels),
//! a Spine compositor (draw-item geometry for one skeleton),
//! a paint stack (one document's own layers, flattened in a
//! fixed order) and an app renderer (one puppet's parts in a
//! fixed pipeline) — but no surface that takes already-rendered
//! frames as data, routes them through named operations in a
//! data-authored graph, and returns a finished frame. This
//! module is that surface, and only that surface.
//!
//! Behavioural specification: the estate's composite-graph
//! semantics (named input layers, blend / grade / blur / glow /
//! grain operations over linear-light frames, topological
//! evaluation, loud structural refusals). The implementation
//! is torogao-local: it lives in `torogao-format`, names its
//! own format surface (`torogao-composite/1`) and its own
//! refusal vocabulary (`TRG-CG-*`), reuses this crate's
//! canonical writer ([`crate::jsonfmt::to_d_json`]) and freeze
//! hash, and creates no runtime dependency on any other engine
//! (independence ruling). No code was copied from another tree.
//!
//! A graph is a canonical JSON document: named **nodes**, each
//! one operation with typed parameters, **edges** routing one
//! node's output into a numbered input slot of another, and
//! one named **output** node. Evaluation is a pure function of
//! (graph, input frames): frames carry linear-light RGBA in
//! f64, non-premultiplied; values may leave `[0, 1]` mid-graph
//! and nothing clamps except where an operation's definition
//! says so. Export to RGBA8 clamps to `[0, 1]`, encodes with
//! the exact piecewise sRGB transfer function, and rounds
//! `v * 255` half away from zero. The frame hash is the
//! lowercase hex SHA-256 of the exported bytes, row-major.
//! The one noise-taking operation ([`Op::Grain`]) derives its
//! noise from an explicit `seed` parameter by integer hash —
//! there is no unseeded randomness, no clock, and no
//! environment read anywhere in evaluation; iteration is over
//! vectors and `BTreeMap`s only, so twin runs are
//! byte-identical.
//!
//! Operation set (the smallest set that closes the named gap
//! case — blend heterogeneous layers, add a glow plate, grade,
//! grain — and no more): `input`, `blend`, `grade`, `blur`,
//! `glow`, `grain`. Matte/keying, warp and depth-of-field
//! operations are NOT part of this surface; they are named as
//! unbuilt in the lane record, not silently absent.
//!
//! Checks run in specification order and stop at the first
//! failure. Nothing is repaired, dropped, or clamped by the
//! validator; invalid input is a typed [`CgError`] carrying
//! the `TRG-CG-*` code vocabulary.
//!
//! Dual usability (Owner doctrine 2026-12-01): the document is
//! the one contract for both surfaces. Through code it is
//! exact, validated, freezable, and evaluated
//! deterministically; by hand it is plain canonical JSON whose
//! every field is a named parameter, [`graph_sheet`] renders
//! the same model as a human-legible sheet, and the
//! `composite-check` bin is the probe/CLI surface.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use crate::jsonfmt::to_d_json as to_canonical_json;
use crate::vat::sha256_hex;

/// The format stamp. This constant is the one match site
/// for the token; every comparison goes through it.
pub const COMPOSITE_FORMAT: &str = "torogao-composite/1";

/// Maximum document size, in bytes (16 MiB) — the format
/// law's table, shared with the clip format.
pub const DOCUMENT_BYTES_MAX: usize = 16_777_216;
/// Maximum graph name length, in bytes.
pub const NAME_BYTES_MAX: usize = 128;
/// Maximum node id / layer name length, in bytes.
pub const ID_BYTES_MAX: usize = 64;
/// Maximum nodes in one graph.
pub const NODES_MAX: usize = 64;
/// Maximum edges in one graph.
pub const EDGES_MAX: usize = 256;
/// Maximum frame width or height, in pixels.
pub const FRAME_SIDE_MAX: u32 = 8192;
/// Maximum frame area, in pixels.
pub const FRAME_PIXELS_MAX: usize = 67_108_864;
/// Maximum blur radius, in pixels.
pub const BLUR_RADIUS_MAX: u32 = 64;
/// Maximum absolute value of any numeric parameter.
pub const VALUE_MAGNITUDE_MAX: f64 = 1e6;

/// A typed refusal from the composite validator or
/// evaluator: a stable `TRG-CG-` code plus a human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CgError {
    code: &'static str,
    message: String,
}

impl CgError {
    fn new(code: &'static str, message: impl Into<String>) -> CgError {
        CgError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `TRG-CG-CYCLE`).
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for CgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for CgError {}

/// The result type every composite operation returns.
pub type CgResult<T> = Result<T, CgError>;

fn err<T>(code: &'static str, message: impl Into<String>) -> CgResult<T> {
    Err(CgError::new(code, message))
}

/// One linear-light RGBA frame, row-major, non-premultiplied.
/// Channel values are f64 and may leave `[0, 1]` mid-graph;
/// see the module docs for the colour contract.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    width: u32,
    height: u32,
    pixels: Vec<[f64; 4]>,
}

impl Frame {
    /// Builds a frame from row-major pixels.
    ///
    /// # Errors
    /// Returns `TRG-CG-FRAME-SIZE` when the dimensions exceed
    /// the caps or the pixel count does not match them.
    pub fn new(width: u32, height: u32, pixels: Vec<[f64; 4]>) -> CgResult<Frame> {
        if width == 0 || height == 0 || width > FRAME_SIDE_MAX || height > FRAME_SIDE_MAX {
            return err(
                "TRG-CG-FRAME-SIZE",
                format!("frame dimensions {width}x{height} outside the supported range"),
            );
        }
        let count = (width as usize) * (height as usize);
        if count > FRAME_PIXELS_MAX || pixels.len() != count {
            return err(
                "TRG-CG-FRAME-SIZE",
                format!(
                    "pixel count {} does not match frame dimensions {width}x{height} (or exceeds the area cap)",
                    pixels.len()
                ),
            );
        }
        if pixels.iter().flatten().any(|v| !v.is_finite()) {
            return err("TRG-CG-FRAME-SIZE", "frame carries a non-finite channel");
        }
        Ok(Frame {
            width,
            height,
            pixels,
        })
    }

    /// A frame filled with one colour.
    ///
    /// # Errors
    /// Propagates [`Frame::new`]'s refusal.
    pub fn filled(width: u32, height: u32, colour: [f64; 4]) -> CgResult<Frame> {
        let count = (width as usize) * (height as usize);
        Frame::new(width, height, vec![colour; count])
    }

    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The row-major pixels.
    pub fn pixels(&self) -> &[[f64; 4]] {
        &self.pixels
    }

    /// One pixel by `(x, y)`; callers keep coordinates in range.
    pub fn pixel(&self, x: u32, y: u32) -> [f64; 4] {
        self.pixels[(y as usize) * (self.width as usize) + (x as usize)]
    }

    /// Exports to sRGB-encoded RGBA8 bytes (see the module
    /// docs for the quantization rule). Alpha is clamped and
    /// quantized without the transfer function.
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.pixels.len() * 4);
        for px in &self.pixels {
            for (i, &v) in px.iter().enumerate() {
                let encoded = if i == 3 {
                    v.clamp(0.0, 1.0)
                } else {
                    linear_to_srgb(v.clamp(0.0, 1.0))
                };
                bytes.push((encoded * 255.0).round() as u8);
            }
        }
        bytes
    }

    /// The frame hash: lowercase hex SHA-256 of the RGBA8
    /// export bytes.
    pub fn hash(&self) -> String {
        sha256_hex(&self.to_rgba8())
    }

    /// Builds a frame from sRGB-encoded RGBA8 bytes, decoding
    /// RGB to linear light; alpha passes through unencoded.
    ///
    /// # Errors
    /// Returns `TRG-CG-FRAME-SIZE` on bad dimensions or byte
    /// count.
    pub fn from_rgba8(width: u32, height: u32, bytes: &[u8]) -> CgResult<Frame> {
        let count = (width as usize) * (height as usize);
        if bytes.len() != count * 4 {
            return err(
                "TRG-CG-FRAME-SIZE",
                format!(
                    "byte count {} does not match frame dimensions {width}x{height}",
                    bytes.len()
                ),
            );
        }
        let mut pixels = Vec::with_capacity(count);
        for chunk in bytes.chunks_exact(4) {
            pixels.push([
                srgb_to_linear(f64::from(chunk[0]) / 255.0),
                srgb_to_linear(f64::from(chunk[1]) / 255.0),
                srgb_to_linear(f64::from(chunk[2]) / 255.0),
                f64::from(chunk[3]) / 255.0,
            ]);
        }
        Frame::new(width, height, pixels)
    }
}

/// The exact sRGB electro-optical transfer function (decode).
pub fn srgb_to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// The exact inverse sRGB transfer function (encode).
pub fn linear_to_srgb(v: f64) -> f64 {
    if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Rec.709 luma of a linear RGB triple.
pub fn luma(rgb: [f64; 3]) -> f64 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// Blend modes for [`Op::Blend`], all evaluated in linear
/// space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendMode {
    /// Source-over with the layer's own colour.
    Over,
    /// `base * layer`.
    Multiply,
    /// `1 - (1 - base) * (1 - layer)`.
    Screen,
    /// `base + layer`.
    Add,
}

impl BlendMode {
    /// The stable mode name, as written in the JSON format.
    pub fn name(&self) -> &'static str {
        match self {
            BlendMode::Over => "over",
            BlendMode::Multiply => "multiply",
            BlendMode::Screen => "screen",
            BlendMode::Add => "add",
        }
    }

    fn parse(text: &str) -> Option<BlendMode> {
        match text {
            "over" => Some(BlendMode::Over),
            "multiply" => Some(BlendMode::Multiply),
            "screen" => Some(BlendMode::Screen),
            "add" => Some(BlendMode::Add),
            _ => None,
        }
    }
}

/// One node's operation, with typed parameters. Every
/// variant's input-slot count is fixed; edges name the slot
/// they feed. All parameters are plain data — a graph is a
/// document, never a closure.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// Slot count 0. Pulls the named external layer as this
    /// node's output.
    Input {
        /// The external layer name.
        layer: String,
    },
    /// Slot count 2: slot 0 = base, slot 1 = layer. Composites
    /// the layer over the base in linear space:
    /// `a = layer_a * opacity`,
    /// `out_rgb = base_rgb * (1 - a) + blend(base, layer) * a`,
    /// `out_a = a + base_a * (1 - a)`, where `blend` is the
    /// mode's function (for [`BlendMode::Over`], the layer's
    /// own colour).
    Blend {
        /// The blend mode.
        mode: BlendMode,
        /// Layer opacity multiplier, `[0, 1]`.
        opacity: f64,
    },
    /// Slot count 1. Colour grade, applied in this order:
    /// exposure/offset (`rgb * exposure + offset`), saturation
    /// (mix toward Rec.709 luma by `saturation`; 1 = unchanged,
    /// 0 = grey), gamma (`max(rgb, 0)^gamma`). Alpha unchanged.
    Grade {
        /// Multiplicative exposure, `>= 0`.
        exposure: f64,
        /// Gamma exponent: the stored value IS the exponent
        /// applied. Callers wanting the photographic convention
        /// store `1.0 / gamma`.
        gamma: f64,
        /// Saturation multiplier, `>= 0`.
        saturation: f64,
        /// Additive offset per channel (same value all
        /// channels).
        offset: f64,
    },
    /// Slot count 1. Separable box blur, kernel width
    /// `2 * radius + 1`, one horizontal then one vertical
    /// pass, edge-clamped. `radius = 0` is the identity.
    Blur {
        /// Blur radius in pixels.
        radius: u32,
    },
    /// Slot count 1. Glow: a hard bright-pass
    /// (`max(rgb - threshold, 0)` per channel) blurred by
    /// [`Op::Blur`]'s rule with `radius`, scaled by
    /// `strength`, added back to the input. Alpha unchanged.
    Glow {
        /// Bright-pass threshold in linear units.
        threshold: f64,
        /// Added-back strength, `>= 0`.
        strength: f64,
        /// Bright-pass blur radius in pixels.
        radius: u32,
    },
    /// Slot count 1. Deterministic grain: per-pixel
    /// integer-hash noise in `[-0.5, 0.5) * amount`, derived
    /// from `seed` and the pixel coordinates, added to RGB.
    /// Alpha unchanged. The seed is a parameter because
    /// unseeded randomness does not exist in this surface.
    Grain {
        /// The explicit noise seed.
        seed: u64,
        /// Noise amplitude in linear units, `>= 0`.
        amount: f64,
    },
}

impl Op {
    /// The number of input slots this operation consumes.
    pub fn input_count(&self) -> usize {
        match self {
            Op::Input { .. } => 0,
            Op::Grade { .. } | Op::Blur { .. } | Op::Glow { .. } | Op::Grain { .. } => 1,
            Op::Blend { .. } => 2,
        }
    }

    /// The stable operation name, as written in the JSON
    /// format.
    pub fn kind(&self) -> &'static str {
        match self {
            Op::Input { .. } => "input",
            Op::Blend { .. } => "blend",
            Op::Grade { .. } => "grade",
            Op::Blur { .. } => "blur",
            Op::Glow { .. } => "glow",
            Op::Grain { .. } => "grain",
        }
    }
}

/// One node: a stable id plus its operation.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// The node id, unique within the graph.
    pub id: String,
    /// The node's operation.
    pub op: Op,
}

/// One edge: the output of `from` feeds input slot `input`
/// of `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    /// The source node id.
    pub from: String,
    /// The destination node id.
    pub to: String,
    /// The destination input slot.
    pub input: usize,
}

/// A validated composite graph in typed form.
#[derive(Debug, Clone, PartialEq)]
pub struct Graph {
    /// The graph's name.
    pub name: String,
    /// Nodes, in document order.
    pub nodes: Vec<Node>,
    /// Edges, in document order.
    pub edges: Vec<Edge>,
    /// The output node id.
    pub output: String,
    /// The freeze hash recorded by the document, when frozen.
    pub freeze_sha256: Option<String>,
    /// The freeze hash computed over the canonical form.
    pub computed_sha256: String,
}

/// What a successful validation established about the
/// document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompositeReport {
    /// The graph's name.
    pub name: String,
    /// Node ids, in document order.
    pub nodes: Vec<String>,
    /// How many edges the graph carries.
    pub edges: usize,
    /// The output node id.
    pub output: String,
    /// The freeze hash, when the document is frozen.
    pub freeze_sha256: Option<String>,
}

/// The canonical byte form of a composite document: the
/// canonical JSON writer over the document with its freeze
/// block removed. The freeze hash covers exactly these bytes.
pub fn canonical_bytes(doc: &Value) -> String {
    let mut stripped = doc.clone();
    if let Some(object) = stripped.as_object_mut() {
        object.remove("freeze");
    }
    to_canonical_json(&stripped)
}

/// The freeze hash of a document: lowercase hex SHA-256 of
/// its canonical bytes.
pub fn freeze_hash(doc: &Value) -> String {
    sha256_hex(canonical_bytes(doc).as_bytes())
}

/// Freezes a working document: validates it and returns the
/// document with its freeze block inserted. The input is not
/// mutated.
///
/// # Errors
/// Returns `TRG-CG-ALREADY-FROZEN` when the document already
/// carries a freeze block, plus every validation refusal.
pub fn freeze_graph(doc: &Value) -> CgResult<Value> {
    let root = doc
        .as_object()
        .ok_or_else(|| CgError::new("TRG-CG-NOT-OBJECT", "the document root is not an object"))?;
    if root.contains_key("freeze") {
        return err(
            "TRG-CG-ALREADY-FROZEN",
            "the document already carries a freeze block; edit a thawed copy",
        );
    }
    validate_document(doc)?;
    let mut frozen_doc = doc.clone();
    let hash = freeze_hash(&frozen_doc);
    let freeze = serde_json::json!({"sha256": hash});
    frozen_doc
        .as_object_mut()
        .expect("root checked above")
        .insert("freeze".to_string(), freeze);
    Ok(frozen_doc)
}

/// Validates a composite document from its bytes and returns
/// the typed model.
///
/// # Errors
/// Every refusal [`validate_document`] can give, plus the
/// byte-level refusals.
pub fn parse_graph(bytes: &[u8]) -> CgResult<Graph> {
    let doc = read_document(bytes)?;
    validate_document(&doc)
}

/// Validates a composite document from its bytes.
///
/// # Errors
/// Every refusal [`validate_document`] can give, plus the
/// byte-level refusals.
pub fn validate_graph(bytes: &[u8]) -> CgResult<CompositeReport> {
    let doc = read_document(bytes)?;
    let graph = validate_document(&doc)?;
    Ok(CompositeReport {
        name: graph.name.clone(),
        nodes: graph.nodes.iter().map(|n| n.id.clone()).collect(),
        edges: graph.edges.len(),
        output: graph.output.clone(),
        freeze_sha256: graph.freeze_sha256.clone(),
    })
}

fn read_document(bytes: &[u8]) -> CgResult<Value> {
    if bytes.len() > DOCUMENT_BYTES_MAX {
        return err(
            "TRG-CG-DOCUMENT-SIZE",
            format!(
                "document is {} bytes, over the {DOCUMENT_BYTES_MAX} byte cap",
                bytes.len()
            ),
        );
    }
    serde_json::from_slice(bytes)
        .map_err(|error| CgError::new("TRG-CG-NOT-JSON", format!("document is not JSON: {error}")))
}

fn as_object<'a>(value: &'a Value, what: &str) -> CgResult<&'a serde_json::Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| CgError::new("TRG-CG-SHAPE", format!("{what} is not an object")))
}

fn check_fields(
    object: &serde_json::Map<String, Value>,
    allowed: &[&str],
    what: &str,
) -> CgResult<()> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return err(
                "TRG-CG-UNKNOWN-FIELD",
                format!("{what} carries unknown field {key:?}"),
            );
        }
    }
    Ok(())
}

fn required_string(
    object: &serde_json::Map<String, Value>,
    field: &str,
    max_bytes: usize,
    what: &str,
) -> CgResult<String> {
    match object.get(field).and_then(Value::as_str) {
        Some(text) if !text.is_empty() && text.len() <= max_bytes => Ok(text.to_string()),
        Some(_) => err(
            "TRG-CG-SHAPE",
            format!("{what} field {field} is empty or over {max_bytes} bytes"),
        ),
        None => err(
            "TRG-CG-SHAPE",
            format!("{what} is missing string field {field}"),
        ),
    }
}

fn required_f64(object: &serde_json::Map<String, Value>, field: &str, what: &str) -> CgResult<f64> {
    match object.get(field).and_then(Value::as_f64) {
        Some(v) if v.is_finite() && v.abs() <= VALUE_MAGNITUDE_MAX => Ok(v),
        _ => err(
            "TRG-CG-PARAM",
            format!("{what} field {field} is not a finite number within the magnitude cap"),
        ),
    }
}

fn required_u64(object: &serde_json::Map<String, Value>, field: &str, what: &str) -> CgResult<u64> {
    match object.get(field).and_then(Value::as_u64) {
        Some(v) => Ok(v),
        None => err(
            "TRG-CG-PARAM",
            format!("{what} field {field} is not a non-negative integer"),
        ),
    }
}

fn parse_op(node_object: &serde_json::Map<String, Value>, what: &str) -> CgResult<Op> {
    let op_value = node_object
        .get("op")
        .ok_or_else(|| CgError::new("TRG-CG-SHAPE", format!("{what} is missing its op")))?;
    let op_object = as_object(op_value, &format!("{what} op"))?;
    let kind = required_string(op_object, "kind", ID_BYTES_MAX, &format!("{what} op"))?;
    match kind.as_str() {
        "input" => {
            check_fields(op_object, &["kind", "layer"], &format!("{what} op"))?;
            let layer = required_string(op_object, "layer", ID_BYTES_MAX, &format!("{what} op"))?;
            Ok(Op::Input { layer })
        }
        "blend" => {
            check_fields(
                op_object,
                &["kind", "mode", "opacity"],
                &format!("{what} op"),
            )?;
            let mode_text =
                required_string(op_object, "mode", ID_BYTES_MAX, &format!("{what} op"))?;
            let mode = BlendMode::parse(&mode_text).ok_or_else(|| {
                CgError::new(
                    "TRG-CG-PARAM",
                    format!("{what} blend mode {mode_text:?} is not a known mode"),
                )
            })?;
            let opacity = required_f64(op_object, "opacity", &format!("{what} op"))?;
            if !(0.0..=1.0).contains(&opacity) {
                return err(
                    "TRG-CG-PARAM",
                    format!("{what} opacity {opacity} is outside [0, 1]"),
                );
            }
            Ok(Op::Blend { mode, opacity })
        }
        "grade" => {
            check_fields(
                op_object,
                &["kind", "exposure", "gamma", "saturation", "offset"],
                &format!("{what} op"),
            )?;
            let exposure = required_f64(op_object, "exposure", &format!("{what} op"))?;
            let gamma = required_f64(op_object, "gamma", &format!("{what} op"))?;
            let saturation = required_f64(op_object, "saturation", &format!("{what} op"))?;
            let offset = required_f64(op_object, "offset", &format!("{what} op"))?;
            if exposure < 0.0 || gamma <= 0.0 || saturation < 0.0 {
                return err(
                    "TRG-CG-PARAM",
                    format!(
                        "{what} grade requires exposure >= 0, gamma > 0, saturation >= 0 (got {exposure}, {gamma}, {saturation})"
                    ),
                );
            }
            Ok(Op::Grade {
                exposure,
                gamma,
                saturation,
                offset,
            })
        }
        "blur" => {
            check_fields(op_object, &["kind", "radius"], &format!("{what} op"))?;
            let radius = required_u64(op_object, "radius", &format!("{what} op"))?;
            if radius > u64::from(BLUR_RADIUS_MAX) {
                return err(
                    "TRG-CG-PARAM",
                    format!("{what} blur radius {radius} is over the {BLUR_RADIUS_MAX} cap"),
                );
            }
            Ok(Op::Blur {
                radius: radius as u32,
            })
        }
        "glow" => {
            check_fields(
                op_object,
                &["kind", "threshold", "strength", "radius"],
                &format!("{what} op"),
            )?;
            let threshold = required_f64(op_object, "threshold", &format!("{what} op"))?;
            let strength = required_f64(op_object, "strength", &format!("{what} op"))?;
            let radius = required_u64(op_object, "radius", &format!("{what} op"))?;
            if strength < 0.0 || radius > u64::from(BLUR_RADIUS_MAX) {
                return err(
                    "TRG-CG-PARAM",
                    format!("{what} glow requires strength >= 0 and radius <= {BLUR_RADIUS_MAX}"),
                );
            }
            Ok(Op::Glow {
                threshold,
                strength,
                radius: radius as u32,
            })
        }
        "grain" => {
            check_fields(
                op_object,
                &["kind", "seed", "amount"],
                &format!("{what} op"),
            )?;
            let seed = required_u64(op_object, "seed", &format!("{what} op"))?;
            let amount = required_f64(op_object, "amount", &format!("{what} op"))?;
            if amount < 0.0 {
                return err(
                    "TRG-CG-PARAM",
                    format!("{what} grain amount {amount} is negative"),
                );
            }
            Ok(Op::Grain { seed, amount })
        }
        other => err(
            "TRG-CG-UNKNOWN-OP",
            format!("{what} op kind {other:?} is not part of torogao-composite/1"),
        ),
    }
}

/// Validates a composite document and returns the typed
/// model. Structural law: node ids are unique; every edge
/// names two declared nodes and a slot the destination
/// operation actually has; every slot of every node is fed
/// exactly once; the output names a declared node; the graph
/// is acyclic.
///
/// # Errors
/// A typed `TRG-CG-*` refusal for the first failed check, in
/// specification order.
pub fn validate_document(doc: &Value) -> CgResult<Graph> {
    let root = as_object(doc, "the document root")?;
    check_fields(
        root,
        &["format", "name", "nodes", "edges", "output", "freeze"],
        "the document root",
    )?;
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == COMPOSITE_FORMAT => {}
        Some(token) => {
            return err(
                "TRG-CG-FORMAT",
                format!("format stamp is {token:?}, expected {COMPOSITE_FORMAT}"),
            );
        }
        None => return err("TRG-CG-FORMAT", "document carries no format stamp"),
    }
    let name = required_string(root, "name", NAME_BYTES_MAX, "the document root")?;

    let node_values = root.get("nodes").and_then(Value::as_array).ok_or_else(|| {
        CgError::new(
            "TRG-CG-SHAPE",
            "the document root is missing its nodes array",
        )
    })?;
    if node_values.is_empty() || node_values.len() > NODES_MAX {
        return err(
            "TRG-CG-LIMIT",
            format!(
                "graph carries {} nodes, outside 1..={NODES_MAX}",
                node_values.len()
            ),
        );
    }
    let mut nodes: Vec<Node> = Vec::with_capacity(node_values.len());
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    for (index, node_value) in node_values.iter().enumerate() {
        let what = format!("node {index}");
        let node_object = as_object(node_value, &what)?;
        check_fields(node_object, &["id", "op"], &what)?;
        let id = required_string(node_object, "id", ID_BYTES_MAX, &what)?;
        if ids.contains_key(&id) {
            return err(
                "TRG-CG-NODE-DUP",
                format!("node id {id:?} is declared twice"),
            );
        }
        let op = parse_op(node_object, &format!("node {id:?}"))?;
        ids.insert(id.clone(), nodes.len());
        nodes.push(Node { id, op });
    }

    let edge_values = root.get("edges").and_then(Value::as_array).ok_or_else(|| {
        CgError::new(
            "TRG-CG-SHAPE",
            "the document root is missing its edges array",
        )
    })?;
    if edge_values.len() > EDGES_MAX {
        return err(
            "TRG-CG-LIMIT",
            format!(
                "graph carries {} edges, over the {EDGES_MAX} cap",
                edge_values.len()
            ),
        );
    }
    let mut edges: Vec<Edge> = Vec::with_capacity(edge_values.len());
    // slots[to_index][slot] = from_index, for completeness and
    // duplicate checks.
    let mut slots: Vec<Vec<Option<usize>>> = nodes
        .iter()
        .map(|n| vec![None; n.op.input_count()])
        .collect();
    for (index, edge_value) in edge_values.iter().enumerate() {
        let what = format!("edge {index}");
        let edge_object = as_object(edge_value, &what)?;
        check_fields(edge_object, &["from", "to", "input"], &what)?;
        let from = required_string(edge_object, "from", ID_BYTES_MAX, &what)?;
        let to = required_string(edge_object, "to", ID_BYTES_MAX, &what)?;
        let input = required_u64(edge_object, "input", &what)? as usize;
        let (Some(&from_index), Some(&to_index)) = (ids.get(&from), ids.get(&to)) else {
            return err(
                "TRG-CG-DANGLING",
                format!("{what} routes {from:?} -> {to:?}, but one of those nodes is not declared"),
            );
        };
        if input >= nodes[to_index].op.input_count() {
            return err(
                "TRG-CG-DANGLING",
                format!(
                    "{what} feeds slot {input} of node {to:?}, whose {} operation has {} slot(s)",
                    nodes[to_index].op.kind(),
                    nodes[to_index].op.input_count()
                ),
            );
        }
        if slots[to_index][input].is_some() {
            return err(
                "TRG-CG-DANGLING",
                format!("slot {input} of node {to:?} is fed by more than one edge"),
            );
        }
        slots[to_index][input] = Some(from_index);
        edges.push(Edge { from, to, input });
    }
    for (index, node) in nodes.iter().enumerate() {
        for (slot, fed) in slots[index].iter().enumerate() {
            if fed.is_none() {
                return err(
                    "TRG-CG-DANGLING",
                    format!("slot {slot} of node {:?} is fed by no edge", node.id),
                );
            }
        }
    }

    let output = required_string(root, "output", ID_BYTES_MAX, "the document root")?;
    if !ids.contains_key(&output) {
        return err(
            "TRG-CG-OUTPUT-UNKNOWN",
            format!("output names undeclared node {output:?}"),
        );
    }

    let graph = Graph {
        name,
        nodes,
        edges,
        output,
        freeze_sha256: None,
        computed_sha256: freeze_hash(doc),
    };
    // Acyclicity is part of validation, not a courtesy of the
    // evaluator: a cyclic graph refuses here, by name.
    topological_order(&graph)?;

    if let Some(freeze) = root.get("freeze") {
        let freeze_object = as_object(freeze, "the freeze block")?;
        check_fields(freeze_object, &["sha256"], "the freeze block")?;
        let recorded = required_string(freeze_object, "sha256", 64, "the freeze block")?;
        if recorded != graph.computed_sha256 {
            return err(
                "TRG-CG-FREEZE-MISMATCH",
                "the freeze block's hash does not match the document's canonical form",
            );
        }
        let mut graph = graph;
        graph.freeze_sha256 = Some(recorded);
        return Ok(graph);
    }
    Ok(graph)
}

/// The deterministic evaluation order of a graph: Kahn's
/// algorithm, ties broken by node id (BTreeMap order), so the
/// order is a function of the graph alone.
///
/// # Errors
/// Returns `TRG-CG-CYCLE` when the graph cannot be fully
/// ordered.
pub fn topological_order(graph: &Graph) -> CgResult<Vec<String>> {
    for edge in &graph.edges {
        if !graph.nodes.iter().any(|n| n.id == edge.from)
            || !graph.nodes.iter().any(|n| n.id == edge.to)
        {
            return err(
                "TRG-CG-DANGLING",
                format!(
                    "edge routes {:?} -> {:?}, but one of those nodes is not declared",
                    edge.from, edge.to
                ),
            );
        }
    }
    let mut indegree: BTreeMap<&str, usize> =
        graph.nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    let mut outgoing: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for edge in &graph.edges {
        *indegree.get_mut(edge.to.as_str()).expect("validated") += 1;
        outgoing
            .entry(edge.from.as_str())
            .or_default()
            .push(edge.to.as_str());
    }
    let mut ready: Vec<&str> = indegree
        .iter()
        .filter(|&(_, &d)| d == 0)
        .map(|(&id, _)| id)
        .collect();
    let mut order: Vec<String> = Vec::with_capacity(graph.nodes.len());
    while let Some(id) = ready.first().copied() {
        ready.remove(0);
        order.push(id.to_string());
        if let Some(targets) = outgoing.get(id) {
            for &target in targets {
                let degree = indegree.get_mut(target).expect("validated");
                *degree -= 1;
                if *degree == 0 {
                    // Keep `ready` sorted by id for determinism.
                    let pos = ready.partition_point(|&r| r < target);
                    ready.insert(pos, target);
                }
            }
        }
    }
    if order.len() != graph.nodes.len() {
        return err(
            "TRG-CG-CYCLE",
            format!(
                "the graph contains a cycle: {} of {} nodes can be ordered",
                order.len(),
                graph.nodes.len()
            ),
        );
    }
    Ok(order)
}

/// Evaluates the graph's output node over the named input
/// layers. A pure function of (graph, inputs).
///
/// # Errors
/// Returns `TRG-CG-INPUT-MISSING` when an `input` operation
/// names a layer the caller did not supply,
/// `TRG-CG-INPUT-SIZE` when two frames meeting at one
/// operation differ in dimensions, `TRG-CG-CYCLE` for a
/// cyclic graph value built by hand, and any structural
/// refusal the graph's own shape implies.
pub fn evaluate(graph: &Graph, inputs: &BTreeMap<String, Frame>) -> CgResult<Frame> {
    let order = topological_order(graph)?;
    let nodes: BTreeMap<&str, &Node> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut slots: BTreeMap<&str, Vec<Option<&str>>> = BTreeMap::new();
    for edge in &graph.edges {
        let node = nodes.get(edge.to.as_str()).ok_or_else(|| {
            CgError::new(
                "TRG-CG-DANGLING",
                format!("edge names undeclared node {:?}", edge.to),
            )
        })?;
        if edge.input >= node.op.input_count() {
            return err(
                "TRG-CG-DANGLING",
                format!(
                    "edge feeds slot {} of node {:?}, which has no such slot",
                    edge.input, edge.to
                ),
            );
        }
        let entry = slots
            .entry(edge.to.as_str())
            .or_insert_with(|| vec![None; node.op.input_count()]);
        entry[edge.input] = Some(edge.from.as_str());
    }
    let mut outputs: BTreeMap<String, Frame> = BTreeMap::new();
    for id in &order {
        let node = nodes[id.as_str()];
        let mut args: Vec<&Frame> = Vec::with_capacity(node.op.input_count());
        if node.op.input_count() > 0 {
            let node_slots = slots.get(id.as_str()).cloned().unwrap_or_default();
            for source in node_slots.iter().flatten() {
                args.push(outputs.get(*source).ok_or_else(|| {
                    CgError::new(
                        "TRG-CG-DANGLING",
                        format!(
                            "node {id:?} reads the output of {source:?}, which was not evaluated"
                        ),
                    )
                })?);
            }
            if args.len() != node.op.input_count() {
                return err(
                    "TRG-CG-DANGLING",
                    format!("node {id:?} has an unfed input slot"),
                );
            }
        }
        let frame = apply(&node.op, &args, inputs, &node.id)?;
        outputs.insert(id.clone(), frame);
    }
    outputs.remove(&graph.output).ok_or_else(|| {
        CgError::new(
            "TRG-CG-OUTPUT-UNKNOWN",
            "evaluation produced no output frame",
        )
    })
}

fn apply(
    op: &Op,
    args: &[&Frame],
    inputs: &BTreeMap<String, Frame>,
    node_id: &str,
) -> CgResult<Frame> {
    match op {
        Op::Input { layer } => inputs.get(layer).cloned().ok_or_else(|| {
            CgError::new(
                "TRG-CG-INPUT-MISSING",
                format!("node {node_id:?}: input layer {layer:?} was not supplied"),
            )
        }),
        Op::Blend { mode, opacity } => blend(args[0], args[1], *mode, *opacity),
        Op::Grade {
            exposure,
            gamma,
            saturation,
            offset,
        } => Ok(grade(args[0], *exposure, *gamma, *saturation, *offset)),
        Op::Blur { radius } => Ok(box_blur(args[0], *radius)),
        Op::Glow {
            threshold,
            strength,
            radius,
        } => Ok(glow(args[0], *threshold, *strength, *radius)),
        Op::Grain { seed, amount } => Ok(grain(args[0], *seed, *amount)),
    }
}

fn check_same_size(a: &Frame, b: &Frame, what: &str) -> CgResult<()> {
    if a.width() != b.width() || a.height() != b.height() {
        return err(
            "TRG-CG-INPUT-SIZE",
            format!(
                "{what}: frame sizes {}x{} and {}x{} differ",
                a.width(),
                a.height(),
                b.width(),
                b.height()
            ),
        );
    }
    Ok(())
}

fn blend(base: &Frame, layer: &Frame, mode: BlendMode, opacity: f64) -> CgResult<Frame> {
    check_same_size(base, layer, "blend")?;
    let mut out = Vec::with_capacity(base.pixels().len());
    for (b, l) in base.pixels().iter().zip(layer.pixels()) {
        let a = l[3] * opacity;
        let mut px = [0.0f64; 4];
        for c in 0..3 {
            let blended = match mode {
                BlendMode::Over => l[c],
                BlendMode::Multiply => b[c] * l[c],
                BlendMode::Screen => 1.0 - (1.0 - b[c]) * (1.0 - l[c]),
                BlendMode::Add => b[c] + l[c],
            };
            px[c] = b[c] * (1.0 - a) + blended * a;
        }
        px[3] = a + b[3] * (1.0 - a);
        out.push(px);
    }
    Frame::new(base.width(), base.height(), out)
}

fn grade(frame: &Frame, exposure: f64, gamma: f64, saturation: f64, offset: f64) -> Frame {
    let mut out = Vec::with_capacity(frame.pixels().len());
    for px in frame.pixels() {
        let mut rgb = [
            px[0] * exposure + offset,
            px[1] * exposure + offset,
            px[2] * exposure + offset,
        ];
        let grey = luma(rgb);
        for c in &mut rgb {
            *c = grey + (*c - grey) * saturation;
            *c = c.max(0.0).powf(gamma);
        }
        out.push([rgb[0], rgb[1], rgb[2], px[3]]);
    }
    Frame::new(frame.width(), frame.height(), out).expect("grade preserves frame dimensions")
}

/// The one box-blur implementation; [`Op::Glow`] reuses it so
/// "blurred" means the same thing everywhere in this surface.
pub fn box_blur(frame: &Frame, radius: u32) -> Frame {
    if radius == 0 {
        return frame.clone();
    }
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let r = radius as usize;
    let kernel = (2 * r + 1) as f64;
    let mut horizontal = vec![[0.0f64; 4]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f64; 4];
            for k in 0..=(2 * r) {
                let sx = (x + k).saturating_sub(r).min(w - 1);
                let px = frame.pixel(sx as u32, y as u32);
                for c in 0..4 {
                    acc[c] += px[c];
                }
            }
            for c in 0..4 {
                horizontal[y * w + x][c] = acc[c] / kernel;
            }
        }
    }
    let mut out = vec![[0.0f64; 4]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f64; 4];
            for k in 0..=(2 * r) {
                let sy = (y + k).saturating_sub(r).min(h - 1);
                let px = horizontal[sy * w + x];
                for c in 0..4 {
                    acc[c] += px[c];
                }
            }
            for c in 0..4 {
                out[y * w + x][c] = acc[c] / kernel;
            }
        }
    }
    Frame::new(frame.width(), frame.height(), out).expect("blur preserves frame dimensions")
}

fn glow(frame: &Frame, threshold: f64, strength: f64, radius: u32) -> Frame {
    let bright_pixels: Vec<[f64; 4]> = frame
        .pixels()
        .iter()
        .map(|px| {
            [
                (px[0] - threshold).max(0.0),
                (px[1] - threshold).max(0.0),
                (px[2] - threshold).max(0.0),
                px[3],
            ]
        })
        .collect();
    let bright = Frame::new(frame.width(), frame.height(), bright_pixels)
        .expect("bright-pass preserves frame dimensions");
    let blurred = box_blur(&bright, radius);
    let mut out = Vec::with_capacity(frame.pixels().len());
    for (px, b) in frame.pixels().iter().zip(blurred.pixels()) {
        out.push([
            px[0] + b[0] * strength,
            px[1] + b[1] * strength,
            px[2] + b[2] * strength,
            px[3],
        ]);
    }
    Frame::new(frame.width(), frame.height(), out).expect("glow preserves frame dimensions")
}

fn grain(frame: &Frame, seed: u64, amount: f64) -> Frame {
    let (w, h) = (frame.width(), frame.height());
    let mut out = Vec::with_capacity(frame.pixels().len());
    for y in 0..h {
        for x in 0..w {
            let px = frame.pixel(x, y);
            let noise = hash_noise(seed, x, y);
            out.push([
                px[0] + noise * amount,
                px[1] + noise * amount,
                px[2] + noise * amount,
                px[3],
            ]);
        }
    }
    Frame::new(w, h, out).expect("grain preserves frame dimensions")
}

/// SplitMix64-style integer finalizer over `(seed, x, y)`,
/// mapped to `[-0.5, 0.5)`. Integer arithmetic only —
/// identical on every platform by construction.
fn hash_noise(seed: u64, x: u32, y: u32) -> f64 {
    let mut z = seed
        .wrapping_add(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(u64::from(x) << 32)
        .wrapping_add(u64::from(y));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let unit = ((z >> 40) as f64) / ((1u64 << 24) as f64);
    unit - 0.5
}

/// Renders the graph as a human-legible sheet: every node,
/// its operation and parameters, every edge, and the output —
/// the hand surface's reading of the same model the code
/// surface evaluates. No parameter exists in one surface
/// that is hidden in the other.
pub fn graph_sheet(graph: &Graph) -> String {
    use crate::jsonfmt::fmt_f64;
    let mut out = String::new();
    out.push_str(&format!("composite graph {}\n", graph.name));
    out.push_str(&format!("format {COMPOSITE_FORMAT}\n"));
    out.push_str(&format!("output {}\n", graph.output));
    for node in &graph.nodes {
        let params = match &node.op {
            Op::Input { layer } => format!("layer {layer}"),
            Op::Blend { mode, opacity } => {
                format!("mode {} opacity {}", mode.name(), fmt_f64(*opacity))
            }
            Op::Grade {
                exposure,
                gamma,
                saturation,
                offset,
            } => format!(
                "exposure {} gamma {} saturation {} offset {}",
                fmt_f64(*exposure),
                fmt_f64(*gamma),
                fmt_f64(*saturation),
                fmt_f64(*offset)
            ),
            Op::Blur { radius } => format!("radius {radius}"),
            Op::Glow {
                threshold,
                strength,
                radius,
            } => format!(
                "threshold {} strength {} radius {radius}",
                fmt_f64(*threshold),
                fmt_f64(*strength)
            ),
            Op::Grain { seed, amount } => {
                format!("seed {seed} amount {}", fmt_f64(*amount))
            }
        };
        out.push_str(&format!("node {} {} {}\n", node.id, node.op.kind(), params));
    }
    for edge in &graph.edges {
        out.push_str(&format!(
            "edge {} -> {} slot {}\n",
            edge.from, edge.to, edge.input
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The gap case of record, as a graph: a background plate
    /// and a character frame blended over, a glow plate added
    /// on top, then a grade and a grain finish.
    fn gap_graph() -> Value {
        json!({
            "format": COMPOSITE_FORMAT,
            "name": "gap-case",
            "nodes": [
                {"id": "bg_in", "op": {"kind": "input", "layer": "bg"}},
                {"id": "fg_in", "op": {"kind": "input", "layer": "fg"}},
                {"id": "glow_in", "op": {"kind": "input", "layer": "glow"}},
                {"id": "over_fg", "op": {"kind": "blend", "mode": "over", "opacity": 1.0}},
                {"id": "add_glow", "op": {"kind": "blend", "mode": "add", "opacity": 1.0}},
                {"id": "finish", "op": {"kind": "grade", "exposure": 1.0, "gamma": 1.0, "saturation": 1.0, "offset": 0.0}},
                {"id": "grain_finish", "op": {"kind": "grain", "seed": 7, "amount": 0.0}}
            ],
            "edges": [
                {"from": "bg_in", "to": "over_fg", "input": 0},
                {"from": "fg_in", "to": "over_fg", "input": 1},
                {"from": "over_fg", "to": "add_glow", "input": 0},
                {"from": "glow_in", "to": "add_glow", "input": 1},
                {"from": "add_glow", "to": "finish", "input": 0},
                {"from": "finish", "to": "grain_finish", "input": 0}
            ],
            "output": "grain_finish"
        })
    }

    fn gap_inputs() -> BTreeMap<String, Frame> {
        let mut inputs = BTreeMap::new();
        inputs.insert(
            "bg".to_string(),
            Frame::filled(2, 1, [0.25, 0.5, 0.75, 1.0]).expect("bg frame"),
        );
        inputs.insert(
            "fg".to_string(),
            Frame::filled(2, 1, [1.0, 0.0, 0.0, 0.5]).expect("fg frame"),
        );
        inputs.insert(
            "glow".to_string(),
            Frame::filled(2, 1, [0.1, 0.2, 0.3, 1.0]).expect("glow frame"),
        );
        inputs
    }

    #[test]
    fn gap_case_matches_hand_computed_output() {
        let graph = validate_document(&gap_graph()).expect("valid graph");
        let out = evaluate(&graph, &gap_inputs()).expect("evaluates");
        // Hand computation, per pixel (both pixels identical):
        // over: a = 0.5 * 1.0 = 0.5;
        //   rgb = bg * 0.5 + fg * 0.5 = [0.625, 0.25, 0.375],
        //   a_out = 0.5 + 1.0 * 0.5 = 1.0.
        // add: a = 1.0 * 1.0 = 1.0;
        //   rgb = base * 0 + (base + glow) * 1
        //       = [0.725, 0.45, 0.675], a_out = 1.0.
        // grade (identity params) and grain (amount 0) are
        // exact identities.
        for px in out.pixels() {
            assert!((px[0] - 0.725).abs() < 1e-12, "r: {px:?}");
            assert!((px[1] - 0.45).abs() < 1e-12, "g: {px:?}");
            assert!((px[2] - 0.675).abs() < 1e-12, "b: {px:?}");
            assert!((px[3] - 1.0).abs() < 1e-12, "a: {px:?}");
        }
    }

    #[test]
    fn twin_run_is_byte_identical() {
        let graph = validate_document(&gap_graph()).expect("valid graph");
        let first = evaluate(&graph, &gap_inputs()).expect("first run");
        let second = evaluate(&graph, &gap_inputs()).expect("second run");
        assert_eq!(first.to_rgba8(), second.to_rgba8());
        assert_eq!(first.hash(), second.hash());
        let frozen_a = freeze_graph(&gap_graph()).expect("freezes");
        let frozen_b = freeze_graph(&gap_graph()).expect("freezes again");
        assert_eq!(canonical_bytes(&frozen_a), canonical_bytes(&frozen_b));
        assert_eq!(freeze_hash(&frozen_a), freeze_hash(&frozen_b));
        // A reparsed frozen document evaluates bit-identically.
        let bytes = serde_json::to_vec(&frozen_a).expect("serializes");
        let reparsed = parse_graph(&bytes).expect("reparses");
        let third = evaluate(&reparsed, &gap_inputs()).expect("third run");
        assert_eq!(first.pixels(), third.pixels());
    }

    #[test]
    fn planted_param_change_moves_exactly_the_affected_value() {
        let graph = validate_document(&gap_graph()).expect("valid graph");
        let base = evaluate(&graph, &gap_inputs()).expect("base run");
        // Change only the glow plate's red channel: the output
        // red channel moves by exactly that delta (add blend at
        // full opacity, identity grade, zero grain); green and
        // blue are bit-identical.
        let mut inputs = gap_inputs();
        inputs.insert(
            "glow".to_string(),
            Frame::filled(2, 1, [0.3, 0.2, 0.3, 1.0]).expect("glow frame"),
        );
        let moved = evaluate(&graph, &inputs).expect("moved run");
        for (b, m) in base.pixels().iter().zip(moved.pixels()) {
            assert!(
                (m[0] - b[0] - 0.2).abs() < 1e-12,
                "red delta: {b:?} -> {m:?}"
            );
            assert_eq!(m[1], b[1]);
            assert_eq!(m[2], b[2]);
            assert_eq!(m[3], b[3]);
        }
    }

    #[test]
    fn planted_node_removal_changes_output() {
        // Remove the add_glow node: the output is the finish
        // node's output over the plain over-blend.
        let mut doc = gap_graph();
        let root = doc.as_object_mut().expect("object");
        root.insert("output".to_string(), json!("finish"));
        let nodes = root
            .get_mut("nodes")
            .and_then(Value::as_array_mut)
            .expect("nodes array");
        nodes.retain(|n| n.get("id").and_then(Value::as_str) != Some("add_glow"));
        nodes.retain(|n| n.get("id").and_then(Value::as_str) != Some("grain_finish"));
        let edges = root
            .get_mut("edges")
            .and_then(Value::as_array_mut)
            .expect("edges array");
        edges.retain(|e| {
            e.get("to").and_then(Value::as_str) != Some("add_glow")
                && e.get("from").and_then(Value::as_str) != Some("add_glow")
                && e.get("to").and_then(Value::as_str) != Some("grain_finish")
        });
        edges.push(json!({"from": "over_fg", "to": "finish", "input": 0}));
        let graph = validate_document(&doc).expect("valid reduced graph");
        let out = evaluate(&graph, &gap_inputs()).expect("evaluates");
        // The over-blend alone: [0.625, 0.25, 0.375, 1.0].
        assert!((out.pixels()[0][0] - 0.625).abs() < 1e-12);
        let full = evaluate(
            &validate_document(&gap_graph()).expect("valid graph"),
            &gap_inputs(),
        )
        .expect("full run");
        assert_ne!(out.pixels(), full.pixels());
    }

    #[test]
    fn cycle_refuses_by_name() {
        let doc = json!({
            "format": COMPOSITE_FORMAT,
            "name": "cyclic",
            "nodes": [
                {"id": "a", "op": {"kind": "blur", "radius": 1}},
                {"id": "b", "op": {"kind": "blur", "radius": 1}}
            ],
            "edges": [
                {"from": "b", "to": "a", "input": 0},
                {"from": "a", "to": "b", "input": 0}
            ],
            "output": "a"
        });
        assert_eq!(
            validate_document(&doc).expect_err("cyclic").code(),
            "TRG-CG-CYCLE"
        );
    }

    #[test]
    fn dangling_edge_refuses_by_name() {
        let mut doc = gap_graph();
        doc.as_object_mut()
            .expect("object")
            .get_mut("edges")
            .and_then(Value::as_array_mut)
            .expect("edges")
            .push(json!({"from": "bg_in", "to": "ghost", "input": 0}));
        assert_eq!(
            validate_document(&doc).expect_err("dangling").code(),
            "TRG-CG-DANGLING"
        );
    }

    #[test]
    fn unfed_slot_refuses_by_name() {
        let mut doc = gap_graph();
        let edges = doc
            .as_object_mut()
            .expect("object")
            .get_mut("edges")
            .and_then(Value::as_array_mut)
            .expect("edges");
        edges.retain(|e| {
            e.get("to").and_then(Value::as_str) != Some("add_glow")
                || e.get("input").and_then(Value::as_u64) != Some(1)
        });
        assert_eq!(
            validate_document(&doc).expect_err("unfed").code(),
            "TRG-CG-DANGLING"
        );
    }

    #[test]
    fn unknown_op_refuses_by_name() {
        let mut doc = gap_graph();
        doc.as_object_mut()
            .expect("object")
            .get_mut("nodes")
            .and_then(Value::as_array_mut)
            .expect("nodes")[5] = json!({"id": "finish", "op": {"kind": "posterize", "levels": 4}});
        assert_eq!(
            validate_document(&doc).expect_err("unknown op").code(),
            "TRG-CG-UNKNOWN-OP"
        );
    }

    #[test]
    fn duplicate_node_refuses_by_name() {
        let mut doc = gap_graph();
        doc.as_object_mut()
            .expect("object")
            .get_mut("nodes")
            .and_then(Value::as_array_mut)
            .expect("nodes")
            .push(json!({"id": "bg_in", "op": {"kind": "input", "layer": "bg"}}));
        assert_eq!(
            validate_document(&doc).expect_err("duplicate").code(),
            "TRG-CG-NODE-DUP"
        );
    }

    #[test]
    fn unknown_output_refuses_by_name() {
        let mut doc = gap_graph();
        doc.as_object_mut()
            .expect("object")
            .insert("output".to_string(), json!("nope"));
        assert_eq!(
            validate_document(&doc).expect_err("output").code(),
            "TRG-CG-OUTPUT-UNKNOWN"
        );
    }

    #[test]
    fn bad_param_refuses_by_name() {
        let mut doc = gap_graph();
        doc.as_object_mut()
            .expect("object")
            .get_mut("nodes")
            .and_then(Value::as_array_mut)
            .expect("nodes")[3] =
            json!({"id": "over_fg", "op": {"kind": "blend", "mode": "over", "opacity": 1.5}});
        assert_eq!(
            validate_document(&doc).expect_err("param").code(),
            "TRG-CG-PARAM"
        );
    }

    #[test]
    fn freeze_refusals_by_name() {
        let frozen = freeze_graph(&gap_graph()).expect("freezes");
        assert_eq!(
            freeze_graph(&frozen).expect_err("refreeze").code(),
            "TRG-CG-ALREADY-FROZEN"
        );
        let mut tampered = frozen.clone();
        tampered
            .as_object_mut()
            .expect("object")
            .insert("name".to_string(), json!("tampered"));
        let bytes = serde_json::to_vec(&tampered).expect("serializes");
        assert_eq!(
            parse_graph(&bytes).expect_err("tampered").code(),
            "TRG-CG-FREEZE-MISMATCH"
        );
    }

    #[test]
    fn missing_input_layer_refuses_by_name() {
        let graph = validate_document(&gap_graph()).expect("valid graph");
        let mut inputs = gap_inputs();
        inputs.remove("glow");
        assert_eq!(
            evaluate(&graph, &inputs).expect_err("missing").code(),
            "TRG-CG-INPUT-MISSING"
        );
    }

    #[test]
    fn size_mismatch_refuses_by_name() {
        let graph = validate_document(&gap_graph()).expect("valid graph");
        let mut inputs = gap_inputs();
        inputs.insert(
            "fg".to_string(),
            Frame::filled(1, 1, [1.0, 0.0, 0.0, 0.5]).expect("fg frame"),
        );
        assert_eq!(
            evaluate(&graph, &inputs).expect_err("size").code(),
            "TRG-CG-INPUT-SIZE"
        );
    }

    #[test]
    fn blur_and_glow_and_grain_are_deterministic_and_move_pixels() {
        let doc = json!({
            "format": COMPOSITE_FORMAT,
            "name": "ops",
            "nodes": [
                {"id": "src", "op": {"kind": "input", "layer": "src"}},
                {"id": "soft", "op": {"kind": "blur", "radius": 1}},
                {"id": "lit", "op": {"kind": "glow", "threshold": 0.5, "strength": 1.0, "radius": 1}},
                {"id": "dust", "op": {"kind": "grain", "seed": 42, "amount": 0.1}}
            ],
            "edges": [
                {"from": "src", "to": "soft", "input": 0},
                {"from": "soft", "to": "lit", "input": 0},
                {"from": "lit", "to": "dust", "input": 0}
            ],
            "output": "dust"
        });
        let graph = validate_document(&doc).expect("valid graph");
        let mut pixels = vec![[0.0, 0.0, 0.0, 1.0]; 9];
        pixels[4] = [1.0, 1.0, 1.0, 1.0];
        let mut inputs = BTreeMap::new();
        inputs.insert(
            "src".to_string(),
            Frame::new(3, 3, pixels).expect("src frame"),
        );
        let first = evaluate(&graph, &inputs).expect("first run");
        let second = evaluate(&graph, &inputs).expect("second run");
        assert_eq!(first.to_rgba8(), second.to_rgba8());
        // The centre's energy spread to its neighbours: a
        // corner pixel is no longer black.
        assert!(
            first.pixel(0, 0)[0] > 0.0,
            "corner lit: {:?}",
            first.pixel(0, 0)
        );
        // Grain with a fixed seed differs from zero grain.
        let mut no_grain = doc.clone();
        no_grain
            .as_object_mut()
            .expect("object")
            .get_mut("nodes")
            .and_then(Value::as_array_mut)
            .expect("nodes")[3] =
            json!({"id": "dust", "op": {"kind": "grain", "seed": 42, "amount": 0.0}});
        let plain =
            evaluate(&validate_document(&no_grain).expect("valid"), &inputs).expect("plain run");
        assert_ne!(first.pixels(), plain.pixels());
    }

    #[test]
    fn blend_modes_match_definitions() {
        let one = |mode: &str| {
            let doc = json!({
                "format": COMPOSITE_FORMAT,
                "name": "mode",
                "nodes": [
                    {"id": "a", "op": {"kind": "input", "layer": "a"}},
                    {"id": "b", "op": {"kind": "input", "layer": "b"}},
                    {"id": "m", "op": {"kind": "blend", "mode": mode, "opacity": 1.0}}
                ],
                "edges": [
                    {"from": "a", "to": "m", "input": 0},
                    {"from": "b", "to": "m", "input": 1}
                ],
                "output": "m"
            });
            let graph = validate_document(&doc).expect("valid graph");
            let mut inputs = BTreeMap::new();
            inputs.insert(
                "a".to_string(),
                Frame::filled(1, 1, [0.5, 0.5, 0.5, 1.0]).expect("a"),
            );
            inputs.insert(
                "b".to_string(),
                Frame::filled(1, 1, [0.5, 0.25, 1.0, 1.0]).expect("b"),
            );
            evaluate(&graph, &inputs).expect("evaluates").pixels()[0]
        };
        // At full layer alpha and opacity 1, out = blend fn.
        assert_eq!(one("multiply"), [0.25, 0.125, 0.5, 1.0]);
        let screened = one("screen");
        assert!((screened[0] - 0.75).abs() < 1e-12);
        assert!((screened[1] - 0.625).abs() < 1e-12);
        assert_eq!(one("add"), [1.0, 0.75, 1.5, 1.0]);
        assert_eq!(one("over"), [0.5, 0.25, 1.0, 1.0]);
    }

    #[test]
    fn sheet_names_every_node_and_the_output() {
        let graph = validate_document(&gap_graph()).expect("valid graph");
        let sheet = graph_sheet(&graph);
        for needle in ["gap-case", "over_fg", "grain_finish", "output grain_finish"] {
            assert!(sheet.contains(needle), "sheet missing {needle}: {sheet}");
        }
        let report =
            validate_graph(&serde_json::to_vec(&gap_graph()).expect("bytes")).expect("report");
        assert_eq!(report.nodes.len(), 7);
        assert_eq!(report.edges, 6);
        assert_eq!(report.output, "grain_finish");
    }
}
