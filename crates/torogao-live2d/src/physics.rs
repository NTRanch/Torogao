//! Physics: the `.physics3.json` strand simulation.
//!
//! A physics3 document carries strands of particles
//! (hair, cloth, accessory chains). The simulation is a
//! faithful port of the commercial runtime's physics —
//! the Cubism SDK Framework's `CubismPhysics` (SDK for
//! Native 5-r.3; its physics sources are byte-identical
//! across SDK 5-r.1..5-r.5), which is the layer that
//! evaluates physics3 documents: Cubism Core itself has
//! no physics API. The port reproduces the SDK's
//! operation order and quirks exactly (see `PhysicsSim`),
//! and bit-parity with the runtime is gated against a
//! recorded SDK specimen (atomholly driven through the
//! real SDK harness under a fixed input sequence) in
//! `tests/gate.rs`. Twin runs from the same initial
//! state under the same inputs are bit-identical.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::error::{Live2dError, Result};

/// One normalization triple (Minimum / Default / Maximum).
#[derive(Debug, Clone, PartialEq)]
pub struct Normalization {
    pub min: f32,
    pub default: f32,
    pub max: f32,
}

impl Normalization {
    fn span(&self) -> f32 {
        self.max - self.min
    }
}

/// Whether an input or output reads a position axis or an
/// angle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PhysicsKind {
    X,
    Y,
    Angle,
}

/// One physics input: a parameter read into a strand.
#[derive(Debug, Clone, PartialEq)]
pub struct PhysicsInput {
    pub parameter: String,
    pub weight: f32,
    pub kind: PhysicsKind,
    pub reflect: bool,
}

/// One physics output: a strand read back into a
/// parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct PhysicsOutput {
    pub parameter: String,
    pub vertex_index: usize,
    pub scale: f32,
    pub weight: f32,
    pub kind: PhysicsKind,
    pub reflect: bool,
}

/// One strand particle, in authored (initial) position.
#[derive(Debug, Clone, PartialEq)]
pub struct PhysicsParticle {
    pub position: (f32, f32),
    pub mobility: f32,
    pub delay: f32,
    pub acceleration: f32,
    pub radius: f32,
}

/// One physics setting: a strand with its inputs and
/// outputs.
#[derive(Debug, Clone, PartialEq)]
pub struct PhysicsSetting {
    pub id: String,
    pub inputs: Vec<PhysicsInput>,
    pub outputs: Vec<PhysicsOutput>,
    pub particles: Vec<PhysicsParticle>,
    pub norm_position: Normalization,
    pub norm_angle: Normalization,
}

/// A parsed physics3 document.
#[derive(Debug, Clone, PartialEq)]
pub struct PhysicsRig {
    pub fps: f32,
    pub gravity: (f32, f32),
    pub wind: (f32, f32),
    pub settings: Vec<PhysicsSetting>,
}

fn field_f32(object: &Value, key: &str, what: &str) -> Result<f32> {
    object
        .get(key)
        .and_then(Value::as_f64)
        .map(|value| value as f32)
        .ok_or_else(|| Live2dError::invalid_model(format!("{what} carries no numeric {key}")))
}

fn field_str<'a>(object: &'a Value, key: &str, what: &str) -> Result<&'a str> {
    object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| Live2dError::invalid_model(format!("{what} carries no string {key}")))
}

fn parse_kind(object: &Value, what: &str) -> Result<PhysicsKind> {
    match object.get("Type").and_then(Value::as_str) {
        Some("X") => Ok(PhysicsKind::X),
        Some("Y") => Ok(PhysicsKind::Y),
        Some("Angle") => Ok(PhysicsKind::Angle),
        other => Err(Live2dError::unsupported(format!(
            "{what} type {other:?} is not X, Y, or Angle"
        ))),
    }
}

fn parse_normalization(object: &Value, key: &str, what: &str) -> Result<Normalization> {
    let norm = object.get(key).ok_or_else(|| {
        Live2dError::invalid_model(format!("{what} carries no {key} normalization"))
    })?;
    let parsed = Normalization {
        min: field_f32(norm, "Minimum", what)?,
        default: field_f32(norm, "Default", what)?,
        max: field_f32(norm, "Maximum", what)?,
    };
    if !(parsed.min <= parsed.default && parsed.default <= parsed.max && parsed.span() > 0.0) {
        return Err(Live2dError::invalid_model(format!(
            "{what} {key} normalization is not min <= default <= max with a positive span"
        )));
    }
    Ok(parsed)
}

