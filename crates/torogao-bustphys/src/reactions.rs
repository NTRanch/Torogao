//! Character-reaction layer — deterministic outputs and input
//! translation over the existing feature sim (`features.rs`) and
//! the paired-spring model (`paired.rs`). Design of record: hatch
//! `~/workspace/jiggle-physics-re-20261230/REACTIONS.md`.
//!
//! One arousal integrator of record: this module never integrates
//! arousal itself. It (a) translates first-class interaction inputs
//! the feature spec does not name — nipple pinch, and jiggle energy
//! from the paired physics — into the feature sim's live-stim map,
//! (b) generates bust-size-adjusted feature specs (one parameter
//! source, `BreastSpec::volume_ml`, driving both the physics scale
//! and the reaction thresholds), and (c) reads feature state out
//! into face-expression vectors, voice cues for the estate voice
//! layer, and a milk-leak rate. Same inputs -> byte-identical
//! outputs; no wall clock, no randomness.
//!
//! Sexual-physiology numbers here are class `assumption`, like the
//! feature layer's own: labelled, never dressed up.

use crate::features::BreastFeatures;
use crate::spec::{Channel, Features, Zone};

/// Reference bust volume (ml): the size at which every size factor
/// in this module is exactly 1.
pub const REFERENCE_VOLUME_ML: f64 = 350.0;

/// Reaction-layer parameters. Plain data; a character or a scene
/// is a value of this struct.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReactionParams {
    /// Pinch -> Nipple-zone Pressure weight.
    pub pinch_pressure: f64,
    /// Pinch -> Nipple-zone Friction weight.
    pub pinch_friction: f64,
    /// Paired-physics energy -> Surface-zone Touch weight.
    pub jiggle_touch_gain: f64,
    /// Arousal at which leaking starts (0..1).
    pub leak_onset: f64,
    /// Leak rate at full arousal and full supply (ml/s).
    pub leak_rate_ml_s: f64,
    /// Arousal gain scales as (Vref/V)^exp: a larger bust answers
    /// the same stimulation more slowly (assumption class).
    pub size_gain_exp: f64,
    /// Orgasm threshold scales as (V/Vref)^exp, clamped into the
    /// spec's own declared range (assumption class).
    pub size_threshold_exp: f64,
}

impl ReactionParams {
    pub fn reference() -> Self {
        ReactionParams {
            pinch_pressure: 0.85,
            pinch_friction: 0.45,
            jiggle_touch_gain: 0.35,
            leak_onset: 0.62,
            leak_rate_ml_s: 0.05,
            size_gain_exp: 0.5,
            size_threshold_exp: 0.25,
        }
    }
}

/// Bust-size factor for one breast: 1 at the reference volume.
pub fn size_factor(volume_ml: f64) -> f64 {
    volume_ml / REFERENCE_VOLUME_ML
}

/// Generate the size-adjusted feature spec for a bust of
/// `volume_ml`: zone gains scale down and the orgasm threshold
/// scales up with size, each clamped into the parameter's own
/// declared range. The frozen source spec is never mutated — this
/// is spec *generation*, the same act as authoring a spec by hand.
pub fn size_adjusted_features(base: &Features, p: &ReactionParams, volume_ml: f64) -> Features {
    let f = size_factor(volume_ml);
    let gain_scale = f.powf(-p.size_gain_exp);
    let mut out = base.clone();
    for g in [
        &mut out.gains.areola,
        &mut out.gains.nipple,
        &mut out.gains.surface,
        &mut out.gains.base,
    ] {
        g.value = (g.value * gain_scale).clamp(g.range[0], g.range[1]);
    }
    let t = &mut out.orgasm.threshold;
    t.value = (t.value * f.powf(p.size_threshold_exp)).clamp(t.range[0], t.range[1]);
    out
}

