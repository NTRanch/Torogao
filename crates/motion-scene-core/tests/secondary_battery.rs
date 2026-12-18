//! Rung R0/R1 battery for the authored secondary-motion layer.
//!
//! R0 gates: canonical round-trip byte-identity; malformed and
//! rule-breaking fragments refuse with named codes (the mapping
//! rule's refusal case first); distribution outliers warn, never
//! refuse. R1 gates: planted controls with analytically expected
//! envelopes (step overshoot, critical damping, undamped
//! persistence, sine phase lag), loop-mode semantics, strand
//! settle/lag/overshoot/collision behaviour, and twin-evaluation
//! determinism for both solvers. Corpus-scale determinism and the
//! prototype regression numbers are proven by the corpus gate
//! example (`examples/secondary_corpus_gate.rs`) against the
//! fluidity lane's extracted clip store; the numbers land in the
//! lane record.

use motion_scene_core::secondary::{
    AnticipationEvent, AuthoredBlock, CONVERSION_DIRECT, CONVERSION_MAGICA_V1, Chain, ChainNode,
    Collider, ConversionResolution, DepthCurve, DynamicBoneAuthored, InitialState, LoopMode,
    MagicaAuthored, SecondaryFragment, SolverBlock, SolverProfileRef, TG_SECM_CONVERSION_REQUIRED,
    TG_SECM_CONVERSION_UNKNOWN, TG_SECM_RESERVED, WindAuthored, resolve_conversion,
};
use motion_scene_core::secondary_solve::{
    Osc1dParams, Osc1dState, effective_solver_params, evaluate_osc1d_chain,
    evaluate_strand2d_chain, osc1d_track, osc1d_track_cycles,
};

const TAU: f64 = 2.0 * std::f64::consts::PI;

fn solver_block(omega: f64, zeta: f64) -> SolverBlock {
    SolverBlock {
        omega: DepthCurve::Constant(omega),
        zeta: DepthCurve::Constant(zeta),
        gravity: [0.0, -9.8, 0.0],
        wind: None,
        distance_weight: 1.0,
        bending_weight: 0.5,
        friction: 0.05,
        motion_max_distance: None,
        angle_restoration: None,
        angle_limit: None,
    }
}

fn node(name: &str, depth: f64, rest: [f64; 3]) -> ChainNode {
    ChainNode {
        name: name.into(),
        depth,
        rest,
        radius: 0.02,
    }
}

fn osc_fragment(chain: Chain) -> SecondaryFragment {
    SecondaryFragment {
        solver_profile: SolverProfileRef {
            id: "osc1d".into(),
            version: 1,
        },
        frame_rate_hz: 60.0,
        substeps: 4,
        constraint_iterations: 8,
        conversion: Some(CONVERSION_DIRECT.into()),
        chains: vec![chain],
        anticipation: Vec::new(),
    }
}

fn osc_chain() -> Chain {
    Chain {
        name: "hair_sway".into(),
        driver: "HairSway".into(),
        blend_weight: 1.0,
        nodes: vec![node("n0", 0.0, [0.0, 0.0, 0.0])],
        authored: None,
        solver: Some(solver_block(TAU * 2.0, 0.1)),
        colliders: Vec::new(),
        surface_thickness: 0.005,
        overshoot: None,
        initial_state: InitialState::Rest,
        loop_mode: LoopMode::Reset,
    }
}

fn magica_authored() -> AuthoredBlock {
    AuthoredBlock::Magica(MagicaAuthored {
        damping: DepthCurve::Constant(0.1),
        spring_power: DepthCurve::Keys(vec![(0.0, 0.03), (1.0, 0.01)]),
        radius: 0.02,
        gravity_scale: 5.0,
        gravity_direction: [0.0, -1.0, 0.0],
        wind: Some(WindAuthored {
            influence: 0.2,
            frequency: 1.0,
            turbulence: 1.0,
            direction: [1.0, 0.0, 0.0],
        }),
        distance: Some((0.5, 0.5)),
        bending_stiffness: None,
        angle_restoration: Some(DepthCurve::Keys(vec![(0.0, 1.0), (1.0, 0.0973)])),
        angle_limit: None,
        spring: Some((0.5, 1.0, 0.0)),
        motion_max_distance: None,
        update_mode: 10,
    })
}

