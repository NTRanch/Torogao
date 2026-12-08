//! Integration gates for the softbody declaration and solver
//! (`ai.qompass.torogao.softbody`; PLAN.md in
//! `softbody-reaction-20261129/`).
//!
//! Coverage: parser/resolver refusal controls (TRG-EXT-001/002/
//! 003), per-region step-response measurement (settle +
//! overshoot inside declared bands), determinism twin-runs at
//! sim and evaluator level, collider no-clip controls, the
//! garment ordering control (leather < skirt ≈ nude under the
//! same impulse), the dial-derivation direction control, and
//! evaluator integration (post-pose stage, impulse API).

use torogao_rig::eval::Evaluator;
use torogao_rig::math::{Mat4, Quat, Vec3};
use torogao_rig::model::{
    ColliderGroup, Node, NodeKind, Puppet, RegionKind, RegionParams, SoftbodyChain,
    SoftbodyCollider, SoftbodyDecl, SoftbodyRegion, TransformOffset,
};
use torogao_rig::softbody::{
    JointRest, NodeInfo, SoftbodySim, derive_region_params, measure_step_response,
    parse_softbody_payload, resolve_softbody, step_response_band,
};

// ----------------------------------------------------------------
// Fixtures
// ----------------------------------------------------------------

/// A three-node skeleton: Root (0) at the origin, J1 (1) at the
/// origin under Root, J2 (2) hanging 50 mm below J1.
fn skeleton() -> (Vec<NodeInfo>, Vec<JointRest>) {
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

fn world_mats(root_pos: Vec3) -> Vec<Mat4> {
    vec![
        Mat4::from_translation(root_pos),
        Mat4::IDENTITY,
        Mat4::IDENTITY,
    ]
}

fn one_chain_region(name: &str, kind: RegionKind) -> SoftbodyRegion {
    SoftbodyRegion {
        name: name.to_owned(),
        kind,
        chains: vec![SoftbodyChain {
            name: format!("{name}_chain"),
            joints: vec![1, 2],
            end_offset: Vec3::new(0.0, -0.04, 0.0),
        }],
        params: kind.default_params(),
        stiffness_curve: None,
        drag_curve: None,
        collider_groups: Vec::new(),
        size_norm: 0.5,
        firmness: 0.5,
        psd: None,
    }
}

fn decl_with(region: SoftbodyRegion) -> SoftbodyDecl {
    SoftbodyDecl {
        regions: vec![region],
        collider_groups: Vec::new(),
        garments: Vec::new(),
        impulse_profiles: Vec::new(),
        lactation: None,
        reaction: None,
    }
}

fn make_sim(decl: SoftbodyDecl) -> SoftbodySim {
    let (infos, rests) = skeleton();
    SoftbodySim::new(decl, &infos, &|node| rests[node])
}

/// Run a step response: the root jumps `step` metres along +X
/// at the first step and holds; returns the tip trace.
fn step_response(decl: SoftbodyDecl, steps: usize, step: f32) -> Vec<Vec3> {
    let mut sim = make_sim(decl);
    let world = world_mats(Vec3::new(step, 0.0, 0.0));
    let mut trace = Vec::with_capacity(steps);
    for _ in 0..steps {
        sim.step(&world);
        trace.push(sim.region_tips(0)[0]);
    }
    trace
}

// ----------------------------------------------------------------
// Parser / resolver refusal controls
// ----------------------------------------------------------------

#[test]
fn parser_refuses_bad_version_and_unknown_kind() {
    let bad_version = br#"{"version":2,"regions":[]}"#;
    let err = parse_softbody_payload(bad_version).unwrap_err();
    assert_eq!(err.code, "TRG-EXT-001", "{err}");

    let unknown_kind = br#"{"version":1,"regions":[
        {"name":"r","kind":"wing","chains":[],"params":{}}]}"#;
    let err = parse_softbody_payload(unknown_kind).unwrap_err();
    assert_eq!(err.code, "TRG-EXT-001", "{err}");

    let out_of_range = br#"{"version":1,"regions":[
        {"name":"r","kind":"breast","chains":[],"params":{"stiffness":99.0}}]}"#;
    let err = parse_softbody_payload(out_of_range).unwrap_err();
    assert_eq!(err.code, "TRG-EXT-001", "{err}");
}

#[test]
fn parser_refuses_zero_gravity_direction_as_semantic() {
    let payload = br#"{"version":1,"regions":[
        {"name":"r","kind":"breast",
         "chains":[{"name":"c","joints":["J1","J2"],"end_offset":[0,-0.04,0]}],
         "params":{"gravity_dir":[0,0,0]}}]}"#;
    let err = parse_softbody_payload(payload).unwrap_err();
    assert_eq!(err.code, "TRG-EXT-003", "{err}");
}