impl PhysicsRig {
    /// Parse a physics3 document. Malformed structure is a
    /// named refusal; Meta counts, when present, must
    /// reconcile with the body.
    pub fn from_json(document: &Value) -> Result<PhysicsRig> {
        let settings_json = document
            .get("PhysicsSettings")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                Live2dError::invalid_model("physics3 document carries no PhysicsSettings array")
            })?;
        let meta = document.get("Meta");
        let fps = meta
            .and_then(|meta| meta.get("Fps"))
            .and_then(Value::as_f64)
            .map_or(60.0, |value| value as f32);
        let forces = meta.and_then(|meta| meta.get("EffectiveForces"));
        let force = |key: &str, fallback: (f32, f32)| -> Result<(f32, f32)> {
            match forces.and_then(|forces| forces.get(key)) {
                Some(vector) => Ok((
                    field_f32(vector, "X", "EffectiveForces")?,
                    field_f32(vector, "Y", "EffectiveForces")?,
                )),
                None => Ok(fallback),
            }
        };
        let mut settings = Vec::with_capacity(settings_json.len());
        for setting_json in settings_json {
            settings.push(parse_setting(setting_json)?);
        }
        if let Some(meta) = meta {
            let check = |key: &str, actual: usize| -> Result<()> {
                if let Some(expected) = meta.get(key).and_then(Value::as_u64) {
                    if expected as usize != actual {
                        return Err(Live2dError::invalid_model(format!(
                            "physics3 Meta {key} is {expected} but the body carries {actual}"
                        )));
                    }
                }
                Ok(())
            };
            check("PhysicsSettingCount", settings.len())?;
            check(
                "TotalInputCount",
                settings.iter().map(|s| s.inputs.len()).sum(),
            )?;
            check(
                "TotalOutputCount",
                settings.iter().map(|s| s.outputs.len()).sum(),
            )?;
            check(
                "VertexCount",
                settings.iter().map(|s| s.particles.len()).sum(),
            )?;
        }
        Ok(PhysicsRig {
            fps,
            gravity: force("Gravity", (0.0, -1.0))?,
            wind: force("Wind", (0.0, 0.0))?,
            settings,
        })
    }
}

/// The Cubism JSON numeric parser (`CubismJson::
/// ParseNumeric`), replicated digit for digit: the
/// integer part accumulates `ret * 10 + digit`, the
/// fraction accumulates `digit * multiplier` with the
/// multiplier starting at 0.1 and multiplied by 0.1 per
/// digit — all in f32. This is NOT correctly rounded:
/// "0.64" parses to 0.6400000453, not 0.6399999857, and
/// the runtime's physics constants carry those exact
/// bits, so bit-parity requires this parser for
/// documents read from text. Exponents are refused,
/// exactly as the SDK refuses them (its parser errors
/// on `e`).
fn cubism_parse_f32(token: &str) -> Result<f32> {
    let mut ret = 0.0_f32;
    let mut decimal_point_seen = false;
    let mut is_negative = false;
    let mut decimal_multiplier = 0.1_f32;
    for c in token.chars() {
        match c {
            '-' => is_negative = true,
            '.' => {
                if decimal_point_seen {
                    return Err(Live2dError::invalid_model(format!(
                        "physics3 number {token:?} carries multiple decimal points"
                    )));
                }
                decimal_point_seen = true;
            }
            '0'..='9' => {
                let digit = c as u32 - '0' as u32;
                if !decimal_point_seen {
                    ret = ret * 10.0 + digit as f32;
                } else {
                    ret += digit as f32 * decimal_multiplier;
                    decimal_multiplier *= 0.1;
                }
            }
            other => {
                return Err(Live2dError::invalid_model(format!(
                    "physics3 number {token:?} carries {other:?}, which the Cubism numeric parser refuses"
                )));
            }
        }
    }
    if is_negative {
        ret *= -1.0;
    }
    Ok(ret)
}