fn full_fragment() -> SecondaryFragment {
    let mut frag = osc_fragment(osc_chain());
    // A second chain carrying the full authored surface.
    let mut authored_chain = osc_chain();
    authored_chain.name = "skirt_cloth".into();
    authored_chain.authored = Some(magica_authored());
    authored_chain.colliders = vec![
        Collider::Sphere {
            center: [0.0, 1.0, 0.0],
            radius: 0.18,
        },
        Collider::Capsule {
            center: [0.1, 0.9, 0.0],
            radius: 0.09,
            height: 0.4,
            direction: 1,
        },
    ];
    authored_chain.overshoot = Some(motion_scene_core::secondary::OvershootShaping {
        keys: vec![(0.0, 0.0), (0.12, 0.04), (0.3, 0.0)],
        clamp: 0.25,
    });
    frag.chains.push(authored_chain);
    let mut db_chain = osc_chain();
    db_chain.name = "tail_db".into();
    db_chain.authored = Some(AuthoredBlock::DynamicBone(DynamicBoneAuthored {
        damping: DepthCurve::Constant(0.166),
        elasticity: DepthCurve::Constant(0.09),
        stiffness: DepthCurve::Constant(0.15),
        inert: 0.0,
        radius: 0.002,
        update_rate_hz: 60.0,
    }));
    frag.chains.push(db_chain);
    frag.anticipation.push(AnticipationEvent {
        id: "ant_step".into(),
        target: "Spine".into(),
        onset_s: 1.2,
        lead_s: 0.15,
        counter_keys: vec![
            (0.0, 0.0, 0.0, 0.0),
            (0.075, -0.05, 0.0, 0.0),
            (0.15, 0.0, 0.0, 0.0),
        ],
        ease_profile: "hermite".into(),
        scale: 1.0,
    });
    frag
}

// ----------------------------------------------------------------
// R0 gates
// ----------------------------------------------------------------

#[test]
fn r0_round_trip_byte_identity() {
    let frag = full_fragment();
    let bytes = frag.canonical_bytes();
    let report = SecondaryFragment::from_bytes(&bytes).expect("round-trip parses");
    assert_eq!(report.fragment, frag);
    assert_eq!(
        report.fragment.canonical_bytes(),
        bytes,
        "re-serialisation drifts"
    );
    assert_eq!(report.sha256, frag.sha256_hex());
    // The two authored chains also carry solver blocks under
    // `direct`: exactly two "documentary" warnings, nothing else.
    assert_eq!(report.warnings.len(), 2, "warnings: {:?}", report.warnings);
    assert!(
        report.warnings.iter().all(|w| w.contains("documentary")),
        "warnings: {:?}",
        report.warnings
    );
}

#[test]
fn r0_authored_without_conversion_refuses() {
    // The mapping rule's refusal case (design §3): authored
    // values, no named conversion.
    let mut frag = osc_fragment(osc_chain());
    frag.conversion = None;
    frag.chains[0].authored = Some(magica_authored());
    let err = SecondaryFragment::from_bytes(&frag.canonical_bytes()).unwrap_err();
    assert_eq!(err.code, TG_SECM_CONVERSION_REQUIRED, "{err}");
    // And the solve entry refuses it too, even when the struct is
    // built programmatically, bypassing document validation.
    let chain = &frag.chains[0];
    let err = effective_solver_params(&frag, chain).unwrap_err();
    assert_eq!(err.code, TG_SECM_CONVERSION_REQUIRED, "{err}");
}

#[test]
fn r0_unknown_conversion_refuses() {
    let mut frag = osc_fragment(osc_chain());
    frag.conversion = Some("magica-v9".into());
    let err = SecondaryFragment::from_bytes(&frag.canonical_bytes()).unwrap_err();
    assert_eq!(err.code, TG_SECM_CONVERSION_UNKNOWN, "{err}");
    assert_eq!(
        resolve_conversion("magica-v9"),
        ConversionResolution::Unknown
    );
}

