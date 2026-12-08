//! §9.3 hybrid reaction engine tests (tranche-2 stage T2-C):
//! profile declaration parsing (defaults / override /
//! refusal), rest-baseline deadband calibration with its
//! planted control, and the hybrid composition rule (spine
//! wins covered intent, arm B fills uncovered, surface
//! always additive).

use torogao_rig::eval::Evaluator;
use torogao_rig::math::{Mat4, Quat, Vec3};
use torogao_rig::model::{
    ColliderGroup, Node, NodeKind, Puppet, ReactionDecl, ReactionProfile, RegionKind,
    SoftbodyChain, SoftbodyCollider, SoftbodyDecl, SoftbodyRegion, TransformOffset,
};
use torogao_rig::reaction::{
    CALIBRATION_TICKS, CH_ARCH, CH_EYE_CLOSE, CHANNEL_COUNT, ProceduralEngine, ReactionEngine,
    ReactionSignal, RestBaseline, SignalExtractor, SpineClip, SurfaceEngine, calibrate_rest,
    fk_tips_of, rest_max_abs_output, surface_rest_max_abs_output,
};
use torogao_rig::softbody::{
    JointRest, NodeInfo, SoftbodySim, parse_softbody_payload, resolve_softbody,
};

const TIERS: [f64; 3] = [0.25, 0.55, 0.8];

fn payload_with_reaction(reaction_extra: &str) -> Vec<u8> {
    format!(
        r#"{{"version":1,
        "regions":[{{"name":"breast_l","kind":"breast",
          "chains":[{{"name":"c","joints":["J1","J2"],"end_offset":[0,-0.04,0]}}]}}],
        "impulse_profiles":[{{"name":"spank","targets":[{{"region_kind":"buttock","scale":1.0}}]}}],
        "reaction":{{"state_param":"arousal","tiers":[0.25,0.55,0.8],
          "tremor":{{"channel":"tremor"}},
          "arch":{{"channel":"spine_arch"}},
          "recoil":{{"profile":"spank","gain":0.6}}{reaction_extra}}}}}"#
    )
    .into_bytes()
}

fn rest_signals(tip: f64, dent: f64, ticks: usize) -> Vec<ReactionSignal> {
    (0..ticks)
        .map(|_| ReactionSignal {
            dent_weight: dent,
            tip_disp_m: tip,
            event_magnitude: 0.0,
            garment_amplitude: 1.0,
            contact_state: false,
        })
        .collect()
}

fn event_signal(magnitude: f64) -> ReactionSignal {
    ReactionSignal {
        dent_weight: 0.9,
        tip_disp_m: 0.05,
        event_magnitude: magnitude,
        garment_amplitude: 1.0,
        contact_state: false,
    }
}

#[test]
fn profile_defaults_when_block_says_nothing() {
    let names = parse_softbody_payload(&payload_with_reaction("")).unwrap();
    let reaction = names.reaction.as_ref().unwrap();
    let profile = reaction.profile;
    assert_eq!(profile, ReactionProfile::default());
    // The Owner-adopted arm-B default (2026-11-29 18:38 PT).
    assert_eq!(profile.decay_tau_s, 1.4);
    assert_eq!(profile.event_gain, 0.55);
}

#[test]
fn profile_override_parses_per_character() {
    let names = parse_softbody_payload(&payload_with_reaction(
        r#","profile":{"sensitivity":0.62,"decay_tau_s":2.0,"material_gain":0.55}"#,
    ))
    .unwrap();
    let profile = names.reaction.as_ref().unwrap().profile;
    assert_eq!(profile.sensitivity, 0.62);
    assert_eq!(profile.decay_tau_s, 2.0);
    assert_eq!(profile.material_gain, 0.55);
    // Untouched keys keep the fleet defaults.
    assert_eq!(profile.face_gain, 1.0);
    assert_eq!(profile.event_gain, 0.55);
}

