//! Worker A acceptance tests: every primitive is invariant-
//! clean with positive volume (and, where an analytic volume
//! exists, within 2% of it at high resolution); the headline
//! operations (bevel, shell, subsurf, mirror, array) behave
//! as specified.

use std::collections::BTreeSet;
use std::f64::consts::PI;

use torogao_model::mesh::{Mesh, check_invariants};
use torogao_model::ops;
use torogao_model::prims::{self, Axis};
use torogao_model::selector::{EdgeClass, Selector, resolve_edges};

/// Assert the invariant gate passes and return the volume.
fn clean_volume(m: &Mesh) -> f64 {
    let report = check_invariants(m);
    assert!(
        report.ok(),
        "invariant failures: {}",
        report.failures.join("; ")
    );
    let v = m.signed_volume();
    assert!(v > 0.0, "volume must be positive, got {v}");
    v
}

fn within_2pct(got: f64, analytic: f64) {
    let rel = (got - analytic).abs() / analytic;
    assert!(
        rel < 0.02,
        "volume {got} differs from analytic {analytic} by {:.2}%",
        rel * 100.0
    );
}

#[test]
fn box_volume_is_analytic() {
    let m = Mesh::box_at([2.0, 3.0, 4.0], [0.0, 0.0, 0.0]);
    let v = clean_volume(&m);
    within_2pct(v, 24.0);
}

#[test]
fn cyl_volume_and_invariants() {
    let m = prims::cyl(1.0, 2.0, 256, Axis::Z).unwrap();
    let v = clean_volume(&m);
    within_2pct(v, PI * 2.0);
    // Axis variants are the same solid, re-oriented.
    for axis in [Axis::X, Axis::Y] {
        let m = prims::cyl(1.0, 2.0, 64, axis).unwrap();
        clean_volume(&m);
    }
}

#[test]
fn cyl_refuses_bad_params() {
    assert!(prims::cyl(0.0, 1.0, 32, Axis::Z).is_err());
    assert!(prims::cyl(1.0, -1.0, 32, Axis::Z).is_err());
    assert!(prims::cyl(1.0, 1.0, 2, Axis::Z).is_err());
    assert!(prims::cyl(1.0, 1.0, 513, Axis::Z).is_err());
}

#[test]
fn cone_volume_and_invariants() {
    // Frustum: V = pi h (R^2 + Rr + r^2) / 3.
    let m = prims::cone(2.0, 1.0, 3.0, 256).unwrap();
    let v = clean_volume(&m);
    within_2pct(v, PI * 3.0 * (4.0 + 2.0 + 1.0) / 3.0);
    // Apex cone and inverted cone are clean solids too.
    clean_volume(&prims::cone(1.0, 0.0, 2.0, 64).unwrap());
    clean_volume(&prims::cone(0.0, 1.0, 2.0, 64).unwrap());
    assert!(prims::cone(0.0, 0.0, 1.0, 32).is_err());
}

#[test]
fn sphere_volume_and_invariants() {
    let m = prims::sphere(1.0, 64, 48).unwrap();
    let v = clean_volume(&m);
    within_2pct(v, 4.0 * PI / 3.0);
    assert!(prims::sphere(1.0, 32, 49).is_err()); // rings cap is 48
    assert!(prims::sphere(-1.0, 32, 16).is_err());
}

#[test]
fn icosphere_invariants_and_refusals() {
    for subdiv in 0..=3 {
        let m = prims::icosphere(1.0, subdiv).unwrap();
        clean_volume(&m);
        assert_eq!(m.faces.len(), 20 * 4_usize.pow(subdiv));
    }
    // Close to the sphere it approximates.
    let v = prims::icosphere(1.0, 3).unwrap().signed_volume();
    within_2pct(v, 4.0 * PI / 3.0);
    assert!(prims::icosphere(1.0, 6).is_err());
}

#[test]
fn torus_volume_and_invariants() {
    let m = prims::torus(3.0, 1.0, 96, 48).unwrap();
    let v = clean_volume(&m);
    // V = 2 pi^2 R r^2.
    within_2pct(v, 2.0 * PI * PI * 3.0);
    assert!(prims::torus(1.0, 1.0, 32, 16).is_err()); // minor >= major
    assert!(prims::torus(3.0, 1.0, 97, 16).is_err()); // segs cap is 96
}

#[test]
fn pipe_volume_and_invariants() {
    let m = prims::pipe(2.0, 1.0, 3.0, 128).unwrap();
    let v = clean_volume(&m);
    within_2pct(v, PI * (4.0 - 1.0) * 3.0);
    assert!(m.faces.iter().any(|f| f.tags.contains("inner")));
    assert!(prims::pipe(1.0, 1.0, 1.0, 32).is_err()); // ri >= ro
    assert!(prims::pipe(2.0, 1.0, 1.0, 129).is_err()); // segs cap is 128
}