#[test]
fn resolver_refuses_unknown_joint_and_bad_chains() {
    let (infos, _) = skeleton();
    // Unknown joint name -> TRG-EXT-002.
    let payload = br#"{"version":1,"regions":[
        {"name":"r","kind":"breast","params":{},
         "chains":[{"name":"c","joints":["J1","Nope"],"end_offset":[0,-0.04,0]}]}]}"#;
    let names = parse_softbody_payload(payload).unwrap();
    let err = resolve_softbody(names, &infos, &[]).unwrap_err();
    assert_eq!(err.code, "TRG-EXT-002", "{err}");

    // Non-parent/child chain (J2's parent is J1, not Root) ->
    // TRG-EXT-003.
    let payload = br#"{"version":1,"regions":[
        {"name":"r","kind":"breast","params":{},
         "chains":[{"name":"c","joints":["Root","J2"],"end_offset":[0,-0.04,0]}]}]}"#;
    let names = parse_softbody_payload(payload).unwrap();
    let err = resolve_softbody(names, &infos, &[]).unwrap_err();
    assert_eq!(err.code, "TRG-EXT-003", "{err}");

    // One joint claimed by two chains -> TRG-EXT-003.
    let payload = br#"{"version":1,"regions":[
        {"name":"r","kind":"breast","params":{},
         "chains":[{"name":"c1","joints":["J1","J2"],"end_offset":[0,-0.04,0]},
                   {"name":"c2","joints":["J1","J2"],"end_offset":[0,-0.04,0]}]}]}"#;
    let names = parse_softbody_payload(payload).unwrap();
    let err = resolve_softbody(names, &infos, &[]).unwrap_err();
    assert_eq!(err.code, "TRG-EXT-003", "{err}");
}

#[test]
fn resolver_refuses_zero_length_bone() {
    let mut infos = skeleton().0;
    infos[2].rest_translation = Vec3::ZERO; // J2 sits on J1
    let payload = br#"{"version":1,"regions":[
        {"name":"r","kind":"breast","params":{},
         "chains":[{"name":"c","joints":["J1","J2"],"end_offset":[0,-0.04,0]}]}]}"#;
    let names = parse_softbody_payload(payload).unwrap();
    let err = resolve_softbody(names, &infos, &[]).unwrap_err();
    assert_eq!(err.code, "TRG-EXT-003", "{err}");
}

#[test]
fn full_payload_parses_and_resolves() {
    let payload = br#"{
      "version": 1,
      "collider_groups": [{"name":"body_guard","colliders":[
        {"kind":"sphere","node":"Root","offset":[0,0,0],"radius":0.09}]}],
      "regions": [{"name":"breast_l","kind":"breast",
        "params":{"stiffness":1.4,"drag":0.42,"gravity_power":0.5,
                  "hit_radius":0.03,"limit_angle_deg":32.0,"inert":0.15},
        "chains":[{"name":"breast_l_chain","joints":["J1","J2"],
                   "end_offset":[0,-0.04,0]}],
        "collider_groups":["body_guard"],"size_norm":0.62,"firmness":0.55}],
      "garments": [
        {"name":"nude","default":true,"envelopes":[]},
        {"name":"leather_pants","envelopes":[
          {"region_kind":"buttock","amplitude":0.35,"stiffness":1.7,"damping":1.35}]}],
      "impulse_profiles": [{"name":"spank",
        "targets":[{"region_kind":"buttock","scale":1.0}],
        "dent":[{"region_kind":"buttock","scale":1.0,"decay_s":0.9}]}],
      "lactation": {"anchors":{"left":"J2","right":"J2"},
        "morphs":{"fullness":"Bust_Fullness","letdown":"Bust_Letdown",
                  "droplet":"Nipple_Droplet"},
        "wetness_channel":"mat.wetness"},
      "reaction": {"state_param":"arousal","tiers":[0.25,0.55,0.8],
        "tremor":{"channel":"tremor","max_amplitude":0.01,"frequency_hz":9.0},
        "arch":{"channel":"spine_arch","gain":1.0},
        "recoil":{"profile":"spank","gain":0.6}}
    }"#;
    let names = parse_softbody_payload(payload).unwrap();
    let (infos, _) = skeleton();
    let decl = resolve_softbody(names, &infos, &[]).unwrap();
    assert_eq!(decl.regions.len(), 1);
    assert_eq!(decl.regions[0].kind, RegionKind::Breast);
    assert_eq!(decl.regions[0].collider_groups, vec![0]);
    assert_eq!(decl.default_garment(), Some(0));
    assert_eq!(decl.profile_index("spank"), Some(0));
    let lact = decl.lactation.as_ref().unwrap();
    assert_eq!(lact.anchor_left, 2);
    assert_eq!(lact.fullness_morph, "Bust_Fullness");
    let reaction = decl.reaction.as_ref().unwrap();
    assert_eq!(reaction.recoil_profile, "spank");
    assert_eq!(reaction.tiers.len(), 3);
}

