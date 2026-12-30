//! The natural-media stroke model (Grill Build 5, p5.brush
//! mechanism, clean-room): a stroke is a frozen spec — path
//! pieces (straight runs + arcs with a turn rate) walked by
//! spacing into instanced steps, a brush parameter record,
//! an arc-length pressure model, and a seed. Every random
//! influence is a hashed function of (seed, step index), so
//! replaying the spec reproduces the stroke exactly; this
//! module is the spec's one home, and `Op::BrushStroke`
//! carries it in the op log.
//!
//! Pressure has ONE formula home: this file. The shader
//! data assets under `assets/shaders/` carry the same
//! constants, and a unit test asserts the texts agree.
//!
//! Units: brush record fields are the grill's logical
//! units; `LOGICAL_TO_PX` converts weight/spacing to canvas
//! px at density 1. Scatter is relative to the tip
//! diameter. All pixel change is integer arithmetic at
//! composite time (the crate's determinism contract); the
//! mask accumulates in f32 from deterministic inputs in a
//! fixed step order, so the rounded result is stable.

use serde::{Deserialize, Serialize};

use crate::color::{Rgba, composite_over, lerp_rgba, mul255};
use crate::error::{PaintError, PaintResult};
use crate::layer::Layer;

/// Logical units per canvas px conversion for the brush
/// record's weight/spacing fields (grill data rows are in
/// logical units; the estate canvas is px).
pub const LOGICAL_TO_PX: f64 = 40.0;
/// Steps in one stroke: a bounded-work ceiling. A stroke
/// past this is refused whole, never truncated.
pub const STEPS_PER_STROKE_MAX: usize = 1_000_000;
/// Pieces in one stroke spec.
pub const PIECES_PER_STROKE_MAX: usize = 65_536;
/// Points in one custom pressure curve.
pub const CURVE_POINTS_MAX: usize = 16;
/// Entries in the sampled custom-curve table (the grill's
/// 257-entry table; the shader assets carry this number).
pub const PRESSURE_TABLE_LEN: usize = 257;
/// Bump exponent range: `2 * rr(3, 3.5)` in the grill, so
/// the exponent is `2 * (3 + 0.5 * u)` for a seed-derived
/// `u` in [0, 1).
pub const BUMP_EXPONENT_BASE: f64 = 3.0;
/// Bump exponent seed span (see `BUMP_EXPONENT_BASE`).
pub const BUMP_EXPONENT_SPAN: f64 = 0.5;
/// Bump half-width factor before the peak (wider rise).
pub const BUMP_ASYM_BEFORE: f64 = 1.2;
/// Bump half-width factor after the peak (steeper fall).
pub const BUMP_ASYM_AFTER: f64 = 0.8;
/// Custom-curve variation envelope defaults (grill):
/// stretch/offset/tilt/gain half-ranges.
pub const VARIATION_STRETCH: f64 = 0.08;
/// Variation envelope: offset half-range.
pub const VARIATION_OFFSET: f64 = 0.08;
/// Variation envelope: tilt half-range.
pub const VARIATION_TILT: f64 = 0.06;
/// Variation envelope: gain half-range.
pub const VARIATION_GAIN: f64 = 0.06;
/// Per-stroke Gaussian alpha modulation scale (grill:
/// `1 + gaussian(0, 0.1 * noise)`).
pub const ALPHA_NOISE_SCALE: f64 = 0.1;

// Hasher salts: one per derived quantity, so the streams
// can never alias.
const SALT_PEAK: u64 = 0xB001;
const SALT_EXPONENT: u64 = 0xB002;
const SALT_SCATTER_X: u64 = 0xB003;
const SALT_SCATTER_Y: u64 = 0xB004;
const SALT_GRAIN: u64 = 0xB005;
const SALT_ROTATE: u64 = 0xB006;
const SALT_ALPHA_A: u64 = 0xB007;
const SALT_ALPHA_B: u64 = 0xB008;
const SALT_VAR_STRETCH: u64 = 0xB009;
const SALT_VAR_OFFSET: u64 = 0xB00A;
const SALT_VAR_TILT: u64 = 0xB00B;
const SALT_VAR_GAIN: u64 = 0xB00C;

/// The hashed PRNG of the stroke model: splitmix64 over
/// (seed, step index, salt). Deterministic per seed on
/// every platform — no state, no clock, no thread order.
pub fn step_hash(seed: u64, step: u64, salt: u64) -> u64 {
    let mut z = seed
        .wrapping_add(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(step.wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add(salt.wrapping_mul(0x94D0_49BB_1331_11EB));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A uniform draw in [0, 1) from (seed, step, salt).
pub fn step_u01(seed: u64, step: u64, salt: u64) -> f64 {
    (step_hash(seed, step, salt) >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
}

/// One Gaussian draw (Box–Muller) from the stroke seed;
/// used once per stroke for the alpha modulation.
fn step_gaussian(seed: u64) -> f64 {
    let u1 = step_u01(seed, 0, SALT_ALPHA_A).max(1e-12);
    let u2 = step_u01(seed, 0, SALT_ALPHA_B);
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}

/// The brush family (grill `type`). Serialized as a
/// plain string, the crate's idiom for enums nested in
/// the op log (see `StampMode` in stroke.rs): the
/// internally tagged `Op` buffers its fields through
/// serde's content machinery, which plain-string enums
/// survive and derived enum forms do not (measured,
/// Grill Build 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrushType {
    /// Procedural soft dot.
    Default,
    /// Flat-nib stadium dot.
    Marker,
    /// Scattered fine dots.
    Spray,
    /// Textured stamp from a rasterised tip.
    Custom,
    /// Textured stamp from a tip image's alpha.
    Image,
}

/// How a stamp tip rotates per step. Plain-string
/// serde, like `BrushType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotateMode {
    /// Never rotates.
    None,
    /// Per-step hashed rotation.
    Random,
    /// Turns with the path's travel direction.
    Natural,
}

/// The flat-nib shape for marker brushes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkerTip {
    /// Nib direction, radians in canvas space.
    pub angle_rad: f64,
    /// Nib thickness as a fraction of the tip diameter,
    /// in (0, 1].
    pub thickness: f64,
}

/// A stamp tip texture: alpha is ink density (the grill's
/// `imageToWhite` rule — RGB forced white, alpha carries
/// the ink). Row-major, `width * height` entries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TipTexture {
    /// Tip width in texels, 1..=1024.
    pub width: u32,
    /// Tip height in texels, 1..=1024.
    pub height: u32,
    /// Ink density per texel, 0..=255.
    pub alpha: Vec<u8>,
}

/// An arc-length pressure model: a function of distance
/// along the stroke, evaluated here and nowhere else.
#[derive(Debug, Clone, PartialEq)]
pub enum PressureModel {
    /// `1 / (1 + |d'|^exponent)` around a seed-randomised
    /// peak, asymmetric half-widths, mapped into the
    /// brush's pressure range.
    Bump,
    /// A piecewise-linear user curve sampled into the
    /// 257-entry table, per-stroke warped inside the
    /// variation envelope.
    Custom {
        /// Curve points `[t, v]`, t ascending in [0, 1],
        /// v in [0, 1]; 2..=16 points.
        points: Vec<[f64; 2]>,
        /// Variation envelope scale, 0..=1 (0 = the curve
        /// exactly as authored).
        variation: f64,
    },
    /// Pressure = distance fraction (end caps).
    Linear,
}