#[test]
fn revolve_invariants() {
    // Closed rectangular profile: a hollow ring (annular box).
    let profile = [(1.0, 0.0), (2.0, 0.0), (2.0, 1.0), (1.0, 1.0), (1.0, 0.0)];
    let m = prims::revolve(&profile, 128).unwrap();
    let v = clean_volume(&m);
    within_2pct(v, PI * (4.0 - 1.0) * 1.0);
    // Open profile closes to the axis: a simple vase profile.
    let vase = [(0.5, 0.0), (1.0, 0.5), (0.8, 1.5), (0.4, 2.0)];
    clean_volume(&prims::revolve(&vase, 64).unwrap());
    assert!(prims::revolve(&[(-1.0, 0.0), (1.0, 1.0)], 32).is_err());
}

#[test]
fn extrude2d_with_hole() {
    let outer = vec![(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let hole = vec![(-0.25, -0.25), (0.25, -0.25), (0.25, 0.25), (-0.25, 0.25)];
    let m = prims::extrude2d(&outer, &[hole], 0.0, 0.5).unwrap();
    let v = clean_volume(&m);
    // (4 - 0.25) * 0.5
    within_2pct(v, 1.875);
    assert!(m.faces.iter().any(|f| f.tags.contains("wall")));
    // Winding is normalised: CW outer input works too.
    let mut cw = outer.clone();
    cw.reverse();
    clean_volume(&prims::extrude2d(&cw, &[], 0.0, 1.0).unwrap());
    assert!(prims::extrude2d(&outer, &[], 1.0, 1.0).is_err()); // z1 <= z0
}

#[test]
fn loft_invariants() {
    // Equal-size rings connect directly.
    let sq = |s: f64| vec![(-s, -s), (s, -s), (s, s), (-s, s)];
    let sections = vec![(0.0, sq(1.0)), (1.0, sq(0.5)), (2.0, sq(1.0))];
    clean_volume(&prims::loft(&sections, 24, true).unwrap());
    // Unequal rings resample; exact=true refuses them.
    let oct: Vec<(f64, f64)> = (0..8)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / 8.0;
            (a.cos(), a.sin())
        })
        .collect();
    let mixed = vec![(0.0, sq(1.0)), (1.5, oct)];
    clean_volume(&prims::loft(&mixed, 24, false).unwrap());
    assert!(prims::loft(&mixed, 24, true).is_err());
}

#[test]
fn tube_invariants() {
    // Bent path exercises parallel transport.
    let path = [
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 2.0],
        [1.0, 1.0, 3.0],
    ];
    clean_volume(&prims::tube(&path, 0.2, 32).unwrap());
    // Straight path: constant frame, exact cylinder volume.
    let straight = [[0.0, 0.0, 0.0], [0.0, 0.0, 2.0]];
    let m = prims::tube(&straight, 0.5, 256).unwrap();
    within_2pct(clean_volume(&m), PI * 0.25 * 2.0);
    assert!(prims::tube(&[[0.0, 0.0, 0.0]], 0.2, 16).is_err());
    assert!(prims::tube(&[[0.0, 0.0, 0.0], [0.0, 0.0, 0.0]], 0.2, 16).is_err());
}

#[test]
fn arc_tube_invariants() {
    let m = prims::arc_tube([0.0, 0.0, 0.0], 2.0, 1.0, -90.0, 90.0, 0.15, 64).unwrap();
    clean_volume(&m);
    assert!(prims::arc_tube([0.0; 3], 2.0, 1.0, 90.0, -90.0, 0.15, 32).is_err());
}

#[test]
fn sweep_invariants() {
    let profile = vec![(-0.2, -0.2), (0.2, -0.2), (0.2, 0.2), (-0.2, 0.2)];
    let path = [[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.5, 0.0, 2.0]];
    clean_volume(&prims::sweep(&profile, &path, 0.5, 30.0, false).unwrap());
    // Closed sweep: no caps, rings wrap.
    let loop_path = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, -1.0, 0.0],
    ];
    clean_volume(&prims::sweep(&profile, &loop_path, 1.0, 0.0, true).unwrap());
    assert!(prims::sweep(&profile, &path, 0.0, 0.0, false).is_err());
}

#[test]
fn bevel_box_top_rim_reduces_volume_and_stays_clean() {
    let m = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    let edges = resolve_edges(&m, &Selector::Edges(EdgeClass::TopRim)).unwrap();
    assert_eq!(edges.len(), 4);
    let out = ops::bevel(&m, &edges, 0.1, 2).unwrap();
    let v = clean_volume(&out);
    assert!(v < 8.0, "bevel must remove material, got {v}");
    assert!(v > 7.0, "bevel of 0.1 must not gut the box, got {v}");
    // A single-segment chamfer is clean too.
    let out1 = ops::bevel(&m, &edges, 0.1, 1).unwrap();
    clean_volume(&out1);
    assert!(ops::bevel(&m, &edges, 0.0, 1).is_err());
    assert!(ops::bevel(&m, &BTreeSet::new(), 0.1, 1).is_err());
}