// ----------------------------------------------------------------
// Per-region step response
// ----------------------------------------------------------------

#[test]
fn per_region_step_response_settles_with_bounded_overshoot() {
    for kind in [
        RegionKind::Breast,
        RegionKind::Buttock,
        RegionKind::Thigh,
        RegionKind::Belly,
        RegionKind::UpperArm,
    ] {
        let step = 0.02f32;
        let trace = step_response(decl_with(one_chain_region("r", kind)), 720, step);
        // F3 instrument: measured against the trace's own
        // equilibrium, not the authored rest position.
        let resp = measure_step_response(&trace, Vec3::new(1.0, 0.0, 0.0), step);
        let (overshoot, settle) = (resp.overshoot_pct, resp.settle_steps);
        assert!(
            overshoot > 0.5 && overshoot < 60.0,
            "{kind:?}: overshoot {overshoot}% outside the declared band (0.5, 60)"
        );
        assert!(
            settle < 720,
            "{kind:?}: did not settle within 6 s (settle index {settle})"
        );
        assert!(
            resp.equilibrium_stable,
            "{kind:?}: equilibrium must read stable (tail std {} mm)",
            resp.tail_std_mm
        );
        // Settled means settled: the last sample sits at the
        // measured equilibrium within the instrument band.
        let axial = (trace[719].x - resp.equilibrium.x).abs();
        assert!(
            axial <= step_response_band(step) + 1e-6,
            "{kind:?}: residual axial error {axial}"
        );
    }
}

#[test]
fn firmness_dial_moves_the_step_response() {
    // Standing sensitivity control (2026-11-30, firmness
    // fix): the firmness dial must be VISIBLE in a named
    // measurement. Firmness 0.1 vs 0.9 on a breast region
    // must move the F3 step response by >= 1.5 pt of
    // overshoot OR >= 2 settle steps OR >= 3 mm of peak tip
    // lag. On the pre-fix (0.75 + 0.5 * f) stiffness factor
    // the dial was effectively decorative (a 5x mis-authoring
    // moved the admitted breast overshoot by 0.67 pt against
    // a 1.0 pt bar); this control exists so the dial can
    // never silently go dead again.
    let step = 0.02f32;
    let run = |firmness: f32| {
        let mut region = one_chain_region("r", RegionKind::Breast);
        region.firmness = firmness;
        let trace = step_response(decl_with(region), 720, step);
        let resp = measure_step_response(&trace, Vec3::new(1.0, 0.0, 0.0), step);
        let rest_tip = Vec3::new(0.0, -0.09, 0.0);
        let peak_lag_mm = trace
            .iter()
            .map(|tip| (*tip - rest_tip).length() * 1000.0)
            .fold(0.0f32, f32::max);
        (resp, peak_lag_mm)
    };
    let (soft, soft_lag) = run(0.1);
    let (firm, firm_lag) = run(0.9);
    let d_overshoot = (soft.overshoot_pct - firm.overshoot_pct).abs();
    let d_settle = (soft.settle_steps as i64 - firm.settle_steps as i64).abs();
    let d_lag = (soft_lag - firm_lag).abs();
    assert!(
        d_overshoot >= 1.5 || d_settle >= 2 || d_lag >= 3.0,
        "firmness dial is dead: overshoot {d_overshoot:.2} pt, settle {d_settle} steps, peak lag {d_lag:.2} mm (bars: 1.5 pt / 2 steps / 3 mm)"
    );
}

#[test]
fn firmness_default_factor_is_unity_on_both_curves() {
    // At the fleet default f = 0.5 the widened factor
    // (0.5 + 1.0 * f) and the superseded factor
    // (0.75 + 0.5 * f) are both exactly 1.0 — the arithmetic
    // reason published default-firmness numbers are
    // bit-identical across the firmness fix.
    assert_eq!(0.5 + 1.0 * 0.5f32, 1.0);
    assert_eq!(0.75 + 0.5 * 0.5f32, 1.0);
}

// ----------------------------------------------------------------
// Determinism
// ----------------------------------------------------------------

fn hash_outputs(sim: &SoftbodySim) -> u64 {
    // FNV-1a over every output float's bits, in output order.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut mix = |bits: u32| {
        for byte in bits.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for out in sim.joint_outputs() {
        for v in [
            out.world_position.x,
            out.world_position.y,
            out.world_position.z,
            out.world_rotation.x,
            out.world_rotation.y,
            out.world_rotation.z,
            out.world_rotation.w,
            out.tail_position.x,
            out.tail_position.y,
            out.tail_position.z,
        ] {
            mix(v.to_bits());
        }
    }
    hash
}