#[test]
fn r2_magica_v1_validates_and_evaluates() {
    // Rung R2 supersedes this test's R0 form (which asserted the
    // TG-SECM-012 refusal): magica-v1 is registered now, the
    // fragment validates, and evaluation derives its parameters
    // through the conversion. The full conversion battery —
    // analytic values, refusals, population envelopes — lives in
    // `tests/secondary_convert_battery.rs`.
    assert_eq!(
        resolve_conversion(CONVERSION_MAGICA_V1),
        ConversionResolution::MagicaV1
    );
    let mut frag = osc_fragment(osc_chain());
    frag.conversion = Some(CONVERSION_MAGICA_V1.into());
    frag.chains[0].authored = Some(magica_authored());
    frag.chains[0].solver = None;
    let report = SecondaryFragment::from_bytes(&frag.canonical_bytes()).expect("validates");
    let chain = &report.fragment.chains[0];
    let params = effective_solver_params(&report.fragment, chain).expect("converts");
    // The fixture: damping 0.1 constant, spring_power keys
    // (0 → 0.03, 1 → 0.01) at 60 Hz. Depth 0 converts through
    // the discrete-oscillator equivalence (see the convert
    // battery for the hand-computed values).
    let omega0 = params.omega.sample(0.0);
    assert!(
        (omega0 - 10.761518128143308).abs() / 10.761518128143308 < 1e-9,
        "{omega0}"
    );
    let targets = vec![0.0; 8];
    evaluate_osc1d_chain(&report.fragment, chain, &targets).expect("evaluates");
}

#[test]
fn r0_plane_collider_is_reserved_and_refuses() {
    let mut frag = osc_fragment(osc_chain());
    frag.chains[0].colliders = vec![Collider::Plane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    }];
    let err = SecondaryFragment::from_bytes(&frag.canonical_bytes()).unwrap_err();
    assert_eq!(err.code, TG_SECM_RESERVED, "{err}");
}

#[test]
fn r0_field_strict_unknown_key_refuses() {
    let frag = osc_fragment(osc_chain());
    let mut doc = frag.to_value();
    doc.as_object_mut()
        .unwrap()
        .insert("surprise".into(), serde_json::json!(1));
    let err = motion_scene_core::secondary::validate_fragment_document(&doc).unwrap_err();
    assert_eq!(
        err.code,
        motion_scene_core::secondary::TG_SECM_MALFORMED,
        "{err}"
    );
}

#[test]
fn r0_non_finite_number_refuses() {
    // 1e999 overflows f64; the document must refuse, not carry an
    // infinity into the solver.
    let text = r#"{"format":"torogao-secondary-motion/1","solver_profile":{"id":"osc1d","version":1},"frame_rate_hz":1e999,"substeps":4,"constraint_iterations":8,"conversion":"direct","chains":[],"anticipation":[]}"#;
    let err = SecondaryFragment::from_bytes(text.as_bytes()).unwrap_err();
    assert!(
        err.code == motion_scene_core::secondary::TG_SECM_MALFORMED
            || err.code == motion_scene_core::secondary::TG_SECM_RANGE,
        "{err}"
    );
}

#[test]
fn r0_distribution_outlier_warns_not_refuses() {
    let mut frag = osc_fragment(osc_chain());
    let base = match magica_authored() {
        AuthoredBlock::Magica(m) => m,
        _ => unreachable!(),
    };
    frag.chains[0].authored = Some(AuthoredBlock::Magica(MagicaAuthored {
        damping: DepthCurve::Constant(0.9), // outside D7 modes
        ..base
    }));
    let report =
        SecondaryFragment::from_bytes(&frag.canonical_bytes()).expect("warns, not refuses");
    assert!(
        report.warnings.iter().any(|w| w.contains("damping")),
        "warnings: {:?}",
        report.warnings
    );
}