/// A minimal JSON reader that keeps number tokens raw
/// long enough to run them through `cubism_parse_f32`,
/// producing a `Value` whose numbers carry the SDK's
/// parsed bits (as exact f32-in-f64). Structure, strings
/// and literals follow standard JSON; malformed input is
/// a named refusal.
struct RawJson<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> RawJson<'a> {
    fn error(&self, what: &str) -> Live2dError {
        Live2dError::invalid_model(format!(
            "physics3 document is not valid JSON at byte {}: {what}",
            self.pos
        ))
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn value(&mut self) -> Result<Value> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => {
                self.pos += 1;
                let mut object = serde_json::Map::new();
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(Value::Object(object));
                }
                loop {
                    self.skip_ws();
                    let key = self.string()?;
                    self.skip_ws();
                    if self.peek() != Some(b':') {
                        return Err(self.error("object key carries no ':'"));
                    }
                    self.pos += 1;
                    let value = self.value()?;
                    object.insert(key, value);
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(Value::Object(object));
                        }
                        _ => return Err(self.error("object carries no ',' or '}'")),
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                let mut array = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(Value::Array(array));
                }
                loop {
                    let value = self.value()?;
                    array.push(value);
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(Value::Array(array));
                        }
                        _ => return Err(self.error("array carries no ',' or ']'")),
                    }
                }
            }
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(b't') => {
                self.literal("true")?;
                Ok(Value::Bool(true))
            }
            Some(b'f') => {
                self.literal("false")?;
                Ok(Value::Bool(false))
            }
            Some(b'n') => {
                self.literal("null")?;
                Ok(Value::Null)
            }
            Some(_) => self.number(),
            None => Err(self.error("unexpected end of document")),
        }
    }

    fn literal(&mut self, word: &str) -> Result<()> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(())
        } else {
            Err(self.error("bad literal"))
        }
    }

    fn number(&mut self) -> Result<Value> {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if matches!(b, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let token = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| self.error("number token is not UTF-8"))?;
        let value = cubism_parse_f32(token)?;
        // Integral values below 2^24 are exact in f32;
        // keep them as JSON integers so integer readers
        // (VertexIndex, Meta counts) see integers, as
        // they do in a standard parse.
        if value.fract() == 0.0 && value.abs() < 16_777_216.0 {
            if value >= 0.0 {
                return Ok(Value::Number((value as u64).into()));
            }
            return Ok(Value::Number((value as i64).into()));
        }
        serde_json::Number::from_f64(f64::from(value))
            .map(Value::Number)
            .ok_or_else(|| self.error("number is not finite"))
    }

    fn string(&mut self) -> Result<String> {
        if self.peek() != Some(b'"') {
            return Err(self.error("expected a string"));
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(b) = self.peek() else {
                return Err(self.error("unterminated string"));
            };
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let Some(escape) = self.peek() else {
                        return Err(self.error("unterminated escape"));
                    };
                    self.pos += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let unit = self.hex4()?;
                            if (0xD800..0xDC00).contains(&unit) {
                                // High surrogate: try to pair.
                                if self.peek() == Some(b'\\') {
                                    self.pos += 1;
                                    if self.peek() == Some(b'u') {
                                        self.pos += 1;
                                        let low = self.hex4()?;
                                        let combined = 0x1_0000
                                            + ((unit - 0xD800) << 10)
                                            + (low.wrapping_sub(0xDC00) & 0x3FF);
                                        out.push(char::from_u32(combined).unwrap_or('\u{FFFD}'));
                                        continue;
                                    }
                                    return Err(self.error("unpaired surrogate"));
                                }
                                out.push('\u{FFFD}');
                            } else {
                                out.push(char::from_u32(unit).unwrap_or('\u{FFFD}'));
                            }
                        }
                        _ => return Err(self.error("unknown escape")),
                    }
                }
                _ => {
                    // Raw byte: physics3 documents are
                    // UTF-8; decode the full sequence.
                    let mut end = self.pos;
                    while end < self.bytes.len() && (self.bytes[end] & 0xC0) == 0x80 {
                        end += 1;
                    }
                    let chunk = &self.bytes[self.pos - 1..end];
                    let decoded = std::str::from_utf8(chunk)
                        .map_err(|_| self.error("string is not UTF-8"))?;
                    out.push_str(decoded);
                    self.pos = end;
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32> {
        let mut value = 0_u32;
        for _ in 0..4 {
            let Some(b) = self.peek() else {
                return Err(self.error("short \\u escape"));
            };
            self.pos += 1;
            let digit = match b {
                b'0'..=b'9' => u32::from(b - b'0'),
                b'a'..=b'f' => u32::from(b - b'a') + 10,
                b'A'..=b'F' => u32::from(b - b'A') + 10,
                _ => return Err(self.error("bad \\u escape")),
            };
            value = value * 16 + digit;
        }
        Ok(value)
    }
}

impl PhysicsRig {
    /// Parse a physics3 document from its raw text,
    /// reading every number through the Cubism numeric
    /// parser so the rig carries the runtime's exact
    /// constants. Documents built programmatically (no
    /// text form) use `from_json` and standard parsing.
    pub fn from_json_text(text: &str) -> Result<PhysicsRig> {
        let mut parser = RawJson {
            bytes: text.as_bytes(),
            pos: 0,
        };
        let value = parser.value()?;
        parser.skip_ws();
        if parser.pos != parser.bytes.len() {
            return Err(parser.error("trailing content after the document"));
        }
        PhysicsRig::from_json(&value)
    }
}