#[test]
fn sim_twin_run_is_bit_identical() {
    let run = || {
        let mut decl = decl_with(one_chain_region("buttock", RegionKind::Buttock));
        decl.impulse_profiles = vec![torogao_rig::model::ImpulseProfile {
            name: "spank".to_owned(),
            targets: vec![torogao_rig::model::ImpulseTarget {
                region: Some(0),
                region_kind: None,
                scale: 1.0,
            }],
            dent: vec![torogao_rig::model::DentSpec {
                region: Some(0),
                region_kind: None,
                scale: 1.0,
                decay_s: 0.9,
            }],
        }];
        let mut sim = make_sim(decl);
        let mut hashes = Vec::new();
        for tick in 0..600u32 {
            // Scripted root sway: a pure function of the tick.
            let x = 0.03 * ((tick as f32) * 0.05).sin();
            let world = world_mats(Vec3::new(x, 0.0, 0.0));
            if tick == 200 {
                sim.queue_impulse(0, Vec3::new(0.0, 0.35, 0.94), 1.6);
            }
            sim.step(&world);
            hashes.push(hash_outputs(&sim));
        }
        hashes
    };
    assert_eq!(run(), run(), "twin runs diverged");
}

// ----------------------------------------------------------------
// Colliders
// ----------------------------------------------------------------

#[test]
fn plane_collider_never_clips_and_registers_contact() {
    let mut region = one_chain_region("buttock", RegionKind::Buttock);
    region.collider_groups = vec![0];
    let mut decl = decl_with(region);
    decl.collider_groups = vec![torogao_rig::model::ColliderGroup {
        name: "seat".to_owned(),
        colliders: vec![SoftbodyCollider::Plane {
            node: 0,
            offset: Vec3::ZERO,
            normal: Vec3::new(0.0, 1.0, 0.0),
        }],
    }];
    let mut sim = make_sim(decl);
    let world = world_mats(Vec3::ZERO);
    let hit = RegionKind::Buttock.default_params().hit_radius;
    for _ in 0..360 {
        sim.step(&world);
        for out in sim.joint_outputs() {
            assert!(
                out.tail_position.y >= hit - 1e-6,
                "tail clipped the seat plane: y = {}",
                out.tail_position.y
            );
        }
    }
    let state = sim.region_state(0);
    assert!(
        state.contact_factor > 0.5,
        "resting contact should register: {}",
        state.contact_factor
    );
}

#[test]
fn sphere_collider_never_clips() {
    let mut region = one_chain_region("breast", RegionKind::Breast);
    region.chains[0].joints = vec![1, 2];
    // Repose the chain along +X, through the sphere at origin.
    let mut infos = skeleton().0;
    infos[2].rest_translation = Vec3::new(0.05, 0.0, 0.0);
    let mut rests = skeleton().1;
    rests[2].local_translation = Vec3::new(0.05, 0.0, 0.0);
    rests[2].world_position = Vec3::new(0.05, 0.0, 0.0);
    region.chains[0].end_offset = Vec3::new(0.04, 0.0, 0.0);
    region.collider_groups = vec![0];
    let mut decl = decl_with(region);
    decl.collider_groups = vec![torogao_rig::model::ColliderGroup {
        name: "body".to_owned(),
        colliders: vec![SoftbodyCollider::Sphere {
            node: 0,
            offset: Vec3::ZERO,
            radius: 0.06,
        }],
    }];
    let mut sim = SoftbodySim::new(decl, &infos, &|node| rests[node]);
    let world = world_mats(Vec3::ZERO);
    let reach = 0.06 + RegionKind::Breast.default_params().hit_radius;
    for _ in 0..360 {
        sim.step(&world);
        for out in sim.joint_outputs() {
            let d = out.tail_position.length();
            assert!(
                d >= reach - 1e-5,
                "tail inside the body sphere: {d} < {reach}"
            );
        }
    }
}

// ----------------------------------------------------------------
// Garments + impulse
// ----------------------------------------------------------------

