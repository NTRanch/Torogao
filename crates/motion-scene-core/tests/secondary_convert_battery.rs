//! Rung R2 battery for the registered conversions `magica-v1`
//! and `dynamicbone-v1` (`secondary_convert`).
//!
//! Gates: the registry resolves both ids; ASTRA Phase 08's
//! admitted single-particle fits reproduce through
//! `dynamicbone-v1` to machine precision; hand-computed planted
//! conversions (constants, curve pairs, the overdamped corner)
//! match the analytic values; the conversion's refusals fire
//! with named codes; out-of-distribution authored values warn
//! but still convert; converted fragments evaluate, and twin
//! evaluation is byte-identical. The D7 population gate lives
//! in `examples/secondary_conversion_gate.rs`.

use motion_scene_core::secondary::{
    AuthoredBlock, CONVERSION_DIRECT, CONVERSION_DYNAMICBONE_V1, CONVERSION_MAGICA_V1, Chain,
    ChainNode, ConversionResolution, DepthCurve, DynamicBoneAuthored, InitialState, LoopMode,
    MagicaAuthored, SecondaryFragment, SolverProfileRef, TG_SECM_CONVERSION_UNKNOWN,
    TG_SECM_NO_PARAMS, TG_SECM_RANGE, TG_SECM_STRUCTURE, WindAuthored, registered_conversions,
    resolve_conversion,
};
use motion_scene_core::secondary_convert::convert_chain;
use motion_scene_core::secondary_solve::{
    effective_solver_params, evaluate_osc1d_chain, evaluate_strand2d_chain,
};

fn node(name: &str, depth: f64, rest: [f64; 3]) -> ChainNode {
    ChainNode {
        name: name.into(),
        depth,
        rest,
        radius: 0.02,
    }
}

fn fragment(profile: &str, conversion: &str, chain: Chain) -> SecondaryFragment {
    SecondaryFragment {
        solver_profile: SolverProfileRef {
            id: profile.into(),
            version: 1,
        },
        frame_rate_hz: 60.0,
        substeps: 4,
        constraint_iterations: 8,
        conversion: Some(conversion.into()),
        chains: vec![chain],
        anticipation: Vec::new(),
    }
}

fn chain(name: &str, nodes: Vec<ChainNode>, authored: AuthoredBlock) -> Chain {
    Chain {
        name: name.into(),
        driver: "Root".into(),
        blend_weight: 1.0,
        nodes,
        authored: Some(authored),
        solver: None,
        colliders: Vec::new(),
        surface_thickness: 0.005,
        overshoot: None,
        initial_state: InitialState::Rest,
        loop_mode: LoopMode::Reset,
    }
}

fn db_authored(
    damping: DepthCurve,
    elasticity: DepthCurve,
    stiffness: DepthCurve,
    inert: f64,
) -> AuthoredBlock {
    AuthoredBlock::DynamicBone(DynamicBoneAuthored {
        damping,
        elasticity,
        stiffness,
        inert,
        radius: 0.05,
        update_rate_hz: 60.0,
    })
}

fn rel_err(got: f64, want: f64) -> f64 {
    (got - want).abs() / want.abs()
}

#[test]
fn r2_registry_resolves_both_conversions() {
    assert_eq!(
        resolve_conversion(CONVERSION_MAGICA_V1),
        ConversionResolution::MagicaV1
    );
    assert_eq!(
        resolve_conversion(CONVERSION_DYNAMICBONE_V1),
        ConversionResolution::DynamicBoneV1
    );
    assert_eq!(
        resolve_conversion(CONVERSION_DIRECT),
        ConversionResolution::Direct
    );
    assert_eq!(
        registered_conversions(),
        [
            CONVERSION_DIRECT,
            CONVERSION_MAGICA_V1,
            CONVERSION_DYNAMICBONE_V1
        ]
    );
}

