//! Specimen gate: a spec built from one real Yusha system's
//! decoded module values (level19 "Particle System",
//! particlesystem_decoded.json index 50; see B4-ACCOUNT.md for
//! the field-by-field provenance) steps deterministically, and
//! its particle census matches the spec's arithmetic exactly.
//!
//! Arithmetic of record: rate 10/s at 60 Hz spawns one particle
//! every 6 steps; lifetime 10 s = 600 frames; duration 5 s =
//! 300 frames, looping. So after N steps (N <= 600) exactly
//! floor(N / 6) particles have spawned and none has died.

use torogao_particles::{ParticleSpec, ParticleWorld};

const SPECIMEN: &str = include_str!("specimen_yusha_level19.json");

fn world() -> ParticleWorld {
    ParticleWorld::new(ParticleSpec::from_json(SPECIMEN).expect("specimen decodes"))
}

#[test]
fn specimen_twin_run_state_hash_identical() {
    let mut a = world();
    let mut b = world();
    for step in 1..=900 {
        a.step();
        b.step();
        if step % 100 == 0 {
            assert_eq!(
                a.state_hash(),
                b.state_hash(),
                "hash diverged at step {step}"
            );
            let ga = serde_json::to_string(&a.frame_geometry()).unwrap();
            let gb = serde_json::to_string(&b.frame_geometry()).unwrap();
            assert_eq!(ga, gb, "geometry diverged at step {step}");
        }
    }
}

#[test]
fn specimen_census_matches_spec_arithmetic() {
    let mut w = world();
    for (steps, expect) in [(60u64, 10u64), (300, 50), (600, 100)] {
        while w.frame() < steps {
            w.step();
        }
        assert_eq!(w.total_spawned, expect, "spawned after {steps} steps");
        assert_eq!(w.alive() as u64, expect, "alive after {steps} steps");
        assert_eq!(w.dropped_spawns, 0);
    }
    // First particle (spawned at step 6, lifetime 600) dies at
    // the end of step 605; by step 606 a 101st has spawned.
    while w.frame() < 606 {
        w.step();
    }
    assert_eq!(w.total_spawned, 101);
    assert_eq!(w.alive(), 100);
}

#[test]
fn specimen_frame_geometry_is_compositor_form() {
    let mut w = world();
    for _ in 0..60 {
        w.step();
    }
    let g = w.frame_geometry();
    assert_eq!(g.items.len(), 10);
    for item in &g.items {
        assert_eq!(item.slot, "yusha-level19-particle-system");
        assert_eq!(item.attachment, "Default-Particle");
        assert_eq!(item.vertices.len(), 4);
        assert_eq!(item.uvs.len(), 4);
        assert_eq!(item.indices, vec![0, 1, 2, 0, 2, 3]);
        // Start size 1.0, no size-over-life: quad edge is 1.0.
        let dx = item.vertices[1][0] - item.vertices[0][0];
        assert!((dx - 1.0).abs() < 1e-6);
    }
}