fn garment_decl() -> SoftbodyDecl {
    use torogao_rig::model::{
        DentSpec, GarmentEnvelope, GarmentSet, ImpulseProfile, ImpulseTarget,
    };
    let mut decl = decl_with(one_chain_region("buttock", RegionKind::Buttock));
    decl.garments = vec![
        GarmentSet {
            name: "nude".to_owned(),
            swap_group: None,
            member: None,
            default: true,
            envelopes: Vec::new(),
        },
        GarmentSet {
            name: "skirt_loose".to_owned(),
            swap_group: None,
            member: None,
            default: false,
            envelopes: vec![GarmentEnvelope {
                region: None,
                region_kind: Some(RegionKind::Buttock),
                amplitude: 1.0,
                stiffness: 1.0,
                damping: 1.0,
            }],
        },
        GarmentSet {
            name: "leather_pants".to_owned(),
            swap_group: None,
            member: None,
            default: false,
            envelopes: vec![GarmentEnvelope {
                region: None,
                region_kind: Some(RegionKind::Buttock),
                amplitude: 0.35,
                stiffness: 1.7,
                damping: 1.35,
            }],
        },
    ];
    decl.impulse_profiles = vec![ImpulseProfile {
        name: "spank".to_owned(),
        targets: vec![ImpulseTarget {
            region: None,
            region_kind: Some(RegionKind::Buttock),
            scale: 1.0,
        }],
        dent: vec![DentSpec {
            region: None,
            region_kind: Some(RegionKind::Buttock),
            scale: 1.0,
            decay_s: 0.9,
        }],
    }];
    decl
}

/// Peak tip displacement from rest over `steps` after a spank
/// impulse at the given magnitude, under garment `garment`.
fn impulse_peak(garment: usize, magnitude: f32, steps: usize) -> (f32, f32) {
    let mut sim = make_sim(garment_decl());
    sim.set_garment(Some(garment));
    let world = world_mats(Vec3::ZERO);
    sim.queue_impulse(0, Vec3::new(0.0, 0.35, 0.94), magnitude);
    let rest_tip = Vec3::new(0.0, -0.09, 0.0);
    let mut peak = 0.0f32;
    let mut dent_first = 0.0f32;
    for i in 0..steps {
        sim.step(&world);
        if i == 0 {
            dent_first = sim.region_state(0).dent_weight;
        }
        let tip = sim.region_tips(0)[0];
        peak = peak.max((tip - rest_tip).length());
    }
    (peak, dent_first)
}

#[test]
fn garment_ordering_under_one_impulse() {
    let (nude, _) = impulse_peak(0, 2.5, 480);
    let (skirt, _) = impulse_peak(1, 2.5, 480);
    let (leather, _) = impulse_peak(2, 2.5, 480);
    assert!(
        nude > 0.005,
        "the impulse barely moved the nude tip: {nude}"
    );
    assert!(
        leather < 0.8 * nude,
        "leather peak {leather} not suppressed vs nude {nude}"
    );
    assert!(
        (skirt - nude).abs() <= 0.15 * nude,
        "skirt peak {skirt} should track nude {nude} (flesh is free)"
    );
}

#[test]
fn impulse_dent_rises_and_decays() {
    let mut sim = make_sim(garment_decl());
    let world = world_mats(Vec3::ZERO);
    sim.queue_impulse(0, Vec3::new(0.0, 0.35, 0.94), 1.6);
    sim.step(&world);
    let w0 = sim.region_state(0).dent_weight;
    assert!(
        w0 > 0.6,
        "dent should open near magnitude/2 = 0.8, got {w0}"
    );
    for _ in 0..119 {
        sim.step(&world);
    }
    let w_mid = sim.region_state(0).dent_weight;
    assert!(w_mid < w0, "dent must decay: {w_mid} !< {w0}");
    for _ in 0..240 {
        sim.step(&world);
    }
    let w_end = sim.region_state(0).dent_weight;
    assert!(w_end < 0.05, "dent should be gone by 3 s: {w_end}");
}

// ----------------------------------------------------------------
// Dial derivation direction
// ----------------------------------------------------------------

#[test]
fn derivation_direction_is_monotone() {
    let params = RegionParams {
        stiffness: 1.4,
        ..RegionKind::Breast.default_params()
    };
    let (k_small, _d, g_small) = derive_region_params(&params, 0.2, 0.5);
    let (k_large, _d2, g_large) = derive_region_params(&params, 1.0, 0.5);
    assert!(
        k_large < k_small,
        "larger region must be effectively softer"
    );
    assert!(g_large > g_small, "larger region must carry more gravity");
    let (k_soft, _, _) = derive_region_params(&params, 0.5, 0.1);
    let (k_firm, _, _) = derive_region_params(&params, 0.5, 0.9);
    assert!(k_firm > k_soft, "firmer region must be effectively stiffer");
}

#[test]
fn larger_size_norm_overshoots_less_and_settles_later() {
    let measure = |size_norm: f32| {
        let mut region = one_chain_region("breast", RegionKind::Breast);
        region.size_norm = size_norm;
        let step = 0.02f32;
        let trace = step_response(decl_with(region), 720, step);
        let resp = measure_step_response(&trace, Vec3::new(1.0, 0.0, 0.0), step);
        (resp.overshoot_pct, resp.settle_steps)
    };
    let (over_small, settle_small) = measure(0.2);
    let (over_large, settle_large) = measure(1.0);
    // Measured direction (PLAN §5, corrected in tranche 1): a
    // larger region is lazier — lower overshoot, longer settle.
    assert!(
        over_large < over_small,
        "overshoot must fall with size: {over_large} !< {over_small}"
    );
    assert!(
        settle_large >= settle_small,
        "settle must not shorten with size: {settle_large} !>= {settle_small}"
    );
}

