//! The frozen `torogao-particles/1` document.
//!
//! One decode site: [`ParticleSpec::from_json`]. The loader is
//! fail-closed — unknown fields are denied, unknown shape kinds
//! and census modules carried under `extensions` are refused by
//! name, and every numeric band is checked before a stepper can
//! be built. The field set is the Yusha census subset (see the
//! crate docs); Unity module fields outside it do not exist here.

use serde::Deserialize;

use crate::{ParticleError, ParticleResult, REFUSED_MODULES};

pub const FORMAT: &str = "torogao-particles/1";

/// A scalar that is either one constant or a uniform range
/// sampled per particle (Unity MinMaxCurve Constant /
/// TwoConstants modes — the modes the Yusha census uses for
/// lifetime and speed; curve modes for those two fields are not
/// in the census subset and are refused as malformed).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Range {
    Constant { value: f32 },
    Between { min: f32, max: f32 },
}

impl Range {
    /// `u` is a uniform sample in [0, 1).
    pub fn sample(&self, u: f32) -> f32 {
        match *self {
            Range::Constant { value } => value,
            Range::Between { min, max } => min + (max - min) * u,
        }
    }
    fn check(&self, what: &str) -> ParticleResult<()> {
        let (lo, hi) = match *self {
            Range::Constant { value } => (value, value),
            Range::Between { min, max } => (min, max),
        };
        if !lo.is_finite() || !hi.is_finite() || lo > hi {
            return Err(ParticleError::new(
                "TG-PART-002",
                format!("{what}: non-finite or inverted range"),
            ));
        }
        Ok(())
    }
}

