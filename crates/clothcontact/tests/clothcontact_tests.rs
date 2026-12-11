//! Test suite for `clothcontact`, split evenly between validation
//! tests (known-answer geometry) and adversarial tests (degenerate,
//! invalid, and boundary inputs). All expected values are
//! hand-computed.

use clothcontact::{
    Collider, ContactError, add, cross, dat_truncate_all, dat_truncate_vertex, dot,
    edge_edge_pairs, norm, point_triangle_closest, point_triangle_dist2, scale,
    segment_segment_dist2, sub, validate_colliders, vertex_triangle_pairs,
};

const TOL: f64 = 1e-12;

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= TOL,
        "expected {expected}, got {actual}"
    );
}

fn assert_vec_close(actual: [f64; 3], expected: [f64; 3]) {
    for axis in 0..3 {
        assert_close(actual[axis], expected[axis]);
    }
}

// ---------------------------------------------------------------------------
// Validation tests
// ---------------------------------------------------------------------------

#[test]
fn vec_helpers_are_consistent() {
    let a = [1.0, 2.0, 3.0];
    let b = [4.0, -5.0, 6.0];
    assert_vec_close(add(a, b), [5.0, -3.0, 9.0]);
    assert_vec_close(sub(a, b), [-3.0, 7.0, -3.0]);
    assert_vec_close(scale(a, 2.0), [2.0, 4.0, 6.0]);
    assert_close(dot(a, b), 12.0);
    assert_vec_close(cross([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
    assert_close(norm([3.0, 4.0, 0.0]), 5.0);
}

#[test]
fn point_triangle_face_region() {
    // Point above the centroid of a z=0 triangle projects to the centroid.
    let (closest, bary) = point_triangle_closest(
        [1.0, 1.0, 2.0],
        [0.0, 0.0, 0.0],
        [3.0, 0.0, 0.0],
        [0.0, 3.0, 0.0],
    );
    assert_vec_close(closest, [1.0, 1.0, 0.0]);
    assert_vec_close(bary, [1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0]);
    assert_close(
        point_triangle_dist2(
            [1.0, 1.0, 2.0],
            [0.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [0.0, 3.0, 0.0],
        ),
        4.0,
    );
}

#[test]
fn point_triangle_edge_region() {
    // Point beyond edge AB (the x-axis edge) projects onto its midpoint.
    let (closest, bary) = point_triangle_closest(
        [1.0, -1.0, 0.0],
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 2.0, 0.0],
    );
    assert_vec_close(closest, [1.0, 0.0, 0.0]);
    assert_vec_close(bary, [0.5, 0.5, 0.0]);
}

#[test]
fn point_triangle_vertex_region() {
    // Point past vertex A projects exactly onto A.
    let (closest, bary) = point_triangle_closest(
        [-1.0, -2.0, 1.0],
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 2.0, 0.0],
    );
    assert_vec_close(closest, [0.0, 0.0, 0.0]);
    assert_vec_close(bary, [1.0, 0.0, 0.0]);
}

#[test]
fn segment_segment_skew_lines() {
    // x-axis segment vs a z-crossing segment offset by 1 in y:
    // closest points are the two midpoints, distance 1.
    let (dist2, s, t) = segment_segment_dist2(
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.5, 1.0, 1.0],
        [0.5, 1.0, -1.0],
    );
    assert_close(dist2, 1.0);
    assert_close(s, 0.5);
    assert_close(t, 0.5);
}

#[test]
fn segment_segment_parallel() {
    let (dist2, _, _) = segment_segment_dist2(
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [2.0, 1.0, 0.0],
    );
    assert_close(dist2, 1.0);
}

#[test]
fn segment_segment_intersecting() {
    // Crossing diagonals meet at (0.5, 0.5, 0).
    let (dist2, s, t) = segment_segment_dist2(
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
    );
    assert_close(dist2, 0.0);
    assert_close(s, 0.5);
    assert_close(t, 0.5);
}

#[test]
fn collider_signed_distances_and_closest_points() {
    let plane = Collider::Plane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 0.0, 2.0], // non-unit on purpose
    };
    assert_close(plane.signed_distance([1.0, 2.0, 3.0]), 3.0);
    assert_close(plane.signed_distance([0.0, 0.0, -1.5]), -1.5);
    assert_vec_close(plane.closest_point([1.0, 2.0, 3.0]), [1.0, 2.0, 0.0]);

    let sphere = Collider::Sphere {
        center: [1.0, 0.0, 0.0],
        radius: 2.0,
    };
    assert_close(sphere.signed_distance([1.0, 0.0, 5.0]), 3.0);
    assert_close(sphere.signed_distance([1.0, 0.0, 0.0]), -2.0);
    assert_vec_close(sphere.closest_point([1.0, 0.0, 5.0]), [1.0, 0.0, 2.0]);

    let capsule = Collider::Capsule {
        a: [0.0, 0.0, 0.0],
        b: [2.0, 0.0, 0.0],
        radius: 0.5,
    };
    // Beside the axis midpoint: distance 1 to the axis, minus radius.
    assert_close(capsule.signed_distance([1.0, 1.0, 0.0]), 0.5);
    // Past the b cap along the axis: distance 1 to b, minus radius.
    assert_close(capsule.signed_distance([3.0, 0.0, 0.0]), 0.5);
    assert_vec_close(capsule.closest_point([1.0, 1.0, 0.0]), [1.0, 0.5, 0.0]);
}

