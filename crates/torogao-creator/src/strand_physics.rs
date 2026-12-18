//! Strand-definition physics — a per-strand schema and its
//! compiler to INP `SimplePhysics` nodes.
//!
//! Adapted clean-room (mechanism only) from the strand
//! definition of the image-to-Live2D evaluation (record:
//! `image-to-live2d-eval-20261215/RECORD.md`, ranked item 4 /
//! mechanism M7): hair is declared per strand — a root→tip
//! centreline, a radius, a travel range capped by the
//! strand's own geometry, a period, a phase, a gain, and
//! optional pins where deformation falls off between a fixed
//! radius and a release radius. The estate's authoring
//! surface (authoring skill §7) authors `SimplePhysics` by
//! hand-tuned constants; this module is the missing compiler
//! from the declarative schema to those constants, plus the
//! period seeding from measured feature timers (the ASTRA
//! Phase 12 FFT timers are the reference input shape) that
//! the estate measured but never fed into an authoring path.
//!
//! # The dual surface
//!
//! The schema is data: a JSON document
//! (`torogao-strand-physics/1`) a human can read and edit by
//! hand, with a named default for every optional knob and a
//! refusal — never a silent clamp — for every out-of-bounds
//! value, in the crate's refuse-don't-clamp discipline (see
//! [`fill_profile`](crate::fill_profile)). The same types are
//! the code surface: [`validate_schema`] names every problem,
//! [`compile_schema`] emits the nodes, [`pin_weight`] is the
//! deform falloff a binding author multiplies offsets by.
//!
//! # Compiler conventions (the format leaves these open)
//!
//! * **Period → length.** The evaluator's rigid pendulum
//!   obeys θ″ = −(g/r)·sinθ − ω·ζ·2√(g/r) with
//!   g = node_gravity × pixelsPerMeter × global_gravity and
//!   r = `length` in model units (torogao-rig `eval.rs`).
//!   The compiler fixes node gravity at 1.0 and inverts
//!   T = 2π√(r/g) against the target payload's globals,
//!   which the caller supplies ([`CompileGlobals`]; the
//!   default is the authoring skill's bench fixture,
//!   1000 px/m and 9.8). For a `SpringPendulum` strand the
//!   same length is emitted and `frequency` carries 1/T Hz
//!   (the evaluator's spring rate is frequency × 2π); a
//!   rigid `Pendulum` emits the dialect's neutral 1.0.
//! * **Damping → ζ.** The schema's damping (0.35–2.0,
//!   default 1.0) compiles to the damping ratio
//!   ζ = damping / 2, so the default lands on ζ = 0.5 — the
//!   bench puppet's hand-authored `angle_damping` — and the
//!   top of the range is exactly critical (ζ = 1.0), inside
//!   the §9 gate's (0, 1]. `length_damping` takes the same
//!   ζ: one authored damping drives both channels.
//! * **Range → output scale.** The output parameter is
//!   normalized: ±1 is the strand at its travel cap.
//!   θ_cap = asin(range / length) is the shaft angle whose
//!   tip arc equals the cap, and
//!   `output_scale = gain × π / θ_cap` on both components,
//!   so at the cap the mapped `AngleLength` value is exactly
//!   the gain (1.0 at the default) — the §7 law "size the
//!   range from the sim" holds by construction.
//! * **Phase, pins, and the rest.** INP `SimplePhysics` has
//!   no phase, pin, head-weight, sway-axis, attach, or
//!   follow-through field. Nothing is silently dropped:
//!   phase and the carried fields ride on
//!   [`CompiledStrand`] for the clip and binding layers, and
//!   pins compile to the [`pin_weight`] falloff (0 inside a
//!   pin's fixed radius, full strength at its release
//!   radius, smoothstep between; the minimum over pins, so
//!   a point frozen by any pin stays frozen).

use std::collections::BTreeMap;
use std::f64::consts::PI;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The schema document's format id (the `format` field must
/// equal this; anything else is refused by name).
pub const FORMAT_ID: &str = "torogao-strand-physics/1";

/// Travel-range cap as a fraction of the strand radius:
/// a strand may not swing wider than 58% of its radius.
pub const RANGE_RADIUS_FRACTION: f64 = 0.58;
/// Travel-range cap as a fraction of the strand length:
/// a strand may not swing wider than 42% of its length.
pub const RANGE_LENGTH_FRACTION: f64 = 0.42;

/// Shortest authored period, seconds (below this a strand
/// reads as vibration, not sway).
pub const AUTHORED_PERIOD_MIN_S: f64 = 0.22;
/// Longest authored period, seconds.
pub const AUTHORED_PERIOD_MAX_S: f64 = 2.0;
/// Longest measured-timer period, seconds. Measured timers
/// are evidence, not taste: the Phase 12 face timers run to
/// ~8.3 s, far outside the authored band, so measured
/// periods validate against this wider bound instead and
/// keep their provenance in the schema.
pub const MEASURED_PERIOD_MAX_S: f64 = 10.0;

/// Damping bounds (schema units; ζ = damping / 2).
pub const DAMPING_MIN: f64 = 0.35;
/// Damping bounds (schema units; ζ = damping / 2).
pub const DAMPING_MAX: f64 = 2.0;
/// Default damping: ζ = 0.5 once compiled.
pub const DAMPING_DEFAULT: f64 = 1.0;
/// Gain bounds: positive, and capped so a typo cannot
/// command an unbounded swing (estate-chosen sanity cap;
/// the mechanism leaves gain unbounded).
pub const GAIN_MAX: f64 = 8.0;
/// Default head weight (how much of the parent layer's
/// motion the strand inherits), percent.
pub const HEAD_WEIGHT_DEFAULT: f64 = 55.0;

/// Bounds on document size, so a malformed or hostile
/// schema is refused before it costs real work.
pub const MAX_STRANDS: usize = 256;
/// Per-strand pin bound.
pub const MAX_PINS_PER_STRAND: usize = 64;
/// Per-strand centreline point bound.
pub const MAX_CENTRELINE_POINTS: usize = 64;
/// Strand name length bound, characters.
pub const MAX_NAME_LEN: usize = 64;

/// Node gravity the compiler emits; the period inversion
/// folds the payload globals into `length` instead.
pub const NODE_GRAVITY: f64 = 1.0;

