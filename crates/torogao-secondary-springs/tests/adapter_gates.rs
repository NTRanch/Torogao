//! Gate battery for the sidecar → springs adapter.
//!
//! Validation half: the adapted artefact is consumable by
//! `torogao-springs` unchanged, its parameters match the
//! authored derivation, its step response matches the
//! analytic pendulum prediction, it is deterministic, and it
//! produces no phantom motion. Adversarial half: every
//! malformed, mismatched, or out-of-band input is refused by
//! name.
//!
//! The probe gate
//! (`probe_drive_reproduces_oracle_figures_through_springs_v2`)
//! runs the authoring probe's rotational drive through the
//! adapter + springs v2's orientation channel and compares
//! figures against the authoring oracle on the same geometry.
//! It replaces the v1 pinned finding
//! (`probe_drive_reads_zero_through_springs_v1`, which
//! measured exactly 0.0 mm through the position-only path —
//! the S2S-LOSS-ROOT-ORIENTATION divergence, now discharged);
//! the undriven control inside the gate still pins the v1
//! path at exactly 0.0.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use torogao_secondary::glb::GlbDocument;
use torogao_secondary::probe as sec_probe;
use torogao_secondary_springs::{
    AdapterError, CALIBRATION_RATE_HZ, TG_S2S_BINDING, TG_S2S_DIALECT, TG_S2S_DOCUMENT,
    TG_S2S_GEOMETRY_DISAGREE, TG_S2S_NOT_SIM_CLAIMED, TG_S2S_PARAM_BAND, adapt,
};
use torogao_springs::sim::SpringWorld;

// ----------------------------------------------------------------
// Fixtures. Geometry mirrors the T11 record's HairLock shape:
// segment lengths 160 mm (root->bone1, not carried by the
// sidecar), then the record's connection distances
// 157.655.../147.709... mm. Skirt0 is a two-bone chain with a
// 119.723 mm connection (the record's Skirt0 value).
// ----------------------------------------------------------------

const CONN_HAIR_1: f64 = 157.655_479_470_248_2;
const CONN_HAIR_2: f64 = 147.709_356_231_143_18;
const CONN_SKIRT_1: f64 = 119.723;

fn hair_z2() -> f64 {
    -(0.160 + CONN_HAIR_1 / 1000.0)
}
fn hair_z3() -> f64 {
    hair_z2() - CONN_HAIR_2 / 1000.0
}

fn fixture_glb() -> Vec<u8> {
    glb_bytes(&[
        ("mixamorig:Hips", [0.0, 1.05, 0.0]),
        ("mixamorig:Head", [0.0, 1.60, 0.0]),
        ("sec:HairLock_1", [0.0, 1.60, -0.160]),
        ("sec:HairLock_2", [0.0, 1.60, hair_z2()]),
        ("sec:HairLock_3", [0.0, 1.60, hair_z3()]),
        ("sec:Skirt0_1", [0.0, 0.95, 0.0]),
        ("sec:Skirt0_2", [0.0, 0.95 - CONN_SKIRT_1 / 1000.0, 0.0]),
    ])
}

fn glb_bytes(nodes: &[(&str, [f64; 3])]) -> Vec<u8> {
    let node_json: Vec<Value> = nodes
        .iter()
        .map(|(name, t)| json!({"name": name, "translation": t}))
        .collect();
    let roots: Vec<usize> = (0..nodes.len()).collect();
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": node_json,
    });
    GlbDocument {
        json: doc,
        bin: Vec::new(),
    }
    .to_bytes()
}

fn fixture_sidecar() -> Vec<u8> {
    sidecar_bytes(
        json!([
            {"name": "HairLock", "kind": "spring", "root_bone": "mixamorig:Head",
             "bone_chain": ["sec:HairLock_1", "sec:HairLock_2", "sec:HairLock_3"],
             "attribute_classes": ["move"],
             "connection_distances_mm": [CONN_HAIR_1, CONN_HAIR_2]},
            {"name": "Skirt0", "kind": "cloth", "root_bone": "mixamorig:Hips",
             "bone_chain": ["sec:Skirt0_1", "sec:Skirt0_2"],
             "attribute_classes": ["move"],
             "connection_distances_mm": [CONN_SKIRT_1]},
        ]),
        fixture_colliders(),
    )
}

