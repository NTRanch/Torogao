//! Validation tests: finite-difference gradient checks for every
//! energy term, minimiser energy decrease, ballistic exactness,
//! hanging-strip settle, and DAT margin integration.
//!
//! Finite differences: central differences with eps = 1e-6; the
//! stated tolerance is `1e-4 * (1 + |analytic|)`, which covers the
//! O(eps^2) truncation error and f64 roundoff at this eps.

use clothstep::{Anchor, Cloth, Collider, Params, Stitch, Vec3};

const FD_EPS: f64 = 1e-6;
const FD_TOL: f64 = 1e-4;

fn params(membrane: f64, bending: f64, stitch_scale: f64, contact: f64, thickness: f64) -> Params {
    Params::new(
        0.01,
        [0.0, -9.81, 0.0],
        membrane,
        bending,
        stitch_scale,
        contact,
        thickness,
        50,
        1e-12,
    )
    .expect("test params are valid")
}

fn fd_check<F>(energy: F, positions: &[Vec3], analytic: &[Vec3])
where
    F: Fn(&[Vec3]) -> f64,
{
    for vertex in 0..positions.len() {
        for component in 0..3 {
            let mut plus = positions.to_vec();
            let mut minus = positions.to_vec();
            plus[vertex][component] += FD_EPS;
            minus[vertex][component] -= FD_EPS;
            let numeric = (energy(&plus) - energy(&minus)) / (2.0 * FD_EPS);
            let expected = analytic[vertex][component];
            let tolerance = FD_TOL * (1.0 + expected.abs());
            assert!(
                (numeric - expected).abs() <= tolerance,
                "gradient mismatch at vertex {vertex} component {component}: \
                 numeric {numeric}, analytic {expected}"
            );
        }
    }
}

fn single_triangle() -> Cloth {
    Cloth::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.3, 1.0, 0.0]],
        vec![[0.0; 3]; 3],
        vec![1.0; 3],
        vec![false; 3],
        vec![[0, 1, 2]],
        vec![],
        vec![],
    )
    .expect("triangle cloth is valid")
}

#[test]
fn membrane_gradient_matches_finite_differences() {
    let cloth = single_triangle();
    let p = params(3.0, 0.0, 1.0, 0.0, 0.0);
    let positions = vec![[0.05, 0.02, 0.1], [1.1, -0.05, 0.2], [0.2, 1.15, -0.1]];
    let eval = cloth.psi_membrane(&positions, &p).expect("eval");
    fd_check(
        |point| cloth.psi_membrane(point, &p).expect("eval").energy,
        &positions,
        &eval.gradient,
    );
}

#[test]
fn bending_gradient_matches_finite_differences() {
    let cloth = Cloth::new(
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ],
        vec![[0.0; 3]; 4],
        vec![1.0; 4],
        vec![false; 4],
        vec![[0, 1, 2], [1, 3, 2]],
        vec![],
        vec![],
    )
    .expect("quad cloth is valid");
    let p = params(0.0, 2.5, 1.0, 0.0, 0.0);
    let positions = vec![
        [0.0, 0.0, 0.3],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.4],
    ];
    let eval = cloth.psi_bending(&positions, &p).expect("eval");
    assert!(eval.energy > 0.0, "folded quad has bending energy");
    fd_check(
        |point| cloth.psi_bending(point, &p).expect("eval").energy,
        &positions,
        &eval.gradient,
    );
}

#[test]
fn stitch_gradient_matches_finite_differences() {
    let cloth = Cloth::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
        vec![[0.0; 3]; 2],
        vec![1.0; 2],
        vec![false; 2],
        vec![],
        vec![Stitch {
            a: 0,
            b: 1,
            rest_length: 0.8,
            stiffness: 5.0,
        }],
        vec![],
    )
    .expect("stitch cloth is valid");
    let p = params(0.0, 0.0, 1.3, 0.0, 0.0);
    let positions = vec![[0.0, 0.0, 0.0], [1.4, 0.2, 0.1]];
    let eval = cloth.psi_stitches(&positions, &p).expect("eval");
    fd_check(
        |point| cloth.psi_stitches(point, &p).expect("eval").energy,
        &positions,
        &eval.gradient,
    );
}

#[test]
fn anchor_gradient_matches_finite_differences() {
    let cloth = Cloth::new(
        vec![[0.0, 0.0, 0.0]],
        vec![[0.0; 3]],
        vec![1.0],
        vec![false],
        vec![],
        vec![],
        vec![Anchor {
            vertex: 0,
            target: [0.5, 0.5, 0.0],
            stiffness: 4.0,
        }],
    )
    .expect("anchor cloth is valid");
    let p = params(0.0, 0.0, 1.0, 0.0, 0.0);
    let positions = vec![[0.2, -0.3, 0.6]];
    let eval = cloth.psi_anchors(&positions, &p).expect("eval");
    fd_check(
        |point| cloth.psi_anchors(point, &p).expect("eval").energy,
        &positions,
        &eval.gradient,
    );
}

