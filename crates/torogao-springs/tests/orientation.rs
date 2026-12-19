//! G-6 v2 battery: the orientation input channel of
//! `SpringWorld::step_with_orientations`.
//!
//! Validation half: the channel reduces to v1 bit-for-bit
//! when unused or identity; a rotating root frame drives its
//! chains and settles; driven runs are deterministic and
//! hash-sensitive to the drive. Adversarial half: degenerate
//! and misaddressed orientation inputs cannot inject motion
//! or NaNs — the drive reaches the chain only through the
//! spring term, never directly into FK positions.

use std::collections::BTreeMap;

use torogao_springs::SpringWorld;
use torogao_springs::payload::{Chain, Payload, Region, RegionKind, SpringParams};
use torogao_springs::sim::ChainRest;

const FIXTURE: &str = include_str!("../fixtures/solenne-bykey-payload.json");

fn fixture() -> Payload {
    Payload::from_json(FIXTURE.as_bytes()).expect("by-key fixture payload parses")
}

/// Rest bindings for every chain of the fixture: anchors at
/// the origin (joint name `anchor`), chains hanging -Y in
/// 0.04 m segments. Mirrors the v1 battery's fixture rests.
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

/// Unit quaternion for a rotation of `phi` rad about world X.
fn quat_x(phi: f64) -> [f64; 4] {
    [(phi / 2.0).sin(), 0.0, 0.0, (phi / 2.0).cos()]
}

fn orient_map(q: [f64; 4]) -> BTreeMap<String, [f64; 4]> {
    let mut m = BTreeMap::new();
    m.insert("anchor".to_string(), q);
    m
}

/// The probe-shaped drive: 0.35 rad at 0.5 Hz about X for
/// 2 s, then rest. `frame` is 1-based, matching the authoring
/// probe's step indexing (t = frame * dt).
fn drive_phi(frame: u64, rate_hz: u32) -> f64 {
    let t = frame as f64 / f64::from(rate_hz);
    if t < 2.0 {
        0.35 * (2.0 * std::f64::consts::PI * 0.5 * t).sin()
    } else {
        0.0
    }
}