/// The payload physics globals a compilation targets: the
/// period → length inversion is only defined against the
/// globals of the puppet the nodes will live in.
///
/// The default is the authoring skill's bench fixture
/// (1000 px/m, gravity 9.8). A puppet authored at other
/// globals must pass its own, or every compiled period
/// shifts by the ratio of the gravities.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompileGlobals {
    /// Payload `pixelsPerMeter`.
    pub pixels_per_meter: f64,
    /// Payload global `gravity`.
    pub gravity: f64,
}

impl Default for CompileGlobals {
    fn default() -> Self {
        Self {
            pixels_per_meter: 1000.0,
            gravity: 9.8,
        }
    }
}

/// What a strand is for. Drives nothing in the compiler;
/// it is the author's classification, carried through so
/// downstream tooling (and the next human) can select
/// strands by role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrandRole {
    /// The fringe over the forehead.
    Bangs,
    /// A lock beside the face.
    Side,
    /// A thin flyaway strand.
    Wisp,
    /// Hair behind the head/body.
    Rear,
    /// A worn accessory (ribbon, bell cord, …).
    Accessory,
    /// Anything else.
    #[default]
    Other,
}

/// Where a strand's period came from. Authored periods are
/// taste and validate to the authored band
/// ([`AUTHORED_PERIOD_MIN_S`]–[`AUTHORED_PERIOD_MAX_S`]
/// seconds); measured periods are evidence (seeded from
/// [`FeatureTimers`]) and validate to
/// (0, [`MEASURED_PERIOD_MAX_S`]] seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeriodSource {
    /// Written by the author in the schema.
    #[default]
    Authored,
    /// Seeded from a measured feature timer; the feature
    /// name rides in `period_feature`.
    MeasuredTimer,
}

/// Which `SimplePhysics` model a strand compiles to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrandModel {
    /// Rigid pendulum (scalar sway).
    #[default]
    Pendulum,
    /// Spring pendulum (the evaluator's spring model;
    /// `frequency` carries the period).
    SpringPendulum,
}

/// One pin: a point where the strand's deformation falls
/// off. Inside `fixed_radius_px` of the centre the
/// deformation is zero; at `release_radius_px` it is back
/// to full strength; between them it follows a smoothstep
/// (see [`pin_weight`]). The release radius must exceed
/// the fixed radius — a zero-width band is a sharp bend,
/// and is refused by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinDef {
    /// Pin centre, canvas units (the centreline's frame).
    pub center: [f64; 2],
    /// Radius inside which deformation stops.
    pub fixed_radius_px: f64,
    /// Radius at which deformation is full strength again.
    pub release_radius_px: f64,
}

/// One strand definition. Every optional knob has a named
/// default; every value is validated by
/// [`validate_schema`] and refused — never clamped — when
/// out of bounds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrandDef {
    /// Unique name: ASCII alphanumerics and `_`. The
    /// compiled physics node is named `{name}Phys`.
    pub name: String,
    /// The puppet layer (part) this strand describes.
    pub layer: String,
    /// Author's classification.
    #[serde(default)]
    pub role: StrandRole,
    /// Root→tip centreline, canvas units, at least two
    /// points. The strand length is the polyline length.
    pub centreline: Vec<[f64; 2]>,
    /// Strand radius: the deformation area extends this
    /// far to both sides of the centreline.
    pub radius_px: f64,
    /// Travel cap at the tip, canvas units. Must satisfy
    /// both geometry caps (58% of radius, 42% of length).
    pub range_px: f64,
    /// Sway period, seconds. Required for authored strands;
    /// for `measured_timer` strands it is filled by
    /// [`StrandSchema::seed_periods`] and may be omitted
    /// (or stale) before seeding.
    #[serde(default)]
    pub period_s: Option<f64>,
    /// Period provenance.
    #[serde(default)]
    pub period_source: PeriodSource,
    /// The measured feature this strand's period seeds
    /// from; required iff `period_source` is
    /// `measured_timer`, ignored otherwise.
    #[serde(default)]
    pub period_feature: Option<String>,
    /// Wind phase, radians: where in its cycle the strand
    /// sits relative to its siblings. Carried through to
    /// the clip layer (the format has no phase field).
    #[serde(default)]
    pub phase_rad: f64,
    /// Response strength multiplier; 1.0 is neutral.
    #[serde(default = "default_gain")]
    pub gain: f64,
    /// Damping in schema units, [0.35, 2.0]; compiles to
    /// ζ = damping / 2.
    #[serde(default = "default_damping")]
    pub damping: f64,
    /// How much of the parent layer's motion the strand
    /// inherits, percent [0, 100]. Carried through.
    #[serde(default = "default_head_weight")]
    pub head_weight: f64,
    /// Unit sway direction; `None` compiles to the
    /// perpendicular of the root→tip direction. Carried
    /// through for the binding layer.
    #[serde(default)]
    pub sway_axis: Option<[f64; 2]>,
    /// Parent layer whose motion this strand inherits:
    /// must be the `layer` of a strand earlier in the
    /// document. Carried through.
    #[serde(default)]
    pub attach_to: Option<String>,
    /// Follow-through amount [0, 1]: how much the tip
    /// keeps moving after the driver stops. Carried
    /// through.
    #[serde(default)]
    pub follow_through: f64,
    /// Which physics model to compile to.
    #[serde(default)]
    pub model: StrandModel,
    /// Uuid of the INP parameter the compiled node drives.
    pub output_param_uuid: u32,
    /// Name of that parameter (for humans and reports).
    pub output_param_name: String,
    /// Deformation falloff pins.
    #[serde(default)]
    pub pins: Vec<PinDef>,
}

fn default_gain() -> f64 {
    1.0
}

fn default_damping() -> f64 {
    DAMPING_DEFAULT
}

fn default_head_weight() -> f64 {
    HEAD_WEIGHT_DEFAULT
}

impl StrandDef {
    /// The strand's length: the centreline polyline length,
    /// canvas units.
    pub fn length_px(&self) -> f64 {
        self.centreline.windows(2).map(|w| dist(w[0], w[1])).sum()
    }

    /// The two travel caps, `(radius_cap, length_cap)`:
    /// `range_px` must not exceed either.
    pub fn range_caps_px(&self) -> (f64, f64) {
        (
            RANGE_RADIUS_FRACTION * self.radius_px,
            RANGE_LENGTH_FRACTION * self.length_px(),
        )
    }