#[test]
fn r0_profile_version_and_node_rules_refuse() {
    let mut frag = osc_fragment(osc_chain());
    frag.solver_profile.version = 99;
    let err = SecondaryFragment::from_bytes(&frag.canonical_bytes()).unwrap_err();
    assert_eq!(
        err.code,
        motion_scene_core::secondary::TG_SECM_PROFILE,
        "{err}"
    );
    // osc1d chains carry exactly one node.
    let mut frag = osc_fragment(osc_chain());
    frag.chains[0].nodes.push(node("n1", 1.0, [0.0, -0.1, 0.0]));
    let err = SecondaryFragment::from_bytes(&frag.canonical_bytes()).unwrap_err();
    assert_eq!(
        err.code,
        motion_scene_core::secondary::TG_SECM_STRUCTURE,
        "{err}"
    );
}

// ----------------------------------------------------------------
// R1 gates — osc1d planted controls (analytic envelopes)
// ----------------------------------------------------------------

fn analytic_step_peak(zeta: f64) -> f64 {
    // Overshoot fraction of a 2nd-order step response.
    (-std::f64::consts::PI * zeta / (1.0 - zeta * zeta).sqrt()).exp()
}

#[test]
fn r1_osc1d_step_overshoot_matches_analytic() {
    let (omega, zeta) = (TAU * 2.0, 0.1);
    let targets = vec![1.0; 240];
    let out = osc1d_track(
        &targets,
        &Osc1dParams {
            frame_dt: 1.0 / 60.0,
            omega,
            zeta,
            substeps: 4,
        },
        Osc1dState {
            value: 0.0,
            velocity: 0.0,
        },
    );
    let peak = out.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let expected = 1.0 + analytic_step_peak(zeta); // ≈ 1.729
    assert!(
        (peak - expected).abs() < 0.03,
        "peak {peak} vs analytic {expected}"
    );
    // Peak time ≈ π / (ω √(1−ζ²)) ≈ 0.2513 s ≈ frame 15.1.
    let peak_frame = out
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
        .map(|(i, _)| i)
        .unwrap();
    assert!((13..=17).contains(&peak_frame), "peak frame {peak_frame}");
    // Settles on the analytic envelope's schedule: the ring
    // decays as exp(−ζωt), so 2% of the target needs t ≈ 3.1 s;
    // at t=4 s the envelope is ≈0.7% (asserted with margin).
    let long = osc1d_track(
        &vec![1.0; 300],
        &Osc1dParams {
            frame_dt: 1.0 / 60.0,
            omega,
            zeta,
            substeps: 4,
        },
        Osc1dState {
            value: 0.0,
            velocity: 0.0,
        },
    );
    assert!((long[240] - 1.0).abs() < 0.02, "settle {}", long[240]);
}

#[test]
fn r1_osc1d_critical_damping_no_overshoot() {
    let targets = vec![1.0; 240];
    let out = osc1d_track(
        &targets,
        &Osc1dParams {
            frame_dt: 1.0 / 60.0,
            omega: TAU * 2.0,
            zeta: 1.0,
            substeps: 4,
        },
        Osc1dState {
            value: 0.0,
            velocity: 0.0,
        },
    );
    let peak = out.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(peak <= 1.0 + 1e-9, "critical damping overshot: {peak}");
    assert!((out[120] - 1.0).abs() < 0.01, "settle {}", out[120]);
}

#[test]
fn r1_osc1d_undamped_persists() {
    let targets = vec![1.0; 600];
    let out = osc1d_track(
        &targets,
        &Osc1dParams {
            frame_dt: 1.0 / 60.0,
            omega: TAU * 2.0,
            zeta: 0.0,
            substeps: 4,
        },
        Osc1dState {
            value: 0.0,
            velocity: 0.0,
        },
    );
    // Symplectic integration keeps the oscillation alive: in the
    // last second the response still swings ≥90% of the target
    // amplitude around it.
    let tail = &out[540..];
    let swing = tail.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        - tail.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(swing > 1.8, "undamped swing decayed: {swing}");
}