// ----------------------------------------------------------------
// F1: rest penetration is measurable (the census gate's input)
// ----------------------------------------------------------------

#[test]
fn rest_penetration_is_measurable_and_clearance_reads_zero() {
    // The F1 defect shape in miniature: a guard sphere centred
    // on the chain's root swallows the chain's rest tails (the
    // r 0.14 tranche-1 configuration). After a 240-tick settle
    // the region must read contact/press saturation -- the
    // numbers the --rest-census authoring gate refuses on.
    let mut region = one_chain_region("r", RegionKind::Thigh);
    region.collider_groups = vec![0];
    region.psd = Some(PsdLink {
        press_morph: Some("SB_Thigh_Press".to_owned()),
        seat_morph: None,
        press_max_depth_m: 0.035,
        seat_max_depth_m: 0.0,
    });
    let world = world_mats(Vec3::ZERO);
    let run = |radius: f32| {
        let mut decl = decl_with(region.clone());
        decl.collider_groups = vec![ColliderGroup {
            name: "guard".to_owned(),
            colliders: vec![SoftbodyCollider::Sphere {
                node: 0,
                offset: Vec3::ZERO,
                radius,
            }],
        }];
        let mut sim = make_sim(decl);
        for _ in 0..240 {
            sim.step(&world);
        }
        sim.region_state(0)
    };
    let swallowed = run(0.11);
    assert!(
        swallowed.contact_factor > 0.99 && swallowed.press_weight >= 1.0,
        "resting penetration must saturate: {swallowed:?}"
    );
    assert!(
        swallowed.envelope_excess_mm > 0.0,
        "resting penetration must report excess: {swallowed:?}"
    );
    // The same chain with the guard shrunk inside the body
    // volume reads a clean rest: exactly zero everywhere.
    let clear = run(0.01);
    assert_eq!(clear.contact_factor, 0.0);
    assert_eq!(clear.press_weight, 0.0);
    assert_eq!(clear.seat_weight, 0.0);
    assert_eq!(clear.envelope_excess_mm, 0.0);
}

// ----------------------------------------------------------------
// F3 instrument: equilibrium-referenced step response
// ----------------------------------------------------------------

#[test]
fn step_response_measures_displaced_equilibrium() {
    // A trace that converges to a point displaced 80 mm from the
    // stepped kinematic target (the F1/F3 admitted-rig shape):
    // the historical instrument read settle = trace length
    // ("never"); the equilibrium-referenced instrument must
    // report a stable equilibrium and a finite settle.
    let axis = Vec3::new(1.0, 0.0, 0.0);
    let step = 0.02f32;
    let target = Vec3::new(step, -0.09, 0.0);
    let eq = Vec3::new(step + 0.08, -0.09, 0.0);
    let mut trace = Vec::new();
    for i in 0..360 {
        let t = i as f32 / 40.0;
        // Exponential approach with a small overshoot hump;
        // fully converged well before the equilibrium window.
        let x = eq.x - (eq.x - target.x) * (-3.0f32 * t).exp()
            + 0.004 * (t * 9.42).sin() * (-2.0f32 * t).exp();
        trace.push(Vec3::new(x, eq.y, eq.z));
    }
    let resp = measure_step_response(&trace, axis, step);
    assert!(resp.equilibrium_stable, "tail std {} mm", resp.tail_std_mm);
    assert!(
        resp.settle_steps < 360,
        "displaced-equilibrium trace must settle, got {}",
        resp.settle_steps
    );
    assert!(
        (resp.equilibrium.x - eq.x).abs() < 0.001,
        "equilibrium {} vs authored {}",
        resp.equilibrium.x,
        eq.x
    );
}

#[test]
fn step_response_flags_unstable_equilibrium() {
    // A sustained oscillation never settles: the honesty field
    // must fire and settle must read as the trace length.
    let axis = Vec3::new(1.0, 0.0, 0.0);
    let trace: Vec<Vec3> = (0..360)
        .map(|i| Vec3::new(0.02 + 0.01 * (i as f32 * 0.35).sin(), -0.09, 0.0))
        .collect();
    let resp = measure_step_response(&trace, axis, 0.02);
    assert!(
        !resp.equilibrium_stable,
        "oscillating trace must not certify a stable equilibrium (tail std {} mm)",
        resp.tail_std_mm
    );
    assert_eq!(resp.settle_steps, 360);
}

// ----------------------------------------------------------------
// Evaluator integration
// ----------------------------------------------------------------

