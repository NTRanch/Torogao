//! Worker B acceptance tests: BSP-tree CSG booleans.
//!
//! Volumes are compared against analytic values computed from
//! the box dimensions (and, for the cylinder, from the exact
//! polygonal-prism cross-section), never against numbers
//! produced by the code under test beyond the mesh's own
//! signed-volume integral.

use torogao_model::csg::{BoolOp, boolean};
use torogao_model::mesh::{Face, Mesh, check_invariants};

fn vol(mesh: &Mesh) -> f64 {
    mesh.signed_volume()
}

fn assert_volume(mesh: &Mesh, expected: f64) {
    let got = vol(mesh);
    let rel = (got - expected).abs() / expected;
    assert!(
        rel < 0.01,
        "volume {got} differs from analytic {expected} by {:.2}%",
        rel * 100.0
    );
}

fn assert_clean(mesh: &Mesh) {
    let report = check_invariants(mesh);
    assert!(
        report.ok(),
        "result failed invariants: {:?}",
        report.failures
    );
}

/// Overlap volume of two axis-aligned boxes given as
/// (size, centre) pairs, computed axis by axis.
fn box_overlap(a: ([f64; 3], [f64; 3]), b: ([f64; 3], [f64; 3])) -> f64 {
    let mut v = 1.0;
    for k in 0..3 {
        let lo = (a.1[k] - a.0[k] / 2.0).max(b.1[k] - b.0[k] / 2.0);
        let hi = (a.1[k] + a.0[k] / 2.0).min(b.1[k] + b.0[k] / 2.0);
        v *= (hi - lo).max(0.0);
    }
    v
}

/// A Z-axis cylinder (regular `segs`-gon prism) of radius `r`
/// and height `h`, centred at the origin, outward wound and
/// invariant-clean: ring vertices plus one centre vertex per
/// cap, caps as fans.
fn cylinder_z(r: f64, h: f64, segs: u32) -> Mesh {
    let n = segs as usize;
    let mut verts: Vec<[f64; 3]> = Vec::with_capacity(2 * n + 2);
    verts.push([0.0, 0.0, -h / 2.0]); // 0: bottom centre
    verts.push([0.0, 0.0, h / 2.0]); // 1: top centre
    for i in 0..n {
        let t = (i as f64) * 2.0 * std::f64::consts::PI / (n as f64);
        verts.push([r * t.cos(), r * t.sin(), -h / 2.0]);
    }
    for i in 0..n {
        let t = (i as f64) * 2.0 * std::f64::consts::PI / (n as f64);
        verts.push([r * t.cos(), r * t.sin(), h / 2.0]);
    }
    let bot = |i: usize| (2 + i % n) as u32;
    let top = |i: usize| (2 + n + i % n) as u32;
    let mut faces: Vec<Face> = Vec::with_capacity(4 * n);
    for i in 0..n {
        // Side quad, outward.
        faces.push(Face::new([bot(i), bot(i + 1), top(i + 1)]));
        faces.push(Face::new([bot(i), top(i + 1), top(i)]));
        // Top fan (+z) and bottom fan (−z).
        faces.push(Face::new([1, top(i), top(i + 1)]));
        faces.push(Face::new([0, bot(i + 1), bot(i)]));
    }
    Mesh {
        verts,
        faces,
        materials: Vec::new(),
    }
}

#[test]
fn union_of_overlapping_boxes_has_analytic_volume() {
    let a = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    let b = Mesh::box_at([2.0, 2.0, 2.0], [1.0, 0.3, 0.2]);
    let out = boolean(&a, &b, BoolOp::Union).expect("union should succeed");
    assert_clean(&out);
    let overlap = box_overlap(
        ([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]),
        ([2.0, 2.0, 2.0], [1.0, 0.3, 0.2]),
    );
    assert_volume(&out, 8.0 + 8.0 - overlap);
}

#[test]
fn difference_through_hole_leaves_frame_with_analytic_volume() {
    // Plate 4×2×1; the cutter is taller than the plate, so the
    // cut passes clean through along z and leaves a frame.
    let plate = Mesh::box_at([4.0, 2.0, 1.0], [0.0, 0.0, 0.0]);
    let cutter = Mesh::box_at([1.0, 1.0, 3.0], [0.0, 0.0, 0.0]);
    let out = boolean(&plate, &cutter, BoolOp::Difference).expect("difference should succeed");
    assert_clean(&out);
    // Removed volume is the cutter's cross-section through the
    // plate's full thickness: 1 × 1 × 1.
    assert_volume(&out, 8.0 - 1.0);
}

#[test]
fn intersection_of_overlapping_boxes_has_analytic_volume() {
    let a = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    let b = Mesh::box_at([2.0, 2.0, 2.0], [1.0, 0.3, 0.2]);
    let out = boolean(&a, &b, BoolOp::Intersection).expect("intersection should succeed");
    assert_clean(&out);
    let overlap = box_overlap(
        ([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]),
        ([2.0, 2.0, 2.0], [1.0, 0.3, 0.2]),
    );
    assert_volume(&out, overlap);
}

#[test]
fn difference_of_identical_boxes_refuses() {
    let a = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    let b = a.clone();
    // The exact result is empty; coincident faces are the
    // documented ambiguous case, and the operation must refuse
    // (empty solid or invariant gate), never return a mesh.
    let result = boolean(&a, &b, BoolOp::Difference);
    assert!(
        result.is_err(),
        "difference of identical boxes must refuse, got a mesh of volume {}",
        result.map(|m| vol(&m)).unwrap_or(f64::NAN)
    );
}

#[test]
fn union_of_disjoint_boxes_has_summed_volume() {
    let a = Mesh::box_at([2.0, 2.0, 2.0], [0.0, 0.0, 0.0]);
    let b = Mesh::box_at([1.0, 1.0, 1.0], [5.0, 0.0, 0.0]);
    let out = boolean(&a, &b, BoolOp::Union).expect("union should succeed");
    assert_clean(&out);
    assert_volume(&out, 8.0 + 1.0);
}

#[test]
fn cylinder_cut_through_plate_stays_invariant_clean() {
    // The comparison battery's T1 shape: a round hole through
    // a plate.
    let plate = Mesh::box_at([4.0, 2.0, 0.4], [0.0, 0.0, 0.0]);
    let segs: u32 = 48;
    let cutter = cylinder_z(0.5, 2.0, segs).translated([1.0, 0.0, 0.0]);
    let out = boolean(&plate, &cutter, BoolOp::Difference).expect("cylinder cut should succeed");
    assert_clean(&out);
    // Removed volume: the prism's exact cross-section area
    // (regular 48-gon, radius 0.5) times the plate thickness.
    let r = 0.5f64;
    let prism_area =
        0.5 * (segs as f64) * r * r * (2.0 * std::f64::consts::PI / (segs as f64)).sin();
    assert_volume(&out, 4.0 * 2.0 * 0.4 - prism_area * 0.4);
}