#[test]
fn r1_osc1d_sine_phase_lag_matches_analytic() {
    let fs = 60.0;
    let f_in = 0.5;
    let targets: Vec<f64> = (0..600)
        .map(|i| (TAU * f_in * (i as f64 / fs)).sin())
        .collect();
    let (omega, zeta) = (TAU * 2.0, 0.1);
    let out = osc1d_track(
        &targets,
        &Osc1dParams {
            frame_dt: 1.0 / fs,
            omega,
            zeta,
            substeps: 4,
        },
        Osc1dState {
            value: targets[0],
            velocity: 0.0,
        },
    );
    // Cross-correlate the steady-state tail to find the lag.
    let (a, b) = (&targets[300..], &out[300..]);
    let mut best_lag = 0i32;
    let mut best = f64::NEG_INFINITY;
    for lag in -30i32..=30 {
        let mut s = 0.0;
        let mut n = 0;
        for (i, &av) in a.iter().enumerate() {
            let j = i as i32 + lag;
            if j >= 0 && (j as usize) < b.len() {
                s += av * b[j as usize];
                n += 1;
            }
        }
        let c = s / f64::from(n);
        if c > best {
            best = c;
            best_lag = lag;
        }
    }
    // Analytic: r = 0.25, φ = atan2(2ζr, 1−r²) ≈ 0.0533 rad,
    // lag = φ / (2π f_in) ≈ 0.0170 s ≈ 1.02 frames.
    let lag_s = f64::from(best_lag) / fs;
    assert!(
        (lag_s - 0.0170).abs() <= 1.5 / fs,
        "lag {lag_s} s (frame {best_lag}) vs analytic 0.0170"
    );
}

#[test]
fn r1_osc1d_loop_modes() {
    let targets: Vec<f64> = vec![1.0; 60];
    let initial = Osc1dState {
        value: 0.0,
        velocity: 0.0,
    };
    let params = Osc1dParams {
        frame_dt: 1.0 / 60.0,
        omega: TAU * 2.0,
        zeta: 0.1,
        substeps: 4,
    };
    let reset = osc1d_track_cycles(&targets, 2, &params, initial, LoopMode::Reset);
    assert_eq!(
        &reset[..60],
        &reset[60..],
        "reset cycles must repeat exactly"
    );
    let carry = osc1d_track_cycles(&targets, 2, &params, initial, LoopMode::Carry);
    assert_ne!(
        &carry[..60],
        &carry[60..],
        "carry threads state across the boundary"
    );
    // Carry is continuous: no jump at the boundary beyond one
    // frame's ordinary movement.
    assert!((carry[60] - carry[59]).abs() < 0.05, "carry boundary jump");
    // Twin evaluation is byte-identical.
    let again = osc1d_track_cycles(&targets, 2, &params, initial, LoopMode::Carry);
    assert_eq!(carry, again);
}

#[test]
fn r1_osc1d_chain_evaluation_uses_spec_state() {
    let frag = osc_fragment(osc_chain());
    let chain = &frag.chains[0];
    // Rest initial state: value starts on the first target.
    let targets: Vec<f64> = (0..120).map(|i| (i as f64) / 120.0).collect();
    let out = evaluate_osc1d_chain(&frag, chain, &targets).expect("evaluates");
    assert_eq!(out.len(), 120);
    // The oscillator lags a ramp: mid-ramp output trails target.
    assert!(
        out[60] < targets[60],
        "no lag: {} vs {}",
        out[60],
        targets[60]
    );
    // Twin evaluation byte-identical.
    let out2 = evaluate_osc1d_chain(&frag, chain, &targets).expect("evaluates");
    assert_eq!(out, out2);
}

// ----------------------------------------------------------------
// R1 gates — strand2d planted controls
// ----------------------------------------------------------------