#[test]
fn r2_phase08_groups_reproduce_admitted_fits() {
    // ASTRA Phase 08 spring-fit: the per-group (ω_n, ζ) the
    // fitted single-particle response agrees with
    // (procedure_check_single_particle admitted 6/6 groups; the
    // four distinct parameter sets are asserted here from their
    // depth-1 particle parameters). The equivalence reproduces
    // the known values to machine precision in f64 (verified at
    // build time); the asserted bound is 1e-9 relative.
    let groups: [(&str, f64, f64, f64, f64, f64, f64); 4] = [
        // (name, damping, elasticity, stiffness, inert, ω, ζ)
        (
            "g0",
            0.10000000149011612,
            0.10000000149011612,
            0.9,
            0.0,
            20.074951530527837,
            0.3149014347156651,
        ),
        (
            "g2",
            0.5,
            0.20000000298023224,
            0.7,
            0.0,
            33.59038795834661,
            0.8183508360210202,
        ),
        (
            "g3",
            0.3499999940395355,
            0.10000000149011612,
            0.85,
            0.0,
            21.68314423744792,
            0.7417883011312613,
        ),
        // g5's depth-1 particle parameters; inert 0.339 is
        // carried and must NOT move (ω, ζ) — the inert-free
        // equivalence is what Phase 08 admitted.
        (
            "g5-depth1",
            0.007350341811161343,
            0.012827025853766827,
            0.015250977012328804,
            0.33899998664855957,
            6.833574767900016,
            0.08906388755233656,
        ),
    ];
    for (name, d, e, stiff, inert, want_w, want_z) in groups {
        let ch = chain(
            name,
            vec![node("n0", 0.0, [0.0, 0.0, 0.0])],
            db_authored(
                DepthCurve::Constant(d),
                DepthCurve::Constant(e),
                DepthCurve::Constant(stiff),
                inert,
            ),
        );
        let frag = fragment("osc1d", CONVERSION_DYNAMICBONE_V1, ch.clone());
        let params = effective_solver_params(&frag, &ch).expect("converts");
        let omega = params.omega.sample(0.0);
        let zeta = params.zeta.sample(0.0);
        assert!(
            rel_err(omega, want_w) < 1e-9,
            "{name}: ω {omega} vs known {want_w}"
        );
        assert!(
            rel_err(zeta, want_z) < 1e-9,
            "{name}: ζ {zeta} vs known {want_z}"
        );
        // Phase 08's fitted model: no gravity, no wind, exact
        // length hold, no bending, no friction.
        assert_eq!(params.gravity, [0.0, 0.0, 0.0], "{name}");
        assert!(params.wind.is_none(), "{name}");
        assert_eq!(params.distance_weight, 1.0, "{name}");
        assert_eq!(params.bending_weight, 0.0, "{name}");
        assert_eq!(params.friction, 0.0, "{name}");
        // A single-node chain has no segment: no stiffness guard.
        assert_eq!(params.motion_max_distance, None, "{name}");
    }
}

#[test]
fn r2_curve_pair_converts_pointwise_at_union_keys() {
    // Hand-computed: at depth 0, (d 0.2, e 0.05) → ω
    // 14.381050103451555, ζ 0.5724968143374181; at depth 1,
    // (d 0.05, e 0.2) → ω 28.97373037896194, ζ
    // 0.2841575890769984 (60 Hz, the discrete equivalence).
    let ch = chain(
        "curved",
        vec![node("n0", 0.0, [0.0, 0.0, 0.0])],
        db_authored(
            DepthCurve::Keys(vec![(0.0, 0.2), (1.0, 0.05)]),
            DepthCurve::Keys(vec![(0.0, 0.05), (1.0, 0.2)]),
            DepthCurve::Constant(0.5),
            0.0,
        ),
    );
    let frag = fragment("osc1d", CONVERSION_DYNAMICBONE_V1, ch.clone());
    let params = effective_solver_params(&frag, &ch).expect("converts");
    match &params.omega {
        DepthCurve::Keys(keys) => {
            assert_eq!(keys.len(), 2);
            assert_eq!(keys[0].0, 0.0);
            assert_eq!(keys[1].0, 1.0);
            assert!(rel_err(keys[0].1, 14.381050103451555) < 1e-9, "{keys:?}");
            assert!(rel_err(keys[1].1, 28.97373037896194) < 1e-9, "{keys:?}");
        }
        other => panic!("omega must be a keyed curve, got {other:?}"),
    }
    assert!(rel_err(params.zeta.sample(0.0), 0.5724968143374181) < 1e-9);
    assert!(rel_err(params.zeta.sample(1.0), 0.2841575890769984) < 1e-9);
}

