//! The §9.3 hybrid reaction engine (PLAN softbody-reaction
//! §9.3, Owner ruling 2026-11-29 18:08 PT): an authored spine
//! owns pose/face intent, a procedural surface binds per-girl
//! through her declaration's reaction block, and the trial's
//! arm-B procedural engine fills every event/channel the spine
//! does not cover.
//!
//! Provenance: the procedural engine, the surface gauge, and
//! the spine envelope clips are the §9.3 trial's arms B and C
//! (branch `pax/softbody-trial-b-20261129`, tip `af5b77a` —
//! deadband fix `921c63e`, adopted decay tau 1.4 s `af5b77a`)
//! promoted from example to library; the gate example
//! (`examples/reaction_gate.rs`) reproduces the trial's
//! recorded arm-B trajectory hashes from this library code
//! before it measures anything — arm B's arithmetic is
//! unchanged. The trial record is
//! `trial-b-reaction/COMPARISON.md` beside the programme
//! plan, including all addenda.
//!
//! T2-C2 consistency cure (2026-11-29): the surface gauge now
//! follows arm B's own conditioning law — its continuous
//! substrate-signal drive (the dent term) is deadbanded by
//! the SAME rest baseline from the SAME calibration run, and
//! its arousal decay takes the reaction profile's
//! `decay_tau_s` instead of its trial-fixed 1.6 s. One
//! calibration and one tau per profile, both layers. (The
//! trial's arm-C surface read raw dent and decayed at 1.6 s;
//! stage T2-C measured the cost: the hybrid's unscripted
//! recovery margin ran 1 tick worse than arm B's baseline.)
//!
//! F2 extractor calibration lifecycle (2026-11-30, fix
//! design F2): the signal extractor's contact test is
//! PER-REGION and calibrated, not a global baseline captured
//! from an unstepped sim. A region resting in contact (its
//! contact factor saturates, so a factor threshold can never
//! fire on it) reports contact when its press or seat DEPTH
//! grows at least [`CONTACT_DEPTH_GROWTH_M`] past its frozen
//! rest baseline; a region not resting in contact keeps the
//! factor test against its own baseline. Baselines freeze
//! from the settled window of the same 240-tick no-event run
//! that feeds [`calibrate_rest`], via the extractor's
//! observe/finish lifecycle; the evaluator drives that
//! window itself inside `calibrate_reaction` and does not
//! step the reaction engine live until calibration has
//! completed. A garment swap does not invalidate a frozen
//! calibration (garment state scales event response; it is
//! not a contact baseline).
//!
//! F4 adoption (Owner ruling 2026-11-30 07:54 PT, on the
//! F4 evidence battery): the production extraction is
//! TRANSPORT-COMPENSATED — `tip_disp_m` measures each chain
//! tip against the same tick's posed skeleton with no
//! softbody (FK tip), so the signal reads tissue lag, not
//! skeletal transport. The rest-relative extraction remains
//! reachable as the control ([`SignalExtractor::extract`]);
//! production consumers (the evaluator) call
//! [`SignalExtractor::extract_with_fk_tips`]. On a static
//! carrier FK tips equal rest tips and the two extractions
//! agree bit-for-bit, which is why every static-carrier
//! record (trial, T2-C/T2-C2) stands unmoved. The tip
//! term's full scale is [`TIP_FULL_SCALE_M`], set with the
//! F2 baseline structure per the same ruling.
//!
//! Composition rule (explicit, deterministic — the hybrid
//! contract):
//! - The 14 intent channels (face morphs + pose channels,
//!   [`INTENT_CHANNELS`]): while an active spine clip authors
//!   the channel at this tick, the spine value wins and the
//!   procedural intent for that channel is suppressed; where
//!   no clip covers the channel, arm B's procedural intent
//!   fills it. An event no clip was authored for therefore
//!   still gets a performed reaction at latency 0.
//! - The 8 surface channels (arch, recoil, tremor, bust
//!   settle, the four material params): output is
//!   `clamp01(surface + spine)` — the procedural surface is
//!   always additive within its declared gains, and spine
//!   clips may add their authored arch/recoil/settle on top,
//!   exactly as the trial's arm C composed them.
//! - All three layers step every tick (state continuity is
//!   never gated by coverage), and every output is clamped
//!   to [0, 1] by the same `clamp01` the trial used.
//!
//! Determinism (D-197): fixed step, no wall clock, no RNG;
//! the only transcendentals are `exp`/`sin` through the pinned
//! build's libm, as in the trial. The engine's step constant
//! is the f64 `1/60` the trial used — deliberately NOT the
//! softbody solver's f32 `FIXED_STEP`, whose f32 rounding
//! would change the gated trajectories; drivers step this
//! engine once per softbody tick (1:1 at the estate rate).

use crate::math::{Mat4, Vec3};
use crate::model::{ReactionDecl, ReactionProfile, RegionKind, SoftbodyDecl};
use crate::softbody::SoftbodySim;