#[test]
fn contact_collider_gradient_matches_finite_differences() {
    let cloth = Cloth::new(
        vec![[0.0, 0.0, 1.0]],
        vec![[0.0; 3]],
        vec![1.0],
        vec![false],
        vec![],
        vec![],
        vec![],
    )
    .expect("single vertex cloth is valid");
    let p = params(0.0, 0.0, 1.0, 10.0, 0.2);
    let colliders = [Collider::Plane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    }];
    let positions = vec![[0.3, -0.2, 0.05]];
    let eval = cloth
        .psi_contact_colliders(&positions, &p, &colliders)
        .expect("eval");
    assert!(eval.energy > 0.0, "vertex is inside the contact band");
    fd_check(
        |point| {
            cloth
                .psi_contact_colliders(point, &p, &colliders)
                .expect("eval")
                .energy
        },
        &positions,
        &eval.gradient,
    );
}

#[test]
fn contact_self_gradient_matches_finite_differences() {
    // Vertex 3 hovers 0.08 above triangle 0, projecting into its
    // interior; all other vertex-triangle distances are far outside
    // the 0.3 thickness, so the pair set is stable under the FD
    // perturbations.
    let cloth = Cloth::new(
        vec![
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.5, 0.5, 0.08],
            [3.0, 3.0, 1.0],
            [4.0, 0.5, 1.0],
        ],
        vec![[0.0; 3]; 6],
        vec![1.0; 6],
        vec![false; 6],
        vec![[0, 1, 2], [3, 4, 5]],
        vec![],
        vec![],
    )
    .expect("two-triangle cloth is valid");
    let p = params(0.0, 0.0, 1.0, 10.0, 0.3);
    let positions = cloth.positions().to_vec();
    let eval = cloth.psi_contact_self(&positions, &p).expect("eval");
    assert!(eval.energy > 0.0, "self-contact pair is active");
    fd_check(
        |point| cloth.psi_contact_self(point, &p).expect("eval").energy,
        &positions,
        &eval.gradient,
    );
}

/// A strip grid: `cols` x `rows` vertices, spacing 0.25, top row
/// (y = 0) optionally pinned, hanging toward -y.
fn strip(cols: usize, rows: usize, pin_top: bool) -> Cloth {
    let mut positions = Vec::new();
    let mut pinned = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            positions.push([0.25 * col as f64, -0.25 * row as f64, 0.0]);
            pinned.push(pin_top && row == 0);
        }
    }
    let mut triangles = Vec::new();
    for row in 0..rows - 1 {
        for col in 0..cols - 1 {
            let a = row * cols + col;
            let b = a + 1;
            let c = a + cols;
            let d = c + 1;
            triangles.push([a, b, c]);
            triangles.push([b, d, c]);
        }
    }
    let count = positions.len();
    Cloth::new(
        positions,
        vec![[0.0; 3]; count],
        vec![0.1; count],
        pinned,
        triangles,
        vec![],
        vec![],
    )
    .expect("strip cloth is valid")
}

#[test]
fn minimiser_strictly_decreases_energy_on_displaced_strip() {
    let mut cloth = strip(3, 4, true);
    let p = params(100.0, 5.0, 1.0, 0.0, 0.0);
    let report = cloth.step(&p, &[]).expect("step");
    assert!(report.iterations > 0, "minimiser did work");
    assert!(
        report.energy_after < report.energy_before,
        "energy {} !< {}",
        report.energy_after,
        report.energy_before
    );
}

#[test]
fn free_vertex_follows_ballistic_predictor_exactly() {
    let mut cloth = Cloth::new(
        vec![[1.0, 2.0, 3.0]],
        vec![[1.0, 2.0, 3.0]],
        vec![2.0],
        vec![false],
        vec![],
        vec![],
        vec![],
    )
    .expect("single vertex cloth is valid");
    let p = Params::new(0.1, [0.0, -9.81, 0.0], 0.0, 0.0, 0.0, 0.0, 0.0, 10, 1e-14)
        .expect("params are valid");
    let report = cloth.step(&p, &[]).expect("step");
    // Predictor: x + h v + h^2 g, componentwise.
    let expected = [1.0 + 0.1, 2.0 + 0.2 - 0.0981, 3.0 + 0.3];
    for (component, (&actual, &want)) in
        cloth.positions()[0].iter().zip(expected.iter()).enumerate()
    {
        assert!(
            (actual - want).abs() <= 1e-12,
            "component {component}: {actual} != {want}"
        );
    }
    assert!(report.energy_after.abs() <= 1e-18);
}