/// Emitter shape geometry. Kinds are the Yusha census shapes
/// (Cone 63/87, Box 20/87, Hemisphere 2/87, Circle 1/87) plus
/// Point and Sphere, which the shape family names. The one
/// census shape NOT built is Donut (1/87) — refused by name.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShapeGeometry {
    Point,
    Sphere {
        radius: f32,
    },
    Hemisphere {
        radius: f32,
    },
    Circle {
        radius: f32,
    },
    Cone {
        angle_deg: f32,
        radius: f32,
        length: f32,
    },
    Box {
        half_extents: [f32; 3],
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeSpec {
    pub geometry: ShapeGeometry,
    /// Unit emission direction (need not be pre-normalised; the
    /// loader normalises and refuses a zero vector).
    #[serde(default = "default_direction")]
    pub direction: [f32; 3],
    /// Cone spread of the emission direction, degrees. 0 = every
    /// particle travels exactly along `direction` (modulo the
    /// shape's own direction, e.g. sphere radial).
    #[serde(default)]
    pub spread_deg: f32,
    /// Unity ShapeModule `randomPositionAmount`: extra uniform
    /// jitter added to the sampled spawn offset, scaled by this
    /// amount and the shape's extent (estate interpretation,
    /// named in the B4 account).
    #[serde(default)]
    pub random_position_amount: f32,
}

fn default_direction() -> [f32; 3] {
    [0.0, 1.0, 0.0]
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Burst {
    /// Frame inside the emitter cycle (0-based, < duration).
    pub frame: u64,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmitterSpec {
    #[serde(default)]
    pub position: [f32; 3],
    pub rate_per_sec: f32,
    #[serde(default)]
    pub bursts: Vec<Burst>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InitialSpec {
    pub lifetime_sec: Range,
    pub speed: Range,
    /// Start size (world units, square billboard edge).
    pub size: f32,
    /// Start RGBA colour; the over-life curves multiply it.
    pub color: [f32; 4],
    /// Unity InitialModule `gravityModifier`: multiplies the
    /// estate gravity constant (-9.81 on Y). 0 = no gravity.
    #[serde(default)]
    pub gravity_modifier: f32,
    /// Per-second velocity damping (the dampen leg of Unity's
    /// ClampVelocityModule, the only leg of that module in this
    /// subset): velocity scales by `max(0, 1 - damping * dt)`.
    #[serde(default)]
    pub damping: f32,
}

/// Velocity-over-life subset (Unity VelocityModule's constant
/// leg; orbital / radial legs are not in the subset).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VelocityOverLife {
    /// Constant velocity added to the particle's own velocity
    /// every step.
    #[serde(default)]
    pub add: [f32; 3],
    /// Multiplier on the particle's own velocity
    /// (VelocityModule `speedModifier`).
    #[serde(default = "one")]
    pub speed_modifier: f32,
}

fn one() -> f32 {
    1.0
}

/// Colour-over-life (Unity ColorModule gradient, as separate
/// RGB and alpha key lists — the gradient's own key split).
/// Keys are `(t, value)` with t in [0, 1] over the particle's
/// life; evaluation is piecewise-linear, clamped at the ends.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorOverLife {
    pub color: Vec<(f32, [f32; 3])>,
    pub alpha: Vec<(f32, f32)>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpriteSpec {
    /// Draw-item attachment name (the renderer's material /
    /// sprite name in the source census).
    pub name: String,
    /// UV rectangle `[u0, v0, u1, v1]`.
    #[serde(default = "default_uv")]
    pub uv: [f32; 4],
}

fn default_uv() -> [f32; 4] {
    [0.0, 0.0, 1.0, 1.0]
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticleSpec {
    pub format: String,
    pub name: String,
    /// Seed for the stepper's SplitMix64 stream.
    pub seed: u64,
    /// Fixed step rate. Stepping is integer-frame at this rate;
    /// there is no other time base.
    pub step_hz: u32,
    /// Emitter cycle length in frames. When `looping` is false
    /// the emitter stops after one cycle; live particles finish
    /// their lives.
    pub duration_frames: u64,
    #[serde(default)]
    pub looping: bool,
    pub max_particles: u32,
    pub emitter: EmitterSpec,
    pub shape: ShapeSpec,
    pub initial: InitialSpec,
    #[serde(default)]
    pub velocity_over_life: Option<VelocityOverLife>,
    /// Size multiplier over life, `(t, multiplier)` keys.
    #[serde(default)]
    pub size_over_life: Option<Vec<(f32, f32)>>,
    #[serde(default)]
    pub color_over_life: Option<ColorOverLife>,
    pub sprite: SpriteSpec,
    /// Carry-slot for Unity modules outside the subset. ANY key
    /// here is refused by name at load (`TG-PART-004`) — this is
    /// how a transliteration names what it did not build instead
    /// of dropping it silently.
    #[serde(default)]
    pub extensions: serde_json::Map<String, serde_json::Value>,
}

const KNOWN_SHAPES: &[&str] = &["point", "sphere", "hemisphere", "circle", "cone", "box"];

impl ParticleSpec {
    pub fn from_json(text: &str) -> ParticleResult<ParticleSpec> {
        let value: serde_json::Value = serde_json::from_str(text)
            .map_err(|e| ParticleError::new("TG-PART-008", format!("malformed JSON: {e}")))?;
        // Named refusals run before structural decode so the
        // refusal names the thing, not a serde path.
        if let Some(kind) = value
            .get("shape")
            .and_then(|s| s.get("geometry"))
            .and_then(|g| g.get("kind"))
            .and_then(|k| k.as_str())
            && !KNOWN_SHAPES.contains(&kind)
        {
            return Err(ParticleError::new(
                "TG-PART-003",
                format!(
                    "shape kind '{kind}' is not in the built subset (point/sphere/hemisphere/circle/cone/box)"
                ),
            ));
        }
        if let Some(key) = value
            .get("extensions")
            .and_then(|e| e.as_object())
            .and_then(|ext| ext.keys().next())
        {
            // REFUSED_MODULES is the account of what is not
            // built; any extensions key refuses, by name.
            let _ = REFUSED_MODULES;
            return Err(ParticleError::new(
                "TG-PART-004",
                format!(
                    "module '{key}' is refused by name: not in the Yusha-proven subset built by torogao-particles/1"
                ),
            ));
        }
        let mut spec: ParticleSpec = serde_json::from_value(value)
            .map_err(|e| ParticleError::new("TG-PART-008", format!("spec does not decode: {e}")))?;
        spec.validate()?;
        // Normalise the direction once, at load.
        let d = spec.shape.direction;
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        spec.shape.direction = [d[0] / len, d[1] / len, d[2] / len];
        Ok(spec)
    }

    fn validate(&self) -> ParticleResult<()> {
        let bad = |msg: &str| ParticleError::new("TG-PART-002", msg.to_string());
        if self.format != FORMAT {
            return Err(ParticleError::new(
                "TG-PART-001",
                format!("format '{}' is not {FORMAT}", self.format),
            ));
        }
        if self.step_hz == 0 {
            return Err(bad("step_hz must be >= 1"));
        }
        if self.duration_frames == 0 {
            return Err(bad("duration_frames must be >= 1"));
        }
        if self.max_particles == 0 {
            return Err(bad("max_particles must be >= 1"));
        }
        if !self.emitter.rate_per_sec.is_finite() || self.emitter.rate_per_sec < 0.0 {
            return Err(bad("rate_per_sec must be finite and >= 0"));
        }
        if self.emitter.position.iter().any(|v| !v.is_finite()) {
            return Err(bad("emitter position must be finite"));
        }
        for b in &self.emitter.bursts {
            if b.frame >= self.duration_frames {
                return Err(ParticleError::new(
                    "TG-PART-006",
                    format!(
                        "burst frame {} is outside the {}-frame cycle",
                        b.frame, self.duration_frames
                    ),
                ));
            }
            if b.count == 0 {
                return Err(ParticleError::new(
                    "TG-PART-006",
                    "burst count must be >= 1",
                ));
            }
        }
        let d = self.shape.direction;
        if d.iter().any(|v| !v.is_finite()) || (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) == 0.0 {
            return Err(ParticleError::new(
                "TG-PART-007",
                "shape direction must be finite and non-zero",
            ));
        }
        if !(0.0..=180.0).contains(&self.shape.spread_deg) || !self.shape.spread_deg.is_finite() {
            return Err(bad("spread_deg must be in [0, 180]"));
        }
        if !(0.0..=1.0).contains(&self.shape.random_position_amount) {
            return Err(bad("random_position_amount must be in [0, 1]"));
        }
        match self.shape.geometry {
            ShapeGeometry::Sphere { radius }
            | ShapeGeometry::Hemisphere { radius }
            | ShapeGeometry::Circle { radius } => {
                if !radius.is_finite() || radius < 0.0 {
                    return Err(bad("shape radius must be finite and >= 0"));
                }
            }
            ShapeGeometry::Cone {
                angle_deg,
                radius,
                length,
            } => {
                if !(0.0..=180.0).contains(&angle_deg)
                    || !radius.is_finite()
                    || radius < 0.0
                    || !length.is_finite()
                    || length < 0.0
                {
                    return Err(bad("cone angle/radius/length out of band"));
                }
            }
            ShapeGeometry::Box { half_extents } => {
                if half_extents.iter().any(|v| !v.is_finite() || *v < 0.0) {
                    return Err(bad("box half_extents must be finite and >= 0"));
                }
            }
            ShapeGeometry::Point => {}
        }
        self.initial.lifetime_sec.check("lifetime_sec")?;
        self.initial.speed.check("speed")?;
        match self.initial.lifetime_sec {
            Range::Constant { value } if value <= 0.0 => {
                return Err(bad("lifetime_sec must be > 0"));
            }
            Range::Between { min, .. } if min <= 0.0 => {
                return Err(bad("lifetime_sec min must be > 0"));
            }
            _ => {}
        }
        match self.initial.speed {
            Range::Constant { value } if value < 0.0 => return Err(bad("speed must be >= 0")),
            Range::Between { min, .. } if min < 0.0 => return Err(bad("speed min must be >= 0")),
            _ => {}
        }
        if !self.initial.size.is_finite() || self.initial.size < 0.0 {
            return Err(bad("initial size must be finite and >= 0"));
        }
        if self.initial.color.iter().any(|v| !v.is_finite()) {
            return Err(bad("initial color must be finite"));
        }
        if !self.initial.gravity_modifier.is_finite()
            || !self.initial.damping.is_finite()
            || self.initial.damping < 0.0
        {
            return Err(bad(
                "gravity_modifier must be finite; damping finite and >= 0",
            ));
        }
        if let Some(v) = &self.velocity_over_life
            && (v.add.iter().any(|x| !x.is_finite()) || !v.speed_modifier.is_finite())
        {
            return Err(bad("velocity_over_life must be finite"));
        }
        if let Some(keys) = &self.size_over_life {
            check_keys(keys.iter().map(|(t, v)| (*t, *v)), "size_over_life")?;
        }
        if let Some(c) = &self.color_over_life {
            check_keys(
                c.color.iter().map(|(t, v)| (*t, v[0])),
                "color_over_life.color",
            )?;
            check_keys(c.alpha.iter().copied(), "color_over_life.alpha")?;
            if c.color
                .iter()
                .any(|(_, v)| v.iter().any(|x| !x.is_finite()))
                || c.alpha.iter().any(|(_, v)| !v.is_finite())
            {
                return Err(bad("color_over_life values must be finite"));
            }
        }
        if self.sprite.uv.iter().any(|v| !v.is_finite()) {
            return Err(bad("sprite uv must be finite"));
        }
        Ok(())
    }
}

fn check_keys<I: Iterator<Item = (f32, f32)>>(keys: I, what: &str) -> ParticleResult<()> {
    let keys: Vec<(f32, f32)> = keys.collect();
    if keys.is_empty() {
        return Err(ParticleError::new(
            "TG-PART-005",
            format!("{what}: key list must not be empty"),
        ));
    }
    for (i, (t, v)) in keys.iter().enumerate() {
        if !t.is_finite() || !v.is_finite() || !(0.0..=1.0).contains(t) {
            return Err(ParticleError::new(
                "TG-PART-005",
                format!("{what}: key {i} has t or value out of band"),
            ));
        }
        if i > 0 && t <= &keys[i - 1].0 {
            return Err(ParticleError::new(
                "TG-PART-005",
                format!("{what}: key times must be strictly increasing"),
            ));
        }
    }
    Ok(())
}

/// Piecewise-linear curve evaluation over pre-validated keys:
/// clamped at both ends, linear between.
pub(crate) fn eval_keys<T: Copy>(keys: &[(f32, T)], t: f32, lerp: impl Fn(T, T, f32) -> T) -> T {
    if t <= keys[0].0 {
        return keys[0].1;
    }
    for w in keys.windows(2) {
        if t <= w[1].0 {
            let span = w[1].0 - w[0].0;
            let f = if span > 0.0 { (t - w[0].0) / span } else { 0.0 };
            return lerp(w[0].1, w[1].1, f);
        }
    }
    keys[keys.len() - 1].1
}
