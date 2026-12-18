//! Battery for `grammar` (AN2): per-class synthetic examples
//! and round trips, the admission-independence invariants,
//! and the planted controls of the reading of record —
//! pure delay (tone + broadband), the RK4 scalar follower
//! across regimes including gravity — ported from the
//! lag-reading study (`secondary-motion-lag-reading-
//! 20261216`, PRESENT `bc471295…`), whose tolerances are
//! declared there and reused here: corr readings recover
//! within ±1.5 frames, the sine-fit witness within
//! ±1.0 frame of the analytic physical lag.

use std::f64::consts::TAU;

use motion_scene_core::grammar::{
    CensusBuilder, ChannelClass, ChannelSeries, ExpressionSet, GrammarCensus, LagReadability,
    SpringSetRow, SwapEvent, classify_channel, measure_response, seco_position, sine_fit_phase,
};

const FS: f64 = 60.0;

fn series(name: &str, region: Option<&str>, values: Vec<f64>) -> ChannelSeries {
    ChannelSeries {
        name: name.into(),
        region: region.map(str::to_string),
        values,
    }
}

// ----------------------------------------------------------------
// Per-class synthetic examples.
// ----------------------------------------------------------------

#[test]
fn grammar_held_pose_exact() {
    let v = classify_channel(&vec![0.375; 240]);
    assert_eq!(v.class, ChannelClass::HeldPose);
    assert_eq!(v.confidence, 1.0);
    assert_eq!(v.levels, 1);
}

#[test]
fn grammar_held_pose_within_tolerance() {
    let vals: Vec<f64> = (0..240)
        .map(|i| 0.375 + if i % 2 == 0 { 5e-7 } else { -5e-7 })
        .collect();
    let v = classify_channel(&vals);
    assert_eq!(v.class, ChannelClass::HeldPose);
    assert_eq!(v.confidence, 0.95);
}

#[test]
fn grammar_step_ticks_and_levels_exact() {
    let mut vals = Vec::new();
    vals.extend(vec![0.0; 12]);
    vals.extend(vec![0.5; 12]);
    vals.extend(vec![0.25; 12]);
    vals.extend(vec![0.5; 12]);
    let v = classify_channel(&vals);
    assert_eq!(v.class, ChannelClass::Step);
    assert_eq!(v.ticks, 3);
    assert_eq!(v.levels, 3);
    // The tick frames are the samples as given: no
    // interpolation is performed or implied by the class.
    assert_eq!(v.margin, 0.0);
}

#[test]
fn grammar_single_spike_is_a_step_pair_not_a_hold() {
    let mut vals = vec![0.0; 120];
    vals[60] = 1.0;
    let v = classify_channel(&vals);
    assert_eq!(v.class, ChannelClass::Step);
    assert_eq!(v.ticks, 2);
    assert_eq!(v.levels, 2);
}

#[test]
fn grammar_continuous_sine() {
    let vals: Vec<f64> = (0..240)
        .map(|i| (TAU * 0.8 * i as f64 / FS).sin() * 0.4)
        .collect();
    let v = classify_channel(&vals);
    assert_eq!(v.class, ChannelClass::Continuous);
}

#[test]
fn grammar_dense_staircase_is_continuous() {
    // A ramp whose every successive step exceeds HELD_TOL
    // has no run of length >= 2 anywhere: at this sampling
    // it is a curve, not a step channel.
    let vals: Vec<f64> = (0..240).map(|i| i as f64 * 2e-6).collect();
    let v = classify_channel(&vals);
    assert_eq!(v.class, ChannelClass::Continuous);
}

#[test]
fn grammar_unclassified_too_short() {
    let v = classify_channel(&[0.0, 1.0, 0.0]);
    assert_eq!(v.class, ChannelClass::Unclassified);
    assert_eq!(v.reason, Some("too_short"));
}

#[test]
fn grammar_unclassified_non_finite() {
    let mut vals = vec![0.25; 64];
    vals[10] = f64::NAN;
    let v = classify_channel(&vals);
    assert_eq!(v.class, ChannelClass::Unclassified);
    assert_eq!(v.reason, Some("non_finite_sample"));
}

#[test]
fn grammar_unclassified_drift_within_runs() {
    // Two treads, each drifting 5e-7/sample (successive
    // diffs under HELD_TOL, cumulative drift 4e-4, inside
    // (HELD_TOL, STEP_DRIFT_TOL]), joined by one tick.
    let mut vals: Vec<f64> = (0..800).map(|i| i as f64 * 5e-7).collect();
    vals.extend((0..800).map(|i| 1.0 + i as f64 * 5e-7));
    let v = classify_channel(&vals);
    assert_eq!(v.class, ChannelClass::Unclassified);
    assert_eq!(v.reason, Some("drift_within_runs"));
}