#[test]
fn r3_magica_sample_object_converts_with_restoration() {
    // Supersedes r2_magica_sample_object_converts (named in the
    // R3 record): rung R3 built the chain3d angle constraints,
    // so magica-v1 now converts angle_restoration by identity
    // and the R2-era "does not convert angle restoration/limit"
    // warning is gone. The (ω, ζ) assertions are R2's, unchanged.
    // The D7 census sample object (bundle
    // 3f71d6371e10bd26e63b2d0449a565b7, decode=exact): damping
    // 0.05, springPower 0.01, gravity 1 down, tether 0.5/0.5,
    // spring tuple present, wind influence 0.2, angle
    // restoration curve present. Hand-computed equivalence at
    // 60 Hz: ω 6.094866986801323, ζ 0.30194406395034085.
    let authored = AuthoredBlock::Magica(MagicaAuthored {
        damping: DepthCurve::Constant(0.05),
        spring_power: DepthCurve::Constant(0.01),
        radius: 0.02,
        gravity_scale: 1.0,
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
    });
    let ch = chain("sample", vec![node("n0", 0.0, [0.0, 0.0, 0.0])], authored);
    let frag = fragment("osc1d", CONVERSION_MAGICA_V1, ch);
    // Through the document path: validation warns about the
    // wind block (still unconverted), and nothing else.
    let report = SecondaryFragment::from_bytes(&frag.canonical_bytes()).expect("validates");
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("does not convert the authored wind block")),
        "warnings: {:?}",
        report.warnings
    );
    let chain = &report.fragment.chains[0];
    let params = effective_solver_params(&report.fragment, chain).expect("converts");
    // Rung R3: the restoration curve converts by identity; no
    // angle warning remains (the fixture carries no authored
    // angle_limit, the one angle field still unconverted).
    assert!(
        !report
            .warnings
            .iter()
            .any(|w| w.contains("angle restoration/limit")),
        "warnings: {:?}",
        report.warnings
    );
    assert_eq!(
        params.angle_restoration,
        Some(DepthCurve::Keys(vec![(0.0, 1.0), (1.0, 0.0973)]))
    );
    assert_eq!(params.angle_limit, None);
    assert!(rel_err(params.omega.sample(0.0), 6.094866986801323) < 1e-9);
    assert!(rel_err(params.zeta.sample(0.0), 0.30194406395034085) < 1e-9);
    assert_eq!(params.gravity, [0.0, -9.81, 0.0]);
    assert_eq!(params.distance_weight, 0.5);
    assert_eq!(params.bending_weight, 0.0);
    assert_eq!(params.friction, 0.0);
    assert!(params.wind.is_none(), "wind is not converted in v1");
    // The spring tuple is not converted in v1 (its limit
    // semantics are unestablished); the authored motion guard
    // is absent, so the converted block carries no guard.
    assert_eq!(params.motion_max_distance, None);
}

#[test]
fn r2_overdamped_corner_uses_dominant_pole() {
    // (d 0.99, e 0.01) at 60 Hz: the poles are real; the
    // dominant pole gives ω 0.609142918956988, ζ exactly 1.
    let ch = chain(
        "corner",
        vec![node("n0", 0.0, [0.0, 0.0, 0.0])],
        db_authored(
            DepthCurve::Constant(0.99),
            DepthCurve::Constant(0.01),
            DepthCurve::Constant(0.5),
            0.0,
        ),
    );
    let frag = fragment("osc1d", CONVERSION_DYNAMICBONE_V1, ch.clone());
    let params = effective_solver_params(&frag, &ch).expect("converts");
    assert!(rel_err(params.omega.sample(0.0), 0.609142918956988) < 1e-9);
    assert_eq!(params.zeta.sample(0.0), 1.0);
}

#[test]
fn r2_stiffness_guard_takes_tightest_node_bound() {
    // Segments of 0.1; stiffness 0.9 constant → each bound is
    // 2 · (1 − 0.9) · 0.1 = 0.02. With a stiffness curve
    // (0 → 0.5, 1 → 0.9): node at depth 0.5 samples 0.7 (bound
    // 0.06), tip at depth 1 samples 0.9 (bound 0.02) — the
    // guard is the minimum, 0.02 either way.
    let nodes = vec![
        node("n0", 0.0, [0.0, 0.0, 0.0]),
        node("n1", 0.5, [0.0, -0.1, 0.0]),
        node("n2", 1.0, [0.0, -0.2, 0.0]),
    ];
    for stiffness in [
        DepthCurve::Constant(0.9),
        DepthCurve::Keys(vec![(0.0, 0.5), (1.0, 0.9)]),
    ] {
        let ch = chain(
            "guarded",
            nodes.clone(),
            db_authored(
                DepthCurve::Constant(0.1),
                DepthCurve::Constant(0.1),
                stiffness,
                0.0,
            ),
        );
        let frag = fragment("strand2d", CONVERSION_DYNAMICBONE_V1, ch.clone());
        let params = effective_solver_params(&frag, &ch).expect("converts");
        let guard = params.motion_max_distance.expect("guard present");
        assert!((guard - 0.02).abs() < 1e-12, "guard {guard}");
    }
}

