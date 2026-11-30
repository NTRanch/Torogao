//! Stage T2-B gates for the §9.1 fluid system (PLAN
//! softbody-reaction §9.1). Every gate is counted mechanically;
//! each determinism/decay gate carries a planted positive
//! control that must register as different.

use torogao_rig::fluid::{EmitterState, FluidEvent, FluidSim};
use torogao_rig::math::Vec3;
use torogao_rig::model::FluidParams;
use torogao_rig::softbody::parse_softbody_payload;

const ANCHOR: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const DIR: Vec3 = Vec3::new(0.0, -0.3, 1.0);
const PATCH: Vec3 = Vec3::new(0.0, 0.0, 0.0);

fn sim(fullness: f32) -> FluidSim {
    let mut s = FluidSim::new(FluidParams::default(), 42, PATCH);
    s.set_fullness(fullness);
    s
}

/// Scripted 600-tick scenario: letdown event at tick 100,
/// refill at tick 400. Returns (trajectory hash, sim).
fn scripted(seed: u64) -> (u64, FluidSim) {
    let mut s = FluidSim::new(FluidParams::default(), seed, PATCH);
    s.set_fullness(0.9);
    let mut traj: u64 = 0xcbf2_9ce4_8422_2325;
    for t in 0..600u64 {
        if t == 100 {
            s.queue_event(FluidEvent::Letdown);
        }
        if t == 400 {
            s.refill(0.5);
        }
        s.step(ANCHOR, DIR);
        traj ^= s.state_hash();
        traj = traj.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (traj, s)
}

#[test]
fn twin_run_byte_identical_600_ticks() {
    let (h1, s1) = scripted(42);
    let (h2, s2) = scripted(42);
    assert_eq!(h1, h2, "twin-run trajectory hashes diverged");
    assert_eq!(s1.state_hash(), s2.state_hash());
    assert!(s1.spawned_total() > 100, "scenario must actually emit");
    eprintln!(
        "MEASURE twin_run_traj_hash={h1:#018x} spawned={}",
        s1.spawned_total()
    );
    // Positive control: a different seed must diverge.
    let (h3, _) = scripted(43);
    assert_ne!(h1, h3, "control failed: seed change did not diverge");
}

#[test]
fn pool_preallocated_no_alloc_and_exhaustion_fail_closed() {
    let mut s = sim(0.9);
    let id0 = s.pool_identity();
    assert_eq!(id0.1, 512);
    assert_eq!(id0.2, 512);
    for _ in 0..120 {
        s.step(ANCHOR, DIR);
    }
    assert_eq!(
        s.pool_identity(),
        id0,
        "pool storage moved/resized after construction"
    );
    // Exhaustion: request 2x capacity in one tick.
    let mut e1 = sim(0.0);
    e1.step(ANCHOR, DIR);
    e1.inject_particles(1024);
    assert_eq!(e1.alive_count(), 512);
    assert_eq!(e1.dropped_count(), 512);
    eprintln!(
        "MEASURE pool_exhaustion alive={} dropped={}",
        e1.alive_count(),
        e1.dropped_count()
    );
    // Twin-run still identical after exhaustion.
    let mut e2 = sim(0.0);
    e2.step(ANCHOR, DIR);
    e2.inject_particles(1024);
    for _ in 0..60 {
        e1.step(ANCHOR, DIR);
        e2.step(ANCHOR, DIR);
    }
    assert_eq!(e1.state_hash(), e2.state_hash());
}

#[test]
fn anchor_follow_moves_spawn_origin() {
    let mut s = sim(0.9);
    s.step(ANCHOR, DIR);
    s.inject_particles(1);
    let before = s.pool().iter().rev().find(|p| p.alive).unwrap().pos;
    assert!((before.x - ANCHOR.x).abs() < 1e-6);
    let moved = Vec3::new(ANCHOR.x + 0.2, ANCHOR.y, ANCHOR.z);
    s.step(moved, DIR);
    s.inject_particles(1);
    let after = s.pool().iter().rev().find(|p| p.alive).unwrap().pos;
    assert!(
        (after.x - moved.x).abs() < 1e-6,
        "spawn after move not at moved anchor: {after:?}"
    );
    eprintln!(
        "MEASURE anchor_follow before_x={} after_x={}",
        before.x, after.x
    );
}

#[test]
fn state_machine_event_drives_transition_at_exact_tick() {
    // Event at tick T=200 enters Letdown at exactly T.
    let mut s = sim(0.9);
    let mut entered_at = None;
    for t in 0..600u64 {
        if t == 200 {
            s.queue_event(FluidEvent::Letdown);
        }
        s.step(ANCHOR, DIR);
        if entered_at.is_none() && s.state() == EmitterState::Letdown {
            entered_at = Some(t);
        }
    }
    assert_eq!(entered_at, Some(200));
    eprintln!("MEASURE state_machine entered_letdown_at={entered_at:?}");
    // Planted control: no event -> never leaves Idle/Droplet.
    let mut c = sim(0.9);
    for _ in 0..600 {
        c.step(ANCHOR, DIR);
        assert!(
            matches!(c.state(), EmitterState::Idle | EmitterState::Droplet),
            "control failed: state {:?} without an event",
            c.state()
        );
    }
}

#[test]
fn fullness_coupling_monotonic_and_depleting() {
    let burst = |fullness: f32| -> (u64, f32) {
        let mut s = sim(fullness);
        for t in 0..200u64 {
            if t == 10 {
                s.queue_event(FluidEvent::Letdown);
            }
            s.step(ANCHOR, DIR);
        }
        (s.spawned_total(), s.fullness())
    };
    let (hi, hi_end) = burst(0.9);
    let (mid, _) = burst(0.3);
    let (low, _) = burst(0.1);
    eprintln!("MEASURE fullness_burst hi={hi} mid={mid} low={low}");
    assert!(hi > mid, "burst at 0.9 ({hi}) must exceed 0.3 ({mid})");
    assert!(mid > 0, "burst at 0.3 must be positive");
    assert_eq!(low, 0, "below threshold (0.1 < 0.2) must not emit");
    assert!(
        hi_end < 0.9,
        "emission must deplete fullness (got {hi_end})"
    );
}

#[test]
fn wetness_rises_in_spray_and_decays_by_declared_factor() {
    let down = Vec3::new(0.0, -1.0, 0.25);
    let mut s = sim(0.9);
    for t in 0..200u64 {
        if t == 10 {
            s.queue_event(FluidEvent::Letdown);
        }
        s.step(ANCHOR, down);
    }
    let peak = s.wetness_total();
    assert!(peak > 0.0, "wetness must accumulate during spray");
    assert!(s.wetness_gloss() > 0.0);
    // Drain: run until no particle is alive.
    for _ in 0..400 {
        if s.alive_count() == 0 {
            break;
        }
        s.step(ANCHOR, down);
    }
    assert_eq!(s.alive_count(), 0);
    let before = s.wetness_total();
    for _ in 0..60 {
        s.step(ANCHOR, down);
    }
    let ratio = s.wetness_total() / before;
    let expected = 0.99f32.powi(60);
    eprintln!("MEASURE wetness peak={peak} decay_ratio={ratio} expected={expected}");
    assert!(
        (ratio - expected).abs() < 0.02,
        "decay ratio {ratio} != declared 0.99^60 = {expected}"
    );
    // Positive control: decay disabled (multiplier 1.0) reads 1.0.
    let p = FluidParams {
        wetness_decay_per_tick: 1.0,
        ..FluidParams::default()
    };
    let mut c = FluidSim::new(p, 42, PATCH);
    c.set_fullness(0.9);
    for t in 0..200u64 {
        if t == 10 {
            c.queue_event(FluidEvent::Letdown);
        }
        c.step(ANCHOR, down);
    }
    for _ in 0..400 {
        if c.alive_count() == 0 {
            break;
        }
        c.step(ANCHOR, down);
    }
    let c_before = c.wetness_total();
    for _ in 0..60 {
        c.step(ANCHOR, down);
    }
    let c_ratio = c.wetness_total() / c_before;
    assert!(
        (c_ratio - 1.0).abs() < 1e-4,
        "control ratio {c_ratio} != 1.0"
    );
}

#[test]
fn rest_state_is_exactly_at_rest() {
    let mut s = sim(0.0);
    for _ in 0..300 {
        s.step(ANCHOR, DIR);
    }
    assert_eq!(s.spawned_total(), 0);
    assert_eq!(s.alive_count(), 0);
    assert_eq!(s.wetness_total(), 0.0);
    assert_eq!(s.wetness_gloss(), 0.0);
    assert!(!s.ribbon().coherent);
    assert_eq!(s.state(), EmitterState::Idle);
}

#[test]
fn ribbon_coherent_only_in_jet_states() {
    let mut s = sim(0.9);
    s.step(ANCHOR, DIR);
    assert!(!s.ribbon().coherent, "idle must have no ribbon");
    s.queue_event(FluidEvent::Letdown);
    s.step(ANCHOR, DIR);
    let r = s.ribbon();
    assert!(r.coherent, "letdown must carry a coherent ribbon");
    assert!((r.spine[0].x - ANCHOR.x).abs() < 1e-6);
    assert!((r.spine[0].y - ANCHOR.y).abs() < 1e-6);
    assert!(r.widths[0] > r.widths[8], "ribbon must taper");
    // Droop: later spine points fall below the straight line.
    assert!(r.spine[8].y < ANCHOR.y);
    eprintln!(
        "MEASURE ribbon width0={} width8={}",
        r.widths[0], r.widths[8]
    );
}

#[test]
fn decl_fluid_defaults_overrides_and_refusals() {
    let base = br#"{"version":1,"regions":[],
      "lactation":{"anchors":{"left":"Nipple_L","right":"Nipple_R"},
        "morphs":{"fullness":"Lact_Fullness","letdown":"Lact_Letdown","droplet":"Lact_Droplet"},
        "wetness_channel":"lact_wetness"}}"#;
    let names = parse_softbody_payload(base).unwrap();
    let lact = names.lactation.as_ref().unwrap();
    assert_eq!(lact.fluid.pool_capacity, 512);
    assert_eq!(lact.fluid.fullness_threshold, 0.2);
    assert_eq!(lact.wetness_channel, "lact_wetness");

    let over = br#"{"version":1,"regions":[],
      "lactation":{"anchors":{"left":"Nipple_L","right":"Nipple_R"},
        "morphs":{"fullness":"Lact_Fullness","letdown":"Lact_Letdown","droplet":"Lact_Droplet"},
        "wetness_channel":"lact_wetness","unknown_key":7,
        "fluid":{"pool_capacity":64,"fullness_threshold":0.35,"unknown":1}}}"#;
    let names = parse_softbody_payload(over).unwrap();
    let lact = names.lactation.as_ref().unwrap();
    assert_eq!(lact.fluid.pool_capacity, 64);
    assert_eq!(lact.fluid.fullness_threshold, 0.35);

    let bad = br#"{"version":1,"regions":[],
      "lactation":{"anchors":{"left":"Nipple_L","right":"Nipple_R"},
        "morphs":{"fullness":"Lact_Fullness","letdown":"Lact_Letdown","droplet":"Lact_Droplet"},
        "wetness_channel":"lact_wetness",
        "fluid":{"pool_capacity":0}}}"#;
    let err = parse_softbody_payload(bad).unwrap_err();
    assert_eq!(
        err.code, "TRG-EXT-001",
        "out-of-range must refuse typed: {err}"
    );
    eprintln!("MEASURE decl_refusal code={}", err.code);
}

#[test]
fn wetness_channel_binding_uses_declared_name() {
    use torogao_rig::model::LactationDecl;
    let decl = LactationDecl {
        anchor_left: 0,
        anchor_right: 1,
        fullness_morph: "Lact_Fullness".to_owned(),
        letdown_morph: "Lact_Letdown".to_owned(),
        droplet_morph: "Lact_Droplet".to_owned(),
        wetness_channel: "lact_wetness".to_owned(),
        fluid: FluidParams::default(),
    };
    let down = Vec3::new(0.0, -1.0, 0.25);
    let mut s = FluidSim::from_decl(&decl, 7, PATCH);
    s.set_fullness(0.9);
    for t in 0..200u64 {
        if t == 10 {
            s.queue_event(FluidEvent::Letdown);
        }
        s.step(ANCHOR, down);
    }
    let (name, gloss) = s.wetness_channel_value(&decl);
    assert_eq!(name, "lact_wetness");
    assert!(gloss > 0.0, "gloss must rise with wetness");
    eprintln!("MEASURE wetness_channel name={name} gloss={gloss}");
}
