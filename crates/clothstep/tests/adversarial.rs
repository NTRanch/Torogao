//! Adversarial tests: invalid input is rejected with typed
//! errors, degenerate configurations stay bounded and NaN-free,
//! zero stiffness contributes exactly zero, and runs are
//! bit-deterministic.

use clothstep::{Cloth, ClothError, Collider, Params, Stitch, Vec3};

fn valid_params() -> Params {
    Params::new(
        0.01,
        [0.0, -9.81, 0.0],
        100.0,
        1.0,
        1.0,
        10.0,
        0.05,
        20,
        1e-10,
    )
    .expect("params are valid")
}

fn one_vertex() -> Cloth {
    Cloth::new(
        vec![[0.0, 0.0, 0.0]],
        vec![[0.0; 3]],
        vec![1.0],
        vec![false],
        vec![],
        vec![],
        vec![],
    )
    .expect("single vertex cloth is valid")
}

#[test]
fn nan_position_is_a_construction_error() {
    let result = Cloth::new(
        vec![[f64::NAN, 0.0, 0.0]],
        vec![[0.0; 3]],
        vec![1.0],
        vec![false],
        vec![],
        vec![],
        vec![],
    );
    assert!(matches!(
        result,
        Err(ClothError::NonFinite {
            what: "positions",
            ..
        })
    ));
}

#[test]
fn infinite_velocity_is_a_construction_error() {
    let result = Cloth::new(
        vec![[0.0, 0.0, 0.0]],
        vec![[f64::INFINITY, 0.0, 0.0]],
        vec![1.0],
        vec![false],
        vec![],
        vec![],
        vec![],
    );
    assert!(matches!(result, Err(ClothError::NonFinite { .. })));
}

#[test]
fn zero_area_rest_triangle_is_an_error() {
    let result = Cloth::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
        vec![[0.0; 3]; 3],
        vec![1.0; 3],
        vec![false; 3],
        vec![[0, 1, 2]],
        vec![],
        vec![],
    );
    assert!(matches!(result, Err(ClothError::DegenerateTriangle { .. })));
}

#[test]
fn out_of_range_indices_are_errors() {
    let triangle_result = Cloth::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        vec![[0.0; 3]; 3],
        vec![1.0; 3],
        vec![false; 3],
        vec![[0, 1, 7]],
        vec![],
        vec![],
    );
    assert!(matches!(
        triangle_result,
        Err(ClothError::IndexOutOfRange { .. })
    ));
    let stitch_result = Cloth::new(
        vec![[0.0, 0.0, 0.0]],
        vec![[0.0; 3]],
        vec![1.0],
        vec![false],
        vec![],
        vec![Stitch {
            a: 0,
            b: 3,
            rest_length: 1.0,
            stiffness: 1.0,
        }],
        vec![],
    );
    assert!(matches!(
        stitch_result,
        Err(ClothError::IndexOutOfRange { .. })
    ));
}

#[test]
fn non_positive_dt_is_an_error() {
    for dt in [0.0, -0.01, f64::NAN] {
        let result = Params::new(dt, [0.0, 0.0, 0.0], 0.0, 0.0, 0.0, 0.0, 0.0, 1, 0.0);
        assert!(
            matches!(result, Err(ClothError::InvalidParam { what: "dt", .. })),
            "dt = {dt} was accepted"
        );
    }
}

#[test]
fn zero_iterations_max_is_bounded_and_moves_nothing() {
    let mut cloth = Cloth::new(
        vec![[1.0, 2.0, 3.0]],
        vec![[4.0, 5.0, 6.0]],
        vec![1.0],
        vec![false],
        vec![],
        vec![],
        vec![],
    )
    .expect("cloth is valid");
    let p = Params::new(0.1, [0.0, -9.81, 0.0], 0.0, 0.0, 0.0, 0.0, 0.0, 0, 0.0)
        .expect("params are valid");
    let report = cloth.step(&p, &[]).expect("step");
    assert_eq!(report.iterations, 0);
    assert_eq!(cloth.positions(), &[[1.0, 2.0, 3.0]]);
    assert_eq!(cloth.velocities(), &[[0.0, 0.0, 0.0]]);
}