fn strand_fragment(zeta: f64, gravity: [f64; 3]) -> (SecondaryFragment, Chain) {
    let nodes: Vec<ChainNode> = (0..6)
        .map(|i| {
            node(
                &format!("n{i}"),
                f64::from(i) / 5.0,
                [0.0, -0.1 * f64::from(i), 0.0],
            )
        })
        .collect();
    let mut block = solver_block(TAU * 2.0, zeta);
    block.gravity = gravity;
    let chain = Chain {
        name: "strand".into(),
        driver: "Root".into(),
        blend_weight: 1.0,
        nodes,
        authored: None,
        solver: Some(block),
        colliders: Vec::new(),
        surface_thickness: 0.005,
        overshoot: None,
        initial_state: InitialState::Rest,
        loop_mode: LoopMode::Reset,
    };
    let frag = SecondaryFragment {
        solver_profile: SolverProfileRef {
            id: "strand2d".into(),
            version: 1,
        },
        frame_rate_hz: 60.0,
        substeps: 4,
        constraint_iterations: 8,
        conversion: Some(CONVERSION_DIRECT.into()),
        chains: vec![chain.clone()],
        anticipation: Vec::new(),
    };
    (frag, chain)
}

fn seg_lengths(frame: &[[f64; 2]]) -> Vec<f64> {
    frame
        .windows(2)
        .map(|w| {
            let dx = w[1][0] - w[0][0];
            let dy = w[1][1] - w[0][1];
            (dx * dx + dy * dy).sqrt()
        })
        .collect()
}

#[test]
fn r1_strand_hangs_and_settles() {
    let (frag, chain) = strand_fragment(1.0, [0.0, -9.8, 0.0]);
    let roots = vec![[0.0, 0.0]; 240];
    let out = evaluate_strand2d_chain(&frag, &chain, &roots).expect("evaluates");
    let last = &out[239];
    // Tip hangs below the root, near the rest length chain.
    assert!(last[5][1] < -0.45, "tip y {}", last[5][1]);
    for len in seg_lengths(last) {
        assert!((len - 0.1).abs() < 0.002, "segment {len} vs rest 0.1");
    }
    // Settled (Q-MICRO shape): the tip barely moves per frame at
    // the end — a held driver must not make the strand wander.
    let drift = (out[239][5][0] - out[209][5][0]).abs() + (out[239][5][1] - out[209][5][1]).abs();
    assert!(drift < 1e-4, "tip drift over last 30 frames: {drift}");
}

#[test]
fn r1_strand_root_step_overshoots_then_settles() {
    // Gravity on: the strand hangs, the root steps sideways, the
    // strand swings like a pendulum past its new hang point and
    // settles onto it. (A step is transmitted within a frame by
    // stiff projection — lag is a finite-bandwidth property and
    // is planted separately, in the sine control below.)
    let (frag, chain) = strand_fragment(0.1, [0.0, -9.8, 0.0]);
    let roots: Vec<[f64; 2]> = (0..360)
        .map(|i| if i < 30 { [0.0, 0.0] } else { [0.5, 0.0] })
        .collect();
    let out = evaluate_strand2d_chain(&frag, &chain, &roots).expect("evaluates");
    // Overshoot: the tip swings past its final hang x (0.5).
    let tip_max = out
        .iter()
        .map(|f| f[5][0])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(tip_max > 0.6, "no pendulum overshoot: tip max {tip_max}");
    // Settles onto the translated hang pose.
    let last = &out[359];
    assert!(
        (last[5][0] - 0.5).abs() < 0.02,
        "tip settle x {}",
        last[5][0]
    );
    assert!(
        (last[5][1] + 0.5).abs() < 0.02,
        "tip settle y {}",
        last[5][1]
    );
}