#[test]
fn r2_conversion_refusals_carry_named_codes() {
    let single = vec![node("n0", 0.0, [0.0, 0.0, 0.0])];

    // Zero restoring scale: unit pole, no finite ω.
    let ch = chain(
        "no_pull",
        single.clone(),
        db_authored(
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.0),
            DepthCurve::Constant(0.5),
            0.0,
        ),
    );
    let frag = fragment("osc1d", CONVERSION_DYNAMICBONE_V1, ch.clone());
    let err = effective_solver_params(&frag, &ch).unwrap_err();
    assert_eq!(err.code, TG_SECM_RANGE, "{err}");

    // A zero component update rate is not refused by validation
    // (it only warns off 60 Hz); the conversion refuses it.
    let authored = AuthoredBlock::DynamicBone(DynamicBoneAuthored {
        damping: DepthCurve::Constant(0.1),
        elasticity: DepthCurve::Constant(0.1),
        stiffness: DepthCurve::Constant(0.5),
        inert: 0.0,
        radius: 0.05,
        update_rate_hz: 0.0,
    });
    let ch = chain("no_rate", single.clone(), authored);
    let frag = fragment("osc1d", CONVERSION_DYNAMICBONE_V1, ch.clone());
    let err = effective_solver_params(&frag, &ch).unwrap_err();
    assert_eq!(err.code, TG_SECM_RANGE, "{err}");

    // Family mismatch, both directions: TG-SECM-013.
    let ch = chain(
        "mismatch",
        single.clone(),
        db_authored(
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.5),
            0.0,
        ),
    );
    let frag = fragment("osc1d", CONVERSION_MAGICA_V1, ch.clone());
    let err = effective_solver_params(&frag, &ch).unwrap_err();
    assert_eq!(err.code, TG_SECM_NO_PARAMS, "{err}");
    let err = convert_chain(&frag, &ch).unwrap_err();
    assert_eq!(err.code, TG_SECM_NO_PARAMS, "{err}");

    // Both layers under a deriving conversion: TG-SECM-002.
    let mut ch = chain(
        "both",
        single.clone(),
        db_authored(
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.5),
            0.0,
        ),
    );
    ch.solver = Some(motion_scene_core::secondary::SolverBlock {
        omega: DepthCurve::Constant(10.0),
        zeta: DepthCurve::Constant(0.3),
        gravity: [0.0, 0.0, 0.0],
        wind: None,
        distance_weight: 1.0,
        bending_weight: 0.0,
        friction: 0.0,
        motion_max_distance: None,
        angle_restoration: None,
        angle_limit: None,
    });
    let frag = fragment("osc1d", CONVERSION_DYNAMICBONE_V1, ch.clone());
    let err = effective_solver_params(&frag, &ch).unwrap_err();
    assert_eq!(err.code, TG_SECM_STRUCTURE, "{err}");

    // Stiffness 1.0 leaves no positive motion bound.
    let nodes = vec![
        node("n0", 0.0, [0.0, 0.0, 0.0]),
        node("n1", 1.0, [0.0, -0.1, 0.0]),
    ];
    let ch = chain(
        "rigid",
        nodes,
        db_authored(
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(1.0),
            0.0,
        ),
    );
    let frag = fragment("strand2d", CONVERSION_DYNAMICBONE_V1, ch.clone());
    let err = effective_solver_params(&frag, &ch).unwrap_err();
    assert_eq!(err.code, TG_SECM_RANGE, "{err}");

    // An unknown conversion still refuses at solve (TG-SECM-011),
    // on a programmatically built fragment.
    let ch = chain(
        "future",
        single,
        db_authored(
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.5),
            0.0,
        ),
    );
    let frag = fragment("osc1d", "dynamicbone-v9", ch.clone());
    let err = effective_solver_params(&frag, &ch).unwrap_err();
    assert_eq!(err.code, TG_SECM_CONVERSION_UNKNOWN, "{err}");
}