/// The brush parameter record (grill `add()`): one data
/// shape for every brush, standard or authored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrushParams {
    /// Tip diameter, logical units.
    pub weight: f64,
    /// Scatter radius as a multiple of the tip diameter.
    pub scatter: f64,
    /// Edge hardness, 0..=1 (1 = hard edge).
    pub sharpness: f64,
    /// Per-step alpha grain, 0..=1.
    pub grain: f64,
    /// Stroke opacity, 0..=1.
    pub opacity: f64,
    /// Step pitch, logical units.
    pub spacing: f64,
    /// Low end of the pressure model's output range.
    pub pressure_min: f64,
    /// High end of the pressure model's output range.
    pub pressure_max: f64,
    /// The arc-length pressure model.
    pub pressure: PressureModel,
    /// Brush family.
    pub brush_type: BrushType,
    /// Stamp rotation mode.
    pub rotate: RotateMode,
    /// Flat-nib shape (marker brushes).
    pub marker_tip: Option<MarkerTip>,
    /// Tip texture (custom/image brushes).
    pub tip: Option<TipTexture>,
    /// Whole-stroke alpha noise scale multiplier.
    pub noise: f64,
}

/// One path piece of a stroke. Each piece carries its own
/// pressure envelope (start/end multipliers), which the
/// brush's pressure model output is multiplied by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathPiece {
    /// A straight run. Zero length is the end-cap piece:
    /// it emits steps only under the cap rule (see walk).
    Line {
        /// Start point, canvas px.
        from: [f64; 2],
        /// End point, canvas px.
        to: [f64; 2],
        /// Envelope multiplier at the start.
        pressure_start: f64,
        /// Envelope multiplier at the end.
        pressure_end: f64,
    },
    /// An arc: centre + radius, walked at `turn_rate`
    /// radians per px of arc length for `length` px.
    Arc {
        /// Centre, canvas px.
        center: [f64; 2],
        /// Radius, px, > 0.
        radius: f64,
        /// Angle of the start point, radians.
        start_angle: f64,
        /// Turn rate, radians per px (sign = direction).
        turn_rate: f64,
        /// Arc length, px, >= 0.
        length: f64,
        /// Envelope multiplier at the start.
        pressure_start: f64,
        /// Envelope multiplier at the end.
        pressure_end: f64,
    },
}

impl PathPiece {
    /// The piece's arc length in px.
    pub fn length(&self) -> f64 {
        match self {
            PathPiece::Line { from, to, .. } => {
                let dx = to[0] - from[0];
                let dy = to[1] - from[1];
                (dx * dx + dy * dy).sqrt()
            }
            PathPiece::Arc { length, .. } => *length,
        }
    }

    /// Point and heading at arc distance `d` into the
    /// piece (clamped to the piece), plus the envelope
    /// multiplier there.
    pub fn point_at(&self, d: f64) -> ([f64; 2], f64, f64) {
        let len = self.length();
        let t = if len > 0.0 {
            (d / len).clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self {
            PathPiece::Line {
                from,
                to,
                pressure_start,
                pressure_end,
            } => {
                let point = [
                    from[0] + (to[0] - from[0]) * t,
                    from[1] + (to[1] - from[1]) * t,
                ];
                let heading = (to[1] - from[1]).atan2(to[0] - from[0]);
                (
                    point,
                    heading,
                    pressure_start + (pressure_end - pressure_start) * t,
                )
            }
            PathPiece::Arc {
                center,
                radius,
                start_angle,
                turn_rate,
                pressure_start,
                pressure_end,
                ..
            } => {
                let angle = start_angle + turn_rate * d.clamp(0.0, len);
                let point = [
                    center[0] + radius * angle.cos(),
                    center[1] + radius * angle.sin(),
                ];
                // Heading is tangent: direction of travel.
                let sign = if *turn_rate < 0.0 { -1.0 } else { 1.0 };
                let heading = angle + sign * std::f64::consts::FRAC_PI_2;
                (
                    point,
                    heading,
                    pressure_start + (pressure_end - pressure_start) * t,
                )
            }
        }
    }

    /// The piece's envelope endpoints.
    fn envelope(&self) -> (f64, f64) {
        match self {
            PathPiece::Line {
                pressure_start,
                pressure_end,
                ..
            }
            | PathPiece::Arc {
                pressure_start,
                pressure_end,
                ..
            } => (*pressure_start, *pressure_end),
        }
    }
}

/// A frozen stroke spec: the `Op::BrushStroke` payload.
/// Pieces + brush record + seed + colour; replaying it
/// through the walk and raster below reproduces the
/// stroke exactly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrokeSpec {
    /// Path pieces, in stroke order.
    pub pieces: Vec<PathPiece>,
    /// The brush parameter record.
    pub brush: BrushParams,
    /// Stroke seed: every random influence derives from
    /// (seed, step index).
    pub seed: u64,
    /// Ink colour; alpha multiplies the stroke's deposit.
    pub color: Rgba,
    /// Optional affine transform `[a, b, c, d, e, f]`
    /// applied to piece geometry at walk time. A singular
    /// transform is refused by name at validation.
    pub transform: Option<[f64; 6]>,
}

// ---- serde forms -------------------------------------------------
//
// Manual impls for the four enums, for the reason named
// on `BrushType`: the op log's internally tagged `Op`
// buffers nested values through serde's content
// machinery, and the forms that survive that buffering
// in RON are plain strings (unit variants) and
// single-key maps (struct variants). These impls are
// also the canonical JSON form the ardor surface shares:
// `"Bump"`, `{"Custom": {...}}`, `{"Line": {...}}`.

macro_rules! string_enum_serde {
    ($ty:ty, $(($variant:ident, $name:literal)),+ $(,)?) => {
        impl Serialize for $ty {
            fn serialize<S: serde::Serializer>(
                &self,
                serializer: S,
            ) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(match self {
                    $(<$ty>::$variant => $name,)+
                })
            }
        }

        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(
                deserializer: D,
            ) -> Result<$ty, D::Error> {
                struct Visitor;
                impl serde::de::Visitor<'_> for Visitor {
                    type Value = $ty;

                    fn expecting(
                        &self,
                        formatter: &mut std::fmt::Formatter,
                    ) -> std::fmt::Result {
                        formatter.write_str("a named variant string")
                    }

                    fn visit_str<E: serde::de::Error>(
                        self,
                        value: &str,
                    ) -> Result<$ty, E> {
                        match value {
                            $($name => Ok(<$ty>::$variant),)+
                            other => Err(E::custom(format!(
                                "unknown variant {other:?}"
                            ))),
                        }
                    }
                }
                deserializer.deserialize_str(Visitor)
            }
        }
    };
}

string_enum_serde!(
    BrushType,
    (Default, "Default"),
    (Marker, "Marker"),
    (Spray, "Spray"),
    (Custom, "Custom"),
    (Image, "Image"),
);

string_enum_serde!(
    RotateMode,
    (None, "None"),
    (Random, "Random"),
    (Natural, "Natural"),
);