/// Reaction output channel count (the trial's output set).
pub const CHANNEL_COUNT: usize = 22;
/// Intent channel count (face + pose; spine-owned).
pub const INTENT_COUNT: usize = 14;
/// Engine step, seconds (f64; see the module docs).
pub const DT: f64 = 1.0 / 60.0;
/// Rest-calibration run length, ticks (trial of record).
pub const CALIBRATION_TICKS: usize = 240;
/// Settled window at the end of a calibration run, ticks.
pub const SETTLED_WINDOW_TICKS: usize = 60;
/// Depth growth past a resting region's frozen baseline at
/// which the extractor reports contact for that region,
/// metres (F2): the factor test cannot see a resting region
/// (its factor is saturated), so contact growth on it is a
/// depth measurement. 5 mm sits far above rest-depth jitter
/// on a settled carrier and far below any authored contact.
pub const CONTACT_DEPTH_GROWTH_M: f64 = 0.005;
/// Full scale of the engine's tip-displacement drive term,
/// metres of tip excess over the rest baseline at which
/// the term saturates.
///
/// Derivation (F4 adoption, Owner ruling 2026-11-30
/// 07:54 PT; full record in FIX-IMPLEMENTATION-RECORD.md):
/// the historical 0.06 was tuned on static-carrier
/// impulses against the rest-relative signal. Against the
/// compensated signal with the F2-calibrated baseline on
/// the F1-cured admitted carrier (baseline 13.66 mm), the
/// frozen clip set's compensated lag distribution reads:
/// idle p95 excess 16.5 mm, REACH p95 excess 69.3 mm,
/// maximum observed lag 86.8 mm (upper arms, every clip).
/// The full scale is set to that maximum, rounded to the
/// nearest mm — 0.087, inside the ruling's 85-90 mm band —
/// so only reach-peak and spank-class lag approaches full
/// scale: at 0.087 the REACH-peak tip drive is 0.84, the
/// spank's buttock excess (61.7 mm lag) reads 0.55, and
/// ordinary idle motion reads 0.19. Battery-verified: the
/// spank-visibility control trips at this scale on the
/// production carrier (intent margin +0.154 over the
/// 0.10 bar; at 0.06 it did not trip, margin -0.076 —
/// the animation's own floor drowned it).
pub const TIP_FULL_SCALE_M: f64 = 0.087;

/// Channel index: `Fac_Eye_Close`.
pub const CH_EYE_CLOSE: usize = 0;
/// Channel index: `Fac_Eye_HalfClose`.
pub const CH_EYE_HALF: usize = 1;
/// Channel index: `Fac_Ebr_Down`.
pub const CH_EBR_DOWN: usize = 2;
/// Channel index: `Fac_Ebr_Sad`.
pub const CH_EBR_SAD: usize = 3;
/// Channel index: `Fac_Mth_Open`.
pub const CH_MTH_OPEN: usize = 4;
/// Channel index: `Fac_Mth_Shout`.
pub const CH_MTH_SHOUT: usize = 5;
/// Channel index: `Fac_Blush`.
pub const CH_BLUSH: usize = 6;
/// Channel index: `Fac_Blush_Spread`.
pub const CH_BLUSH_SPREAD: usize = 7;
/// Channel index: `Fac_Pupil_Dilate`.
pub const CH_PUPIL: usize = 8;
/// Channel index: `Fac_Tear_Sheen`.
pub const CH_TEAR: usize = 9;
/// Channel index: `spine_arch` (surface).
pub const CH_ARCH: usize = 10;
/// Channel index: `recoil` (surface).
pub const CH_RECOIL: usize = 11;
/// Channel index: `tremor` (surface).
pub const CH_TREMOR: usize = 12;
/// Channel index: `Bust_Settle` (surface coupling).
pub const CH_BUST_SETTLE: usize = 13;
/// Channel index: `Bust_Lift`.
pub const CH_BUST_LIFT: usize = 14;
/// Channel index: `Hair_Swing_L`.
pub const CH_HAIR_L: usize = 15;
/// Channel index: `Hair_Swing_R`.
pub const CH_HAIR_R: usize = 16;
/// Channel index: `breath_disturbance`.
pub const CH_BREATH: usize = 17;
/// Channel index: `param:skin_flush` (surface).
pub const CH_SKIN_FLUSH: usize = 18;
/// Channel index: `param:eye_gloss` (surface).
pub const CH_EYE_GLOSS: usize = 19;
/// Channel index: `param:tear_film` (surface).
pub const CH_TEAR_FILM: usize = 20;
/// Channel index: `param:surface_sheen` (surface).
pub const CH_SHEEN: usize = 21;

/// Output channel names, by the carrier's real names (the
/// trial's output set of record).
pub const CHANNEL_NAMES: [&str; CHANNEL_COUNT] = [
    "Fac_Eye_Close",
    "Fac_Eye_HalfClose",
    "Fac_Ebr_Down",
    "Fac_Ebr_Sad",
    "Fac_Mth_Open",
    "Fac_Mth_Shout",
    "Fac_Blush",
    "Fac_Blush_Spread",
    "Fac_Pupil_Dilate",
    "Fac_Tear_Sheen",
    "spine_arch",
    "recoil",
    "tremor",
    "Bust_Settle",
    "Bust_Lift",
    "Hair_Swing_L",
    "Hair_Swing_R",
    "breath_disturbance",
    "param:skin_flush",
    "param:eye_gloss",
    "param:tear_film",
    "param:surface_sheen",
];

/// The intent channels the authored spine owns (face + pose).
/// `Bust_Settle` is excluded: the surface writes it (a jiggle
/// coupling), so it is not spine-owned intent.
pub const INTENT_CHANNELS: [usize; INTENT_COUNT] = [
    CH_EYE_CLOSE,
    CH_EYE_HALF,
    CH_EBR_DOWN,
    CH_EBR_SAD,
    CH_MTH_OPEN,
    CH_MTH_SHOUT,
    CH_BLUSH,
    CH_BLUSH_SPREAD,
    CH_PUPIL,
    CH_TEAR,
    CH_BUST_LIFT,
    CH_HAIR_L,
    CH_HAIR_R,
    CH_BREATH,
];

/// True when `channel` is one of the surface channels the
/// composition rule always takes from the surface (+ spine).
fn is_surface_channel(channel: usize) -> bool {
    matches!(
        channel,
        CH_ARCH
            | CH_RECOIL
            | CH_TREMOR
            | CH_BUST_SETTLE
            | CH_SKIN_FLUSH
            | CH_EYE_GLOSS
            | CH_TEAR_FILM
            | CH_SHEEN
    )
}

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

fn tier_of(arousal: f64, tiers: &[f64]) -> f64 {
    tiers.iter().filter(|&&t| arousal >= t).count() as f64
}