#[test]
fn r2_out_of_distribution_warns_but_still_converts() {
    // Magica damping 0.9 sits outside the D7 read modes:
    // validation warns (R0's range warnings), conversion still
    // derives parameters (the equivalence's overdamped branch:
    // (0.9, 0.03) has real poles).
    let authored = AuthoredBlock::Magica(MagicaAuthored {
        damping: DepthCurve::Constant(0.9),
        spring_power: DepthCurve::Constant(0.03),
        radius: 0.02,
        gravity_scale: 1.0,
        gravity_direction: [0.0, -1.0, 0.0],
        wind: None,
        distance: None,
        bending_stiffness: None,
        angle_restoration: None,
        angle_limit: None,
        spring: None,
        motion_max_distance: None,
        update_mode: 10,
    });
    let ch = chain("ood", vec![node("n0", 0.0, [0.0, 0.0, 0.0])], authored);
    let frag = fragment("osc1d", CONVERSION_MAGICA_V1, ch);
    let report = SecondaryFragment::from_bytes(&frag.canonical_bytes()).expect("validates");
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("outside the D7 read modes")),
        "warnings: {:?}",
        report.warnings
    );
    let converted_chain = &report.fragment.chains[0];
    let params =
        effective_solver_params(&report.fragment, converted_chain).expect("still converts");
    assert_eq!(params.zeta.sample(0.0), 1.0);
    assert!(params.omega.sample(0.0) > 0.0);

    // DynamicBone with inert: the not-converted warning fires,
    // and the g5 parameters still convert (see the Phase 08
    // test for the values).
    let ch = chain(
        "inert",
        vec![node("n0", 0.0, [0.0, 0.0, 0.0])],
        db_authored(
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.9),
            0.339,
        ),
    );
    let frag = fragment("osc1d", CONVERSION_DYNAMICBONE_V1, ch);
    let report = SecondaryFragment::from_bytes(&frag.canonical_bytes()).expect("validates");
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("does not convert inert")),
        "warnings: {:?}",
        report.warnings
    );
}

#[test]
fn r2_converted_fragments_evaluate_deterministically() {
    let nodes: Vec<ChainNode> = (0..4)
        .map(|i| {
            node(
                &format!("n{i}"),
                f64::from(i) / 3.0,
                [0.0, -0.1 * f64::from(i), 0.0],
            )
        })
        .collect();
    let roots: Vec<[f64; 2]> = (0..120).map(|i| [0.001 * f64::from(i), 0.0]).collect();

    // magica-v1 strand.
    let magica = AuthoredBlock::Magica(MagicaAuthored {
        damping: DepthCurve::Constant(0.1),
        spring_power: DepthCurve::Constant(0.03),
        radius: 0.02,
        gravity_scale: 5.0,
        gravity_direction: [0.0, -1.0, 0.0],
        wind: None,
        distance: Some((0.5, 0.5)),
        bending_stiffness: None,
        angle_restoration: None,
        angle_limit: None,
        spring: None,
        motion_max_distance: None,
        update_mode: 10,
    });
    let ch = chain("cloth", nodes.clone(), magica);
    let frag = fragment("strand2d", CONVERSION_MAGICA_V1, ch.clone());
    let a = evaluate_strand2d_chain(&frag, &ch, &roots).expect("magica evaluates");
    let b = evaluate_strand2d_chain(&frag, &ch, &roots).expect("magica evaluates");
    assert_eq!(a, b, "twin evaluation of a converted fragment drifts");

    // dynamicbone-v1 strand.
    let ch = chain(
        "hair",
        nodes,
        db_authored(
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.9),
            0.0,
        ),
    );
    let frag = fragment("strand2d", CONVERSION_DYNAMICBONE_V1, ch.clone());
    let a = evaluate_strand2d_chain(&frag, &ch, &roots).expect("dynamicbone evaluates");
    let b = evaluate_strand2d_chain(&frag, &ch, &roots).expect("dynamicbone evaluates");
    assert_eq!(a, b, "twin evaluation of a converted fragment drifts");

    // dynamicbone-v1 osc1d.
    let ch = chain(
        "chan",
        vec![node("n0", 0.0, [0.0, 0.0, 0.0])],
        db_authored(
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.1),
            DepthCurve::Constant(0.9),
            0.0,
        ),
    );
    let frag = fragment("osc1d", CONVERSION_DYNAMICBONE_V1, ch.clone());
    let targets: Vec<f64> = (0..60).map(|i| (f64::from(i) * 0.1).sin()).collect();
    let a = evaluate_osc1d_chain(&frag, &ch, &targets).expect("osc1d evaluates");
    let b = evaluate_osc1d_chain(&frag, &ch, &targets).expect("osc1d evaluates");
    assert_eq!(a, b);
    // The oscillator actually responds (not a pass-through).
    assert!(a.iter().zip(&targets).any(|(y, t)| (y - t).abs() > 1e-6));
}
