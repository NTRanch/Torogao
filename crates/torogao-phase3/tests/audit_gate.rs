//! Gate tests for the static mesh audit (Gate A1 pair:
//! coplanar-surface and floating-island checks).
//!
//! Planted-control discipline: every check ships with a
//! fixture carrying a known defect that the check MUST
//! catch and clean fixtures it must not flag. A zero
//! from these checks is only ever read alongside this
//! file's planted positives.

use torogao_phase3::audit::{AuditConfig, audit_mesh};
use torogao_phase3::doc::{MESH_FORMAT, MeshDoc};

fn doc(positions: Vec<[f32; 3]>, faces: Vec<Vec<u32>>) -> MeshDoc {
    let n = positions.len();
    MeshDoc {
        format: MESH_FORMAT.to_string(),
        name: "audit-gate-fixture".to_string(),
        level: 0,
        positions,
        faces,
        uv: vec![[0.0, 0.0]; n],
        uv_atlas: Vec::new(),
        mask: vec![0.0; n],
        weights: vec![Vec::new(); n],
        seams: Vec::new(),
        donors: Vec::new(),
    }
}

/// A cube of side `s` with its base corner at `o`,
/// as 12 triangle faces.
fn cube(o: [f32; 3], s: f32) -> (Vec<[f32; 3]>, Vec<Vec<u32>>) {
    let c = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    let positions: Vec<[f32; 3]> = c
        .iter()
        .map(|p| [o[0] + p[0] * s, o[1] + p[1] * s, o[2] + p[2] * s])
        .collect();
    let faces: Vec<Vec<u32>> = [
        [0, 1, 2],
        [0, 2, 3], // bottom (y = o.y)
        [4, 6, 5],
        [4, 7, 6], // top
        [0, 4, 5],
        [0, 5, 1], // front
        [3, 2, 6],
        [3, 6, 7], // back
        [0, 3, 7],
        [0, 7, 4], // left
        [1, 5, 6],
        [1, 6, 2], // right
    ]
    .iter()
    .map(|f| f.to_vec())
    .collect();
    (positions, faces)
}

/// Append a second body's geometry, offsetting indices.
fn merge(
    base: (Vec<[f32; 3]>, Vec<Vec<u32>>),
    other: (Vec<[f32; 3]>, Vec<Vec<u32>>),
) -> (Vec<[f32; 3]>, Vec<Vec<u32>>) {
    let (mut pos, mut faces) = base;
    let off = pos.len() as u32;
    pos.extend(other.0);
    faces.extend(
        other
            .1
            .into_iter()
            .map(|f| f.into_iter().map(|i| i + off).collect::<Vec<u32>>()),
    );
    (pos, faces)
}

/// A flat quad at height `h` covering the square
/// [0.25, 0.75] × [0.25, 0.75] in XZ — sized to overlap
/// the unit cube's top face interior.
fn patch(h: f32) -> (Vec<[f32; 3]>, Vec<Vec<u32>>) {
    let positions = vec![
        [0.25, h, 0.25],
        [0.75, h, 0.25],
        [0.75, h, 0.75],
        [0.25, h, 0.75],
    ];
    let faces = vec![vec![0, 1, 2], vec![0, 2, 3]];
    (positions, faces)
}

#[test]
fn clean_cube_is_clean() {
    let (p, f) = cube([0.0, 0.0, 0.0], 1.0);
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert!(audit.is_clean(), "clean cube flagged: {audit:?}");
}

#[test]
fn clean_flat_ground_is_clean() {
    // Two coplanar triangles sharing only an edge: the
    // normal case for every flat surface in a real mesh.
    // Edge contact is not an overlap and must not flag.
    let positions = vec![
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.0, 2.0],
        [0.0, 0.0, 2.0],
    ];
    let faces = vec![vec![0, 1, 2], vec![0, 2, 3]];
    let audit = audit_mesh(&doc(positions, faces), &AuditConfig::default()).expect("audit runs");
    assert!(audit.is_clean(), "flat ground flagged: {audit:?}");
}

#[test]
fn planted_coplanar_patch_is_caught() {
    let (p, f) = merge(cube([0.0, 0.0, 0.0], 1.0), patch(1.0));
    let planted = f.len() - 2;
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert!(
        audit
            .coplanar_pairs
            .iter()
            .any(|pair| pair.face_a == planted || pair.face_b == planted),
        "planted coplanar patch not caught: {audit:?}"
    );
}

#[test]
fn planted_near_coplanar_patch_is_caught() {
    // 5e-5 above the top face: inside plane_eps (1e-4),
    // the classic z-fighting offset.
    let (p, f) = merge(cube([0.0, 0.0, 0.0], 1.0), patch(1.0 + 5.0e-5));
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert!(
        !audit.coplanar_pairs.is_empty(),
        "near-coplanar patch not caught: {audit:?}"
    );
}

#[test]
fn separated_patch_is_not_flagged() {
    // 0.01 above the top face: a real, resolvable gap.
    let (p, f) = merge(cube([0.0, 0.0, 0.0], 1.0), patch(1.01));
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert!(
        audit.coplanar_pairs.is_empty(),
        "separated patch flagged: {audit:?}"
    );
}

#[test]
fn planted_floating_island_is_caught() {
    let (p, f) = merge(cube([0.0, 0.0, 0.0], 1.0), cube([2.0, 3.0, 2.0], 0.2));
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert_eq!(audit.floating_islands.len(), 1, "{audit:?}");
    let island = &audit.floating_islands[0];
    assert_eq!(island.face_count, 12);
    assert_eq!(island.vertex_count, 8);
    assert!((island.min_up - 3.0).abs() < 1.0e-6);
    assert!(audit.coplanar_pairs.is_empty(), "{audit:?}");
}

#[test]
fn grounded_second_body_is_not_an_island() {
    // Disconnected but resting on the ground plane:
    // supported, not floating.
    let (p, f) = merge(cube([0.0, 0.0, 0.0], 1.0), cube([2.0, 0.0, 0.0], 0.5));
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert!(audit.is_clean(), "grounded body flagged: {audit:?}");
}

#[test]
fn audit_is_deterministic() {
    let (p, f) = merge(
        merge(cube([0.0, 0.0, 0.0], 1.0), patch(1.0)),
        cube([2.0, 3.0, 2.0], 0.2),
    );
    let d = doc(p, f);
    let a = audit_mesh(&d, &AuditConfig::default()).expect("audit runs");
    let b = audit_mesh(&d, &AuditConfig::default()).expect("audit runs");
    assert_eq!(a, b);
    assert!(!a.coplanar_pairs.is_empty() && !a.floating_islands.is_empty());
}