/// One tick of the softbody signal stream the reaction layer
/// consumes (the tranche-1 sim's per-tick outputs, exactly as
/// the trial consumed them).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ReactionSignal {
    /// Max dent weight over the buttock regions.
    pub dent_weight: f64,
    /// Max chain-tip displacement from rest, metres.
    pub tip_disp_m: f64,
    /// Impulse magnitude delivered this tick, m/s (0 = none).
    pub event_magnitude: f64,
    /// Active garment's amplitude envelope for the driven
    /// regions (1.0 = nude/unenveloped).
    pub garment_amplitude: f64,
    /// Measured contact state (posture/contact window or a
    /// contact factor meaningfully above its rest baseline).
    pub contact_state: bool,
}

/// Per-signal rest offsets for the procedural engine's input
/// conditioning, measured by a no-event calibration run on
/// the same carrier/sim (see [`calibrate_rest`]). A signal at
/// or below its rest offset contributes zero drive: the
/// carrier's resting state (gravity sag, rest dent) is not a
/// stimulus. This is the trial's deadband fix, promoted.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RestBaseline {
    /// Settled-maximum tip displacement at rest, metres.
    pub tip_disp_m: f64,
    /// Settled-maximum dent weight at rest.
    pub dent_weight: f64,
}

/// The outcome of a rest calibration: the baseline plus the
/// settled-window statistics the record carries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Calibration {
    /// The measured rest baseline (settled maxima).
    pub baseline: RestBaseline,
    /// Settled-window mean tip displacement, metres.
    pub tip_settled_mean_m: f64,
    /// Settled-window mean dent weight.
    pub dent_settled_mean: f64,
    /// Whether a contact state was seen in the settled window.
    pub contact_seen_in_settled: bool,
}

/// Calibrate the rest baseline from a no-event signal run:
/// the settled window (the last [`SETTLED_WINDOW_TICKS`] of
/// `signals`) gives, per signal, the settled MAXIMUM as the
/// deadband offset (maximum, not mean — the offset must cover
/// the whole settled envelope, or its peaks still drive).
///
/// # Panics
/// Panics when `signals` is shorter than the settled window;
/// that is a driver contract violation, not scene data.
pub fn calibrate_rest(signals: &[ReactionSignal]) -> Calibration {
    assert!(
        signals.len() >= SETTLED_WINDOW_TICKS,
        "calibration needs at least {SETTLED_WINDOW_TICKS} signals, got {}",
        signals.len()
    );
    let settled = &signals[signals.len() - SETTLED_WINDOW_TICKS..];
    let mut tip_max = 0.0f64;
    let mut dent_max = 0.0f64;
    let mut tip_sum = 0.0f64;
    let mut dent_sum = 0.0f64;
    let mut contact_seen = false;
    for sig in settled {
        tip_max = tip_max.max(sig.tip_disp_m);
        dent_max = dent_max.max(sig.dent_weight);
        tip_sum += sig.tip_disp_m;
        dent_sum += sig.dent_weight;
        contact_seen |= sig.contact_state;
    }
    let n = settled.len() as f64;
    Calibration {
        baseline: RestBaseline {
            tip_disp_m: tip_max,
            dent_weight: dent_max,
        },
        tip_settled_mean_m: tip_sum / n,
        dent_settled_mean: dent_sum / n,
        contact_seen_in_settled: contact_seen,
    }
}

/// The calibration's self-certification: step a fresh
/// procedural engine over the settled rest signals with the
/// calibrated baseline applied and return the max-abs output.
/// On a correct calibration this is exactly 0.0 — the arousal
/// floor the deadband cures would make it positive.
pub fn rest_max_abs_output(
    baseline: RestBaseline,
    settled: &[ReactionSignal],
    tiers: &[f64],
    profile: &ReactionProfile,
) -> f64 {
    let mut engine = ProceduralEngine::new(tiers, baseline);
    let mut max_abs = 0.0f64;
    for (tick, sig) in settled.iter().enumerate() {
        let out = engine.step(tick, sig, profile);
        for value in out {
            max_abs = max_abs.max(value.abs());
        }
    }
    max_abs
}

/// The surface gauge's self-certification (T2-C2): step a
/// fresh surface engine over the settled rest signals with
/// the calibrated baseline applied and return the max-abs
/// output. Exactly 0.0 on a correct calibration — the
/// surface alone at rest is silent, as arm B is.
pub fn surface_rest_max_abs_output(
    baseline: RestBaseline,
    settled: &[ReactionSignal],
    recoil_gain_decl: f64,
    profile: &ReactionProfile,
) -> f64 {
    let mut engine = SurfaceEngine::new(recoil_gain_decl, baseline);
    let mut max_abs = 0.0f64;
    for (tick, sig) in settled.iter().enumerate() {
        let out = engine.step(tick, sig, profile);
        for value in out {
            max_abs = max_abs.max(value.abs());
        }
    }
    max_abs
}

/// Arm B of the trial, as a library: the procedural-first
/// state engine — arousal + shock state, declaration tiers,
/// event-fed gains, exponential decay at the profile's tau —
/// generating every channel from the per-girl profile, with
/// rest-baseline deadband input conditioning.
#[derive(Debug, Clone)]
pub struct ProceduralEngine {
    arousal: f64,
    shock: f64,
    tiers: Vec<f64>,
    rest: RestBaseline,
}

impl ProceduralEngine {
    /// A fresh engine at rest, with the declaration's tier
    /// thresholds and a calibrated rest baseline.
    pub fn new(tiers: &[f64], rest: RestBaseline) -> Self {
        Self {
            arousal: 0.0,
            shock: 0.0,
            tiers: tiers.to_vec(),
            rest,
        }
    }

    /// Current arousal state, [0, 1].
    pub fn arousal(&self) -> f64 {
        self.arousal
    }