fn fixture_colliders() -> Value {
    json!([
        {"name": "col:Neck", "shape": "sphere", "bone": "mixamorig:Head",
         "radius_mm": 67.319_996_654_987_34},
        {"name": "col:Spine2", "shape": "sphere", "bone": "mixamorig:Hips",
         "radius_mm": 186.120_003_461_837_77},
    ])
}

fn sidecar_bytes(components: Value, colliders: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "format": "torogao-secondary-motion/1",
        "name": "fixture-secondary",
        "solver": "torogao-secondary pendulum-chain/1",
        "sim_claimed": true,
        "components": components,
        "colliders": colliders,
    }))
    .expect("fixture serialises")
}

fn static_anchors() -> BTreeMap<String, [f64; 3]> {
    let mut m = BTreeMap::new();
    m.insert("mixamorig:Head".to_string(), [0.0, 1.60, 0.0]);
    m.insert("mixamorig:Hips".to_string(), [0.0, 1.05, 0.0]);
    m
}

fn tip_travel(world: &SpringWorld, chain: &str, rest_tip: [f64; 3]) -> f64 {
    let positions = world.chain_positions(chain).expect("chain exists");
    let tip = positions[positions.len() - 1];
    ((tip[0] - rest_tip[0]).powi(2)
        + (tip[1] - rest_tip[1]).powi(2)
        + (tip[2] - rest_tip[2]).powi(2))
    .sqrt()
}

// ----------------------------------------------------------------
// Validation half
// ----------------------------------------------------------------

#[test]
fn adapts_fixture_document() {
    let adapted = adapt(&fixture_sidecar(), &fixture_glb()).expect("fixture adapts");
    let report = &adapted.report;
    assert_eq!(report.document_name, "fixture-secondary");
    assert_eq!(report.calibration_rate_hz, CALIBRATION_RATE_HZ);
    assert_eq!(report.collider_count, 2);
    assert!((report.hit_radius_m - 67.319_996_654_987_34 / 1000.0).abs() < 1e-15);
    assert_eq!(report.losses.len(), 4);
    assert!(
        report
            .losses
            .iter()
            .all(|l| !l.contains("ROOT-ORIENTATION")),
        "the discharged orientation loss must not be carried: {:?}",
        report.losses
    );
    assert_eq!(report.components.len(), 2);

    let hair = &report.components[0];
    assert_eq!(hair.name, "HairLock");
    assert_eq!(hair.region_kind, "hair");
    assert!((hair.segment_lengths_m[0] - 0.160).abs() < 1e-12);
    let tip_len = CONN_HAIR_2 / 1000.0;
    assert!((hair.segment_lengths_m[2] - tip_len).abs() < 1e-12);
    let omega = (9.81f64 / tip_len).sqrt();
    assert!((hair.tip_omega_rad_s - omega).abs() < 1e-9);
    let stiffness = 9.81 / (22.0 * tip_len);
    assert!(
        (hair.stiffness - stiffness).abs() < 1e-9,
        "stiffness {} vs derived {stiffness}",
        hair.stiffness
    );
    let drag = (1.0 - (-(2.0 * 0.25 * omega) / 480.0).exp()) / 0.20;
    assert!(
        (hair.drag - drag).abs() < 1e-9,
        "drag {} vs derived {drag}",
        hair.drag
    );
    assert_eq!(hair.zeta, 0.25);

    let skirt = &report.components[1];
    assert_eq!(skirt.region_kind, "skirt");

    // Payload shape: one region per component; the tip bone is
    // the end_offset segment, not a joint.
    assert_eq!(adapted.payload.regions.len(), 2);
    let chain = &adapted.payload.regions[0].chains[0];
    assert_eq!(
        chain.joints,
        vec!["sec:HairLock_1".to_string(), "sec:HairLock_2".to_string()]
    );
    assert!((chain.end_offset[2] - (-tip_len)).abs() < 1e-12);
    let params = adapted.payload.regions[0].params;
    assert_eq!(params.gravity_power, 0.0);
    assert_eq!(params.inert, 0.0);
    assert_eq!(params.limit_angle_deg, 180.0);

    // The artefact builds a world (adapt() self-checks this;
    // assert it from the outside too).
    SpringWorld::new(adapted.payload.clone(), &adapted.rests, CALIBRATION_RATE_HZ)
        .expect("world builds");
}

