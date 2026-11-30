//! Softbody PLAN §9.3 trial driver: (b) procedural-first reaction
//! generation vs (c) hybrid (authored spine + procedural surface).
//!
//! Both arms consume the IDENTICAL event/substrate signal stream:
//! a tranche-1 `SoftbodySim` runs the proof carrier through each
//! scenario (impulse queue, garment sets, seat contact) and emits
//! per-tick signals (dent weight, contact factor, tip
//! displacement, scheduled events). The arms differ only in how
//! reaction outputs are produced from those signals:
//!
//! - Arm B (procedural-first): a deterministic state engine —
//!   arousal state variable, the declaration's tier thresholds,
//!   event-fed gains/decay — generates every face/body/material
//!   output channel from a per-girl scalar PROFILE alone. No
//!   authored reaction clips exist in this arm; base pose only.
//! - Arm C (hybrid): authored spine clips (code-authored,
//!   D-1397-style keyframe envelopes, proof-grade) own face/body
//!   intent; a procedural surface (tremor, recoil, arch gain,
//!   material ramps) is bound through the declaration's reaction
//!   block gains. The unscripted scenario has NO authored clip
//!   scheduled — that is the case this arm is suspected to miss.
//!
//! Usage: reaction_trial --glb FILE --out FILE --trace-dir DIR
//!
//! Outputs: one JSON object (metrics) plus one CSV trace per
//! arm/scenario. Deterministic: fixed step, no wall-clock inputs
//! to the generators; twin runs are byte-compared over the full
//! f64 channel trajectories.
//!
//! Post-trial fix (2026-11-29, Owner: "lets address the fixable
//! defect"): the trial found arm B never recovering — its drive
//! read tip displacement with no deadband, so the substrate's
//! resting gravity sag held a permanent arousal floor. Arm B's
//! input conditioning now subtracts a per-signal REST BASELINE
//! before the drive gains: the baseline is measured in-session
//! from a no-event calibration run of the same substrate on the
//! same carrier (settled-window maximum per signal), and any
//! input at or below its rest reading contributes zero drive.
//! The baseline conditions the signals, not the girl — both
//! profiles share it. Arm C is untouched.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::time::Instant;

use torogao_rig::math::{Mat4, Quat, Vec3};
use torogao_rig::softbody::{
    JointRest, NodeInfo, SoftbodySim, parse_softbody_payload, resolve_softbody,
};

const CHANNEL_COUNT: usize = 22;
const DT: f64 = 1.0 / 60.0;
const VISIBLE_THRESHOLD: f64 = 0.02;
const RECOVERY_RMS: f64 = 0.02;
const RECOVERY_SUSTAIN_TICKS: usize = 30;

// Channel indices (proof output set; face names are the carrier's
// actual morph names, body/material names are reaction channels).
const CH_EYE_CLOSE: usize = 0; // Fac_Eye_Close
const CH_EYE_HALF: usize = 1; // Fac_Eye_HalfClose
const CH_EBR_DOWN: usize = 2; // Fac_Ebr_Down
const CH_EBR_SAD: usize = 3; // Fac_Ebr_Sad
const CH_MTH_OPEN: usize = 4; // Fac_Mth_Open
const CH_MTH_SHOUT: usize = 5; // Fac_Mth_Shout
const CH_BLUSH: usize = 6; // Fac_Blush
const CH_BLUSH_SPREAD: usize = 7; // Fac_Blush_Spread
const CH_PUPIL: usize = 8; // Fac_Pupil_Dilate
const CH_TEAR: usize = 9; // Fac_Tear_Sheen
const CH_ARCH: usize = 10; // spine_arch (reaction block)
const CH_RECOIL: usize = 11; // recoil (reaction block)
const CH_TREMOR: usize = 12; // tremor (reaction block)
const CH_BUST_SETTLE: usize = 13; // Bust_Settle
const CH_BUST_LIFT: usize = 14; // Bust_Lift
const CH_HAIR_L: usize = 15; // Hair_Swing_L
const CH_HAIR_R: usize = 16; // Hair_Swing_R
const CH_BREATH: usize = 17; // breath disturbance (proof channel)
const CH_SKIN_FLUSH: usize = 18; // param:skin_flush
const CH_EYE_GLOSS: usize = 19; // param:eye_gloss
const CH_TEAR_FILM: usize = 20; // param:tear_film
const CH_SHEEN: usize = 21; // param:surface_sheen

