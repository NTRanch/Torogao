//! Physics: the `.physics3.json` strand simulation.
//!
//! A physics3 document carries strands of particles
//! (hair, cloth, accessory chains). Each simulation step
//! is one authored frame at the document's Meta Fps: the
//! strand roots are driven by normalized parameter
//! inputs, gravity (rotated by the angle inputs) and wind
//! act on every particle, and one constraint pass
//! restores each segment's authored length. Outputs read
//! the strands back into parameters.
//!
//! The semantics are this crate's documented reading of
//! the format, chosen for determinism: twin runs from the
//! same initial state under the same inputs are
//! bit-identical. Bit-parity with the commercial
//! runtime's physics is NOT claimed — no estate specimen
//! pairs a physics3 document with recorded runtime
//! output to verify against, and the documents themselves
//! do not pin an integration order. What is gated is the
//! behaviour the documents do pin: the structure, the
//! normalization law, the authored lengths, and
//! determinism.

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

    /// The asymmetric normalization: the value's distance
    /// from the default, scaled by the range on its own
    /// side of the default, clamped to [-1, 1].
    fn normalize(&self, value: f32) -> f32 {
        let n = if value >= self.default {
            (value - self.default) / (self.max - self.default)
        } else {
            (value - self.default) / (self.default - self.min)
        };
        n.clamp(-1.0, 1.0)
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

/// A running strand simulation over a `PhysicsRig`.
#[derive(Debug, Clone)]
pub struct PhysicsSim {
    rig: PhysicsRig,
    positions: Vec<Vec<(f32, f32)>>,
    previous: Vec<Vec<(f32, f32)>>,
}

impl PhysicsSim {
    /// Start a simulation: every strand sits at its
    /// authored positions, at rest.
    pub fn new(rig: PhysicsRig) -> PhysicsSim {
        let positions: Vec<Vec<(f32, f32)>> = rig
            .settings
            .iter()
            .map(|setting| setting.particles.iter().map(|p| p.position).collect())
            .collect();
        PhysicsSim {
            previous: positions.clone(),
            positions,
            rig,
        }
    }

    /// The rig this simulation runs.
    pub fn rig(&self) -> &PhysicsRig {
        &self.rig
    }

    /// The current particle positions of one setting's
    /// strand, in strand order.
    pub fn positions(&self, setting: usize) -> &[(f32, f32)] {
        &self.positions[setting]
    }

    /// A hash of the full simulation state (FNV-1a over
    /// the current positions' bits, in setting and strand
    /// order). Twin runs agree at every step; any state
    /// change changes the hash.
    pub fn state_hash(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for strand in &self.positions {
            for (x, y) in strand {
                for bits in [x.to_bits(), y.to_bits()] {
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
    /// parameter values (parameter ID → value; a parameter
    /// the map does not name contributes its normalization
    /// default, i.e. a zero normalized input). Returns the
    /// physics-driven parameter values for this step;
    /// where two outputs name one parameter, the later
    /// output in document order wins.
    pub fn step(&mut self, values: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
        let mut driven = BTreeMap::new();
        for (setting_index, setting) in self.rig.settings.iter().enumerate() {
            // Input totals: normalized, weighted, per kind.
            let (mut tx, mut ty, mut ta) = (0.0_f32, 0.0_f32, 0.0_f32);
            for input in &setting.inputs {
                let norm = match input.kind {
                    PhysicsKind::X | PhysicsKind::Y => &setting.norm_position,
                    PhysicsKind::Angle => &setting.norm_angle,
                };
                let value = values
                    .get(&input.parameter)
                    .copied()
                    .unwrap_or(norm.default);
                let mut n = norm.normalize(value);
                if input.reflect {
                    n = -n;
                }
                let weighted = n * input.weight / 100.0;
                match input.kind {
                    PhysicsKind::X => tx += weighted,
                    PhysicsKind::Y => ty += weighted,
                    PhysicsKind::Angle => ta += weighted,
                }
            }
            let position_half = setting.norm_position.span() / 2.0;
            let root = setting.particles[0].position;
            let root_target = (root.0 + tx * position_half, root.1 + ty * position_half);

            // Gravity rotated by the angle total (in
            // degrees of the angle normalization's
            // half-span), plus wind.
            let theta = (ta * setting.norm_angle.span() / 2.0).to_radians();
            let (sin, cos) = (theta.sin(), theta.cos());
            let (gx, gy) = self.rig.gravity;
            let force = (
                gx * cos - gy * sin + self.rig.wind.0,
                gx * sin + gy * cos + self.rig.wind.1,
            );

            let positions = &mut self.positions[setting_index];
            let previous = &mut self.previous[setting_index];
            // The root is pinned to its driven target.
            positions[0] = root_target;
            previous[0] = root_target;
            // Verlet integration with per-particle delay
            // (velocity retention), mobility and
            // acceleration scaling the force.
            for i in 1..positions.len() {
                let particle = &setting.particles[i];
                let velocity = (
                    (positions[i].0 - previous[i].0) * particle.delay,
                    (positions[i].1 - previous[i].1) * particle.delay,
                );
                let step_force = particle.acceleration * particle.mobility;
                let next = (
                    positions[i].0 + velocity.0 + force.0 * step_force,
                    positions[i].1 + velocity.1 + force.1 * step_force,
                );
                previous[i] = positions[i];
                positions[i] = next;
            }
            // One constraint pass: each segment back to its
            // authored length, moving the child only.
            for i in 1..positions.len() {
                let radius = setting.particles[i].radius;
                let delta = (
                    positions[i].0 - positions[i - 1].0,
                    positions[i].1 - positions[i - 1].1,
                );
                let length = (delta.0 * delta.0 + delta.1 * delta.1).sqrt();
                if length > 0.0 {
                    let scale = radius / length;
                    positions[i] = (
                        positions[i - 1].0 + delta.0 * scale,
                        positions[i - 1].1 + delta.1 * scale,
                    );
                }
            }

            // Outputs read the strand back into parameters.
            for output in &setting.outputs {
                let value = read_output(setting, positions, output);
                driven.insert(output.parameter.clone(), value);
            }
        }
        driven
    }
}

/// Read one output from a strand's current positions.
fn read_output(setting: &PhysicsSetting, positions: &[(f32, f32)], output: &PhysicsOutput) -> f32 {
    let initial = setting.particles[output.vertex_index].position;
    let current = positions[output.vertex_index];
    let raw = match output.kind {
        PhysicsKind::Angle => {
            let parent_initial = setting.particles[output.vertex_index - 1].position;
            let parent_current = positions[output.vertex_index - 1];
            let a = (initial.0 - parent_initial.0, initial.1 - parent_initial.1);
            let b = (current.0 - parent_current.0, current.1 - parent_current.1);
            let cross = a.0 * b.1 - a.1 * b.0;
            let dot = a.0 * b.0 + a.1 * b.1;
            cross.atan2(dot).to_degrees() / setting.norm_angle.span()
        }
        PhysicsKind::X => (current.0 - initial.0) / setting.norm_position.span(),
        PhysicsKind::Y => (current.1 - initial.1) / setting.norm_position.span(),
    };
    let value = raw * output.scale * output.weight / 100.0;
    if output.reflect { -value } else { value }
}