/// Signed swing angle of the tip segment about world X,
/// against its rest direction.
fn swing_angle_x(positions: &[[f64; 3]], rest: &[[f64; 3]]) -> f64 {
    let n = positions.len();
    let d = [
        positions[n - 1][0] - positions[n - 2][0],
        positions[n - 1][1] - positions[n - 2][1],
        positions[n - 1][2] - positions[n - 2][2],
    ];
    let r = [
        rest[n - 1][0] - rest[n - 2][0],
        rest[n - 1][1] - rest[n - 2][1],
        rest[n - 1][2] - rest[n - 2][2],
    ];
    let cross_x = r[1] * d[2] - r[2] * d[1];
    let dot = d[0] * r[0] + d[1] * r[1] + d[2] * r[2];
    cross_x.atan2(dot)
}

#[test]
fn step_response_matches_analytic_prediction() {
    let adapted = adapt(&fixture_sidecar(), &fixture_glb()).expect("fixture adapts");
    let rest = adapted
        .rests
        .iter()
        .find(|r| r.chain_name == "HairLock")
        .expect("HairLock rest")
        .clone();
    let mut world = SpringWorld::new(adapted.payload.clone(), &adapted.rests, CALIBRATION_RATE_HZ)
        .expect("world builds");
    // Pose: rotate the rest positions 25 degrees about X
    // around the anchor — the springs probe's own excitation
    // shape, at the adapter's calibration rate.
    let th = 25.0f64.to_radians();
    let (s, c) = (th.sin(), th.cos());
    let anchor = rest.anchor_rest;
    let posed: Vec<[f64; 3]> = rest
        .rest_positions
        .iter()
        .map(|p| {
            let rel = [p[0] - anchor[0], p[1] - anchor[1], p[2] - anchor[2]];
            [
                anchor[0] + rel[0],
                anchor[1] + rel[1] * c - rel[2] * s,
                anchor[2] + rel[1] * s + rel[2] * c,
            ]
        })
        .collect();
    let theta0 = swing_angle_x(&posed, &rest.rest_positions);
    assert!((theta0.abs() - th).abs() < 1e-9, "posed angle {theta0}");
    world.pose_chain("HairLock", &posed).expect("pose applies");
    let anchors = static_anchors();
    let steps = 480 * 7;
    let mut thetas: Vec<f64> = Vec::with_capacity(steps);
    for _ in 0..steps {
        world.step(&anchors);
        let positions = world.chain_positions("HairLock").expect("chain exists");
        thetas.push(swing_angle_x(&positions, &rest.rest_positions));
    }
    // Overshoot: peak opposite-sign swing after the first
    // zero crossing, as a percentage of the initial angle.
    let mut overshoot = 0.0f64;
    let mut crossed = false;
    for t in &thetas {
        if *t != 0.0 && t.signum() != theta0.signum() {
            crossed = true;
        }
        if crossed {
            overshoot = overshoot.max(t.abs());
        }
    }
    let overshoot_pct = overshoot / theta0.abs() * 100.0;
    // Settle: last step outside the 2% band, in seconds.
    let band = 0.02 * theta0.abs();
    let mut settle_steps = 0usize;
    for (i, t) in thetas.iter().enumerate() {
        if t.abs() > band {
            settle_steps = i + 1;
        }
    }
    let settle_s = settle_steps as f64 / 480.0;
    // Analytic prediction for the authored oscillator
    // (omega_tip, zeta = 0.25): overshoot
    // exp(-pi*zeta/sqrt(1-zeta^2)) = 44.46%; settle-to-2%
    // ln(50)/(zeta*omega) = 1.92 s. The springs model differs
    // by named mapping losses (per-step retention damping,
    // series compliance of the intermediate segments), so the
    // gate is a stated neighbourhood of the prediction, plus
    // the springs probe band of record (0.5, 60)%.
    let analytic_overshoot =
        (-std::f64::consts::PI * 0.25 / (1.0f64 - 0.0625).sqrt()).exp() * 100.0;
    assert!(
        overshoot_pct > 0.5 && overshoot_pct < 60.0,
        "overshoot {overshoot_pct}% outside the springs band of record"
    );
    assert!(
        (overshoot_pct - analytic_overshoot).abs() <= 20.0,
        "overshoot {overshoot_pct}% vs analytic {analytic_overshoot}% (tolerance 20 points)"
    );
    assert!(
        (0.9..=3.6).contains(&settle_s),
        "settle {settle_s} s vs analytic 1.92 s (tolerance band 0.9..=3.6)"
    );
}