fn tip_of(world: &SpringWorld, chain: &str) -> [f64; 3] {
    let positions = world.chain_positions(chain).expect("chain exists");
    *positions.last().expect("tip")
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

// ---------- validation ----------

#[test]
fn absent_empty_and_identity_orientations_match_v1_step() {
    // Four worlds stepped in lockstep over a moving-anchor
    // trajectory (the inert channel is live in the fixture):
    // plain v1 step; oriented step with an empty map; with an
    // explicit identity quaternion; with the negative identity
    // (the same rotation, the other double-cover sheet).
    // All four must agree bit-for-bit at every frame.
    let p = fixture();
    let rests = fixture_rests(&p);
    let mut w_step = SpringWorld::new(p.clone(), &rests, 60).unwrap();
    let mut w_empty = SpringWorld::new(p.clone(), &rests, 60).unwrap();
    let mut w_ident = SpringWorld::new(p.clone(), &rests, 60).unwrap();
    let mut w_neg = SpringWorld::new(p, &rests, 60).unwrap();
    let empty: BTreeMap<String, [f64; 4]> = BTreeMap::new();
    for f in 0..240u64 {
        let x = 0.05 * ((f as f64) * 0.11).sin();
        let anchors = anchors_at(x);
        w_step.step(&anchors);
        w_empty.step_with_orientations(&anchors, &empty);
        w_ident.step_with_orientations(&anchors, &orient_map([0.0, 0.0, 0.0, 1.0]));
        w_neg.step_with_orientations(&anchors, &orient_map([0.0, 0.0, 0.0, -1.0]));
        assert_eq!(
            w_step.state_hash(),
            w_empty.state_hash(),
            "empty map diverged at frame {f}"
        );
        assert_eq!(
            w_step.state_hash(),
            w_ident.state_hash(),
            "identity diverged at frame {f}"
        );
        assert_eq!(
            w_step.state_hash(),
            w_neg.state_hash(),
            "-identity diverged at frame {f}"
        );
    }
    assert_eq!(w_step.all_positions(), w_ident.all_positions());
}

#[test]
fn orientation_drive_moves_chain_and_settles() {
    // A gravity-free world in the adapter's mapped shape
    // (gravity_power 0): the chain's only target is its rest
    // frame, so a rotating root frame must carry the tip
    // through a travel on the order of the rigid chord
    // 2 * L * sin(phi/2) = 2 * 0.15 * sin(0.175) = 0.052 m.
    // (On the by-key fixture's own chains the same drive is
    // mostly cancelled by gravity — coefficient 147 vs the
    // spring's 22 on segment 1 — which is why this test uses
    // a purpose-built world; the equivalence tests above run
    // on the fixture, where response size is irrelevant.)
    let params = SpringParams {
        stiffness: 2.0,
        drag: 0.3,
        gravity_power: 0.0,
        hit_radius: 0.03,
        limit_angle_deg: 170.0,
        inert: 0.0,
    };
    let payload = Payload {
        version: 1,
        regions: vec![Region {
            name: "r".to_string(),
            kind: RegionKind::Hair,
            params,
            chains: vec![Chain {
                name: "c".to_string(),
                joints: vec!["j1".to_string(), "j2".to_string()],
                end_offset: [0.0, -0.05, 0.0],
            }],
        }],
    };
    let rest_positions = vec![[0.0, -0.05, 0.0], [0.0, -0.10, 0.0], [0.0, -0.15, 0.0]];
    let rests = vec![ChainRest {
        chain_name: "c".to_string(),
        anchor_joint: "anchor".to_string(),
        anchor_rest: [0.0, 0.0, 0.0],
        rest_positions: rest_positions.clone(),
    }];
    let rest_tip = [0.0, -0.15, 0.0];
    let anchors = anchors_at(0.0);
    // Undriven control through the v1 path: exactly no travel.
    let mut control = SpringWorld::new(payload.clone(), &rests, 60).unwrap();
    for _ in 0..(60 * 7) {
        control.step(&anchors);
    }
    assert_eq!(
        control.chain_positions("c").expect("chain exists"),
        rest_positions,
        "v1 path must hold rest exactly under a static anchor"
    );
    // Driven: the root frame rotates; the anchor never moves.
    let mut world = SpringWorld::new(payload, &rests, 60).unwrap();
    let mut travel = 0.0f64;
    for frame in 1..=(60 * 7) {
        let q = quat_x(drive_phi(frame, 60));
        world.step_with_orientations(&anchors, &orient_map(q));
        travel = travel.max(dist(tip_of(&world, "c"), rest_tip));
    }
    assert!(
        travel > 0.03,
        "orientation drive must move the tip well off rest, got {travel} m"
    );
    let settled = dist(tip_of(&world, "c"), rest_tip);
    assert!(
        settled < 0.005,
        "chain must settle back near rest after the drive, got {settled} m"
    );
}

#[test]
fn driven_twin_run_deterministic_and_sensitive() {
    let run = |phase: f64| -> Vec<String> {
        let p = fixture();
        let rests = fixture_rests(&p);
        let mut world = SpringWorld::new(p, &rests, 60).unwrap();
        let anchors = anchors_at(0.0);
        let mut hashes = Vec::new();
        for frame in 1..=(60 * 7) {
            let phi = drive_phi(frame, 60) + phase;
            world.step_with_orientations(&anchors, &orient_map(quat_x(phi)));
            if frame % 60 == 0 {
                hashes.push(world.state_hash());
            }
        }
        hashes.push(world.state_hash());
        hashes
    };
    let a = run(0.0);
    let b = run(0.0);
    assert_eq!(
        a, b,
        "driven twin runs must be hash-equal at every checkpoint"
    );
    let c = run(0.1);
    assert_ne!(
        a, c,
        "control: a phase-shifted drive must NOT hash-equal (hash is sensitive)"
    );
}

// ---------- adversarial ----------

fn one_chain_world(params: SpringParams) -> (SpringWorld, Vec<[f64; 3]>) {
    let payload = Payload {
        version: 1,
        regions: vec![Region {
            name: "r".to_string(),
            kind: RegionKind::Hair,
            params,
            chains: vec![Chain {
                name: "c".to_string(),
                joints: vec!["j1".to_string()],
                end_offset: [0.0, -0.05, 0.0],
            }],
        }],
    };
    let rest_positions = vec![[0.0, -0.05, 0.0], [0.0, -0.10, 0.0]];
    let rests = vec![ChainRest {
        chain_name: "c".to_string(),
        anchor_joint: "anchor".to_string(),
        anchor_rest: [0.0, 0.0, 0.0],
        rest_positions: rest_positions.clone(),
    }];
    (
        SpringWorld::new(payload, &rests, 60).expect("world builds"),
        rest_positions,
    )
}

#[test]
fn zero_stiffness_world_does_not_leak_drive_into_positions() {
    // Sim-level leak control: with every torque channel at
    // zero, no orientation input — however violent — may move
    // a particle. The orientation enters only through the
    // spring term; FK never sees it. (The payload *parser*
    // refuses stiffness 0 in documents, TG-SPR-001; this
    // world is built at the struct level precisely to probe
    // the sim path the parser guards.)
    let params = SpringParams {
        stiffness: 0.0,
        drag: 0.0,
        gravity_power: 0.0,
        hit_radius: 0.03,
        limit_angle_deg: 180.0,
        inert: 0.0,
    };
    let (mut world, rest_positions) = one_chain_world(params);
    let anchors = anchors_at(0.0);
    for frame in 1..=(60 * 7) {
        let phi = 0.6 * ((frame as f64) * 0.3).sin();
        world.step_with_orientations(&anchors, &orient_map(quat_x(phi)));
        assert_eq!(
            world.chain_positions("c").expect("chain exists"),
            rest_positions,
            "zero-torque chain moved at frame {frame}"
        );
    }
}

#[test]
fn degenerate_orientations_fall_back_to_unoriented() {
    // NaN, infinite, and zero quaternions are treated as no
    // orientation: the run must equal the v1 run hash-for-hash
    // and no state component may go non-finite.
    for bad in [
        [f64::NAN, 0.0, 0.0, 1.0],
        [f64::INFINITY, 0.0, 0.0, 1.0],
        [0.0, 0.0, 0.0, 0.0],
    ] {
        let p = fixture();
        let rests = fixture_rests(&p);
        let mut plain = SpringWorld::new(p.clone(), &rests, 60).unwrap();
        let mut driven = SpringWorld::new(p, &rests, 60).unwrap();
        for f in 0..120u64 {
            let anchors = anchors_at(0.05 * ((f as f64) * 0.11).sin());
            plain.step(&anchors);
            driven.step_with_orientations(&anchors, &orient_map(bad));
            assert_eq!(
                plain.state_hash(),
                driven.state_hash(),
                "degenerate quaternion {bad:?} diverged at frame {f}"
            );
        }
        for (_, positions) in driven.all_positions() {
            for p in positions {
                assert!(p.iter().all(|c| c.is_finite()), "non-finite position {p:?}");
            }
        }
    }
}

#[test]
fn non_unit_quaternion_is_normalized() {
    // A scaled quaternion is the same rotation: [0,0,0,2]
    // must equal the identity run, and 3x a unit rotation
    // quaternion must equal the unit run, hash-for-hash.
    let run = |q: [f64; 4]| -> Vec<String> {
        let p = fixture();
        let rests = fixture_rests(&p);
        let mut world = SpringWorld::new(p, &rests, 60).unwrap();
        let anchors = anchors_at(0.0);
        let mut hashes = Vec::new();
        for _ in 0..120 {
            world.step_with_orientations(&anchors, &orient_map(q));
            hashes.push(world.state_hash());
        }
        hashes
    };
    // [0,0,0,2] normalizes to the identity exactly (2/2 = 1),
    // so that pair is bit-identical.
    assert_eq!(run([0.0, 0.0, 0.0, 2.0]), run([0.0, 0.0, 0.0, 1.0]));
    // A scaled rotation quaternion is the same rotation, but
    // normalization divides through a different rounding path,
    // so equivalence is positional (to float noise), not
    // bit-exact. Determinism is same-input -> same-output,
    // which the twin-run test pins; cross-representation
    // bit-identity is not part of the contract.
    let positions = |q: [f64; 4]| -> Vec<[f64; 3]> {
        let p = fixture();
        let rests = fixture_rests(&p);
        let mut world = SpringWorld::new(p, &rests, 60).unwrap();
        let anchors = anchors_at(0.0);
        for _ in 0..120 {
            world.step_with_orientations(&anchors, &orient_map(q));
        }
        world
            .all_positions()
            .into_iter()
            .flat_map(|(_, ps)| ps)
            .collect()
    };
    let unit = quat_x(0.3);
    let scaled = [unit[0] * 3.0, unit[1] * 3.0, unit[2] * 3.0, unit[3] * 3.0];
    let a = positions(unit);
    let b = positions(scaled);
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(b.iter()) {
        assert!(
            dist(*x, *y) < 1e-9,
            "scaled quaternion diverged beyond float noise: {x:?} vs {y:?}"
        );
    }
}

#[test]
fn orientation_for_unknown_anchor_is_ignored() {
    let p = fixture();
    let rests = fixture_rests(&p);
    let mut plain = SpringWorld::new(p.clone(), &rests, 60).unwrap();
    let mut bogus = SpringWorld::new(p, &rests, 60).unwrap();
    let mut m = BTreeMap::new();
    m.insert("no_such_joint".to_string(), quat_x(0.5));
    for f in 0..120u64 {
        let anchors = anchors_at(0.05 * ((f as f64) * 0.11).sin());
        plain.step(&anchors);
        bogus.step_with_orientations(&anchors, &m);
        assert_eq!(
            plain.state_hash(),
            bogus.state_hash(),
            "unknown-anchor orientation acted at frame {f}"
        );
    }
}

#[test]
fn orientation_applies_per_anchor() {
    // Two chains on two anchors; drive only anchor `a`.
    // Chain b must remain bit-identical to its v1 run while
    // chain a moves.
    let params = SpringParams {
        stiffness: 2.0,
        drag: 0.4,
        gravity_power: 0.0,
        hit_radius: 0.03,
        limit_angle_deg: 120.0,
        inert: 0.0,
    };
    let chain = |name: &str| Chain {
        name: name.to_string(),
        joints: vec!["j1".to_string()],
        end_offset: [0.0, -0.05, 0.0],
    };
    let payload = Payload {
        version: 1,
        regions: vec![Region {
            name: "r".to_string(),
            kind: RegionKind::Hair,
            params,
            chains: vec![chain("chain_a"), chain("chain_b")],
        }],
    };
    let rests = vec![
        ChainRest {
            chain_name: "chain_a".to_string(),
            anchor_joint: "a".to_string(),
            anchor_rest: [0.0, 0.0, 0.0],
            rest_positions: vec![[0.0, -0.05, 0.0], [0.0, -0.10, 0.0]],
        },
        ChainRest {
            chain_name: "chain_b".to_string(),
            anchor_joint: "b".to_string(),
            anchor_rest: [1.0, 0.0, 0.0],
            rest_positions: vec![[1.0, -0.05, 0.0], [1.0, -0.10, 0.0]],
        },
    ];
    let mut anchors = BTreeMap::new();
    anchors.insert("a".to_string(), [0.0, 0.0, 0.0]);
    anchors.insert("b".to_string(), [1.0, 0.0, 0.0]);
    let mut plain = SpringWorld::new(payload.clone(), &rests, 60).unwrap();
    let mut driven = SpringWorld::new(payload, &rests, 60).unwrap();
    let mut a_travel = 0.0f64;
    for frame in 1..=(60 * 7) {
        plain.step(&anchors);
        let mut m = BTreeMap::new();
        m.insert("a".to_string(), quat_x(drive_phi(frame, 60)));
        driven.step_with_orientations(&anchors, &m);
        assert_eq!(
            plain.chain_positions("chain_b"),
            driven.chain_positions("chain_b"),
            "chain b moved under anchor a's drive at frame {frame}"
        );
        let tip = tip_of(&driven, "chain_a");
        a_travel = a_travel.max(dist(tip, [0.0, -0.10, 0.0]));
    }
    assert!(
        a_travel > 0.01,
        "chain a must move under its own drive, got {a_travel} m"
    );
}
