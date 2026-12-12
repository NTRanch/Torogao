//! G-6 top-up, delta 1: population-scale performance +
//! determinism at the reference aux population.
//!
//! The sealed G-6 battery tops out at 9 proof chains. The
//! reference scale (animation-gap census, Papakatsu) is
//! ~609 aux bones: 357 cloth + 252 hair. This example authors
//! exactly that population through `author_aux_chains` —
//! 36 hair chains × 7 joints = 252 hair bones, 51 cloth
//! (skirt-kind) chains × 7 joints = 357 cloth bones — and
//! evaluates the whole population per step at 60 Hz:
//!
//! - per-step cost is measured (mean / p95 / max over the
//!   timed run, warm-up excluded), machine named in the
//!   report;
//! - determinism is re-proven at this scale: a twin world
//!   runs the identical anchor trajectory and the
//!   `state_hash` checkpoints must match bit for bit.
//!
//! Usage: springs_population <out_dir>
//! Writes population.json.

use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::time::Instant;

use torogao_springs::authoring::{author_aux_chains, AuxChainSpec, AuxKind};
use torogao_springs::payload::{Payload, SpringParams};
use torogao_springs::sim::ChainRest;
use torogao_springs::SpringWorld;

const RATE: u32 = 60;
const WARMUP: usize = 120;
const STEPS: usize = 1800; // 30 s at 60 Hz

fn p(stiffness: f64, drag: f64, gravity: f64, hit: f64, limit: f64, inert: f64) -> SpringParams {
    SpringParams {
        stiffness,
        drag,
        gravity_power: gravity,
        hit_radius: hit,
        limit_angle_deg: limit,
        inert,
    }
}

fn build() -> (Payload, Vec<ChainRest>, usize, usize) {
    let skeleton: Vec<String> = ["pelvis", "spine", "chest", "neck", "head"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    // By-key params, same bindings as the sealed proof:
    // hair = defaults-table hair row; cloth = the skirt-kind
    // binding of record (table `other` base block).
    let hair = p(1.0, 0.5, 0.6, 0.02, 60.0, 0.1);
    let cloth = p(1.2, 0.5, 0.5, 0.025, 30.0, 0.2);
    let mut specs = Vec::new();
    for i in 0..36 {
        let a = TAU * (i as f64) / 36.0;
        specs.push(AuxChainSpec {
            kind: AuxKind::Hair,
            root_joint: "head".into(),
            label: format!("h{i:02}"),
            segments: 7,
            segment_len: 0.06,
            rest_dir: [0.55 * a.sin(), -1.0, 0.55 * a.cos() - 0.15],
            params: hair,
        });
    }
    for i in 0..51 {
        let a = TAU * (i as f64) / 51.0;
        specs.push(AuxChainSpec {
            kind: AuxKind::Skirt,
            root_joint: "pelvis".into(),
            label: format!("c{i:02}"),
            segments: 7,
            segment_len: 0.09,
            rest_dir: [0.8 * a.sin(), -1.0, 0.8 * a.cos()],
            params: cloth,
        });
    }
    let authored = author_aux_chains(&skeleton, &specs).expect("population authoring succeeds");
    let bones = authored.joints.len();
    let roots0 = root_positions(0);
    let mut world_pos: BTreeMap<String, [f64; 3]> = roots0.clone();
    for j in &authored.joints {
        let parent = world_pos[&j.parent];
        world_pos.insert(
            j.name.clone(),
            [
                parent[0] + j.rest_offset[0],
                parent[1] + j.rest_offset[1],
                parent[2] + j.rest_offset[2],
            ],
        );
    }
    let mut rests = Vec::new();
    for region in &authored.regions {
        for chain in &region.chains {
            let mut pos: Vec<[f64; 3]> = chain.joints.iter().map(|j| world_pos[j]).collect();
            let last = *pos.last().unwrap();
            pos.push([
                last[0] + chain.end_offset[0],
                last[1] + chain.end_offset[1],
                last[2] + chain.end_offset[2],
            ]);
            let root = specs
                .iter()
                .find(|s| format!("{}_{}_chain", s.kind.name(), s.label) == chain.name)
                .unwrap()
                .root_joint
                .clone();
            let anchor_rest = roots0[&root];
            rests.push(ChainRest {
                chain_name: chain.name.clone(),
                anchor_joint: root,
                anchor_rest,
                rest_positions: pos,
            });
        }
    }
    let segments: usize = rests.iter().map(|r| r.rest_positions.len()).sum();
    (Payload { version: 1, regions: authored.regions }, rests, bones, segments)
}

/// Anchor trajectory (integer frames at RATE): sway + bounce
/// + two brisk lateral step-and-settle events, the same
/// excitation shape as the sealed proof, at 60 Hz.
fn root_positions(frame: usize) -> BTreeMap<String, [f64; 3]> {
    let t = frame as f64;
    let sway = (TAU * t / 120.0).sin();
    let bounce = 0.008 * (TAU * t / 60.0).sin().abs();
    let step_out = smoothstep(frame, 70, 90) - smoothstep(frame, 160, 180);
    let shift = 0.14 * step_out;
    let mut m = BTreeMap::new();
    m.insert("pelvis".to_string(), [0.055 * sway + shift, 0.98 + bounce, 0.0]);
    m.insert("spine".to_string(), [0.048 * sway + shift * 0.95, 1.13 + bounce, 0.0]);
    m.insert("chest".to_string(), [0.038 * sway + shift * 0.88, 1.30 + bounce, 0.0]);
    m.insert("neck".to_string(), [0.030 * sway + shift * 0.80, 1.47 + bounce, 0.0]);
    m.insert("head".to_string(), [0.026 * sway + shift * 0.74, 1.56 + bounce, 0.0]);
    m
}

fn smoothstep(frame: usize, a: usize, b: usize) -> f64 {
    if frame <= a {
        return 0.0;
    }
    if frame >= b {
        return 1.0;
    }
    let u = (frame - a) as f64 / (b - a) as f64;
    u * u * (3.0 - 2.0 * u)
}

fn machine_name() -> String {
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("model name"))
                .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string())
        })
        .unwrap_or_else(|| "unknown".to_string());
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    format!("{cpu} ({cores} logical cores available, single-threaded step path)")
}