#[test]
fn pinned_top_strip_settles_hanging() {
    // The incremental potential is minimised within every step
    // (Armijo guarantee: energy_after <= energy_before). Across
    // steps, gravity feeds energy in through the predictor, so the
    // settle signal is decaying velocity and a stretched hanging
    // equilibrium below the start — both asserted here over 400
    // steps, with the tail energy below the early transient.
    let mut cloth = strip(2, 5, true);
    let p = params(200.0, 1.0, 1.0, 0.0, 0.0);
    let lowest_start = cloth.positions().last().expect("vertex")[1];
    let speed = |cloth: &Cloth| -> f64 {
        cloth
            .velocities()
            .iter()
            .map(|v| v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
            .fold(0.0f64, f64::max)
            .sqrt()
    };
    let mut transient_speed = 0.0f64;
    let mut transient_energy = 0.0f64;
    let mut tail_speed = 0.0f64;
    let mut last_energy = f64::INFINITY;
    for step_index in 0..400 {
        let report = cloth.step(&p, &[]).expect("step");
        assert!(
            report.energy_after <= report.energy_before + 1e-9,
            "step {step_index} increased energy"
        );
        if (20..60).contains(&step_index) {
            transient_speed = transient_speed.max(speed(&cloth));
            transient_energy = transient_energy.max(report.energy_after);
        }
        if step_index >= 380 {
            tail_speed = tail_speed.max(speed(&cloth));
        }
        last_energy = report.energy_after;
    }
    assert!(
        tail_speed < 0.25 * transient_speed,
        "strip did not settle: tail speed {tail_speed}, transient {transient_speed}"
    );
    assert!(
        last_energy < transient_energy,
        "tail energy {last_energy} !< transient {transient_energy}"
    );
    let lowest_end = cloth.positions().last().expect("vertex")[1];
    assert!(
        lowest_end < lowest_start - 0.05,
        "lowest vertex {lowest_end} did not hang below {lowest_start}"
    );
    assert!(
        cloth
            .positions()
            .iter()
            .all(|p| p.iter().all(|c| c.is_finite()))
    );
}

#[test]
fn dat_keeps_driven_vertex_outside_plane_margin() {
    let mut cloth = Cloth::new(
        vec![[0.0, 0.0, 0.3]],
        vec![[0.0, 0.0, -5.0]],
        vec![1.0],
        vec![false],
        vec![],
        vec![],
        vec![],
    )
    .expect("single vertex cloth is valid");
    let p = Params::new(0.1, [0.0, 0.0, 0.0], 0.0, 0.0, 0.0, 50.0, 0.1, 20, 1e-12)
        .expect("params are valid");
    let colliders = [Collider::Plane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    }];
    let mut saw_truncation = false;
    for _ in 0..5 {
        let report = cloth.step(&p, &colliders).expect("step");
        saw_truncation |= report.dat_truncated;
        let z = cloth.positions()[0][2];
        assert!(z.is_finite());
        assert!(z >= 0.1 - 1e-9, "vertex crossed the DAT margin: z = {z}");
    }
    assert!(saw_truncation, "DAT truncation engaged at least once");
}

#[test]
fn anchor_targets_update_moves_the_pull() {
    let mut cloth = Cloth::new(
        vec![[0.0, 0.0, 0.0]],
        vec![[0.0; 3]],
        vec![1.0],
        vec![false],
        vec![],
        vec![],
        vec![Anchor {
            vertex: 0,
            target: [1.0, 0.0, 0.0],
            stiffness: 4.0,
        }],
    )
    .expect("anchor cloth is valid");
    let p = params(0.0, 0.0, 1.0, 0.0, 0.0);
    let positions = vec![[0.0, 0.0, 0.0]];
    let before = cloth.psi_anchors(&positions, &p).expect("eval");
    assert_eq!(before.gradient[0], [-4.0, 0.0, 0.0]);
    cloth
        .update_anchor_targets(&[[0.0, 2.0, 0.0]])
        .expect("update");
    let after = cloth.psi_anchors(&positions, &p).expect("eval");
    assert_eq!(after.gradient[0], [0.0, -8.0, 0.0]);
    assert_eq!(cloth.anchor_targets(), vec![[0.0, 2.0, 0.0]]);
    // Wrong length and non-finite targets are refused and
    // leave the state unchanged.
    assert!(cloth.update_anchor_targets(&[]).is_err());
    assert!(
        cloth
            .update_anchor_targets(&[[f64::NAN, 0.0, 0.0]])
            .is_err()
    );
    assert_eq!(cloth.anchor_targets(), vec![[0.0, 2.0, 0.0]]);
}
