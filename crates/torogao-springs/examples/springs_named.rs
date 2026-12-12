//! G-6 top-up, delta 2: the springs runtime on a NAMED
//! estate character's rig — Solenne.
//!
//! The sealed proof ran on a fixture character. This example
//! runs the same runtime on Solenne's actual rig of record
//! (`moondeep-rigs-20261127/solenne_cured.glb`, 54 skin
//! joints, Mixamo hierarchy; skeleton extracted to
//! `fixtures/solenne-rig-skeleton.json`, source sha256 in
//! that file). Aux chains are authored onto her real joints
//! through the lane's own authoring surface — the authoring
//! act is part of the proof:
//!
//! - hair `braid` — 6 segments down the back from her Head
//!   joint (her design's braid, per solenne_spec.json), plus
//!   3-segment side locks `l`/`r`;
//! - breast `l`/`r` — 2 segments from her Spine2 (chest)
//!   joint;
//! - skirt-kind `apron` — 3 segments from her Hips joint:
//!   the cloth chain for the apron panel her garment spec
//!   carries (`panel: "apron"`; she wears no skirt).
//!
//! Params are Solenne's OWN by-key rows where they exist
//! (hair and breast, from her banked spring derivation —
//! the crate fixture payload); the apron cloth chain binds
//! the defaults table's `other` base block, the fixture
//! binding of record from the sealed proof, labelled as
//! such. Root motion is code-authored integer-frame sway +
//! step-and-settle events at 24 fps × 96 frames, applied to
//! her Hips/Spine2/Head anchors; the rendered skeleton
//! follows the same trajectory by height interpolation.
//!
//! Usage: springs_named <out_dir>
//! Writes frames.json (her skeleton + chain particles per
//! frame), determinism.json, payload.json, named.json.

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use torogao_springs::authoring::{author_aux_chains, AuxChainSpec, AuxKind};
use torogao_springs::payload::{Payload, SpringParams};
use torogao_springs::sim::ChainRest;
use torogao_springs::SpringWorld;

const FRAMES: usize = 96;
const RATE: u32 = 24;
const FIXTURE: &str = include_str!("../fixtures/solenne-rig-skeleton.json");

const HEAD: &str = "mixamorig:Head";
const CHEST: &str = "mixamorig:Spine2";
const HIPS: &str = "mixamorig:Hips";
const HIPS_Y: f64 = 0.941;
const HEAD_Y: f64 = 1.518;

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

struct Rig {
    /// Joint names in fixture order.
    names: Vec<String>,
    /// (child, parent) bone pairs, both joints.
    bones: Vec<(String, String)>,
    /// Rest world position per joint name.
    rest: BTreeMap<String, [f64; 3]>,
    glb_sha256: String,
}

fn load_rig() -> Rig {
    let doc: serde_json::Value = serde_json::from_str(FIXTURE).expect("rig fixture parses");
    let mut names = Vec::new();
    let mut bones = Vec::new();
    let mut rest = BTreeMap::new();
    for j in doc["joints"].as_array().unwrap() {
        let name = j["name"].as_str().unwrap().to_string();
        let pos = j["rest_world"].as_array().unwrap();
        rest.insert(
            name.clone(),
            [
                pos[0].as_f64().unwrap(),
                pos[1].as_f64().unwrap(),
                pos[2].as_f64().unwrap(),
            ],
        );
        if let Some(parent) = j["parent"].as_str() {
            bones.push((name.clone(), parent.to_string()));
        }
        names.push(name);
    }
    Rig {
        names,
        bones,
        rest,
        glb_sha256: doc["source_glb_sha256"].as_str().unwrap().to_string(),
    }
}

fn build(rig: &Rig) -> (Payload, Vec<ChainRest>) {
    // Solenne's own by-key params (her banked derivation);
    // apron cloth = the fixture binding of record.
    let hair = p(1.0, 0.5, 0.6, 0.02, 60.0, 0.1);
    let breast = p(2.2581, 0.461, 0.41, 0.03, 32.0, 0.15);
    let cloth = p(1.2, 0.5, 0.5, 0.025, 30.0, 0.2);
    let specs = vec![
        AuxChainSpec { kind: AuxKind::Hair, root_joint: HEAD.into(), label: "braid".into(), segments: 6, segment_len: 0.075, rest_dir: [0.0, -1.0, -0.35], params: hair },
        AuxChainSpec { kind: AuxKind::Hair, root_joint: HEAD.into(), label: "l".into(), segments: 3, segment_len: 0.06, rest_dir: [-0.5, -1.0, 0.05], params: hair },
        AuxChainSpec { kind: AuxKind::Hair, root_joint: HEAD.into(), label: "r".into(), segments: 3, segment_len: 0.06, rest_dir: [0.5, -1.0, 0.05], params: hair },
        AuxChainSpec { kind: AuxKind::Breast, root_joint: CHEST.into(), label: "l".into(), segments: 2, segment_len: 0.035, rest_dir: [-0.2, -0.5, 1.0], params: breast },
        AuxChainSpec { kind: AuxKind::Breast, root_joint: CHEST.into(), label: "r".into(), segments: 2, segment_len: 0.035, rest_dir: [0.2, -0.5, 1.0], params: breast },
        AuxChainSpec { kind: AuxKind::Skirt, root_joint: HIPS.into(), label: "apron".into(), segments: 3, segment_len: 0.09, rest_dir: [0.0, -1.0, 0.4], params: cloth },
    ];
    let authored = author_aux_chains(&rig.names, &specs).expect("authoring on Solenne's rig succeeds");
    let mut world_pos: BTreeMap<String, [f64; 3]> = rig.rest.clone();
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
            let anchor_rest = rig.rest[&root];
            rests.push(ChainRest { chain_name: chain.name.clone(), anchor_joint: root, anchor_rest, rest_positions: pos });
        }
    }
    (Payload { version: 1, regions: authored.regions }, rests)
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