/// The `Line` variant's field body (serde form only).
#[derive(Serialize, Deserialize)]
struct LineBody {
    from: [f64; 2],
    to: [f64; 2],
    pressure_start: f64,
    pressure_end: f64,
}

/// The `Arc` variant's field body (serde form only).
#[derive(Serialize, Deserialize)]
struct ArcBody {
    center: [f64; 2],
    radius: f64,
    start_angle: f64,
    turn_rate: f64,
    length: f64,
    pressure_start: f64,
    pressure_end: f64,
}

/// The `Custom` pressure variant's field body.
#[derive(Serialize, Deserialize)]
struct CustomBody {
    points: Vec<[f64; 2]>,
    variation: f64,
}

impl Serialize for PathPiece {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(1))?;
        match self {
            PathPiece::Line {
                from,
                to,
                pressure_start,
                pressure_end,
            } => map.serialize_entry(
                "Line",
                &LineBody {
                    from: *from,
                    to: *to,
                    pressure_start: *pressure_start,
                    pressure_end: *pressure_end,
                },
            )?,
            PathPiece::Arc {
                center,
                radius,
                start_angle,
                turn_rate,
                length,
                pressure_start,
                pressure_end,
            } => map.serialize_entry(
                "Arc",
                &ArcBody {
                    center: *center,
                    radius: *radius,
                    start_angle: *start_angle,
                    turn_rate: *turn_rate,
                    length: *length,
                    pressure_start: *pressure_start,
                    pressure_end: *pressure_end,
                },
            )?,
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for PathPiece {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<PathPiece, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = PathPiece;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a single-key path piece map")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<PathPiece, A::Error> {
                use serde::de::Error;
                let key: String = access
                    .next_key()?
                    .ok_or_else(|| A::Error::custom("empty path piece map"))?;
                match key.as_str() {
                    "Line" => {
                        let body: LineBody = access.next_value()?;
                        Ok(PathPiece::Line {
                            from: body.from,
                            to: body.to,
                            pressure_start: body.pressure_start,
                            pressure_end: body.pressure_end,
                        })
                    }
                    "Arc" => {
                        let body: ArcBody = access.next_value()?;
                        Ok(PathPiece::Arc {
                            center: body.center,
                            radius: body.radius,
                            start_angle: body.start_angle,
                            turn_rate: body.turn_rate,
                            length: body.length,
                            pressure_start: body.pressure_start,
                            pressure_end: body.pressure_end,
                        })
                    }
                    other => Err(A::Error::custom(format!(
                        "unknown path piece kind {other:?}"
                    ))),
                }
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

impl Serialize for PressureModel {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            PressureModel::Bump => serializer.serialize_str("Bump"),
            PressureModel::Linear => serializer.serialize_str("Linear"),
            PressureModel::Custom { points, variation } => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry(
                    "Custom",
                    &CustomBody {
                        points: points.clone(),
                        variation: *variation,
                    },
                )?;
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for PressureModel {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<PressureModel, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = PressureModel;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a pressure model name or single-key map")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<PressureModel, E> {
                match value {
                    "Bump" => Ok(PressureModel::Bump),
                    "Linear" => Ok(PressureModel::Linear),
                    other => Err(E::custom(format!("unknown pressure model {other:?}"))),
                }
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<PressureModel, A::Error> {
                use serde::de::Error;
                let key: String = access
                    .next_key()?
                    .ok_or_else(|| A::Error::custom("empty pressure model map"))?;
                match key.as_str() {
                    "Custom" => {
                        let body: CustomBody = access.next_value()?;
                        Ok(PressureModel::Custom {
                            points: body.points,
                            variation: body.variation,
                        })
                    }
                    other => Err(A::Error::custom(format!(
                        "unknown pressure model {other:?}"
                    ))),
                }
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

impl StrokeSpec {
    /// Total arc length of the path, px.
    pub fn total_length(&self) -> f64 {
        self.pieces.iter().map(PathPiece::length).sum()
    }

    /// The step pitch in px at density 1.
    pub fn pitch_px(&self) -> f64 {
        self.brush.spacing * LOGICAL_TO_PX
    }

    /// The tip diameter in px at density 1.
    pub fn diameter_px(&self) -> f64 {
        self.brush.weight * LOGICAL_TO_PX
    }

    /// The number of steps the walk emits (the cap rule:
    /// each non-empty piece emits `round(len / pitch)`
    /// steps at offsets `(k + 0.5) * pitch`-style centres —
    /// see `walk_steps`; zero-length pieces emit the cap
    /// steps of `cap_steps`). Refuses past the step cap.
    pub fn count_steps(&self) -> PaintResult<usize> {
        let pitch = self.pitch_px();
        let mut total: usize = 0;
        for piece in &self.pieces {
            let len = piece.length();
            let n = if len <= 0.0 {
                cap_steps(&self.brush)
            } else {
                // A positive-length piece always emits at
                // least one step.
                ((len / pitch).round() as usize).max(1)
            };
            total = total.saturating_add(n);
            if total > STEPS_PER_STROKE_MAX {
                return Err(PaintError::limit(
                    "brush stroke steps",
                    total as u64,
                    STEPS_PER_STROKE_MAX as u64,
                ));
            }
        }
        if total == 0 {
            // A stroke of only empty pieces still lands one
            // step at its start point (handled by name: the
            // degenerate dot), never a silent no-op.
            total = 1;
        }
        Ok(total)
    }
}

/// Steps a zero-length (end-cap) piece emits: marker,
/// custom and image brushes soak a spot where the nib
/// rests (grill: 9 stamps); other types emit 1.
pub fn cap_steps(brush: &BrushParams) -> usize {
    match brush.brush_type {
        BrushType::Marker | BrushType::Custom | BrushType::Image => 9,
        BrushType::Default | BrushType::Spray => 1,
    }
}

/// The 11 standard brushes as data rows in the brush
/// parameter space (grill §1: charcoal weight 0.35 /
/// scatter 1.5 / spacing 0.03; spray type spray, scatter
/// 6, spacing 0.5; fields the grill does not name carry
/// this build's defaults, recorded here).
pub fn standard_brushes() -> Vec<(String, BrushParams)> {
    fn base(
        weight: f64,
        scatter: f64,
        sharpness: f64,
        grain: f64,
        spacing: f64,
        brush_type: BrushType,
    ) -> BrushParams {
        BrushParams {
            weight,
            scatter,
            sharpness,
            grain,
            opacity: 1.0,
            spacing,
            pressure_min: 0.0,
            pressure_max: 1.0,
            pressure: PressureModel::Bump,
            brush_type,
            rotate: RotateMode::None,
            marker_tip: None,
            tip: None,
            noise: 0.0,
        }
    }
    let mut marker = base(1.2, 0.0, 0.9, 0.05, 0.10, BrushType::Marker);
    marker.marker_tip = Some(MarkerTip {
        angle_rad: 0.6,
        thickness: 0.35,
    });
    vec![
        (
            "pen".into(),
            base(0.25, 0.0, 0.95, 0.05, 0.05, BrushType::Default),
        ),
        (
            "rotring".into(),
            base(0.18, 0.0, 1.0, 0.0, 0.04, BrushType::Default),
        ),
        (
            "2B".into(),
            base(0.45, 0.15, 0.55, 0.45, 0.06, BrushType::Default),
        ),
        (
            "HB".into(),
            base(0.35, 0.08, 0.7, 0.3, 0.05, BrushType::Default),
        ),
        (
            "2H".into(),
            base(0.3, 0.05, 0.8, 0.2, 0.05, BrushType::Default),
        ),
        (
            "cpencil".into(),
            base(0.4, 0.2, 0.5, 0.55, 0.06, BrushType::Default),
        ),
        (
            "pastel".into(),
            base(0.8, 0.5, 0.3, 0.6, 0.08, BrushType::Default),
        ),
        (
            "crayon".into(),
            base(0.7, 0.4, 0.35, 0.65, 0.08, BrushType::Default),
        ),
        (
            "charcoal".into(),
            base(0.35, 1.5, 0.25, 0.7, 0.03, BrushType::Default),
        ),
        (
            "spray".into(),
            base(0.9, 6.0, 0.1, 0.2, 0.5, BrushType::Spray),
        ),
        ("marker".into(), marker),
    ]
}

/// Look up one standard brush by name.
pub fn standard_brush(name: &str) -> Option<BrushParams> {
    standard_brushes()
        .into_iter()
        .find(|(held, _)| held == name)
        .map(|(_, brush)| brush)
}

/// The bump model's seed-derived peak position (fraction
/// of total length) — randomised per stroke from the
/// seed, in [0.25, 0.75).
pub fn bump_peak_fraction(seed: u64) -> f64 {
    0.25 + 0.5 * step_u01(seed, 0, SALT_PEAK)
}

/// The bump model's seed-derived exponent.
pub fn bump_exponent(seed: u64) -> f64 {
    2.0 * (BUMP_EXPONENT_BASE + BUMP_EXPONENT_SPAN * step_u01(seed, 0, SALT_EXPONENT))
}

/// Sample a piecewise-linear curve into the 257-entry
/// table. Points are validated before this runs; the
/// table is the only form the walk reads.
pub fn sample_curve_table(points: &[[f64; 2]]) -> [f64; PRESSURE_TABLE_LEN] {
    let mut table = [0.0f64; PRESSURE_TABLE_LEN];
    for (i, entry) in table.iter_mut().enumerate() {
        let t = i as f64 / (PRESSURE_TABLE_LEN - 1) as f64;
        *entry = eval_curve(points, t);
    }
    table
}

/// Piecewise-linear evaluation of a validated curve.
fn eval_curve(points: &[[f64; 2]], t: f64) -> f64 {
    if t <= points[0][0] {
        return points[0][1];
    }
    for pair in points.windows(2) {
        let (t0, v0) = (pair[0][0], pair[0][1]);
        let (t1, v1) = (pair[1][0], pair[1][1]);
        if t <= t1 {
            if t1 <= t0 {
                return v1;
            }
            return v0 + (v1 - v0) * ((t - t0) / (t1 - t0));
        }
    }
    points[points.len() - 1][1]
}

/// The pressure model's raw output at arc distance `d`
/// of a stroke `total` px long, before the brush's
/// pressure range mapping and the path envelope. THE
/// formula home: bump and custom live here only.
pub fn pressure_model_at(model: &PressureModel, seed: u64, d: f64, total: f64) -> f64 {
    if total <= 0.0 {
        return 1.0;
    }
    match model {
        PressureModel::Linear => (d / total).clamp(0.0, 1.0),
        PressureModel::Bump => {
            let peak = bump_peak_fraction(seed) * total;
            let exponent = bump_exponent(seed);
            let half_width = if d < peak {
                BUMP_ASYM_BEFORE * peak
            } else {
                BUMP_ASYM_AFTER * (total - peak)
            };
            if half_width <= 0.0 {
                return if (d - peak).abs() < f64::EPSILON {
                    1.0
                } else {
                    0.0
                };
            }
            let x = (d - peak) / half_width;
            1.0 / (1.0 + x.abs().powf(exponent))
        }
        PressureModel::Custom { points, variation } => {
            let table = sample_curve_table(points);
            let t = (d / total).clamp(0.0, 1.0);
            let stretch = 1.0
                + variation * VARIATION_STRETCH * (2.0 * step_u01(seed, 0, SALT_VAR_STRETCH) - 1.0);
            let offset =
                variation * VARIATION_OFFSET * (2.0 * step_u01(seed, 0, SALT_VAR_OFFSET) - 1.0);
            let tilt = variation * VARIATION_TILT * (2.0 * step_u01(seed, 0, SALT_VAR_TILT) - 1.0);
            let gain =
                1.0 + variation * VARIATION_GAIN * (2.0 * step_u01(seed, 0, SALT_VAR_GAIN) - 1.0);
            let warped_t = (t * stretch + offset).clamp(0.0, 1.0);
            let at = warped_t * (PRESSURE_TABLE_LEN - 1) as f64;
            let lo = at.floor() as usize;
            let hi = (lo + 1).min(PRESSURE_TABLE_LEN - 1);
            let frac = at - lo as f64;
            let value = table[lo] + (table[hi] - table[lo]) * frac;
            (value * gain + tilt * (t - 0.5)).clamp(0.0, 1.0)
        }
    }
}

/// Full pressure at arc distance `d`: the model output
/// mapped into the brush's [pressure_min, pressure_max]
/// range, multiplied by the path envelope at `d`.
pub fn pressure_at(spec: &StrokeSpec, d: f64) -> f64 {
    let total = spec.total_length();
    let raw = pressure_model_at(&spec.brush.pressure, spec.seed, d, total);
    let mapped =
        spec.brush.pressure_min + (spec.brush.pressure_max - spec.brush.pressure_min) * raw;
    // Walk the pieces to find the envelope at d.
    let mut rest = d;
    let mut envelope = 1.0;
    let last = spec.pieces.len().saturating_sub(1);
    for (i, piece) in spec.pieces.iter().enumerate() {
        let len = piece.length();
        if rest <= len || i == last {
            envelope = piece.point_at(rest.min(len)).2;
            break;
        }
        rest -= len;
    }
    (mapped * envelope).clamp(0.0, 1.0)
}

/// Validate a stroke spec fully, ahead of any work.
/// Every refusal names its cause.
pub fn validate_spec(spec: &StrokeSpec) -> PaintResult<()> {
    let brush = &spec.brush;
    if spec.pieces.is_empty() {
        return Err(PaintError::invalid("brush stroke carries no path pieces"));
    }
    if spec.pieces.len() > PIECES_PER_STROKE_MAX {
        return Err(PaintError::limit(
            "brush stroke pieces",
            spec.pieces.len() as u64,
            PIECES_PER_STROKE_MAX as u64,
        ));
    }
    for piece in &spec.pieces {
        let (start_env, end_env) = piece.envelope();
        for (label, value) in [
            ("pressure envelope start", start_env),
            ("pressure envelope end", end_env),
        ] {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return Err(PaintError::invalid(format!(
                    "{label} {value} is outside [0, 1]"
                )));
            }
        }
        match piece {
            PathPiece::Line { from, to, .. } => {
                for value in [from[0], from[1], to[0], to[1]] {
                    if !value.is_finite() {
                        return Err(PaintError::invalid("line piece coordinate is not finite"));
                    }
                }
            }
            PathPiece::Arc {
                center,
                radius,
                start_angle,
                turn_rate,
                length,
                ..
            } => {
                for value in [center[0], center[1], *start_angle, *turn_rate] {
                    if !value.is_finite() {
                        return Err(PaintError::invalid("arc piece value is not finite"));
                    }
                }
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(PaintError::invalid(format!(
                        "arc radius {radius} is not positive"
                    )));
                }
                if !length.is_finite() || *length < 0.0 {
                    return Err(PaintError::invalid(format!(
                        "arc length {length} is negative"
                    )));
                }
            }
        }
    }
    for (label, value, lo, hi) in [
        ("brush weight", brush.weight, 0.0, 64.0),
        ("brush scatter", brush.scatter, 0.0, 64.0),
        ("brush sharpness", brush.sharpness, 0.0, 1.0),
        ("brush grain", brush.grain, 0.0, 1.0),
        ("brush opacity", brush.opacity, 0.0, 1.0),
        ("brush spacing", brush.spacing, 0.0, 64.0),
        ("brush pressure_min", brush.pressure_min, 0.0, 1.0),
        ("brush pressure_max", brush.pressure_max, 0.0, 1.0),
        ("brush noise", brush.noise, 0.0, 4.0),
    ] {
        if !value.is_finite()
            || value < lo
            || value > hi
            || (label == "brush weight" && value <= 0.0)
            || (label == "brush spacing" && value <= 0.0)
        {
            return Err(PaintError::invalid(format!(
                "{label} {value} is outside its range"
            )));
        }
    }
    if brush.pressure_min > brush.pressure_max {
        return Err(PaintError::invalid(
            "brush pressure_min exceeds pressure_max",
        ));
    }
    match &brush.pressure {
        PressureModel::Bump | PressureModel::Linear => {}
        PressureModel::Custom { points, variation } => {
            if points.len() < 2 || points.len() > CURVE_POINTS_MAX {
                return Err(PaintError::limit(
                    "pressure curve points",
                    points.len() as u64,
                    CURVE_POINTS_MAX as u64,
                ));
            }
            if !variation.is_finite() || !(0.0..=1.0).contains(variation) {
                return Err(PaintError::invalid(format!(
                    "pressure curve variation {variation} is outside [0, 1]"
                )));
            }
            let mut prev_t = f64::NEG_INFINITY;
            for point in points {
                let (t, v) = (point[0], point[1]);
                if !t.is_finite()
                    || !v.is_finite()
                    || !(0.0..=1.0).contains(&t)
                    || !(0.0..=1.0).contains(&v)
                {
                    return Err(PaintError::invalid(format!(
                        "pressure curve point [{t}, {v}] is out of range: t and v must lie in [0, 1]"
                    )));
                }
                if t <= prev_t {
                    return Err(PaintError::invalid(
                        "pressure curve point t values must strictly ascend",
                    ));
                }
                prev_t = t;
            }
        }
    }
    if let Some(tip) = &brush.marker_tip {
        if !tip.angle_rad.is_finite()
            || !tip.thickness.is_finite()
            || tip.thickness <= 0.0
            || tip.thickness > 1.0
        {
            return Err(PaintError::invalid(
                "marker tip thickness is outside (0, 1] or angle is not finite",
            ));
        }
    }
    match brush.brush_type {
        BrushType::Custom | BrushType::Image => {
            let tip = brush
                .tip
                .as_ref()
                .ok_or_else(|| PaintError::invalid("custom/image brush carries no tip texture"))?;
            if tip.width == 0 || tip.width > 1024 || tip.height == 0 || tip.height > 1024 {
                return Err(PaintError::limit(
                    "tip texture dimension",
                    u64::from(tip.width.max(tip.height)),
                    1024,
                ));
            }
            if tip.alpha.len() != (tip.width * tip.height) as usize {
                return Err(PaintError::invalid(
                    "tip texture alpha length does not match its dimensions",
                ));
            }
        }
        _ => {}
    }
    if let Some(m) = &spec.transform {
        for value in m {
            if !value.is_finite() {
                return Err(PaintError::invalid("stroke transform is not finite"));
            }
        }
        let det = m[0] * m[3] - m[1] * m[2];
        if det == 0.0 {
            return Err(PaintError::invalid(
                "singular stroke transform: determinant is zero",
            ));
        }
    }
    spec.count_steps()?;
    Ok(())
}

/// One walked step: everything the raster needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    /// Centre x, canvas px (density-1 space).
    pub x: f64,
    /// Centre y, canvas px.
    pub y: f64,
    /// Heading, radians.
    pub heading: f64,
    /// Full pressure at this step, 0..=1.
    pub pressure: f64,
    /// Global step index (the PRNG's second input).
    pub index: u64,
    /// True for end-cap steps (zero-length pieces and the
    /// degenerate dot): pressure comes from the linear cap
    /// ramp, not the stroke model.
    pub cap: bool,
    /// Cap ramp fraction for cap steps (0..=1).
    pub cap_t: f64,
}

/// Walk a validated spec into steps. Deterministic: the
/// same spec always yields the same steps.
pub fn walk_steps(spec: &StrokeSpec) -> PaintResult<Vec<Step>> {
    validate_spec(spec)?;
    let pitch = spec.pitch_px();
    let mut steps: Vec<Step> = Vec::new();
    let mut index: u64 = 0;
    let mut base_d = 0.0f64;
    for piece in &spec.pieces {
        let len = piece.length();
        if len <= 0.0 {
            // End cap: stamps at the piece's point with a
            // linear pressure ramp (grill cap rule).
            let n = cap_steps(&spec.brush);
            let (point, heading, _) = piece.point_at(0.0);
            for k in 0..n {
                let cap_t = if n > 1 {
                    k as f64 / (n - 1) as f64
                } else {
                    1.0
                };
                steps.push(Step {
                    x: point[0],
                    y: point[1],
                    heading,
                    pressure: cap_t,
                    index,
                    cap: true,
                    cap_t,
                });
                index += 1;
            }
            continue;
        }
        let n = ((len / pitch).round() as usize).max(1);
        for k in 0..n {
            let d_local = (k as f64 + 0.5) * (len / n as f64);
            let (point, heading, _) = piece.point_at(d_local);
            steps.push(Step {
                x: point[0],
                y: point[1],
                heading,
                pressure: pressure_at(spec, base_d + d_local),
                index,
                cap: false,
                cap_t: 0.0,
            });
            index += 1;
        }
        base_d += len;
    }
    if steps.is_empty() {
        // Degenerate stroke (every piece empty, non-cap
        // brush): one dot at the first piece's start.
        let (point, heading, _) = spec.pieces[0].point_at(0.0);
        steps.push(Step {
            x: point[0],
            y: point[1],
            heading,
            pressure: pressure_at(spec, 0.0),
            index: 0,
            cap: true,
            cap_t: 1.0,
        });
    }
    Ok(apply_transform(spec, steps))
}

/// Apply the spec's optional affine transform to walked
/// step positions and headings.
fn apply_transform(spec: &StrokeSpec, mut steps: Vec<Step>) -> Vec<Step> {
    let Some(m) = &spec.transform else {
        return steps;
    };
    for step in &mut steps {
        let (x, y) = (step.x, step.y);
        step.x = m[0] * x + m[1] * y + m[4];
        step.y = m[2] * x + m[3] * y + m[5];
        let (hx, hy) = (step.heading.cos(), step.heading.sin());
        step.heading = (m[2] * hx + m[3] * hy).atan2(m[0] * hx + m[1] * hy);
    }
    steps
}

/// The stroke's bounding box in canvas px, inflated by
/// the tip radius and scatter reach. Pre-flight
/// accounting shares this with the document.
pub fn stroke_bbox(spec: &StrokeSpec) -> (f64, f64, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut grow = |x: f64, y: f64, spec: &StrokeSpec| {
        let (x, y) = match &spec.transform {
            Some(m) => (m[0] * x + m[1] * y + m[4], m[2] * x + m[3] * y + m[5]),
            None => (x, y),
        };
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    };
    for piece in &spec.pieces {
        match piece {
            PathPiece::Line { from, to, .. } => {
                grow(from[0], from[1], spec);
                grow(to[0], to[1], spec);
            }
            PathPiece::Arc { center, radius, .. } => {
                grow(center[0] - radius, center[1] - radius, spec);
                grow(center[0] + radius, center[1] + radius, spec);
            }
        }
    }
    let reach = spec.diameter_px() * (0.5 + spec.brush.scatter);
    (min_x - reach, min_y - reach, max_x + reach, max_y + reach)
}

/// The base per-step alpha (before grain/scatter jitter):
/// the grill's alpha rule — `default`/`spray` use opacity
/// directly; other types divide by `min(weight, 1.3)` —
/// times the whole-stroke Gaussian modulation.
pub fn stroke_alpha_factor(spec: &StrokeSpec) -> f64 {
    let brush = &spec.brush;
    let base = match brush.brush_type {
        BrushType::Default | BrushType::Spray => brush.opacity,
        _ => brush.opacity / brush.weight.min(1.3),
    };
    let modulation = 1.0 + step_gaussian(spec.seed) * ALPHA_NOISE_SCALE * brush.noise;
    (base * modulation).clamp(0.0, 1.0)
}

/// Render a stroke spec into `layer` at pixel density
/// `density` (1..=3): walk the steps, accumulate ink into
/// a bbox-local f32 mask (dots or stamps path), then ONE
/// composite pass with plain alpha-over (lock-alpha
/// preserving, like stamp deposit). Returns the mask's
/// total ink (sum of clamped mask values) for density
/// accounting in gates.
pub fn render_stroke(
    layer: &mut Layer,
    spec: &StrokeSpec,
    width: u32,
    height: u32,
    density: u32,
) -> PaintResult<f64> {
    validate_spec(spec)?;
    if !(1..=3).contains(&density) {
        return Err(PaintError::invalid(format!(
            "pixel density {density} is outside 1..=3"
        )));
    }
    let steps = walk_steps(spec)?;
    let dens = f64::from(density);
    let (bx0, by0, bx1, by1) = stroke_bbox(spec);
    let x0 = ((bx0 * dens).floor() as i64).max(0);
    let y0 = ((by0 * dens).floor() as i64).max(0);
    let x1 = ((bx1 * dens).ceil() as i64).min(i64::from(width) * i64::from(density) - 1);
    let y1 = ((by1 * dens).ceil() as i64).min(i64::from(height) * i64::from(density) - 1);
    if x1 < x0 || y1 < y0 {
        return Ok(0.0);
    }
    let mw = (x1 - x0 + 1) as usize;
    let mh = (y1 - y0 + 1) as usize;
    let mut mask = vec![0.0f32; mw * mh];
    let alpha_factor = stroke_alpha_factor(spec) as f32;
    // Density invariance mechanism: the walk is in
    // density-1 space (step count and pitch do not change
    // with density); only the raster resolution scales, so
    // per-cell coverage is resolution-independent up to
    // discretization.
    for step in &steps {
        accumulate_step(&mut mask, mw, mh, x0, y0, spec, step, dens, alpha_factor);
    }
    // One composite pass per colour. Density cells fold
    // back onto density-1 pixels by mean coverage.
    let cells_per_px = (density * density) as usize;
    let mut total_ink = 0.0f64;
    let px0 = x0 / i64::from(density);
    let py0 = y0 / i64::from(density);
    let px1 = x1 / i64::from(density);
    let py1 = y1 / i64::from(density);
    for gy in py0..=py1 {
        for gx in px0..=px1 {
            if gx < 0 || gy < 0 || gx >= i64::from(width) || gy >= i64::from(height) {
                continue;
            }
            let mut sum = 0.0f32;
            for cy in 0..i64::from(density) {
                for cx in 0..i64::from(density) {
                    let mx = gx * i64::from(density) + cx - x0;
                    let my = gy * i64::from(density) + cy - y0;
                    if mx >= 0 && my >= 0 && (mx as usize) < mw && (my as usize) < mh {
                        sum += mask[my as usize * mw + mx as usize].clamp(0.0, 1.0);
                    }
                }
            }
            let mean = sum / cells_per_px as f32;
            if mean <= 0.0 {
                continue;
            }
            total_ink += f64::from(mean);
            let (x, y) = (gx as u32, gy as u32);
            let strength = (mean * 255.0).round() as u8;
            let dest = layer.pixel(x, y);
            let out = if layer.lock_alpha {
                if dest[3] == 0 {
                    continue;
                }
                let mut mixed = lerp_rgba(spec.color, dest, strength);
                mixed[3] = dest[3];
                mixed
            } else {
                let s = mul255(u32::from(strength), u32::from(spec.color[3])) as u8;
                composite_over([spec.color[0], spec.color[1], spec.color[2], s], dest)
            };
            if out != dest {
                layer.set_pixel(x, y, out);
            }
        }
    }
    Ok(total_ink)
}

/// Accumulate one step into the mask (dots or stamps).
#[allow(clippy::too_many_arguments)]
fn accumulate_step(
    mask: &mut [f32],
    mw: usize,
    mh: usize,
    x0: i64,
    y0: i64,
    spec: &StrokeSpec,
    step: &Step,
    dens: f64,
    alpha_factor: f32,
) {
    let brush = &spec.brush;
    let seed = spec.seed;
    // Scatter: hashed offset within scatter * diameter.
    let scatter_r = brush.scatter * spec.diameter_px() * dens;
    let sx = if scatter_r > 0.0 {
        (2.0 * step_u01(seed, step.index, SALT_SCATTER_X) - 1.0) * scatter_r
    } else {
        0.0
    };
    let sy = if scatter_r > 0.0 {
        (2.0 * step_u01(seed, step.index, SALT_SCATTER_Y) - 1.0) * scatter_r
    } else {
        0.0
    };
    let cx = step.x * dens + sx;
    let cy = step.y * dens + sy;
    // Grain: per-step alpha jitter.
    let grain_factor =
        1.0 - brush.grain as f32 * (step_u01(seed, step.index, SALT_GRAIN) as f32 - 0.5);
    let pressure = if step.cap {
        // Cap steps soak: ramp pressure at 8x alpha for
        // marker-class brushes (the grill's cap rule).
        step.cap_t
    } else {
        step.pressure
    };
    let mut step_alpha = alpha_factor * grain_factor * pressure as f32;
    if step.cap
        && matches!(
            brush.brush_type,
            BrushType::Marker | BrushType::Custom | BrushType::Image
        )
    {
        step_alpha *= 8.0;
    }
    if step_alpha <= 0.0 {
        return;
    }
    match brush.brush_type {
        BrushType::Custom | BrushType::Image => {
            accumulate_stamp(mask, mw, mh, x0, y0, spec, step, cx, cy, dens, step_alpha);
        }
        _ => {
            accumulate_dot(mask, mw, mh, x0, y0, spec, step, cx, cy, dens, step_alpha);
        }
    }
}

/// The dots path: procedural soft dot; marker brushes use
/// the flat-nib stadium SDF; spray uses a small hard dot.
#[allow(clippy::too_many_arguments)]
fn accumulate_dot(
    mask: &mut [f32],
    mw: usize,
    mh: usize,
    x0: i64,
    y0: i64,
    spec: &StrokeSpec,
    step: &Step,
    cx: f64,
    cy: f64,
    dens: f64,
    step_alpha: f32,
) {
    let brush = &spec.brush;
    let diameter = spec.diameter_px() * dens;
    let (radius, hard) = match brush.brush_type {
        BrushType::Spray => ((diameter * 0.12).max(1.0), true),
        _ => (
            diameter * (0.25 + 0.75 * step.pressure.max(0.05)) / 2.0,
            false,
        ),
    };
    let nib = if brush.brush_type == BrushType::Marker {
        brush.marker_tip
    } else {
        None
    };
    let reach = radius.max(diameter / 2.0);
    let ix0 = ((cx - reach).floor() as i64).max(x0);
    let iy0 = ((cy - reach).floor() as i64).max(y0);
    let ix1 = ((cx + reach).ceil() as i64).min(x0 + mw as i64 - 1);
    let iy1 = ((cy + reach).ceil() as i64).min(y0 + mh as i64 - 1);
    if ix1 < ix0 || iy1 < iy0 {
        return;
    }
    let edge = if hard {
        0.05
    } else {
        1.0 - brush.sharpness * 0.95
    };
    for iy in iy0..=iy1 {
        for ix in ix0..=ix1 {
            let dx = ix as f64 + 0.5 - cx;
            let dy = iy as f64 + 0.5 - cy;
            let f = if let Some(tip) = nib {
                // Stadium SDF: distance to the nib segment
                // minus the nib half-thickness, normalized
                // by the tip radius.
                let half_len = diameter / 2.0;
                let (ca, sa) = (tip.angle_rad.cos(), tip.angle_rad.sin());
                let along = dx * ca + dy * sa;
                let across = -dx * sa + dy * ca;
                let clamped = along.clamp(-half_len, half_len);
                let ddx = along - clamped;
                let dist = (ddx * ddx + across * across).sqrt() - tip.thickness * diameter / 2.0;
                let norm = tip.thickness * diameter / 2.0;
                if norm > 0.0 { dist / norm } else { dist }
            } else {
                ((dx * dx + dy * dy).sqrt() / radius.max(1e-9)) - 1.0
            };
            let a = if f >= edge {
                0.0
            } else if f <= -edge {
                1.0
            } else {
                let t = (edge - f) / (2.0 * edge);
                t * t * (3.0 - 2.0 * t)
            };
            if a > 0.0 {
                let at = ((iy - y0) as usize) * mw + (ix - x0) as usize;
                let add = step_alpha * a as f32;
                mask[at] = mask[at] + add * (1.0 - mask[at].min(1.0));
            }
        }
    }
}

/// The stamps path: one textured quad per step; the tip
/// texture's alpha is the ink density.
#[allow(clippy::too_many_arguments)]
fn accumulate_stamp(
    mask: &mut [f32],
    mw: usize,
    mh: usize,
    x0: i64,
    y0: i64,
    spec: &StrokeSpec,
    step: &Step,
    cx: f64,
    cy: f64,
    dens: f64,
    step_alpha: f32,
) {
    let brush = &spec.brush;
    let Some(tip) = &brush.tip else {
        return;
    };
    let size = spec.diameter_px() * dens;
    let half = size / 2.0;
    let rotation = match brush.rotate {
        RotateMode::None => 0.0,
        RotateMode::Random => {
            step_u01(spec.seed, step.index, SALT_ROTATE) * 2.0 * std::f64::consts::PI
        }
        RotateMode::Natural => step.heading,
    };
    let (cr, sr) = (rotation.cos(), rotation.sin());
    let ix0 = ((cx - half).floor() as i64).max(x0);
    let iy0 = ((cy - half).floor() as i64).max(y0);
    let ix1 = ((cx + half).ceil() as i64).min(x0 + mw as i64 - 1);
    let iy1 = ((cy + half).ceil() as i64).min(y0 + mh as i64 - 1);
    if ix1 < ix0 || iy1 < iy0 {
        return;
    }
    for iy in iy0..=iy1 {
        for ix in ix0..=ix1 {
            let dx = ix as f64 + 0.5 - cx;
            let dy = iy as f64 + 0.5 - cy;
            // Into tip space: rotate by -rotation, scale
            // to texel coordinates.
            let lx = (dx * cr + dy * sr) / size + 0.5;
            let ly = (-dx * sr + dy * cr) / size + 0.5;
            if !(0.0..1.0).contains(&lx) || !(0.0..1.0).contains(&ly) {
                continue;
            }
            let tx = (lx * f64::from(tip.width - 1)).round() as usize;
            let ty = (ly * f64::from(tip.height - 1)).round() as usize;
            let density_ink = f32::from(tip.alpha[ty * tip.width as usize + tx]) / 255.0;
            if density_ink > 0.0 {
                let at = ((iy - y0) as usize) * mw + (ix - x0) as usize;
                let add = step_alpha * density_ink;
                mask[at] = mask[at] + add * (1.0 - mask[at].min(1.0));
            }
        }
    }
}

/// The canonical JSON form of a stroke spec: keys sorted
/// recursively, numbers in serde_json's shortest
/// round-trip form. This byte form is the dual-usability
/// contract — the ardor inspection crate emits the
/// identical bytes for the identical spec.
pub fn spec_to_canonical_json(spec: &StrokeSpec) -> PaintResult<String> {
    let value = serde_json::to_value(spec)
        .map_err(|err| PaintError::format(format!("stroke spec serialize failed: {err}")))?;
    Ok(canonical_json(&value))
}

/// Canonicalize any JSON value: object keys sorted,
/// arrays in order, compact separators.
pub fn canonical_json(value: &serde_json::Value) -> String {
    let sorted = sort_value(value);
    serde_json::to_string(&sorted).expect("a serde_json::Value always serializes")
}

fn sort_value(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = serde_json::Map::new();
            for key in keys {
                out.insert(key.clone(), sort_value(&map[key]));
            }
            serde_json::Value::Object(out)
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(sort_value).collect())
        }
        other => other.clone(),
    }
}