/// Translate a nipple pinch (intensity 0..1) on one breast into
/// live-stim entries for the feature sim: Nipple-zone Pressure and
/// Friction, the two channels a pinch mechanically is. First-class
/// input here; the feature spec's closed channel set is untouched.
pub fn pinch_live(
    p: &ReactionParams,
    breast: usize,
    intensity: f64,
) -> [((usize, Zone, Channel), f64); 2] {
    let i = intensity.clamp(0.0, 1.0);
    [
        (
            (breast, Zone::Nipple, Channel::Pressure),
            i * p.pinch_pressure,
        ),
        (
            (breast, Zone::Nipple, Channel::Friction),
            i * p.pinch_friction,
        ),
    ]
}

/// Translate paired-physics jiggle energy into a Surface/Touch live
/// value: sustained jiggle is stimulation the feature sim can eat.
pub fn jiggle_live(
    p: &ReactionParams,
    breast: usize,
    energy: f64,
) -> ((usize, Zone, Channel), f64) {
    (
        (breast, Zone::Surface, Channel::Touch),
        (energy * p.jiggle_touch_gain).clamp(0.0, 1.0),
    )
}

/// Whole-face expression as a parameter vector in 0..1 — an output
/// of the arousal state, never keyframed independently of it.
/// Consumers (rig / Live2D / renderer) map the vector onto their
/// own parameter sets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Expression {
    /// Brow raise (surprise/pleading axis).
    pub brow: f64,
    /// Eye openness (1 = fully open; falls at high arousal).
    pub eyes: f64,
    /// Mouth openness.
    pub mouth: f64,
    /// Smile-to-grimace axis (0 = smile, 1 = grimace).
    pub strain: f64,
    /// Blush intensity.
    pub blush: f64,
}

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Map feature state to the expression vector. Bands are crossed
/// with smoothsteps, so the face moves continuously with arousal;
/// the orgasm event overrides toward the peak expression while it
/// fires, and erection sharpens the mid bands.
pub fn expression(f: &BreastFeatures) -> Expression {
    let a = f.arousal;
    let peak = if f.firing() { 1.0 } else { 0.0 };
    Expression {
        brow: (smoothstep(0.35, 0.85, a) + peak * 0.3).min(1.0),
        eyes: 1.0 - 0.55 * smoothstep(0.45, 0.95, a) - peak * 0.25,
        mouth: (smoothstep(0.3, 0.8, a) * 0.7 + peak * 0.3).min(1.0),
        strain: smoothstep(0.6, 1.0, a),
        blush: (smoothstep(0.2, 0.7, a) + f.erection * 0.15).min(1.0),
    }
}

/// A vocalisation cue for the estate voice layer (torori): data,
/// not audio. The voice layer renders cues with admitted synthetic
/// voices only; unadmitted renders stay candidates for the
/// Owner's ear.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceCue {
    pub tick: u64,
    pub kind: VoiceKind,
    /// 0..1, from arousal at cue time.
    pub intensity: f64,
    /// Semitone shift suggestion for the voice layer.
    pub pitch_semitones: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceKind {
    Breath,
    Moan,
    Cry,
}

/// Stateful cue emitter: watches arousal and the orgasm arc and
/// emits a cue when a band is crossed upward, plus a pulse train
/// while the orgasm event fires.
#[derive(Debug, Clone, Copy)]
pub struct VoiceTrack {
    band: u8,
    last_pulse_tick: u64,
}

impl VoiceTrack {
    pub fn new() -> Self {
        VoiceTrack {
            band: 0,
            last_pulse_tick: 0,
        }
    }

    fn band_of(arousal: f64) -> u8 {
        if arousal >= 0.75 {
            3
        } else if arousal >= 0.5 {
            2
        } else if arousal >= 0.25 {
            1
        } else {
            0
        }
    }

    /// Observe one tick of feature state; returns at most one cue.
    pub fn observe(&mut self, tick: u64, f: &BreastFeatures, dt: f64) -> Option<VoiceCue> {
        if f.firing() {
            // Contraction rhythm of the reference orgasm arc is
            // ~0.8 s; pulse at most at that rate.
            let min_gap = (0.8 / dt) as u64;
            if tick.saturating_sub(self.last_pulse_tick) >= min_gap.max(1) {
                self.last_pulse_tick = tick;
                return Some(VoiceCue {
                    tick,
                    kind: VoiceKind::Cry,
                    intensity: 1.0,
                    pitch_semitones: 3.0,
                });
            }
            return None;
        }
        let band = Self::band_of(f.arousal);
        if band > self.band {
            self.band = band;
            return Some(VoiceCue {
                tick,
                kind: if band >= 2 {
                    VoiceKind::Moan
                } else {
                    VoiceKind::Breath
                },
                intensity: f.arousal,
                pitch_semitones: f.arousal * 2.0,
            });
        }
        if band < self.band {
            self.band = band;
        }
        None
    }
}

