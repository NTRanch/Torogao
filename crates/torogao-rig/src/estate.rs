//! estate-rig/1: the estate-owned 2D rig format, folded natively
//! from the iki `.iki` v1 contract (zeikar/iki, MIT) under the
//! Owner's 2026-12-28 ruling ("adopt into torogao/ lumen/ ardor/
//! meister and any other mcp that makes sense").
//!
//! One JSON document: parameters on the Cubism-standard ids,
//! flat parts composited back-to-front by `order`, triangle
//! meshes with per-vertex UVs, 1D/2D warp keyforms, matrix and
//! warp deformers, clipping, parameter-keyed occlusion, spring
//! and chain physics, and named expressions / motion / loop
//! clips. The validator is fail-fast: one path-qualified error
//! at a time (e.g. `parts[3].mesh.indices[12] ...`), in the
//! upstream validator's spirit.
//!
//! This module is format + validation + serialisation only.
//! Pixel measurement / auto-rigging lives in
//! [`crate::estate_rigger`]; the deterministic CPU driven
//! render lives in [`crate::estate_render`]. That render serves
//! the gates and the MCP rig surface; it is not a replacement
//! for torogao's production renderers.
//!
//! No image-generation leg lives here or anywhere in this
//! fold-in: drawn parts route to wai txt2img / sumus C1
//! `layersplit/1`, whose output shape (role-named PNG layers)
//! is exactly the rigger's input contract.

#![allow(clippy::too_many_arguments)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The estate format marker, versioned as the estate's own
/// (iki is 0.x and still settling; its versioning is not
/// tracked).
pub const FORMAT_MARKER: &str = "estate-rig/1";
/// The only format version this build reads and writes.
pub const FORMAT_VERSION: u32 = 1;
/// Longest label a `generator` field may hold.
pub const GENERATOR_LABEL_MAX: usize = 128;

/// Standard parameter ids (iki's `StandardParameter` set,
/// read firsthand from `packages/format/src/parameters.ts`;
/// the Cubism-standard vocabulary `estate-faceparams/1`
/// already emits). Left/Right name the CHARACTER's side.
pub mod param {
    /// Mouth open amount (0 closed .. 1 open).
    pub const MOUTH_OPEN_Y: &str = "ParamMouthOpenY";
    /// Mouth form / smile (-1 .. 1).
    pub const MOUTH_FORM: &str = "ParamMouthForm";
    /// Left eye open (0 closed .. 1 open).
    pub const EYE_L_OPEN: &str = "ParamEyeLOpen";
    /// Right eye open (0 closed .. 1 open).
    pub const EYE_R_OPEN: &str = "ParamEyeROpen";
    /// Eyeball gaze, horizontal (-1 .. 1).
    pub const EYEBALL_X: &str = "ParamEyeBallX";
    /// Eyeball gaze, vertical (-1 .. 1).
    pub const EYEBALL_Y: &str = "ParamEyeBallY";
    /// Head angle, horizontal degrees.
    pub const ANGLE_X: &str = "ParamAngleX";
    /// Head angle, vertical degrees.
    pub const ANGLE_Y: &str = "ParamAngleY";
    /// Head tilt / roll degrees.
    pub const ANGLE_Z: &str = "ParamAngleZ";
    /// Body turn, degrees.
    pub const BODY_ANGLE_X: &str = "ParamBodyAngleX";
    /// Body lean, degrees.
    pub const BODY_ANGLE_Y: &str = "ParamBodyAngleY";
    /// Body tilt, degrees.
    pub const BODY_ANGLE_Z: &str = "ParamBodyAngleZ";
    /// Idle breath (0 .. 1).
    pub const BREATH: &str = "ParamBreath";
    /// Ambient sway (-1 .. 1), procedural.
    pub const AMBIENT_SWAY: &str = "ParamAmbientSway";
    /// Left brow vertical raise/lower (-1 .. 1).
    pub const BROW_L_Y: &str = "ParamBrowLY";
    /// Right brow vertical raise/lower (-1 .. 1).
    pub const BROW_R_Y: &str = "ParamBrowRY";
    /// Cheek blush strength (0 .. 1).
    pub const CHEEK: &str = "ParamCheek";
    /// Front hair sway (physics output).
    pub const HAIR_SWAY_X: &str = "ParamHairSwayX";
    /// Front hair sway behind a head tilt (physics output).
    pub const HAIR_SWAY_Z: &str = "ParamHairSwayZ";
    /// Side locks' curl (physics output).
    pub const HAIR_SIDE_WAVE: &str = "ParamHairSideWave";
    /// Left shoulder, degrees.
    pub const ARM_L: &str = "ParamArmL";
    /// Right shoulder, degrees.
    pub const ARM_R: &str = "ParamArmR";
}

/// The loop a model starts on; `motions` may not name it.
pub const DEFAULT_LOOP: &str = "Idle";
/// Seconds an absent fade stands for.
pub const DEFAULT_FADE_SECONDS: f64 = 0.4;

/// What generated a model; written once, kept through
/// load/save. Labels are `name@version`-shaped, at most
/// [`GENERATOR_LABEL_MAX`] chars, non-blank, no controls.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Generator {
    /// The tool that generated the model.
    pub tool: String,
    /// The auto-rigger that built the rig, when it says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rigger: Option<String>,
    /// The plugin that drove the tool, when it said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
}

/// Logical model-space canvas the parts are laid out in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    /// Canvas width in model-space units (> 0).
    pub width: f64,
    /// Canvas height in model-space units (> 0).
    pub height: f64,
}

/// A controllable knob on the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    /// Stable id used by bindings, warps and clips.
    pub id: String,
    /// Human-readable label for editors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Range minimum.
    pub min: f64,
    /// Range maximum.
    pub max: f64,
    /// Resting value the runtime starts from.
    pub default: f64,
}

/// One atlas page; v1 accepts `data:image/` URIs only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Texture {
    /// The embedded texture source (a `data:image/` URI).
    pub source: String,
}

/// A sub-rectangle of a texture atlas in normalised UV
/// space (0..1), top-left origin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UvRect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Extent right.
    pub width: f64,
    /// Extent down.
    pub height: f64,
}

/// A triangle mesh in part-local ±0.5 unit space; UVs are
/// atlas-normalised 0..1, top-left origin, no flip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mesh {
    /// Flat `[x0,y0, ...]` vertex positions.
    pub vertices: Vec<f64>,
    /// Flat `[u0,v0, ...]`, parallel to `vertices`.
    pub uvs: Vec<f64>,
    /// Triangle list of vertex indices.
    pub indices: Vec<u32>,
}

/// One authored pose within a 1D warp: per-vertex deltas
/// added to the rest mesh at the keyform's parameter value
/// (the parameter's OWN range, not normalised).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyform {
    /// The parameter value this pose is authored at.
    pub value: f64,
    /// Flat per-vertex deltas, same length/order as the
    /// target's rest positions.
    pub offsets: Vec<f64>,
}

/// Per-vertex (or per-grid-point) warp driven by one
/// parameter. Runtime: clamp to first/last keyform value,
/// lerp between neighbours.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Warp {
    /// Id of the driving parameter.
    pub parameter: String,
    /// Non-empty keyforms, strictly ascending by `value`.
    pub keyforms: Vec<Keyform>,
}

/// One cell of a 2D warp lattice: per-point deltas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyform2d {
    /// Flat per-point deltas.
    pub offsets: Vec<f64>,
}

/// A warp keyed on TWO parameters. Cell (i,j) sits at
/// index `j*values_x.len() + i`; both value lists are
/// strictly ascending, length >= 2; the two parameters
/// differ.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Warp2d {
    /// X-axis driving parameter id.
    pub parameter: String,
    /// Y-axis driving parameter id.
    #[serde(rename = "parameterY")]
    pub parameter_y: String,
    /// Strictly ascending X values (length >= 2).
    #[serde(rename = "valuesX")]
    pub values_x: Vec<f64>,
    /// Strictly ascending Y values (length >= 2).
    #[serde(rename = "valuesY")]
    pub values_y: Vec<f64>,
    /// Row-major cells, `values_x.len() * values_y.len()`.
    #[serde(rename = "keyforms2d")]
    pub keyforms2d: Vec<Keyform2d>,
}

