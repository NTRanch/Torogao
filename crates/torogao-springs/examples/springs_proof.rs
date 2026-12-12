//! G-6 proof artefact generator: one keeper-candidate clip.
//!
//! A fixture character (no canon character — SFW mechanism
//! proof) with hair / skirt / breast aux chains authored by
//! `author_aux_chains`, bound to spring params taken BY KEY
//! from Solenne's banked derivation record (defaults table
//! `one-import-defaults/1` v1.1.0 rows: hair spring_row; breast
//! cup-B runtime basis; skirt binds the table's `other` base
//! block — a FIXTURE binding, labelled as such, since the table
//! carries no skirt row). The body roots are code-authored
//! integer-frame sway at 24 fps over 96 frames; springs are
//! evaluated per frame by `SpringWorld`.
//!
//! Usage: springs_proof <out_dir>
//! Writes frames.json (anchors + all chain particles per
//! frame), probe.json (gate-5b probe per region + controls),
//! and determinism.json (twin-run state hashes).

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use torogao_springs::authoring::{author_aux_chains, AuxChainSpec, AuxKind};
use torogao_springs::payload::{Payload, SpringParams};
use torogao_springs::probe::measure_step_response;
use torogao_springs::sim::ChainRest;
use torogao_springs::SpringWorld;

const FRAMES: usize = 96;
const RATE: u32 = 24;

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