#[test]
fn r1_strand_sine_driver_lag_grows_with_damping() {
    // Driver-coupled lag, the Q-SECO-shaped planted control: a
    // hanging strand whose root sways sinusoidally at 0.5 Hz.
    // The tip follows with a positive phase lag that grows with
    // ζ. (Measured on the reference build: 6 frames at ζ=0.1,
    // 14 frames at ζ=0.3; asserted with wide margins.)
    let tip_lag = |zeta: f64| -> i32 {
        let (frag, chain) = strand_fragment(zeta, [0.0, -9.8, 0.0]);
        let roots: Vec<[f64; 2]> = (0..600)
            .map(|i| [0.2 * (TAU * 0.5 * (i as f64 / 60.0)).sin(), 0.0])
            .collect();
        let out = evaluate_strand2d_chain(&frag, &chain, &roots).expect("evaluates");
        let mut best_lag = 0i32;
        let mut best = f64::NEG_INFINITY;
        for lag in -30i32..=30 {
            let mut s = 0.0;
            let mut n = 0;
            for (i, r) in roots.iter().enumerate().take(600).skip(300) {
                let j = i as i32 + lag;
                if j >= 0 && (j as usize) < 600 {
                    s += r[0] * out[j as usize][5][0];
                    n += 1;
                }
            }
            let c = s / f64::from(n);
            if c > best {
                best = c;
                best_lag = lag;
            }
        }
        best_lag
    };
    let lag_low = tip_lag(0.1);
    let lag_high = tip_lag(0.3);
    assert!(
        (3..=12).contains(&lag_low),
        "lag at zeta=0.1: {lag_low} frames"
    );
    assert!(
        lag_high > lag_low,
        "lag must grow with damping: {lag_high} (0.3) vs {lag_low} (0.1)"
    );
}

#[test]
fn r1_strand_collider_excludes_nodes() {
    let (mut frag, mut chain) = strand_fragment(1.0, [0.0, -9.8, 0.0]);
    // A sphere sitting on the strand's fall line.
    chain.colliders = vec![Collider::Sphere {
        center: [0.0, -0.3, 0.0],
        radius: 0.12,
    }];
    frag.chains[0] = chain.clone();
    let roots = vec![[0.0, 0.0]; 240];
    let out = evaluate_strand2d_chain(&frag, &chain, &roots).expect("evaluates");
    for (fi, frame) in out.iter().enumerate() {
        for (ni, p) in frame.iter().enumerate().skip(1) {
            let dx = p[0];
            let dy = p[1] + 0.3;
            let d = (dx * dx + dy * dy).sqrt();
            assert!(
                d >= 0.12 + 0.02 - 1e-6,
                "frame {fi} node {ni} inside collider: d={d}"
            );
        }
    }
}

#[test]
fn r1_strand_determinism_twin_evaluation() {
    let (frag, chain) = strand_fragment(0.1, [0.0, -9.8, 0.0]);
    let roots: Vec<[f64; 2]> = (0..180)
        .map(|i| {
            let t = i as f64 / 60.0;
            [0.2 * (TAU * 0.5 * t).sin(), 0.05 * (TAU * t).sin()]
        })
        .collect();
    let a = evaluate_strand2d_chain(&frag, &chain, &roots).expect("evaluates");
    let b = evaluate_strand2d_chain(&frag, &chain, &roots).expect("evaluates");
    assert_eq!(a, b, "twin evaluation diverged");
    // And the strand actually responds to the driver (it is not
    // a static rest pose): the tip leaves its rest position.
    let tip_rest = [roots[0][0], roots[0][1] - 0.5];
    let moved = a.iter().any(|f| {
        let dx = f[5][0] - tip_rest[0];
        let dy = f[5][1] - tip_rest[1];
        (dx * dx + dy * dy).sqrt() > 0.02
    });
    assert!(moved, "tip never responded to the driver");
}

#[test]
fn r3_chain3d_refuses_in_the_osc1d_solver() {
    // Supersedes r1_chain3d_refuses_until_r3 (named in the R3
    // record): chain3d no longer refuses as a profile — rung R3
    // implements it in secondary_chain3d — but the osc1d solver
    // still refuses it by name. The chain3d battery carries the
    // positive evaluation.
    let mut frag = osc_fragment(osc_chain());
    frag.solver_profile.id = "chain3d".into();
    frag.chains[0].nodes.push(node("n1", 1.0, [0.0, -0.1, 0.0]));
    let targets = vec![0.0; 4];
    let err = evaluate_osc1d_chain(&frag, &frag.chains[0], &targets).unwrap_err();
    assert_eq!(
        err.code,
        motion_scene_core::secondary::TG_SECM_PROFILE_UNIMPLEMENTED,
        "{err}"
    );
}