impl Default for VoiceTrack {
    fn default() -> Self {
        Self::new()
    }
}

/// Milk leaking as a state output: above the onset arousal, leak
/// rate rises with arousal and with the supply still held. This is
/// spontaneous leaking; extraction (milking) is the feature layer's
/// own machinery and is not duplicated here.
pub fn leak_rate_ml_s(p: &ReactionParams, f: &BreastFeatures, supply_max_ml: f64) -> f64 {
    if supply_max_ml <= 0.0 {
        return 0.0;
    }
    let supply_frac = (f.supply_ml / supply_max_ml).clamp(0.0, 1.0);
    p.leak_rate_ml_s * smoothstep(p.leak_onset, 1.0, f.arousal) * supply_frac
}

/// Character authoring sliders — continuous 0..1 data, dual-usable
/// (set from code or by hand in a character spec). Consumed by the
/// physics (through `paired_adjust`), by geometry/material layers
/// (nipple size / colour outputs), and recorded with the character.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CharacterSliders {
    pub perkiness: f64,
    pub droop: f64,
    pub nipple_size: f64,
    /// Position on the nipple colour scale (see `nipple_colour`).
    pub nipple_color: f64,
}

impl CharacterSliders {
    /// Neutral character: every adjustment below is the identity.
    pub fn neutral() -> Self {
        CharacterSliders {
            perkiness: 0.5,
            droop: 0.5,
            nipple_size: 0.5,
            nipple_color: 0.5,
        }
    }

    fn clamp01(&self) -> Self {
        CharacterSliders {
            perkiness: self.perkiness.clamp(0.0, 1.0),
            droop: self.droop.clamp(0.0, 1.0),
            nipple_size: self.nipple_size.clamp(0.0, 1.0),
            nipple_color: self.nipple_color.clamp(0.0, 1.0),
        }
    }

    /// Nipple diameter (mm) the geometry layer should build:
    /// 6 mm at slider 0, 20 mm at slider 1.
    pub fn nipple_diameter_mm(&self) -> f64 {
        6.0 + 14.0 * self.clamp01().nipple_size
    }

    /// Nipple colour as an sRGB triple: a defined scale from a
    /// light rose (slider 0) to a deep brown (slider 1).
    pub fn nipple_colour(&self) -> [f64; 3] {
        let t = self.clamp01().nipple_color;
        let lo = [0.85, 0.55, 0.48];
        let hi = [0.36, 0.20, 0.15];
        [
            lo[0] + (hi[0] - lo[0]) * t,
            lo[1] + (hi[1] - lo[1]) * t,
            lo[2] + (hi[2] - lo[2]) * t,
        ]
    }
}

/// The paired-physics adjustment a slider set implies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairedAdjust {
    pub hz_scale: f64,
    pub travel_scale: f64,
    /// Rest sink (metres): how far the posed pair rests below its
    /// centres — a pose-layer offset, as in the reference model's
    /// own pose stage; the physics state is untouched by it.
    pub sink_m: f64,
}

/// Perkiness stiffens and quickens the pair; droop softens,
/// lengthens travel, and sinks the rest pose. At the neutral
/// sliders every scale is exactly 1 and the sink is the neutral
/// rest sink.
pub fn paired_adjust(s: &CharacterSliders) -> PairedAdjust {
    let s = s.clamp01();
    PairedAdjust {
        hz_scale: (1.0 + 0.30 * (s.perkiness - 0.5) * 2.0) * (1.0 - 0.20 * (s.droop - 0.5) * 2.0),
        travel_scale: (1.0 - 0.20 * (s.perkiness - 0.5) * 2.0)
            * (1.0 + 0.30 * (s.droop - 0.5) * 2.0),
        sink_m: 0.012 * (s.droop - 0.5) * 2.0,
    }
}