/// A part's base transform in model space (origin at
/// canvas centre, +y up), before bindings apply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// Centre x.
    pub x: f64,
    /// Centre y.
    pub y: f64,
    /// Degrees, counter-clockwise positive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<f64>,
    /// Horizontal scale (default 1).
    #[serde(default, rename = "scaleX", skip_serializing_if = "Option::is_none")]
    pub scale_x: Option<f64>,
    /// Vertical scale (default 1).
    #[serde(default, rename = "scaleY", skip_serializing_if = "Option::is_none")]
    pub scale_y: Option<f64>,
    /// 0..1, default 1. Absent on deformer transforms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
}

/// Linear mapping from one parameter onto a transform
/// channel: the value is normalised 0..1 across its
/// [min,max], mapped to [from,to]; summed onto the base
/// transform for translate/rotate/scale, multiplied for
/// opacity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    /// Id of the parameter this binding listens to.
    pub parameter: String,
    /// One of translateX/translateY/rotate/scaleX/scaleY/
    /// opacity.
    pub channel: String,
    /// Output at normalised 0.
    pub from: f64,
    /// Output at normalised 1.
    pub to: f64,
}

/// A part's texture reference: atlas page + UV rect (the
/// rect drives implicit-quad parts; mesh parts carry
/// per-vertex UVs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PartTexture {
    /// Index into the model's `textures`.
    pub index: usize,
    /// The part's rectangle in the page.
    pub uv: UvRect,
}

/// Clipping: this part renders only inside the union of
/// the mask parts' alpha coverage. Masks are flat (no
/// nesting) and still render in their own order slot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// Ids of mask parts (each carries a mesh, unclipped).
    pub masks: Vec<String>,
}

/// One stop of an [`Occlusion`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OcclusionStop {
    /// Parameter value (inside its range).
    pub value: f64,
    /// 0..1 hide amount at this value.
    pub amount: f64,
}

/// How far a part is hidden behind other parts, keyed on
/// one parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Occlusion {
    /// Ids of covering parts (mesh parts, neither clipped
    /// nor occluded).
    pub by: Vec<String>,
    /// Id of the keying parameter (never a physics output).
    pub parameter: String,
    /// Non-empty stops, strictly ascending by value.
    pub stops: Vec<OcclusionStop>,
}

/// One drawable piece of the character.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// Stable part id.
    pub id: String,
    /// RGBA tint, each channel 0..1 (multiplier when
    /// textured).
    pub color: [f64; 4],
    /// Width in model-space units.
    pub width: f64,
    /// Height in model-space units.
    pub height: f64,
    /// Base transform.
    pub transform: Transform,
    /// Paint order; lower draws first (further back).
    pub order: i64,
    /// Parameter bindings onto the transform.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<Binding>,
    /// Atlas reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<PartTexture>,
    /// Id of the deformer this part hangs from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deformer: Option<String>,
    /// Triangle mesh (replaces the implicit unit quad).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<Mesh>,
    /// 1D per-vertex warps (require `mesh`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warps: Vec<Warp>,
    /// The part's 2D warp (requires `mesh`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp2d: Option<Warp2d>,
    /// Further 2D warps (require `mesh`).
    #[serde(default, rename = "warps2d", skip_serializing_if = "Vec::is_empty")]
    pub warps2d: Vec<Warp2d>,
    /// Clipping masks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<Clip>,
    /// Parameter-keyed occlusion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion: Option<Occlusion>,
}

/// A 2D control-point grid in MODEL space. `cols`/`rows`
/// are CELL counts; there are `(cols+1)*(rows+1)` points.
/// The REST grid must be a regular axis-aligned lattice:
/// column 0 smallest x, x strictly increasing; row 0
/// largest y (top), y strictly decreasing; nonzero cells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WarpGrid {
    /// Cell columns (>= 1).
    pub cols: u32,
    /// Cell rows (>= 1).
    pub rows: u32,
    /// Flat `[x0,y0, ...]` control points, model space.
    pub points: Vec<f64>,
}

/// A deformer node: a matrix deformer (rigid, pivot +
/// matrix channels only) or a warp deformer (a control
/// grid bent by `warps` XOR `warp2d`). One struct, shaped
/// and checked by the validator per `kind`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deformer {
    /// `"matrix"` (or absent) or `"warp"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Stable deformer id.
    pub id: String,
    /// Parent deformer id; omit for a root. A warp's
    /// parent is a matrix deformer or absent — never
    /// another warp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Pivot in model space (matrix deformers only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pivot: Option<Pivot>,
    /// Base transform (matrix deformers only, no opacity).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Transform>,
    /// Bindings (matrix deformers only, no opacity
    /// channel).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<Binding>,
    /// Control grid (warp deformers only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<WarpGrid>,
    /// 1D grid warps (warp deformers only; XOR `warp2d`,
    /// no repeated parameter).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warps: Vec<Warp>,
    /// 2D grid warp (warp deformers only; XOR `warps`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp2d: Option<Warp2d>,
}

/// A point in model space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pivot {
    /// X.
    pub x: f64,
    /// Y.
    pub y: f64,
}

/// One driver of a physics rig: its parameter's value,
/// signed-normalised around its engine-effective default,
/// times `weight`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhysicsInput {
    /// Driving parameter id.
    pub parameter: String,
    /// Share weight.
    pub weight: f64,
    /// `follow` (default) or `lag`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

/// A physics rig's driven parameter and scale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhysicsOutput {
    /// Driven parameter id.
    pub parameter: String,
    /// Output scale.
    pub scale: f64,
}

/// A 1D spring-mass-damper secondary-motion rig. Carries
/// `input` XOR `inputs`. Constants are seconds-based.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Physics {
    /// Stable rig id.
    pub id: String,
    /// The one driver; absent when `inputs` is present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<PhysicsInput>,
    /// Several drivers; absent when `input` is present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Vec<PhysicsInput>>,
    /// Driven parameter.
    pub output: PhysicsOutput,
    /// Spring mass (> 0).
    pub mass: f64,
    /// Spring stiffness (> 0).
    pub stiffness: f64,
    /// Damping coefficient (>= 0).
    pub damping: f64,
}

/// World gravity for a physics chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gravity {
    /// Downward direction in degrees (-90 = straight down
    /// in +y-up space).
    pub angle: f64,
    /// Strength (>= 0).
    pub strength: f64,
}

/// One segment of a physics chain, root to tip. Its
/// output parameter receives the angular displacement
/// from rest, in DEGREES.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhysicsChainSegment {
    /// Driven parameter.
    pub output: PhysicsOutput,
    /// Authored local rest angle in degrees (gravity sum
    /// only).
    #[serde(default, rename = "restAngle", skip_serializing_if = "Option::is_none")]
    pub rest_angle: Option<f64>,
    /// Segment mass (> 0).
    pub mass: f64,
    /// Spring stiffness (>= 0).
    pub stiffness: f64,
    /// Damping coefficient (>= 0).
    pub damping: f64,
}

/// A multi-segment angular-pendulum chain rig, anchored
/// on a matrix deformer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhysicsChain {
    /// Stable chain id.
    pub id: String,
    /// Id of the anchoring MATRIX deformer.
    #[serde(rename = "anchorDeformer")]
    pub anchor_deformer: String,
    /// World gravity.
    pub gravity: Gravity,
    /// Segments, root to tip, non-empty.
    pub segments: Vec<PhysicsChainSegment>,
}

/// One parameter an expression drives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExpressionParameter {
    /// A declared parameter id, at most once per
    /// expression.
    pub parameter: String,
    /// Finite value, inside the parameter's range.
    pub value: f64,
    /// `add` (default) / `multiply` / `overwrite`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<String>,
}

/// A named, held parameter pose a host plays by id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Expression {
    /// Non-empty id, unique across expressions.
    pub id: String,
    /// Non-blank description (the semantic layer a host's
    /// picker chooses by).
    pub description: String,
    /// Fade-in seconds (>= 0); absent means
    /// [`DEFAULT_FADE_SECONDS`].
    #[serde(default, rename = "fadeIn", skip_serializing_if = "Option::is_none")]
    pub fade_in: Option<f64>,
    /// Fade-out seconds (>= 0); absent means
    /// [`DEFAULT_FADE_SECONDS`].
    #[serde(default, rename = "fadeOut", skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<f64>,
    /// Non-empty driven parameters.
    pub parameters: Vec<ExpressionParameter>,
}

/// One animated parameter of a motion clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionCurve {
    /// A declared parameter id, at most once per clip.
    pub parameter: String,
    /// `[t, value]` pairs: t strictly increasing inside
    /// [0, duration], value inside the parameter's range.
    pub keys: Vec<[f64; 2]>,
    /// `smooth` (default) or `linear`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpolation: Option<String>,
}