fn parse_setting(setting: &Value) -> Result<PhysicsSetting> {
    let id = field_str(setting, "Id", "physics setting")?.to_string();
    let what = format!("physics setting {id}");
    let normalization = setting
        .get("Normalization")
        .ok_or_else(|| Live2dError::invalid_model(format!("{what} carries no Normalization")))?;
    let norm_position = parse_normalization(normalization, "Position", &what)?;
    let norm_angle = parse_normalization(normalization, "Angle", &what)?;

    let mut particles = Vec::new();
    for vertex in setting
        .get("Vertices")
        .and_then(Value::as_array)
        .ok_or_else(|| Live2dError::invalid_model(format!("{what} carries no Vertices array")))?
    {
        let position = vertex.get("Position").ok_or_else(|| {
            Live2dError::invalid_model(format!("{what} vertex carries no Position"))
        })?;
        particles.push(PhysicsParticle {
            position: (
                field_f32(position, "X", &what)?,
                field_f32(position, "Y", &what)?,
            ),
            mobility: field_f32(vertex, "Mobility", &what)?,
            delay: field_f32(vertex, "Delay", &what)?,
            acceleration: field_f32(vertex, "Acceleration", &what)?,
            radius: field_f32(vertex, "Radius", &what)?,
        });
    }
    if particles.is_empty() {
        return Err(Live2dError::invalid_model(format!(
            "{what} carries no vertices"
        )));
    }

    let mut inputs = Vec::new();
    for input in setting
        .get("Input")
        .and_then(Value::as_array)
        .ok_or_else(|| Live2dError::invalid_model(format!("{what} carries no Input array")))?
    {
        let source = input
            .get("Source")
            .ok_or_else(|| Live2dError::invalid_model(format!("{what} input carries no Source")))?;
        if field_str(source, "Target", &what)? != "Parameter" {
            return Err(Live2dError::unsupported(format!(
                "{what} input source target is not Parameter"
            )));
        }
        inputs.push(PhysicsInput {
            parameter: field_str(source, "Id", &what)?.to_string(),
            weight: field_f32(input, "Weight", &what)?,
            kind: parse_kind(input, &what)?,
            reflect: input
                .get("Reflect")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
    }

    let mut outputs = Vec::new();
    for output in setting
        .get("Output")
        .and_then(Value::as_array)
        .ok_or_else(|| Live2dError::invalid_model(format!("{what} carries no Output array")))?
    {
        let destination = output.get("Destination").ok_or_else(|| {
            Live2dError::invalid_model(format!("{what} output carries no Destination"))
        })?;
        if field_str(destination, "Target", &what)? != "Parameter" {
            return Err(Live2dError::unsupported(format!(
                "{what} output destination target is not Parameter"
            )));
        }
        let kind = parse_kind(output, &what)?;
        let vertex_index = output
            .get("VertexIndex")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                Live2dError::invalid_model(format!("{what} output carries no VertexIndex"))
            })? as usize;
        if vertex_index >= particles.len() {
            return Err(Live2dError::invalid_model(format!(
                "{what} output vertex index {vertex_index} is outside the strand"
            )));
        }
        if kind == PhysicsKind::Angle && vertex_index == 0 {
            return Err(Live2dError::invalid_model(format!(
                "{what} angle output reads the root vertex, which has no segment"
            )));
        }
        outputs.push(PhysicsOutput {
            parameter: field_str(destination, "Id", &what)?.to_string(),
            vertex_index,
            scale: field_f32(output, "Scale", &what)?,
            weight: field_f32(output, "Weight", &what)?,
            kind,
            reflect: output
                .get("Reflect")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
    }

    Ok(PhysicsSetting {
        id,
        inputs,
        outputs,
        particles,
        norm_position,
        norm_angle,
    })
}

/// One particle's runtime state, mirroring the SDK's
/// `CubismPhysicsParticle` fields.
#[derive(Debug, Clone, Copy)]
struct ParticleState {
    position: (f32, f32),
    initial_position: (f32, f32),
    last_position: (f32, f32),
    last_gravity: (f32, f32),
    velocity: (f32, f32),
    force: (f32, f32),
}

/// Per-output clamp bookkeeping, mirroring the SDK's
/// `ValueBelowMinimum` / `ValueExceededMaximum` fields
/// (zero-initialized, monotonically tracked, never read
/// back into the value path).
#[derive(Debug, Clone, Copy, Default)]
struct OutputState {
    value_below_minimum: f32,
    value_exceeded_maximum: f32,
}

/// A running strand simulation over a `PhysicsRig`: a
/// faithful port of the Cubism SDK Framework's
/// `CubismPhysics::Evaluate` (SDK for Native 5-r.3,
/// physics sources byte-identical across 5-r.1..5-r.5),
/// reproducing its operation order and its quirks —
/// parameter-range normalization with the reflect
/// negation, gravity direction derived from the angle
/// inputs alone, the in-place rotation updates, the
/// fixed-step accumulator with input interpolation, and
/// the previous/current output interpolation that lags
/// the model by one physics step at exact frame steps.
/// Bit-parity against the recorded SDK specimen is gated
/// in `tests/gate.rs` (`atomholly_physics_matches_sdk_
/// specimen`); see the B3M leg-3 account.
///
/// The options gravity/wind are the document's
/// `EffectiveForces` (the SDK's `Options` default is
/// gravity (0, -1), wind (0, 0); a host application may
/// override them through `SetOptions`, which this port
/// does not expose). Note the SDK never assigns an
/// output's `TranslationScale`, so X/Y outputs scale by
/// the default-constructed (0, 0) — replicated here.
#[derive(Debug, Clone)]
pub struct PhysicsSim {
    rig: PhysicsRig,
    /// Parameter table (id -> row) in caller order; the
    /// rows carry the moc's min/max/default per parameter.
    param_index: BTreeMap<String, usize>,
    param_min: Vec<f32>,
    param_max: Vec<f32>,
    /// The live "model" parameter values.
    model_values: Vec<f32>,
    /// `_parameterCaches`: empty until the first evaluate.
    caches: Vec<f32>,
    /// `_parameterInputCaches`: empty until the first
    /// evaluate, then initialized from the model values.
    input_caches: Vec<f32>,
    particles: Vec<Vec<ParticleState>>,
    output_state: Vec<Vec<OutputState>>,
    /// Whether each output's destination index has been
    /// resolved by a substep (the SDK resolves lazily;
    /// interpolation skips unresolved outputs).
    output_resolved: Vec<Vec<bool>>,
    current_outputs: Vec<Vec<f32>>,
    previous_outputs: Vec<Vec<f32>>,
    remain_time: f32,
}

const AIR_RESISTANCE: f32 = 5.0;
const MAXIMUM_WEIGHT: f32 = 100.0;
const MOVEMENT_THRESHOLD: f32 = 0.001;
const MAX_DELTA_TIME: f32 = 5.0;

fn range_value(min: f32, max: f32) -> f32 {
    (min.max(max) - min.min(max)).abs()
}

fn default_value(min: f32, max: f32) -> f32 {
    min.min(max) + range_value(min, max) / 2.0
}

fn sign(value: f32) -> i32 {
    if value > 0.0 {
        1
    } else if value < 0.0 {
        -1
    } else {
        0
    }
}

/// The SDK's `NormalizeParameterValue`: the value is
/// clamped to the *parameter's* moc range, measured from
/// that range's midpoint (the parameter default plays no
/// part), scaled onto the physics normalization range
/// around its default — and negated unless the input is
/// reflected.
#[allow(clippy::too_many_arguments)]
fn normalize_parameter_value(
    value: f32,
    parameter_minimum: f32,
    parameter_maximum: f32,
    normalized_minimum: f32,
    normalized_maximum: f32,
    normalized_default: f32,
    is_inverted: bool,
) -> f32 {
    let max_value = parameter_maximum.max(parameter_minimum);
    let value = if max_value < value { max_value } else { value };
    let min_value = parameter_maximum.min(parameter_minimum);
    let value = if min_value > value { min_value } else { value };

    let min_norm_value = normalized_minimum.min(normalized_maximum);
    let max_norm_value = normalized_minimum.max(normalized_maximum);
    let middle_norm_value = normalized_default;
    let middle_value = default_value(min_value, max_value);
    let param_value = value - middle_value;

    let mut result = 0.0_f32;
    match sign(param_value) {
        1 => {
            let n_length = max_norm_value - middle_norm_value;
            let p_length = max_value - middle_value;
            if p_length != 0.0 {
                result = param_value * (n_length / p_length);
                result += middle_norm_value;
            }
        }
        -1 => {
            let n_length = min_norm_value - middle_norm_value;
            let p_length = min_value - middle_value;
            if p_length != 0.0 {
                result = param_value * (n_length / p_length);
                result += middle_norm_value;
            }
        }
        _ => {
            result = middle_norm_value;
        }
    }

    if is_inverted { result } else { -result }
}

fn degrees_to_radian(degrees: f32) -> f32 {
    (degrees / 180.0) * std::f32::consts::PI
}

fn radian_to_direction(radian: f32) -> (f32, f32) {
    (radian.sin(), radian.cos())
}

fn direction_to_radian(from: (f32, f32), to: (f32, f32)) -> f32 {
    let q1 = to.1.atan2(to.0);
    let q2 = from.1.atan2(from.0);
    let mut ret = q1 - q2;
    while ret < -std::f32::consts::PI {
        ret += std::f32::consts::PI * 2.0;
    }
    while ret > std::f32::consts::PI {
        ret -= std::f32::consts::PI * 2.0;
    }
    ret
}

/// `CubismVector2::Normalize` — note the length is
/// `powf(x*x + y*y, 0.5)`, not a square root call.
fn normalize_vector(vector: &mut (f32, f32)) {
    let length = (vector.0 * vector.0 + vector.1 * vector.1).powf(0.5);
    vector.0 /= length;
    vector.1 /= length;
}

fn sub(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    (a.0 - b.0, a.1 - b.1)
}

/// The SDK's `UpdateParticles`. The direction rotation
/// updates X in place before computing Y, exactly as the
/// SDK does.
#[allow(clippy::too_many_arguments)]
fn update_particles(
    strand: &mut [ParticleState],
    authored: &[PhysicsParticle],
    total_translation: (f32, f32),
    total_angle: f32,
    wind_direction: (f32, f32),
    threshold_value: f32,
    delta_time_seconds: f32,
    air_resistance: f32,
) {
    if strand.is_empty() {
        return;
    }
    strand[0].position = total_translation;

    let total_radian = degrees_to_radian(total_angle);
    let mut current_gravity = radian_to_direction(total_radian);
    normalize_vector(&mut current_gravity);

    for i in 1..strand.len() {
        strand[i].force = (
            current_gravity.0 * authored[i].acceleration + wind_direction.0,
            current_gravity.1 * authored[i].acceleration + wind_direction.1,
        );
        strand[i].last_position = strand[i].position;

        let delay = authored[i].delay * delta_time_seconds * 30.0;

        let mut direction = (
            strand[i].position.0 - strand[i - 1].position.0,
            strand[i].position.1 - strand[i - 1].position.1,
        );
        let radian = direction_to_radian(strand[i].last_gravity, current_gravity) / air_resistance;
        direction.0 = radian.cos() * direction.0 - direction.1 * radian.sin();
        direction.1 = radian.sin() * direction.0 + direction.1 * radian.cos();

        strand[i].position = (
            strand[i - 1].position.0 + direction.0,
            strand[i - 1].position.1 + direction.1,
        );

        let velocity = (strand[i].velocity.0 * delay, strand[i].velocity.1 * delay);
        let force = (
            strand[i].force.0 * delay * delay,
            strand[i].force.1 * delay * delay,
        );
        strand[i].position = (
            strand[i].position.0 + velocity.0 + force.0,
            strand[i].position.1 + velocity.1 + force.1,
        );

        let mut new_direction = sub(strand[i].position, strand[i - 1].position);
        normalize_vector(&mut new_direction);
        let radius = authored[i].radius;
        strand[i].position = (
            strand[i - 1].position.0 + new_direction.0 * radius,
            strand[i - 1].position.1 + new_direction.1 * radius,
        );

        if strand[i].position.0.abs() < threshold_value {
            strand[i].position.0 = 0.0;
        }

        if delay != 0.0 {
            strand[i].velocity = (
                (strand[i].position.0 - strand[i].last_position.0) / delay,
                (strand[i].position.1 - strand[i].last_position.1) / delay,
            );
            let mobility = authored[i].mobility;
            strand[i].velocity = (
                strand[i].velocity.0 * mobility,
                strand[i].velocity.1 * mobility,
            );
        }

        strand[i].force = (0.0, 0.0);
        strand[i].last_gravity = current_gravity;
    }
}

/// The SDK's `GetValue` output readers. X/Y read the
/// segment translation component; Angle reads the
/// direction change from the parent segment (or the
/// negated options gravity for the first segment) to
/// this segment, in radians.
fn get_output_value(
    output: &PhysicsOutput,
    translation: (f32, f32),
    strand: &[ParticleState],
    options_gravity: (f32, f32),
) -> f32 {
    match output.kind {
        PhysicsKind::X => {
            if output.reflect {
                -translation.0
            } else {
                translation.0
            }
        }
        PhysicsKind::Y => {
            if output.reflect {
                -translation.1
            } else {
                translation.1
            }
        }
        PhysicsKind::Angle => {
            let parent_gravity = if output.vertex_index >= 2 {
                sub(
                    strand[output.vertex_index - 1].position,
                    strand[output.vertex_index - 2].position,
                )
            } else {
                (-options_gravity.0, -options_gravity.1)
            };
            let value = direction_to_radian(parent_gravity, translation);
            if output.reflect { -value } else { value }
        }
    }
}

/// The SDK's `UpdateOutputParameterValue`: scale, clamp
/// to the destination parameter's moc range (tracking
/// the excursions), then write outright at weight >= 1
/// or blend by weight.
fn update_output_parameter_value(
    parameter_value: &mut f32,
    parameter_minimum: f32,
    parameter_maximum: f32,
    translation: f32,
    output: &PhysicsOutput,
    state: &mut OutputState,
) {
    // X/Y outputs scale by the never-assigned
    // TranslationScale (0, 0); Angle by the authored
    // Scale.
    let output_scale = match output.kind {
        PhysicsKind::X | PhysicsKind::Y => 0.0,
        PhysicsKind::Angle => output.scale,
    };
    let mut value = translation * output_scale;
    if value < parameter_minimum {
        if value < state.value_below_minimum {
            state.value_below_minimum = value;
        }
        value = parameter_minimum;
    } else if value > parameter_maximum {
        if value > state.value_exceeded_maximum {
            state.value_exceeded_maximum = value;
        }
        value = parameter_maximum;
    }
    let weight = output.weight / MAXIMUM_WEIGHT;
    if weight >= 1.0 {
        *parameter_value = value;
    } else {
        *parameter_value = (*parameter_value * (1.0 - weight)) + (value * weight);
    }
}

impl PhysicsSim {
    /// Start a simulation over the given parameter table
    /// (the moc's parameters, in moc order). Strand
    /// initialization mirrors the SDK's `Initialize`:
    /// the root keeps its authored position; every later
    /// particle starts one authored radius above the
    /// previous particle's initial position — the
    /// authored positions of non-root particles do not
    /// take part.
    pub fn new(rig: PhysicsRig, parameters: &[crate::moc3::Parameter]) -> PhysicsSim {
        let param_index: BTreeMap<String, usize> = parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| (parameter.id.clone(), index))
            .collect();
        let param_min: Vec<f32> = parameters.iter().map(|p| p.min).collect();
        let param_max: Vec<f32> = parameters.iter().map(|p| p.max).collect();
        let model_values: Vec<f32> = parameters.iter().map(|p| p.default).collect();

        let mut particles = Vec::with_capacity(rig.settings.len());
        for setting in &rig.settings {
            let mut strand = Vec::with_capacity(setting.particles.len());
            for (i, authored) in setting.particles.iter().enumerate() {
                if i == 0 {
                    strand.push(ParticleState {
                        position: authored.position,
                        initial_position: (0.0, 0.0),
                        last_position: (0.0, 0.0),
                        last_gravity: (0.0, 1.0),
                        velocity: (0.0, 0.0),
                        force: (0.0, 0.0),
                    });
                } else {
                    let initial = {
                        let prev = strand[i - 1].initial_position;
                        (prev.0, prev.1 + authored.radius)
                    };
                    strand.push(ParticleState {
                        position: initial,
                        initial_position: initial,
                        last_position: initial,
                        last_gravity: (0.0, 1.0),
                        velocity: (0.0, 0.0),
                        force: (0.0, 0.0),
                    });
                }
            }
            particles.push(strand);
        }

        let output_state = rig
            .settings
            .iter()
            .map(|s| vec![OutputState::default(); s.outputs.len()])
            .collect();
        let output_resolved = rig
            .settings
            .iter()
            .map(|s| vec![false; s.outputs.len()])
            .collect();
        let current_outputs: Vec<Vec<f32>> = rig
            .settings
            .iter()
            .map(|s| vec![0.0_f32; s.outputs.len()])
            .collect();
        let previous_outputs = current_outputs.clone();

        PhysicsSim {
            rig,
            param_index,
            param_min,
            param_max,
            model_values,
            caches: Vec::new(),
            input_caches: Vec::new(),
            particles,
            output_state,
            output_resolved,
            current_outputs,
            previous_outputs,
            remain_time: 0.0,
        }
    }

    /// The rig this simulation runs.
    pub fn rig(&self) -> &PhysicsRig {
        &self.rig
    }

    /// The current particle positions of one setting's
    /// strand, in strand order.
    pub fn positions(&self, setting: usize) -> Vec<(f32, f32)> {
        self.particles[setting].iter().map(|p| p.position).collect()
    }

    /// A hash of the full simulation state (FNV-1a over
    /// the current positions' bits, in setting and strand
    /// order). Twin runs agree at every step; any state
    /// change changes the hash.
    pub fn state_hash(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for strand in &self.particles {
            for particle in strand {
                for bits in [particle.position.0.to_bits(), particle.position.1.to_bits()] {
                    for byte in bits.to_le_bytes() {
                        hash ^= u64::from(byte);
                        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
                    }
                }
            }
        }
        hash
    }

    /// Advance one authored frame under the given
    /// parameter values (parameter ID → value). The
    /// values are applied to the sim's model state, one
    /// `Evaluate` runs at the document's Fps, and the
    /// physics-driven parameter values (the model's
    /// output parameters after interpolation) are
    /// returned; where two outputs name one parameter,
    /// the model value already carries the SDK's
    /// sequential application.
    pub fn step(&mut self, values: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
        for (id, value) in values {
            if let Some(&index) = self.param_index.get(id) {
                self.model_values[index] = *value;
            }
        }
        let delta_time = if self.rig.fps > 0.0 {
            1.0 / self.rig.fps
        } else {
            1.0 / 60.0
        };
        self.evaluate(delta_time);
        let mut driven = BTreeMap::new();
        for setting in &self.rig.settings {
            for output in &setting.outputs {
                if let Some(&index) = self.param_index.get(&output.parameter) {
                    driven.insert(output.parameter.clone(), self.model_values[index]);
                }
            }
        }
        driven
    }

    /// The SDK's `CubismPhysics::Evaluate`, operating on
    /// the sim's model values.
    fn evaluate(&mut self, delta_time_seconds: f32) {
        if delta_time_seconds <= 0.0 {
            return;
        }
        self.remain_time += delta_time_seconds;
        if self.remain_time > MAX_DELTA_TIME {
            self.remain_time = 0.0;
        }

        let count = self.model_values.len();
        if self.caches.len() < count {
            self.caches.resize(count, 0.0);
        }
        if self.input_caches.len() < count {
            self.input_caches.resize(count, 0.0);
            for j in 0..count {
                self.input_caches[j] = self.model_values[j];
            }
        }

        let physics_delta_time = if self.rig.fps > 0.0 {
            1.0 / self.rig.fps
        } else {
            delta_time_seconds
        };

        while self.remain_time >= physics_delta_time {
            for setting_index in 0..self.rig.settings.len() {
                for output_index in 0..self.rig.settings[setting_index].outputs.len() {
                    self.previous_outputs[setting_index][output_index] =
                        self.current_outputs[setting_index][output_index];
                }
            }

            let input_weight = physics_delta_time / self.remain_time;
            for j in 0..count {
                self.caches[j] = self.input_caches[j] * (1.0 - input_weight)
                    + self.model_values[j] * input_weight;
                self.input_caches[j] = self.caches[j];
            }

            for setting_index in 0..self.rig.settings.len() {
                let (total_translation, total_angle) = self.setting_inputs(setting_index);
                let rad_angle = degrees_to_radian(-total_angle);
                // The SDK updates X in place and reads the
                // new X when computing Y; replicated.
                let total_translation = {
                    let x = total_translation.0 * rad_angle.cos()
                        - total_translation.1 * rad_angle.sin();
                    let y = x * rad_angle.sin() + total_translation.1 * rad_angle.cos();
                    (x, y)
                };

                let threshold =
                    MOVEMENT_THRESHOLD * self.rig.settings[setting_index].norm_position.max;
                let wind = self.rig.wind;
                let authored = &self.rig.settings[setting_index].particles;
                update_particles(
                    &mut self.particles[setting_index],
                    authored,
                    total_translation,
                    total_angle,
                    wind,
                    threshold,
                    physics_delta_time,
                    AIR_RESISTANCE,
                );

                self.setting_outputs(setting_index);
            }

            self.remain_time -= physics_delta_time;
        }

        let alpha = self.remain_time / physics_delta_time;
        self.interpolate(alpha);
    }

    /// One setting's input totals for this substep, read
    /// from the parameter caches.
    fn setting_inputs(&self, setting_index: usize) -> ((f32, f32), f32) {
        let setting = &self.rig.settings[setting_index];
        let mut total_translation = (0.0_f32, 0.0_f32);
        let mut total_angle = 0.0_f32;
        for input in &setting.inputs {
            let Some(&source) = self.param_index.get(&input.parameter) else {
                continue;
            };
            let weight = input.weight / MAXIMUM_WEIGHT;
            let (norm, target) = match input.kind {
                PhysicsKind::X | PhysicsKind::Y => (&setting.norm_position, 0),
                PhysicsKind::Angle => (&setting.norm_angle, 1),
            };
            let normalized = normalize_parameter_value(
                self.caches[source],
                self.param_min[source],
                self.param_max[source],
                norm.min,
                norm.max,
                norm.default,
                input.reflect,
            );
            match (input.kind, target) {
                (PhysicsKind::X, _) => total_translation.0 += normalized * weight,
                (PhysicsKind::Y, _) => total_translation.1 += normalized * weight,
                (PhysicsKind::Angle, _) => total_angle += normalized * weight,
            }
        }
        (total_translation, total_angle)
    }

    /// One setting's output pass for this substep: read
    /// the strands back into the parameter caches and
    /// record the rig outputs.
    fn setting_outputs(&mut self, setting_index: usize) {
        let gravity = self.rig.gravity;
        for output_index in 0..self.rig.settings[setting_index].outputs.len() {
            let output = self.rig.settings[setting_index].outputs[output_index].clone();
            let Some(&destination) = self.param_index.get(&output.parameter) else {
                continue;
            };
            self.output_resolved[setting_index][output_index] = true;
            let particle_index = output.vertex_index;
            if particle_index < 1 || particle_index >= self.particles[setting_index].len() {
                continue;
            }
            let translation = sub(
                self.particles[setting_index][particle_index].position,
                self.particles[setting_index][particle_index - 1].position,
            );
            let output_value = get_output_value(
                &output,
                translation,
                &self.particles[setting_index],
                gravity,
            );
            self.current_outputs[setting_index][output_index] = output_value;
            let (minimum, maximum) = (self.param_min[destination], self.param_max[destination]);
            update_output_parameter_value(
                &mut self.caches[destination],
                minimum,
                maximum,
                output_value,
                &output,
                &mut self.output_state[setting_index][output_index],
            );
        }
    }

    /// The SDK's `Interpolate`: write the previous and
    /// current rig outputs, blended by the remaining-time
    /// fraction, into the model values.
    fn interpolate(&mut self, weight: f32) {
        for setting_index in 0..self.rig.settings.len() {
            for output_index in 0..self.rig.settings[setting_index].outputs.len() {
                if !self.output_resolved[setting_index][output_index] {
                    continue;
                }
                let output = self.rig.settings[setting_index].outputs[output_index].clone();
                let Some(&destination) = self.param_index.get(&output.parameter) else {
                    continue;
                };
                let blended = self.previous_outputs[setting_index][output_index] * (1.0 - weight)
                    + self.current_outputs[setting_index][output_index] * weight;
                let (minimum, maximum) = (self.param_min[destination], self.param_max[destination]);
                update_output_parameter_value(
                    &mut self.model_values[destination],
                    minimum,
                    maximum,
                    blended,
                    &output,
                    &mut self.output_state[setting_index][output_index],
                );
            }
        }
    }
}