#[test]
fn rest_state_no_phantom_motion() {
    let adapted = adapt(&fixture_sidecar(), &fixture_glb()).expect("fixture adapts");
    let mut world = SpringWorld::new(adapted.payload.clone(), &adapted.rests, CALIBRATION_RATE_HZ)
        .expect("world builds");
    let anchors = static_anchors();
    let rest_positions: Vec<(String, Vec<[f64; 3]>)> = adapted
        .rests
        .iter()
        .map(|r| (r.chain_name.clone(), r.rest_positions.clone()))
        .collect();
    for step in 0..(480 * 7) {
        world.step(&anchors);
        if step % 120 == 0 || step == 480 * 7 - 1 {
            for (name, rest) in &rest_positions {
                let now = world.chain_positions(name).expect("chain exists");
                assert_eq!(&now, rest, "chain {name} moved at rest, step {step}");
            }
        }
    }
}

#[test]
fn twin_run_determinism() {
    let sidecar = fixture_sidecar();
    let glb = fixture_glb();
    let a = adapt(&sidecar, &glb).expect("adapt a");
    let b = adapt(&sidecar, &glb).expect("adapt b");
    assert_eq!(
        a.payload.to_json(),
        b.payload.to_json(),
        "adapter output must be byte-identical"
    );
    assert_eq!(a.rests, b.rests);

    let mut wa = SpringWorld::new(a.payload.clone(), &a.rests, CALIBRATION_RATE_HZ).unwrap();
    let mut wb = SpringWorld::new(b.payload.clone(), &b.rests, CALIBRATION_RATE_HZ).unwrap();
    for frame in 1..=960u64 {
        let t = frame as f64 / 480.0;
        let mut anchors = static_anchors();
        anchors.insert(
            "mixamorig:Head".to_string(),
            [
                0.02 * (2.0 * std::f64::consts::PI * 0.5 * t).sin(),
                1.60,
                0.0,
            ],
        );
        anchors.insert(
            "mixamorig:Hips".to_string(),
            [
                0.01 * (2.0 * std::f64::consts::PI * 0.5 * t).sin(),
                1.05,
                0.0,
            ],
        );
        wa.step(&anchors);
        wb.step(&anchors);
        if frame % 60 == 0 {
            assert_eq!(
                wa.state_hash(),
                wb.state_hash(),
                "state diverged at frame {frame}"
            );
        }
    }
    assert_eq!(wa.all_positions(), wb.all_positions());
}

/// Run the authoring probe's drive through the adapter +
/// springs v2: both root joints' orientations follow
/// q(t) = (sin(phi/2), 0, 0, cos(phi/2)) with phi the probe's
/// 0.35 rad / 0.5 Hz / 2 s rotation about world X; anchors
/// static; 480 Hz; 7 s. Frame k uses phi(k * dt) — the
/// probe's own step indexing (`probe::simulate_kc`). Returns
/// the per-step tip offsets (metres; index 0 = rest) for
/// `chain` and the tip position at t = 0.5 s (drive peak).
fn driven_offsets(chain: &str) -> (Vec<f64>, [f64; 3]) {
    let adapted = adapt(&fixture_sidecar(), &fixture_glb()).expect("fixture adapts");
    let rest = adapted
        .rests
        .iter()
        .find(|r| r.chain_name == chain)
        .expect("chain rest")
        .clone();
    let tip_rest = *rest.rest_positions.last().expect("tip");
    let mut world = SpringWorld::new(adapted.payload.clone(), &adapted.rests, CALIBRATION_RATE_HZ)
        .expect("world builds");
    let anchors = static_anchors();
    let mut offsets = Vec::with_capacity(480 * 7 + 1);
    offsets.push(0.0);
    let mut tip_at_half = tip_rest;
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
        offsets.push(tip_travel(&world, chain, tip_rest));
        if step == 240 {
            tip_at_half = *world
                .chain_positions(chain)
                .expect("chain exists")
                .last()
                .expect("tip");
        }
    }
    (offsets, tip_at_half)
}