/// One clip in a motion or loop group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionClip {
    /// Non-blank description.
    pub description: String,
    /// Duration in seconds (> 0).
    pub duration: f64,
    /// Fade-in seconds; absent means
    /// [`DEFAULT_FADE_SECONDS`] (capped at half the
    /// duration for one-shot clips).
    #[serde(default, rename = "fadeIn", skip_serializing_if = "Option::is_none")]
    pub fade_in: Option<f64>,
    /// Fade-out seconds; same defaulting as `fade_in`.
    #[serde(default, rename = "fadeOut", skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<f64>,
    /// Non-empty curves.
    pub curves: Vec<MotionCurve>,
}

/// A complete estate-rig/1 model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EstateModel {
    /// Format marker: always [`FORMAT_MARKER`].
    pub format: String,
    /// Format version: always [`FORMAT_VERSION`].
    pub version: u32,
    /// Model name (non-blank).
    pub name: String,
    /// Provenance block, written once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<Generator>,
    /// Logical canvas.
    pub canvas: Canvas,
    /// Declared parameters.
    pub parameters: Vec<Parameter>,
    /// Atlas pages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<Texture>,
    /// Drawable parts (composited by `order`).
    pub parts: Vec<Part>,
    /// Deformer hierarchy (children may precede parents;
    /// resolves by id).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deformers: Vec<Deformer>,
    /// 1D spring rigs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub physics: Vec<Physics>,
    /// Angular chain rigs.
    #[serde(
        default,
        rename = "physicsChains",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub physics_chains: Vec<PhysicsChain>,
    /// Named expressions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expressions: Vec<Expression>,
    /// One-shot motion groups by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub motions: BTreeMap<String, Vec<MotionClip>>,
    /// Looping clip groups by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub loops: BTreeMap<String, Vec<MotionClip>>,
}

impl EstateModel {
    /// Finds a declared parameter by id.
    pub fn parameter(&self, id: &str) -> Option<&Parameter> {
        self.parameters.iter().find(|p| p.id == id)
    }
    /// Finds a part by id.
    pub fn part(&self, id: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.id == id)
    }
    /// Finds a deformer by id.
    pub fn deformer(&self, id: &str) -> Option<&Deformer> {
        self.deformers.iter().find(|d| d.id == id)
    }
    /// Every parameter id any physics rig or chain writes.
    pub fn physics_outputs(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for rig in &self.physics {
            out.push(rig.output.parameter.as_str());
        }
        for chain in &self.physics_chains {
            for seg in &chain.segments {
                out.push(seg.output.parameter.as_str());
            }
        }
        out
    }
    /// Serialises after validating: the writer never emits
    /// a model its own validator would refuse.
    pub fn write(&self) -> Result<String, String> {
        validate(self)?;
        serde_json::to_string(self).map_err(|e| format!("write: {e}"))
    }
    /// Parses and validates a model document. Parse
    /// failures and validation failures are both named
    /// refusals, never panics.
    pub fn parse(text: &str) -> Result<EstateModel, String> {
        let model: EstateModel =
            serde_json::from_str(text).map_err(|e| format!("model: malformed JSON: {e}"))?;
        validate(&model)?;
        Ok(model)
    }
}

// ---------------------------------------------------------------------
// Validator: fail-fast, ONE path-qualified error at a time.
// ---------------------------------------------------------------------

fn bad(path: &str, msg: &str) -> String {
    format!("{path}: {msg}")
}

fn finite(path: &str, v: f64) -> Result<(), String> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(bad(path, "must be finite"))
    }
}

fn check_label(path: &str, v: &str) -> Result<(), String> {
    if v.trim().is_empty() {
        return Err(bad(path, "must not be blank"));
    }
    if v.chars().count() > GENERATOR_LABEL_MAX {
        return Err(bad(path, "exceeds 128 characters"));
    }
    if v.chars().any(char::is_control) {
        return Err(bad(path, "contains a control character"));
    }
    Ok(())
}

const CHANNELS: [&str; 6] = [
    "translateX",
    "translateY",
    "rotate",
    "scaleX",
    "scaleY",
    "opacity",
];

fn check_binding(
    model: &EstateModel,
    path: &str,
    b: &Binding,
    matrix_only: bool,
) -> Result<(), String> {
    let Some(p) = model.parameter(&b.parameter) else {
        return Err(bad(
            &format!("{path}.parameter"),
            &format!("undeclared parameter '{}'", b.parameter),
        ));
    };
    let _ = p;
    if !CHANNELS.contains(&b.channel.as_str()) {
        return Err(bad(
            &format!("{path}.channel"),
            &format!("unknown channel '{}'", b.channel),
        ));
    }
    if matrix_only && b.channel == "opacity" {
        return Err(bad(
            &format!("{path}.channel"),
            "opacity is not a matrix channel",
        ));
    }
    finite(&format!("{path}.from"), b.from)?;
    finite(&format!("{path}.to"), b.to)?;
    Ok(())
}

fn check_warp_values(
    model: &EstateModel,
    path: &str,
    parameter: &str,
    keyforms: &[Keyform],
    target_len: usize,
) -> Result<(), String> {
    let Some(p) = model.parameter(parameter) else {
        return Err(bad(
            &format!("{path}.parameter"),
            &format!("undeclared parameter '{parameter}'"),
        ));
    };
    if keyforms.is_empty() {
        return Err(bad(&format!("{path}.keyforms"), "must not be empty"));
    }
    let mut prev: Option<f64> = None;
    for (k, kf) in keyforms.iter().enumerate() {
        let kp = format!("{path}.keyforms[{k}]");
        finite(&format!("{kp}.value"), kf.value)?;
        if kf.value < p.min || kf.value > p.max {
            return Err(bad(
                &format!("{kp}.value"),
                &format!(
                    "value {} is out of range for parameter '{}' [{}, {}]",
                    kf.value, p.id, p.min, p.max
                ),
            ));
        }
        if let Some(prev) = prev {
            if kf.value <= prev {
                return Err(bad(
                    &format!("{kp}.value"),
                    "keyform values must be strictly ascending",
                ));
            }
        }
        prev = Some(kf.value);
        if kf.offsets.len() != target_len {
            return Err(bad(
                &format!("{kp}.offsets"),
                &format!(
                    "length {} does not match target length {target_len}",
                    kf.offsets.len()
                ),
            ));
        }
        for (j, o) in kf.offsets.iter().enumerate() {
            finite(&format!("{kp}.offsets[{j}]"), *o)?;
        }
    }
    Ok(())
}

fn check_warp2d(
    model: &EstateModel,
    path: &str,
    w: &Warp2d,
    target_len: usize,
) -> Result<(), String> {
    if w.parameter == w.parameter_y {
        return Err(bad(path, "parameter and parameterY must differ"));
    }
    for (axis, id, values) in [
        ("parameter", &w.parameter, &w.values_x),
        ("parameterY", &w.parameter_y, &w.values_y),
    ] {
        let Some(p) = model.parameter(id) else {
            return Err(bad(
                &format!("{path}.{axis}"),
                &format!("undeclared parameter '{id}'"),
            ));
        };
        if values.len() < 2 {
            return Err(bad(path, "value lists must have length >= 2"));
        }
        let mut prev: Option<f64> = None;
        for v in values {
            finite(path, *v)?;
            if *v < p.min || *v > p.max {
                return Err(bad(
                    path,
                    &format!(
                        "value {v} is out of range for parameter '{}' [{}, {}]",
                        p.id, p.min, p.max
                    ),
                ));
            }
            if let Some(prev) = prev {
                if *v <= prev {
                    return Err(bad(path, "value lists must be strictly ascending"));
                }
            }
            prev = Some(*v);
        }
    }
    let want = w.values_x.len() * w.values_y.len();
    if w.keyforms2d.len() != want {
        return Err(bad(
            &format!("{path}.keyforms2d"),
            &format!(
                "length {} != valuesX.len * valuesY.len ({want})",
                w.keyforms2d.len()
            ),
        ));
    }
    for (k, kf) in w.keyforms2d.iter().enumerate() {
        if kf.offsets.len() != target_len {
            return Err(bad(
                &format!("{path}.keyforms2d[{k}].offsets"),
                &format!(
                    "length {} does not match target length {target_len}",
                    kf.offsets.len()
                ),
            ));
        }
        for (j, o) in kf.offsets.iter().enumerate() {
            finite(&format!("{path}.keyforms2d[{k}].offsets[{j}]"), *o)?;
        }
    }
    Ok(())
}

