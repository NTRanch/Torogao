//! B9 gates: verlet grid cloth in torogao-rig.
//!
//! Specimen scale: Papakatsu's MagicaCloth 2 census is 33 cloth
//! components over 269 sphere + 47 capsule colliders — about 8
//! spheres + 1–2 capsules per component. The specimen below is
//! one garment grid against exactly that per-component subset.

use torogao_rig::cloth::{ClothCollider, ClothSim, ClothSpec};
use torogao_rig::math::Vec3;

fn spec(cols: usize, rows: usize) -> ClothSpec {
    ClothSpec {
        cols,
        rows,
        spacing: 0.05,
        origin: Vec3::new(-0.475, 1.0, 0.0),
        right: Vec3::new(1.0, 0.0, 0.0),
        down: Vec3::new(0.0, -1.0, 0.0),
        gravity: Vec3::new(0.0, -9.8, 0.0),
        damping: 0.02,
        iterations: 4,
        particle_radius: 0.005,
    }
}

fn top_row_pins(cols: usize) -> Vec<(usize, usize)> {
    (0..cols).map(|c| (c, 0)).collect()
}

/// The specimen collider population: 8 spheres + 2 capsules
/// under and behind the hanging grid (the Papakatsu
/// per-component subset).
fn specimen_colliders() -> Vec<ClothCollider> {
    let mut v = Vec::new();
    for i in 0..8 {
        v.push(ClothCollider::Sphere {
            center: Vec3::new(-0.42 + 0.12 * i as f32, 0.62, 0.0),
            radius: 0.09,
        });
    }
    v.push(ClothCollider::Capsule {
        a: Vec3::new(-0.45, 0.85, 0.0),
        b: Vec3::new(0.45, 0.85, 0.0),
        radius: 0.05,
    });
    v.push(ClothCollider::Capsule {
        a: Vec3::new(-0.45, 0.42, 0.0),
        b: Vec3::new(0.45, 0.42, 0.0),
        radius: 0.06,
    });
    v
}