/// Small hand-computed mesh: a unit square in z=0 split into two
/// triangles, plus a vertex hovering 0.1 above the shared diagonal.
fn sample_positions() -> Vec<[f64; 3]> {
    vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.5, 0.5, 0.1],
    ]
}

fn sample_triangles() -> Vec<[usize; 3]> {
    vec![[0, 1, 2], [0, 2, 3]]
}

#[test]
fn vertex_triangle_pairs_hand_computed() {
    // Only the hovering vertex is within 0.2 of a triangle it is not
    // a corner of; the square's own vertices are >= ~0.707 away from
    // the opposite triangle.
    let pairs = vertex_triangle_pairs(&sample_positions(), &sample_triangles(), 0.2);
    assert_eq!(pairs, vec![(4, 0), (4, 1)]);
    // Below the hover height there are no pairs at all.
    let pairs = vertex_triangle_pairs(&sample_positions(), &sample_triangles(), 0.05);
    assert_eq!(pairs, Vec::<(usize, usize)>::new());
}

#[test]
fn edge_edge_pairs_hand_computed() {
    // Two parallel rails 0.1 apart, plus one far-away segment.
    let positions = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.1, 0.0],
        [1.0, 0.1, 0.0],
        [5.0, 5.0, 5.0],
        [6.0, 5.0, 5.0],
    ];
    let edges = vec![[0, 1], [2, 3], [4, 5]];
    let pairs = edge_edge_pairs(&positions, &edges, 0.2);
    assert_eq!(pairs, vec![(0, 1)]);
    let pairs = edge_edge_pairs(&positions, &edges, 0.05);
    assert_eq!(pairs, Vec::<(usize, usize)>::new());
}

#[test]
fn dat_plane_stops_at_margin() {
    let plane = Collider::Plane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    };
    // From z=1 moving down 2, with margin 0.25: (1 - 0.25) / 2.
    let alpha = dat_truncate_vertex([0.0, 0.0, 1.0], [0.0, 0.0, -2.0], &[plane], 0.25);
    assert_close(alpha, 0.375);
}

#[test]
fn dat_parallel_motion_untruncated() {
    let plane = Collider::Plane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    };
    let alpha = dat_truncate_vertex([0.0, 0.0, 1.0], [3.0, -2.0, 0.0], &[plane], 0.25);
    assert_close(alpha, 1.0);
    // Moving away is also untruncated.
    let alpha = dat_truncate_vertex([0.0, 0.0, 1.0], [0.0, 0.0, 5.0], &[plane], 0.25);
    assert_close(alpha, 1.0);
}

