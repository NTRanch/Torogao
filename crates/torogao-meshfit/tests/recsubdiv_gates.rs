//! Recursive-subdivision gate battery — parity against the
//! source mechanism's behaviour as censused (counts and
//! invariants; the draws themselves are the estate RNG, so
//! bit-parity of draws is not claimed — see the module docs).
//!
//! The source's per-iteration arithmetic, established by the
//! node decode in the lane record: a drawn quad is replaced
//! by exactly 2 quads and 2 new vertices (post-merge), so on
//! an all-quad mesh the counts after `n = 10 * depth`
//! iterations are choice-independent: F = F0 + n,
//! V = V0 + 2n, and the Euler characteristic is preserved.
//! Those are the battery's hard numbers. The demo meshes are
//! the artefact's own (fixtures/recsubdiv/*.pm, read from the
//! .blend by the census route).

use std::collections::BTreeSet;
use std::path::PathBuf;

use torogao_meshfit::recsubdiv::{Params, PolyMesh, merge_by_distance, subdivide, subdivide_face};

fn load_fixture(name: &str) -> PolyMesh {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/recsubdiv")
        .join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("v") => {
                let c: Vec<f32> = parts
                    .map(|t| t.parse().expect("vertex component"))
                    .collect();
                assert_eq!(c.len(), 3);
                positions.push([c[0], c[1], c[2]]);
            }
            Some("f") => {
                faces.push(parts.map(|t| t.parse().expect("face index")).collect());
            }
            _ => {}
        }
    }
    let count = faces.len();
    PolyMesh::new(positions, faces, vec![0.0; count]).expect("fixture is a valid polygon mesh")
}

fn unit_square() -> PolyMesh {
    PolyMesh::new(
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        vec![vec![0, 1, 2, 3]],
        vec![0.0],
    )
    .unwrap()
}

