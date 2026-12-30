//! The feature layer: per-breast stimulation -> arousal integration ->
//! physics coupling, milking with a lactation state, and the orgasm
//! threshold event with refractory state. Stepped inside the same
//! fixed-step loop as the physics; fully spec-driven and deterministic.
//! All sexual-physiology parameters are class `assumption` in the spec
//! unless a source is named there — labelled, never dressed up.

use crate::spec::{Channel, Features, Side, StimEvent, StimTarget, Zone};
use std::collections::BTreeMap;

/// A named event in the run record.
#[derive(Debug, Clone, serde::Serialize)]
pub struct SimEvent {
    pub tick: u64,
    pub time_s: f64,
    /// Breast index, or null for a shared event.
    pub breast: Option<usize>,
    pub kind: String,
}

/// Per-breast coupling handed to the physics step.
#[derive(Debug, Clone, Copy)]
pub struct Coupling {
    /// Rest-length multiplier on tissue/skin springs (swell + supply).
    pub rest_scale: f64,
    /// Stress multiplier (firm curve x event spike/overshoot).
    pub firm_mult: f64,
    /// Dashpot multiplier.
    pub damp_mult: f64,
    /// Erection 0..1 (tip protrusion + stiffness).
    pub erection: f64,
    /// Orgasm contraction pulse 0..1 (0 unless firing).
    pub contraction: f64,
    /// Orgasm tremor, signed -1..1 (0 unless firing).
    pub tremor: f64,
}