    /// Current shock state, [0, 1].
    pub fn shock(&self) -> f64 {
        self.shock
    }

    /// Advance one tick over one signal frame and produce the
    /// full 22-channel procedural output (trial arithmetic,
    /// unchanged).
    pub fn step(
        &mut self,
        tick: usize,
        sig: &ReactionSignal,
        p: &ReactionProfile,
    ) -> [f64; CHANNEL_COUNT] {
        let event_norm = clamp01(sig.event_magnitude / 3.5)
            * p.sensitivity
            * (0.45 + 0.55 * sig.garment_amplitude);
        // Deadband: subtract the measured rest offsets before
        // the drive gains, so resting sag/dent hold no floor.
        let dent_excess = (sig.dent_weight - self.rest.dent_weight).max(0.0);
        let tip_excess_m = (sig.tip_disp_m - self.rest.tip_disp_m).max(0.0);
        let drive = event_norm
            .max(clamp01(dent_excess * 1.2))
            .max(clamp01(tip_excess_m / TIP_FULL_SCALE_M))
            .max(if sig.contact_state { 0.25 } else { 0.0 });
        // Shock: instant attack from events, exponential decay.
        let shock_decay = (-DT / 0.45).exp();
        self.shock = (self.shock * shock_decay).max(event_norm);
        // Arousal: rises toward the drive with the profile's
        // event gain, decays toward baseline with its tau.
        if drive > self.arousal {
            let k = 1.0 - (-DT / 0.6).exp();
            self.arousal += (drive - self.arousal) * k * (0.35 + p.event_gain);
        } else {
            let k = 1.0 - (-DT / p.decay_tau_s).exp();
            self.arousal += (0.0 - self.arousal) * k;
        }
        self.arousal = clamp01(self.arousal);
        let a = self.arousal;
        let s = self.shock;
        let tier = tier_of(a, &self.tiers) / self.tiers.len().max(1) as f64;
        let tremor_phase = (2.0 * std::f64::consts::PI * 9.0 * tick as f64 * DT).sin();
        let mut out = [0.0f64; CHANNEL_COUNT];
        out[CH_EYE_CLOSE] = clamp01((0.12 * a + 0.78 * s) * p.face_gain);
        out[CH_EYE_HALF] = clamp01((0.55 * a + 0.2 * tier) * p.face_gain);
        out[CH_EBR_DOWN] = clamp01((0.3 * a + 0.55 * s) * p.face_gain);
        out[CH_EBR_SAD] = clamp01((0.5 * a + 0.3 * tier) * p.face_gain);
        out[CH_MTH_OPEN] = clamp01((0.25 * a + 0.65 * s) * p.face_gain);
        out[CH_MTH_SHOUT] = clamp01((1.2 * s - 0.55).max(0.0) * p.face_gain);
        out[CH_BLUSH] = clamp01((0.75 * a + 0.15 * s) * p.face_gain);
        out[CH_BLUSH_SPREAD] = clamp01((0.9 * a - 0.25).max(0.0) * p.face_gain);
        out[CH_PUPIL] = clamp01((0.65 * a + 0.3 * tier) * p.face_gain);
        out[CH_TEAR] = clamp01((0.85 * a - 0.45).max(0.0) * p.face_gain);
        out[CH_ARCH] = clamp01((0.55 * a + 0.35 * s) * p.arch_gain * p.body_gain);
        out[CH_RECOIL] = clamp01(s * p.recoil_gain * p.body_gain);
        out[CH_TREMOR] = clamp01(a * p.tremor_scale * (0.5 + 0.5 * tremor_phase));
        out[CH_BUST_SETTLE] = clamp01((0.4 * s + 0.3 * a) * p.body_gain);
        out[CH_BUST_LIFT] = clamp01(0.45 * a * p.body_gain);
        out[CH_HAIR_L] = clamp01((0.5 * s + 0.2 * a) * p.body_gain);
        out[CH_HAIR_R] = clamp01((0.45 * s + 0.2 * a) * p.body_gain);
        out[CH_BREATH] = clamp01((0.6 * a + 0.3 * s) * p.body_gain);
        out[CH_SKIN_FLUSH] = clamp01((0.8 * a + 0.2 * s) * p.material_gain);
        out[CH_EYE_GLOSS] = clamp01(0.7 * a * p.material_gain);
        out[CH_TEAR_FILM] = clamp01((0.8 * a - 0.3).max(0.0) * p.material_gain);
        out[CH_SHEEN] = clamp01((0.55 * a + 0.25 * s) * p.material_gain);
        out
    }
}

/// The trial arm C's procedural surface, as a library: a
/// gauge over the same signals writing tremor, recoil (at
/// the declaration's recoil gain), arch modulation, material
/// ramps, and the bust-settle jiggle coupling. It consumes no
/// tip displacement (the trial's surface never did). T2-C2:
/// its dent drive is deadbanded by the shared rest baseline
/// and its decay follows the profile's tau — arm B's
/// conditioning law, applied to both layers.
#[derive(Debug, Clone)]
pub struct SurfaceEngine {
    arousal: f64,
    shock: f64,
    recoil_gain_decl: f64,
    rest: RestBaseline,
}

impl SurfaceEngine {
    /// A fresh surface gauge; `recoil_gain_decl` is the
    /// declaration reaction block's recoil gain and `rest`
    /// is the calibrated rest baseline from the same
    /// calibration run that conditions arm B (one
    /// calibration, both layers).
    pub fn new(recoil_gain_decl: f64, rest: RestBaseline) -> Self {
        Self {
            arousal: 0.0,
            shock: 0.0,
            recoil_gain_decl,
            rest,
        }
    }