/// The Euler characteristic of the surface, computed
/// GEOMETRICALLY: every face edge is split at any vertex
/// lying on the open segment before edges are counted.
///
/// This is the invariant the mechanism actually preserves.
/// A bisection's cut vertices lie on the neighbouring
/// faces' edges without splitting those faces' loops
/// (hanging vertices - the source's joined output has the
/// same property), so a naive index-edge count is NOT
/// invariant under this mechanism and proves nothing; the
/// geometric count is the surface's own characteristic.
fn geometric_euler(mesh: &PolyMesh) -> i64 {
    let mut edges: BTreeSet<(u32, u32)> = BTreeSet::new();
    for face in &mesh.faces {
        for k in 0..face.len() {
            let (a, b) = (face[k], face[(k + 1) % face.len()]);
            let (pa, pb) = (mesh.positions[a as usize], mesh.positions[b as usize]);
            let ab = [
                f64::from(pb[0]) - f64::from(pa[0]),
                f64::from(pb[1]) - f64::from(pa[1]),
                f64::from(pb[2]) - f64::from(pa[2]),
            ];
            let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
            let mut on: Vec<(u64, u32)> = Vec::new();
            if len2 > 0.0 {
                for (vi, pv) in mesh.positions.iter().enumerate() {
                    let vi = vi as u32;
                    if vi == a || vi == b {
                        continue;
                    }
                    let ap = [
                        f64::from(pv[0]) - f64::from(pa[0]),
                        f64::from(pv[1]) - f64::from(pa[1]),
                        f64::from(pv[2]) - f64::from(pa[2]),
                    ];
                    let t = (ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2;
                    if t <= 1e-9 || t >= 1.0 - 1e-9 {
                        continue;
                    }
                    let d = [ap[0] - t * ab[0], ap[1] - t * ab[1], ap[2] - t * ab[2]];
                    if (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() <= 1e-5 {
                        on.push((t.to_bits(), vi));
                    }
                }
            }
            on.sort();
            let mut chain: Vec<u32> = vec![a];
            chain.extend(on.iter().map(|&(_, vi)| vi));
            chain.push(b);
            for w in chain.windows(2) {
                let (x, y) = (w[0], w[1]);
                edges.insert(if x < y { (x, y) } else { (y, x) });
            }
        }
    }
    mesh.vertex_count() as i64 - edges.len() as i64 + mesh.face_count() as i64
}

fn position_bits(mesh: &PolyMesh) -> BTreeSet<[u32; 3]> {
    mesh.positions
        .iter()
        .map(|p| [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()])
        .collect()
}

// ---------- the worker op: exact corner arithmetic ----------

#[test]
fn worker_shift0_bisects_the_square_exactly() {
    let out = subdivide_face(&unit_square(), 0, 0, 0.25, 0.5, 0.5).unwrap();
    assert_eq!(out.vertex_count(), 6);
    assert_eq!(out.positions[4], [0.25, 0.0, 0.0], "cut on edge 0 at r1");
    assert_eq!(
        out.positions[5],
        [0.5, 1.0, 0.0],
        "cut on edge 2 at 1-r2 from C"
    );
    assert_eq!(out.faces, vec![vec![4, 1, 2, 5], vec![0, 4, 5, 3]]);
    assert_eq!(out.iter_fact, vec![0.5, 0.5]);
}

#[test]
fn worker_shift1_cuts_the_other_edge_pair() {
    let out = subdivide_face(&unit_square(), 0, 1, 0.25, 0.5, 0.5).unwrap();
    assert_eq!(out.vertex_count(), 6);
    assert_eq!(
        out.positions[4],
        [0.0, 0.75, 0.0],
        "cut on edge 3 at r1 from D"
    );
    assert_eq!(
        out.positions[5],
        [1.0, 0.5, 0.0],
        "cut on edge 1 at 1-r2 from B"
    );
    assert_eq!(out.faces, vec![vec![0, 1, 5, 4], vec![4, 5, 2, 3]]);
}

#[test]
fn worker_shift2_rotates_the_ratios() {
    let out = subdivide_face(&unit_square(), 0, 2, 0.25, 0.5, 0.5).unwrap();
    assert_eq!(out.vertex_count(), 6);
    assert_eq!(
        out.positions[4],
        [0.5, 0.0, 0.0],
        "cut on edge 0 at 1-r2 from A"
    );
    assert_eq!(
        out.positions[5],
        [0.75, 1.0, 0.0],
        "cut on edge 2 at r1 from C"
    );
    assert_eq!(out.faces, vec![vec![0, 4, 5, 3], vec![4, 1, 2, 5]]);
}

#[test]
fn worker_refusals_are_named() {
    let tri = PolyMesh::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        vec![vec![0, 1, 2]],
        vec![0.0],
    )
    .unwrap();
    let err = subdivide_face(&tri, 0, 0, 0.5, 0.5, 0.0).unwrap_err();
    assert!(format!("{err}").contains("face-not-quad"), "got: {err}");
    let err = subdivide_face(&unit_square(), 7, 0, 0.5, 0.5, 0.0).unwrap_err();
    assert!(format!("{err}").contains("face-index"), "got: {err}");
    let err = subdivide_face(&unit_square(), 0, 0, 1.5, 0.5, 0.0).unwrap_err();
    assert!(format!("{err}").contains("ratio-range"), "got: {err}");
    let err = subdivide_face(&unit_square(), 0, 3, 0.5, 0.5, 0.0).unwrap_err();
    assert!(format!("{err}").contains("shift-range"), "got: {err}");
}

// ---------- the generator: counts on all-quad meshes ----------

#[test]
fn plane_counts_are_choice_independent() {
    let plane = load_fixture("plane.pm");
    assert_eq!(plane.face_count(), 1);
    let out = subdivide(
        &plane,
        &Params {
            depth: 1,
            seed: 42,
            ..Params::default()
        },
    )
    .unwrap();
    assert_eq!(out.face_count(), 11, "1 quad + 10 bisections");
    assert_eq!(out.vertex_count(), 24, "4 + 2 per bisection");
    assert!(
        out.faces.iter().all(|f| f.len() == 4),
        "an all-quad mesh stays all-quad"
    );
    assert_eq!(
        geometric_euler(&out),
        1,
        "the plane's Euler characteristic survives"
    );
    // Every stamped face carries a distinct iteration fraction
    // k/10, and exactly the 11 product faces are stamped.
    let stamped: Vec<f32> = out.iter_fact.iter().copied().filter(|f| *f > 0.0).collect();
    assert_eq!(stamped.len(), 11);
    for f in &stamped {
        let k = (f * 10.0).round();
        assert!((k - f * 10.0).abs() < 1e-6 && (1.0..=10.0).contains(&k));
    }
}

#[test]
fn torus_counts_are_choice_independent() {
    let torus = load_fixture("torus.pm");
    assert_eq!(torus.face_count(), 96);
    let p1 = Params {
        depth: 1,
        seed: 3,
        ..Params::default()
    };
    let out1 = subdivide(&torus, &p1).unwrap();
    assert_eq!(out1.face_count(), 106);
    assert_eq!(out1.vertex_count(), 116);
    assert_eq!(geometric_euler(&out1), 0, "the torus stays a torus");
    let p2 = Params {
        depth: 2,
        seed: 3,
        ..Params::default()
    };
    let out2 = subdivide(&torus, &p2).unwrap();
    assert_eq!(out2.face_count(), 116);
    assert_eq!(out2.vertex_count(), 136);
    assert_eq!(geometric_euler(&out2), 0);
}

// ---------- the generator: invariants on a mixed mesh ----------

#[test]
fn suzanne_invariants_hold() {
    let suzanne = load_fixture("suzanne.pm");
    assert_eq!(suzanne.face_count(), 500);
    let out = subdivide(
        &suzanne,
        &Params {
            depth: 1,
            seed: 7,
            ..Params::default()
        },
    )
    .unwrap();
    let bisected = out.face_count() - 500;
    assert!(bisected >= 1, "at least one quad was drawn and bisected");
    assert!(bisected <= 10, "at most one bisection per iteration");
    assert_eq!(
        out.faces.iter().filter(|f| f.len() == 3).count(),
        32,
        "the 32 original triangles are never subdivided and never lost"
    );
    // Stamping: each bisection stamps its two product faces,
    // but a later draw can re-stamp an already-stamped face,
    // so the stamped count is a band, not an equality: the
    // first bisection stamps 2 fresh faces and every later
    // one stamps at least its 1 new face.
    let stamped = out.iter_fact.iter().filter(|f| **f > 0.0).count();
    assert!(
        (bisected + 1..=2 * bisected).contains(&stamped),
        "stamped {stamped} faces for {bisected} bisections"
    );
    assert!(
        out.faces
            .iter()
            .zip(&out.iter_fact)
            .all(|(f, fact)| *fact == 0.0 || f.len() == 4),
        "only quads ever carry a stamp"
    );
    // The fixture itself carries 2 exactly coincident vertex
    // pairs (the source mesh's own duplicates); the output
    // merge welds them, which costs exactly 2 from the naive
    // characteristic. The preserved quantity is the
    // characteristic of the input AS MERGED - the same weld
    // the source's Merge by Distance performs.
    let welded_input = merge_by_distance(&suzanne, 0.001).unwrap();
    assert_eq!(
        welded_input.vertex_count(),
        suzanne.vertex_count() - 2,
        "the fixture's 2 coincident pairs weld under the output merge"
    );
    assert_eq!(
        geometric_euler(&out),
        geometric_euler(&welded_input),
        "Euler characteristic preserved modulo the output merge"
    );
    let before = position_bits(&suzanne);
    let after = position_bits(&out);
    assert!(
        before.is_subset(&after),
        "no original vertex position is lost or moved"
    );
}

// ---------- determinism: the depth/seed contract ----------

#[test]
fn twin_run_is_byte_identical_and_seed_binds() {
    let torus = load_fixture("torus.pm");
    let p = Params {
        depth: 2,
        seed: 3,
        ..Params::default()
    };
    let a = subdivide(&torus, &p).unwrap();
    let b = subdivide(&torus, &p).unwrap();
    assert_eq!(a.id(), b.id(), "same (mesh, depth, seed) => same output");
    assert_eq!(a, b);
    let other = subdivide(
        &torus,
        &Params {
            depth: 2,
            seed: 4,
            ..Params::default()
        },
    )
    .unwrap();
    assert_ne!(a.id(), other.id(), "the seed actually binds the output");
}

#[test]
fn unequal_ratios_change_the_output() {
    let torus = load_fixture("torus.pm");
    let equal = subdivide(
        &torus,
        &Params {
            depth: 1,
            seed: 11,
            all_equal_ratio: true,
            ..Params::default()
        },
    )
    .unwrap();
    let unequal = subdivide(
        &torus,
        &Params {
            depth: 1,
            seed: 11,
            all_equal_ratio: false,
            ..Params::default()
        },
    )
    .unwrap();
    assert_ne!(equal.id(), unequal.id());
}

#[test]
fn depth_zero_is_the_merge_only_identity() {
    let plane = load_fixture("plane.pm");
    let out = subdivide(
        &plane,
        &Params {
            depth: 0,
            seed: 9,
            ..Params::default()
        },
    )
    .unwrap();
    assert_eq!(out.id(), plane.id(), "no iterations, no duplicates to weld");
}

#[test]
fn min_area_gate_makes_every_iteration_a_no_op() {
    let plane = load_fixture("plane.pm");
    let out = subdivide(
        &plane,
        &Params {
            depth: 3,
            seed: 1,
            min_area_face: 100.0,
            ..Params::default()
        },
    )
    .unwrap();
    assert_eq!(out.id(), plane.id());
}

// ---------- refusals and the merge ----------

#[test]
fn generator_refusals_are_named() {
    let plane = load_fixture("plane.pm");
    let err = subdivide(
        &plane,
        &Params {
            depth: torogao_meshfit::recsubdiv::DEPTH_MAX + 1,
            ..Params::default()
        },
    )
    .unwrap_err();
    assert!(format!("{err}").contains("depth-bound"), "got: {err}");
    let err = subdivide(
        &plane,
        &Params {
            min_edge_ratio: 0.8,
            max_edge_ratio: 0.2,
            ..Params::default()
        },
    )
    .unwrap_err();
    assert!(format!("{err}").contains("ratio-range"), "got: {err}");
    let empty = PolyMesh::new(vec![[0.0, 0.0, 0.0]], vec![], vec![]).unwrap();
    let err = subdivide(&empty, &Params::default()).unwrap_err();
    assert!(format!("{err}").contains("empty-mesh"), "got: {err}");
    let err = PolyMesh::new(vec![[f32::NAN, 0.0, 0.0]], vec![], vec![]).unwrap_err();
    assert!(format!("{err}").contains("non-finite"), "got: {err}");
}

#[test]
fn merge_welds_within_distance_and_drops_collapsed_faces() {
    // Two triangles sharing an edge, one corner duplicated at
    // 0.0005 (< 0.001) from its twin: the weld unifies them.
    let mesh = PolyMesh::new(
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0005, 1.0, 0.0],
        ],
        vec![vec![0, 1, 2], vec![1, 3, 2]],
        vec![0.0, 0.0],
    )
    .unwrap();
    let out = merge_by_distance(&mesh, 0.001).unwrap();
    assert_eq!(out.vertex_count(), 3);
    assert_eq!(out.face_count(), 1, "the collapsed twin face dissolves");
    // At distance 0 nothing welds.
    let out0 = merge_by_distance(&mesh, 0.0).unwrap();
    assert_eq!(out0.vertex_count(), 4);
    assert_eq!(out0.face_count(), 2);
}