// ----------------------------------------------------------------
// Census accounting, regions, round trips.
// ----------------------------------------------------------------

fn synthetic_census() -> GrammarCensus {
    let mut b = CensusBuilder::new();
    let hair: Vec<f64> = (0..240)
        .map(|i| (TAU * 0.8 * i as f64 / FS).sin() * 0.4)
        .collect();
    b.add_clip(&[
        series("torso", Some("torso"), vec![0.1; 240]),
        series("hair_a", Some("hair"), hair),
        series("hair_b", Some("hair"), vec![-0.2; 240]),
    ])
    .unwrap();
    let mut step = Vec::new();
    step.extend(vec![0.0; 60]);
    step.extend(vec![1.0; 60]);
    b.add_clip(&[series("mouth", Some("mouth"), step)]).unwrap();
    b.add_expression_set(&ExpressionSet {
        name: "face".into(),
        channels: vec![
            series("smile", None, vec![0.0; 120]),
            series("blink", None, vec![0.0; 120]),
            series("jaw", None, {
                let mut s = Vec::new();
                s.extend(vec![0.0; 60]);
                s.extend(vec![0.7; 60]);
                s
            }),
        ],
    })
    .unwrap();
    b.add_swap(&SwapEvent {
        clip: "clip_a".into(),
        at_frame: 30,
        from: "model_x".into(),
        to: "model_y".into(),
    })
    .unwrap();
    b.add_swap(&SwapEvent {
        clip: "clip_a".into(),
        at_frame: 90,
        from: "model_y".into(),
        to: "model_x".into(),
    })
    .unwrap();
    b.add_swap(&SwapEvent {
        clip: "clip_b".into(),
        at_frame: 12,
        from: "model_x".into(),
        to: "model_z".into(),
    })
    .unwrap();
    b.add_spring_row(SpringSetRow {
        source: "banked".into(),
        sets: 6,
        parameter_groups: 6,
        omega_min: None,
        omega_max: None,
        zeta_min: None,
        zeta_max: None,
        single_particle_evaluated: 6,
        single_particle_admitted: 6,
        chain_evaluated: 6,
        chain_admitted: 0,
        provenance: "WS3 banked accounting (synthetic mirror)".into(),
    })
    .unwrap();
    b.finish()
}

#[test]
fn census_accounting_regions_and_round_trip() {
    let c = synthetic_census();
    assert_eq!(c.clips_examined, 2);
    assert_eq!(c.channels_examined, 4);
    assert_eq!(
        c.held + c.step + c.continuous + c.unclassified,
        c.channels_examined
    );
    assert_eq!(c.held, 2);
    assert_eq!(c.step, 1);
    assert_eq!(c.continuous, 1);
    assert_eq!(c.ticks_total, 1);
    let hair = c.regions.iter().find(|r| r.region == "hair").unwrap();
    assert_eq!((hair.examined, hair.held, hair.continuous), (2, 1, 1));
    assert_eq!(c.expression_sets, 1);
    assert_eq!(c.expression_channels, 3);
    assert_eq!(c.expression_held, 2);
    assert_eq!(c.expression_names, 3);
    assert_eq!(c.swap_events, 3);
    assert_eq!(c.swap_clips, 2);
    // Round trip: canonical bytes parse back to the same
    // census, and re-canonicalise byte-identically.
    let bytes = c.canonical_bytes();
    let back = GrammarCensus::from_bytes(&bytes).unwrap();
    assert_eq!(back, c);
    assert_eq!(back.canonical_bytes(), bytes);
    assert_eq!(back.sha256_hex(), c.sha256_hex());
}

#[test]
fn census_document_is_field_strict() {
    let c = synthetic_census();
    let mut doc: serde_json::Value = serde_json::from_slice(&c.canonical_bytes()).unwrap();
    doc.as_object_mut()
        .unwrap()
        .insert("surprise".into(), serde_json::Value::from(1));
    let bytes = serde_json::to_vec(&doc).unwrap();
    let err = GrammarCensus::from_bytes(&bytes).unwrap_err();
    assert_eq!(err.code, "TG-SECM-021");
}

#[test]
fn census_document_rejects_broken_accounting() {
    let c = synthetic_census();
    let mut doc: serde_json::Value = serde_json::from_slice(&c.canonical_bytes()).unwrap();
    doc.as_object_mut()
        .unwrap()
        .insert("held".into(), serde_json::Value::from(99));
    let bytes = serde_json::to_vec(&doc).unwrap();
    assert!(GrammarCensus::from_bytes(&bytes).is_err());
}

