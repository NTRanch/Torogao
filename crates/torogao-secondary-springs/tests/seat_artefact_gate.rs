//! Seat-artefact gate (ignored by default): the T11
//! artefacts of record — the admitted sidecar + candidate
//! GLB, sole-copy in primo's solenne-secondary-t11 seat —
//! run through the finished runtime path (adapter + springs
//! v2 orientation channel) as inputs. Read-only: the
//! artefacts are hashed before the run and never modified.
//!
//! Run with:
//!   cargo test -p torogao-secondary-springs \
//!       --test seat_artefact_gate -- --ignored
//! Paths default to the seat of record; override with
//! T11_SEAT_SIDECAR_PATH / T11_SEAT_GLB_PATH.
//!
//! Gates, in order:
//! - both files' SHA-256 equal the hashes of record before
//!   anything is parsed;
//! - the adapt report matches the record (7 components,
//!   4 colliders, 4 remaining named losses);
//! - the authoring oracle, on the real HairLock geometry,
//!   reproduces the figures of record (202.93 mm travel,
//!   3.165 s settle) within +/-0.5 mm / +/-2 steps — the
//!   record's own numbers, re-derived from the artefacts;
//! - the springs v2 driven path reproduces the per-chain
//!   oracle figures inside the tolerances stated in advance
//!   in the lane record (travel +/-25%, settle [0.5x, 2.0x],
//!   direction at drive peak for HairLock);
//! - controls: the zero-stiffness oracle control on the real
//!   geometry reads exactly 0.0, and the undriven (v1) path
//!   reads exactly 0.0 on every chain.

use std::collections::BTreeMap;
use std::path::PathBuf;

use sha2::{Digest, Sha256};
use torogao_secondary::probe as sec_probe;
use torogao_secondary_springs::{CALIBRATION_RATE_HZ, adapt};
use torogao_springs::sim::SpringWorld;

const SIDECAR_SHA256: &str = "daf854e96c0dd8b9eb8041ebb5bad2a15859b8c310a63c74d1145b9db2c71707";
const GLB_SHA256: &str = "1b7b684dbaa885591cc5c00ee0717e936106390974680f184a263f026f67fa62";

