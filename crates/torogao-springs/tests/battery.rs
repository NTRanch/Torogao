//! G-6 battery: payload consumption, gate-5b probe discipline
//! (positive + planted controls), twin-run determinism, and
//! aux-chain authoring consistency. Half validation, half
//! adversarial, per estate test doctrine.

use std::collections::BTreeMap;

use torogao_springs::authoring::{author_aux_chains, AuxChainSpec, AuxKind};
use torogao_springs::payload::{Payload, RegionKind, SpringParams};
use torogao_springs::probe::measure_step_response;
use torogao_springs::sim::ChainRest;
use torogao_springs::SpringWorld;

const FIXTURE: &str = include_str!("../fixtures/solenne-bykey-payload.json");

fn fixture() -> Payload {
    Payload::from_json(FIXTURE.as_bytes()).expect("by-key fixture payload parses")
}

/// Rest bindings for every chain of the fixture: anchors at the
/// origin, chains hanging -Y in 0.04 m segments.
fn fixture_rests(payload: &Payload) -> Vec<ChainRest> {
    let mut rests = Vec::new();
    for region in &payload.regions {
        for chain in &region.chains {
            let mut pos = Vec::new();
            for i in 0..chain.joints.len() {
                pos.push([0.0, -0.04 * (i as f64 + 1.0), 0.0]);
            }
            let last = *pos.last().unwrap();
            pos.push([
                last[0] + chain.end_offset[0],
                last[1] + chain.end_offset[1],
                last[2] + chain.end_offset[2],
            ]);
            rests.push(ChainRest {
                chain_name: chain.name.clone(),
                anchor_joint: "anchor".to_string(),
                anchor_rest: [0.0, 0.0, 0.0],
                rest_positions: pos,
            });
        }
    }
    rests
}

fn anchors_at(x: f64) -> BTreeMap<String, [f64; 3]> {
    let mut m = BTreeMap::new();
    m.insert("anchor".to_string(), [x, 0.0, 0.0]);
    m
}

// ---------- validation ----------

#[test]
fn payload_fixture_parses_with_all_regions() {
    let p = fixture();
    assert_eq!(p.version, 1);
    assert_eq!(p.regions.len(), 6);
    assert_eq!(p.regions[0].kind, RegionKind::Breast);
    assert_eq!(p.regions[5].kind, RegionKind::Hair);
}

#[test]
fn probe_all_fixture_regions_in_band() {
    let p = fixture();
    for region in &p.regions {
        let report = measure_step_response(&p, &region.name)
            .unwrap_or_else(|e| panic!("probe {} failed: {e}", region.name));
        assert!(
            report.in_band,
            "region {} out of band: overshoot {:.2}% settle {} stable {}",
            report.region, report.overshoot_pct, report.settle_steps, report.equilibrium_stable
        );
    }
}

#[test]
fn twin_run_hash_equal_and_sensitive() {
    let run = |drag_delta: f64| -> Vec<String> {
        let mut p = fixture();
        if drag_delta != 0.0 {
            p.regions[0].params.drag += drag_delta;
        }
        let rests = fixture_rests(&p);
        let mut world = SpringWorld::new(p, &rests, 60).unwrap();
        let mut hashes = Vec::new();
        for f in 0..240 {
            let x = 0.05 * ((f as f64) * 0.11).sin();
            world.step(&anchors_at(x));
            if f % 60 == 0 {
                hashes.push(world.state_hash());
            }
        }
        hashes.push(world.state_hash());
        hashes
    };
    let a = run(0.0);
    let b = run(0.0);
    assert_eq!(a, b, "twin runs must be hash-equal at every checkpoint");
    let c = run(0.05);
    assert_ne!(a, c, "control: a drag-mutated run must NOT hash-equal (hash is sensitive)");
}

#[test]
fn angle_limit_respected_under_violent_anchor_motion() {
    let p = fixture();
    let rests = fixture_rests(&p);
    let mut world = SpringWorld::new(p, &rests, 60).unwrap();
    // Violent square-wave anchor: ±0.5 m teleports each frame.
    for f in 0..120 {
        let x = if f % 2 == 0 { 0.5 } else { -0.5 };
        world.step(&anchors_at(x));
    }
    // Thigh limit is 18°: no thigh segment may exceed it by
    // more than relaxation slack (2°).
    let positions = world.chain_positions("thigh_l_chain").unwrap();
    for w in positions.windows(2) {
        let dx = w[1][0] - w[0][0];
        let dy = w[1][1] - w[0][1];
        let ang = dx.atan2(-dy).abs().to_degrees();
        assert!(ang <= 20.0, "thigh segment angle {ang} exceeds limit + slack");
    }
    // And nothing went non-finite under abuse.
    for (_, pos) in world.all_positions() {
        for p in pos {
            assert!(p.iter().all(|v| v.is_finite()), "non-finite particle under violent motion");
        }
    }
}