fn build() -> (Payload, Vec<ChainRest>, Vec<String>) {
    let skeleton: Vec<String> = ["pelvis", "spine", "chest", "neck", "head"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    // By-key params (see module docs for provenance).
    let hair = p(1.0, 0.5, 0.6, 0.02, 60.0, 0.1);
    let breast = p(2.2581, 0.461, 0.41, 0.03, 32.0, 0.15);
    let skirt = p(1.2, 0.5, 0.5, 0.025, 30.0, 0.2);
    let specs = vec![
        AuxChainSpec { kind: AuxKind::Hair, root_joint: "head".into(), label: "back".into(), segments: 3, segment_len: 0.07, rest_dir: [0.0, -1.0, -0.3], params: hair },
        AuxChainSpec { kind: AuxKind::Hair, root_joint: "head".into(), label: "l".into(), segments: 2, segment_len: 0.06, rest_dir: [-0.45, -1.0, 0.05], params: hair },
        AuxChainSpec { kind: AuxKind::Hair, root_joint: "head".into(), label: "r".into(), segments: 2, segment_len: 0.06, rest_dir: [0.45, -1.0, 0.05], params: hair },
        AuxChainSpec { kind: AuxKind::Skirt, root_joint: "pelvis".into(), label: "front".into(), segments: 2, segment_len: 0.10, rest_dir: [0.0, -1.0, 0.5], params: skirt },
        AuxChainSpec { kind: AuxKind::Skirt, root_joint: "pelvis".into(), label: "back".into(), segments: 2, segment_len: 0.10, rest_dir: [0.0, -1.0, -0.5], params: skirt },
        AuxChainSpec { kind: AuxKind::Skirt, root_joint: "pelvis".into(), label: "l".into(), segments: 2, segment_len: 0.10, rest_dir: [-0.55, -1.0, 0.0], params: skirt },
        AuxChainSpec { kind: AuxKind::Skirt, root_joint: "pelvis".into(), label: "r".into(), segments: 2, segment_len: 0.10, rest_dir: [0.55, -1.0, 0.0], params: skirt },
        AuxChainSpec { kind: AuxKind::Breast, root_joint: "chest".into(), label: "l".into(), segments: 2, segment_len: 0.035, rest_dir: [-0.2, -0.5, 1.0], params: breast },
        AuxChainSpec { kind: AuxKind::Breast, root_joint: "chest".into(), label: "r".into(), segments: 2, segment_len: 0.035, rest_dir: [0.2, -0.5, 1.0], params: breast },
    ];
    let authored = author_aux_chains(&skeleton, &specs).expect("authoring succeeds");
    // Rest world positions: anchors at frame-0 root positions;
    // chain particles stepped from the root along authored
    // offsets (parent chain resolved in authored order).
    let roots0 = root_positions(0);
    let mut world_pos: BTreeMap<String, [f64; 3]> = roots0.clone();
    for j in &authored.joints {
        let parent = world_pos[&j.parent];
        world_pos.insert(
            j.name.clone(),
            [parent[0] + j.rest_offset[0], parent[1] + j.rest_offset[1], parent[2] + j.rest_offset[2]],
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
            rests.push(ChainRest { chain_name: chain.name.clone(), anchor_joint: root, anchor_rest, rest_positions: pos });
        }
    }
    (Payload { version: 1, regions: authored.regions }, rests, skeleton)
}

/// Code-authored root trajectory (integer frames): a gentle
/// weight-shift sway — pelvis leads, chest counter-sways, head
/// lags — plus a small bounce, and two brisk lateral
/// step-and-settle events (frames 28–36 and back at 64–72)
/// whose anchor acceleration is what visibly excites the
/// springs through the `inert` coupling. Deterministic f64
/// closed form.
fn root_positions(frame: usize) -> BTreeMap<String, [f64; 3]> {
    let t = frame as f64;
    let sway = (TAU * t / 48.0).sin();
    let bounce = 0.008 * (TAU * t / 24.0).sin().abs();
    let step_out = smoothstep(frame, 28, 36) - smoothstep(frame, 64, 72);
    let shift = 0.14 * step_out;
    let mut m = BTreeMap::new();
    m.insert("pelvis".to_string(), [0.055 * sway + shift, 0.98 + bounce, 0.0]);
    m.insert("spine".to_string(), [0.048 * sway + shift * 0.95, 1.13 + bounce, 0.0]);
    m.insert("chest".to_string(), [0.038 * sway + shift * 0.88, 1.30 + bounce, 0.0]);
    m.insert("neck".to_string(), [0.030 * sway + shift * 0.80, 1.47 + bounce, 0.0]);
    m.insert("head".to_string(), [0.026 * sway + shift * 0.74, 1.56 + bounce, 0.0]);
    m
}

/// Integer-frame smoothstep: 0 before `a`, 1 after `b`,
/// cubic in between. Edit-time convenience in the HOST
/// trajectory only — the runtime itself stores no curves.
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

fn run(payload: &Payload, rests: &[ChainRest]) -> (Vec<serde_json::Value>, Vec<String>) {
    let mut world = SpringWorld::new(payload.clone(), rests, RATE).unwrap();
    let mut frames = Vec::new();
    let mut hashes = Vec::new();
    for f in 0..FRAMES {
        let roots = root_positions(f);
        world.step(&roots);
        if f % 24 == 0 || f == FRAMES - 1 {
            hashes.push(world.state_hash());
        }
        let chains: Vec<serde_json::Value> = world
            .all_positions()
            .iter()
            .map(|(name, pos)| serde_json::json!({"name": name, "points": pos}))
            .collect();
        let anchors: Vec<serde_json::Value> = roots
            .iter()
            .map(|(k, v)| serde_json::json!({"name": k, "pos": v}))
            .collect();
        frames.push(serde_json::json!({"frame": f, "anchors": anchors, "chains": chains}));
    }
    (frames, hashes)
}

fn main() {
    let out = std::env::args().nth(1).expect("usage: springs_proof <out_dir>");
    std::fs::create_dir_all(&out).unwrap();
    let (payload, rests, _skeleton) = build();
    let (frames, hashes_a) = run(&payload, &rests);
    let (_frames2, hashes_b) = run(&payload, &rests);
    let twin_equal = hashes_a == hashes_b;
    std::fs::write(
        format!("{out}/frames.json"),
        serde_json::to_string(&serde_json::json!({
            "format": "g6-springs-proof-frames/1",
            "rate_hz": RATE,
            "frames": frames,
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        format!("{out}/determinism.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "twin_run_hash_equal": twin_equal,
            "checkpoint_hashes": hashes_a,
            "checkpoints": "frames 0, 24, 48, 72, 95 (state hash after step)",
        }))
        .unwrap(),
    )
    .unwrap();
    // Gate-5b probe on the proof payload's own region PARAMS,
    // using the canonical probe chain per region (the derivers'
    // chain shape: two joints, end offset (0,-0.04,0); hair
    // (0,-0.06,0)) — the probe measures params, exactly as the
    // fleet probe did in the 2D solver. The proof's authored
    // chain geometry is what the CLIP evaluates; conflating the
    // two produced a nonsense read for the forward-pointing
    // breast chain (recorded in the G-6 record).
    let probe_payload = Payload {
        version: 1,
        regions: payload
            .regions
            .iter()
            .map(|r| {
                let mut r = r.clone();
                let end = if r.kind == torogao_springs::RegionKind::Hair { [0.0, -0.06, 0.0] } else { [0.0, -0.04, 0.0] };
                r.chains = vec![torogao_springs::payload::Chain {
                    name: format!("{}_probe_chain", r.name),
                    joints: vec![format!("sb_{}_1", r.name), format!("sb_{}_2", r.name)],
                    end_offset: end,
                }];
                r
            })
            .collect(),
    };
    let mut reports = Vec::new();
    for region in &probe_payload.regions {
        let r = measure_step_response(&probe_payload, &region.name).unwrap();
        reports.push(serde_json::json!({
            "region": r.region, "kind": r.kind,
            "overshoot_pct": r.overshoot_pct, "settle_steps": r.settle_steps,
            "equilibrium_stable": r.equilibrium_stable, "in_band": r.in_band,
        }));
    }
    let mut control = probe_payload.clone();
    control.regions[0].params.drag = 0.0;
    let c = measure_step_response(&control, &control.regions[0].name.clone()).unwrap();
    std::fs::write(
        format!("{out}/probe.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "band": {"overshoot_pct": "(0.5, 60)", "settle_steps": "< 720", "equilibrium_stable": true},
            "probe_geometry": "canonical probe chain per region (2 joints, end_offset (0,-0.04,0); hair (0,-0.06,0)) — params of the proof payload's regions",
            "regions": reports,
            "control_c2_drag_zero": {
                "region": c.region, "overshoot_pct": c.overshoot_pct,
                "settle_steps": c.settle_steps, "in_band": c.in_band,
                "tripped": !c.in_band,
            },
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        format!("{out}/payload.json"),
        payload.to_json(),
    )
    .unwrap();
    println!("proof written to {out}; twin_equal={twin_equal}");
}