// ----------------------------------------------------------------
// Spring admission independence (the WS3 distinction).
// ----------------------------------------------------------------

#[test]
fn spring_admission_fields_are_independent() {
    // The WS3 shape: every single-particle fit admitted,
    // no chain admission. The row validates and the two
    // evidences round-trip exactly as supplied.
    let mut b = CensusBuilder::new();
    b.add_spring_row(SpringSetRow {
        source: "dynamicbone".into(),
        sets: 74,
        parameter_groups: 6,
        omega_min: None,
        omega_max: None,
        zeta_min: None,
        zeta_max: None,
        single_particle_evaluated: 6,
        single_particle_admitted: 6,
        chain_evaluated: 6,
        chain_admitted: 0,
        provenance: "WS3 shape (synthetic)".into(),
    })
    .unwrap();
    let c = b.finish();
    let row = &c.springs[0];
    assert_eq!(row.single_particle_admitted, 6);
    assert_eq!(row.chain_admitted, 0);
    let back = GrammarCensus::from_bytes(&c.canonical_bytes()).unwrap();
    assert_eq!(back.springs[0], row.clone());
}

#[test]
fn spring_row_rejects_inconsistent_admission() {
    let mut b = CensusBuilder::new();
    let err = b
        .add_spring_row(SpringSetRow {
            source: "magica".into(),
            sets: 4,
            parameter_groups: 1,
            omega_min: None,
            omega_max: None,
            zeta_min: None,
            zeta_max: None,
            single_particle_evaluated: 0,
            single_particle_admitted: 0,
            chain_evaluated: 2,
            chain_admitted: 3,
            provenance: "synthetic inconsistency".into(),
        })
        .unwrap_err();
    assert_eq!(err.code, "TG-SECM-023");
}

#[test]
fn census_document_has_no_derived_admission_field() {
    // A document that tries to express chain admission as
    // derived from the single-particle fit refuses
    // field-strict: the schema has no such field.
    let c = synthetic_census();
    let mut doc: serde_json::Value = serde_json::from_slice(&c.canonical_bytes()).unwrap();
    doc["springs"][0]
        .as_object_mut()
        .unwrap()
        .insert("chain_from_fit".into(), serde_json::Value::Bool(true));
    let bytes = serde_json::to_vec(&doc).unwrap();
    let err = GrammarCensus::from_bytes(&bytes).unwrap_err();
    assert_eq!(err.code, "TG-SECM-021");
}

// ----------------------------------------------------------------
// Planted controls of the reading of record (study ports).
// ----------------------------------------------------------------

fn sine_theta(amp: f64, f_hz: f64) -> impl Fn(f64) -> (f64, f64) {
    move |t: f64| {
        let w = TAU * f_hz;
        (amp * (w * t).sin(), amp * w * (w * t).cos())
    }
}

fn mix_theta(t: f64) -> (f64, f64) {
    let comps = [(0.8, 1.0, 0.0), (1.943, 0.6, 1.7), (0.317, 0.45, 4.1)];
    let mut th = 0.0;
    let mut thp = 0.0;
    for (f, a, p) in comps {
        let w = TAU * f;
        th += a * (w * t + p).sin();
        thp += a * w * (w * t + p).cos();
    }
    (0.28 * th, 0.28 * thp)
}

fn sampled(theta: &dyn Fn(f64) -> (f64, f64), frames: usize) -> Vec<f64> {
    (0..frames).map(|i| theta(i as f64 / FS).0).collect()
}

fn delayed(theta: &[f64], delay: usize) -> Vec<f64> {
    (0..theta.len())
        .map(|i| {
            if i >= delay {
                theta[i - delay]
            } else {
                theta[0]
            }
        })
        .collect()
}

/// Complex gain helpers for the closed-form truths.
type C = (f64, f64);

fn cdiv(a: C, b: C) -> C {
    let d = b.0 * b.0 + b.1 * b.1;
    ((a.0 * b.0 + a.1 * b.1) / d, (a.1 * b.0 - a.0 * b.1) / d)
}

fn gain_h(omega: f64, zeta: f64, gl: f64, om: f64) -> C {
    let num = (omega * omega, zeta * omega * om);
    let den = (omega * omega + gl - om * om, zeta * omega * om);
    cdiv(num, den)
}

/// The physical follower lag -arg(H)/Omega folded to
/// (-T/2, T/2].
fn physical_lag(omega: f64, zeta: f64, gl: f64, om: f64) -> f64 {
    let h = gain_h(omega, zeta, gl, om);
    let period = TAU / om;
    let mut lag = -h.1.atan2(h.0) / om;
    while lag <= -period / 2.0 {
        lag += period;
    }
    while lag > period / 2.0 {
        lag -= period;
    }
    lag
}

