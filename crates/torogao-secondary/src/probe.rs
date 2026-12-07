//! The spring probe (R-6 derive + *probe*): each authored chain
//! is reduced to its tip bone as a damped spring-mass point
//! (unit mass, k = omega^2 with the derived pendulum omega,
//! c = 2 * zeta * omega) coupled to the tip's rest position as
//! posed by its parent joint. The probe motion rotates the
//! parent joint 0.35 rad at 0.5 Hz about the world X axis for
//! 2 s, then holds rest for 5 s. Measured: tip travel (max
//! displacement from rest, mm) and settle time (earliest time
//! after the motion stops from which the tip stays within 5 mm
//! of rest). The planted control is the same simulation at zero
//! stiffness and zero damping: uncoupled, the tip never moves —
//! travel exactly 0.0 — so a probe that cannot discriminate
//! stiffness cannot pass.

use serde_json::{Value, json};

use crate::author::{joint_map, node_worlds};
use crate::error::Result;
use crate::glb::GlbDocument;
use crate::math;

const PROBE_AMPLITUDE_RAD: f64 = 0.35;
const PROBE_FREQ_HZ: f64 = 0.5;
const PROBE_DRIVE_S: f64 = 2.0;
const PROBE_TOTAL_S: f64 = 7.0;
const SETTLE_BAND_MM: f64 = 5.0;

fn rotate_x(p: [f64; 3], pivot: [f64; 3], angle: f64) -> [f64; 3] {
    let rel = [p[0] - pivot[0], p[1] - pivot[1], p[2] - pivot[2]];
    let (s, c) = angle.sin_cos();
    [
        pivot[0] + rel[0],
        pivot[1] + rel[1] * c - rel[2] * s,
        pivot[2] + rel[1] * s + rel[2] * c,
    ]
}

pub struct ProbeOutcome {
    pub travel_mm: f64,
    pub settle_s: Option<f64>,
}

pub fn simulate(rest: [f64; 3], pivot: [f64; 3], omega: f64, zeta: f64) -> ProbeOutcome {
    let k = omega * omega;
    let c = 2.0 * zeta * omega;
    simulate_kc(rest, pivot, k, c)
}

pub fn simulate_kc(rest: [f64; 3], pivot: [f64; 3], k: f64, c: f64) -> ProbeOutcome {
    let dt = 1.0 / 480.0;
    let steps = (PROBE_TOTAL_S / dt) as usize;
    let mut x = rest;
    let mut v = [0.0f64; 3];
    let mut travel = 0.0f64;
    let mut offsets: Vec<f64> = Vec::with_capacity(steps + 1);
    offsets.push(0.0);
    for step in 1..=steps {
        let t = step as f64 * dt;
        let phi = if t < PROBE_DRIVE_S {
            PROBE_AMPLITUDE_RAD * (2.0 * std::f64::consts::PI * PROBE_FREQ_HZ * t).sin()
        } else {
            0.0
        };
        let target = rotate_x(rest, pivot, phi);
        for i in 0..3 {
            let a = -k * (x[i] - target[i]) - c * v[i];
            v[i] += a * dt;
            x[i] += v[i] * dt;
        }
        let off = math::dist(x, rest);
        travel = travel.max(off);
        offsets.push(off);
    }
    // Settle: earliest t >= drive end from which the offset stays
    // inside the band for the remainder of the run.
    let mut settle = None;
    let start = (PROBE_DRIVE_S / dt) as usize;
    let mut last_outside = None;
    for (i, off) in offsets.iter().enumerate().skip(start) {
        if *off * 1000.0 >= SETTLE_BAND_MM {
            last_outside = Some(i);
        }
    }
    if let Some(i) = last_outside {
        if i + 1 <= steps {
            settle = Some((i + 1) as f64 * dt);
        }
    } else {
        settle = Some(PROBE_DRIVE_S);
    }
    ProbeOutcome {
        travel_mm: travel * 1000.0,
        settle_s: settle,
    }
}

/// Probe every chain in an authoring record against the candidate
/// GLB (parent pivots and tip rest positions read from the GLB).
pub fn probe_candidate(candidate: &GlbDocument, record: &Value) -> Result<Value> {
    let worlds = node_worlds(candidate);
    let joints = joint_map(candidate);
    let mut chains_out = Vec::new();
    for chain in record["chains"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or(&[])
    {
        let bones = chain["bones"].as_array().expect("bones");
        let tip = bones.last().expect("tip bone");
        let tip_node = tip["node"].as_u64().expect("node") as usize;
        let rest = math::translation_of(&worlds[tip_node]);
        let (_, parent_node) = *joints
            .get(chain["parent"].as_str().expect("parent"))
            .expect("parent joint");
        let pivot = math::translation_of(&worlds[parent_node]);
        let omega = tip["omega_rad_s"].as_f64().expect("omega");
        let zeta = tip["damping_ratio"].as_f64().expect("zeta");
        let real = simulate(rest, pivot, omega, zeta);
        let control = simulate_kc(rest, pivot, 0.0, 0.0);
        chains_out.push(json!({
            "chain": chain["name"],
            "tip_bone": tip["name"],
            "omega_rad_s": omega,
            "travel_mm": real.travel_mm,
            "settle_s": real.settle_s,
            "control_zero_stiffness_travel_mm": control.travel_mm,
        }));
    }
    Ok(json!({
        "format": "torogao-secondary-probe/1",
        "probe_motion": "parent joint rotates 0.35 rad at 0.5 Hz about world X for 2 s, then holds rest; tip modelled as unit-mass damped spring point with the derived omega",
        "settle_band_mm": SETTLE_BAND_MM,
        "chains": chains_out,
    }))
}