    /// Advance one tick; returns the surface's 22-channel
    /// frame (non-surface channels are exactly 0.0).
    pub fn step(
        &mut self,
        tick: usize,
        sig: &ReactionSignal,
        p: &ReactionProfile,
    ) -> [f64; CHANNEL_COUNT] {
        let event_norm = clamp01(sig.event_magnitude / 3.5) * (0.45 + 0.55 * sig.garment_amplitude);
        // Deadband (T2-C2, arm B's law): subtract the shared
        // calibrated rest offset before the drive gain, so a
        // resting dent holds no floor on this layer either.
        // The event and contact terms are not continuous
        // substrate signals and stay as the trial had them
        // (arm B treats them identically).
        let dent_excess = (sig.dent_weight - self.rest.dent_weight).max(0.0);
        let drive = event_norm
            .max(clamp01(dent_excess * 1.2))
            .max(if sig.contact_state { 0.25 } else { 0.0 });
        self.shock = (self.shock * (-DT / 0.45).exp()).max(event_norm);
        if drive > self.arousal {
            let k = 1.0 - (-DT / 0.6).exp();
            self.arousal += (drive - self.arousal) * k * 0.9;
        } else {
            // One tau per profile (T2-C2): the surface decays
            // at the reaction profile's tau, as arm B does.
            let k = 1.0 - (-DT / p.decay_tau_s).exp();
            self.arousal += (0.0 - self.arousal) * k;
        }
        let a = clamp01(self.arousal);
        let s = self.shock;
        let mut out = [0.0f64; CHANNEL_COUNT];
        let tremor_phase = (2.0 * std::f64::consts::PI * 9.0 * tick as f64 * DT).sin();
        out[CH_TREMOR] = clamp01(a * p.tremor_scale * (0.5 + 0.5 * tremor_phase));
        out[CH_RECOIL] = clamp01(s * self.recoil_gain_decl * p.recoil_gain);
        out[CH_ARCH] = clamp01(0.25 * a * p.arch_gain);
        out[CH_BUST_SETTLE] = clamp01(0.2 * s * p.body_gain);
        out[CH_SKIN_FLUSH] = clamp01(0.8 * a * p.material_gain);
        out[CH_EYE_GLOSS] = clamp01(0.7 * a * p.material_gain);
        out[CH_TEAR_FILM] = clamp01((0.8 * a - 0.3).max(0.0) * p.material_gain);
        out[CH_SHEEN] = clamp01((0.55 * a + 0.25 * s) * p.material_gain);
        out
    }
}

/// A spine clip's envelope shape (the trial's two authored
/// shapes, as data).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvelopeKind {
    /// Fast attack (4 ticks), exponential release (tau 14).
    Flinch,
    /// Smoothstep arc: 30-tick ramps at both ends.
    Arc,
}

/// One code-authored keyframe envelope clip (D-1397
/// discipline: a deterministic, data-driven definition — a
/// start tick, a duration, an envelope shape, and per-channel
/// target weights; no wall clock anywhere).
#[derive(Debug, Clone, PartialEq)]
pub struct SpineClip {
    /// Clip name (record-keeping; clips are scheduled by name
    /// in scene tooling).
    pub name: String,
    /// First tick the clip is active.
    pub start_tick: usize,
    /// Active length, ticks.
    pub duration_ticks: usize,
    /// Envelope shape.
    pub envelope: EnvelopeKind,
    /// Per-channel target weights (0 = not authored).
    pub targets: [f64; CHANNEL_COUNT],
}

impl SpineClip {
    /// The trial's `spank_flinch` clip instanced at `start`:
    /// a 54-tick flinch envelope over the flinch targets.
    pub fn flinch(start_tick: usize) -> Self {
        let mut targets = [0.0f64; CHANNEL_COUNT];
        targets[CH_EYE_CLOSE] = 0.85;
        targets[CH_EBR_DOWN] = 0.6;
        targets[CH_EBR_SAD] = 0.25;
        targets[CH_MTH_OPEN] = 0.75;
        targets[CH_MTH_SHOUT] = 0.3;
        targets[CH_BLUSH] = 0.4;
        targets[CH_ARCH] = 0.55;
        targets[CH_RECOIL] = 0.8;
        targets[CH_BUST_SETTLE] = 0.35;
        targets[CH_HAIR_L] = 0.3;
        targets[CH_HAIR_R] = 0.28;
        targets[CH_BREATH] = 0.5;
        SpineClip {
            name: "spank_flinch".to_owned(),
            start_tick,
            duration_ticks: 54,
            envelope: EnvelopeKind::Flinch,
            targets,
        }
    }

    /// The trial's sustained-sequence arc clip: a smoothstep
    /// arc of `duration_ticks` at intensity `level`.
    pub fn arc(start_tick: usize, duration_ticks: usize, level: f64) -> Self {
        let mut targets = [0.0f64; CHANNEL_COUNT];
        targets[CH_EYE_HALF] = 0.7 * level;
        targets[CH_EBR_SAD] = 0.45 * level;
        targets[CH_MTH_OPEN] = 0.35 * level;
        targets[CH_BLUSH] = 0.65 * level;
        targets[CH_BLUSH_SPREAD] = 0.5 * level;
        targets[CH_PUPIL] = 0.55 * level;
        targets[CH_TEAR] = 0.4 * level;
        targets[CH_ARCH] = 0.5 * level;
        targets[CH_BUST_LIFT] = 0.4 * level;
        targets[CH_BREATH] = 0.55 * level;
        SpineClip {
            name: "sustained_arc".to_owned(),
            start_tick,
            duration_ticks,
            envelope: EnvelopeKind::Arc,
            targets,
        }
    }

    /// The clip's envelope weight at `tick` (0 outside the
    /// clip's active span) — the trial's envelope arithmetic.
    pub fn envelope_at(&self, tick: usize) -> f64 {
        if tick < self.start_tick || tick >= self.start_tick + self.duration_ticks {
            return 0.0;
        }
        let local = (tick - self.start_tick) as f64;
        match self.envelope {
            EnvelopeKind::Flinch => {
                if local < 4.0 {
                    (local + 1.0) / 4.0
                } else {
                    (-(local - 3.0) / 14.0).exp()
                }
            }
            EnvelopeKind::Arc => {
                let dur = self.duration_ticks as f64;
                let up = (local / 30.0).min(1.0);
                let down = ((dur - local) / 30.0).min(1.0);
                let smooth = |x: f64| x * x * (3.0 - 2.0 * x);
                smooth(up.min(down))
            }
        }
    }
}