const CHANNEL_NAMES: [&str; CHANNEL_COUNT] = [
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

// Face + pose channels are "intent": in arm C only the authored
// spine writes them; arch/recoil/tremor/material are the surface.
// Bust_Settle is excluded: the surface writes it in arm C (a
// jiggle coupling), so it is not spine-owned intent.
const INTENT_CHANNELS: [usize; 14] = [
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

#[derive(Clone, Copy, Default)]
struct Signal {
    dent_weight: f64,
    tip_disp_m: f64,
    event_magnitude: f64,
    garment_amplitude: f64,
    contact_state: bool,
}

#[derive(Clone, Copy)]
struct Profile {
    sensitivity: f64,
    event_gain: f64,
    decay_tau_s: f64,
    face_gain: f64,
    body_gain: f64,
    tremor_scale: f64,
    arch_gain: f64,
    recoil_gain: f64,
    material_gain: f64,
}

const PROFILE_PRIMARY: Profile = Profile {
    sensitivity: 1.0,
    event_gain: 0.55,
    decay_tau_s: 2.8,
    face_gain: 1.0,
    body_gain: 1.0,
    tremor_scale: 1.0,
    arch_gain: 1.0,
    recoil_gain: 1.0,
    material_gain: 1.0,
};

// A second girl, as data: eight scalars differ, nothing else.
const PROFILE_ALT: Profile = Profile {
    sensitivity: 0.62,
    event_gain: 0.38,
    decay_tau_s: 1.4,
    face_gain: 0.7,
    body_gain: 0.82,
    tremor_scale: 1.35,
    arch_gain: 0.8,
    recoil_gain: 0.9,
    material_gain: 0.55,
};

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

fn tier_of(arousal: f64, tiers: &[f64]) -> f64 {
    tiers.iter().filter(|&&t| arousal >= t).count() as f64
}

// ----------------------------------------------------------------
// Arm B: procedural-first state engine
// ----------------------------------------------------------------

/// Per-signal rest offsets for arm B's input conditioning,
/// measured from a no-event calibration run of the substrate on
/// the same carrier (see `calibrate_rest`). A signal at or below
/// its rest offset contributes zero drive: the carrier's resting
/// state (gravity sag, seat-plane rest dent) is not a stimulus.
#[derive(Clone, Copy, Default)]
struct RestBaseline {
    tip_disp_m: f64,
    dent_weight: f64,
}

struct EngineB {
    arousal: f64,
    shock: f64,
    tiers: Vec<f64>,
    rest: RestBaseline,
}

impl EngineB {
    fn new(tiers: &[f64], rest: RestBaseline) -> Self {
        Self {
            arousal: 0.0,
            shock: 0.0,
            tiers: tiers.to_vec(),
            rest,
        }
    }

    fn step(&mut self, tick: usize, sig: &Signal, p: &Profile) -> [f64; CHANNEL_COUNT] {
        let event_norm = clamp01(sig.event_magnitude / 3.5)
            * p.sensitivity
            * (0.45 + 0.55 * sig.garment_amplitude);
        // Deadband: subtract the measured rest offsets before the
        // drive gains, so resting sag/dent hold no arousal floor.
        let dent_excess = (sig.dent_weight - self.rest.dent_weight).max(0.0);
        let tip_excess_m = (sig.tip_disp_m - self.rest.tip_disp_m).max(0.0);
        let drive = event_norm
            .max(clamp01(dent_excess * 1.2))
            .max(clamp01(tip_excess_m / 0.06))
            .max(if sig.contact_state { 0.25 } else { 0.0 });
        // Shock: instant attack from events, exponential decay.
        let shock_decay = (-DT / 0.45).exp();
        self.shock = (self.shock * shock_decay).max(event_norm);
        // Arousal: rises toward the drive with the profile's event
        // gain, decays toward baseline with the profile's tau.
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
        let tier = tier_of(a, &self.tiers) / 3.0;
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
        out[CH_BUST_LIFT] = clamp01((0.45 * a) * p.body_gain);
        out[CH_HAIR_L] = clamp01((0.5 * s + 0.2 * a) * p.body_gain);
        out[CH_HAIR_R] = clamp01((0.45 * s + 0.2 * a) * p.body_gain);
        out[CH_BREATH] = clamp01((0.6 * a + 0.3 * s) * p.body_gain);
        out[CH_SKIN_FLUSH] = clamp01((0.8 * a + 0.2 * s) * p.material_gain);
        out[CH_EYE_GLOSS] = clamp01((0.7 * a) * p.material_gain);
        out[CH_TEAR_FILM] = clamp01((0.8 * a - 0.3).max(0.0) * p.material_gain);
        out[CH_SHEEN] = clamp01((0.55 * a + 0.25 * s) * p.material_gain);
        out
    }
}

// ----------------------------------------------------------------
// Arm C: hybrid — authored spine + procedural surface
// ----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Envelope {
    Flinch,
    Arc,
}

#[derive(Clone)]
struct Clip {
    start: usize,
    duration: usize,
    envelope: Envelope,
    targets: [f64; CHANNEL_COUNT],
}

fn flinch_clip(start: usize) -> Clip {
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
    Clip {
        start,
        duration: 54,
        envelope: Envelope::Flinch,
        targets,
    }
}

fn arc_clip(start: usize, duration: usize, level: f64) -> Clip {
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
    Clip {
        start,
        duration,
        envelope: Envelope::Arc,
        targets,
    }
}

fn envelope_at(clip: &Clip, tick: usize) -> f64 {
    if tick < clip.start || tick >= clip.start + clip.duration {
        return 0.0;
    }
    let local = (tick - clip.start) as f64;
    match clip.envelope {
        Envelope::Flinch => {
            if local < 4.0 {
                (local + 1.0) / 4.0
            } else {
                (-(local - 3.0) / 14.0).exp()
            }
        }
        Envelope::Arc => {
            let dur = clip.duration as f64;
            let up = (local / 30.0).min(1.0);
            let down = ((dur - local) / 30.0).min(1.0);
            let smooth = |x: f64| x * x * (3.0 - 2.0 * x);
            smooth(up.min(down))
        }
    }
}

struct HybridC {
    surface_arousal: f64,
    surface_shock: f64,
    clips: Vec<Clip>,
    recoil_gain: f64,
}

impl HybridC {
    fn new(scenario: &str, events: &[(usize, f64)], recoil_gain: f64) -> Self {
        // The authored schedule: this is what a scene author would
        // have written for the scripted beats. The unscripted
        // scenario deliberately gets NO clip.
        let clips = match scenario {
            "scripted_spank" => events.iter().map(|&(t, _)| flinch_clip(t + 2)).collect(),
            "sustained" => vec![
                arc_clip(90, 240, 0.7),
                arc_clip(330, 180, 1.0),
                arc_clip(540, 180, 0.35),
            ],
            _ => Vec::new(),
        };
        Self {
            surface_arousal: 0.0,
            surface_shock: 0.0,
            clips,
            recoil_gain,
        }
    }

    fn step(&mut self, tick: usize, sig: &Signal, p: &Profile) -> [f64; CHANNEL_COUNT] {
        // Procedural surface: a gauge fed by the same signals,
        // bound through the reaction block's gains (recoil gain
        // from the declaration; the rest from the profile).
        let event_norm = clamp01(sig.event_magnitude / 3.5) * (0.45 + 0.55 * sig.garment_amplitude);
        let drive = event_norm
            .max(clamp01(sig.dent_weight * 1.2))
            .max(if sig.contact_state { 0.25 } else { 0.0 });
        self.surface_shock = (self.surface_shock * (-DT / 0.45).exp()).max(event_norm);
        if drive > self.surface_arousal {
            let k = 1.0 - (-DT / 0.6).exp();
            self.surface_arousal += (drive - self.surface_arousal) * k * 0.9;
        } else {
            let k = 1.0 - (-DT / 1.6).exp();
            self.surface_arousal += (0.0 - self.surface_arousal) * k;
        }
        let a = clamp01(self.surface_arousal);
        let s = self.surface_shock;
        let mut out = [0.0f64; CHANNEL_COUNT];
        // Surface writes: tremor, recoil, arch modulation, material
        // ramps, a small bust settle coupling.
        let tremor_phase = (2.0 * std::f64::consts::PI * 9.0 * tick as f64 * DT).sin();
        out[CH_TREMOR] = clamp01(a * p.tremor_scale * (0.5 + 0.5 * tremor_phase));
        out[CH_RECOIL] = clamp01(s * self.recoil_gain * p.recoil_gain);
        out[CH_ARCH] = clamp01(0.25 * a * p.arch_gain);
        out[CH_BUST_SETTLE] = clamp01(0.2 * s * p.body_gain);
        out[CH_SKIN_FLUSH] = clamp01(0.8 * a * p.material_gain);
        out[CH_EYE_GLOSS] = clamp01(0.7 * a * p.material_gain);
        out[CH_TEAR_FILM] = clamp01((0.8 * a - 0.3).max(0.0) * p.material_gain);
        out[CH_SHEEN] = clamp01((0.55 * a + 0.25 * s) * p.material_gain);
        // Authored spine writes intent (and adds its arch/recoil).
        for clip in &self.clips {
            let env = envelope_at(clip, tick);
            if env <= 0.0 {
                continue;
            }
            for ch in 0..CHANNEL_COUNT {
                if clip.targets[ch] > 0.0 {
                    out[ch] = clamp01(out[ch] + clip.targets[ch] * env);
                }
            }
        }
        out
    }
}

// ----------------------------------------------------------------
// Scenarios over the tranche-1 substrate
// ----------------------------------------------------------------

struct Scenario {
    name: &'static str,
    ticks: usize,
    events: Vec<(usize, f64)>,
    signals: Vec<Signal>,
    substrate_wall_ms: f64,
}

fn garment_amplitude(name: &str) -> f64 {
    match name {
        "leather_pants" => 0.35,
        _ => 1.0,
    }
}

fn vec3_of(value: Option<&serde_json::Value>) -> Vec3 {
    match value.and_then(|v| v.as_array()) {
        Some(a) if a.len() == 3 => Vec3::new(
            a[0].as_f64().unwrap_or(0.0) as f32,
            a[1].as_f64().unwrap_or(0.0) as f32,
            a[2].as_f64().unwrap_or(0.0) as f32,
        ),
        _ => Vec3::ZERO,
    }
}

fn quat_of(value: Option<&serde_json::Value>) -> Quat {
    match value.and_then(|v| v.as_array()) {
        Some(a) if a.len() == 4 => Quat {
            x: a[0].as_f64().unwrap_or(0.0) as f32,
            y: a[1].as_f64().unwrap_or(0.0) as f32,
            z: a[2].as_f64().unwrap_or(0.0) as f32,
            w: a[3].as_f64().unwrap_or(1.0) as f32,
        },
        _ => Quat::IDENTITY,
    }
}

struct Carrier {
    decl: torogao_rig::model::SoftbodyDecl,
    infos: Vec<NodeInfo>,
    rests: Vec<JointRest>,
    rest_world: Vec<Mat4>,
    tiers: Vec<f64>,
    recoil_gain: f64,
}

fn load_carrier(bytes: &[u8]) -> Result<Carrier, String> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err("not a GLB".to_owned());
    }
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let doc: serde_json::Value =
        serde_json::from_slice(&bytes[20..20 + json_len]).map_err(|e| format!("GLB JSON: {e}"))?;
    let nodes_json = doc["nodes"].as_array().ok_or("nodes array")?;
    let count = nodes_json.len();
    let mut parents: Vec<Option<usize>> = vec![None; count];
    for (idx, node) in nodes_json.iter().enumerate() {
        if let Some(children) = node.get("children").and_then(|c| c.as_array()) {
            for child in children {
                parents[child.as_u64().ok_or("child index")? as usize] = Some(idx);
            }
        }
    }
    let infos: Vec<NodeInfo> = nodes_json
        .iter()
        .enumerate()
        .map(|(idx, node)| NodeInfo {
            name: node
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_owned(),
            parent: parents[idx],
            rest_translation: vec3_of(node.get("translation")),
        })
        .collect();
    let mut world: Vec<Option<Mat4>> = vec![None; count];
    fn compute(
        idx: usize,
        nodes_json: &[serde_json::Value],
        parents: &[Option<usize>],
        world: &mut Vec<Option<Mat4>>,
    ) -> Mat4 {
        if let Some(m) = world[idx] {
            return m;
        }
        let node = &nodes_json[idx];
        let local = Mat4::from_translation(vec3_of(node.get("translation")))
            .mul_mat(quat_of(node.get("rotation")).to_mat4());
        let m = match parents[idx] {
            Some(parent) => compute(parent, nodes_json, parents, world).mul_mat(local),
            None => local,
        };
        world[idx] = Some(m);
        m
    }
    let mut rest_world: Vec<Mat4> = Vec::with_capacity(count);
    for idx in 0..count {
        rest_world.push(compute(idx, nodes_json, &parents, &mut world));
    }
    let rests: Vec<JointRest> = (0..count)
        .map(|idx| JointRest {
            local_translation: infos[idx].rest_translation,
            local_rotation: quat_of(nodes_json[idx].get("rotation")),
            world_position: rest_world[idx].translation3(),
            world_rotation: Quat::from_mat4(rest_world[idx]),
        })
        .collect();
    let payload = &doc["extensions"]["ai.qompass.torogao.softbody"];
    if payload.is_null() {
        return Err("GLB carries no softbody extension".to_owned());
    }
    let payload_bytes = serde_json::to_vec(payload).map_err(|e| format!("payload: {e}"))?;
    let names = parse_softbody_payload(&payload_bytes).map_err(|e| format!("parse: {e}"))?;
    let decl = resolve_softbody(names, &infos, &[]).map_err(|e| format!("resolve: {e}"))?;
    let reaction = decl.reaction.clone().ok_or("no reaction block")?;
    Ok(Carrier {
        decl,
        infos,
        rests,
        rest_world,
        tiers: reaction.tiers.iter().map(|&t| f64::from(t)).collect(),
        recoil_gain: f64::from(reaction.recoil_gain),
    })
}