/// The shader data assets shipped with the crate
/// (Vulkan GLSL + WGSL), as (name, text) pairs. Data
/// only in this build: nothing here compiles them.
pub fn shader_assets() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "dots.vert.glsl",
            include_str!("../assets/shaders/dots.vert.glsl"),
        ),
        (
            "dots.frag.glsl",
            include_str!("../assets/shaders/dots.frag.glsl"),
        ),
        (
            "stamps.vert.glsl",
            include_str!("../assets/shaders/stamps.vert.glsl"),
        ),
        (
            "stamps.frag.glsl",
            include_str!("../assets/shaders/stamps.frag.glsl"),
        ),
        ("path.glsl", include_str!("../assets/shaders/path.glsl")),
        (
            "pressure.glsl",
            include_str!("../assets/shaders/pressure.glsl"),
        ),
        (
            "dots.vert.wgsl",
            include_str!("../assets/shaders/dots.vert.wgsl"),
        ),
        (
            "dots.frag.wgsl",
            include_str!("../assets/shaders/dots.frag.wgsl"),
        ),
        (
            "stamps.vert.wgsl",
            include_str!("../assets/shaders/stamps.vert.wgsl"),
        ),
        (
            "stamps.frag.wgsl",
            include_str!("../assets/shaders/stamps.frag.wgsl"),
        ),
        ("path.wgsl", include_str!("../assets/shaders/path.wgsl")),
        (
            "pressure.wgsl",
            include_str!("../assets/shaders/pressure.wgsl"),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pen_spec() -> StrokeSpec {
        StrokeSpec {
            pieces: vec![PathPiece::Line {
                from: [10.0, 10.0],
                to: [90.0, 10.0],
                pressure_start: 1.0,
                pressure_end: 1.0,
            }],
            brush: standard_brush("pen").expect("pen"),
            seed: 7,
            color: [0, 0, 0, 255],
            transform: None,
        }
    }

    #[test]
    fn standard_brushes_are_the_eleven_named_rows() {
        let names: Vec<String> = standard_brushes().into_iter().map(|(n, _)| n).collect();
        assert_eq!(
            names,
            [
                "pen", "rotring", "2B", "HB", "2H", "cpencil", "pastel", "crayon", "charcoal",
                "spray", "marker"
            ]
        );
        let charcoal = standard_brush("charcoal").expect("charcoal");
        assert_eq!(charcoal.weight, 0.35);
        assert_eq!(charcoal.scatter, 1.5);
        assert_eq!(charcoal.spacing, 0.03);
        let spray = standard_brush("spray").expect("spray");
        assert_eq!(spray.brush_type, BrushType::Spray);
        assert_eq!(spray.scatter, 6.0);
        assert_eq!(spray.spacing, 0.5);
    }

    #[test]
    fn walk_is_deterministic_and_spaced() {
        let spec = pen_spec();
        let a = walk_steps(&spec).expect("walk");
        let b = walk_steps(&spec).expect("walk");
        assert_eq!(a, b);
        // 80 px at pitch 0.05 * 40 = 2 px -> 40 steps.
        assert_eq!(a.len(), 40);
        assert!(a.iter().all(|s| s.pressure > 0.0 && s.pressure <= 1.0));
    }

    #[test]
    fn bump_pressure_matches_the_spec_formula() {
        // Independent recomputation from the written
        // formula (grill §1): peak and exponent derive
        // from the seed by the documented salts' draws.
        let seed = 42u64;
        let total = 200.0f64;
        let peak = bump_peak_fraction(seed) * total;
        let exponent = bump_exponent(seed);
        for d in [0.0, 25.0, 50.0, 100.0, 150.0, 199.0] {
            let hw = if d < peak {
                1.2 * peak
            } else {
                0.8 * (total - peak)
            };
            let expected = 1.0 / (1.0 + ((d - peak) / hw).abs().powf(exponent));
            let got = pressure_model_at(&PressureModel::Bump, seed, d, total);
            assert!((got - expected).abs() < 1e-12, "d={d}: {got} vs {expected}");
        }
        // The peak itself is full pressure.
        assert!((pressure_model_at(&PressureModel::Bump, seed, peak, total) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn custom_curve_table_and_parity() {
        let points = vec![[0.0, 0.0], [0.5, 1.0], [1.0, 0.25]];
        let table = sample_curve_table(&points);
        assert_eq!(table.len(), 257);
        assert_eq!(table[0], 0.0);
        assert_eq!(table[128], 1.0);
        assert_eq!(table[256], 0.25);
        assert!((table[64] - 0.5).abs() < 1e-9);
        // With variation 0 the model reads the table.
        let model = PressureModel::Custom {
            points,
            variation: 0.0,
        };
        for (d, expected) in [(0.0, 0.0), (50.0, 1.0), (100.0, 0.25), (25.0, 0.5)] {
            let got = pressure_model_at(&model, 9, d, 100.0);
            assert!((got - expected).abs() < 1e-9, "d={d}: {got} vs {expected}");
        }
    }

    #[test]
    fn shader_assets_carry_the_rust_constants() {
        let assets = shader_assets();
        assert_eq!(assets.len(), 12);
        for (name, text) in &assets {
            assert!(!text.is_empty(), "{name} is empty");
            if name.contains("pressure") {
                // The shared constants must agree with the
                // Rust home, by value. WGSL spells types
                // (`NAME: f32 = v`); normalize that away.
                let normalized = text.replace(": f32", "").replace(": i32", "");
                for (label, value) in [
                    ("BUMP_ASYM_BEFORE", BUMP_ASYM_BEFORE),
                    ("BUMP_ASYM_AFTER", BUMP_ASYM_AFTER),
                    ("BUMP_EXPONENT_BASE", BUMP_EXPONENT_BASE),
                    ("VARIATION_STRETCH", VARIATION_STRETCH),
                    ("VARIATION_OFFSET", VARIATION_OFFSET),
                    ("VARIATION_TILT", VARIATION_TILT),
                    ("VARIATION_GAIN", VARIATION_GAIN),
                ] {
                    let rendered = if value.fract() == 0.0 {
                        format!("{value:.1}")
                    } else {
                        format!("{value}")
                    };
                    let needle = format!("{label} = {rendered}");
                    assert!(normalized.contains(&needle), "{name} lacks `{needle}`");
                }
                let needle = format!("PRESSURE_TABLE_LEN = {PRESSURE_TABLE_LEN}");
                assert!(normalized.contains(&needle), "{name} lacks `{needle}`");
            }
        }
        // WGSL dots must not use gl_PointCoord (WebGPU has
        // no point sprites; dots are instanced quads).
        let wgsl_dots = assets
            .iter()
            .find(|(n, _)| *n == "dots.frag.wgsl")
            .map(|(_, t)| *t)
            .expect("wgsl dots");
        let code_only: String = wgsl_dots
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!code_only.contains("gl_PointCoord"));
    }

    #[test]
    fn canonical_json_is_stable_and_sorted() {
        let spec = pen_spec();
        let a = spec_to_canonical_json(&spec).expect("json");
        let b = spec_to_canonical_json(&spec).expect("json");
        assert_eq!(a, b);
        assert!(a.starts_with("{\"brush\":"));
    }
}

fn theodolite_positive_control() -> u8 { "not a u8" }