/// The authored spine: the scene driver's scheduled clips.
/// Sampling is a pure function of the tick (D-1397).
#[derive(Debug, Clone, Default)]
pub struct Spine {
    clips: Vec<SpineClip>,
}

impl Spine {
    /// An empty spine (no authored clips; arm B fills all).
    pub fn new() -> Self {
        Self { clips: Vec::new() }
    }

    /// Schedule a clip at its authored start tick. Clip count
    /// is scene data, bounded by the driver's own scene size;
    /// sampling iterates in schedule order.
    pub fn schedule(&mut self, clip: SpineClip) {
        self.clips.push(clip);
    }

    /// The scheduled clips, in schedule order.
    pub fn clips(&self) -> &[SpineClip] {
        &self.clips
    }

    /// Sample the spine at `tick`: the summed authored frame
    /// (`targets * envelope` per clip, the trial's additive
    /// clip sum, unclamped) and the coverage mask — a channel
    /// is covered when some active clip authors it (target
    /// > 0) with a positive envelope at this tick.
    pub fn sample(&self, tick: usize) -> ([f64; CHANNEL_COUNT], [bool; CHANNEL_COUNT]) {
        let mut frame = [0.0f64; CHANNEL_COUNT];
        let mut covered = [false; CHANNEL_COUNT];
        for clip in &self.clips {
            let env = clip.envelope_at(tick);
            if env <= 0.0 {
                continue;
            }
            for ch in 0..CHANNEL_COUNT {
                if clip.targets[ch] > 0.0 {
                    frame[ch] += clip.targets[ch] * env;
                    covered[ch] = true;
                }
            }
        }
        (frame, covered)
    }
}

/// The production §9.3 hybrid: authored spine + procedural
/// surface + arm-B fill, composed by the rule in the module
/// docs. Construct from the girl's declaration reaction block
/// ([`ReactionEngine::from_decl`]) plus a calibrated rest
/// baseline, schedule spine clips from the scene driver, and
/// step once per softbody tick.
#[derive(Debug, Clone)]
pub struct ReactionEngine {
    procedural: ProceduralEngine,
    surface: SurfaceEngine,
    spine: Spine,
    profile: ReactionProfile,
}

impl ReactionEngine {
    /// Build from a declaration reaction block and a
    /// calibrated rest baseline: tiers, profile (with the
    /// adopted tau default), and the recoil gain all come
    /// from her declaration.
    pub fn from_decl(decl: &ReactionDecl, rest: RestBaseline) -> Self {
        let tiers: Vec<f64> = decl.tiers.iter().map(|&t| f64::from(t)).collect();
        Self {
            procedural: ProceduralEngine::new(&tiers, rest),
            surface: SurfaceEngine::new(f64::from(decl.recoil_gain), rest),
            spine: Spine::new(),
            profile: decl.profile,
        }
    }

    /// Build with an explicit profile (scene tooling and the
    /// differentiation gate drive alternate girls this way).
    pub fn with_profile(
        tiers: &[f64],
        recoil_gain_decl: f64,
        rest: RestBaseline,
        profile: ReactionProfile,
    ) -> Self {
        Self {
            procedural: ProceduralEngine::new(tiers, rest),
            surface: SurfaceEngine::new(recoil_gain_decl, rest),
            spine: Spine::new(),
            profile,
        }
    }

    /// The engine's per-character profile.
    pub fn profile(&self) -> &ReactionProfile {
        &self.profile
    }

    /// Replace the profile (a different girl, same scene).
    pub fn set_profile(&mut self, profile: ReactionProfile) {
        self.profile = profile;
    }

    /// The authored spine, for the scene driver to schedule
    /// clips into.
    pub fn spine_mut(&mut self) -> &mut Spine {
        &mut self.spine
    }

    /// The authored spine.
    pub fn spine(&self) -> &Spine {
        &self.spine
    }

    /// Current procedural arousal state, [0, 1].
    pub fn arousal(&self) -> f64 {
        self.procedural.arousal()
    }

    /// Advance one tick and compose the hybrid output by the
    /// module-doc rule. All three layers step every tick.
    pub fn step(&mut self, tick: usize, sig: &ReactionSignal) -> [f64; CHANNEL_COUNT] {
        let profile = self.profile;
        let procedural = self.procedural.step(tick, sig, &profile);
        let surface = self.surface.step(tick, sig, &profile);
        let (spine, covered) = self.spine.sample(tick);
        let mut out = [0.0f64; CHANNEL_COUNT];
        for ch in 0..CHANNEL_COUNT {
            out[ch] = if is_surface_channel(ch) {
                // Surface always additive within declared
                // gains; spine clips add on top (arm C shape).
                clamp01(surface[ch] + spine[ch])
            } else if covered[ch] {
                // Spine wins on the intent it authors.
                clamp01(spine[ch])
            } else {
                // Arm B fills uncovered intent.
                procedural[ch]
            };
        }
        out
    }
}

/// One region's frozen rest baselines (F2): the settled-
/// window maxima the extractor's observe/finish lifecycle
/// measured — contact factor, press depth, seat depth.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RegionBaseline {
    /// Settled-maximum contact factor at rest.
    pub contact_factor: f64,
    /// Settled-maximum press depth at rest, metres.
    pub press_depth_m: f64,
    /// Settled-maximum seat depth at rest, metres.
    pub seat_depth_m: f64,
}