/// RK4 integration of the study's nonlinear scalar model
/// at dt = 1/4800, sampled at FS (study port).
fn rk4_follower(
    theta: &dyn Fn(f64) -> (f64, f64),
    omega: f64,
    zeta: f64,
    gl: f64,
    dur: f64,
) -> Vec<f64> {
    let dt = 1.0 / 4800.0;
    let steps = (dur / dt).round() as usize;
    let sample_every = (4800.0 / FS) as usize;
    let acc = |phi: f64, v: f64, t: f64| -> f64 {
        let (th, thp) = theta(t);
        omega * omega * (th - phi).sin() - gl * phi.sin() - zeta * omega * (v - thp)
    };
    let (mut phi, mut v) = (0.0f64, 0.0f64);
    let mut out = Vec::with_capacity((dur * FS) as usize + 1);
    for k in 0..=steps {
        let t = k as f64 * dt;
        if k % sample_every == 0 {
            out.push(phi);
        }
        if k == steps {
            break;
        }
        let k1p = v;
        let k1v = acc(phi, v, t);
        let k2p = v + k1v * dt / 2.0;
        let k2v = acc(phi + k1p * dt / 2.0, v + k1v * dt / 2.0, t + dt / 2.0);
        let k3p = v + k2v * dt / 2.0;
        let k3v = acc(phi + k2p * dt / 2.0, v + k2v * dt / 2.0, t + dt / 2.0);
        let k4p = v + k3v * dt;
        let k4v = acc(phi + k3p * dt, v + k3v * dt, t + dt);
        phi += dt / 6.0 * (k1p + 2.0 * k2p + 2.0 * k3p + k4p);
        v += dt / 6.0 * (k1v + 2.0 * k2v + 2.0 * k3v + k4v);
    }
    out
}

fn fr(x: f64) -> f64 {
    x * FS
}

#[test]
fn control_pure_delay_tone_exact() {
    // Study A0: a perfect follower with a planted pure
    // delay. The absolute reading returns the delay
    // exactly at both tone frequencies.
    for f_hz in [0.5, 1.0] {
        let theta = sampled(&sine_theta(0.4, f_hz), 1200);
        let phi = delayed(&theta, 4);
        let (_, corr, lag) = seco_position(&theta[120..], &phi[120..], FS).unwrap();
        assert!((fr(lag) - 4.0).abs() < 1e-9, "f={f_hz}: lag {} fr", fr(lag));
        assert!(corr > 0.999, "f={f_hz}: corr {corr}");
    }
}

#[test]
fn control_pure_delay_broadband() {
    // Study A1: planted 5 fr on the broadband mix; the
    // absolute reading returns +5.00 fr at corr 1.0000
    // (asserted within the corr tolerance of ±1.5 fr).
    let theta = sampled(&mix_theta, 3600);
    let phi = delayed(&theta, 5);
    let (_, corr, lag) = seco_position(&theta[120..], &phi[120..], FS).unwrap();
    assert!((fr(lag) - 5.0).abs() <= 1.5, "lag {} fr", fr(lag));
    assert!(corr >= 0.999, "corr {corr}");
}

#[test]
fn control_rk4_follower_recovers_planted_lag() {
    // Study A2: RK4 scalar follower, g = 0, at the study's
    // representative (omega, zeta). The sine-fit witness
    // matches the analytic physical lag within ±1.0 fr at
    // every tone; the absolute corr reading recovers
    // within ±1.5 fr at 0.5/1 Hz (2 Hz is period-aliased
    // for the corr form — the witness carries it, per W2).
    let (w, z) = (10.7615, 0.3786);
    for f_hz in [0.5, 1.0, 2.0] {
        let om = TAU * f_hz;
        let phi = rk4_follower(&sine_theta(0.3, f_hz), w, z, 0.0, 20.0);
        let theta = sampled(&sine_theta(0.3, f_hz), phi.len());
        let truth = physical_lag(w, z, 0.0, om);
        let (fit, _, _) = sine_fit_phase(&phi, om, FS, 120, 0);
        assert!(
            (fr(fit) - fr(truth)).abs() <= 1.0,
            "f={f_hz}: sine-fit {} fr vs analytic {} fr",
            fr(fit),
            fr(truth)
        );
        if f_hz < 2.0 {
            let (_, _, lag) = seco_position(&theta[120..], &phi[120..], FS).unwrap();
            assert!(
                (fr(lag) - fr(truth)).abs() <= 1.5,
                "f={f_hz}: corr lag {} fr vs analytic {} fr",
                fr(lag),
                fr(truth)
            );
        }
    }
}