fn group_node(uuid: u32, name: &str, parent: Option<usize>, t: Vec3) -> Node {
    let offset = TransformOffset {
        translation: t,
        ..TransformOffset::default()
    };
    Node {
        uuid,
        name: name.to_owned(),
        enabled: true,
        zsort: 0.0,
        offset,
        lock_to_root: false,
        parent,
        children: Vec::new(),
        kind: NodeKind::Group,
    }
}

fn puppet_with_softbody(decl: Option<SoftbodyDecl>) -> Puppet {
    Puppet {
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
        softbody: decl,
        skin: None,
        part_sets: Vec::new(),
        sprites: Vec::new(),
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    }
}

#[test]
fn evaluator_steps_softbody_and_stays_deterministic() {
    let run = || {
        let mut ev = Evaluator::new(puppet_with_softbody(Some(garment_decl())));
        assert!(ev.softbody().is_some());
        ev.queue_impulse("spank", Vec3::new(0.0, 0.35, 0.94), 1.6)
            .unwrap();
        let mut bits = Vec::new();
        for _ in 0..120 {
            ev.begin_frame();
            ev.end_frame(1.0 / 60.0);
            let m = ev.absolute_matrix(2);
            for col in m.cols {
                for v in col {
                    bits.push(v.to_bits());
                }
            }
        }
        bits
    };
    let a = run();
    let b = run();
    assert_eq!(a, b, "evaluator twin runs diverged");
    // The sim actually moved J2 off its rest matrix on some
    // frame (by the last frame the motion has settled back).
    let rest = Mat4::from_translation(Vec3::new(0.0, -0.05, 0.0));
    let rest_bits: Vec<u32> = rest
        .cols
        .iter()
        .flat_map(|c| c.iter())
        .map(|v| v.to_bits())
        .collect();
    assert!(
        a.chunks(16).any(|frame| frame != rest_bits.as_slice()),
        "softbody stage never moved the joint"
    );
}

#[test]
fn evaluator_impulse_api_refuses_by_name() {
    let mut ev = Evaluator::new(puppet_with_softbody(None));
    assert!(ev.softbody().is_none());
    let err = ev
        .queue_impulse("spank", Vec3::new(0.0, 0.0, 1.0), 1.0)
        .unwrap_err();
    assert_eq!(err.code, "TRG-EVAL-003", "{err}");

    let mut ev = Evaluator::new(puppet_with_softbody(Some(garment_decl())));
    let err = ev
        .queue_impulse("nope", Vec3::new(0.0, 0.0, 1.0), 1.0)
        .unwrap_err();
    assert_eq!(err.code, "TRG-EVAL-003", "{err}");
    assert!(ev.softbody_region_state("buttock").is_some());
    assert!(ev.softbody_region_state("nope").is_none());
}
// ----------------------------------------------------------------
// PSD links (tranche 2, PLAN SS9.2 binding)
// ----------------------------------------------------------------

use torogao_rig::model::PsdLink;
use torogao_rig::softbody::{psd_weights, validate_psd_morphs};

fn psd_payload() -> Vec<u8> {
    br#"{"version":1,"regions":[
        {"name":"breast_l","kind":"breast",
         "chains":[{"name":"c","joints":["Breast_L_1"],"end_offset":[0,-0.04,0.015]}],
         "psd":{"press_morph":"SB_Breast_L_Press","press_max_depth_m":0.045,
                "seat_morph":"SB_Breast_L_Seat","seat_max_depth_m":0.03}}]}"#
        .to_vec()
}

#[test]
fn psd_block_parses_and_absent_block_stays_none() {
    let decl = parse_softbody_payload(&psd_payload()).expect("psd payload parses");
    let link = decl.regions[0].psd.as_ref().expect("psd link present");
    assert_eq!(link.press_morph.as_deref(), Some("SB_Breast_L_Press"));
    assert_eq!(link.seat_morph.as_deref(), Some("SB_Breast_L_Seat"));
    assert_eq!(link.press_max_depth_m, 0.045);
    assert_eq!(link.seat_max_depth_m, 0.03);

    // Additivity: a tranche-1 payload without the block parses
    // exactly as before, with no link.
    let plain = br#"{"version":1,"regions":[
        {"name":"breast_l","kind":"breast",
         "chains":[{"name":"c","joints":["Breast_L_1"],"end_offset":[0,-0.04,0.015]}]}]}"#;
    let decl = parse_softbody_payload(plain).expect("plain payload parses");
    assert!(decl.regions[0].psd.is_none());
}

