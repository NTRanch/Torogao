//! Per-module gates for torogao-particles/1.

use serde_json::{Value, json};
use torogao_particles::{ParticleSpec, ParticleWorld};

fn base() -> Value {
    json!({
        "format": "torogao-particles/1",
        "name": "battery",
        "seed": 42,
        "step_hz": 60,
        "duration_frames": 600,
        "looping": false,
        "max_particles": 1000,
        "emitter": {"position": [0.0, 0.0, 0.0], "rate_per_sec": 0.0, "bursts": []},
        "shape": {"geometry": {"kind": "point"}, "direction": [0.0, 1.0, 0.0],
                  "spread_deg": 0.0, "random_position_amount": 0.0},
        "initial": {"lifetime_sec": {"kind": "constant", "value": 10.0},
                    "speed": {"kind": "constant", "value": 0.0},
                    "size": 1.0, "color": [1.0, 1.0, 1.0, 1.0],
                    "gravity_modifier": 0.0, "damping": 0.0},
        "sprite": {"name": "dot", "uv": [0.0, 0.0, 1.0, 1.0]}
    })
}

fn world(mut v: Value) -> ParticleWorld {
    if v.get("extensions").is_none() {
        v["extensions"] = json!({});
    }
    let spec = ParticleSpec::from_json(&v.to_string()).expect("spec decodes");
    ParticleWorld::new(spec)
}

#[test]
fn burst_spawns_on_frame_and_dies_on_schedule() {
    let mut v = base();
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 5}]);
    v["initial"]["lifetime_sec"] = json!({"kind": "constant", "value": 0.5});
    v["duration_frames"] = json!(10);
    let mut w = world(v);
    w.step();
    assert_eq!(w.alive(), 5);
    for _ in 0..28 {
        w.step();
    }
    assert_eq!(w.alive(), 5, "age 29 of 30 frames");
    w.step();
    assert_eq!(w.alive(), 0, "lifetime 0.5s at 60Hz is exactly 30 steps");
    assert!(w.finished());
}

#[test]
fn rate_accumulator_arithmetic() {
    let mut v = base();
    v["emitter"]["rate_per_sec"] = json!(30.0); // one per 2 steps
    v["duration_frames"] = json!(10);
    let mut w = world(v);
    for _ in 0..10 {
        w.step();
    }
    assert_eq!(w.total_spawned, 5);
    for _ in 0..10 {
        w.step();
    }
    assert_eq!(w.total_spawned, 5, "emitter stopped at duration");
}

#[test]
fn gravity_and_damping_modules() {
    // Gravity: point emitter, speed 0, modifier 1.
    let mut v = base();
    v["initial"]["gravity_modifier"] = json!(1.0);
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 1}]);
    let mut w = world(v);
    w.step();
    let p = w.particles()[0];
    let expect_v = -9.81f32 / 60.0;
    assert!((p.velocity[1] - expect_v).abs() < 1e-6);
    assert!((p.position[1] - expect_v / 60.0).abs() < 1e-6);

    // Damping 60/s at 60 Hz zeroes velocity before the move.
    let mut v = base();
    v["initial"]["speed"] = json!({"kind": "constant", "value": 10.0});
    v["initial"]["damping"] = json!(60.0);
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 1}]);
    let mut w = world(v);
    w.step();
    let p = w.particles()[0];
    assert_eq!(p.velocity, [0.0, 0.0, 0.0]);
    assert_eq!(p.position, [0.0, 0.0, 0.0]);
}

#[test]
fn velocity_over_life_adds_and_scales() {
    let mut v = base();
    v["velocity_over_life"] = json!({"add": [60.0, 0.0, 0.0], "speed_modifier": 1.0});
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 1}]);
    let mut w = world(v);
    w.step();
    assert!((w.particles()[0].position[0] - 1.0).abs() < 1e-6);
}

#[test]
fn size_and_color_over_life_curves() {
    let mut v = base();
    v["initial"]["lifetime_sec"] = json!({"kind": "constant", "value": 1.0});
    v["initial"]["size"] = json!(2.0);
    v["size_over_life"] = json!([[0.0, 0.0], [1.0, 2.0]]);
    v["color_over_life"] = json!({
        "color": [[0.0, [1.0, 0.0, 0.0]], [1.0, [0.0, 0.0, 1.0]]],
        "alpha": [[0.0, 1.0], [1.0, 0.0]]
    });
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 1}]);
    let mut w = world(v);
    for _ in 0..30 {
        w.step();
    }
    let p = w.particles()[0];
    assert!((w.particle_size(&p) - 2.0).abs() < 1e-5, "t=0.5: 2.0 * 1.0");
    let c = w.particle_color(&p);
    assert!((c[0] - 0.5).abs() < 1e-5 && (c[2] - 0.5).abs() < 1e-5 && (c[3] - 0.5).abs() < 1e-5);
}