/// Population-scale payload (top-up delta 1): the census
/// reference population — 252 hair bones (36 chains × 7
/// joints) + 357 cloth bones (51 chains × 7 joints) = 609
/// aux bones, 696 evaluated segments (joints + tip).
fn population_payload() -> Payload {
    use torogao_springs::payload::{Chain, Region};
    let mk = |kind: RegionKind, prefix: &str, chains: usize, seg_len: f64, params: SpringParams| {
        Region {
            name: kind.name().to_string(),
            kind,
            params,
            chains: (0..chains)
                .map(|i| Chain {
                    name: format!("pop_{prefix}_{i:02}_chain"),
                    joints: (1..=7).map(|j| format!("sb_pop_{prefix}_{i:02}_{j}")).collect(),
                    end_offset: [0.0, -seg_len, 0.0],
                })
                .collect(),
        }
    };
    let hair = SpringParams {
        stiffness: 1.0,
        drag: 0.5,
        gravity_power: 0.6,
        hit_radius: 0.02,
        limit_angle_deg: 60.0,
        inert: 0.1,
    };
    let cloth = SpringParams {
        stiffness: 1.2,
        drag: 0.5,
        gravity_power: 0.5,
        hit_radius: 0.025,
        limit_angle_deg: 30.0,
        inert: 0.2,
    };
    Payload {
        version: 1,
        regions: vec![
            mk(RegionKind::Hair, "hair", 36, 0.06, hair),
            mk(RegionKind::Skirt, "cloth", 51, 0.09, cloth),
        ],
    }
}

#[test]
fn population_scale_twin_run_deterministic() {
    let p = population_payload();
    let bones: usize = p.regions.iter().flat_map(|r| &r.chains).map(|c| c.joints.len()).sum();
    assert_eq!(bones, 609, "population must be the census reference 609 aux bones");
    let rests = fixture_rests(&p);
    let segments: usize = rests.iter().map(|r| r.rest_positions.len()).sum();
    assert_eq!(segments, 696, "609 bones + 87 chain tips evaluated per step");
    let run = || -> Vec<String> {
        let mut world = SpringWorld::new(p.clone(), &rests, 60).unwrap();
        let mut hashes = Vec::new();
        for f in 0..240 {
            let x = 0.05 * ((f as f64) * 0.11).sin();
            world.step(&anchors_at(x));
            if f % 60 == 0 {
                hashes.push(world.state_hash());
            }
        }
        hashes.push(world.state_hash());
        hashes
    };
    let a = run();
    let b = run();
    assert_eq!(a, b, "twin runs at population scale must be hash-equal at every checkpoint");
    // Sensitivity at scale: one region's drag moved => hashes move.
    let mut p2 = p.clone();
    p2.regions[1].params.drag += 0.05;
    let rests2 = fixture_rests(&p2);
    let mut world = SpringWorld::new(p2, &rests2, 60).unwrap();
    for f in 0..240 {
        let x = 0.05 * ((f as f64) * 0.11).sin();
        world.step(&anchors_at(x));
    }
    assert_ne!(a.last().unwrap(), &world.state_hash(), "control: drag-mutated population run must differ");
}

// ---------- adversarial (planted controls) ----------

/// Mutate the fixture document structurally (never by string
/// surgery — the fixture's byte format is not the contract).
fn mutated(mutate: impl Fn(&mut serde_json::Value)) -> Vec<u8> {
    let mut doc: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    mutate(&mut doc);
    serde_json::to_vec(&doc).unwrap()
}

#[test]
fn control_c1_stiffness_150_refused() {
    let bad = mutated(|doc| doc["regions"][0]["params"]["stiffness"] = serde_json::json!(150));
    let err = Payload::from_json(&bad).expect_err("stiffness 150 must be refused");
    assert_eq!(err.code, "TG-SPR-001", "unexpected refusal: {err}");
}

#[test]
fn control_c1_unknown_kind_refused() {
    let bad = mutated(|doc| doc["regions"][5]["kind"] = serde_json::json!("tentacle"));
    let err = Payload::from_json(&bad).expect_err("unknown kind must be refused");
    assert_eq!(err.code, "TG-SPR-002", "unexpected refusal: {err}");
}

#[test]
fn control_c2_drag_zero_breast_out_of_band() {
    let mut p = fixture();
    p.regions[0].params.drag = 0.0;
    let report = measure_step_response(&p, "breast").unwrap();
    assert!(
        !report.in_band,
        "drag-0 breast must fall out of band, got overshoot {:.2}% settle {} stable {}",
        report.overshoot_pct, report.settle_steps, report.equilibrium_stable
    );
}