/// The authoring probe's settle definition, applied to a
/// per-step offset series (probe.rs): the earliest t >= drive
/// end from which the offset stays within 5 mm of rest.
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

/// The authoring oracle's tip position at t = 0.5 s.
/// `probe::simulate` returns travel and settle only, so this
/// mirrors its integration (k = omega^2, c = 2 * zeta *
/// omega, semi-implicit Euler at 480 Hz, target = rest
/// rotated about the pivot by phi(t)) for the first 240
/// steps to expose the trajectory point the direction check
/// compares against. The figure gate itself uses the real
/// `simulate`.
fn oracle_tip_at_half_s(chain: &str) -> ([f64; 3], [f64; 3]) {
    let adapted = adapt(&fixture_sidecar(), &fixture_glb()).expect("fixture adapts");
    let comp = adapted
        .report
        .components
        .iter()
        .find(|c| c.name == chain)
        .expect("component");
    let rest = adapted
        .rests
        .iter()
        .find(|r| r.chain_name == chain)
        .expect("chain rest")
        .clone();
    let tip_rest = *rest.rest_positions.last().expect("tip");
    let pivot = rest.anchor_rest;
    let (k, c) = (
        comp.tip_omega_rad_s * comp.tip_omega_rad_s,
        2.0 * comp.zeta * comp.tip_omega_rad_s,
    );
    let dt = 1.0 / 480.0;
    let (mut x, mut v) = (tip_rest, [0.0f64; 3]);
    for step in 1..=240usize {
        let t = step as f64 * dt;
        let phi = 0.35 * (2.0 * std::f64::consts::PI * 0.5 * t).sin();
        let rel = [
            tip_rest[0] - pivot[0],
            tip_rest[1] - pivot[1],
            tip_rest[2] - pivot[2],
        ];
        let (sn, cs) = phi.sin_cos();
        let target = [
            pivot[0] + rel[0],
            pivot[1] + rel[1] * cs - rel[2] * sn,
            pivot[2] + rel[1] * sn + rel[2] * cs,
        ];
        for i in 0..3 {
            let a = -k * (x[i] - target[i]) - c * v[i];
            v[i] += a * dt;
            x[i] += v[i] * dt;
        }
    }
    (x, tip_rest)
}