#[test]
fn control_rk4_gravity_plumb_regime() {
    // Study A3: with g/L = 343.35 the node is plumb-pinned
    // below the crossover (2.95 Hz): fitted amplitude is
    // crushed, the physical phase is a small lead, and the
    // report declares the regime (W4) with the amplitude
    // ratio attached (W2 witness at the tone).
    let (w, z, gl) = (10.7615, 0.3786, 343.35);
    let f_hz = 2.0;
    let om = TAU * f_hz;
    let phi_full = rk4_follower(&sine_theta(0.3, f_hz), w, z, gl, 20.0);
    let theta_full = sampled(&sine_theta(0.3, f_hz), phi_full.len());
    let theta = theta_full[120..].to_vec();
    let phi = phi_full[120..].to_vec();
    let truth = physical_lag(w, z, gl, om);
    let (fit, amp, _) = sine_fit_phase(&phi, om, FS, 0, 120);
    assert!(
        (fr(fit) - fr(truth)).abs() <= 1.0,
        "sine-fit {} fr vs analytic {} fr",
        fr(fit),
        fr(truth)
    );
    assert!(amp / 0.3 < 0.45, "fitted amplitude ratio {}", amp / 0.3);
    let report = measure_response(&[theta], &[phi], FS, w, gl, [1.5, 2.5]).unwrap();
    assert!(
        report.regime.below_crossover,
        "crossover {} Hz",
        report.regime.crossover_hz
    );
    let node = &report.nodes[0];
    let ratio = node
        .fitted_amp_ratio
        .expect("tone-like driver carries the W2 witness");
    assert!(ratio < 0.45, "report amp ratio {ratio}");
    assert!(node.sine_fit_lag_s.is_some());
}

#[test]
fn response_w1_not_readable_on_deviation_shaped_pair() {
    // The deviation series of the gravity case at 0.5 Hz
    // has corr ~ 0.01 against the driver (study A3): read
    // as a response, W1 marks it NOT READABLE instead of
    // failing a lag band it cannot measure.
    let (w, z, gl) = (10.7615, 0.3786, 343.35);
    let phi_full = rk4_follower(&sine_theta(0.3, 0.5), w, z, gl, 20.0);
    let theta_full = sampled(&sine_theta(0.3, 0.5), phi_full.len());
    let theta = theta_full[120..].to_vec();
    let phi = phi_full[120..].to_vec();
    let delta: Vec<f64> = phi.iter().zip(theta.iter()).map(|(p, t)| p - t).collect();
    let report = measure_response(&[theta], &[delta], FS, w, gl, [0.4, 0.6]).unwrap();
    assert_eq!(report.readability, LagReadability::NotReadable);
    assert!(!report.nodes[0].readable);
    assert!(
        report.median_corr < 0.5,
        "median corr {}",
        report.median_corr
    );
}

#[test]
fn response_pure_delay_multinode_profile() {
    // W3: the per-node profile is reported, not only the
    // median. Three identical pure-delay nodes.
    let theta = sampled(&sine_theta(0.4, 1.0), 1200);
    let phi = delayed(&theta, 4);
    let thetas = vec![theta[120..].to_vec(); 3];
    let phis = vec![phi[120..].to_vec(); 3];
    let report = measure_response(&thetas, &phis, FS, 10.7615, 0.0, [0.9, 1.1]).unwrap();
    assert_eq!(report.nodes.len(), 3);
    assert!(report.nodes.iter().all(|n| n.readable));
    assert_eq!(report.readability, LagReadability::Readable);
    assert!((fr(report.median_lag_s) - 4.0).abs() < 1e-9);
    assert!(report.median_corr > 0.999);
    assert!(!report.regime.below_crossover);
}

#[test]
fn determinism_twin_byte_identical() {
    let a = synthetic_census();
    let b = synthetic_census();
    assert_eq!(a.canonical_bytes(), b.canonical_bytes());
    assert_eq!(a.sha256_hex(), b.sha256_hex());
    let theta = sampled(&sine_theta(0.4, 1.0), 1200);
    let phi = delayed(&theta, 4);
    let r1 = measure_response(
        std::slice::from_ref(&theta),
        std::slice::from_ref(&phi),
        FS,
        10.7615,
        0.0,
        [0.9, 1.1],
    )
    .unwrap();
    let r2 = measure_response(&[theta], &[phi], FS, 10.7615, 0.0, [0.9, 1.1]).unwrap();
    assert_eq!(r1, r2);
}