#[test]
fn psd_block_refuses_bad_envelope_and_empty_block() {
    let bad_depth = br#"{"version":1,"regions":[
        {"name":"breast_l","kind":"breast",
         "chains":[{"name":"c","joints":["Breast_L_1"],"end_offset":[0,-0.04,0.015]}],
         "psd":{"press_morph":"SB_Breast_L_Press","press_max_depth_m":0.5}}]}"#;
    let err = parse_softbody_payload(bad_depth).unwrap_err();
    assert_eq!(err.code, "TRG-EXT-001", "{err}");

    let empty = br#"{"version":1,"regions":[
        {"name":"breast_l","kind":"breast",
         "chains":[{"name":"c","joints":["Breast_L_1"],"end_offset":[0,-0.04,0.015]}],
         "psd":{}}]}"#;
    let err = parse_softbody_payload(empty).unwrap_err();
    assert_eq!(err.code, "TRG-EXT-001", "{err}");
}

#[test]
fn psd_morph_validation_refuses_unresolvable_name() {
    // Positive control (i): a declaration naming a morph the
    // carrier does not carry must refuse, typed, by name.
    let decl = parse_softbody_payload(&psd_payload()).expect("psd payload parses");
    let err = validate_psd_morphs(&decl, &["SB_Breast_L_Press"]).unwrap_err();
    assert_eq!(err.code, "TRG-EXT-002", "{err}");
    assert!(format!("{err}").contains("SB_Breast_L_Seat"), "{err}");
    validate_psd_morphs(&decl, &["SB_Breast_L_Press", "SB_Breast_L_Seat"])
        .expect("resolvable morphs validate");
}

#[test]
fn psd_weight_law_clamps_and_reports_excess() {
    let link = PsdLink {
        press_morph: Some("P".to_owned()),
        seat_morph: Some("S".to_owned()),
        press_max_depth_m: 0.025,
        seat_max_depth_m: 0.03,
    };
    // Zero depth: exactly zero weights and zero excess
    // (positive control iii, law level).
    assert_eq!(psd_weights(Some(&link), 0.0, 0.0), (0.0, 0.0, 0.0));
    // In envelope: linear weights, no excess.
    let (pw, sw, ex) = psd_weights(Some(&link), 0.0125, 0.015);
    assert_eq!((pw, sw), (0.5, 0.5));
    assert_eq!(ex, 0.0);
    // Out of envelope (the trial's 40 mm probe against a 25 mm
    // envelope): weight clamps at 1, excess is the overshoot.
    let (pw, _, ex) = psd_weights(Some(&link), 0.04, 0.0);
    assert_eq!(pw, 1.0);
    assert!((ex - 15.0).abs() < 1e-3, "excess {ex}");
    // No link: no weights, no excess, whatever the depth.
    assert_eq!(psd_weights(None, 0.04, 0.04), (0.0, 0.0, 0.0));
    // A family without a morph contributes neither weight nor
    // excess.
    let press_only = PsdLink {
        seat_morph: None,
        ..link.clone()
    };
    assert_eq!(psd_weights(Some(&press_only), 0.0, 0.09), (0.0, 0.0, 0.0));
}

#[test]
fn sim_psd_state_splits_families_and_zero_is_exact() {
    // Seat family: plane contact drives seat_weight only.
    let mut region = one_chain_region("buttock_l", RegionKind::Buttock);
    region.collider_groups = vec![0];
    region.psd = Some(PsdLink {
        press_morph: Some("SB_Buttock_L_Press".to_owned()),
        seat_morph: Some("SB_Buttock_L_Seat".to_owned()),
        press_max_depth_m: 0.04,
        seat_max_depth_m: 0.03,
    });
    let mut decl = decl_with(region);
    decl.collider_groups = vec![torogao_rig::model::ColliderGroup {
        name: "seat".to_owned(),
        colliders: vec![SoftbodyCollider::Plane {
            node: 0,
            offset: Vec3::ZERO,
            normal: Vec3::new(0.0, 1.0, 0.0),
        }],
    }];
    let mut sim = make_sim(decl);
    let world = world_mats(Vec3::ZERO);
    for _ in 0..120 {
        sim.step(&world);
    }
    let state = sim.region_state(0);
    assert!(state.seat_weight > 0.0, "seat weight {state:?}");
    assert_eq!(state.press_weight, 0.0, "no press collider: {state:?}");

    // Zero-depth control (iii): a linked region with no
    // colliders measures no depth and reads exactly 0.
    let mut region = one_chain_region("breast_l", RegionKind::Breast);
    region.psd = Some(PsdLink {
        press_morph: Some("SB_Breast_L_Press".to_owned()),
        seat_morph: None,
        press_max_depth_m: 0.045,
        seat_max_depth_m: 0.03,
    });
    let mut sim = make_sim(decl_with(region));
    for _ in 0..30 {
        sim.step(&world);
    }
    let state = sim.region_state(0);
    assert_eq!(state.press_weight, 0.0);
    assert_eq!(state.seat_weight, 0.0);
    assert_eq!(state.envelope_excess_mm, 0.0);
}