#[test]
fn all_pinned_cloth_steps_without_motion_or_nan() {
    let positions: Vec<Vec3> = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ];
    let mut cloth = Cloth::new(
        positions.clone(),
        vec![[1.0; 3]; 4],
        vec![1.0; 4],
        vec![true; 4],
        vec![[0, 1, 2], [1, 3, 2]],
        vec![],
        vec![],
    )
    .expect("cloth is valid");
    let report = cloth.step(&valid_params(), &[]).expect("step");
    assert_eq!(cloth.positions(), positions.as_slice());
    assert!(cloth.velocities().iter().all(|v| *v == [0.0, 0.0, 0.0]));
    assert!(report.energy_after.is_finite());
}

#[test]
fn empty_cloth_steps_cleanly() {
    let mut cloth = Cloth::new(vec![], vec![], vec![], vec![], vec![], vec![], vec![])
        .expect("empty cloth is valid");
    let colliders = [Collider::Sphere {
        center: [0.0, 0.0, 0.0],
        radius: 1.0,
    }];
    let report = cloth.step(&valid_params(), &colliders).expect("step");
    assert_eq!(report.iterations, 0);
    assert_eq!(report.energy_before, 0.0);
    assert_eq!(report.energy_after, 0.0);
    assert_eq!(report.gradient_norm, 0.0);
}

#[test]
fn zero_stiffness_terms_contribute_exactly_zero() {
    let cloth = Cloth::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.3, 1.0, 0.0]],
        vec![[0.0; 3]; 3],
        vec![1.0; 3],
        vec![false; 3],
        vec![[0, 1, 2]],
        vec![],
        vec![],
    )
    .expect("cloth is valid");
    let p = Params::new(0.01, [0.0, 0.0, 0.0], 0.0, 0.0, 0.0, 0.0, 0.5, 10, 0.0)
        .expect("params are valid");
    let displaced = vec![[0.1, 0.0, 0.2], [1.3, 0.1, 0.0], [0.2, 1.4, -0.3]];
    let membrane = cloth.psi_membrane(&displaced, &p).expect("eval");
    assert_eq!(membrane.energy, 0.0);
    assert!(membrane.gradient.iter().all(|g| *g == [0.0, 0.0, 0.0]));
    let colliders = [Collider::Plane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    }];
    let contact = cloth
        .psi_contact_colliders(&displaced, &p, &colliders)
        .expect("eval");
    assert_eq!(contact.energy, 0.0);
    assert!(contact.gradient.iter().all(|g| *g == [0.0, 0.0, 0.0]));
    let self_contact = cloth.psi_contact_self(&displaced, &p).expect("eval");
    assert_eq!(self_contact.energy, 0.0);
}

#[test]
fn identical_runs_are_bit_identical() {
    fn build() -> Cloth {
        let mut positions = Vec::new();
        let mut pinned = Vec::new();
        for row in 0..4 {
            for col in 0..3 {
                positions.push([0.25 * col as f64, -0.25 * row as f64, 0.0]);
                pinned.push(row == 0);
            }
        }
        let mut triangles = Vec::new();
        for row in 0..3 {
            for col in 0..2 {
                let a = row * 3 + col;
                triangles.push([a, a + 1, a + 3]);
                triangles.push([a + 1, a + 4, a + 3]);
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
        .expect("cloth is valid")
    }
    let colliders = [Collider::Plane {
        point: [0.0, -2.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    }];
    let mut first = build();
    let mut second = build();
    for _ in 0..10 {
        first.step(&valid_params(), &colliders).expect("step");
        second.step(&valid_params(), &colliders).expect("step");
    }
    let bits = |cloth: &Cloth| -> Vec<u64> {
        cloth
            .positions()
            .iter()
            .flat_map(|p| p.iter().map(|c| c.to_bits()))
            .collect()
    };
    assert_eq!(bits(&first), bits(&second));
}

#[test]
fn evaluation_rejects_wrong_length_positions() {
    let cloth = one_vertex();
    let result = cloth.psi_membrane(&[[0.0; 3], [1.0, 0.0, 0.0]], &valid_params());
    assert!(matches!(result, Err(ClothError::LengthMismatch { .. })));
}