/// Validates a model against every estate-rig/1 invariant.
/// Fail-fast: returns the FIRST error, path-qualified.
pub fn validate(model: &EstateModel) -> Result<(), String> {
    if model.format != FORMAT_MARKER {
        return Err(bad(
            "format",
            &format!("expected \"{FORMAT_MARKER}\", got \"{}\"", model.format),
        ));
    }
    if model.version != FORMAT_VERSION {
        return Err(bad(
            "version",
            &format!("expected {FORMAT_VERSION}, got {}", model.version),
        ));
    }
    if model.name.trim().is_empty() {
        return Err(bad("name", "must not be blank"));
    }
    if let Some(g) = &model.generator {
        check_label("generator.tool", &g.tool)?;
        if let Some(r) = &g.rigger {
            check_label("generator.rigger", r)?;
        }
        if let Some(p) = &g.plugin {
            check_label("generator.plugin", p)?;
        }
    }
    finite("canvas.width", model.canvas.width)?;
    finite("canvas.height", model.canvas.height)?;
    if model.canvas.width <= 0.0 || model.canvas.height <= 0.0 {
        return Err(bad("canvas", "width and height must be > 0"));
    }
    // Parameters: unique ids, sane ranges.
    for (i, p) in model.parameters.iter().enumerate() {
        let path = format!("parameters[{i}]");
        if p.id.is_empty() {
            return Err(bad(&format!("{path}.id"), "must not be empty"));
        }
        if model.parameters[..i].iter().any(|q| q.id == p.id) {
            return Err(bad(
                &format!("{path}.id"),
                &format!("duplicate parameter id '{}'", p.id),
            ));
        }
        finite(&format!("{path}.min"), p.min)?;
        finite(&format!("{path}.max"), p.max)?;
        finite(&format!("{path}.default"), p.default)?;
        if p.min > p.max {
            return Err(bad(&path, "min must be <= max"));
        }
    }
    // Textures: data URIs only.
    for (i, t) in model.textures.iter().enumerate() {
        if !t.source.starts_with("data:image/") {
            return Err(bad(
                &format!("textures[{i}].source"),
                "v1 accepts data:image/ URIs only",
            ));
        }
    }
    let outputs = model.physics_outputs();
    // Deformers first: parts reference them.
    for (i, d) in model.deformers.iter().enumerate() {
        let path = format!("deformers[{i}]");
        if d.id.is_empty() {
            return Err(bad(&format!("{path}.id"), "must not be empty"));
        }
        if model.deformers[..i].iter().any(|q| q.id == d.id) {
            return Err(bad(
                &format!("{path}.id"),
                &format!("duplicate deformer id '{}'", d.id),
            ));
        }
        let kind = d.kind.as_deref().unwrap_or("matrix");
        if kind != "matrix" && kind != "warp" {
            return Err(bad(
                &format!("{path}.kind"),
                &format!("unknown deformer kind '{kind}'"),
            ));
        }
        if let Some(parent) = &d.parent {
            let Some(pd) = model.deformer(parent) else {
                return Err(bad(
                    &format!("{path}.parent"),
                    &format!("undeclared deformer '{parent}'"),
                ));
            };
            if kind == "warp" && pd.kind.as_deref().unwrap_or("matrix") == "warp" {
                return Err(bad(
                    &format!("{path}.parent"),
                    "a warp deformer's parent must be a matrix deformer, never another warp (warp-under-warp)",
                ));
            }
        }
        if kind == "matrix" {
            let Some(pivot) = &d.pivot else {
                return Err(bad(
                    &format!("{path}.pivot"),
                    "matrix deformer requires a pivot",
                ));
            };
            finite(&format!("{path}.pivot.x"), pivot.x)?;
            finite(&format!("{path}.pivot.y"), pivot.y)?;
            if d.grid.is_some() || !d.warps.is_empty() || d.warp2d.is_some() {
                return Err(bad(&path, "matrix deformer must not carry a grid or warps"));
            }
            if let Some(t) = &d.transform {
                if t.opacity.is_some() {
                    return Err(bad(
                        &format!("{path}.transform.opacity"),
                        "a matrix transform has no opacity",
                    ));
                }
                finite(&format!("{path}.transform.x"), t.x)?;
                finite(&format!("{path}.transform.y"), t.y)?;
            }
            for (j, b) in d.bindings.iter().enumerate() {
                check_binding(model, &format!("{path}.bindings[{j}]"), b, true)?;
            }
            // A matrix deformer under a warp: pivot inside
            // the warp's rest grid.
            if let Some(parent) = &d.parent {
                if let Some(pd) = model.deformer(parent) {
                    if pd.kind.as_deref() == Some("warp") {
                        if let Some(grid) = &pd.grid {
                            let (mut lo_x, mut hi_x) = (f64::INFINITY, f64::NEG_INFINITY);
                            let (mut lo_y, mut hi_y) = (f64::INFINITY, f64::NEG_INFINITY);
                            for n in 0..grid.points.len() / 2 {
                                lo_x = lo_x.min(grid.points[2 * n]);
                                hi_x = hi_x.max(grid.points[2 * n]);
                                lo_y = lo_y.min(grid.points[2 * n + 1]);
                                hi_y = hi_y.max(grid.points[2 * n + 1]);
                            }
                            if pivot.x < lo_x || pivot.x > hi_x || pivot.y < lo_y || pivot.y > hi_y
                            {
                                return Err(bad(
                                    &format!("{path}.pivot"),
                                    "pivot of a matrix deformer under a warp must lie inside the warp's rest grid",
                                ));
                            }
                        }
                    }
                }
            }
        } else {
            // warp
            if d.pivot.is_some() || d.transform.is_some() || !d.bindings.is_empty() {
                return Err(bad(
                    &path,
                    "warp deformer must not carry pivot/transform/bindings",
                ));
            }
            let Some(grid) = &d.grid else {
                return Err(bad(
                    &format!("{path}.grid"),
                    "warp deformer requires a grid",
                ));
            };
            let gp = format!("{path}.grid");
            if grid.cols < 1 || grid.rows < 1 {
                return Err(bad(&gp, "cols and rows must be >= 1"));
            }
            let want = ((grid.cols + 1) * (grid.rows + 1) * 2) as usize;
            if grid.points.len() != want {
                return Err(bad(
                    &format!("{gp}.points"),
                    &format!(
                        "length {} != (cols+1)*(rows+1)*2 ({want})",
                        grid.points.len()
                    ),
                ));
            }
            for (j, v) in grid.points.iter().enumerate() {
                finite(&format!("{gp}.points[{j}]"), *v)?;
            }
            // Rest lattice: x depends only on column and
            // strictly increases; y depends only on row and
            // strictly decreases (row 0 is the TOP row).
            let stride = (grid.cols + 1) as usize;
            for r in 0..=grid.rows as usize {
                for c in 0..=grid.cols as usize {
                    let x = grid.points[2 * (r * stride + c)];
                    let y = grid.points[2 * (r * stride + c) + 1];
                    if x != grid.points[2 * c] {
                        return Err(bad(
                            &format!("{gp}.points"),
                            "rest grid is not a regular lattice: x varies by row",
                        ));
                    }
                    if y != grid.points[2 * (r * stride) + 1] {
                        return Err(bad(
                            &format!("{gp}.points"),
                            "rest grid is not a regular lattice: y varies by column",
                        ));
                    }
                    if c > 0 && x <= grid.points[2 * (r * stride + c - 1)] {
                        return Err(bad(
                            &format!("{gp}.points"),
                            "rest grid x must strictly increase with column",
                        ));
                    }
                    if r > 0 && y >= grid.points[2 * ((r - 1) * stride + c) + 1] {
                        return Err(bad(
                            &format!("{gp}.points"),
                            "rest grid row 0 must be the largest y (top): y must strictly decrease with row — a bottom-row-first grid is refused",
                        ));
                    }
                }
            }
            if !d.warps.is_empty() && d.warp2d.is_some() {
                return Err(bad(
                    &path,
                    "a warp deformer carries warps XOR warp2d, never both",
                ));
            }
            let mut seen: Vec<&str> = Vec::new();
            for (j, w) in d.warps.iter().enumerate() {
                if seen.contains(&w.parameter.as_str()) {
                    return Err(bad(
                        &format!("{path}.warps[{j}].parameter"),
                        &format!(
                            "repeated parameter '{}' in one deformer's warps",
                            w.parameter
                        ),
                    ));
                }
                seen.push(w.parameter.as_str());
                check_warp_values(
                    model,
                    &format!("{path}.warps[{j}]"),
                    &w.parameter,
                    &w.keyforms,
                    grid.points.len(),
                )?;
            }
            if let Some(w) = &d.warp2d {
                check_warp2d(model, &format!("{path}.warp2d"), w, grid.points.len())?;
            }
        }
    }
    // Deformer parent cycles.
    for (i, d) in model.deformers.iter().enumerate() {
        let mut cur = d;
        for _ in 0..model.deformers.len() {
            match &cur.parent {
                None => break,
                Some(p) => {
                    cur = model.deformer(p).expect("parent checked above");
                }
            }
        }
        if cur.parent.is_some() {
            return Err(bad(
                &format!("deformers[{i}].parent"),
                "deformer parent chain is cyclic",
            ));
        }
    }
    // Parts.
    for (i, part) in model.parts.iter().enumerate() {
        let path = format!("parts[{i}]");
        if part.id.is_empty() {
            return Err(bad(&format!("{path}.id"), "must not be empty"));
        }
        if model.parts[..i].iter().any(|q| q.id == part.id) {
            return Err(bad(
                &format!("{path}.id"),
                &format!("duplicate part id '{}'", part.id),
            ));
        }
        for (j, c) in part.color.iter().enumerate() {
            finite(&format!("{path}.color[{j}]"), *c)?;
            if *c < 0.0 || *c > 1.0 {
                return Err(bad(
                    &format!("{path}.color[{j}]"),
                    "channel must be in 0..1",
                ));
            }
        }
        finite(&format!("{path}.width"), part.width)?;
        finite(&format!("{path}.height"), part.height)?;
        if part.width <= 0.0 || part.height <= 0.0 {
            return Err(bad(&path, "width and height must be > 0"));
        }
        let t = &part.transform;
        finite(&format!("{path}.transform.x"), t.x)?;
        finite(&format!("{path}.transform.y"), t.y)?;
        if let Some(o) = t.opacity {
            finite(&format!("{path}.transform.opacity"), o)?;
            if !(0.0..=1.0).contains(&o) {
                return Err(bad(&format!("{path}.transform.opacity"), "must be in 0..1"));
            }
        }
        for (j, b) in part.bindings.iter().enumerate() {
            check_binding(model, &format!("{path}.bindings[{j}]"), b, false)?;
        }
        if let Some(tex) = &part.texture {
            if tex.index >= model.textures.len() {
                return Err(bad(
                    &format!("{path}.texture.index"),
                    &format!(
                        "index {} out of range ({} textures)",
                        tex.index,
                        model.textures.len()
                    ),
                ));
            }
            let uv = &tex.uv;
            for (n, v) in [
                ("x", uv.x),
                ("y", uv.y),
                ("width", uv.width),
                ("height", uv.height),
            ] {
                finite(&format!("{path}.texture.uv.{n}"), v)?;
            }
            if uv.width <= 0.0
                || uv.height <= 0.0
                || uv.x < 0.0
                || uv.y < 0.0
                || uv.x + uv.width > 1.0 + 1e-9
                || uv.y + uv.height > 1.0 + 1e-9
            {
                return Err(bad(
                    &format!("{path}.texture.uv"),
                    "uv rect must lie inside 0..1 with positive size",
                ));
            }
        }
        if let Some(df) = &part.deformer {
            let Some(d) = model.deformer(df) else {
                return Err(bad(
                    &format!("{path}.deformer"),
                    &format!("undeclared deformer '{df}'"),
                ));
            };
            if d.kind.as_deref() == Some("warp") && part.mesh.is_none() {
                return Err(bad(&path, "a part under a warp deformer must carry a mesh"));
            }
        }
        let mesh_len = match &part.mesh {
            None => {
                if !part.warps.is_empty() || part.warp2d.is_some() || !part.warps2d.is_empty() {
                    return Err(bad(&path, "warps require a mesh"));
                }
                0
            }
            Some(mesh) => {
                let mp = format!("{path}.mesh");
                if mesh.vertices.len() < 6 || mesh.vertices.len() % 2 != 0 {
                    return Err(bad(
                        &format!("{mp}.vertices"),
                        "must hold at least 3 vertices (flat pairs)",
                    ));
                }
                if mesh.uvs.len() != mesh.vertices.len() {
                    return Err(bad(&format!("{mp}.uvs"), "length must match vertices"));
                }
                for (j, v) in mesh.vertices.iter().enumerate() {
                    finite(&format!("{mp}.vertices[{j}]"), *v)?;
                }
                for (j, v) in mesh.uvs.iter().enumerate() {
                    finite(&format!("{mp}.uvs[{j}]"), *v)?;
                    if *v < 0.0 || *v > 1.0 {
                        return Err(bad(&format!("{mp}.uvs[{j}]"), "uv must be in 0..1"));
                    }
                }
                if mesh.indices.len() % 3 != 0 {
                    return Err(bad(
                        &format!("{mp}.indices"),
                        "length must be a multiple of 3",
                    ));
                }
                let nv = (mesh.vertices.len() / 2) as u32;
                for (j, ix) in mesh.indices.iter().enumerate() {
                    if *ix >= nv {
                        return Err(bad(
                            &format!("{mp}.indices[{j}]"),
                            &format!("index {ix} out of range ({nv} vertices)"),
                        ));
                    }
                }
                mesh.vertices.len()
            }
        };
        for (j, w) in part.warps.iter().enumerate() {
            check_warp_values(
                model,
                &format!("{path}.warps[{j}]"),
                &w.parameter,
                &w.keyforms,
                mesh_len,
            )?;
        }
        if let Some(w) = &part.warp2d {
            check_warp2d(model, &format!("{path}.warp2d"), w, mesh_len)?;
        }
        for (j, w) in part.warps2d.iter().enumerate() {
            check_warp2d(model, &format!("{path}.warps2d[{j}]"), w, mesh_len)?;
        }
        if part.clip.is_some() && part.occlusion.is_some() {
            return Err(bad(&path, "a part is not both clipped and occluded"));
        }
        if let Some(clip) = &part.clip {
            if clip.masks.is_empty() {
                return Err(bad(&format!("{path}.clip.masks"), "must not be empty"));
            }
            for (j, m) in clip.masks.iter().enumerate() {
                let mp = format!("{path}.clip.masks[{j}]");
                let Some(mask) = model.part(m) else {
                    return Err(bad(&mp, &format!("undeclared part '{m}'")));
                };
                if mask.mesh.is_none() {
                    return Err(bad(&mp, &format!("clip mask '{m}' carries no mesh")));
                }
                if mask.clip.is_some() {
                    return Err(bad(
                        &mp,
                        &format!("clip mask '{m}' is itself clipped (masks are flat, no nesting)"),
                    ));
                }
                if mask.occlusion.is_some() {
                    return Err(bad(&mp, &format!("clip mask '{m}' is occluded")));
                }
            }
        }
        if let Some(occ) = &part.occlusion {
            if occ.by.is_empty() {
                return Err(bad(&format!("{path}.occlusion.by"), "must not be empty"));
            }
            for (j, b) in occ.by.iter().enumerate() {
                let bp = format!("{path}.occlusion.by[{j}]");
                let Some(other) = model.part(b) else {
                    return Err(bad(&bp, &format!("undeclared part '{b}'")));
                };
                if other.mesh.is_none() {
                    return Err(bad(&bp, &format!("occluder '{b}' carries no mesh")));
                }
                if other.clip.is_some() || other.occlusion.is_some() {
                    return Err(bad(
                        &bp,
                        &format!("occluder '{b}' must be neither clipped nor occluded"),
                    ));
                }
            }
            let Some(p) = model.parameter(&occ.parameter) else {
                return Err(bad(
                    &format!("{path}.occlusion.parameter"),
                    &format!("undeclared parameter '{}'", occ.parameter),
                ));
            };
            if outputs.contains(&occ.parameter.as_str()) {
                return Err(bad(
                    &format!("{path}.occlusion.parameter"),
                    "occlusion parameter must not be a physics output",
                ));
            }
            if occ.stops.is_empty() {
                return Err(bad(&format!("{path}.occlusion.stops"), "must not be empty"));
            }
            let mut prev: Option<f64> = None;
            for (j, s) in occ.stops.iter().enumerate() {
                let sp = format!("{path}.occlusion.stops[{j}]");
                finite(&format!("{sp}.value"), s.value)?;
                if s.value < p.min || s.value > p.max {
                    return Err(bad(
                        &format!("{sp}.value"),
                        "stop value is out of the parameter's range",
                    ));
                }
                if let Some(prev) = prev {
                    if s.value <= prev {
                        return Err(bad(
                            &format!("{sp}.value"),
                            "stops must be strictly ascending by value",
                        ));
                    }
                }
                prev = Some(s.value);
                finite(&format!("{sp}.amount"), s.amount)?;
                if !(0.0..=1.0).contains(&s.amount) {
                    return Err(bad(&format!("{sp}.amount"), "amount must be in 0..1"));
                }
            }
        }
    }
    // Physics.
    for (i, rig) in model.physics.iter().enumerate() {
        let path = format!("physics[{i}]");
        if rig.id.is_empty() {
            return Err(bad(&format!("{path}.id"), "must not be empty"));
        }
        if model.physics[..i].iter().any(|q| q.id == rig.id) {
            return Err(bad(
                &format!("{path}.id"),
                &format!("duplicate physics id '{}'", rig.id),
            ));
        }
        let inputs: &[PhysicsInput] = match (&rig.input, &rig.inputs) {
            (Some(_), Some(_)) => {
                return Err(bad(
                    &path,
                    "a physics rig carries input XOR inputs, never both",
                ));
            }
            (None, None) => {
                return Err(bad(&path, "a physics rig requires input or inputs"));
            }
            (Some(one), None) => std::slice::from_ref(one),
            (None, Some(many)) => {
                if many.is_empty() {
                    return Err(bad(&format!("{path}.inputs"), "must not be empty"));
                }
                many
            }
        };
        if model.parameter(&rig.output.parameter).is_none() {
            return Err(bad(
                &format!("{path}.output.parameter"),
                &format!("undeclared parameter '{}'", rig.output.parameter),
            ));
        }
        finite(&format!("{path}.output.scale"), rig.output.scale)?;
        let mut seen: Vec<&str> = Vec::new();
        for (j, inp) in inputs.iter().enumerate() {
            let ip = format!("{path}.inputs[{j}]");
            if model.parameter(&inp.parameter).is_none() {
                return Err(bad(
                    &format!("{ip}.parameter"),
                    &format!("undeclared parameter '{}'", inp.parameter),
                ));
            }
            if inp.parameter == rig.output.parameter {
                return Err(bad(
                    &format!("{ip}.parameter"),
                    "physics input parameter must not equal its output parameter",
                ));
            }
            if seen.contains(&inp.parameter.as_str()) {
                return Err(bad(
                    &format!("{ip}.parameter"),
                    "repeated input parameter in one rig",
                ));
            }
            seen.push(inp.parameter.as_str());
            finite(&format!("{ip}.weight"), inp.weight)?;
            if let Some(mode) = &inp.mode {
                if mode != "follow" && mode != "lag" {
                    return Err(bad(
                        &format!("{ip}.mode"),
                        &format!("unknown mode '{mode}'"),
                    ));
                }
            }
        }
        finite(&format!("{path}.mass"), rig.mass)?;
        finite(&format!("{path}.stiffness"), rig.stiffness)?;
        finite(&format!("{path}.damping"), rig.damping)?;
        if rig.mass <= 0.0 {
            return Err(bad(&format!("{path}.mass"), "mass must be > 0"));
        }
        if rig.stiffness <= 0.0 {
            return Err(bad(&format!("{path}.stiffness"), "stiffness must be > 0"));
        }
        if rig.damping < 0.0 {
            return Err(bad(&format!("{path}.damping"), "damping must be >= 0"));
        }
    }
    // Physics chains.
    for (i, chain) in model.physics_chains.iter().enumerate() {
        let path = format!("physicsChains[{i}]");
        if chain.id.is_empty() {
            return Err(bad(&format!("{path}.id"), "must not be empty"));
        }
        if model.physics_chains[..i].iter().any(|q| q.id == chain.id) {
            return Err(bad(
                &format!("{path}.id"),
                &format!("duplicate physics chain id '{}'", chain.id),
            ));
        }
        let Some(anchor) = model.deformer(&chain.anchor_deformer) else {
            return Err(bad(
                &format!("{path}.anchorDeformer"),
                &format!("undeclared deformer '{}'", chain.anchor_deformer),
            ));
        };
        if anchor.kind.as_deref().unwrap_or("matrix") != "matrix" {
            return Err(bad(
                &format!("{path}.anchorDeformer"),
                "chain anchor must be a matrix deformer",
            ));
        }
        finite(&format!("{path}.gravity.angle"), chain.gravity.angle)?;
        finite(&format!("{path}.gravity.strength"), chain.gravity.strength)?;
        if chain.gravity.strength < 0.0 {
            return Err(bad(
                &format!("{path}.gravity.strength"),
                "strength must be >= 0",
            ));
        }
        if chain.segments.is_empty() {
            return Err(bad(&format!("{path}.segments"), "must not be empty"));
        }
        for (j, seg) in chain.segments.iter().enumerate() {
            let sp = format!("{path}.segments[{j}]");
            if model.parameter(&seg.output.parameter).is_none() {
                return Err(bad(
                    &format!("{sp}.output.parameter"),
                    &format!("undeclared parameter '{}'", seg.output.parameter),
                ));
            }
            finite(&format!("{sp}.output.scale"), seg.output.scale)?;
            if let Some(r) = seg.rest_angle {
                finite(&format!("{sp}.restAngle"), r)?;
            }
            finite(&format!("{sp}.mass"), seg.mass)?;
            finite(&format!("{sp}.stiffness"), seg.stiffness)?;
            finite(&format!("{sp}.damping"), seg.damping)?;
            if seg.mass <= 0.0 {
                return Err(bad(&format!("{sp}.mass"), "mass must be > 0"));
            }
            if seg.stiffness < 0.0 {
                return Err(bad(&format!("{sp}.stiffness"), "stiffness must be >= 0"));
            }
            if seg.damping < 0.0 {
                return Err(bad(&format!("{sp}.damping"), "damping must be >= 0"));
            }
        }
    }
    // Expressions.
    for (i, e) in model.expressions.iter().enumerate() {
        let path = format!("expressions[{i}]");
        if e.id.is_empty() {
            return Err(bad(&format!("{path}.id"), "must not be empty"));
        }
        if model.expressions[..i].iter().any(|q| q.id == e.id) {
            return Err(bad(
                &format!("{path}.id"),
                &format!("duplicate expression id '{}'", e.id),
            ));
        }
        if e.description.trim().is_empty() {
            return Err(bad(&format!("{path}.description"), "must not be blank"));
        }
        for (n, f) in [("fadeIn", e.fade_in), ("fadeOut", e.fade_out)] {
            if let Some(f) = f {
                finite(&format!("{path}.{n}"), f)?;
                if f < 0.0 {
                    return Err(bad(&format!("{path}.{n}"), "fade must be >= 0"));
                }
            }
        }
        if e.parameters.is_empty() {
            return Err(bad(&format!("{path}.parameters"), "must not be empty"));
        }
        let mut seen: Vec<&str> = Vec::new();
        for (j, ep) in e.parameters.iter().enumerate() {
            let ep_path = format!("{path}.parameters[{j}]");
            let Some(p) = model.parameter(&ep.parameter) else {
                return Err(bad(
                    &format!("{ep_path}.parameter"),
                    &format!("undeclared parameter '{}'", ep.parameter),
                ));
            };
            if seen.contains(&ep.parameter.as_str()) {
                return Err(bad(
                    &format!("{ep_path}.parameter"),
                    "parameter at most once per expression",
                ));
            }
            seen.push(ep.parameter.as_str());
            finite(&format!("{ep_path}.value"), ep.value)?;
            if ep.value < p.min || ep.value > p.max {
                return Err(bad(
                    &format!("{ep_path}.value"),
                    &format!(
                        "value {} is out of range for parameter '{}' [{}, {}]",
                        ep.value, p.id, p.min, p.max
                    ),
                ));
            }
            if let Some(blend) = &ep.blend {
                if !["add", "multiply", "overwrite"].contains(&blend.as_str()) {
                    return Err(bad(
                        &format!("{ep_path}.blend"),
                        &format!("unknown blend '{blend}'"),
                    ));
                }
            }
        }
    }
    // Motions and loops.
    check_clip_groups(model, &model.motions, "motions", false)?;
    check_clip_groups(model, &model.loops, "loops", true)?;
    Ok(())
}