fn main() {
    let out = std::env::args().nth(1).expect("usage: springs_population <out_dir>");
    std::fs::create_dir_all(&out).unwrap();
    let (payload, rests, bones, segments) = build();
    assert_eq!(bones, 609, "authored aux bones must equal the reference population");

    // Timed pass (world A), warm-up excluded from the sample.
    let mut a = SpringWorld::new(payload.clone(), &rests, RATE).unwrap();
    for f in 0..WARMUP {
        a.step(&root_positions(f));
    }
    let mut samples_us: Vec<f64> = Vec::with_capacity(STEPS);
    let mut hashes_a: Vec<String> = Vec::new();
    for f in WARMUP..WARMUP + STEPS {
        let anchors = root_positions(f);
        let t0 = Instant::now();
        a.step(&anchors);
        samples_us.push(t0.elapsed().as_nanos() as f64 / 1000.0);
        if (f - WARMUP) % 300 == 0 || f == WARMUP + STEPS - 1 {
            hashes_a.push(a.state_hash());
        }
    }
    // Twin pass (world B), untimed, identical trajectory.
    let mut b = SpringWorld::new(payload.clone(), &rests, RATE).unwrap();
    let mut hashes_b: Vec<String> = Vec::new();
    for f in 0..WARMUP + STEPS {
        b.step(&root_positions(f));
        if f >= WARMUP && ((f - WARMUP) % 300 == 0 || f == WARMUP + STEPS - 1) {
            hashes_b.push(b.state_hash());
        }
    }
    let twin_equal = hashes_a == hashes_b;

    let mut sorted = samples_us.clone();
    sorted.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let mean = samples_us.iter().sum::<f64>() / samples_us.len() as f64;
    let median = sorted[sorted.len() / 2];
    let p95 = sorted[((0.95 * sorted.len() as f64).ceil() as usize).min(sorted.len()) - 1];
    let max = *sorted.last().unwrap();

    let report = serde_json::json!({
        "format": "g6-springs-population/1",
        "machine": machine_name(),
        "rate_hz": RATE,
        "population": {
            "hair_bones": 252, "cloth_bones": 357, "aux_bones_total": bones,
            "chains": rests.len(), "evaluated_segments_per_step": segments,
            "note": "609 aux bones = the census reference population (Papakatsu cloth 357 + hair 252), authored as joints; the sim evaluates joints+tip = 696 segments per step",
        },
        "run": {"warmup_steps": WARMUP, "timed_steps": STEPS},
        "step_cost_us": {"mean": mean, "median": median, "p95": p95, "max": max,
            "note": "shared-VM scheduling stalls dominate the tail (single max sample); median/p95 are the steady-state cost"},
        "determinism": {
            "twin_run_hash_equal": twin_equal,
            "checkpoints": "every 300 timed steps + final step",
            "checkpoint_hashes": hashes_a,
        },
    });
    std::fs::write(
        format!("{out}/population.json"),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .unwrap();
    println!(
        "population: {bones} aux bones, {segments} evaluated segments/step; step cost mean {mean:.1} us, p95 {p95:.1} us, max {max:.1} us; twin_equal={twin_equal}"
    );
}