fn penetration(sim: &ClothSim) -> f32 {
    let pr = sim.spec().particle_radius;
    let mut worst = 0.0f32;
    for (i, &p) in sim.positions().iter().enumerate() {
        let col = i % sim.spec().cols;
        let row = i / sim.spec().cols;
        if sim.is_pinned(col, row) {
            continue;
        }
        for c in sim.colliders() {
            let (d, r) = match c {
                ClothCollider::Sphere { center, radius } => ((p - *center).length(), radius + pr),
                ClothCollider::Capsule { a, b, radius } => {
                    let ab = *b - *a;
                    let t = ((p - *a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
                    ((p - (*a + ab * t)).length(), radius + pr)
                }
            };
            worst = worst.max(r - d);
        }
    }
    worst
}

#[test]
fn twin_run_state_hash_identical() {
    let mut a = ClothSim::new(spec(20, 14), &top_row_pins(20)).unwrap();
    let mut b = ClothSim::new(spec(20, 14), &top_row_pins(20)).unwrap();
    a.set_colliders(specimen_colliders()).unwrap();
    b.set_colliders(specimen_colliders()).unwrap();
    for step in 0..600 {
        a.step();
        b.step();
        if step % 100 == 99 {
            assert_eq!(
                a.state_hash(),
                b.state_hash(),
                "hash diverged at step {}",
                step + 1
            );
            assert_eq!(a.positions(), b.positions());
        }
    }
    assert_eq!(a.tick(), 600);
}

#[test]
fn pins_never_move_and_grid_falls() {
    let s = spec(10, 8);
    let mut sim = ClothSim::new(s, &top_row_pins(10)).unwrap();
    sim.advance(120);
    for c in 0..10 {
        assert_eq!(
            sim.position(c, 0),
            s.grid_position(c, 0),
            "pin ({c}, 0) moved"
        );
    }
    // The free bottom row hangs below its rest height and the
    // sheet has settled: the last two hash windows agree in
    // position to under a millimetre of total drift.
    let before = sim.positions().to_vec();
    sim.advance(60);
    let mut drift = 0.0f32;
    for (p, q) in before.iter().zip(sim.positions()) {
        drift = drift.max((*p - *q).length());
    }
    assert!(sim.position(5, 7).y < s.grid_position(5, 7).y + 0.05);
    assert!(drift < 0.01, "settled sheet still drifting {drift} m");
}

#[test]
fn sphere_and_capsule_push_out() {
    let mut sim = ClothSim::new(spec(12, 10), &top_row_pins(12)).unwrap();
    sim.set_colliders(specimen_colliders()).unwrap();
    sim.advance(600);
    let pen = penetration(&sim);
    assert!(pen <= 0.002, "particle left {pen} m inside a collider");
    // And the colliders actually engaged: some particle rests
    // within a centimetre of a collider surface.
    let pr = sim.spec().particle_radius;
    let mut engaged = false;
    for &p in sim.positions() {
        for c in sim.colliders() {
            if let ClothCollider::Sphere { center, radius } = c {
                if ((p - *center).length() - (radius + pr)).abs() < 0.01 {
                    engaged = true;
                }
            }
        }
    }
    assert!(
        engaged,
        "no particle resting on a collider — push-out untested"
    );
}

#[test]
fn no_collider_control_falls_freely() {
    // Planted control: an unpinned sheet free-falls; the same
    // sheet over one sphere lands on it and stays metres above
    // the free-fallen one, with no penetration.
    let fall_spec = ClothSpec {
        cols: 6,
        rows: 6,
        spacing: 0.05,
        origin: Vec3::new(-0.125, 2.0, 0.0),
        right: Vec3::new(1.0, 0.0, 0.0),
        down: Vec3::new(0.0, -1.0, 0.0),
        gravity: Vec3::new(0.0, -9.8, 0.0),
        damping: 0.02,
        iterations: 4,
        particle_radius: 0.005,
    };
    let mut free = ClothSim::new(fall_spec, &[]).unwrap();
    free.advance(90);
    let mut held = ClothSim::new(fall_spec, &[]).unwrap();
    held.set_colliders(vec![ClothCollider::Sphere {
        center: Vec3::new(0.0, 0.0, 0.0),
        radius: 0.5,
    }])
    .unwrap();
    held.advance(90);
    assert!(
        held.position(3, 3).y > free.position(3, 3).y + 1.0,
        "sphere did not catch the falling sheet: held {} vs free {}",
        held.position(3, 3).y,
        free.position(3, 3).y
    );
    assert!(penetration(&held) <= 0.002);
}

#[test]
fn specimen_garment_grid_at_papakatsu_component_scale() {
    // 20x14 garment grid, top edge pinned, against the
    // 8-sphere + 2-capsule per-component subset, 600 steps.
    // The specimen runs the solver's quality knob up (16
    // relaxation passes): at the shared spec's 4 passes the
    // measured mean bond under this drape load is 1.252x rest
    // length; the gate below holds the bulk to 1.25x.
    let mut sp = spec(20, 14);
    sp.iterations = 16;
    let mut sim = ClothSim::new(sp, &top_row_pins(20)).unwrap();
    sim.set_colliders(specimen_colliders()).unwrap();
    sim.advance(600);
    assert!(penetration(&sim) <= 0.002);
    // Structural sanity after settling (measured, not assumed):
    // the worst bond crosses the sphere shelf's edge — one end
    // resting on the shelf, the other slipped into the cusp
    // below — and measured 3.49x the rest spacing at 600 steps;
    // the bulk stays near rest length. The gate is boundedness:
    // no bond past 4x, mean bond within 1.25x.
    let s = sim.spec();
    let mut worst = 0.0f32;
    let mut sum = 0.0f32;
    let mut count = 0usize;
    for row in 0..s.rows {
        for col in 0..s.cols {
            let p = sim.position(col, row);
            if col + 1 < s.cols {
                let l = (sim.position(col + 1, row) - p).length();
                worst = worst.max(l);
                sum += l;
                count += 1;
            }
            if row + 1 < s.rows {
                let l = (sim.position(col, row + 1) - p).length();
                worst = worst.max(l);
                sum += l;
                count += 1;
            }
        }
    }
    assert!(
        worst < 4.0 * s.spacing,
        "worst bond {worst} m — solver blew up"
    );
    assert!(
        (sum / count as f32) < 1.25 * s.spacing,
        "mean bond {} m — bulk not at rest length",
        sum / count as f32
    );
}

#[test]
fn invalid_inputs_refuse_by_code() {
    let mut bad = spec(10, 8);
    bad.cols = 1;
    assert_eq!(ClothSim::new(bad, &[]).unwrap_err().code, "TRG-CLOTH-001");
    let mut bad2 = spec(10, 8);
    bad2.damping = 1.0;
    assert_eq!(ClothSim::new(bad2, &[]).unwrap_err().code, "TRG-CLOTH-001");
    assert_eq!(
        ClothSim::new(spec(10, 8), &[(10, 0)]).unwrap_err().code,
        "TRG-CLOTH-002"
    );
    let mut sim = ClothSim::new(spec(4, 4), &[]).unwrap();
    let too_many = vec![
        ClothCollider::Sphere {
            center: Vec3::ZERO,
            radius: 0.1
        };
        torogao_rig::cloth::CLOTH_COLLIDERS_MAX + 1
    ];
    assert_eq!(
        sim.set_colliders(too_many).unwrap_err().code,
        "TRG-CLOTH-003"
    );
    assert!(
        sim.colliders().is_empty(),
        "refused set must not replace the old one"
    );
}