fn check_clip_groups(
    model: &EstateModel,
    groups: &BTreeMap<String, Vec<MotionClip>>,
    root: &str,
    is_loop: bool,
) -> Result<(), String> {
    for (group, clips) in groups {
        let gp = format!("{root}.{group}");
        if group.is_empty() {
            return Err(bad(root, "group names must not be empty"));
        }
        if !is_loop && group == DEFAULT_LOOP {
            return Err(bad(
                &gp,
                "motions may not name the default loop (it belongs in loops)",
            ));
        }
        if clips.is_empty() {
            return Err(bad(&gp, "a group must hold at least one clip"));
        }
        let mut group_params: Option<Vec<String>> = None;
        for (i, clip) in clips.iter().enumerate() {
            let cp = format!("{gp}[{i}]");
            if clip.description.trim().is_empty() {
                return Err(bad(&format!("{cp}.description"), "must not be blank"));
            }
            finite(&format!("{cp}.duration"), clip.duration)?;
            if clip.duration <= 0.0 {
                return Err(bad(&format!("{cp}.duration"), "duration must be > 0"));
            }
            for (n, f) in [("fadeIn", clip.fade_in), ("fadeOut", clip.fade_out)] {
                if let Some(f) = f {
                    finite(&format!("{cp}.{n}"), f)?;
                    if f < 0.0 {
                        return Err(bad(&format!("{cp}.{n}"), "fade must be >= 0"));
                    }
                    if !is_loop && f > clip.duration {
                        return Err(bad(
                            &format!("{cp}.{n}"),
                            "a one-shot clip's fade must be <= its duration",
                        ));
                    }
                }
            }
            if clip.curves.is_empty() {
                return Err(bad(&format!("{cp}.curves"), "must not be empty"));
            }
            let mut clip_params: Vec<String> = Vec::new();
            for (j, curve) in clip.curves.iter().enumerate() {
                let kp = format!("{cp}.curves[{j}]");
                let Some(p) = model.parameter(&curve.parameter) else {
                    return Err(bad(
                        &format!("{kp}.parameter"),
                        &format!("undeclared parameter '{}'", curve.parameter),
                    ));
                };
                if clip_params.contains(&curve.parameter) {
                    return Err(bad(
                        &format!("{kp}.parameter"),
                        "parameter at most once per clip",
                    ));
                }
                clip_params.push(curve.parameter.clone());
                if is_loop
                    && [
                        param::EYE_L_OPEN,
                        param::EYE_R_OPEN,
                        param::BREATH,
                        param::AMBIENT_SWAY,
                    ]
                    .contains(&curve.parameter.as_str())
                {
                    return Err(bad(
                        &format!("{kp}.parameter"),
                        "a loop may not animate EyeOpen L/R, Breath or AmbientSway (procedural)",
                    ));
                }
                if let Some(interp) = &curve.interpolation {
                    if interp != "smooth" && interp != "linear" {
                        return Err(bad(
                            &format!("{kp}.interpolation"),
                            &format!("unknown interpolation '{interp}'"),
                        ));
                    }
                }
                if curve.keys.is_empty() {
                    return Err(bad(&format!("{kp}.keys"), "must not be empty"));
                }
                let mut prev: Option<f64> = None;
                for (k, key) in curve.keys.iter().enumerate() {
                    finite(&format!("{kp}.keys[{k}]"), key[0])?;
                    finite(&format!("{kp}.keys[{k}]"), key[1])?;
                    if key[0] < 0.0 || key[0] > clip.duration {
                        return Err(bad(
                            &format!("{kp}.keys[{k}]"),
                            "key time must lie inside [0, duration]",
                        ));
                    }
                    if let Some(prev) = prev {
                        if key[0] <= prev {
                            return Err(bad(
                                &format!("{kp}.keys[{k}]"),
                                "key times must be strictly increasing",
                            ));
                        }
                    }
                    prev = Some(key[0]);
                    if key[1] < p.min || key[1] > p.max {
                        return Err(bad(
                            &format!("{kp}.keys[{k}]"),
                            &format!(
                                "key value {} is out of range for parameter '{}' [{}, {}]",
                                key[1], p.id, p.min, p.max
                            ),
                        ));
                    }
                }
            }
            if is_loop {
                let mut sorted = clip_params.clone();
                sorted.sort();
                match &group_params {
                    None => group_params = Some(sorted),
                    Some(want) => {
                        if *want != sorted {
                            return Err(bad(
                                &cp,
                                "every clip of one loop must animate the same parameter set",
                            ));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// The parameter store for a pose: declared defaults,
/// overridden by the pose's values, clamped into range.
/// Undeclared pose parameters are a named refusal.
pub fn pose_values(
    model: &EstateModel,
    pose: &BTreeMap<String, f64>,
) -> Result<BTreeMap<String, f64>, String> {
    let mut out: BTreeMap<String, f64> = BTreeMap::new();
    for p in &model.parameters {
        out.insert(p.id.clone(), p.default.clamp(p.min, p.max));
    }
    for (id, v) in pose {
        let Some(p) = model.parameter(id) else {
            return Err(format!("pose: undeclared parameter '{id}'"));
        };
        if !v.is_finite() {
            return Err(format!("pose.{id}: value must be finite"));
        }
        out.insert(id.clone(), v.clamp(p.min, p.max));
    }
    Ok(out)
}

/// A pose with one expression applied over the defaults
/// (add / multiply / overwrite at full fade weight).
pub fn expression_pose(
    model: &EstateModel,
    expression_id: &str,
) -> Result<BTreeMap<String, f64>, String> {
    let Some(e) = model.expressions.iter().find(|e| e.id == expression_id) else {
        return Err(format!("expression '{expression_id}' is not declared"));
    };
    let mut pose = pose_values(model, &BTreeMap::new())?;
    for ep in &e.parameters {
        let base = pose[&ep.parameter];
        let v = match ep.blend.as_deref().unwrap_or("add") {
            "multiply" => base * ep.value,
            "overwrite" => ep.value,
            _ => base + ep.value,
        };
        let p = model.parameter(&ep.parameter).expect("validated");
        pose.insert(ep.parameter.clone(), v.clamp(p.min, p.max));
    }
    Ok(pose)
}

/// Normalised 0..1 position of a value in a parameter's
/// range (0 when the range is a point).
pub fn normalized(p: &Parameter, v: f64) -> f64 {
    if p.max <= p.min {
        0.0
    } else {
        ((v - p.min) / (p.max - p.min)).clamp(0.0, 1.0)
    }
}

/// 1D warp evaluation: clamp to first/last keyform, lerp
/// between neighbours. Returns per-point deltas.
pub fn eval_warp(w: &Warp, value: f64, target_len: usize) -> Vec<f64> {
    let kfs = &w.keyforms;
    if kfs.is_empty() {
        return vec![0.0; target_len];
    }
    if kfs.len() == 1 || value <= kfs[0].value {
        return kfs[0].offsets.clone();
    }
    let last = &kfs[kfs.len() - 1];
    if value >= last.value {
        return last.offsets.clone();
    }
    for pair in kfs.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if value >= a.value && value <= b.value {
            let t = if b.value > a.value {
                (value - a.value) / (b.value - a.value)
            } else {
                0.0
            };
            return a
                .offsets
                .iter()
                .zip(&b.offsets)
                .map(|(x, y)| x + (y - x) * t)
                .collect();
        }
    }
    last.offsets.clone()
}

/// 2D warp evaluation: bilinear over the keyform lattice.
pub fn eval_warp2d(w: &Warp2d, vx: f64, vy: f64, target_len: usize) -> Vec<f64> {
    fn bracket(values: &[f64], v: f64) -> (usize, usize, f64) {
        if v <= values[0] {
            return (0, 0, 0.0);
        }
        let last = values.len() - 1;
        if v >= values[last] {
            return (last, last, 0.0);
        }
        for i in 0..last {
            if v >= values[i] && v <= values[i + 1] {
                let t = if values[i + 1] > values[i] {
                    (v - values[i]) / (values[i + 1] - values[i])
                } else {
                    0.0
                };
                return (i, i + 1, t);
            }
        }
        (last, last, 0.0)
    }
    let (i0, i1, tx) = bracket(&w.values_x, vx);
    let (j0, j1, ty) = bracket(&w.values_y, vy);
    let nx = w.values_x.len();
    let cell = |i: usize, j: usize| &w.keyforms2d[j * nx + i].offsets;
    let (a, b, c, d) = (cell(i0, j0), cell(i1, j0), cell(i0, j1), cell(i1, j1));
    let mut out = vec![0.0; target_len];
    for n in 0..target_len {
        let top = a[n] + (b[n] - a[n]) * tx;
        let bot = c[n] + (d[n] - c[n]) * tx;
        out[n] = top + (bot - top) * ty;
    }
    out
}

/// The standard declared animation tables (SPEC §2): the
/// upstream profile's fixed motions, loops and
/// expressions, restricted to parameters the rigger
/// declares. Each entry carries a non-blank description.
/// The standard animation tables: expressions, motion
/// groups, loop groups.
pub type Animations = (
    Vec<Expression>,
    BTreeMap<String, Vec<MotionClip>>,
    BTreeMap<String, Vec<MotionClip>>,
);

pub fn standard_animations() -> Animations {
    let expr = |id: &str, desc: &str, ps: &[(&str, f64)]| Expression {
        id: id.to_string(),
        description: desc.to_string(),
        fade_in: None,
        fade_out: None,
        parameters: ps
            .iter()
            .map(|(p, v)| ExpressionParameter {
                parameter: p.to_string(),
                value: *v,
                blend: Some("overwrite".to_string()),
            })
            .collect(),
    };
    let expressions = vec![
        expr(
            "smile",
            "A warm smile: mouth corners up, cheeks raised.",
            &[(param::MOUTH_FORM, 0.8), (param::CHEEK, 0.5)],
        ),
        expr(
            "laugh",
            "An open laugh: mouth open, form wide, cheeks up.",
            &[
                (param::MOUTH_OPEN_Y, 0.85),
                (param::MOUTH_FORM, 0.9),
                (param::CHEEK, 0.7),
            ],
        ),
        expr(
            "wink",
            "The character's left eye closes in a wink, mouth in a small smile.",
            &[(param::EYE_L_OPEN, 0.0), (param::MOUTH_FORM, 0.4)],
        ),
        expr(
            "angry",
            "Brows lowered, mouth pressed flat: annoyed.",
            &[
                (param::BROW_L_Y, -0.7),
                (param::BROW_R_Y, -0.7),
                (param::MOUTH_FORM, -0.5),
            ],
        ),
        expr(
            "sad",
            "Brows raised inward, mouth form down: sad.",
            &[
                (param::BROW_L_Y, 0.5),
                (param::BROW_R_Y, 0.5),
                (param::MOUTH_FORM, -0.7),
            ],
        ),
        expr(
            "surprised",
            "Brows up, eyes wide, mouth open a little.",
            &[
                (param::BROW_L_Y, 0.9),
                (param::BROW_R_Y, 0.9),
                (param::MOUTH_OPEN_Y, 0.35),
            ],
        ),
        expr(
            "shy",
            "Cheeks fully blushed, gaze down, small smile.",
            &[
                (param::CHEEK, 1.0),
                (param::EYEBALL_Y, -0.6),
                (param::MOUTH_FORM, 0.3),
            ],
        ),
        expr(
            "nervous",
            "Gaze aside, mouth slightly open, brows up.",
            &[
                (param::EYEBALL_X, 0.7),
                (param::MOUTH_OPEN_Y, 0.2),
                (param::BROW_L_Y, 0.4),
                (param::BROW_R_Y, 0.4),
            ],
        ),
        expr(
            "relieved",
            "A soft exhale: mouth open a touch, brows settled, gentle form.",
            &[(param::MOUTH_OPEN_Y, 0.15), (param::MOUTH_FORM, 0.25)],
        ),
        expr(
            "smug",
            "One brow up, mouth form high on one side: smug.",
            &[
                (param::BROW_L_Y, 0.6),
                (param::MOUTH_FORM, 0.7),
                (param::CHEEK, 0.2),
            ],
        ),
        expr(
            "unimpressed",
            "Flat mouth, brows level-low, gaze level: unimpressed.",
            &[
                (param::MOUTH_FORM, -0.2),
                (param::BROW_L_Y, -0.3),
                (param::BROW_R_Y, -0.3),
            ],
        ),
    ];
    let clip = |desc: &str, curves: Vec<(&str, Vec<[f64; 2]>)>| MotionClip {
        description: desc.to_string(),
        duration: 1.2,
        fade_in: None,
        fade_out: None,
        curves: curves
            .into_iter()
            .map(|(p, keys)| MotionCurve {
                parameter: p.to_string(),
                keys,
                interpolation: Some("smooth".to_string()),
            })
            .collect(),
    };
    let swing = |p: &'static str, peak: f64| (p, vec![[0.0, 0.0], [0.6, peak], [1.2, 0.0]]);
    let mut motions: BTreeMap<String, Vec<MotionClip>> = BTreeMap::new();
    motions.insert(
        "Nod".into(),
        vec![clip(
            "A single nod of the head.",
            vec![swing(param::ANGLE_Y, 12.0)],
        )],
    );
    motions.insert(
        "Shake".into(),
        vec![clip(
            "A head shake, side to side.",
            vec![swing(param::ANGLE_X, -18.0)],
        )],
    );
    motions.insert(
        "Tilt".into(),
        vec![clip(
            "A curious head tilt.",
            vec![swing(param::ANGLE_Z, 10.0)],
        )],
    );
    motions.insert(
        "Flinch".into(),
        vec![clip(
            "A quick flinch: head back, mouth open.",
            vec![swing(param::ANGLE_Y, -8.0), swing(param::MOUTH_OPEN_Y, 0.4)],
        )],
    );
    motions.insert(
        "Bounce".into(),
        vec![clip(
            "A small happy bounce of the whole head.",
            vec![swing(param::ANGLE_Y, 5.0), swing(param::CHEEK, 0.4)],
        )],
    );
    motions.insert(
        "Droop".into(),
        vec![clip(
            "Head and brows droop.",
            vec![
                swing(param::ANGLE_Y, 8.0),
                swing(param::BROW_L_Y, -0.4),
                swing(param::BROW_R_Y, -0.4),
            ],
        )],
    );
    motions.insert(
        "Wink".into(),
        vec![clip(
            "A one-eyed wink.",
            vec![swing(param::EYE_L_OPEN, 0.0)],
        )],
    );
    // Wink clip above starts at default 1: re-key it honestly.
    if let Some(c) = motions.get_mut("Wink") {
        c[0].curves[0].keys = vec![[0.0, 1.0], [0.6, 0.0], [1.2, 1.0]];
    }
    motions.insert(
        "Giggle".into(),
        vec![clip(
            "A giggle: mouth open, cheeks up, tiny head bob.",
            vec![
                swing(param::MOUTH_OPEN_Y, 0.5),
                swing(param::CHEEK, 0.6),
                swing(param::ANGLE_Y, 3.0),
            ],
        )],
    );
    motions.insert(
        "Bow".into(),
        vec![clip(
            "A bow: body and head lean forward.",
            vec![swing(param::BODY_ANGLE_Y, 6.0), swing(param::ANGLE_Y, 10.0)],
        )],
    );
    motions.insert(
        "TurnAway".into(),
        vec![clip(
            "The head turns away to the side.",
            vec![swing(param::ANGLE_X, 24.0)],
        )],
    );
    let mut loops: BTreeMap<String, Vec<MotionClip>> = BTreeMap::new();
    let loop_clip = |desc: &str| MotionClip {
        description: desc.to_string(),
        duration: 2.4,
        fade_in: None,
        fade_out: None,
        curves: vec![
            MotionCurve {
                parameter: param::ANGLE_X.to_string(),
                keys: vec![[0.0, 0.0], [1.2, 4.0], [2.4, 0.0]],
                interpolation: Some("smooth".to_string()),
            },
            MotionCurve {
                parameter: param::ANGLE_Y.to_string(),
                keys: vec![[0.0, 0.0], [1.2, 2.0], [2.4, 0.0]],
                interpolation: Some("smooth".to_string()),
            },
        ],
    };
    loops.insert(
        "Listening".into(),
        vec![loop_clip("Idle listening: a slow small head sway.")],
    );
    loops.insert(
        "Thinking".into(),
        vec![loop_clip(
            "Thinking: the same slow sway, held as the loop's shared parameter set.",
        )],
    );
    loops.insert(
        "Swaying".into(),
        vec![loop_clip("Swaying gently in place.")],
    );
    (expressions, motions, loops)
}