fn run_substrate(
    carrier: &Carrier,
    name: &'static str,
    ticks: usize,
    garment_at: &[(usize, &'static str)],
    events: &[(usize, f64)],
    contact_window: Option<(usize, usize)>,
) -> Scenario {
    let started = Instant::now();
    let decl = &carrier.decl;
    let mut sim = SoftbodySim::new(decl.clone(), &carrier.infos, &|node| carrier.rests[node]);
    let rest_tips: Vec<Vec<Vec3>> = (0..decl.regions.len())
        .map(|r| sim.region_tips(r))
        .collect();
    let buttock_regions: Vec<usize> = (0..decl.regions.len())
        .filter(|&r| decl.regions[r].kind == torogao_rig::model::RegionKind::Buttock)
        .collect();
    // Resting contact baseline: the carrier rests against its
    // seat plane, so substrate contact only counts as a contact
    // STATE when it rises meaningfully above the rest reading.
    let baseline_contact = (0..decl.regions.len())
        .map(|r| f64::from(sim.region_state(r).contact_factor))
        .fold(0.0f64, f64::max);
    let spank = decl.profile_index("spank").expect("spank profile declared");
    let direction = Vec3::new(0.0, 0.35, 0.94);
    let mut signals = Vec::with_capacity(ticks);
    let mut garment_amp = 1.0f64;
    for tick in 0..ticks {
        for &(at, garment_name) in garment_at {
            if at == tick {
                let idx = decl
                    .garments
                    .iter()
                    .position(|g| g.name == garment_name)
                    .expect("garment declared");
                sim.set_garment(Some(idx));
                garment_amp = garment_amplitude(garment_name);
            }
        }
        let mut event_magnitude = 0.0f64;
        for &(at, magnitude) in events {
            if at == tick {
                sim.queue_impulse(spank, direction, magnitude as f32);
                event_magnitude = magnitude;
            }
        }
        sim.step(&carrier.rest_world);
        let mut dent = 0.0f64;
        let mut contact = 0.0f64;
        let mut tip_disp = 0.0f64;
        for (r, rest_chains) in rest_tips.iter().enumerate() {
            let state = sim.region_state(r);
            contact = contact.max(f64::from(state.contact_factor));
            if buttock_regions.contains(&r) {
                dent = dent.max(f64::from(state.dent_weight));
            }
            for (chain_tips, rest_chain) in sim.region_tips(r).iter().zip(rest_chains.iter()) {
                tip_disp = tip_disp.max(f64::from((*chain_tips - *rest_chain).length()));
            }
        }
        signals.push(Signal {
            dent_weight: dent,
            tip_disp_m: tip_disp,
            event_magnitude,
            garment_amplitude: garment_amp,
            contact_state: contact_window.is_some_and(|(a, b)| tick >= a && tick < b)
                || contact >= baseline_contact + 0.2,
        });
    }
    Scenario {
        name,
        ticks,
        events: events.to_vec(),
        signals,
        substrate_wall_ms: started.elapsed().as_secs_f64() * 1000.0,
    }
}

fn build_scenarios(carrier: &Carrier) -> Vec<Scenario> {
    vec![
        run_substrate(
            carrier,
            "scripted_spank",
            540,
            &[(0, "nude"), (180, "skirt_loose"), (360, "leather_pants")],
            &[(20, 2.5), (200, 2.5), (380, 2.5)],
            None,
        ),
        run_substrate(
            carrier,
            "unscripted",
            360,
            &[(0, "skirt_loose")],
            &[(173, 3.7)],
            None,
        ),
        run_substrate(
            carrier,
            "sustained",
            780,
            &[(0, "nude"), (260, "skirt_loose"), (520, "leather_pants")],
            &[
                (60, 0.8),
                (105, 1.2),
                (150, 1.6),
                (195, 2.0),
                (240, 2.4),
                (285, 2.8),
                (330, 3.2),
                (375, 2.8),
                (420, 2.4),
                (465, 2.0),
                (510, 1.6),
                (555, 1.2),
            ],
            Some((120, 600)),
        ),
    ]
}

const REST_CALIBRATION_TICKS: usize = 240;
const REST_SETTLED_WINDOW: usize = 60;

/// Measure the carrier's resting signal state: run the substrate
/// with no events, no garment changes and no contact window, and
/// take the settled window's per-signal MAXIMUM as the deadband
/// offset (maximum, not mean — the offset must cover the whole
/// settled envelope, or the envelope's peaks still drive).
/// Deterministic: same sim, same carrier, no wall-clock inputs,
/// so twin runs calibrate identically.
fn calibrate_rest(carrier: &Carrier) -> (RestBaseline, serde_json::Value) {
    let run = run_substrate(
        carrier,
        "rest_calibration",
        REST_CALIBRATION_TICKS,
        &[],
        &[],
        None,
    );
    let settled = &run.signals[REST_CALIBRATION_TICKS - REST_SETTLED_WINDOW..];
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
    let rest = RestBaseline {
        tip_disp_m: tip_max,
        dent_weight: dent_max,
    };
    // Self-check: with this baseline, the settled rest signals
    // must produce exactly zero output from arm B — the arousal
    // floor is the defect being cured, so the calibration
    // certifies its own cure on the signals it measured.
    let mut engine = EngineB::new(&carrier.tiers, rest);
    let mut rest_max_abs = 0.0f64;
    for (tick, sig) in settled.iter().enumerate() {
        let out = engine.step(tick, sig, &PROFILE_PRIMARY);
        for value in out {
            rest_max_abs = rest_max_abs.max(value.abs());
        }
    }
    let report = serde_json::json!({
        "calibration_ticks": REST_CALIBRATION_TICKS,
        "settled_window_ticks": REST_SETTLED_WINDOW,
        "tip_disp_m": {
            "settled_mean": tip_sum / n,
            "settled_max_deadband": rest.tip_disp_m,
        },
        "dent_weight": {
            "settled_mean": dent_sum / n,
            "settled_max_deadband": rest.dent_weight,
        },
        "contact_state_seen_in_settled_window": contact_seen,
        "arm_b_max_abs_output_at_rest": rest_max_abs,
        "rule": "arm B drive terms use (signal - deadband).max(0) before their gains; \
                 inputs at or below the resting reading contribute zero drive",
    });
    (rest, report)
}

// ----------------------------------------------------------------
// Metrics
// ----------------------------------------------------------------

fn fnv_hash(trajectory: &[[f64; CHANNEL_COUNT]]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for frame in trajectory {
        for value in frame {
            for byte in value.to_bits().to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    format!("{hash:016x}")
}

fn serialize(trajectory: &[[f64; CHANNEL_COUNT]]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(trajectory.len() * CHANNEL_COUNT * 8);
    for frame in trajectory {
        for value in frame {
            bytes.extend_from_slice(&value.to_bits().to_le_bytes());
        }
    }
    bytes
}

fn latency(
    trajectory: &[[f64; CHANNEL_COUNT]],
    events: &[(usize, f64)],
    channels: &[usize],
) -> Vec<Option<usize>> {
    events
        .iter()
        .map(|&(event_tick, _)| {
            if event_tick == 0 || event_tick >= trajectory.len() {
                return None;
            }
            let baseline = trajectory[event_tick - 1];
            (event_tick..(event_tick + 180).min(trajectory.len())).find(|&tick| {
                channels
                    .iter()
                    .any(|&ch| (trajectory[tick][ch] - baseline[ch]).abs() > VISIBLE_THRESHOLD)
            })
        })
        .collect()
}

fn coverage(trajectory: &[[f64; CHANNEL_COUNT]], channels: &[usize]) -> usize {
    channels
        .iter()
        .filter(|&&ch| {
            let (mut lo, mut hi) = (f64::MAX, f64::MIN);
            for frame in trajectory {
                lo = lo.min(frame[ch]);
                hi = hi.max(frame[ch]);
            }
            hi - lo > 0.01
        })
        .count()
}

fn recovery_ticks(trajectory: &[[f64; CHANNEL_COUNT]], last_event: usize) -> Option<usize> {
    let mut run = 0usize;
    for (offset, frame) in trajectory[last_event..].iter().enumerate() {
        let tick = last_event + offset;
        let rms = (frame.iter().map(|v| v * v).sum::<f64>() / CHANNEL_COUNT as f64).sqrt();
        if rms < RECOVERY_RMS {
            run += 1;
            if run >= RECOVERY_SUSTAIN_TICKS {
                return Some(tick + 1 - RECOVERY_SUSTAIN_TICKS - last_event);
            }
        } else {
            run = 0;
        }
    }
    None
}

fn median(values: &[Option<usize>]) -> Option<f64> {
    let mut present: Vec<usize> = values.iter().filter_map(|v| *v).collect();
    if present.is_empty() {
        return None;
    }
    present.sort_unstable();
    let mid = present.len() / 2;
    if present.len() % 2 == 1 {
        Some(present[mid] as f64)
    } else {
        Some((present[mid - 1] + present[mid]) as f64 / 2.0)
    }
}

fn run_arm_b(
    scenario: &Scenario,
    tiers: &[f64],
    rest: RestBaseline,
    profile: &Profile,
) -> Vec<[f64; CHANNEL_COUNT]> {
    let mut engine = EngineB::new(tiers, rest);
    scenario
        .signals
        .iter()
        .enumerate()
        .map(|(tick, sig)| engine.step(tick, sig, profile))
        .collect()
}

fn run_arm_c(
    scenario: &Scenario,
    recoil_gain: f64,
    profile: &Profile,
) -> Vec<[f64; CHANNEL_COUNT]> {
    let mut hybrid = HybridC::new(scenario.name, &scenario.events, recoil_gain);
    scenario
        .signals
        .iter()
        .enumerate()
        .map(|(tick, sig)| hybrid.step(tick, sig, profile))
        .collect()
}

const BENCH_REPEATS: usize = 300;

fn final_rms(trajectory: &[[f64; CHANNEL_COUNT]]) -> f64 {
    let frame = trajectory.last().copied().unwrap_or([0.0; CHANNEL_COUNT]);
    (frame.iter().map(|v| v * v).sum::<f64>() / CHANNEL_COUNT as f64).sqrt()
}

fn arm_metrics(
    scenario: &Scenario,
    trajectory: &[[f64; CHANNEL_COUNT]],
    twin_identical: bool,
    wall_ms: f64,
) -> serde_json::Value {
    let all_channels: Vec<usize> = (0..CHANNEL_COUNT).collect();
    let lat = latency(trajectory, &scenario.events, &all_channels);
    let lat_rel: Vec<Option<usize>> = lat
        .iter()
        .zip(scenario.events.iter())
        .map(|(found, (event_tick, _))| found.map(|tick| tick - event_tick))
        .collect();
    let intent_lat = latency(trajectory, &scenario.events, &INTENT_CHANNELS);
    let intent_rel: Vec<Option<usize>> = intent_lat
        .iter()
        .zip(scenario.events.iter())
        .map(|(found, (event_tick, _))| found.map(|tick| tick - event_tick))
        .collect();
    let last_event = scenario.events.last().map(|e| e.0).unwrap_or(0);
    serde_json::json!({
        "twin_run_identical": twin_identical,
        "trajectory_hash": fnv_hash(trajectory),
        "reaction_cpu_us_per_step": wall_ms * 1000.0 / scenario.ticks as f64,
        "latency_ticks_median": median(&lat_rel),
        "latency_ticks_per_event": lat_rel,
        "intent_latency_ticks_median": median(&intent_rel),
        "intent_latency_ticks_per_event": intent_rel,
        "coverage_channels": coverage(trajectory, &all_channels),
        "coverage_total": CHANNEL_COUNT,
        "intent_coverage_channels": coverage(trajectory, &INTENT_CHANNELS),
        "intent_coverage_total": INTENT_CHANNELS.len(),
        "recovery_ticks_after_last_event": recovery_ticks(trajectory, last_event),
        "tail_ticks_after_last_event": trajectory.len() - last_event,
        "final_frame_rms": final_rms(trajectory),
    })
}

fn differentiation(
    base: &[[f64; CHANNEL_COUNT]],
    alt: &[[f64; CHANNEL_COUNT]],
) -> serde_json::Value {
    let mut changed = 0usize;
    let mut intent_sq = 0.0f64;
    let mut intent_n = 0usize;
    let mut per_channel = BTreeMap::new();
    for ch in 0..CHANNEL_COUNT {
        let mut sq = 0.0f64;
        for (a, b) in base.iter().zip(alt.iter()) {
            sq += (a[ch] - b[ch]) * (a[ch] - b[ch]);
        }
        let rms = (sq / base.len() as f64).sqrt();
        if rms > 0.001 {
            changed += 1;
        }
        if INTENT_CHANNELS.contains(&ch) {
            intent_sq += sq;
            intent_n += base.len();
        }
        per_channel.insert(CHANNEL_NAMES[ch].to_owned(), rms);
    }
    serde_json::json!({
        "channels_changed_rms_gt_0.001": changed,
        "intent_channel_rms_diff": (intent_sq / intent_n as f64).sqrt(),
        "per_channel_rms_diff": per_channel,
    })
}

fn write_trace(path: &std::path::Path, trajectory: &[[f64; CHANNEL_COUNT]]) -> Result<(), String> {
    let mut text = String::from(
        "tick,Fac_Eye_Close,Fac_Mth_Open,spine_arch,recoil,tremor,param:skin_flush,max_abs\n",
    );
    for (tick, frame) in trajectory.iter().enumerate() {
        let max_abs = frame.iter().fold(0.0f64, |acc, v| acc.max(v.abs()));
        text.push_str(&format!(
            "{tick},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6}\n",
            frame[CH_EYE_CLOSE],
            frame[CH_MTH_OPEN],
            frame[CH_ARCH],
            frame[CH_RECOIL],
            frame[CH_TREMOR],
            frame[CH_SKIN_FLUSH],
            max_abs,
        ));
    }
    std::fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut glb_path: Option<String> = None;
    let mut out_path: Option<String> = None;
    let mut trace_dir: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--glb" => {
                i += 1;
                glb_path = args.get(i).cloned();
            }
            "--out" => {
                i += 1;
                out_path = args.get(i).cloned();
            }
            "--trace-dir" => {
                i += 1;
                trace_dir = args.get(i).cloned();
            }
            _ => {}
        }
        i += 1;
    }
    let (Some(glb_path), Some(out_path), Some(trace_dir)) = (glb_path, out_path, trace_dir) else {
        eprintln!("usage: reaction_trial --glb FILE --out FILE --trace-dir DIR");
        return ExitCode::FAILURE;
    };
    let bytes = match std::fs::read(&glb_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("read {glb_path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let carrier = match load_carrier(&bytes) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("carrier: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = std::fs::create_dir_all(&trace_dir) {
        eprintln!("trace dir: {e}");
        return ExitCode::FAILURE;
    }
    let scenarios = build_scenarios(&carrier);
    let (rest_baseline, rest_report) = calibrate_rest(&carrier);
    let mut report = serde_json::json!({
        "carrier": glb_path,
        "dt_s": DT,
        "channels": CHANNEL_NAMES,
        "rest_baseline": rest_report,
        "scenarios": {},
    });
    for scenario in &scenarios {
        let traj_b = run_arm_b(scenario, &carrier.tiers, rest_baseline, &PROFILE_PRIMARY);
        let traj_b_twin = run_arm_b(scenario, &carrier.tiers, rest_baseline, &PROFILE_PRIMARY);
        let started_b = Instant::now();
        for _ in 0..BENCH_REPEATS {
            std::hint::black_box(run_arm_b(
                scenario,
                &carrier.tiers,
                rest_baseline,
                &PROFILE_PRIMARY,
            ));
        }
        let wall_b_ms = started_b.elapsed().as_secs_f64() * 1000.0 / BENCH_REPEATS as f64;
        let traj_c = run_arm_c(scenario, carrier.recoil_gain, &PROFILE_PRIMARY);
        let traj_c_twin = run_arm_c(scenario, carrier.recoil_gain, &PROFILE_PRIMARY);
        let started_c = Instant::now();
        for _ in 0..BENCH_REPEATS {
            std::hint::black_box(run_arm_c(scenario, carrier.recoil_gain, &PROFILE_PRIMARY));
        }
        let wall_c_ms = started_c.elapsed().as_secs_f64() * 1000.0 / BENCH_REPEATS as f64;
        let mut entry = serde_json::json!({
            "ticks": scenario.ticks,
            "events": scenario.events,
            "substrate_wall_ms": scenario.substrate_wall_ms,
            "signal_dent_max": scenario.signals.iter().map(|s| s.dent_weight).fold(0.0f64, f64::max),
            "signal_tip_disp_max_m": scenario.signals.iter().map(|s| s.tip_disp_m).fold(0.0f64, f64::max),
            "signal_tip_disp_final_m": scenario.signals.last().map(|s| s.tip_disp_m).unwrap_or(0.0),
            "arm_b_procedural_first": arm_metrics(
                scenario, &traj_b, serialize(&traj_b) == serialize(&traj_b_twin), wall_b_ms),
            "arm_c_hybrid": arm_metrics(
                scenario, &traj_c, serialize(&traj_c) == serialize(&traj_c_twin), wall_c_ms),
        });
        if scenario.name == "scripted_spank" {
            let alt_b = run_arm_b(scenario, &carrier.tiers, rest_baseline, &PROFILE_ALT);
            let alt_c = run_arm_c(scenario, carrier.recoil_gain, &PROFILE_ALT);
            entry["differentiation_alt_profile"] = serde_json::json!({
                "arm_b_procedural_first": differentiation(&traj_b, &alt_b),
                "arm_c_hybrid": differentiation(&traj_c, &alt_c),
            });
        }
        report["scenarios"][scenario.name] = entry;
        for (arm, traj) in [("b", &traj_b), ("c", &traj_c)] {
            let path =
                std::path::Path::new(&trace_dir).join(format!("trace_{arm}_{}.csv", scenario.name));
            if let Err(e) = write_trace(&path, traj) {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    }
    // Low-magnitude probe (arm B only): a single 1.0 m/s impulse —
    // below the 2.5 m/s spank, above sag noise. Does the deadband
    // swallow real low-intensity signal? Arm C is not run here:
    // this probes B's input conditioning, and C's recorded
    // scenario results stand as they were.
    let probe = run_substrate(
        &carrier,
        "low_magnitude_probe",
        240,
        &[(0, "skirt_loose")],
        &[(60, 1.0)],
        None,
    );
    let probe_b = run_arm_b(&probe, &carrier.tiers, rest_baseline, &PROFILE_PRIMARY);
    let probe_b_twin = run_arm_b(&probe, &carrier.tiers, rest_baseline, &PROFILE_PRIMARY);
    let started_probe = Instant::now();
    for _ in 0..BENCH_REPEATS {
        std::hint::black_box(run_arm_b(
            &probe,
            &carrier.tiers,
            rest_baseline,
            &PROFILE_PRIMARY,
        ));
    }
    let wall_probe_ms = started_probe.elapsed().as_secs_f64() * 1000.0 / BENCH_REPEATS as f64;
    report["low_magnitude_probe"] = serde_json::json!({
        "arms": "b_only",
        "ticks": probe.ticks,
        "events": probe.events,
        "signal_tip_disp_max_m": probe.signals.iter().map(|s| s.tip_disp_m).fold(0.0f64, f64::max),
        "tip_excess_over_deadband_max_m": probe
            .signals
            .iter()
            .map(|s| (s.tip_disp_m - rest_baseline.tip_disp_m).max(0.0))
            .fold(0.0f64, f64::max),
        "arm_b_procedural_first": arm_metrics(
            &probe, &probe_b, serialize(&probe_b) == serialize(&probe_b_twin), wall_probe_ms),
    });
    let probe_trace = std::path::Path::new(&trace_dir).join("trace_b_low_magnitude_probe.csv");
    if let Err(e) = write_trace(&probe_trace, &probe_b) {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    let text = serde_json::to_string_pretty(&report).expect("serialize report");
    if let Err(e) = std::fs::write(&out_path, text) {
        eprintln!("write {out_path}: {e}");
        return ExitCode::FAILURE;
    }
    println!("wrote {out_path}");
    ExitCode::SUCCESS
}