    /// The root→tip unit direction (the first point to the
    /// last; a closed centreline yields the zero vector and
    /// fails validation before this is relied on).
    pub fn direction(&self) -> [f64; 2] {
        let Some((&root, &tip)) = self.centreline.first().zip(self.centreline.last()) else {
            return [0.0, 0.0];
        };
        let d = [tip[0] - root[0], tip[1] - root[1]];
        let len = dist(root, tip);
        if len > 0.0 {
            [d[0] / len, d[1] / len]
        } else {
            [0.0, 0.0]
        }
    }

    /// The resolved sway axis: the authored axis normalized,
    /// or the perpendicular of the root→tip direction.
    /// Precondition: the strand validated (a zero authored
    /// axis and a closed centreline are validation errors).
    pub fn resolved_sway_axis(&self) -> [f64; 2] {
        if let Some(axis) = self.sway_axis {
            let len = (axis[0] * axis[0] + axis[1] * axis[1]).sqrt();
            return [axis[0] / len, axis[1] / len];
        }
        let d = self.direction();
        [-d[1], d[0]]
    }
}

/// The strand-physics document: the hand-editable schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrandSchema {
    /// Format id; must equal [`FORMAT_ID`].
    pub format: String,
    /// Global physics blend weight, percent (0, 100]. The
    /// INP payload has no such field; it is document data,
    /// carried through compilation on [`CompiledSchema`].
    #[serde(default)]
    pub physics_weight: Option<f64>,
    /// The strands, in authoring order (`attach_to` may
    /// only name layers of strands earlier in this list).
    pub strands: Vec<StrandDef>,
}

impl StrandSchema {
    /// Parse a schema document from JSON text.
    ///
    /// # Failure
    /// A one-element problem list carrying the parse error;
    /// unknown fields are refused (a typo in a hand-edited
    /// knob must fail loudly, not silently drop the knob).
    /// Parse success is not validity — run
    /// [`validate_schema`] (compilation does).
    pub fn from_json(text: &str) -> Result<Self, Vec<String>> {
        serde_json::from_str(text).map_err(|e| vec![format!("strand schema does not parse: {e}")])
    }

    /// Serialize the schema back to JSON text (the
    /// hand-editable surface, round-tripped).
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a validated-shape schema always serializes")
    }

    /// Seed every `measured_timer` strand's period from a
    /// measured-timers table, returning how many strands
    /// were seeded. Two-pass: if any seed fails, the schema
    /// is left untouched and every failure is named.
    ///
    /// # Failure
    /// Names each strand whose feature is missing, unknown
    /// in the table, or out of the measured bound.
    pub fn seed_periods(&mut self, timers: &FeatureTimers) -> Result<usize, Vec<String>> {
        let mut seeds: Vec<(usize, f64)> = Vec::new();
        let mut problems: Vec<String> = Vec::new();
        for (i, strand) in self.strands.iter().enumerate() {
            if strand.period_source != PeriodSource::MeasuredTimer {
                continue;
            }
            let Some(feature) = strand.period_feature.as_deref() else {
                problems.push(format!(
                    "strand '{}': period_source is measured_timer but period_feature is missing",
                    strand.name
                ));
                continue;
            };
            let Some(seconds) = timers.period_s(feature) else {
                problems.push(format!(
                    "strand '{}': measured feature '{feature}' is not in the timers table",
                    strand.name
                ));
                continue;
            };
            if !seconds.is_finite() || seconds <= 0.0 || seconds > MEASURED_PERIOD_MAX_S {
                problems.push(format!(
                    "strand '{}': measured period {seconds} s for feature '{feature}' is outside (0, {MEASURED_PERIOD_MAX_S}] s",
                    strand.name
                ));
                continue;
            }
            seeds.push((i, seconds));
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        for (i, seconds) in &seeds {
            self.strands[*i].period_s = Some(*seconds);
        }
        Ok(seeds.len())
    }
}

/// One measured feature timer, the ASTRA Phase 12 shape:
/// a feature's dominant period from an FFT over rendered
/// frames, with the energy that made it dominant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureTimer {
    /// Dominant period, milliseconds.
    pub period_ms: f64,
    /// Spectral energy at the dominant period.
    #[serde(default)]
    pub delta_energy: f64,
    /// How the period was measured (e.g. `"fft"`).
    #[serde(default)]
    pub method: String,
}

/// A measured-timers table: feature name → timer, parsed
/// from the Phase 12 JSON shape
/// (`{feature: {period_ms, delta_energy, method}}`).
#[derive(Debug, Clone, PartialEq)]
pub struct FeatureTimers {
    timers: BTreeMap<String, FeatureTimer>,
}

impl FeatureTimers {
    /// Parse a timers table from JSON text.
    ///
    /// # Failure
    /// A one-element problem list carrying the parse error.
    pub fn from_json(text: &str) -> Result<Self, Vec<String>> {
        let timers: BTreeMap<String, FeatureTimer> = serde_json::from_str(text)
            .map_err(|e| vec![format!("feature timers do not parse: {e}")])?;
        Ok(Self { timers })
    }

    /// A feature's measured period in seconds, if present.
    pub fn period_s(&self, feature: &str) -> Option<f64> {
        self.timers.get(feature).map(|t| t.period_ms / 1000.0)
    }

    /// The feature names in the table, sorted (the table
    /// is a `BTreeMap`; iteration is deterministic).
    pub fn features(&self) -> impl Iterator<Item = &str> {
        self.timers.keys().map(String::as_str)
    }
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    (dx * dx + dy * dy).sqrt()
}