/// The extractor's frozen calibration (F2): one baseline per
/// region, in declaration order.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtractorCalibration {
    /// Per-region baselines.
    pub regions: Vec<RegionBaseline>,
}

/// Extracts [`ReactionSignal`] frames from a running
/// [`SoftbodySim`], replicating the trial driver's signal
/// extraction: dent = max dent weight over buttock regions,
/// tip displacement = max chain-tip distance over all
/// regions — from the initial rest tips on the control
/// path ([`SignalExtractor::extract`]), from the same
/// tick's FK tips on the production path
/// ([`SignalExtractor::extract_with_fk_tips`]) — contact
/// state = authored window (the driver's business, passed
/// per tick) OR a measured contact (per-region test
/// below).
///
/// Contact test (F2 lifecycle): the extractor is calibrated
/// by observation — the driver steps the sim at rest with no
/// events for [`CALIBRATION_TICKS`] ticks, calling
/// [`SignalExtractor::observe`] after each step, then
/// [`SignalExtractor::finish_calibration`] freezes, per
/// region, the settled-window (last [`SETTLED_WINDOW_TICKS`])
/// maxima of contact factor and press/seat depth. From then:
///
/// - a region RESTING in contact (frozen factor baseline
///   above zero — its factor saturates at rest, so no factor
///   threshold can ever fire on it) reports contact when its
///   press or seat depth grows at least
///   [`CONTACT_DEPTH_GROWTH_M`] past its frozen baseline;
/// - any other region reports contact on the factor test,
///   its factor at least 0.2 above its own frozen baseline.
///
/// Before calibration completes the baselines are zero, the
/// factor test degenerates to the trial's absolute 0.2, and
/// [`SignalExtractor::calibrating`] reports true — the
/// evaluator never steps the reaction engine live in that
/// state (see `Evaluator::calibrate_reaction`). A garment
/// swap does not invalidate a frozen calibration.
#[derive(Debug, Clone)]
pub struct SignalExtractor {
    rest_tips: Vec<Vec<Vec3>>,
    buttock_regions: Vec<bool>,
    garment_amplitude: f64,
    baselines: Vec<RegionBaseline>,
    window: Vec<[f64; 3]>,
    window_head: usize,
    observed: usize,
    calibrated: bool,
}

impl SignalExtractor {
    /// Capture the rest state from a freshly built sim (rest
    /// tips) before any step. The extractor starts
    /// UNCALIBRATED: run the observe/finish lifecycle before
    /// trusting its contact state.
    pub fn new(sim: &SoftbodySim) -> Self {
        let decl = sim.decl();
        let rest_tips: Vec<Vec<Vec3>> = (0..decl.regions.len())
            .map(|r| sim.region_tips(r))
            .collect();
        let buttock_regions: Vec<bool> = decl
            .regions
            .iter()
            .map(|r| r.kind == RegionKind::Buttock)
            .collect();
        let regions = decl.regions.len();
        Self {
            rest_tips,
            buttock_regions,
            garment_amplitude: 1.0,
            baselines: vec![RegionBaseline::default(); regions],
            window: vec![[0.0; 3]; regions * SETTLED_WINDOW_TICKS],
            window_head: 0,
            observed: 0,
            calibrated: false,
        }
    }

    /// True until [`SignalExtractor::finish_calibration`]
    /// has frozen the rest baselines.
    pub fn calibrating(&self) -> bool {
        !self.calibrated
    }

    /// Observe one calibration tick: record every region's
    /// contact factor and press/seat depths into the settled
    /// window (a ring of the last [`SETTLED_WINDOW_TICKS`]
    /// observations). Call after each step of the no-event
    /// calibration run, before
    /// [`SignalExtractor::finish_calibration`].
    pub fn observe(&mut self, sim: &SoftbodySim) {
        let regions = self.baselines.len();
        for r in 0..regions {
            let state = sim.region_state(r);
            self.window[r * SETTLED_WINDOW_TICKS + self.window_head] = [
                f64::from(state.contact_factor),
                f64::from(state.press_depth_m),
                f64::from(state.seat_depth_m),
            ];
        }
        self.window_head = (self.window_head + 1) % SETTLED_WINDOW_TICKS;
        self.observed += 1;
    }

    /// Freeze the per-region baselines from the settled
    /// window (per-signal maxima, the [`calibrate_rest`]
    /// law: the baseline must cover the whole settled
    /// envelope) and end the calibration lifecycle.
    ///
    /// # Panics
    /// Panics when fewer than [`SETTLED_WINDOW_TICKS`]
    /// observations were recorded; that is a driver contract
    /// violation, not scene data.
    pub fn finish_calibration(&mut self) {
        assert!(
            self.observed >= SETTLED_WINDOW_TICKS,
            "extractor calibration needs at least {SETTLED_WINDOW_TICKS} observations, got {}",
            self.observed
        );
        for (r, baseline) in self.baselines.iter_mut().enumerate() {
            let mut frozen = RegionBaseline::default();
            for slot in 0..SETTLED_WINDOW_TICKS {
                let sample = self.window[r * SETTLED_WINDOW_TICKS + slot];
                frozen.contact_factor = frozen.contact_factor.max(sample[0]);
                frozen.press_depth_m = frozen.press_depth_m.max(sample[1]);
                frozen.seat_depth_m = frozen.seat_depth_m.max(sample[2]);
            }
            *baseline = frozen;
        }
        self.calibrated = true;
    }

    /// The frozen calibration, once finished.
    pub fn calibration(&self) -> Option<ExtractorCalibration> {
        if !self.calibrated {
            return None;
        }
        Some(ExtractorCalibration {
            regions: self.baselines.clone(),
        })
    }

    /// The garment amplitude the next extraction reports: the
    /// active garment's envelope amplitude for the driven
    /// regions (the trial read leather pants' 0.35 buttock
    /// envelope; nude/skirt read 1.0).
    pub fn set_garment_amplitude(&mut self, amplitude: f64) {
        self.garment_amplitude = amplitude;
    }