#[test]
fn dat_sphere_stops_at_margin_shell() {
    let sphere = Collider::Sphere {
        center: [0.0, 0.0, 0.0],
        radius: 1.0,
    };
    // From z=3 moving down 4, margin 0.5: the shell is at z=1.5,
    // so alpha = (3 - 1.5) / 4.
    let alpha = dat_truncate_vertex([0.0, 0.0, 3.0], [0.0, 0.0, -4.0], &[sphere], 0.5);
    assert_close(alpha, 0.375);
    // A miss stays untruncated.
    let alpha = dat_truncate_vertex([5.0, 0.0, 3.0], [0.0, 0.0, -4.0], &[sphere], 0.5);
    assert_close(alpha, 1.0);
}

#[test]
fn dat_capsule_cylinder_and_cap() {
    let capsule = Collider::Capsule {
        a: [-1.0, 0.0, 0.0],
        b: [1.0, 0.0, 0.0],
        radius: 0.5,
    };
    // Approaching the cylindrical side from y=2 down 4: shell at
    // y=0.5, alpha = (2 - 0.5) / 4.
    let alpha = dat_truncate_vertex([0.0, 2.0, 0.0], [0.0, -4.0, 0.0], &[capsule], 0.0);
    assert_close(alpha, 0.375);
    // Approaching the b cap head-on from x=3 down 4 along the axis:
    // shell at x=1.5, alpha = (3 - 1.5) / 4.
    let alpha = dat_truncate_vertex([3.0, 0.0, 0.0], [-4.0, 0.0, 0.0], &[capsule], 0.0);
    assert_close(alpha, 0.375);
}

#[test]
fn dat_truncate_all_matches_per_vertex() {
    let sphere = Collider::Sphere {
        center: [0.0, 0.0, 0.0],
        radius: 1.0,
    };
    let positions = vec![[0.0, 0.0, 3.0], [5.0, 5.0, 5.0]];
    let deltas = vec![[0.0, 0.0, -4.0], [1.0, 0.0, 0.0]];
    let alphas = dat_truncate_all(&positions, &deltas, &[sphere], 0.5);
    assert_eq!(alphas.len(), 2);
    assert_close(alphas[0], 0.375);
    assert_close(alphas[1], 1.0);
}

// ---------------------------------------------------------------------------
// Adversarial tests
// ---------------------------------------------------------------------------

#[test]
fn degenerate_triangle_collinear_points() {
    // Collinear "triangle" on the x-axis; the closest point is on AB.
    let (closest, bary) = point_triangle_closest(
        [0.5, 1.0, 0.0],
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
    );
    assert_vec_close(closest, [0.5, 0.0, 0.0]);
    assert_vec_close(bary, [0.5, 0.5, 0.0]);
    assert_close(
        point_triangle_dist2(
            [0.5, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
        ),
        1.0,
    );
}

#[test]
fn degenerate_triangle_coincident_points() {
    let (closest, bary) = point_triangle_closest(
        [4.0, 5.0, 6.0],
        [1.0, 1.0, 1.0],
        [1.0, 1.0, 1.0],
        [1.0, 1.0, 1.0],
    );
    assert_vec_close(closest, [1.0, 1.0, 1.0]);
    assert_close(bary[0] + bary[1] + bary[2], 1.0);
}

#[test]
fn segment_segment_both_zero_length() {
    // Two points, 3-4-5 apart.
    let (dist2, s, t) = segment_segment_dist2(
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [3.0, 4.0, 0.0],
        [3.0, 4.0, 0.0],
    );
    assert_close(dist2, 25.0);
    assert_close(s, 0.0);
    assert_close(t, 0.0);
}

#[test]
fn segment_segment_one_zero_length() {
    // Point at (0, 1, 0) vs the x-axis segment: closest at origin end.
    let (dist2, s, t) = segment_segment_dist2(
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
    );
    assert_close(dist2, 1.0);
    assert_close(s, 0.0);
    assert_close(t, 0.5);
}

#[test]
fn dat_start_inside_collider_is_zero() {
    let sphere = Collider::Sphere {
        center: [0.0, 0.0, 0.0],
        radius: 1.0,
    };
    // Start inside the sphere, moving outward: alpha must be 0,
    // never a truncation "outward" into a worse bookkeeping state.
    let alpha = dat_truncate_vertex([0.0, 0.0, 0.5], [0.0, 0.0, 4.0], &[sphere], 0.0);
    assert_close(alpha, 0.0);
    // Start outside the sphere but inside the margin shell.
    let alpha = dat_truncate_vertex([0.0, 0.0, 1.2], [0.0, 0.0, 4.0], &[sphere], 0.5);
    assert_close(alpha, 0.0);
    // Start below a plane (inside its solid half-space).
    let plane = Collider::Plane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    };
    let alpha = dat_truncate_vertex([0.0, 0.0, -1.0], [0.0, 0.0, 4.0], &[plane], 0.0);
    assert_close(alpha, 0.0);
}