/// Format a value for a problem message: integers plain,
/// fractions to four decimals with trailing zeros trimmed,
/// so a cap reads `44.52`, not `44.519999999999996`.
fn num(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        let s = format!("{value:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn finite(problems: &mut Vec<String>, strand: &str, field: &str, value: f64) {
    if !value.is_finite() {
        problems.push(format!(
            "strand '{strand}': {field} must be finite, got {value}"
        ));
    }
}

/// Validate a schema completely, naming every problem:
/// document shape, per-strand bounds, the geometry caps,
/// the period rules per provenance, pin consistency, and
/// cross-strand rules (unique names, `attach_to` naming an
/// earlier strand's layer). Nothing is clamped; a value
/// out of bounds is a refusal with the bound stated.
///
/// # Failure
/// Every problem found, in document order.
pub fn validate_schema(schema: &StrandSchema) -> Result<(), Vec<String>> {
    let mut problems: Vec<String> = Vec::new();
    if schema.format != FORMAT_ID {
        problems.push(format!(
            "format is '{}', expected '{FORMAT_ID}'",
            schema.format
        ));
    }
    if let Some(weight) = schema.physics_weight {
        if !weight.is_finite() || weight <= 0.0 || weight > 100.0 {
            problems.push(format!("physics_weight {weight} is outside (0, 100]"));
        }
    }
    if schema.strands.is_empty() {
        problems.push("schema declares no strands".to_string());
    }
    if schema.strands.len() > MAX_STRANDS {
        problems.push(format!(
            "schema declares {} strands, over the maximum {MAX_STRANDS}",
            schema.strands.len()
        ));
    }
    let mut seen_names: Vec<&str> = Vec::new();
    let mut earlier_layers: Vec<&str> = Vec::new();
    for strand in &schema.strands {
        validate_strand(strand, &earlier_layers, &mut problems);
        if seen_names.contains(&strand.name.as_str()) {
            problems.push(format!(
                "strand name '{}' is used more than once",
                strand.name
            ));
        }
        seen_names.push(strand.name.as_str());
        earlier_layers.push(strand.layer.as_str());
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

fn validate_strand(strand: &StrandDef, earlier_layers: &[&str], problems: &mut Vec<String>) {
    let name = strand.name.as_str();
    if name.is_empty()
        || name.len() > MAX_NAME_LEN
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        problems.push(format!(
            "strand name '{name}' must be 1..={MAX_NAME_LEN} ASCII alphanumerics or '_'"
        ));
    }
    if strand.layer.is_empty() {
        problems.push(format!("strand '{name}': layer name is empty"));
    }
    if strand.centreline.len() < 2 {
        problems.push(format!(
            "strand '{name}': centreline has {} point(s), needs at least 2 (root and tip)",
            strand.centreline.len()
        ));
    }
    if strand.centreline.len() > MAX_CENTRELINE_POINTS {
        problems.push(format!(
            "strand '{name}': centreline has {} points, over the maximum {MAX_CENTRELINE_POINTS}",
            strand.centreline.len()
        ));
    }
    for (i, point) in strand.centreline.iter().enumerate() {
        finite(problems, name, &format!("centreline[{i}].x"), point[0]);
        finite(problems, name, &format!("centreline[{i}].y"), point[1]);
    }
    let length = strand.length_px();
    if strand.centreline.len() >= 2 && length <= 0.0 {
        problems.push(format!(
            "strand '{name}': centreline has zero length (root and tip coincide)"
        ));
    }
    finite(problems, name, "radius_px", strand.radius_px);
    if strand.radius_px <= 0.0 {
        problems.push(format!(
            "strand '{name}': radius_px {} must be positive",
            strand.radius_px
        ));
    }
    finite(problems, name, "range_px", strand.range_px);
    if strand.range_px < 0.0 {
        problems.push(format!(
            "strand '{name}': range_px {} must not be negative",
            strand.range_px
        ));
    }
    if strand.radius_px > 0.0 && length > 0.0 {
        let (radius_cap, length_cap) = strand.range_caps_px();
        if strand.range_px > radius_cap {
            problems.push(format!(
                "strand '{name}': range_px {} exceeds the radius cap {} \
                 ({RANGE_RADIUS_FRACTION} x radius_px {})",
                strand.range_px,
                num(radius_cap),
                strand.radius_px
            ));
        }
        if strand.range_px > length_cap {
            problems.push(format!(
                "strand '{name}': range_px {} exceeds the length cap {} \
                 ({RANGE_LENGTH_FRACTION} x strand length {})",
                strand.range_px,
                num(length_cap),
                num(length)
            ));
        }
    }
    validate_period(strand, problems);
    finite(problems, name, "phase_rad", strand.phase_rad);
    finite(problems, name, "gain", strand.gain);
    if strand.gain <= 0.0 || strand.gain > GAIN_MAX {
        problems.push(format!(
            "strand '{name}': gain {} is outside (0, {GAIN_MAX}]",
            strand.gain
        ));
    }
    finite(problems, name, "damping", strand.damping);
    if !(DAMPING_MIN..=DAMPING_MAX).contains(&strand.damping) {
        problems.push(format!(
            "strand '{name}': damping {} is outside [{DAMPING_MIN}, {DAMPING_MAX}]",
            strand.damping
        ));
    }
    finite(problems, name, "head_weight", strand.head_weight);
    if !(0.0..=100.0).contains(&strand.head_weight) {
        problems.push(format!(
            "strand '{name}': head_weight {} is outside [0, 100]",
            strand.head_weight
        ));
    }
    finite(problems, name, "follow_through", strand.follow_through);
    if !(0.0..=1.0).contains(&strand.follow_through) {
        problems.push(format!(
            "strand '{name}': follow_through {} is outside [0, 1]",
            strand.follow_through
        ));
    }
    if let Some(axis) = strand.sway_axis {
        finite(problems, name, "sway_axis.x", axis[0]);
        finite(problems, name, "sway_axis.y", axis[1]);
        if axis[0] == 0.0 && axis[1] == 0.0 {
            problems.push(format!("strand '{name}': sway_axis is the zero vector"));
        }
    }
    if strand.output_param_uuid == 0 {
        problems.push(format!(
            "strand '{name}': output_param_uuid is 0, the format's missing-value sentinel"
        ));
    }
    if let Some(target) = strand.attach_to.as_deref() {
        if !earlier_layers.contains(&target) {
            problems.push(format!(
                "strand '{name}': attach_to '{target}' is not the layer of a strand earlier in the document"
            ));
        }
    }
    validate_pins(strand, problems);
}

fn validate_period(strand: &StrandDef, problems: &mut Vec<String>) {
    let name = strand.name.as_str();
    match strand.period_source {
        PeriodSource::Authored => match strand.period_s {
            None => problems.push(format!(
                "strand '{name}': authored period is missing (period_s)"
            )),
            Some(seconds) => {
                finite(problems, name, "period_s", seconds);
                if !(AUTHORED_PERIOD_MIN_S..=AUTHORED_PERIOD_MAX_S).contains(&seconds) {
                    problems.push(format!(
                        "strand '{name}': authored period {seconds} s is outside \
                         [{AUTHORED_PERIOD_MIN_S}, {AUTHORED_PERIOD_MAX_S}] s"
                    ));
                }
            }
        },
        PeriodSource::MeasuredTimer => {
            if strand.period_feature.is_none() {
                problems.push(format!(
                    "strand '{name}': period_source is measured_timer but period_feature is missing"
                ));
            }
            match strand.period_s {
                None => problems.push(format!(
                    "strand '{name}': measured period is not seeded yet (call seed_periods)"
                )),
                Some(seconds) => {
                    finite(problems, name, "period_s", seconds);
                    if seconds <= 0.0 || seconds > MEASURED_PERIOD_MAX_S {
                        problems.push(format!(
                            "strand '{name}': measured period {seconds} s is outside \
                             (0, {MEASURED_PERIOD_MAX_S}] s"
                        ));
                    }
                }
            }
        }
    }
}

fn validate_pins(strand: &StrandDef, problems: &mut Vec<String>) {
    let name = strand.name.as_str();
    if strand.pins.len() > MAX_PINS_PER_STRAND {
        problems.push(format!(
            "strand '{name}': {} pins, over the maximum {MAX_PINS_PER_STRAND}",
            strand.pins.len()
        ));
    }
    for (i, pin) in strand.pins.iter().enumerate() {
        finite(
            problems,
            name,
            &format!("pins[{i}].center.x"),
            pin.center[0],
        );
        finite(
            problems,
            name,
            &format!("pins[{i}].center.y"),
            pin.center[1],
        );
        finite(
            problems,
            name,
            &format!("pins[{i}].fixed_radius_px"),
            pin.fixed_radius_px,
        );
        finite(
            problems,
            name,
            &format!("pins[{i}].release_radius_px"),
            pin.release_radius_px,
        );
        if pin.fixed_radius_px < 0.0 {
            problems.push(format!(
                "strand '{name}': pin {i} fixed_radius_px {} is negative",
                pin.fixed_radius_px
            ));
        }
        if pin.release_radius_px <= pin.fixed_radius_px {
            problems.push(format!(
                "strand '{name}': pin {i} release_radius_px {} must exceed fixed_radius_px {} \
                 (a zero-width release band is a sharp bend)",
                pin.release_radius_px, pin.fixed_radius_px
            ));
        }
    }
}

/// One strand compiled: the `SimplePhysics` constants plus
/// everything the format cannot hold, carried by name so
/// nothing the author declared is silently dropped.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledStrand {
    /// The strand's schema name.
    pub name: String,
    /// The compiled node's name: `{name}Phys`.
    pub node_name: String,
    /// The physics model the node declares.
    pub model: StrandModel,
    /// The INP parameter the node drives (schema uuid).
    pub param_uuid: u32,
    /// That parameter's name.
    pub param_name: String,
    /// Node `length`, model units (period inverted against
    /// the payload globals).
    pub length_units: f64,
    /// Node `frequency`, Hz: 1/T for a spring pendulum,
    /// the neutral 1.0 for a rigid pendulum.
    pub frequency_hz: f64,
    /// The damping ratio ζ both damping fields carry.
    pub damping_ratio: f64,
    /// The shaft angle at the travel cap, radians.
    pub theta_cap_rad: f64,
    /// Node `output_scale`, both components.
    pub output_scale: [f64; 2],
    /// Carried through: wind phase for the clip layer.
    pub phase_rad: f64,
    /// Carried through: resolved sway axis for the
    /// binding layer.
    pub sway_axis: [f64; 2],
    /// Carried through: parent-motion inheritance, percent.
    pub head_weight: f64,
    /// Carried through: follow-through [0, 1].
    pub follow_through: f64,
    /// Carried through: parent layer name, if any.
    pub attach_to: Option<String>,
}

impl CompiledStrand {
    /// Render the INP `SimplePhysics` node JSON in the
    /// emitter dialect (the field set torogao-rig's parser
    /// reads), under a caller-assigned node uuid — uuid
    /// allocation stays with the emitter, as in the bench
    /// authoring surface.
    pub fn node_json(&self, node_uuid: u32) -> Value {
        let model_type = match self.model {
            StrandModel::Pendulum => "Pendulum",
            StrandModel::SpringPendulum => "SpringPendulum",
        };
        json!({
            "type": "SimplePhysics",
            "uuid": node_uuid,
            "name": self.node_name,
            "enabled": true,
            "zsort": 0.0,
            "transform": {"trans": [0.0, 0.0, 0.0], "rot": [0.0, 0.0, 0.0],
                          "scale": [1.0, 1.0]},
            "lockToRoot": false,
            "param": self.param_uuid,
            "model_type": model_type,
            "map_mode": "AngleLength",
            "gravity": NODE_GRAVITY,
            "length": self.length_units,
            "frequency": self.frequency_hz,
            "angle_damping": self.damping_ratio,
            "length_damping": self.damping_ratio,
            "output_scale": [self.output_scale[0], self.output_scale[1]],
            "local_only": false,
        })
    }
}

/// A whole schema compiled.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledSchema {
    /// The document's physics weight, carried through
    /// (the INP payload has no such field).
    pub physics_weight: Option<f64>,
    /// One compiled strand per schema strand, same order.
    pub strands: Vec<CompiledStrand>,
}