#[test]
fn shell_box_is_hollow_and_clean() {
    let m = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    let closed = ops::shell(&m, 0.2, false).unwrap();
    let v = clean_volume(&closed);
    assert!(v < 8.0 && v > 0.0, "shell volume {v} must be in (0, 8)");
    let open = ops::shell(&m, 0.2, true).unwrap();
    let v_open = clean_volume(&open);
    assert!(v_open > 0.0 && v_open < 8.0);
    assert!(open.faces.iter().any(|f| f.tags.contains("wall")));
    assert!(open.faces.iter().any(|f| f.tags.contains("inner")));
    assert!(ops::shell(&m, 0.0, false).is_err());
}

#[test]
fn subsurf_grows_faces_sixfold_and_stays_clean() {
    let m = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    assert_eq!(m.faces.len(), 12);
    let one = ops::subsurf(&m, 1).unwrap();
    assert_eq!(one.faces.len(), 72);
    clean_volume(&one);
    let two = ops::subsurf(&m, 2).unwrap();
    assert_eq!(two.faces.len(), 432);
    clean_volume(&two);
    assert!(ops::subsurf(&m, 4).is_err());
    // Level 0 is the identity.
    let zero = ops::subsurf(&m, 0).unwrap();
    assert_eq!(zero.faces.len(), 12);
}

#[test]
fn mirror_keeps_invariants_and_volume() {
    let m = prims::cyl(1.0, 2.0, 64, Axis::Z)
        .unwrap()
        .translated([1.0, 0.0, 0.0]);
    // Mesh::translated in the integrated crate preserves
    // materials; volume is what we check here.
    let before = m.signed_volume();
    for axis in [Axis::X, Axis::Y, Axis::Z] {
        let out = ops::mirror(&m, axis).unwrap();
        let v = clean_volume(&out);
        assert!((v - before).abs() < 1e-9);
    }
}

#[test]
fn array_volume_triples() {
    let m = Mesh::box_at([1.0, 1.0, 1.0], [0.0, 0.0, 0.0]);
    let out = ops::array(&m, 3, [2.0, 0.0, 0.0]).unwrap();
    let v = clean_volume(&out);
    assert!((v - 3.0).abs() < 1e-9, "array(3) volume {v} != 3");
    assert!(ops::array(&m, 0, [1.0, 0.0, 0.0]).is_err());
    assert!(ops::array(&m, 513, [1.0, 0.0, 0.0]).is_err());
}

#[test]
fn merge_align_on_top_radial_smoke() {
    let a = Mesh::box_at([1.0, 1.0, 1.0], [0.0, 0.0, 0.0]);
    let b = Mesh::box_at([1.0, 1.0, 1.0], [5.0, 0.0, 0.0]);
    let merged = ops::merge(&[a.clone(), b.clone()]).unwrap();
    assert!((clean_volume(&merged) - 2.0).abs() < 1e-9);
    assert!(ops::merge(&[]).is_err());

    // align: box min x lands on 10.
    let aligned = ops::align_to(&a, Axis::X, ops::AlignMode::Min, 10.0).unwrap();
    let min_x = aligned
        .verts
        .iter()
        .map(|v| v[0])
        .fold(f64::INFINITY, f64::min);
    assert!((min_x - 10.0).abs() < 1e-12);

    // on_top: per the design contract (DESIGN.md), the mesh
    // bbox min z := base bbox max z + gap. A unit box centred
    // at the origin has max z = 0.5, so min z lands on 0.5.
    let placed = ops::on_top(&a, &a, 0.0).unwrap();
    let min_z = placed
        .verts
        .iter()
        .map(|v| v[2])
        .fold(f64::INFINITY, f64::min);
    assert!((min_z - 0.5).abs() < 1e-12);

    // radial: 4 copies of a unit box at r=3 keep total volume.
    let rad = ops::radial(&a, 4, 3.0, Axis::Z).unwrap();
    assert!((clean_volume(&rad) - 4.0).abs() < 1e-9);

    // rotate: 90 degrees about Z maps +X extent to +Y extent.
    let rot = ops::rotate(&b, 0.0, 0.0, 90.0).unwrap();
    clean_volume(&rot);
}

#[test]
fn inset_faces_smoke() {
    let m = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    let top: BTreeSet<usize> = (0..m.faces.len())
        .filter(|&fi| m.face_normal(fi)[2] > 0.0)
        .collect();
    assert_eq!(top.len(), 2);
    let flat = ops::inset_faces(&m, &top, 0.2, 0.0).unwrap();
    // A planar inset partitions the top faces: same volume.
    let v = clean_volume(&flat);
    assert!((v - 8.0).abs() < 1e-9, "planar inset volume {v} != 8");
    // A raised inset adds a panel: volume grows.
    let raised = ops::inset_faces(&m, &top, 0.2, 0.3).unwrap();
    assert!(clean_volume(&raised) > 8.0);
    assert!(ops::inset_faces(&m, &top, 5.0, 0.0).is_err());
    assert!(ops::inset_faces(&m, &BTreeSet::new(), 0.2, 0.0).is_err());
}
