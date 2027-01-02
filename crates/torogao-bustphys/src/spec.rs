//! The frozen `bustphys/1` spec: closed key set, canonical form, SHA-256
//! freeze hash. Every physical parameter carries a value, a plausible
//! range, and a provenance class, following the census discipline of the
//! source work (literature / abstract / static-fit / assumption).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Errors are plain strings: this crate is a library + bin pair, and the
/// bin prints them verbatim. Tiger rule: every failure is named, none is
/// swallowed.
pub type Error = String;

pub fn err<T>(msg: impl Into<String>) -> Result<T, Error> {
    Err(msg.into())
}

/// Provenance class of a parameter, per the census discipline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Class {
    /// Value taken from a paper's text.
    Literature,
    /// Value taken from an abstract or summary only.
    Abstract,
    /// Fitted to a static / calibration test.
    StaticFit,
    /// No source found; an explicit assumption.
    Assumption,
}

impl Class {
    pub fn as_str(&self) -> &'static str {
        match self {
            Class::Literature => "literature",
            Class::Abstract => "abstract",
            Class::StaticFit => "static-fit",
            Class::Assumption => "assumption",
        }
    }
}

/// One physical parameter: value + plausible range + provenance class.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub value: f64,
    pub range: [f64; 2],
    pub class: Class,
}

impl Param {
    pub fn v(&self) -> f64 {
        self.value
    }
    fn check(&self, path: &str) -> Result<(), Error> {
        if !self.value.is_finite() || !self.range[0].is_finite() || !self.range[1].is_finite() {
            return err(format!("param {path}: non-finite value or range"));
        }
        if self.range[0] > self.range[1] {
            return err(format!("param {path}: range lo > hi"));
        }
        if self.value < self.range[0] || self.value > self.range[1] {
            return err(format!(
                "param {path}: value {} outside range [{}, {}]",
                self.value, self.range[0], self.range[1]
            ));
        }
        Ok(())
    }
}

/// A control-point curve, piecewise linear, clamped at the ends.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    pub points: Vec<[f64; 2]>,
}