#[test]
fn dat_grazing_ray_nearly_parallel_to_plane() {
    let plane = Collider::Plane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    };
    // Descent of 0.001 over the whole step from z=1, margin 0.5: the
    // crossing fraction is 500, far past the segment end.
    let alpha = dat_truncate_vertex([0.0, 0.0, 1.0], [10.0, 0.0, -0.001], &[plane], 0.5);
    assert_close(alpha, 1.0);
    // Exactly tangent to a sphere: touches the shell but never
    // enters, so no truncation.
    let sphere = Collider::Sphere {
        center: [0.0, 0.0, 0.0],
        radius: 1.0,
    };
    let alpha = dat_truncate_vertex([-3.0, 1.0, 0.0], [4.0, 0.0, 0.0], &[sphere], 0.0);
    assert_close(alpha, 1.0);
}

#[test]
fn invalid_colliders_rejected_by_validate() {
    let nan_sphere = Collider::Sphere {
        center: [f64::NAN, 0.0, 0.0],
        radius: 1.0,
    };
    assert_eq!(nan_sphere.validate(), Err(ContactError::NonFiniteValue));
    let negative = Collider::Sphere {
        center: [0.0, 0.0, 0.0],
        radius: -1.0,
    };
    assert_eq!(negative.validate(), Err(ContactError::NegativeRadius));
    let flat_plane = Collider::Plane {
        point: [0.0, 0.0, 0.0],
        normal: [0.0, 0.0, 0.0],
    };
    assert_eq!(
        flat_plane.validate(),
        Err(ContactError::DegeneratePlaneNormal)
    );
    assert_eq!(
        validate_colliders(&[nan_sphere]),
        Err(ContactError::NonFiniteValue)
    );
    let good = Collider::Capsule {
        a: [0.0, 0.0, 0.0],
        b: [1.0, 0.0, 0.0],
        radius: 0.25,
    };
    assert_eq!(validate_colliders(&[good]), Ok(()));
}

#[test]
fn dat_invalid_input_fails_closed() {
    let sphere = Collider::Sphere {
        center: [0.0, 0.0, 0.0],
        radius: 1.0,
    };
    // NaN start, NaN delta, negative margin, invalid collider: all 0.
    assert_close(
        dat_truncate_vertex([f64::NAN, 0.0, 3.0], [0.0, 0.0, -1.0], &[sphere], 0.0),
        0.0,
    );
    assert_close(
        dat_truncate_vertex([0.0, 0.0, 3.0], [0.0, f64::INFINITY, -1.0], &[sphere], 0.0),
        0.0,
    );
    assert_close(
        dat_truncate_vertex([0.0, 0.0, 3.0], [0.0, 0.0, -1.0], &[sphere], -0.5),
        0.0,
    );
    let bad = Collider::Sphere {
        center: [0.0, 0.0, 0.0],
        radius: -2.0,
    };
    assert_close(
        dat_truncate_vertex([0.0, 0.0, 3.0], [0.0, 0.0, -1.0], &[bad], 0.0),
        0.0,
    );
}