/// The probe gate, discharged form: the authoring probe's
/// rotational drive, run through the adapter + springs v2's
/// orientation channel, reproduces the authoring oracle's
/// figures on the same geometry.
///
/// Tolerances, stated in advance (lane record, "V2 lane
/// addendum" — written before any v2 figure was measured):
/// the oracle is a translational spring on the tip point;
/// springs is angular per segment over a series chain whose
/// segment omegas differ from the tip's (base slower, mid
/// faster) and whose damping is envelope-matched, not
/// trajectory-matched. Travel: within +/-25% of the oracle.
/// Settle (the oracle's own 5 mm-band definition): within
/// [0.5x, 2.0x] of the oracle. Direction at drive peak
/// (t = 0.5 s): the springs tip's displacement must agree in
/// sign with the oracle tip's on its dominant component, and
/// the tip-to-tip distance must be <= 0.6x the oracle travel
/// (magnitude alone cannot catch a conjugated or wrong-axis
/// rotation; this can).
#[test]
fn probe_drive_reproduces_oracle_figures_through_springs_v2() {
    let adapted = adapt(&fixture_sidecar(), &fixture_glb()).expect("fixture adapts");
    for comp in &adapted.report.components {
        let rest = adapted
            .rests
            .iter()
            .find(|r| r.chain_name == comp.name)
            .expect("chain rest")
            .clone();
        let tip_rest = *rest.rest_positions.last().expect("tip");
        let oracle =
            sec_probe::simulate(tip_rest, rest.anchor_rest, comp.tip_omega_rad_s, comp.zeta);
        let oracle_settle = oracle.settle_s.expect("oracle settles");
        let (offsets, _) = driven_offsets(&comp.name);
        let travel_mm = offsets.iter().copied().fold(0.0, f64::max) * 1000.0;
        let settle = settle_from_offsets(&offsets).expect("springs path settles within the run");
        eprintln!(
            "probe gate {}: springs travel {travel_mm:.2} mm vs oracle {:.2} mm; \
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
    }
    // Direction at drive peak, HairLock (the chain of record).
    let (_, tip_s) = driven_offsets("HairLock");
    let (tip_o, tip_rest) = oracle_tip_at_half_s("HairLock");
    let d_s = [
        tip_s[0] - tip_rest[0],
        tip_s[1] - tip_rest[1],
        tip_s[2] - tip_rest[2],
    ];
    let d_o = [
        tip_o[0] - tip_rest[0],
        tip_o[1] - tip_rest[1],
        tip_o[2] - tip_rest[2],
    ];
    let dom = (0..3)
        .max_by(|&a, &b| d_o[a].abs().partial_cmp(&d_o[b].abs()).expect("finite"))
        .expect("component");
    assert!(
        d_o[dom].abs() > 0.01,
        "oracle tip must be well off rest at drive peak, dominant component {} m",
        d_o[dom]
    );
    assert!(
        d_s[dom].signum() == d_o[dom].signum() && d_s[dom].abs() > 0.005,
        "springs tip must displace the same way as the oracle's on the dominant component:          springs {d_s:?} vs oracle {d_o:?}"
    );
    let oracle = sec_probe::simulate(
        tip_rest,
        adapted
            .rests
            .iter()
            .find(|r| r.chain_name == "HairLock")
            .expect("rest")
            .anchor_rest,
        adapted.report.components[0].tip_omega_rad_s,
        adapted.report.components[0].zeta,
    );
    let tip_gap = ((tip_s[0] - tip_o[0]).powi(2)
        + (tip_s[1] - tip_o[1]).powi(2)
        + (tip_s[2] - tip_o[2]).powi(2))
    .sqrt();
    assert!(
        tip_gap <= 0.6 * oracle.travel_mm / 1000.0,
        "tip-to-tip distance at drive peak {tip_gap} m exceeds 0.6x oracle travel {} mm",
        oracle.travel_mm
    );
    // Undriven control: the same world through the v1
    // position-only path under the probe's (position-static)
    // drive still reads exactly zero — the channel, not some
    // incidental motion, carries the response above.
    let mut world = SpringWorld::new(adapted.payload.clone(), &adapted.rests, CALIBRATION_RATE_HZ)
        .expect("world builds");
    let anchors = static_anchors();
    let hair_rest = *adapted
        .rests
        .iter()
        .find(|r| r.chain_name == "HairLock")
        .expect("rest")
        .rest_positions
        .last()
        .expect("tip");
    let mut max_travel = 0.0f64;
    for _ in 0..(480 * 7) {
        world.step(&anchors);
        max_travel = max_travel.max(tip_travel(&world, "HairLock", hair_rest));
    }
    assert_eq!(
        max_travel, 0.0,
        "the v1 path must still read exactly zero under the rotational drive"
    );
}

/// One driven run's checkpoints: state hashes plus the
/// final positions of every chain.
type DrivenRun = (Vec<String>, Vec<(String, Vec<[f64; 3]>)>);

#[test]
fn twin_run_determinism_under_orientation_drive() {
    let run = || -> DrivenRun {
        let adapted = adapt(&fixture_sidecar(), &fixture_glb()).expect("fixture adapts");
        let mut world =
            SpringWorld::new(adapted.payload.clone(), &adapted.rests, CALIBRATION_RATE_HZ)
                .expect("world builds");
        let anchors = static_anchors();
        let mut hashes = Vec::new();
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
            if step % 60 == 0 {
                hashes.push(world.state_hash());
            }
        }
        (hashes, world.all_positions())
    };
    let (h1, p1) = run();
    let (h2, p2) = run();
    assert_eq!(
        h1, h2,
        "driven twin runs must be hash-equal at every checkpoint"
    );
    assert_eq!(p1, p2, "driven twin runs must end position-identical");
}