#[test]
fn profile_out_of_range_refuses_trg_ext_001() {
    let err = parse_softbody_payload(&payload_with_reaction(r#","profile":{"decay_tau_s":99.0}"#))
        .unwrap_err();
    assert_eq!(err.code, "TRG-EXT-001", "{err}");
    let err = parse_softbody_payload(&payload_with_reaction(r#","profile":{"face_gain":9.0}"#))
        .unwrap_err();
    assert_eq!(err.code, "TRG-EXT-001", "{err}");
}

#[test]
fn calibration_certifies_rest_exactly_zero() {
    // A carrier whose rest signals carry the measured sag:
    // tip 13.88 mm, dent 0 (the trial carrier's readings).
    let signals = rest_signals(0.013877153396606445, 0.0, 240);
    let calibration = calibrate_rest(&signals);
    assert_eq!(calibration.baseline.tip_disp_m, 0.013877153396606445);
    assert_eq!(calibration.baseline.dent_weight, 0.0);
    let settled = &signals[240 - 60..];
    let max_abs = rest_max_abs_output(
        calibration.baseline,
        settled,
        &TIERS,
        &ReactionProfile::default(),
    );
    assert_eq!(max_abs, 0.0, "deadband must silence rest exactly");
}

#[test]
fn control_zero_baseline_leaves_rest_floor() {
    // Planted control for the test above: with NO deadband
    // (zero baseline), the same resting sag MUST drive a
    // positive output — otherwise the zero above is vacuous.
    let signals = rest_signals(0.013877153396606445, 0.0, 240);
    let settled = &signals[240 - 60..];
    let max_abs = rest_max_abs_output(
        RestBaseline::default(),
        settled,
        &TIERS,
        &ReactionProfile::default(),
    );
    assert!(max_abs > 0.0, "sag without deadband must drive output");
}

#[test]
fn surface_calibration_certifies_rest_exactly_zero() {
    // T2-C2 fix A self-certification: a carrier whose rest
    // signals carry a resting dent (0.4) — calibrate, and the
    // surface ALONE over the settled rest signals must be
    // exactly silent, as arm B is over its deadbanded inputs.
    let signals = rest_signals(0.0, 0.4, 240);
    let calibration = calibrate_rest(&signals);
    assert_eq!(calibration.baseline.dent_weight, 0.4);
    let settled = &signals[240 - 60..];
    let max_abs = surface_rest_max_abs_output(
        calibration.baseline,
        settled,
        0.6,
        &ReactionProfile::default(),
    );
    assert_eq!(max_abs, 0.0, "deadbanded surface must be silent at rest");
}

#[test]
fn control_surface_zero_baseline_leaves_rest_floor() {
    // Planted control for the test above: with NO deadband
    // the same resting dent MUST drive the surface positive
    // (the pre-cure behaviour) — otherwise the zero is vacuous.
    let signals = rest_signals(0.0, 0.4, 240);
    let settled = &signals[240 - 60..];
    let max_abs = surface_rest_max_abs_output(
        RestBaseline::default(),
        settled,
        0.6,
        &ReactionProfile::default(),
    );
    assert!(
        max_abs > 0.0,
        "rest dent without deadband must drive surface"
    );
}

#[test]
fn surface_decay_follows_profile_tau() {
    // T2-C2 fix B: one drive tick, then silence. The surface
    // tail under tau 1.4 must sit strictly below the tail
    // under tau 2.8 at a late tick — the decay reads the
    // profile, not a fixed constant.
    let drive_then_rest = |tau: f64| -> f64 {
        let profile = ReactionProfile {
            decay_tau_s: tau,
            ..ReactionProfile::default()
        };
        let mut surface = SurfaceEngine::new(0.6, RestBaseline::default());
        let mut last = [0.0; CHANNEL_COUNT];
        for tick in 0..200 {
            let sig = if tick == 0 {
                event_signal(3.5)
            } else {
                ReactionSignal::default()
            };
            last = surface.step(tick, &sig, &profile);
        }
        last.iter().map(|v| v * v).sum::<f64>().sqrt()
    };
    let fast = drive_then_rest(1.4);
    let slow = drive_then_rest(2.8);
    assert!(
        fast > 0.0 && fast < slow,
        "tau 1.4 tail {fast} !< tau 2.8 tail {slow}"
    );
}

#[test]
fn procedural_engine_reacts_at_latency_zero() {
    let mut engine = ProceduralEngine::new(&TIERS, RestBaseline::default());
    let out = engine.step(0, &event_signal(3.7), &ReactionProfile::default());
    assert!(
        out[CH_EYE_CLOSE] > 0.02,
        "intent must move on the event tick"
    );
    assert!(engine.arousal() > 0.0);
    assert!(engine.shock() > 0.0);
}

#[test]
fn tau_override_changes_decay_tail() {
    let signals = rest_signals(0.013877153396606445, 0.0, 240);
    let baseline = calibrate_rest(&signals).baseline;
    let fast = ReactionProfile {
        decay_tau_s: 0.7,
        ..ReactionProfile::default()
    };
    let slow = ReactionProfile {
        decay_tau_s: 2.8,
        ..ReactionProfile::default()
    };
    let run = |profile: &ReactionProfile| {
        let mut engine = ProceduralEngine::new(&TIERS, baseline);
        engine.step(0, &event_signal(2.5), profile);
        for tick in 1..180 {
            engine.step(
                tick,
                &rest_signals(0.013877153396606445, 0.0, 1)[0],
                profile,
            );
        }
        engine.arousal()
    };
    assert!(run(&fast) < run(&slow), "shorter tau must decay further");
}

#[test]
fn hybrid_fills_uncovered_event_at_latency_zero() {
    // No spine clips at all: the unscripted case. Arm B must
    // still produce a performed intent reaction on the tick.
    let mut engine = ReactionEngine::with_profile(
        &TIERS,
        0.6,
        RestBaseline::default(),
        ReactionProfile::default(),
    );
    let out = engine.step(173, &event_signal(3.7));
    assert!(out[CH_EYE_CLOSE] > 0.02);
}

#[test]
fn hybrid_spine_wins_covered_intent() {
    let mut engine = ReactionEngine::with_profile(
        &TIERS,
        0.6,
        RestBaseline::default(),
        ReactionProfile::default(),
    );
    engine.spine_mut().schedule(SpineClip::flinch(10));
    // Tick 10: flinch envelope at local 0 is (0+1)/4 = 0.25,
    // so the covered intent channel is exactly the spine's
    // 0.85 * 0.25 — the procedural value is suppressed.
    let out = engine.step(10, &event_signal(3.7));
    assert!((out[CH_EYE_CLOSE] - 0.85 * 0.25).abs() < 1e-12);
    // Before the clip starts the channel is arm B's.
    let mut engine2 = ReactionEngine::with_profile(
        &TIERS,
        0.6,
        RestBaseline::default(),
        ReactionProfile::default(),
    );
    engine2.spine_mut().schedule(SpineClip::flinch(10));
    let out2 = engine2.step(9, &event_signal(3.7));
    assert!((out2[CH_EYE_CLOSE] - 0.85 * 0.25).abs() > 1e-6);
}

#[test]
fn hybrid_surface_is_additive_on_covered_surface_channels() {
    // Arch is a surface channel: output must equal
    // clamp01(surface + spine) even while a clip covers it.
    let profile = ReactionProfile::default();
    let sig = event_signal(2.5);
    let mut surface = SurfaceEngine::new(0.6, RestBaseline::default());
    let surf = surface.step(10, &sig, &profile);
    let clip = SpineClip::flinch(10);
    let spine_arch = clip.targets[CH_ARCH] * clip.envelope_at(10);
    let mut engine = ReactionEngine::with_profile(&TIERS, 0.6, RestBaseline::default(), profile);
    engine.spine_mut().schedule(SpineClip::flinch(10));
    let out = engine.step(10, &sig);
    let expected = (surf[CH_ARCH] + spine_arch).clamp(0.0, 1.0);
    assert!((out[CH_ARCH] - expected).abs() < 1e-12);
    assert_eq!(out.len(), CHANNEL_COUNT);
}

#[test]
fn engine_from_decl_carries_declaration_profile() {
    let profile = ReactionProfile {
        decay_tau_s: 2.0,
        sensitivity: 0.62,
        ..ReactionProfile::default()
    };
    let decl = ReactionDecl {
        state_param: "arousal".to_owned(),
        tiers: vec![0.25, 0.55, 0.8],
        tremor_channel: "tremor".to_owned(),
        tremor_max_amplitude: 0.01,
        tremor_frequency_hz: 9.0,
        arch_channel: "spine_arch".to_owned(),
        arch_gain: 1.0,
        recoil_profile: "spank".to_owned(),
        recoil_gain: 0.6,
        profile,
    };
    let engine = ReactionEngine::from_decl(&decl, RestBaseline::default());
    assert_eq!(engine.profile().decay_tau_s, 2.0);
    assert_eq!(engine.profile().sensitivity, 0.62);
}

#[test]
fn alternate_profile_changes_hybrid_output() {
    let run = |profile: ReactionProfile| {
        let mut engine =
            ReactionEngine::with_profile(&TIERS, 0.6, RestBaseline::default(), profile);
        let mut frames = Vec::new();
        for tick in 0..120 {
            let sig = if tick == 20 {
                event_signal(2.5)
            } else {
                rest_signals(0.0, 0.0, 1)[0]
            };
            frames.push(engine.step(tick, &sig));
        }
        frames
    };
    let alt = ReactionProfile {
        sensitivity: 0.62,
        event_gain: 0.38,
        face_gain: 0.7,
        material_gain: 0.55,
        ..ReactionProfile::default()
    };
    let base = run(ReactionProfile::default());
    let alt_frames = run(alt);
    assert_ne!(base, alt_frames, "a different girl must react differently");
}

// ----------------------------------------------------------------
// F2: extractor calibration lifecycle (2026-11-30)
// ----------------------------------------------------------------

/// Root (0) at the origin, J1 (1) at the origin, J2 (2)
/// hanging 50 mm below J1 — the softbody tests' skeleton.
fn f2_skeleton() -> (Vec<NodeInfo>, Vec<JointRest>) {
    let infos = vec![
        NodeInfo {
            name: "Root".to_owned(),
            parent: None,
            rest_translation: Vec3::ZERO,
        },
        NodeInfo {
            name: "J1".to_owned(),
            parent: Some(0),
            rest_translation: Vec3::ZERO,
        },
        NodeInfo {
            name: "J2".to_owned(),
            parent: Some(1),
            rest_translation: Vec3::new(0.0, -0.05, 0.0),
        },
    ];
    let rests = vec![
        JointRest {
            local_translation: Vec3::ZERO,
            local_rotation: Quat::IDENTITY,
            world_position: Vec3::ZERO,
            world_rotation: Quat::IDENTITY,
        },
        JointRest {
            local_translation: Vec3::ZERO,
            local_rotation: Quat::IDENTITY,
            world_position: Vec3::ZERO,
            world_rotation: Quat::IDENTITY,
        },
        JointRest {
            local_translation: Vec3::new(0.0, -0.05, 0.0),
            local_rotation: Quat::IDENTITY,
            world_position: Vec3::new(0.0, -0.05, 0.0),
            world_rotation: Quat::IDENTITY,
        },
    ];
    (infos, rests)
}

fn f2_world() -> Vec<Mat4> {
    vec![Mat4::IDENTITY, Mat4::IDENTITY, Mat4::IDENTITY]
}

/// One thigh region; with `guard_radius` set, a body-guard
/// sphere on Root overlaps the chain at rest (the F1 shape:
/// the region rests in saturated contact).
fn f2_sim(guard_radius: Option<f32>) -> SoftbodySim {
    let region = SoftbodyRegion {
        name: "thigh_l".to_owned(),
        kind: RegionKind::Thigh,
        chains: vec![SoftbodyChain {
            name: "thigh_l_chain".to_owned(),
            joints: vec![1, 2],
            end_offset: Vec3::new(0.0, -0.04, 0.0),
        }],
        params: RegionKind::Thigh.default_params(),
        stiffness_curve: None,
        drag_curve: None,
        collider_groups: if guard_radius.is_some() {
            vec![0]
        } else {
            Vec::new()
        },
        size_norm: 0.5,
        firmness: 0.5,
        psd: None,
    };
    let mut decl = SoftbodyDecl {
        regions: vec![region],
        collider_groups: Vec::new(),
        garments: Vec::new(),
        impulse_profiles: Vec::new(),
        lactation: None,
        reaction: None,
    };
    if let Some(radius) = guard_radius {
        decl.collider_groups = vec![ColliderGroup {
            name: "body_guard".to_owned(),
            colliders: vec![SoftbodyCollider::Sphere {
                node: 0,
                offset: Vec3::ZERO,
                radius,
            }],
        }];
    }
    let (infos, rests) = f2_skeleton();
    SoftbodySim::new(decl, &infos, &|node| rests[node])
}

#[test]
fn extractor_resting_contact_needs_depth_growth() {
    // The F2 defect shape: the region rests in contact, its
    // factor saturated at 1.0. Under the pre-F2 extractor
    // (baseline captured from an unstepped sim = 0) the rest
    // state itself reported contact on every tick.
    let mut sim = f2_sim(Some(0.11));
    let mut extractor = SignalExtractor::new(&sim);
    assert!(extractor.calibrating());
    assert!(extractor.calibration().is_none());
    let world = f2_world();
    for _ in 0..CALIBRATION_TICKS {
        sim.step(&world);
        extractor.observe(&sim);
    }
    extractor.finish_calibration();
    assert!(!extractor.calibrating());
    let calibration = extractor.calibration().expect("frozen calibration");
    assert_eq!(calibration.regions.len(), 1);
    assert!(
        calibration.regions[0].contact_factor > 0.99,
        "the region rests in saturated contact: {}",
        calibration.regions[0].contact_factor
    );
    assert!(
        calibration.regions[0].press_depth_m > 0.03,
        "rest depth is real: {}",
        calibration.regions[0].press_depth_m
    );
    // At rest the calibrated extractor is silent: resting
    // contact is not a stimulus.
    let at_rest = extractor.extract(&sim, 0.0, false);
    assert!(
        !at_rest.contact_state,
        "resting contact must not self-report after calibration"
    );
    // Grow the press depth ~25 mm past the baseline (a
    // larger guard on the same skeleton): contact fires.
    let mut pressed = f2_sim(Some(0.135));
    for _ in 0..CALIBRATION_TICKS {
        pressed.step(&world);
    }
    let grown = extractor.extract(&pressed, 0.0, false);
    assert!(
        grown.contact_state,
        "depth growth past baseline + 5 mm must report contact"
    );
}

#[test]
fn extractor_free_region_keeps_factor_test() {
    // No colliders: nothing rests in contact, baselines stay
    // zero, and the factor law (baseline + 0.2) governs.
    let mut sim = f2_sim(None);
    let mut extractor = SignalExtractor::new(&sim);
    let world = f2_world();
    for _ in 0..CALIBRATION_TICKS {
        sim.step(&world);
        extractor.observe(&sim);
    }
    extractor.finish_calibration();
    let calibration = extractor.calibration().expect("frozen calibration");
    assert_eq!(calibration.regions[0].contact_factor, 0.0);
    assert!(!extractor.extract(&sim, 0.0, false).contact_state);
    // The same extractor over a penetrating sim: the factor
    // saturates and the factor test fires.
    let mut pressed = f2_sim(Some(0.11));
    for _ in 0..60 {
        pressed.step(&world);
    }
    assert!(extractor.extract(&pressed, 0.0, false).contact_state);
}

#[test]
#[should_panic(expected = "extractor calibration needs at least 60 observations")]
fn extractor_finish_requires_settled_window() {
    let sim = f2_sim(None);
    let mut extractor = SignalExtractor::new(&sim);
    extractor.finish_calibration();
}

#[test]
fn evaluator_reaction_waits_for_calibration() {
    // A puppet whose softbody declaration carries a reaction
    // block (resolved from the payload of record).
    let names = parse_softbody_payload(&payload_with_reaction("")).unwrap();
    let (infos, _) = f2_skeleton();
    let decl = resolve_softbody(names, &infos, &[]).unwrap();
    let group_node = |uuid: u32, name: &str, parent: Option<usize>, t: Vec3| Node {
        uuid,
        name: name.to_owned(),
        enabled: true,
        zsort: 0.0,
        offset: TransformOffset {
            translation: t,
            ..TransformOffset::default()
        },
        lock_to_root: false,
        parent,
        children: Vec::new(),
        kind: NodeKind::Group,
    };
    let puppet = Puppet {
        name: None,
        version: String::new(),
        pixels_per_meter: 100.0,
        gravity: 1.0,
        nodes: vec![
            group_node(1, "Root", None, Vec3::ZERO),
            group_node(2, "J1", Some(0), Vec3::ZERO),
            group_node(3, "J2", Some(1), Vec3::new(0.0, -0.05, 0.0)),
        ],
        params: Vec::new(),
        textures: Vec::new(),
        extensions: Vec::new(),
        swap_groups: Vec::new(),
        constraints: Vec::new(),
        softbody: Some(decl),
        skin: None,
        part_sets: Vec::new(),
        sprites: Vec::new(),
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    };
    let mut ev = Evaluator::new(puppet);
    assert!(ev.reaction().is_some());
    assert!(!ev.reaction_calibrated());
    assert!(ev.reaction_extractor_calibration().is_none());
    // Before calibration the output is the rest output.
    ev.begin_frame();
    ev.end_frame(1.0 / 60.0);
    assert_eq!(ev.reaction_output(), Some([0.0; CHANNEL_COUNT]));
    // Calibrate: the evaluator drives the extractor's
    // settle window itself as part of the same call.
    let calibration = ev
        .calibrate_reaction(&rest_signals(0.0, 0.0, CALIBRATION_TICKS))
        .expect("calibration");
    assert_eq!(calibration.baseline.tip_disp_m, 0.0);
    assert!(ev.reaction_calibrated());
    let extractor_cal = ev
        .reaction_extractor_calibration()
        .expect("extractor calibration frozen");
    assert_eq!(extractor_cal.regions.len(), 1);
    // Live stepping resumes after calibration.
    ev.begin_frame();
    ev.end_frame(1.0 / 60.0);
    assert!(ev.reaction_output().is_some());
}

// ----------------------------------------------------------------
// F4: transport-compensated extraction (adoption, 2026-11-30)
// ----------------------------------------------------------------

#[test]
fn compensated_extraction_is_bit_identical_on_a_static_pose() {
    // The F4 no-op property the static-carrier records gate
    // on: FK tips at the rest pose are the rest tips, so the
    // compensated and rest-relative signals agree bit-for-bit
    // through a stepped run with an impulse.
    let (infos, rests) = f2_skeleton();
    let mut region = SoftbodyRegion {
        name: "breast_l".to_owned(),
        kind: RegionKind::Breast,
        chains: vec![SoftbodyChain {
            name: "breast_l_chain".to_owned(),
            joints: vec![1, 2],
            end_offset: Vec3::new(0.0, -0.04, 0.0),
        }],
        params: RegionKind::Breast.default_params(),
        stiffness_curve: None,
        drag_curve: None,
        collider_groups: Vec::new(),
        size_norm: 0.5,
        firmness: 0.5,
        psd: None,
    };
    region.collider_groups = Vec::new();
    let mut decl = SoftbodyDecl {
        regions: vec![region],
        collider_groups: Vec::new(),
        garments: Vec::new(),
        impulse_profiles: vec![torogao_rig::model::ImpulseProfile {
            name: "spank".to_owned(),
            targets: vec![torogao_rig::model::ImpulseTarget {
                region: Some(0),
                region_kind: None,
                scale: 1.0,
            }],
            dent: Vec::new(),
        }],
        lactation: None,
        reaction: None,
    };
    decl.impulse_profiles.shrink_to_fit();
    let mut sim = SoftbodySim::new(decl.clone(), &infos, &|node| rests[node]);
    let extractor = SignalExtractor::new(&sim);
    let world = f2_world();
    // fk_tips_of takes FULL per-node world matrices (the
    // sim's step takes parent matrices and FKs the chain
    // itself; the two conventions meet in the sim's rest
    // data). J2's full rest world carries its -0.05 offset.
    let full_world = vec![
        Mat4::IDENTITY,
        Mat4::IDENTITY,
        Mat4::from_translation(Vec3::new(0.0, -0.05, 0.0)),
    ];
    let fk = fk_tips_of(&decl, &full_world);
    for tick in 0..240 {
        if tick == 60 {
            sim.queue_impulse(0, Vec3::new(0.0, 0.35, 0.94), 2.5);
        }
        sim.step(&world);
        let control = extractor.extract(&sim, 0.0, false);
        let compensated = extractor.extract_with_fk_tips(&sim, 0.0, false, &fk);
        assert_eq!(
            control, compensated,
            "static-pose extractions diverged at tick {tick}"
        );
    }
}

#[test]
fn compensated_extraction_ignores_skeletal_transport() {
    // Pose the whole skeleton 0.5 m to the side: the
    // rest-relative signal reads the transport (~0.5 m);
    // the compensated signal reads only tissue lag (the
    // chain's own dynamics, an order of magnitude smaller).
    let (infos, rests) = f2_skeleton();
    let region = SoftbodyRegion {
        name: "breast_l".to_owned(),
        kind: RegionKind::Breast,
        chains: vec![SoftbodyChain {
            name: "breast_l_chain".to_owned(),
            joints: vec![1, 2],
            end_offset: Vec3::new(0.0, -0.04, 0.0),
        }],
        params: RegionKind::Breast.default_params(),
        stiffness_curve: None,
        drag_curve: None,
        collider_groups: Vec::new(),
        size_norm: 0.5,
        firmness: 0.5,
        psd: None,
    };
    let decl = SoftbodyDecl {
        regions: vec![region],
        collider_groups: Vec::new(),
        garments: Vec::new(),
        impulse_profiles: Vec::new(),
        lactation: None,
        reaction: None,
    };
    let mut sim = SoftbodySim::new(decl.clone(), &infos, &|node| rests[node]);
    let extractor = SignalExtractor::new(&sim);
    let moved = vec![
        Mat4::from_translation(Vec3::new(0.5, 0.0, 0.0)),
        Mat4::IDENTITY,
        Mat4::IDENTITY,
    ];
    // Full per-node worlds under the same transport (see
    // the static test's note on the two conventions).
    let full_moved = vec![
        Mat4::from_translation(Vec3::new(0.5, 0.0, 0.0)),
        Mat4::from_translation(Vec3::new(0.5, 0.0, 0.0)),
        Mat4::from_translation(Vec3::new(0.5, -0.05, 0.0)),
    ];
    let fk = fk_tips_of(&decl, &full_moved);
    let mut control_max = 0.0f64;
    let mut compensated_max = 0.0f64;
    let mut compensated_settled = 0.0f64;
    for tick in 0..240 {
        sim.step(&moved);
        control_max = control_max.max(extractor.extract(&sim, 0.0, false).tip_disp_m);
        let compensated = extractor
            .extract_with_fk_tips(&sim, 0.0, false, &fk)
            .tip_disp_m;
        compensated_max = compensated_max.max(compensated);
        if tick >= 180 {
            compensated_settled = compensated_settled.max(compensated);
        }
    }
    assert!(
        control_max > 0.45,
        "control path must read the transport: {control_max}"
    );
    // The compensated path reads only the step transient's
    // genuine lag (the tip really is displaced from the
    // posed skeleton while it catches up — a fraction of
    // the transport, decaying), and once settled it reads
    // no transport at all.
    assert!(
        compensated_max < control_max / 4.0,
        "compensated peak {compensated_max} vs control {control_max}"
    );
    assert!(
        compensated_settled < 0.005,
        "settled compensated signal must be transport-free: {compensated_settled}"
    );
}