/// Apply a slider adjustment to pair parameters.
pub fn apply_adjust(
    p: &crate::paired::PairParams,
    adj: &PairedAdjust,
) -> crate::paired::PairParams {
    let mut out = *p;
    out.hz *= adj.hz_scale;
    out.travel *= adj.travel_scale;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::FeatureSim;
    use crate::spec::{Side, parse_spec};
    use std::collections::BTreeMap;

    const FEATURES_SPEC: &str = include_str!("../fixtures/features.json");

    fn features() -> (Features, FeatureSim) {
        let spec = parse_spec(FEATURES_SPEC).expect("fixture parses");
        let f = spec.features.clone().expect("fixture has features");
        let sim = FeatureSim::new(&f, &[Side::Left, Side::Right]);
        (f, sim)
    }

    /// Pinch is first-class: a sustained pinch on the left nipple
    /// raises left arousal strictly more than right (coupling only
    /// partly evens them).
    #[test]
    fn pinch_drives_arousal() {
        let (f, mut sim) = features();
        let p = ReactionParams::reference();
        let dt = 1.0 / 60.0;
        for tick in 0..600u64 {
            let mut live = BTreeMap::new();
            for ((b, z, c), v) in pinch_live(&p, 0, 1.0) {
                live.insert((b, z, c), v);
            }
            sim.step(&f, &[], &live, tick as f64 * dt, dt, tick, &mut Vec::new());
        }
        let l = sim.breasts[0].arousal;
        let r = sim.breasts[1].arousal;
        assert!(l > 0.3, "pinch barely moved arousal: {l}");
        assert!(l > r, "pinched side {l} should lead unpinched {r}");
    }

    /// The orgasm arc fires from pinch input alone, and the voice
    /// track emits a Cry cue while it fires.
    #[test]
    fn pinch_to_orgasm_with_voice_cues() {
        let (f, mut sim) = features();
        let p = ReactionParams::reference();
        let dt = 1.0 / 60.0;
        let mut voice = VoiceTrack::new();
        let mut saw_moan = false;
        let mut saw_cry = false;
        let mut fired = false;
        for tick in 0..3600u64 {
            let mut live = BTreeMap::new();
            for ((b, z, c), v) in pinch_live(&p, 0, 1.0) {
                live.insert((b, z, c), v);
            }
            for ((b, z, c), v) in pinch_live(&p, 1, 1.0) {
                live.insert((b, z, c), v);
            }
            sim.step(&f, &[], &live, tick as f64 * dt, dt, tick, &mut Vec::new());
            if sim.breasts[0].firing() {
                fired = true;
            }
            if let Some(cue) = voice.observe(tick, &sim.breasts[0], dt) {
                saw_moan |= cue.kind == VoiceKind::Moan;
                saw_cry |= cue.kind == VoiceKind::Cry;
            }
        }
        assert!(fired, "orgasm never fired under sustained pinch");
        assert!(saw_moan, "no moan cue on the way up");
        assert!(saw_cry, "no cry cue during the event");
    }

    /// Bust-size coupling: with size adjustment, the larger bust
    /// reaches the orgasm threshold later than the reference bust
    /// under identical pinch input (predicted direction: gains
    /// down, threshold up).
    #[test]
    fn bust_size_shifts_orgasm_timing() {
        let (f, _) = features();
        let p = ReactionParams::reference();
        let dt = 1.0 / 60.0;
        let fire_tick = |feats: &Features| -> Option<u64> {
            let mut sim = FeatureSim::new(feats, &[Side::Left, Side::Right]);
            for tick in 0..7200u64 {
                let mut live = BTreeMap::new();
                for b in 0..2 {
                    for ((bb, z, c), v) in pinch_live(&p, b, 1.0) {
                        live.insert((bb, z, c), v);
                    }
                }
                sim.step(
                    feats,
                    &[],
                    &live,
                    tick as f64 * dt,
                    dt,
                    tick,
                    &mut Vec::new(),
                );
                if sim.breasts[0].firing() {
                    return Some(tick);
                }
            }
            None
        };
        let small = size_adjusted_features(&f, &p, 200.0);
        let large = size_adjusted_features(&f, &p, 800.0);
        let t_small = fire_tick(&small).expect("small bust fires");
        let t_large = fire_tick(&large).expect("large bust fires");
        assert!(
            t_large > t_small,
            "large bust fired at {t_large}, small at {t_small} — wrong direction"
        );
    }

    /// Leak: zero below onset, positive above, and it stops when
    /// the supply is spent.
    #[test]
    fn leak_threshold_and_supply() {
        let (_, mut sim) = features();
        let p = ReactionParams::reference();
        sim.breasts[0].arousal = 0.3;
        assert_eq!(leak_rate_ml_s(&p, &sim.breasts[0], 400.0), 0.0);
        sim.breasts[0].arousal = 0.9;
        assert!(leak_rate_ml_s(&p, &sim.breasts[0], 400.0) > 0.0);
        sim.breasts[0].supply_ml = 0.0;
        assert_eq!(leak_rate_ml_s(&p, &sim.breasts[0], 400.0), 0.0);
    }

    /// Face: the expression vector moves monotonically with arousal
    /// on its principal axes and peaks during the event.
    #[test]
    fn expression_follows_arousal() {
        let (_, mut sim) = features();
        sim.breasts[0].arousal = 0.1;
        let calm = expression(&sim.breasts[0]);
        sim.breasts[0].arousal = 0.85;
        let heated = expression(&sim.breasts[0]);
        assert!(heated.blush > calm.blush);
        assert!(heated.mouth > calm.mouth);
        assert!(heated.eyes < calm.eyes);
    }

    /// Sliders: neutral is the identity adjustment; extremes move
    /// the pair in the predicted directions; serialisation
    /// round-trips.
    #[test]
    fn slider_round_trip_and_directions() {
        let neutral = CharacterSliders::neutral();
        let adj = paired_adjust(&neutral);
        assert_eq!(adj.hz_scale, 1.0);
        assert_eq!(adj.travel_scale, 1.0);
        assert_eq!(adj.sink_m, 0.0);

        let perky = CharacterSliders {
            perkiness: 1.0,
            ..neutral
        };
        let droopy = CharacterSliders {
            droop: 1.0,
            ..neutral
        };
        assert!(paired_adjust(&perky).hz_scale > 1.0);
        assert!(paired_adjust(&droopy).hz_scale < 1.0);
        assert!(paired_adjust(&droopy).travel_scale > 1.0);
        assert!(paired_adjust(&droopy).sink_m > 0.0);

        let json = serde_json::to_string(&neutral).expect("serialise");
        let back: CharacterSliders = serde_json::from_str(&json).expect("deserialise");
        assert_eq!(neutral, back);
        assert!(neutral.nipple_diameter_mm() > 0.0);
        let c = neutral.nipple_colour();
        assert!(
            (c[0] - 0.605).abs() < 1e-9
                && (c[1] - 0.375).abs() < 1e-9
                && (c[2] - 0.315).abs() < 1e-9
        );
    }

    /// Determinism: the whole reaction path over scripted input
    /// produces an identical trace on a twin run.
    #[test]
    fn reaction_trace_deterministic() {
        let run = || {
            let (f, mut sim) = features();
            let p = ReactionParams::reference();
            let dt = 1.0 / 60.0;
            let mut voice = VoiceTrack::new();
            let mut trace: Vec<u64> = Vec::new();
            for tick in 0..600u64 {
                let mut live = BTreeMap::new();
                for ((b, z, c), v) in pinch_live(&p, 0, (tick % 120) as f64 / 120.0) {
                    live.insert((b, z, c), v);
                }
                sim.step(&f, &[], &live, tick as f64 * dt, dt, tick, &mut Vec::new());
                let e = expression(&sim.breasts[0]);
                trace.push(e.blush.to_bits());
                trace.push(sim.breasts[0].arousal.to_bits());
                if let Some(cue) = voice.observe(tick, &sim.breasts[0], dt) {
                    trace.push(cue.tick);
                }
            }
            trace
        };
        assert_eq!(run(), run());
    }
}