#[test]
fn zero_stiffness_control_reads_zero() {
    // The authoring oracle's own planted control, re-verified
    // through this battery: zero stiffness and zero damping
    // produce exactly zero travel (no phantom motion in the
    // model of record).
    let rest = [0.0, 1.60, hair_z3()];
    let pivot = [0.0, 1.60, 0.0];
    let outcome = sec_probe::simulate_kc(rest, pivot, 0.0, 0.0);
    assert_eq!(outcome.travel_mm, 0.0);
    // Positive control alongside: the derived parameters do
    // respond.
    let live = sec_probe::simulate(rest, pivot, (9.81f64 / (CONN_HAIR_2 / 1000.0)).sqrt(), 0.25);
    assert!(
        live.travel_mm > 50.0,
        "positive control must respond, got {} mm",
        live.travel_mm
    );
}

// ----------------------------------------------------------------
// Adversarial half
// ----------------------------------------------------------------

fn expect_code(result: Result<torogao_secondary_springs::Adapted, AdapterError>, code: &str) {
    match result {
        Ok(_) => panic!("expected refusal {code}, but the document adapted"),
        Err(e) => assert_eq!(e.code, code, "wrong refusal code: {e}"),
    }
}

#[test]
fn refused_documents() {
    let glb = fixture_glb();
    let good = fixture_sidecar();
    // Truncated.
    expect_code(adapt(&good[..good.len() / 2], &glb), TG_S2S_DOCUMENT);
    // Garbage.
    expect_code(adapt(b"this is not a sidecar", &glb), TG_S2S_DOCUMENT);
    // Wrong format stamp.
    let mut doc: Value = serde_json::from_slice(&good).unwrap();
    doc["format"] = json!("torogao-secondary-motion/2");
    expect_code(
        adapt(&serde_json::to_vec(&doc).unwrap(), &glb),
        TG_S2S_DOCUMENT,
    );
    // Missing components field.
    let mut doc: Value = serde_json::from_slice(&good).unwrap();
    doc.as_object_mut().unwrap().remove("components");
    expect_code(
        adapt(&serde_json::to_vec(&doc).unwrap(), &glb),
        TG_S2S_DOCUMENT,
    );
}

#[test]
fn sim_not_claimed_refused() {
    let mut doc: Value = serde_json::from_slice(&fixture_sidecar()).unwrap();
    doc["sim_claimed"] = json!(false);
    expect_code(
        adapt(&serde_json::to_vec(&doc).unwrap(), &fixture_glb()),
        TG_S2S_NOT_SIM_CLAIMED,
    );
}

#[test]
fn foreign_solver_refused() {
    let mut doc: Value = serde_json::from_slice(&fixture_sidecar()).unwrap();
    doc["solver"] = json!("someone-elses-solver/9");
    expect_code(
        adapt(&serde_json::to_vec(&doc).unwrap(), &fixture_glb()),
        TG_S2S_DIALECT,
    );
}

#[test]
fn connection_value_domain_refused() {
    let glb = fixture_glb();
    for bad in [-5.0, 0.0] {
        let mut doc: Value = serde_json::from_slice(&fixture_sidecar()).unwrap();
        doc["components"][0]["connection_distances_mm"][1] = json!(bad);
        expect_code(
            adapt(&serde_json::to_vec(&doc).unwrap(), &glb),
            TG_S2S_DOCUMENT,
        );
    }
    // A JSON number beyond f64 range in the raw text. Built
    // by hand so the literal is guaranteed present (the
    // serialised fixture's float spelling is not).
    let raw = concat!(
        "{\"format\":\"torogao-secondary-motion/1\",\"name\":\"raw\",",
        "\"solver\":\"torogao-secondary pendulum-chain/1\",\"sim_claimed\":true,",
        "\"components\":[{\"name\":\"HairLock\",\"kind\":\"spring\",",
        "\"root_bone\":\"mixamorig:Head\",",
        "\"bone_chain\":[\"sec:HairLock_1\",\"sec:HairLock_2\",\"sec:HairLock_3\"],",
        "\"attribute_classes\":[\"move\"],",
        "\"connection_distances_mm\":[157.655_479_470_248_2,1e999]}],",
        "\"colliders\":[{\"name\":\"col:Neck\",\"shape\":\"sphere\",",
        "\"bone\":\"mixamorig:Head\",\"radius_mm\":67.32}]}"
    );
    assert!(raw.contains("1e999"));
    expect_code(adapt(raw.as_bytes(), &glb), TG_S2S_DOCUMENT);
}