#[test]
fn shape_sampling_stays_in_bounds() {
    // Sphere: offsets within radius (speed/gravity 0 freezes them).
    let mut v = base();
    v["shape"]["geometry"] = json!({"kind": "sphere", "radius": 2.0});
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 200}]);
    let mut w2 = world(v.clone());
    w2.step();
    for p in w2.particles() {
        let r = (p.position[0].powi(2) + p.position[1].powi(2) + p.position[2].powi(2)).sqrt();
        assert!(r <= 2.0 + 1e-5, "sphere offset {r}");
    }
    // Hemisphere: offsets face the direction (+Y).
    v["shape"]["geometry"] = json!({"kind": "hemisphere", "radius": 1.0});
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 200}]);
    let mut w = world(v);
    w.step();
    for p in w.particles() {
        assert!(
            p.position[1] >= -1e-6,
            "hemisphere offset y {}",
            p.position[1]
        );
    }
    // Box: per-axis bounds.
    let mut v = base();
    v["shape"]["geometry"] = json!({"kind": "box", "half_extents": [1.0, 2.0, 3.0]});
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 200}]);
    let mut w = world(v);
    w.step();
    for p in w.particles() {
        assert!(
            p.position[0].abs() <= 1.0 && p.position[1].abs() <= 2.0 && p.position[2].abs() <= 3.0
        );
    }
    // Circle: in the XY plane, within radius.
    let mut v = base();
    v["shape"]["geometry"] = json!({"kind": "circle", "radius": 1.5});
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 200}]);
    let mut w = world(v);
    w.step();
    for p in w.particles() {
        assert_eq!(p.position[2], 0.0);
        assert!(p.position[0].hypot(p.position[1]) <= 1.5 + 1e-5);
    }
    // Cone: offset length bounded by the cone's extent.
    let mut v = base();
    v["shape"]["geometry"] =
        json!({"kind": "cone", "angle_deg": 25.0, "radius": 1.0, "length": 5.0});
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 200}]);
    let mut w = world(v);
    w.step();
    for p in w.particles() {
        let r = (p.position[0].powi(2) + p.position[1].powi(2) + p.position[2].powi(2)).sqrt();
        assert!(r <= 5.0 * 1.0001 + 1.0, "cone offset {r}");
        assert!(p.position[1] >= -1e-5, "cone grows along +Y here");
    }
}

#[test]
fn max_particles_cap_counts_drops() {
    let mut v = base();
    v["max_particles"] = json!(3);
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 10}]);
    let mut w = world(v);
    w.step();
    assert_eq!(w.alive(), 3);
    assert_eq!(w.dropped_spawns, 7);
}

#[test]
fn lifetime_range_samples_within_band() {
    let mut v = base();
    v["initial"]["lifetime_sec"] = json!({"kind": "between", "min": 1.0, "max": 2.0});
    v["emitter"]["bursts"] = json!([{"frame": 0, "count": 100}]);
    let mut w = world(v);
    w.step();
    for p in w.particles() {
        assert!((60..=120).contains(&p.lifetime_frames));
    }
}

#[test]
fn looping_restarts_bursts_each_cycle() {
    let mut v = base();
    v["looping"] = json!(true);
    v["duration_frames"] = json!(10);
    v["emitter"]["bursts"] = json!([{"frame": 3, "count": 2}]);
    let mut w = world(v);
    for _ in 0..25 {
        w.step();
    }
    assert_eq!(w.total_spawned, 6, "bursts at steps 4, 14, 24");
}

#[test]
fn refusals_are_named() {
    let mut v = base();
    v["extensions"] = json!({"NoiseModule": {"enabled": true}});
    let e = ParticleSpec::from_json(&v.to_string()).unwrap_err();
    assert_eq!(e.code, "TG-PART-004");
    assert!(e.message.contains("NoiseModule"), "{}", e.message);

    let mut v = base();
    v["shape"]["geometry"] = json!({"kind": "donut", "radius": 1.0, "donut_radius": 0.2});
    let e = ParticleSpec::from_json(&v.to_string()).unwrap_err();
    assert_eq!(e.code, "TG-PART-003");
    assert!(e.message.contains("donut"), "{}", e.message);

    let mut v = base();
    v["format"] = json!("torogao-particles/99");
    let e = ParticleSpec::from_json(&v.to_string()).unwrap_err();
    assert_eq!(e.code, "TG-PART-001");

    let mut v = base();
    v["size_over_life"] = json!([[0.5, 1.0], [0.25, 1.0]]);
    let e = ParticleSpec::from_json(&v.to_string()).unwrap_err();
    assert_eq!(e.code, "TG-PART-005");

    let mut v = base();
    v["emitter"]["bursts"] = json!([{"frame": 600, "count": 1}]);
    let e = ParticleSpec::from_json(&v.to_string()).unwrap_err();
    assert_eq!(e.code, "TG-PART-006");

    let mut v = base();
    v["shape"]["direction"] = json!([0.0, 0.0, 0.0]);
    let e = ParticleSpec::from_json(&v.to_string()).unwrap_err();
    assert_eq!(e.code, "TG-PART-007");

    // Every refused module on the census list refuses by name.
    for name in torogao_particles::REFUSED_MODULES {
        let mut v = base();
        v["extensions"] = json!({ *name: {} });
        let e = ParticleSpec::from_json(&v.to_string()).unwrap_err();
        assert_eq!(e.code, "TG-PART-004", "{name}");
        assert!(e.message.contains(name), "{name}: {}", e.message);
    }
}

#[test]
fn twin_run_identical_for_mixed_spec() {
    let mut v = base();
    v["shape"]["geometry"] =
        json!({"kind": "cone", "angle_deg": 30.0, "radius": 0.5, "length": 2.0});
    v["shape"]["spread_deg"] = json!(10.0);
    v["shape"]["random_position_amount"] = json!(0.5);
    v["initial"]["speed"] = json!({"kind": "between", "min": 1.0, "max": 3.0});
    v["initial"]["lifetime_sec"] = json!({"kind": "between", "min": 0.5, "max": 2.0});
    v["initial"]["gravity_modifier"] = json!(0.5);
    v["emitter"]["rate_per_sec"] = json!(45.0);
    let mut a = world(v.clone());
    let mut b = world(v);
    for _ in 0..300 {
        a.step();
        b.step();
    }
    assert_eq!(a.state_hash(), b.state_hash());
    assert!(a.total_spawned > 100);
}