/// Trajectory offset at a given rest height: Hips leads,
/// Head lags, linear in height between the two (the same
/// excitation shape as the sealed proof).
fn offset_at(frame: usize, y: f64) -> [f64; 3] {
    let t = frame as f64;
    let sway = (TAU * t / 48.0).sin();
    let bounce = 0.008 * (TAU * t / 24.0).sin().abs();
    let step_out = smoothstep(frame, 28, 36) - smoothstep(frame, 64, 72);
    let shift = 0.14 * step_out;
    let hips = [0.055 * sway + shift, bounce, 0.0];
    let head = [0.026 * sway + shift * 0.74, bounce, 0.0];
    let u = ((y - HIPS_Y) / (HEAD_Y - HIPS_Y)).clamp(0.0, 1.0);
    [
        hips[0] + (head[0] - hips[0]) * u,
        hips[1] + (head[1] - hips[1]) * u,
        hips[2] + (head[2] - hips[2]) * u,
    ]
}

fn run(rig: &Rig, payload: &Payload, rests: &[ChainRest]) -> (Vec<serde_json::Value>, Vec<String>) {
    let mut world = SpringWorld::new(payload.clone(), rests, RATE).unwrap();
    let mut frames = Vec::new();
    let mut hashes = Vec::new();
    for f in 0..FRAMES {
        let mut anchors = BTreeMap::new();
        for joint in [HIPS, CHEST, HEAD] {
            let r = rig.rest[joint];
            let o = offset_at(f, r[1]);
            anchors.insert(joint.to_string(), [r[0] + o[0], r[1] + o[1], r[2] + o[2]]);
        }
        world.step(&anchors);
        if f % 24 == 0 || f == FRAMES - 1 {
            hashes.push(world.state_hash());
        }
        let joints: Vec<serde_json::Value> = rig
            .names
            .iter()
            .map(|n| {
                let r = rig.rest[n];
                let o = offset_at(f, r[1]);
                serde_json::json!({"name": n, "pos": [r[0] + o[0], r[1] + o[1], r[2] + o[2]]})
            })
            .collect();
        let chains: Vec<serde_json::Value> = world
            .all_positions()
            .iter()
            .map(|(name, pos)| serde_json::json!({"name": name, "points": pos}))
            .collect();
        frames.push(serde_json::json!({"frame": f, "joints": joints, "chains": chains}));
    }
    (frames, hashes)
}

fn main() {
    let out = std::env::args().nth(1).expect("usage: springs_named <out_dir>");
    std::fs::create_dir_all(&out).unwrap();
    let rig = load_rig();
    let (payload, rests) = build(&rig);
    let (frames, hashes_a) = run(&rig, &payload, &rests);
    let (_f2, hashes_b) = run(&rig, &payload, &rests);
    let twin_equal = hashes_a == hashes_b;
    std::fs::write(
        format!("{out}/frames.json"),
        serde_json::to_string(&serde_json::json!({
            "format": "g6-springs-named-frames/1",
            "character": "Solenne",
            "rate_hz": RATE,
            "bones": rig.bones.iter().map(|(c, p)| serde_json::json!([c, p])).collect::<Vec<_>>(),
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
    std::fs::write(format!("{out}/payload.json"), payload.to_json()).unwrap();
    std::fs::write(
        format!("{out}/named.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "format": "g6-springs-named/1",
            "character": "Solenne",
            "rig": {
                "source": "moondeep-rigs-20261127/solenne_cured.glb (== solenne_repassed.glb, byte-identical)",
                "source_glb_sha256": rig.glb_sha256,
                "skin_joints": rig.names.len(),
                "skeleton_fixture": "crates/torogao-springs/fixtures/solenne-rig-skeleton.json",
            },
            "authored_chains": rests.iter().map(|r| serde_json::json!({
                "chain": r.chain_name, "anchor_joint": r.anchor_joint,
                "segments": r.rest_positions.len(),
            })).collect::<Vec<_>>(),
            "params_provenance": "hair + breast: Solenne's own by-key rows from her banked spring derivation (crate fixture payload); apron cloth: defaults-table `other` base block — the fixture binding of record, labelled",
            "class": "construction — skeleton render of the named rig + runtime springs; not a finished-class frame",
        }))
        .unwrap(),
    )
    .unwrap();
    println!("named proof written to {out}; twin_equal={twin_equal}");
}