#[test]
fn malformed_payloads_refused() {
    for bad in [
        "{}",
        "{\"version\": 2, \"regions\": []}",
        "{\"version\": 1, \"regions\": []}",
        "not json",
    ] {
        assert!(Payload::from_json(bad.as_bytes()).is_err(), "must refuse: {bad}");
    }
    // A null params field must refuse, not default.
    let bad = mutated(|doc| doc["regions"][0]["params"]["inert"] = serde_json::Value::Null);
    assert!(Payload::from_json(&bad).is_err());
}

// ---------- authoring ----------

fn params(stiffness: f64) -> SpringParams {
    SpringParams {
        stiffness,
        drag: 0.5,
        gravity_power: 0.6,
        hit_radius: 0.02,
        limit_angle_deg: 60.0,
        inert: 0.1,
    }
}

fn skeleton() -> Vec<String> {
    ["pelvis", "spine", "chest", "neck", "head"].iter().map(|s| s.to_string()).collect()
}

#[test]
fn authoring_hair_skirt_breast_consistent() {
    let specs = vec![
        AuxChainSpec {
            kind: AuxKind::Hair,
            root_joint: "head".into(),
            label: "back".into(),
            segments: 3,
            segment_len: 0.07,
            rest_dir: [0.0, -1.0, -0.25],
            params: params(1.0),
        },
        AuxChainSpec {
            kind: AuxKind::Hair,
            root_joint: "head".into(),
            label: "l".into(),
            segments: 2,
            segment_len: 0.06,
            rest_dir: [-0.4, -1.0, 0.0],
            params: params(1.0),
        },
        AuxChainSpec {
            kind: AuxKind::Skirt,
            root_joint: "pelvis".into(),
            label: "front".into(),
            segments: 2,
            segment_len: 0.09,
            rest_dir: [0.0, -1.0, 0.45],
            params: params(1.2),
        },
        AuxChainSpec {
            kind: AuxKind::Breast,
            root_joint: "chest".into(),
            label: "l".into(),
            segments: 2,
            segment_len: 0.035,
            rest_dir: [0.0, -0.55, 1.0],
            params: params(2.2581),
        },
    ];
    let authored = author_aux_chains(&skeleton(), &specs).unwrap();
    assert_eq!(authored.joints.len(), 3 + 2 + 2 + 2);
    assert_eq!(authored.regions.len(), 3);
    // Consistency: every payload chain joint is an authored
    // addition; every chain's first joint parents to its root.
    for region in &authored.regions {
        for chain in &region.chains {
            for j in &chain.joints {
                assert!(
                    authored.joints.iter().any(|aj| &aj.name == j),
                    "payload joint {j} not among authored additions"
                );
            }
        }
    }
    let first = &authored.joints[0];
    assert_eq!(first.name, "sb_hair_back_1");
    assert_eq!(first.parent, "head");
    assert_eq!(authored.joints[1].parent, "sb_hair_back_1");
    // The authored regions form a valid payload.
    let payload = Payload {
        version: 1,
        regions: authored.regions.clone(),
    };
    let json = payload.to_json();
    Payload::from_json(json.as_bytes()).expect("authored payload re-parses");
}

#[test]
fn authoring_refusals() {
    let base = AuxChainSpec {
        kind: AuxKind::Hair,
        root_joint: "head".into(),
        label: "back".into(),
        segments: 2,
        segment_len: 0.06,
        rest_dir: [0.0, -1.0, 0.0],
        params: params(1.0),
    };
    // Missing root joint.
    let mut s = base.clone();
    s.root_joint = "antenna".into();
    assert_eq!(author_aux_chains(&skeleton(), &[s]).unwrap_err().code, "TG-SPR-004");
    // Zero segments.
    let mut s = base.clone();
    s.segments = 0;
    assert_eq!(author_aux_chains(&skeleton(), &[s]).unwrap_err().code, "TG-SPR-004");
    // Duplicate label on same root.
    assert_eq!(
        author_aux_chains(&skeleton(), &[base.clone(), base.clone()]).unwrap_err().code,
        "TG-SPR-004"
    );
    // Params disagreement within a kind.
    let mut s = base.clone();
    s.label = "l".into();
    s.params = params(9.9);
    assert_eq!(
        author_aux_chains(&skeleton(), &[base.clone(), s]).unwrap_err().code,
        "TG-SPR-004"
    );
    // Zero rest direction.
    let mut s = base.clone();
    s.rest_dir = [0.0, 0.0, 0.0];
    assert_eq!(author_aux_chains(&skeleton(), &[s]).unwrap_err().code, "TG-SPR-004");
}