    /// The active garment's buttock-envelope amplitude from
    /// the sim's current garment (1.0 when unenveloped).
    pub fn sync_garment_amplitude(&mut self, sim: &SoftbodySim) {
        self.garment_amplitude = garment_amplitude_of(sim);
    }

    /// Extract one tick's signal from the sim's post-step
    /// state, REST-RELATIVE: tip displacement is measured
    /// against the initial rest tips. This is the CONTROL
    /// path (the pre-F4 production definition), retained so
    /// the compensated production path always has its
    /// both-sides comparison in reach. `event_magnitude` is
    /// the impulse magnitude the driver delivered this
    /// tick (0 when none); `contact_window` is the driver's
    /// authored posture window state for this tick.
    pub fn extract(
        &self,
        sim: &SoftbodySim,
        event_magnitude: f64,
        contact_window: bool,
    ) -> ReactionSignal {
        self.extract_impl(sim, event_magnitude, contact_window, None)
    }

    /// Extract one tick's signal, TRANSPORT-COMPENSATED
    /// (F4, the production path): per chain, the sim tip is
    /// measured against the chain tip's position under the
    /// same tick's posed skeleton with no softbody
    /// (`fk_tips`, shaped exactly like the extractor's rest
    /// tips — one entry per region, one `Vec3` per chain,
    /// in declaration order; derive them with
    /// [`fk_tips_of`] from the same posed world matrices
    /// the sim was stepped with), so `tip_disp_m` reads
    /// tissue lag instead of skeletal transport. Every
    /// other field is computed identically to [`extract`].
    ///
    /// # Panics
    /// Panics when `fk_tips` does not match the rest-tip
    /// shape; that is a driver contract violation, not
    /// scene data.
    pub fn extract_with_fk_tips(
        &self,
        sim: &SoftbodySim,
        event_magnitude: f64,
        contact_window: bool,
        fk_tips: &[Vec<Vec3>],
    ) -> ReactionSignal {
        assert_eq!(
            fk_tips.len(),
            self.rest_tips.len(),
            "fk_tips region count must match the declaration"
        );
        for (r, chains) in fk_tips.iter().enumerate() {
            assert_eq!(
                chains.len(),
                self.rest_tips[r].len(),
                "fk_tips chain count must match the declaration (region {r})"
            );
        }
        self.extract_impl(sim, event_magnitude, contact_window, Some(fk_tips))
    }

    fn extract_impl(
        &self,
        sim: &SoftbodySim,
        event_magnitude: f64,
        contact_window: bool,
        fk_tips: Option<&[Vec<Vec3>]>,
    ) -> ReactionSignal {
        let mut dent = 0.0f64;
        let mut tip_disp = 0.0f64;
        let mut measured_contact = false;
        for (r, rest_chains) in self.rest_tips.iter().enumerate() {
            let state = sim.region_state(r);
            if self.buttock_regions[r] {
                dent = dent.max(f64::from(state.dent_weight));
            }
            let baseline = self.baselines[r];
            measured_contact |= if baseline.contact_factor > 0.0 {
                // Resting in contact: the factor is saturated
                // and cannot testify; depth growth can.
                f64::from(state.press_depth_m) >= baseline.press_depth_m + CONTACT_DEPTH_GROWTH_M
                    || f64::from(state.seat_depth_m)
                        >= baseline.seat_depth_m + CONTACT_DEPTH_GROWTH_M
            } else {
                f64::from(state.contact_factor) >= baseline.contact_factor + 0.2
            };
            let ref_chains: &[Vec3] = match fk_tips {
                Some(all) => &all[r],
                None => rest_chains,
            };
            for (chain_tips, ref_chain) in sim.region_tips(r).iter().zip(ref_chains.iter()) {
                tip_disp = tip_disp.max(f64::from((*chain_tips - *ref_chain).length()));
            }
        }
        ReactionSignal {
            dent_weight: dent,
            tip_disp_m: tip_disp,
            event_magnitude,
            garment_amplitude: self.garment_amplitude,
            contact_state: contact_window || measured_contact,
        }
    }
}

/// FK chain tips for every region/chain under a posed
/// world: the chain's tip joint world matrix applied to
/// its rest tail offset — the admitted harness's
/// derivation, generalised to all chains. Pure function of
/// the posed matrices (D-197): the caller passes the same
/// world matrices it stepped the sim with.
pub fn fk_tips_of(decl: &SoftbodyDecl, world: &[Mat4]) -> Vec<Vec<Vec3>> {
    decl.regions
        .iter()
        .map(|r| {
            r.chains
                .iter()
                .map(|chain| {
                    let last = *chain.joints.last().expect("chain joints");
                    world[last]
                        .mul_mat(Mat4::from_translation(chain.end_offset))
                        .translation3()
                })
                .collect()
        })
        .collect()
}

/// The garment amplitude signal for the sim's active garment:
/// its buttock-kind envelope amplitude, or 1.0 when the
/// garment carries no buttock envelope. The declaration
/// stores amplitudes as f32, so the widened value differs
/// from an f64 authoring literal by ~6e-9 (0.35 f32 widens to
/// 0.34999999404); the §9.3 trial driver used f64 literals,
/// which is why the T2-C gate driver feeds its signals from
/// the trial's table while production extraction reads the
/// declaration here. The difference is three orders of
/// magnitude below every threshold in the engine.
pub fn garment_amplitude_of(sim: &SoftbodySim) -> f64 {
    let decl = sim.decl();
    let Some(active) = sim.active_garment() else {
        return 1.0;
    };
    let Some(garment) = decl.garments.get(active) else {
        return 1.0;
    };
    for envelope in &garment.envelopes {
        if envelope.region_kind == Some(RegionKind::Buttock) {
            return f64::from(envelope.amplitude);
        }
    }
    1.0
}