#[test]
fn out_of_band_mapping_refused() {
    // Tip segment of 2 mm: derived stiffness
    // 9.81 / (22 * 0.002) = 222.95, beyond the springs band —
    // refused by name, never clamped. GLB geometry agrees
    // with the sidecar, so this is the band refusal, not the
    // geometry disagreement.
    let glb = glb_bytes(&[
        ("mixamorig:Hips", [0.0, 1.05, 0.0]),
        ("mixamorig:Head", [0.0, 1.60, 0.0]),
        ("sec:HairLock_1", [0.0, 1.60, -0.160]),
        ("sec:HairLock_2", [0.0, 1.60, hair_z2()]),
        ("sec:HairLock_3", [0.0, 1.60, hair_z2() - 0.002]),
        ("sec:Skirt0_1", [0.0, 0.95, 0.0]),
        ("sec:Skirt0_2", [0.0, 0.95 - CONN_SKIRT_1 / 1000.0, 0.0]),
    ]);
    let mut doc: Value = serde_json::from_slice(&fixture_sidecar()).unwrap();
    doc["components"][0]["connection_distances_mm"][1] = json!(2.0);
    expect_code(
        adapt(&serde_json::to_vec(&doc).unwrap(), &glb),
        TG_S2S_PARAM_BAND,
    );
}

#[test]
fn geometry_disagreement_refused() {
    // Sidecar declares a tip connection 1 mm longer than the
    // GLB's geometry: the pair is not the authored pair.
    let mut doc: Value = serde_json::from_slice(&fixture_sidecar()).unwrap();
    doc["components"][0]["connection_distances_mm"][1] = json!(CONN_HAIR_2 + 1.0);
    expect_code(
        adapt(&serde_json::to_vec(&doc).unwrap(), &fixture_glb()),
        TG_S2S_GEOMETRY_DISAGREE,
    );
}

#[test]
fn missing_bone_refused() {
    let mut doc: Value = serde_json::from_slice(&fixture_sidecar()).unwrap();
    doc["components"][0]["bone_chain"][2] = json!("sec:Ghost_1");
    expect_code(
        adapt(&serde_json::to_vec(&doc).unwrap(), &fixture_glb()),
        TG_S2S_BINDING,
    );
}

#[test]
fn single_bone_component_refused() {
    let sidecar = sidecar_bytes(
        json!([
            {"name": "Solo", "kind": "spring", "root_bone": "mixamorig:Head",
             "bone_chain": ["sec:HairLock_1"],
             "attribute_classes": ["move"],
             "connection_distances_mm": []},
        ]),
        fixture_colliders(),
    );
    expect_code(adapt(&sidecar, &fixture_glb()), TG_S2S_BINDING);
}

#[test]
fn duplicate_node_names_refused() {
    let glb = glb_bytes(&[
        ("mixamorig:Hips", [0.0, 1.05, 0.0]),
        ("mixamorig:Head", [0.0, 1.60, 0.0]),
        ("sec:HairLock_1", [0.0, 1.60, -0.160]),
        ("sec:HairLock_1", [0.0, 1.60, -0.170]),
        ("sec:HairLock_2", [0.0, 1.60, hair_z2()]),
        ("sec:HairLock_3", [0.0, 1.60, hair_z3()]),
        ("sec:Skirt0_1", [0.0, 0.95, 0.0]),
        ("sec:Skirt0_2", [0.0, 0.95 - CONN_SKIRT_1 / 1000.0, 0.0]),
    ]);
    expect_code(adapt(&fixture_sidecar(), &glb), TG_S2S_BINDING);
}