impl Coupling {
    pub fn identity() -> Self {
        Coupling {
            rest_scale: 1.0,
            firm_mult: 1.0,
            damp_mult: 1.0,
            erection: 0.0,
            contraction: 0.0,
            tremor: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum OrgasmState {
    Armed,
    Firing { t: f64 },
    Refractory,
}

#[derive(Debug, Clone)]
pub struct BreastFeatures {
    pub arousal: f64,
    pub erection: f64,
    pub supply_ml: f64,
    pub extracted_ml: f64,
    pub letdown_active: bool,
    letdown_timer: Option<f64>,
    orgasm: OrgasmState,
    /// Refractory recovery variable 0..1 (1 = fully recovered).
    recovery: f64,
    overshoot_t: Option<f64>,
    /// Current per-zone stimulation, for the record / debugging.
    pub stim: [f64; 4],
}

impl BreastFeatures {
    fn new(supply_max: f64) -> Self {
        BreastFeatures {
            arousal: 0.0,
            erection: 0.0,
            supply_ml: supply_max,
            extracted_ml: 0.0,
            letdown_active: false,
            letdown_timer: None,
            orgasm: OrgasmState::Armed,
            recovery: 1.0,
            overshoot_t: None,
            stim: [0.0; 4],
        }
    }
    pub fn firing(&self) -> bool {
        matches!(self.orgasm, OrgasmState::Firing { .. })
    }
}

pub struct FeatureSim {
    pub breasts: Vec<BreastFeatures>,
    sides: Vec<Side>,
}

type LiveKey = (usize, Zone, Channel);

impl FeatureSim {
    pub fn new(spec: &Features, sides: &[Side]) -> Self {
        let supply = spec.milking.lactation.supply_max_ml.v();
        FeatureSim {
            breasts: sides.iter().map(|_| BreastFeatures::new(supply)).collect(),
            sides: sides.to_vec(),
        }
    }

    fn envelope(
        &self,
        timeline: &[StimEvent],
        live: &BTreeMap<LiveKey, f64>,
        breast: usize,
        zone: Zone,
        channel: Channel,
        t: f64,
    ) -> f64 {
        let side = self.sides[breast];
        let mut v = 0.0;
        for e in timeline {
            if e.zone != zone || e.channel != channel {
                continue;
            }
            let hit = match e.breast {
                StimTarget::Both => true,
                StimTarget::Left => side == Side::Left,
                StimTarget::Right => side == Side::Right,
            };
            if !hit {
                continue;
            }
            v += eval_points(&e.points, t);
        }
        if let Some(lv) = live.get(&(breast, zone, channel)) {
            v += lv;
        }
        v
    }

    /// Advance the feature layer one tick. `t` is the time at the start
    /// of the tick. Events are appended in firing order.
    pub fn step(
        &mut self,
        spec: &Features,
        timeline: &[StimEvent],
        live: &BTreeMap<LiveKey, f64>,
        t: f64,
        dt: f64,
        tick: u64,
        events: &mut Vec<SimEvent>,
    ) {
        let n = self.breasts.len();
        // Stimulation per zone.
        for b in 0..n {
            let mut stim = [0.0; 4];
            for zone in [Zone::Areola, Zone::Nipple, Zone::Surface, Zone::Base] {
                let mut s = 0.0;
                for ch in [
                    Channel::Pressure,
                    Channel::Friction,
                    Channel::Suction,
                    Channel::Touch,
                ] {
                    s += spec.channel_weights.get(ch)
                        * self.envelope(timeline, live, b, zone, ch, t);
                }
                stim[zone.idx()] = s;
            }
            // The milking squeeze wave feeds the areola channel.
            if spec.milking.enabled {
                let u_areola = 1.0 - spec.areola_radius_frac.v();
                stim[Zone::Areola.idx()] +=
                    spec.milking.areola_coupling.v() * wave_squeeze(spec, t, u_areola);
            }
            self.breasts[b].stim = stim;
        }

        // Arousal integration (deltas computed from pre-step values).
        let mut deltas = vec![0.0; n];
        for b in 0..n {
            let bf = &self.breasts[b];
            let gain_now = spec.curves.gain.eval(bf.arousal) * self.gain_mult(spec, bf);
            let mut input = 0.0;
            for zone in [Zone::Areola, Zone::Nipple, Zone::Surface, Zone::Base] {
                input += spec.gains.get(zone) * bf.stim[zone.idx()];
            }
            let drive = input * gain_now * (1.0 + spec.integrator.feedback.v() * bf.arousal);
            deltas[b] = (drive - bf.arousal / spec.integrator.tau_decay_s.v()) * dt;
        }
        if n == 2 {
            let couple = spec.integrator.couple_rate.v() * dt;
            let d01 = (self.breasts[1].arousal - self.breasts[0].arousal) * couple;
            deltas[0] += d01;
            deltas[1] -= d01;
        }
        for b in 0..n {
            let bf = &mut self.breasts[b];
            bf.arousal = (bf.arousal + deltas[b]).clamp(0.0, 1.0);
            // Refractory clamp: while unrecovered, arousal cannot pass
            // the (raised) firing threshold.
            if bf.orgasm == OrgasmState::Refractory
                && bf.recovery < spec.orgasm.refractory.recovery_fraction.v()
            {
                bf.arousal = bf.arousal.min(spec.orgasm.threshold.v());
            }
        }

        // Erection sub-integrator.
        for b in 0..n {
            let bf = &mut self.breasts[b];
            let target = (bf.arousal * spec.erection.gain.v()).clamp(0.0, 1.0);
            let tau = if target > bf.erection {
                spec.erection.tau_attack_s.v()
            } else {
                spec.erection.tau_release_s.v()
            };
            bf.erection += (target - bf.erection) * (1.0 - (-dt / tau).exp());
        }

        // Milking / lactation.
        if spec.milking.enabled {
            let lac = &spec.milking.lactation;
            for b in 0..n {
                let bf = &mut self.breasts[b];
                if bf.arousal >= lac.letdown_arousal.v() {
                    if !bf.letdown_active && bf.letdown_timer.is_none() {
                        bf.letdown_timer = Some(0.0);
                    }
                } else if bf.arousal < lac.letdown_arousal.v() * 0.7 {
                    bf.letdown_active = false;
                    bf.letdown_timer = None;
                }
                if let Some(tm) = bf.letdown_timer {
                    let tm = tm + dt;
                    if tm >= lac.letdown_latency_s.v() {
                        bf.letdown_active = true;
                        bf.letdown_timer = None;
                        events.push(SimEvent {
                            tick,
                            time_s: t,
                            breast: Some(b),
                            kind: "letdown".to_string(),
                        });
                    } else {
                        bf.letdown_timer = Some(tm);
                    }
                }
                let mut flowed = 0.0;
                if bf.letdown_active && bf.supply_ml > 0.0 {
                    let open = wave_squeeze(spec, t, 1.0);
                    let want = lac.flow_ml_s.v() * open * dt;
                    flowed = want.min(bf.supply_ml);
                    bf.supply_ml -= flowed;
                    bf.extracted_ml += flowed;
                }
                if flowed == 0.0 && bf.supply_ml < lac.supply_max_ml.v() {
                    let rec =
                        (lac.supply_max_ml.v() - bf.supply_ml) * (dt / lac.recovery_tau_s.v());
                    bf.supply_ml = (bf.supply_ml + rec).min(lac.supply_max_ml.v());
                }
            }
        }

        // Orgasm state machines.
        let drivers: Vec<usize> = if spec.orgasm.combined && n == 2 {
            vec![0]
        } else {
            (0..n).collect()
        };
        for &b in &drivers {
            let a_check = if spec.orgasm.combined && n == 2 {
                (self.breasts[0].arousal + self.breasts[1].arousal) * 0.5
            } else {
                self.breasts[b].arousal
            };
            let state = self.breasts[b].orgasm;
            match state {
                OrgasmState::Armed => {
                    let thr = self.threshold_eff(spec, &self.breasts[b]);
                    if a_check >= thr {
                        self.breasts[b].orgasm = OrgasmState::Firing { t: 0.0 };
                        events.push(SimEvent {
                            tick,
                            time_s: t,
                            breast: if spec.orgasm.combined { None } else { Some(b) },
                            kind: "orgasm".to_string(),
                        });
                    }
                }
                OrgasmState::Firing { t: ft } => {
                    let ft = ft + dt;
                    if ft >= spec.orgasm.duration_s.v() {
                        let bf = &mut self.breasts[b];
                        bf.orgasm = OrgasmState::Refractory;
                        bf.recovery = 0.0;
                        bf.overshoot_t = Some(0.0);
                    } else {
                        self.breasts[b].orgasm = OrgasmState::Firing { t: ft };
                    }
                }
                OrgasmState::Refractory => {}
            }
        }
        // Refractory recovery + overshoot clocks run for every breast.
        for b in 0..n {
            let bf = &mut self.breasts[b];
            if bf.recovery < 1.0 {
                bf.recovery =
                    1.0 - (1.0 - bf.recovery) * (-dt / spec.orgasm.refractory.tau_s.v()).exp();
                if bf.orgasm == OrgasmState::Refractory
                    && bf.recovery >= spec.orgasm.refractory.recovery_fraction.v()
                {
                    bf.orgasm = OrgasmState::Armed;
                }
            }
            if let Some(ot) = bf.overshoot_t {
                let ot = ot + dt;
                bf.overshoot_t = if ot > 5.0 * spec.orgasm.overshoot_tau_s.v() {
                    None
                } else {
                    Some(ot)
                };
            }
        }
    }

    fn gain_mult(&self, spec: &Features, bf: &BreastFeatures) -> f64 {
        let rf = &spec.orgasm.refractory;
        rf.gain_factor.v() + (1.0 - rf.gain_factor.v()) * bf.recovery
    }

    fn threshold_eff(&self, spec: &Features, bf: &BreastFeatures) -> f64 {
        spec.orgasm.threshold.v() + spec.orgasm.refractory.threshold_delta.v() * (1.0 - bf.recovery)
    }

    /// Coupling for one breast at the current state.
    pub fn coupling(&self, spec: &Features, b: usize) -> Coupling {
        let bf = &self.breasts[b];
        let lac = &spec.milking.lactation;
        let supply_vol = if spec.milking.enabled && lac.supply_max_ml.v() > 0.0 {
            1.0 - lac.volume_coupling.v() * (1.0 - bf.supply_ml / lac.supply_max_ml.v())
        } else {
            1.0
        };
        let rest_scale = (spec.curves.swell.eval(bf.arousal) * supply_vol).powf(1.0 / 3.0);
        let mut firm = spec.curves.firm.eval(bf.arousal);
        let (mut contraction, mut tremor) = (0.0, 0.0);
        if let OrgasmState::Firing { t } = bf.orgasm {
            let pulse = (std::f64::consts::TAU * t / spec.orgasm.burst_period_s.v())
                .sin()
                .max(0.0);
            let pulse = pulse * pulse;
            contraction = pulse;
            firm *= 1.0 + spec.orgasm.spike.v() * pulse;
            tremor = (std::f64::consts::TAU * spec.orgasm.tremor_hz.v() * t).sin();
        }
        if let Some(ot) = bf.overshoot_t {
            if !bf.firing() {
                firm *=
                    1.0 - spec.orgasm.overshoot.v() * (-ot / spec.orgasm.overshoot_tau_s.v()).exp();
            }
        }
        Coupling {
            rest_scale,
            firm_mult: firm,
            damp_mult: spec.curves.damp.eval(bf.arousal),
            erection: bf.erection,
            contraction,
            tremor,
        }
    }
}

/// The milking squeeze wave: 0..1 squeeze at path coordinate u
/// (0 = rim, 1 = tip) and time t. A travelling wave of squeezed phase.
pub fn wave_squeeze(spec: &Features, t: f64, u: f64) -> f64 {
    let f = spec.milking.wave_frequency_hz.v();
    let cycles = spec.milking.wave_cycles.v();
    let s = (std::f64::consts::TAU * (f * t - cycles * u))
        .sin()
        .max(0.0);
    s * s
}

fn eval_points(points: &[[f64; 2]], t: f64) -> f64 {
    if t <= points[0][0] {
        return points[0][1];
    }
    for w in points.windows(2) {
        if t <= w[1][0] {
            return w[0][1] + (w[1][1] - w[0][1]) * (t - w[0][0]) / (w[1][0] - w[0][0]);
        }
    }
    points[points.len() - 1][1]
}