fn seat_path(env_key: &str, default: &str) -> PathBuf {
    std::env::var(env_key).map_or_else(|_| PathBuf::from(default), PathBuf::from)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The probe's settle definition over a per-step offset
/// series (metres, index 0 = rest) — mirrors probe.rs.
fn settle_from_offsets(offsets: &[f64]) -> Option<f64> {
    let dt = 1.0 / 480.0;
    let start = (2.0 / dt) as usize;
    let mut last_outside = None;
    for (i, off) in offsets.iter().enumerate().skip(start) {
        if off * 1000.0 >= 5.0 {
            last_outside = Some(i);
        }
    }
    match last_outside {
        Some(i) if i + 1 < offsets.len() => Some((i + 1) as f64 * dt),
        Some(_) => None,
        None => Some(2.0),
    }
}

#[test]
#[ignore = "seat artefacts of record; run explicitly with --ignored"]
fn seat_artefacts_through_the_runtime_path() {
    let home = std::env::var("HOME").expect("HOME set");
    let sidecar_path = seat_path(
        "T11_SEAT_SIDECAR_PATH",
        &format!("{home}/.local/share/pax/solenne-secondary-t11-20261207/sidecar.json"),
    );
    let glb_path = seat_path(
        "T11_SEAT_GLB_PATH",
        &format!("{home}/.local/share/pax/solenne-secondary-t11-20261207/candidate.glb"),
    );
    let sidecar = std::fs::read(&sidecar_path).expect("sidecar of record readable");
    let glb = std::fs::read(&glb_path).expect("candidate GLB of record readable");
    assert_eq!(
        sha256_hex(&sidecar),
        SIDECAR_SHA256,
        "sidecar hash mismatch"
    );
    assert_eq!(sha256_hex(&glb), GLB_SHA256, "candidate GLB hash mismatch");

    let adapted = adapt(&sidecar, &glb).expect("artefacts of record adapt");
    let report = &adapted.report;
    assert_eq!(report.components.len(), 7, "record: 7 components");
    assert_eq!(report.collider_count, 4, "record: 4 colliders");
    assert_eq!(report.losses.len(), 4, "four named losses remain");
    assert!(
        report
            .losses
            .iter()
            .all(|l| !l.contains("ROOT-ORIENTATION")),
        "the discharged orientation loss must not be carried"
    );

    // Static anchors from the rests (the probe's drive moves
    // no anchor position).
    let mut anchors: BTreeMap<String, [f64; 3]> = BTreeMap::new();
    for rest in &adapted.rests {
        anchors.insert(rest.anchor_joint.clone(), rest.anchor_rest);
    }

    // One driven world for all chains: both root joints
    // (Head for HairLock, Hips for Skirt0-5) follow the
    // probe's rotation; chains are independent.
    let mut world = SpringWorld::new(adapted.payload.clone(), &adapted.rests, CALIBRATION_RATE_HZ)
        .expect("world builds");
    let mut offsets: BTreeMap<String, Vec<f64>> = adapted
        .rests
        .iter()
        .map(|r| (r.chain_name.clone(), vec![0.0]))
        .collect();
    let mut hair_tip_at_half = None;
    for step in 1..=(480 * 7) {
        let t = step as f64 / 480.0;
        let phi = if t < 2.0 {
            0.35 * (2.0 * std::f64::consts::PI * 0.5 * t).sin()
        } else {
            0.0
        };
        let q = [(phi / 2.0).sin(), 0.0, 0.0, (phi / 2.0).cos()];
        let mut orientations = BTreeMap::new();
        orientations.insert("mixamorig:Head".to_string(), q);
        orientations.insert("mixamorig:Hips".to_string(), q);
        world.step_with_orientations(&anchors, &orientations);
        for rest in &adapted.rests {
            let tip = *world
                .chain_positions(&rest.chain_name)
                .expect("chain exists")
                .last()
                .expect("tip");
            let rest_tip = *rest.rest_positions.last().expect("tip");
            offsets
                .get_mut(&rest.chain_name)
                .expect("series")
                .push(dist(tip, rest_tip));
            if rest.chain_name == "HairLock" && step == 240 {
                hair_tip_at_half = Some(tip);
            }
        }
    }

    for comp in &report.components {
        let rest = adapted
            .rests
            .iter()
            .find(|r| r.chain_name == comp.name)
            .expect("rest");
        let tip_rest = *rest.rest_positions.last().expect("tip");
        let oracle =
            sec_probe::simulate(tip_rest, rest.anchor_rest, comp.tip_omega_rad_s, comp.zeta);
        let oracle_settle = oracle.settle_s.expect("oracle settles");
        let series = &offsets[&comp.name];
        let travel_mm = series.iter().copied().fold(0.0, f64::max) * 1000.0;
        let settle = settle_from_offsets(series).expect("springs path settles");
        eprintln!(
            "seat gate {}: springs travel {travel_mm:.2} mm vs oracle {:.2} mm; \
             springs settle {settle:.3} s vs oracle {oracle_settle:.3} s",
            comp.name, oracle.travel_mm
        );
        assert!(
            (travel_mm - oracle.travel_mm).abs() <= 0.25 * oracle.travel_mm,
            "{}: springs travel {travel_mm} mm vs oracle {} mm (tolerance +/-25%)",
            comp.name,
            oracle.travel_mm
        );
        assert!(
            settle >= 0.5 * oracle_settle && settle <= 2.0 * oracle_settle,
            "{}: springs settle {settle} s vs oracle {oracle_settle} s (tolerance [0.5x, 2.0x])",
            comp.name
        );
        if comp.name == "HairLock" {
            // The figures of record, re-derived from the
            // artefacts through the oracle itself.
            assert!(
                (oracle.travel_mm - 202.93).abs() <= 0.5,
                "oracle on the real geometry must reproduce the record's 202.93 mm, got {}",
                oracle.travel_mm
            );
            assert!(
                (oracle_settle - 3.165).abs() <= 2.0 / 480.0,
                "oracle settle must reproduce the record's 3.165 s within 2 steps, got {oracle_settle}"
            );
            // Zero-stiffness control on the real geometry.
            let control = sec_probe::simulate_kc(tip_rest, rest.anchor_rest, 0.0, 0.0);
            assert_eq!(
                control.travel_mm, 0.0,
                "zero-stiffness control must read exactly 0.0"
            );
            // Direction at drive peak: the seat chain hangs
            // along -Z from the Head pivot; the probe's +X
            // rotation carries the tip toward +Y (rotate_x in
            // probe.rs). The springs tip must agree.
            let tip = hair_tip_at_half.expect("tip at t = 0.5 s recorded");
            assert!(
                tip[1] - tip_rest[1] > 0.005,
                "HairLock tip must displace toward +Y at drive peak, got dy {} m",
                tip[1] - tip_rest[1]
            );
        }
    }

    // Undriven control: the v1 path on the real geometry
    // reads exactly zero on every chain — stepping at rest
    // for the full run leaves every chain bit-identical to a
    // never-stepped world. (Comparison is world-to-world, not
    // world-to-rests: the FK round-trip anchor + dir * len is
    // not bit-exact against the input positions on diagonal
    // geometry — 1-ulp differences appear there even with no
    // step taken — while state evolution is the claim here.)
    let fresh = SpringWorld::new(adapted.payload.clone(), &adapted.rests, CALIBRATION_RATE_HZ)
        .expect("world builds");
    let mut plain = SpringWorld::new(adapted.payload.clone(), &adapted.rests, CALIBRATION_RATE_HZ)
        .expect("world builds");
    for _ in 0..(480 * 7) {
        plain.step(&anchors);
    }
    assert_eq!(
        plain.all_positions(),
        fresh.all_positions(),
        "undriven stepping must not move any chain off its initial state"
    );
    // (No state_hash comparison here: the hash covers the
    // frame counter, which legitimately advances.)
}