#[test]
fn empty_inputs_are_empty_not_errors() {
    assert_eq!(
        vertex_triangle_pairs(&[], &sample_triangles(), 1.0),
        Vec::<(usize, usize)>::new()
    );
    assert_eq!(
        vertex_triangle_pairs(&sample_positions(), &[], 1.0),
        Vec::<(usize, usize)>::new()
    );
    assert_eq!(
        edge_edge_pairs(&sample_positions(), &[], 1.0),
        Vec::<(usize, usize)>::new()
    );
    // No colliders: nothing truncates.
    assert_close(
        dat_truncate_vertex([0.0, 0.0, 0.0], [1.0, 2.0, 3.0], &[], 0.5),
        1.0,
    );
    assert_eq!(
        dat_truncate_all(
            &[],
            &[],
            &[Collider::Sphere {
                center: [0.0, 0.0, 0.0],
                radius: 1.0,
            }],
            0.0
        ),
        Vec::<f64>::new()
    );
    // Negative thickness is a defined empty result, not a panic.
    assert_eq!(
        vertex_triangle_pairs(&sample_positions(), &sample_triangles(), -1.0),
        Vec::<(usize, usize)>::new()
    );
}

#[test]
fn huge_thickness_gives_complete_pair_set() {
    // Every (vertex, triangle) pair except corner pairs: triangle 0
    // excludes {0,1,2}, triangle 1 excludes {0,2,3}.
    let pairs = vertex_triangle_pairs(&sample_positions(), &sample_triangles(), 100.0);
    assert_eq!(pairs, vec![(1, 1), (3, 0), (4, 0), (4, 1)]);
    // Every edge pair except the pair sharing vertex 0... the rails
    // share no vertices, but edges [0,1] and [1,2] share vertex 1.
    let positions = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 5.0, 0.0],
        [1.0, 5.0, 0.0],
    ];
    let edges = vec![[0, 1], [1, 2], [3, 4]];
    let pairs = edge_edge_pairs(&positions, &edges, 100.0);
    assert_eq!(pairs, vec![(0, 2), (1, 2)]);
}

#[test]
fn out_of_range_indices_are_skipped() {
    let mut triangles = sample_triangles();
    triangles.push([0, 1, 99]);
    let pairs = vertex_triangle_pairs(&sample_positions(), &triangles, 0.2);
    assert_eq!(pairs, vec![(4, 0), (4, 1)]);
    let edges = vec![[0, 1], [3, 42]];
    let pairs = edge_edge_pairs(&sample_positions(), &edges, 100.0);
    assert_eq!(pairs, Vec::<(usize, usize)>::new());
}

#[test]
fn dat_degenerate_capsule_axis_is_a_sphere() {
    let capsule = Collider::Capsule {
        a: [0.0, 0.0, 0.0],
        b: [0.0, 0.0, 0.0],
        radius: 1.0,
    };
    assert_close(capsule.signed_distance([0.0, 0.0, 3.0]), 2.0);
    let alpha = dat_truncate_vertex([0.0, 0.0, 3.0], [0.0, 0.0, -4.0], &[capsule], 0.5);
    assert_close(alpha, 0.375);
}

#[test]
fn dat_zero_delta() {
    let sphere = Collider::Sphere {
        center: [0.0, 0.0, 0.0],
        radius: 1.0,
    };
    // Safe start, no motion: the full (zero) step is allowed.
    assert_close(
        dat_truncate_vertex([0.0, 0.0, 3.0], [0.0, 0.0, 0.0], &[sphere], 0.0),
        1.0,
    );
    // Inside start, no motion: still 0.
    assert_close(
        dat_truncate_vertex([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], &[sphere], 0.0),
        0.0,
    );
}

#[test]
fn determinism_byte_identical_pairs() {
    let positions = sample_positions();
    let triangles = sample_triangles();
    let first = vertex_triangle_pairs(&positions, &triangles, 0.75);
    let second = vertex_triangle_pairs(&positions, &triangles, 0.75);
    assert_eq!(first, second);
    assert_eq!(format!("{first:?}"), format!("{second:?}"));
    let edges = vec![[0, 1], [1, 2], [2, 3], [3, 0], [0, 4]];
    let first = edge_edge_pairs(&positions, &edges, 0.75);
    let second = edge_edge_pairs(&positions, &edges, 0.75);
    assert_eq!(first, second);
    assert_eq!(format!("{first:?}"), format!("{second:?}"));
    // Outputs are sorted ascending.
    let mut sorted = first.clone();
    sorted.sort_unstable();
    assert_eq!(first, sorted);
}