impl Curve {
    pub fn eval(&self, x: f64) -> f64 {
        let pts = &self.points;
        if x <= pts[0][0] {
            return pts[0][1];
        }
        for w in pts.windows(2) {
            if x <= w[1][0] {
                let (x0, y0) = (w[0][0], w[0][1]);
                let (x1, y1) = (w[1][0], w[1][1]);
                return y0 + (y1 - y0) * (x - x0) / (x1 - x0);
            }
        }
        pts[pts.len() - 1][1]
    }
    fn check(&self, path: &str, unit_x: bool) -> Result<(), Error> {
        if self.points.len() < 2 {
            return err(format!("curve {path}: needs at least 2 points"));
        }
        for (i, p) in self.points.iter().enumerate() {
            if !p[0].is_finite() || !p[1].is_finite() {
                return err(format!("curve {path}: non-finite point {i}"));
            }
            if unit_x && !(0.0..=1.0).contains(&p[0]) {
                return err(format!("curve {path}: x={} outside [0,1]", p[0]));
            }
            if i > 0 && p[0] <= self.points[i - 1][0] {
                return err(format!("curve {path}: x not strictly increasing at {i}"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Zone {
    Areola,
    Nipple,
    Surface,
    Base,
}

impl Zone {
    pub fn idx(&self) -> usize {
        match self {
            Zone::Areola => 0,
            Zone::Nipple => 1,
            Zone::Surface => 2,
            Zone::Base => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Pressure,
    Friction,
    Suction,
    Touch,
}

impl Channel {
    pub fn idx(&self) -> usize {
        match self {
            Channel::Pressure => 0,
            Channel::Friction => 1,
            Channel::Suction => 2,
            Channel::Touch => 3,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tissue {
    /// Scale on the 5-term Mooney-Rivlin fat law (census: x0.235).
    pub fat_scale: Param,
    /// Gland stiffness as a multiple of fat (census: 2.3).
    pub gland_ratio: Param,
    /// Radial fraction inside which springs use the gland law.
    pub gland_fraction: Param,
    /// Bulk modulus, Pa (census: 50 kPa, near-incompressible). Drives
    /// the reduced model's volume-preservation pressure term.
    pub bulk_pa: Param,
    /// Strain-rate viscosity, Pa.s (census: 30).
    pub viscosity_pa_s: Param,
    /// Calibration multiplier on the dashpot coefficient (the source
    /// calibrated viscosity against the lift-and-release test; so do we).
    pub viscosity_scale: Param,
    /// Scale on the tet deviatoric strain-rate stress only. The
    /// reduced model's per-tet symmetric-gradient rate overstates the
    /// source's Green-strain-rate transfer at the model's step;
    /// identified against the free-drop gate (residuals lane,
    /// 2027-01-02). The bulk (volumetric) rate term keeps the full
    /// coefficient: it is load-bearing in the zero-g reference settle.
    pub deviatoric_rate_scale: Param,
    pub density_kg_m3: Param,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ligament {
    /// Tension-only below this stretch (census: 1.215).
    pub slack_lambda: Param,
    /// Effective stiffness, Pa (census: ~58 kPa at 1% volume fraction).
    pub stiffness_pa: Param,
    /// Density multiplier along septum / fold lines (census: x3).
    pub septum_multiplier: Param,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skin {
    /// Low-stretch stiffness, Pa (census: 10 kPa).
    pub k1_pa: Param,
    /// High-stretch stiffness, Pa (census: 344 kPa).
    pub k2_pa: Param,
    /// Stretch at which the second stage engages.
    pub crossover_lambda: Param,
    pub thickness_m: Param,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sliding {
    /// Shear stiffness of the layer behind the breast, Pa (census: 370).
    pub shear_pa: Param,
    pub thickness_m: Param,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LatticeSpec {
    pub sectors: u32,
    pub rings: u32,
    pub layers: u32,
}

/// Chest surround: the fat slab the breast is embedded in. The source
/// FEM builds the breast as a dome in a chest-wide layered mesh —
/// fat (0.012 + T) over a 3 mm sliding layer on muscle — and clamps
/// the slab perimeter at every depth roughly two base radii out, so
/// the dome's vertical mode works against the surround's confined
/// volume, not only against its own base anchors. Tier R carries the
/// same structure in reduced form: an annular tet slab around the
/// base circle, anchored through the sliding layer, outer ring fixed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surround {
    /// Outer extent of the annulus, as a multiple of the base radii
    /// (1.0 = the base circle itself). The source's fixed slab edge
    /// sits ~0.8–1.2 base radii beyond the rim, i.e. ~2x from centre.
    pub extent: Param,
    /// Thickness of the fat layer away from the breast, m (source
    /// construction: fat = 0.012 + T, so 12 mm off the dome).
    pub fat_thickness_m: Param,
    /// Radial bands in the annulus (discretization, as lattice counts).
    pub rings: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    /// Dome height as a fraction of base radius.
    pub projection: Param,
    /// Downward shift of the apex, as a fraction of dome height.
    pub droop: Param,
    /// Lateral widening of the base ellipse.
    pub width: Param,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreastSpec {
    pub side: Side,
    pub volume_ml: Param,
    pub shape: Shape,
    pub tissue: Tissue,
    pub ligament: Ligament,
    pub skin: Skin,
    pub sliding: Sliding,
    pub lattice: LatticeSpec,
    pub surround: Surround,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chest {
    /// Half the centre-to-centre spacing of the breasts, m.
    pub half_spacing_m: Param,
    /// Height of the breast centres above the torso pivot, m.
    pub centre_height_m: Param,
    /// Depth of the torso pivot behind the chest wall, m (census: 0.30).
    pub pivot_depth_m: Param,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub breasts: Vec<BreastSpec>,
    pub chest: Chest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Garment {
    pub fabric_stiffness_pa: Param,
    pub fabric_thickness_m: Param,
    /// Fit gap between garment and skin, m (census: 2 mm).
    pub fit_gap_m: Param,
    /// Coulomb friction coefficient (census: 0.23 dry skin).
    pub friction_mu: Param,
    pub contact_stiffness_n_m: Param,
    pub contact_damping: Param,
    /// Cup pre-strain: the shell is cut this fraction smaller than
    /// the body it covers (the source FEM's ease_cup = 0.07, class
    /// assumption there too), so the fabric and the contact start
    /// pre-loaded instead of slack (Stage 2c Leg 2).
    pub cup_ease: Param,
    /// Band pre-strain (the FEM's ease_band = 0.15, assumption):
    /// the band stays are cut short so the band grips from t=0.
    pub band_ease: Param,
    /// Band line: the band/shelf stay anchors sit this far below
    /// the inframammary fold, on the chest wall. The FEM sports
    /// shell is torso-closed well below the breast (its grid
    /// reaches ~47 mm below the fold at size m); the anchor line
    /// is the band's grip line, mid-band.
    pub band_drop_m: Param,
    pub band_stiffness_n_m: Param,
    pub band_damping: Param,
    pub strap_stiffness_n_m: Param,
    pub strap_damping: Param,
    pub mass_kg: Param,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Drive {
    /// Torso held at the t=0 pose; gravity only.
    Still,
    /// A named move from the census'd kinematics set.
    Move { name: String },
    /// Lift-and-release: settle, displace the dome upward, release.
    DropTest { lift_mm: Param },
    /// Authored torso keyframes: [time_s, [x,y,z]_m, [yaw,roll,pitch]_deg].
    Keyframes { keys: Vec<KeyFrame> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyFrame {
    pub t: f64,
    pub pos: [f64; 3],
    pub euler_deg: [f64; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneGains {
    pub areola: Param,
    pub nipple: Param,
    pub surface: Param,
    pub base: Param,
}

impl ZoneGains {
    pub fn get(&self, z: Zone) -> f64 {
        match z {
            Zone::Areola => self.areola.v(),
            Zone::Nipple => self.nipple.v(),
            Zone::Surface => self.surface.v(),
            Zone::Base => self.base.v(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelWeights {
    pub pressure: Param,
    pub friction: Param,
    pub suction: Param,
    pub touch: Param,
}

impl ChannelWeights {
    pub fn get(&self, c: Channel) -> f64 {
        match c {
            Channel::Pressure => self.pressure.v(),
            Channel::Friction => self.friction.v(),
            Channel::Suction => self.suction.v(),
            Channel::Touch => self.touch.v(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Integrator {
    /// Arousal decay time constant, s.
    pub tau_decay_s: Param,
    /// Positive feedback coefficient on arousal itself.
    pub feedback: Param,
    /// Cross-breast coupling rate, 1/s.
    pub couple_rate: Param,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Erection {
    pub gain: Param,
    /// Max extra protrusion as a fraction of tip-spring rest length.
    pub max_protrusion: Param,
    /// Tip stiffness gain at full erection.
    pub stiffness_gain: Param,
    pub tau_attack_s: Param,
    pub tau_release_s: Param,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CouplingCurves {
    /// Rest-shape volume scale vs arousal.
    pub swell: Curve,
    /// Stiffness multiplier vs arousal.
    pub firm: Curve,
    /// Damping multiplier vs arousal.
    pub damp: Curve,
    /// Sensitivity gain multiplier vs arousal.
    pub gain: Curve,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lactation {
    pub supply_max_ml: Param,
    /// Arousal at which let-down can trigger.
    pub letdown_arousal: Param,
    /// Delay between trigger and flow, s.
    pub letdown_latency_s: Param,
    pub flow_ml_s: Param,
    /// Supply recovery time constant when not flowing, s.
    pub recovery_tau_s: Param,
    /// How strongly supply depletion shrinks the volume baseline.
    pub volume_coupling: Param,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Milking {
    pub enabled: bool,
    pub wave_frequency_hz: Param,
    pub wave_amplitude_n: Param,
    /// Wave phase speed, path cycles per wave cycle.
    pub wave_cycles: Param,
    /// How much the squeeze wave feeds the areola stimulation channel.
    pub areola_coupling: Param,
    pub lactation: Lactation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refractory {
    /// Gain multiplier at refractory start.
    pub gain_factor: Param,
    /// Threshold raise at refractory start.
    pub threshold_delta: Param,
    /// Recovery time constant, s.
    pub tau_s: Param,
    /// Recovery fraction that must be crossed before re-firing.
    pub recovery_fraction: Param,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Orgasm {
    pub threshold: Param,
    /// Fire on the mean of both breasts instead of per-breast.
    pub combined: bool,
    pub burst_period_s: Param,
    pub duration_s: Param,
    /// Peak contraction force per surface node, N.
    pub contraction_n: Param,
    /// Firmness spike multiplier during the event.
    pub spike: Param,
    /// Relaxation undershoot after the event (fraction below baseline).
    pub overshoot: Param,
    pub overshoot_tau_s: Param,
    pub tremor_hz: Param,
    /// Tremor force per surface node, N.
    pub tremor_n: Param,
    pub refractory: Refractory,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Features {
    /// Areola outer radius as a fraction of base radius.
    pub areola_radius_frac: Param,
    pub gains: ZoneGains,
    pub channel_weights: ChannelWeights,
    pub integrator: Integrator,
    pub erection: Erection,
    pub curves: CouplingCurves,
    pub milking: Milking,
    pub orgasm: Orgasm,
}

/// One stimulation envelope on the frozen timeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StimEvent {
    pub breast: StimTarget,
    pub zone: Zone,
    pub channel: Channel,
    /// [time_s, intensity] control points, piecewise linear.
    pub points: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StimTarget {
    Left,
    Right,
    Both,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunCfg {
    pub dt_s: f64,
    pub duration_s: f64,
    pub settle_s: f64,
    pub seed: u64,
    pub trace_stride: u32,
}

/// The frozen spec, format `bustphys/1`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub format: String,
    pub body: Body,
    pub garment: Option<Garment>,
    pub drive: Drive,
    pub features: Option<Features>,
    pub timeline: Vec<StimEvent>,
    pub run: RunCfg,
}

/// Canonical JSON: object keys sorted, numbers via serde_json's
/// round-trip formatting. Independent of serde feature unification.
pub fn canonical_json(v: &serde_json::Value) -> String {
    let mut out = String::new();
    write_canonical(v, &mut out);
    out
}

fn write_canonical(v: &serde_json::Value, out: &mut String) {
    match v {
        serde_json::Value::Null => out.push_str("null"),
        serde_json::Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        serde_json::Value::Number(n) => out.push_str(&n.to_string()),
        serde_json::Value::String(s) => {
            out.push_str(&serde_json::to_string(s).expect("string escape cannot fail"));
        }
        serde_json::Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(x, out);
            }
            out.push(']');
        }
        serde_json::Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).expect("string escape cannot fail"));
                out.push(':');
                write_canonical(&m[*k], out);
            }
            out.push('}');
        }
    }
}

/// SHA-256 freeze hash of a spec text, over its canonical form.
pub fn freeze_hash(spec_text: &str) -> Result<String, Error> {
    let v: serde_json::Value =
        serde_json::from_str(spec_text).map_err(|e| format!("spec is not valid JSON: {e}"))?;
    let canon = canonical_json(&v);
    let digest = Sha256::digest(canon.as_bytes());
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Parse and fully validate a spec.
pub fn parse_spec(spec_text: &str) -> Result<Spec, Error> {
    let spec: Spec =
        serde_json::from_str(spec_text).map_err(|e| format!("spec parse failed: {e}"))?;
    spec.validate()?;
    Ok(spec)
}

impl Spec {
    pub fn validate(&self) -> Result<(), Error> {
        if self.format != "bustphys/1" {
            return err(format!(
                "format must be \"bustphys/1\", got {:?}",
                self.format
            ));
        }
        let n = self.body.breasts.len();
        if n == 0 || n > 2 {
            return err("body.breasts must hold 1 or 2 breasts");
        }
        if n == 2 && self.body.breasts[0].side == self.body.breasts[1].side {
            return err("two breasts must have distinct sides");
        }
        self.body
            .chest
            .half_spacing_m
            .check("chest.half_spacing_m")?;
        self.body
            .chest
            .centre_height_m
            .check("chest.centre_height_m")?;
        self.body.chest.pivot_depth_m.check("chest.pivot_depth_m")?;
        for (i, b) in self.body.breasts.iter().enumerate() {
            b.validate(i)?;
        }
        if let Some(g) = &self.garment {
            g.fat_scale_check()?;
        }
        match &self.drive {
            Drive::Still => {}
            Drive::Move { name } => {
                if crate::drive::move_table(name).is_none() {
                    return err(format!("unknown move name: {name}"));
                }
            }
            Drive::DropTest { lift_mm } => {
                lift_mm.check("drive.lift_mm")?;
                if lift_mm.v() <= 0.0 {
                    return err("drive.lift_mm must be positive");
                }
            }
            Drive::Keyframes { keys } => {
                if keys.len() < 2 {
                    return err("drive keyframes need at least 2 keys");
                }
                for (i, k) in keys.iter().enumerate() {
                    if !k.t.is_finite()
                        || k.pos
                            .iter()
                            .chain(k.euler_deg.iter())
                            .any(|x| !x.is_finite())
                    {
                        return err(format!("keyframe {i}: non-finite value"));
                    }
                    if i > 0 && k.t <= keys[i - 1].t {
                        return err("keyframe times must be strictly increasing");
                    }
                }
            }
        }
        if let Some(f) = &self.features {
            f.validate()?;
        }
        for (i, s) in self.timeline.iter().enumerate() {
            if s.points.len() < 2 {
                return err(format!("timeline {i}: needs at least 2 points"));
            }
            for (j, p) in s.points.iter().enumerate() {
                if !p[0].is_finite() || !p[1].is_finite() {
                    return err(format!("timeline {i}: non-finite point {j}"));
                }
                if p[0] < 0.0 {
                    return err(format!("timeline {i}: negative time"));
                }
                if !(0.0..=2.0).contains(&p[1]) {
                    return err(format!("timeline {i}: intensity {} outside [0, 2]", p[1]));
                }
                if j > 0 && p[0] <= s.points[j - 1][0] {
                    return err(format!("timeline {i}: times not strictly increasing"));
                }
            }
        }
        let r = &self.run;
        if !(r.dt_s.is_finite() && r.dt_s > 0.0 && r.dt_s <= 0.01) {
            return err("run.dt_s must be in (0, 0.01]");
        }
        if !(r.duration_s.is_finite() && (0.0..=3600.0).contains(&r.duration_s)) {
            return err("run.duration_s must be in [0, 3600]");
        }
        if !(r.settle_s.is_finite() && (0.0..=60.0).contains(&r.settle_s)) {
            return err("run.settle_s must be in [0, 60]");
        }
        if r.trace_stride == 0 {
            return err("run.trace_stride must be >= 1");
        }
        Ok(())
    }

    /// Every named parameter with its dotted path — the `inspect` table.
    pub fn param_table(&self) -> Vec<(String, Param)> {
        let mut out: Vec<(String, Param)> = Vec::new();
        let mut push = |path: String, p: &Param| out.push((path, *p));
        push(
            "chest.half_spacing_m".into(),
            &self.body.chest.half_spacing_m,
        );
        push(
            "chest.centre_height_m".into(),
            &self.body.chest.centre_height_m,
        );
        push("chest.pivot_depth_m".into(), &self.body.chest.pivot_depth_m);
        for (i, b) in self.body.breasts.iter().enumerate() {
            let p = format!("breasts[{i}]");
            push(format!("{p}.volume_ml"), &b.volume_ml);
            push(format!("{p}.shape.projection"), &b.shape.projection);
            push(format!("{p}.shape.droop"), &b.shape.droop);
            push(format!("{p}.shape.width"), &b.shape.width);
            push(format!("{p}.tissue.fat_scale"), &b.tissue.fat_scale);
            push(format!("{p}.tissue.gland_ratio"), &b.tissue.gland_ratio);
            push(
                format!("{p}.tissue.gland_fraction"),
                &b.tissue.gland_fraction,
            );
            push(format!("{p}.tissue.bulk_pa"), &b.tissue.bulk_pa);
            push(
                format!("{p}.tissue.viscosity_pa_s"),
                &b.tissue.viscosity_pa_s,
            );
            push(
                format!("{p}.tissue.viscosity_scale"),
                &b.tissue.viscosity_scale,
            );
            push(
                format!("{p}.tissue.deviatoric_rate_scale"),
                &b.tissue.deviatoric_rate_scale,
            );
            push(format!("{p}.tissue.density_kg_m3"), &b.tissue.density_kg_m3);
            push(
                format!("{p}.ligament.slack_lambda"),
                &b.ligament.slack_lambda,
            );
            push(
                format!("{p}.ligament.stiffness_pa"),
                &b.ligament.stiffness_pa,
            );
            push(
                format!("{p}.ligament.septum_multiplier"),
                &b.ligament.septum_multiplier,
            );
            push(format!("{p}.skin.k1_pa"), &b.skin.k1_pa);
            push(format!("{p}.skin.k2_pa"), &b.skin.k2_pa);
            push(
                format!("{p}.skin.crossover_lambda"),
                &b.skin.crossover_lambda,
            );
            push(format!("{p}.skin.thickness_m"), &b.skin.thickness_m);
            push(format!("{p}.sliding.shear_pa"), &b.sliding.shear_pa);
            push(format!("{p}.sliding.thickness_m"), &b.sliding.thickness_m);
            push(format!("{p}.surround.extent"), &b.surround.extent);
            push(
                format!("{p}.surround.fat_thickness_m"),
                &b.surround.fat_thickness_m,
            );
        }
        if let Some(g) = &self.garment {
            push("garment.fabric_stiffness_pa".into(), &g.fabric_stiffness_pa);
            push("garment.fabric_thickness_m".into(), &g.fabric_thickness_m);
            push("garment.fit_gap_m".into(), &g.fit_gap_m);
            push("garment.friction_mu".into(), &g.friction_mu);
            push(
                "garment.contact_stiffness_n_m".into(),
                &g.contact_stiffness_n_m,
            );
            push("garment.contact_damping".into(), &g.contact_damping);
            push("garment.cup_ease".into(), &g.cup_ease);
            push("garment.band_ease".into(), &g.band_ease);
            push("garment.band_drop_m".into(), &g.band_drop_m);
            push("garment.band_stiffness_n_m".into(), &g.band_stiffness_n_m);
            push("garment.band_damping".into(), &g.band_damping);
            push("garment.strap_stiffness_n_m".into(), &g.strap_stiffness_n_m);
            push("garment.strap_damping".into(), &g.strap_damping);
            push("garment.mass_kg".into(), &g.mass_kg);
        }
        if let Drive::DropTest { lift_mm } = &self.drive {
            push("drive.lift_mm".into(), lift_mm);
        }
        if let Some(f) = &self.features {
            push("features.areola_radius_frac".into(), &f.areola_radius_frac);
            push("features.gains.areola".into(), &f.gains.areola);
            push("features.gains.nipple".into(), &f.gains.nipple);
            push("features.gains.surface".into(), &f.gains.surface);
            push("features.gains.base".into(), &f.gains.base);
            push(
                "features.channel_weights.pressure".into(),
                &f.channel_weights.pressure,
            );
            push(
                "features.channel_weights.friction".into(),
                &f.channel_weights.friction,
            );
            push(
                "features.channel_weights.suction".into(),
                &f.channel_weights.suction,
            );
            push(
                "features.channel_weights.touch".into(),
                &f.channel_weights.touch,
            );
            push(
                "features.integrator.tau_decay_s".into(),
                &f.integrator.tau_decay_s,
            );
            push(
                "features.integrator.feedback".into(),
                &f.integrator.feedback,
            );
            push(
                "features.integrator.couple_rate".into(),
                &f.integrator.couple_rate,
            );
            push("features.erection.gain".into(), &f.erection.gain);
            push(
                "features.erection.max_protrusion".into(),
                &f.erection.max_protrusion,
            );
            push(
                "features.erection.stiffness_gain".into(),
                &f.erection.stiffness_gain,
            );
            push(
                "features.erection.tau_attack_s".into(),
                &f.erection.tau_attack_s,
            );
            push(
                "features.erection.tau_release_s".into(),
                &f.erection.tau_release_s,
            );
            push(
                "features.milking.wave_frequency_hz".into(),
                &f.milking.wave_frequency_hz,
            );
            push(
                "features.milking.wave_amplitude_n".into(),
                &f.milking.wave_amplitude_n,
            );
            push(
                "features.milking.wave_cycles".into(),
                &f.milking.wave_cycles,
            );
            push(
                "features.milking.areola_coupling".into(),
                &f.milking.areola_coupling,
            );
            push(
                "features.milking.lactation.supply_max_ml".into(),
                &f.milking.lactation.supply_max_ml,
            );
            push(
                "features.milking.lactation.letdown_arousal".into(),
                &f.milking.lactation.letdown_arousal,
            );
            push(
                "features.milking.lactation.letdown_latency_s".into(),
                &f.milking.lactation.letdown_latency_s,
            );
            push(
                "features.milking.lactation.flow_ml_s".into(),
                &f.milking.lactation.flow_ml_s,
            );
            push(
                "features.milking.lactation.recovery_tau_s".into(),
                &f.milking.lactation.recovery_tau_s,
            );
            push(
                "features.milking.lactation.volume_coupling".into(),
                &f.milking.lactation.volume_coupling,
            );
            push("features.orgasm.threshold".into(), &f.orgasm.threshold);
            push(
                "features.orgasm.burst_period_s".into(),
                &f.orgasm.burst_period_s,
            );
            push("features.orgasm.duration_s".into(), &f.orgasm.duration_s);
            push(
                "features.orgasm.contraction_n".into(),
                &f.orgasm.contraction_n,
            );
            push("features.orgasm.spike".into(), &f.orgasm.spike);
            push("features.orgasm.overshoot".into(), &f.orgasm.overshoot);
            push(
                "features.orgasm.overshoot_tau_s".into(),
                &f.orgasm.overshoot_tau_s,
            );
            push("features.orgasm.tremor_hz".into(), &f.orgasm.tremor_hz);
            push("features.orgasm.tremor_n".into(), &f.orgasm.tremor_n);
            push(
                "features.orgasm.refractory.gain_factor".into(),
                &f.orgasm.refractory.gain_factor,
            );
            push(
                "features.orgasm.refractory.threshold_delta".into(),
                &f.orgasm.refractory.threshold_delta,
            );
            push(
                "features.orgasm.refractory.tau_s".into(),
                &f.orgasm.refractory.tau_s,
            );
            push(
                "features.orgasm.refractory.recovery_fraction".into(),
                &f.orgasm.refractory.recovery_fraction,
            );
        }
        out
    }
}

impl BreastSpec {
    fn validate(&self, idx: usize) -> Result<(), Error> {
        let p = format!("breasts[{idx}]");
        self.volume_ml.check(&format!("{p}.volume_ml"))?;
        if !(10.0..=5000.0).contains(&self.volume_ml.v()) {
            return err(format!("{p}.volume_ml outside (10, 5000)"));
        }
        self.shape
            .projection
            .check(&format!("{p}.shape.projection"))?;
        self.shape.droop.check(&format!("{p}.shape.droop"))?;
        self.shape.width.check(&format!("{p}.shape.width"))?;
        if self.shape.projection.v() <= 0.0 {
            return err(format!("{p}.shape.projection must be positive"));
        }
        self.tissue
            .fat_scale
            .check(&format!("{p}.tissue.fat_scale"))?;
        self.tissue
            .gland_ratio
            .check(&format!("{p}.tissue.gland_ratio"))?;
        self.tissue
            .gland_fraction
            .check(&format!("{p}.tissue.gland_fraction"))?;
        self.tissue.bulk_pa.check(&format!("{p}.tissue.bulk_pa"))?;
        if self.tissue.bulk_pa.v() <= 0.0 {
            return err(format!("{p}.tissue.bulk_pa must be positive"));
        }
        self.tissue
            .viscosity_pa_s
            .check(&format!("{p}.tissue.viscosity_pa_s"))?;
        self.tissue
            .viscosity_scale
            .check(&format!("{p}.tissue.viscosity_scale"))?;
        self.tissue
            .deviatoric_rate_scale
            .check(&format!("{p}.tissue.deviatoric_rate_scale"))?;
        self.tissue
            .density_kg_m3
            .check(&format!("{p}.tissue.density_kg_m3"))?;
        if self.tissue.fat_scale.v() <= 0.0 || self.tissue.density_kg_m3.v() <= 0.0 {
            return err(format!(
                "{p}.tissue: fat_scale and density must be positive"
            ));
        }
        if self.tissue.viscosity_pa_s.v() < 0.0 || self.tissue.viscosity_scale.v() < 0.0 {
            return err(format!("{p}.tissue: viscosity must be non-negative"));
        }
        self.ligament
            .slack_lambda
            .check(&format!("{p}.ligament.slack_lambda"))?;
        self.ligament
            .stiffness_pa
            .check(&format!("{p}.ligament.stiffness_pa"))?;
        self.ligament
            .septum_multiplier
            .check(&format!("{p}.ligament.septum_multiplier"))?;
        if self.ligament.stiffness_pa.v() <= 0.0 || self.ligament.slack_lambda.v() < 1.0 {
            return err(format!(
                "{p}.ligament: stiffness positive, slack_lambda >= 1"
            ));
        }
        self.skin.k1_pa.check(&format!("{p}.skin.k1_pa"))?;
        self.skin.k2_pa.check(&format!("{p}.skin.k2_pa"))?;
        self.skin
            .crossover_lambda
            .check(&format!("{p}.skin.crossover_lambda"))?;
        self.skin
            .thickness_m
            .check(&format!("{p}.skin.thickness_m"))?;
        if self.skin.k1_pa.v() <= 0.0
            || self.skin.k2_pa.v() <= 0.0
            || self.skin.thickness_m.v() <= 0.0
        {
            return err(format!(
                "{p}.skin: stiffnesses and thickness must be positive"
            ));
        }
        self.sliding
            .shear_pa
            .check(&format!("{p}.sliding.shear_pa"))?;
        self.sliding
            .thickness_m
            .check(&format!("{p}.sliding.thickness_m"))?;
        if self.sliding.shear_pa.v() <= 0.0 || self.sliding.thickness_m.v() <= 0.0 {
            return err(format!("{p}.sliding: shear and thickness must be positive"));
        }
        let l = &self.lattice;
        if !(3..=48).contains(&l.sectors)
            || !(2..=8).contains(&l.rings)
            || !(2..=8).contains(&l.layers)
        {
            return err(format!(
                "{p}.lattice: sectors 3..=48, rings 2..=8, layers 2..=8"
            ));
        }
        self.surround
            .extent
            .check(&format!("{p}.surround.extent"))?;
        self.surround
            .fat_thickness_m
            .check(&format!("{p}.surround.fat_thickness_m"))?;
        if self.surround.extent.v() <= 1.05 {
            return err(format!(
                "{p}.surround.extent must exceed the base circle (1.05)"
            ));
        }
        if self.surround.fat_thickness_m.v() <= 0.0 {
            return err(format!("{p}.surround.fat_thickness_m must be positive"));
        }
        if !(1..=8).contains(&self.surround.rings) {
            return err(format!("{p}.surround.rings must be in 1..=8"));
        }
        Ok(())
    }
}

impl Garment {
    fn fat_scale_check(&self) -> Result<(), Error> {
        self.fabric_stiffness_pa
            .check("garment.fabric_stiffness_pa")?;
        self.fabric_thickness_m
            .check("garment.fabric_thickness_m")?;
        self.fit_gap_m.check("garment.fit_gap_m")?;
        self.friction_mu.check("garment.friction_mu")?;
        self.contact_stiffness_n_m
            .check("garment.contact_stiffness_n_m")?;
        self.contact_damping.check("garment.contact_damping")?;
        self.cup_ease.check("garment.cup_ease")?;
        self.band_ease.check("garment.band_ease")?;
        self.band_drop_m.check("garment.band_drop_m")?;
        self.band_stiffness_n_m
            .check("garment.band_stiffness_n_m")?;
        self.band_damping.check("garment.band_damping")?;
        self.strap_stiffness_n_m
            .check("garment.strap_stiffness_n_m")?;
        self.strap_damping.check("garment.strap_damping")?;
        self.mass_kg.check("garment.mass_kg")?;
        if self.fit_gap_m.v() <= 0.0
            || self.fabric_stiffness_pa.v() <= 0.0
            || self.mass_kg.v() <= 0.0
        {
            return err("garment: fit_gap, fabric stiffness and mass must be positive");
        }
        if !(0.0..=1.5).contains(&self.friction_mu.v()) {
            return err("garment.friction_mu must be in [0, 1.5]");
        }
        if self.contact_stiffness_n_m.v() < 0.0
            || self.band_stiffness_n_m.v() < 0.0
            || self.strap_stiffness_n_m.v() < 0.0
        {
            return err("garment: contact/band/strap stiffness must be non-negative");
        }
        Ok(())
    }
}

impl Features {
    fn validate(&self) -> Result<(), Error> {
        self.areola_radius_frac
            .check("features.areola_radius_frac")?;
        if !(0.0..=1.0).contains(&self.areola_radius_frac.v()) {
            return err("features.areola_radius_frac must be in [0, 1]");
        }
        for (name, p) in [
            ("gains.areola", &self.gains.areola),
            ("gains.nipple", &self.gains.nipple),
            ("gains.surface", &self.gains.surface),
            ("gains.base", &self.gains.base),
            ("channel_weights.pressure", &self.channel_weights.pressure),
            ("channel_weights.friction", &self.channel_weights.friction),
            ("channel_weights.suction", &self.channel_weights.suction),
            ("channel_weights.touch", &self.channel_weights.touch),
            ("integrator.tau_decay_s", &self.integrator.tau_decay_s),
            ("integrator.feedback", &self.integrator.feedback),
            ("integrator.couple_rate", &self.integrator.couple_rate),
            ("erection.gain", &self.erection.gain),
            ("erection.max_protrusion", &self.erection.max_protrusion),
            ("erection.stiffness_gain", &self.erection.stiffness_gain),
            ("erection.tau_attack_s", &self.erection.tau_attack_s),
            ("erection.tau_release_s", &self.erection.tau_release_s),
            ("milking.wave_frequency_hz", &self.milking.wave_frequency_hz),
            ("milking.wave_amplitude_n", &self.milking.wave_amplitude_n),
            ("milking.wave_cycles", &self.milking.wave_cycles),
            ("milking.areola_coupling", &self.milking.areola_coupling),
            (
                "milking.lactation.supply_max_ml",
                &self.milking.lactation.supply_max_ml,
            ),
            (
                "milking.lactation.letdown_arousal",
                &self.milking.lactation.letdown_arousal,
            ),
            (
                "milking.lactation.letdown_latency_s",
                &self.milking.lactation.letdown_latency_s,
            ),
            (
                "milking.lactation.flow_ml_s",
                &self.milking.lactation.flow_ml_s,
            ),
            (
                "milking.lactation.recovery_tau_s",
                &self.milking.lactation.recovery_tau_s,
            ),
            (
                "milking.lactation.volume_coupling",
                &self.milking.lactation.volume_coupling,
            ),
            ("orgasm.threshold", &self.orgasm.threshold),
            ("orgasm.burst_period_s", &self.orgasm.burst_period_s),
            ("orgasm.duration_s", &self.orgasm.duration_s),
            ("orgasm.contraction_n", &self.orgasm.contraction_n),
            ("orgasm.spike", &self.orgasm.spike),
            ("orgasm.overshoot", &self.orgasm.overshoot),
            ("orgasm.overshoot_tau_s", &self.orgasm.overshoot_tau_s),
            ("orgasm.tremor_hz", &self.orgasm.tremor_hz),
            ("orgasm.tremor_n", &self.orgasm.tremor_n),
            (
                "orgasm.refractory.gain_factor",
                &self.orgasm.refractory.gain_factor,
            ),
            (
                "orgasm.refractory.threshold_delta",
                &self.orgasm.refractory.threshold_delta,
            ),
            ("orgasm.refractory.tau_s", &self.orgasm.refractory.tau_s),
            (
                "orgasm.refractory.recovery_fraction",
                &self.orgasm.refractory.recovery_fraction,
            ),
        ] {
            p.check(&format!("features.{name}"))?;
        }
        if self.integrator.tau_decay_s.v() <= 0.0
            || self.erection.tau_attack_s.v() <= 0.0
            || self.erection.tau_release_s.v() <= 0.0
            || self.milking.lactation.recovery_tau_s.v() <= 0.0
            || self.orgasm.refractory.tau_s.v() <= 0.0
            || self.orgasm.overshoot_tau_s.v() <= 0.0
            || self.orgasm.burst_period_s.v() <= 0.0
            || self.orgasm.duration_s.v() <= 0.0
        {
            return err("features: all time constants and event durations must be positive");
        }
        if !(0.0..=1.0).contains(&self.orgasm.threshold.v()) || self.orgasm.threshold.v() == 0.0 {
            return err("features.orgasm.threshold must be in (0, 1]");
        }
        let rf = &self.orgasm.refractory;
        if !(0.0..=1.0).contains(&rf.gain_factor.v())
            || !(0.0..=1.0).contains(&rf.recovery_fraction.v())
            || rf.recovery_fraction.v() == 0.0
        {
            return err(
                "features.orgasm.refractory: gain_factor in [0,1], recovery_fraction in (0,1]",
            );
        }
        if self.milking.lactation.supply_max_ml.v() < 0.0
            || self.milking.lactation.flow_ml_s.v() < 0.0
        {
            return err("features.milking.lactation: supply and flow must be non-negative");
        }
        self.curves.swell.check("curves.swell", true)?;
        self.curves.firm.check("curves.firm", true)?;
        self.curves.damp.check("curves.damp", true)?;
        self.curves.gain.check("curves.gain", true)?;
        Ok(())
    }
}