/// Compile a schema to `SimplePhysics` constants against
/// a target payload's globals. Validation runs first and
/// in full: any problem refuses the whole compilation.
///
/// # Failure
/// Every validation problem, or the globals problems if
/// the globals themselves are out of bounds.
pub fn compile_schema(
    schema: &StrandSchema,
    globals: CompileGlobals,
) -> Result<CompiledSchema, Vec<String>> {
    let mut problems: Vec<String> = Vec::new();
    if !globals.pixels_per_meter.is_finite()
        || globals.pixels_per_meter <= 0.0
        || globals.pixels_per_meter > 100_000.0
    {
        problems.push(format!(
            "pixels_per_meter {} is outside (0, 100000]",
            globals.pixels_per_meter
        ));
    }
    if !globals.gravity.is_finite() || globals.gravity <= 0.0 || globals.gravity > 100.0 {
        problems.push(format!("gravity {} is outside (0, 100]", globals.gravity));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    validate_schema(schema)?;
    let g = NODE_GRAVITY * globals.pixels_per_meter * globals.gravity;
    let strands = schema
        .strands
        .iter()
        .map(|strand| compile_strand(strand, g))
        .collect();
    Ok(CompiledSchema {
        physics_weight: schema.physics_weight,
        strands,
    })
}

/// Compile one validated strand. Infallible by contract:
/// the caller validated (see [`compile_schema`]); the
/// period is present and in range, the geometry positive.
fn compile_strand(strand: &StrandDef, g: f64) -> CompiledStrand {
    let period = strand.period_s.expect("validated strands carry a period");
    let length_units = g * (period / (2.0 * PI)).powi(2);
    let frequency_hz = match strand.model {
        StrandModel::Pendulum => 1.0,
        StrandModel::SpringPendulum => 1.0 / period,
    };
    let damping_ratio = strand.damping / 2.0;
    let theta_cap_rad = (strand.range_px / strand.length_px()).asin();
    // A zero-range strand never travels, so its output is
    // pinned at zero whatever the shaft does: scale 0, not
    // the undefined gain x pi / 0.
    let scale = if theta_cap_rad > 0.0 {
        strand.gain * PI / theta_cap_rad
    } else {
        0.0
    };
    CompiledStrand {
        name: strand.name.clone(),
        node_name: format!("{}Phys", strand.name),
        model: strand.model,
        param_uuid: strand.output_param_uuid,
        param_name: strand.output_param_name.clone(),
        length_units,
        frequency_hz,
        damping_ratio,
        theta_cap_rad,
        output_scale: [scale, scale],
        phase_rad: strand.phase_rad,
        sway_axis: strand.resolved_sway_axis(),
        head_weight: strand.head_weight,
        follow_through: strand.follow_through,
        attach_to: strand.attach_to.clone(),
    }
}

/// The pin falloff at a point: how much of the strand's
/// deformation survives there. 1.0 with no pins; per pin,
/// 0 at or inside the fixed radius, 1 at or beyond the
/// release radius, a smoothstep between; the result is the
/// minimum over pins, so a point frozen by any pin stays
/// frozen. Binding authors multiply deform offsets by
/// this weight per vertex.
///
/// Precondition: the strand validated (release > fixed).
pub fn pin_weight(strand: &StrandDef, point: [f64; 2]) -> f64 {
    let mut weight = 1.0_f64;
    for pin in &strand.pins {
        let d = dist(point, pin.center);
        let w = if d <= pin.fixed_radius_px {
            0.0
        } else if d >= pin.release_radius_px {
            1.0
        } else {
            let t = (d - pin.fixed_radius_px) / (pin.release_radius_px - pin.fixed_radius_px);
            t * t * (3.0 - 2.0 * t)
        };
        weight = weight.min(w);
    }
    weight
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The c1-bench puppet's Strand as a schema document:
    /// centreline (82,-96)→(82,10) (length 106), radius 30
    /// (the swept area: 12 half-width plus travel margin),
    /// range 16 (the bench's authored tip travel), one pin
    /// mid-strand, output onto HairSway (uuid 2003).
    const BENCH_SCHEMA: &str = r#"{
        "format": "torogao-strand-physics/1",
        "physics_weight": 75,
        "strands": [{
            "name": "strand",
            "layer": "Strand",
            "role": "side",
            "centreline": [[82, -96], [82, -43], [82, 10]],
            "radius_px": 30,
            "range_px": 16,
            "period_s": 1.15,
            "period_source": "authored",
            "phase_rad": 0.6,
            "gain": 1.0,
            "damping": 1.0,
            "head_weight": 55,
            "output_param_uuid": 2003,
            "output_param_name": "HairSway",
            "pins": [{"center": [82, -43], "fixed_radius_px": 8,
                      "release_radius_px": 26}]
        }]
    }"#;

    /// The Phase 12 measured timers, verbatim shape and
    /// values (idle-measure.json, ASTRA Phase 12 workdir).
    const PHASE12_TIMERS: &str = r#"{
        "eyes":  {"period_ms": 2154.4, "delta_energy": 0.31, "method": "fft"},
        "brows": {"period_ms": 8259.1, "delta_energy": 0.12, "method": "fft"},
        "mouth": {"period_ms": 2250.3, "delta_energy": 0.22, "method": "fft"},
        "hair":  {"period_ms": 5007.8, "delta_energy": 0.44, "method": "fft"},
        "bell":  {"period_ms": 5070.6, "delta_energy": 0.18, "method": "fft"},
        "tail":  {"period_ms": 5051.5, "delta_energy": 0.26, "method": "fft"},
        "torso": {"period_ms": 2588.7, "delta_energy": 0.35, "method": "fft"}
    }"#;

    fn bench_schema() -> StrandSchema {
        StrandSchema::from_json(BENCH_SCHEMA).expect("bench schema parses")
    }

    #[test]
    fn bench_schema_validates_and_round_trips() {
        let schema = bench_schema();
        validate_schema(&schema).expect("bench schema is valid");
        let text = schema.to_json();
        let again = StrandSchema::from_json(&text).expect("round trip parses");
        assert_eq!(schema, again);
    }

    #[test]
    fn geometry_and_caps_are_derived_from_the_centreline() {
        let schema = bench_schema();
        let strand = &schema.strands[0];
        assert!((strand.length_px() - 106.0).abs() < 1e-9);
        let (radius_cap, length_cap) = strand.range_caps_px();
        assert!((radius_cap - 17.4).abs() < 1e-9);
        assert!((length_cap - 44.52).abs() < 1e-9);
    }

    /// Planted control: a range past the radius cap is
    /// refused, naming the strand, the request, and the cap.
    #[test]
    fn control_range_past_radius_cap_is_refused_by_name() {
        let mut schema = bench_schema();
        schema.strands[0].range_px = 20.0;
        let problems = validate_schema(&schema).expect_err("over-cap range refused");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("'strand'"), "{problems:?}");
        assert!(problems[0].contains("range_px 20"), "{problems:?}");
        assert!(problems[0].contains("radius cap 17.4"), "{problems:?}");
    }

    /// Planted control: a range past the length cap (with a
    /// radius wide enough to pass the radius cap) is
    /// refused by name too.
    #[test]
    fn control_range_past_length_cap_is_refused_by_name() {
        let mut schema = bench_schema();
        schema.strands[0].radius_px = 200.0;
        schema.strands[0].range_px = 50.0;
        let problems = validate_schema(&schema).expect_err("over-cap range refused");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("length cap 44.52"), "{problems:?}");
    }

    /// Planted control: a pin whose release radius does not
    /// exceed its fixed radius fails loudly, naming the pin.
    #[test]
    fn control_pin_release_not_beyond_fixed_fails_loudly() {
        for release in [8.0, 4.0] {
            let mut schema = bench_schema();
            schema.strands[0].pins[0].release_radius_px = release;
            let problems = validate_schema(&schema).expect_err("inconsistent pin refused");
            assert_eq!(problems.len(), 1, "{problems:?}");
            assert!(problems[0].contains("pin 0"), "{problems:?}");
            assert!(problems[0].contains("release_radius_px"), "{problems:?}");
            assert!(problems[0].contains("fixed_radius_px 8"), "{problems:?}");
        }
    }

    #[test]
    fn authored_period_band_is_enforced() {
        for bad in [0.1, 2.5] {
            let mut schema = bench_schema();
            schema.strands[0].period_s = Some(bad);
            let problems = validate_schema(&schema).expect_err("band enforced");
            assert!(
                problems.iter().any(|p| p.contains("authored period")),
                "{problems:?}"
            );
        }
    }

    #[test]
    fn measured_periods_seed_from_phase12_timers() {
        let timers = FeatureTimers::from_json(PHASE12_TIMERS).expect("timers parse");
        let mut schema = bench_schema();
        schema.strands[0].period_source = PeriodSource::MeasuredTimer;
        schema.strands[0].period_feature = Some("hair".to_string());
        schema.strands[0].period_s = None;
        // Unseeded, validation refuses by name.
        let problems = validate_schema(&schema).expect_err("unseeded refused");
        assert!(
            problems.iter().any(|p| p.contains("not seeded")),
            "{problems:?}"
        );
        let seeded = schema.seed_periods(&timers).expect("seeding works");
        assert_eq!(seeded, 1);
        let period = schema.strands[0].period_s.expect("seeded");
        assert!((period - 5.0078).abs() < 1e-9, "{period}");
        // 5.0078 s is outside the authored band and valid
        // as measured evidence: provenance is the difference.
        validate_schema(&schema).expect("seeded schema validates");
    }

    #[test]
    fn seeding_names_unknown_features_and_bad_periods() {
        let timers = FeatureTimers::from_json(PHASE12_TIMERS).expect("timers parse");
        let mut schema = bench_schema();
        schema.strands[0].period_source = PeriodSource::MeasuredTimer;
        schema.strands[0].period_feature = Some("antennae".to_string());
        let problems = schema.seed_periods(&timers).expect_err("unknown feature");
        assert!(problems[0].contains("antennae"), "{problems:?}");
        // The failed seed left the schema untouched.
        assert_eq!(schema.strands[0].period_s, Some(1.15));
    }

    #[test]
    fn measured_periods_validate_against_the_measured_bound() {
        let mut schema = bench_schema();
        schema.strands[0].period_source = PeriodSource::MeasuredTimer;
        schema.strands[0].period_feature = Some("hair".to_string());
        schema.strands[0].period_s = Some(12.0);
        let problems = validate_schema(&schema).expect_err("over bound refused");
        assert!(
            problems.iter().any(|p| p.contains("measured period 12")),
            "{problems:?}"
        );
    }

    #[test]
    fn compiler_inverts_the_period_against_the_globals() {
        let schema = bench_schema();
        let compiled = compile_schema(&schema, CompileGlobals::default()).expect("compiles");
        assert_eq!(compiled.physics_weight, Some(75.0));
        let strand = &compiled.strands[0];
        // g = 1.0 x 1000 x 9.8 = 9800; length = g (T/2pi)^2.
        assert!((strand.length_units - 328.30).abs() < 0.05, "{strand:?}");
        assert_eq!(strand.frequency_hz, 1.0);
        // Damping 1.0 -> zeta 0.5, the bench's hand-authored
        // angle_damping: the mapping's anchor point.
        assert_eq!(strand.damping_ratio, 0.5);
        // theta_cap = asin(16/106); scale = pi / theta_cap.
        assert!((strand.theta_cap_rad - 0.15153).abs() < 0.0001);
        assert!((strand.output_scale[0] - 20.733).abs() < 0.01);
        assert_eq!(strand.output_scale[0], strand.output_scale[1]);
        // Carried through, not dropped.
        assert_eq!(strand.phase_rad, 0.6);
        assert_eq!(strand.head_weight, 55.0);
        assert_eq!(strand.node_name, "strandPhys");
        assert_eq!(strand.param_uuid, 2003);
        // Compilation is deterministic.
        let again = compile_schema(&schema, CompileGlobals::default()).expect("compiles");
        assert_eq!(compiled, again);
    }

    #[test]
    fn zero_range_strand_compiles_to_a_pinned_output() {
        let mut schema = bench_schema();
        schema.strands[0].range_px = 0.0;
        let compiled = compile_schema(&schema, CompileGlobals::default()).expect("compiles");
        assert_eq!(compiled.strands[0].theta_cap_rad, 0.0);
        assert_eq!(compiled.strands[0].output_scale, [0.0, 0.0]);
    }

    #[test]
    fn spring_strand_carries_its_period_in_frequency() {
        let mut schema = bench_schema();
        schema.strands[0].model = StrandModel::SpringPendulum;
        let compiled = compile_schema(&schema, CompileGlobals::default()).expect("compiles");
        let strand = &compiled.strands[0];
        assert!((strand.frequency_hz - 1.0 / 1.15).abs() < 1e-12);
        let node = strand.node_json(1015);
        assert_eq!(node["model_type"], "SpringPendulum");
    }

    #[test]
    fn compiled_node_json_is_the_emitter_dialect() {
        let schema = bench_schema();
        let compiled = compile_schema(&schema, CompileGlobals::default()).expect("compiles");
        let node = compiled.strands[0].node_json(1015);
        assert_eq!(node["type"], "SimplePhysics");
        assert_eq!(node["param"], 2003);
        assert_eq!(node["model_type"], "Pendulum");
        assert_eq!(node["map_mode"], "AngleLength");
        assert_eq!(node["gravity"], 1.0);
        assert_eq!(node["local_only"], false);
    }

    #[test]
    fn pin_weight_follows_the_fixed_release_bands() {
        let schema = bench_schema();
        let strand = &schema.strands[0];
        // Pin centre (82,-43), fixed 8, release 26.
        assert_eq!(pin_weight(strand, [82.0, -43.0]), 0.0);
        assert_eq!(pin_weight(strand, [82.0, -35.0]), 0.0);
        // Mid-band (d = 17, t = 0.5): smoothstep(0.5) = 0.5.
        assert!((pin_weight(strand, [82.0, -26.0]) - 0.5).abs() < 1e-9);
        assert_eq!(pin_weight(strand, [82.0, -17.0]), 1.0);
        assert_eq!(pin_weight(strand, [82.0, 10.0]), 1.0);
        // No pins: full strength everywhere.
        let mut bare = bench_schema();
        bare.strands[0].pins.clear();
        assert_eq!(pin_weight(&bare.strands[0], [0.0, 0.0]), 1.0);
    }

    #[test]
    fn sway_axis_defaults_to_the_centreline_perpendicular() {
        let schema = bench_schema();
        let strand = &schema.strands[0];
        // Centreline runs +y; the perpendicular is -x.
        assert_eq!(strand.resolved_sway_axis(), [-1.0, 0.0]);
    }

    #[test]
    fn cross_strand_rules_are_named() {
        let mut schema = bench_schema();
        let mut second = schema.strands[0].clone();
        second.output_param_uuid = 2004;
        schema.strands.push(second);
        let problems = validate_schema(&schema).expect_err("duplicate refused");
        assert!(
            problems.iter().any(|p| p.contains("more than once")),
            "{problems:?}"
        );

        let mut schema = bench_schema();
        let mut second = schema.strands[0].clone();
        second.name = "other".to_string();
        second.layer = "Other".to_string();
        second.output_param_uuid = 2004;
        second.attach_to = Some("LaterLayer".to_string());
        schema.strands.push(second);
        let problems = validate_schema(&schema).expect_err("bad attach refused");
        assert!(
            problems
                .iter()
                .any(|p| p.contains("attach_to 'LaterLayer'")),
            "{problems:?}"
        );
        // Naming an earlier strand's layer is accepted.
        schema.strands[1].attach_to = Some("Strand".to_string());
        validate_schema(&schema).expect("earlier-layer attach validates");
    }

    #[test]
    fn unknown_schema_fields_are_refused() {
        let text = BENCH_SCHEMA.replace(
            "\"physics_weight\": 75,",
            "\"physics_weight\": 75, \"physic_weight\": 75,",
        );
        let problems = StrandSchema::from_json(&text).expect_err("typo refused");
        assert!(problems[0].contains("unknown field"), "{problems:?}");
    }

    /// Reference integration of the evaluator's rigid
    /// pendulum (torogao-rig `eval.rs`): RK4 at the bench
    /// gate's step, imparted angle 0.30 rad. Returns
    /// (max |theta|, zero crossings, early max, late max).
    fn integrate_rigid(
        length: f64,
        zeta: f64,
        g: f64,
        seconds: f64,
        late_from: f64,
    ) -> (f64, usize, f64, f64) {
        let dt: f64 = 0.0005;
        let w0 = (g / length).sqrt();
        let deriv = |v: [f64; 2]| [v[1], -w0 * w0 * v[0].sin() - v[1] * zeta * 2.0 * w0];
        let mut state: [f64; 2] = [0.30, 0.0];
        let mut max_abs: f64 = 0.0;
        let mut crossings = 0usize;
        let mut early: f64 = 0.0;
        let mut late: f64 = 0.0;
        let mut prev_sign = state[0].signum();
        let steps = (seconds / dt) as usize;
        for i in 0..=steps {
            let t = i as f64 * dt;
            let a = state[0].abs();
            max_abs = max_abs.max(a);
            if t < 1.0 {
                early = early.max(a);
            }
            if t > late_from {
                late = late.max(a);
            }
            let s = state[0].signum();
            if s != 0.0 && prev_sign != 0.0 && s != prev_sign {
                crossings += 1;
            }
            if s != 0.0 {
                prev_sign = s;
            }
            let k1 = deriv(state);
            let s2 = [state[0] + dt * k1[0] / 2.0, state[1] + dt * k1[1] / 2.0];
            let k2 = deriv(s2);
            let s3 = [state[0] + dt * k2[0] / 2.0, state[1] + dt * k2[1] / 2.0];
            let k3 = deriv(s3);
            let s4 = [state[0] + dt * k3[0], state[1] + dt * k3[1]];
            let k4 = deriv(s4);
            state = [
                state[0] + dt * (k1[0] + 2.0 * k2[0] + 2.0 * k3[0] + k4[0]) / 6.0,
                state[1] + dt * (k1[1] + 2.0 * k2[1] + 2.0 * k3[1] + k4[1]) / 6.0,
            ];
        }
        (max_abs, crossings, early, late)
    }

    /// The section 9 regime gate, run against the compiled
    /// constants under the evaluator's own equation and the
    /// bench payload's globals: bounded, oscillatory,
    /// settling.
    #[test]
    fn compiled_constants_pass_the_regime_gate() {
        let schema = bench_schema();
        let compiled = compile_schema(&schema, CompileGlobals::default()).expect("compiles");
        let strand = &compiled.strands[0];
        let g = 1.0 * 1000.0 * 9.8;
        let (max_abs, crossings, early, late) =
            integrate_rigid(strand.length_units, strand.damping_ratio, g, 6.0, 5.0);
        assert!(max_abs <= 0.30 + 1e-9, "bounded: {max_abs}");
        assert!(crossings >= 3, "oscillatory: {crossings} crossings");
        assert!(
            late <= 0.35 * early,
            "settling: late {late} vs early {early}"
        );
    }

    /// The measured hair period (5.0078 s) compiles to a
    /// long pendulum that still passes the regime gate over
    /// a longer window.
    #[test]
    fn measured_hair_period_compiles_and_settles() {
        let timers = FeatureTimers::from_json(PHASE12_TIMERS).expect("timers parse");
        let mut schema = bench_schema();
        schema.strands[0].period_source = PeriodSource::MeasuredTimer;
        schema.strands[0].period_feature = Some("hair".to_string());
        schema.strands[0].period_s = None;
        schema.seed_periods(&timers).expect("seeding works");
        let compiled = compile_schema(&schema, CompileGlobals::default()).expect("compiles");
        let strand = &compiled.strands[0];
        // length = 9800 x (5.0078/2pi)^2.
        assert!((strand.length_units - 6223.0).abs() < 5.0, "{strand:?}");
        let g = 1.0 * 1000.0 * 9.8;
        let (max_abs, crossings, early, late) =
            integrate_rigid(strand.length_units, strand.damping_ratio, g, 16.0, 15.0);
        assert!(max_abs <= 0.30 + 1e-9, "bounded: {max_abs}");
        assert!(crossings >= 3, "oscillatory: {crossings} crossings");
        assert!(
            late <= 0.35 * early,
            "settling: late {late} vs early {early}"
        );
    }
}
