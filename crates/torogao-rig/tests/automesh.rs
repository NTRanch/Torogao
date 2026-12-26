//! Property tests for the alpha-grid auto-mesher and the
//! image-space deformers (crate `automesh` module).
//!
//! The properties under test are the commission's proof
//! contract, stated as checks over synthetic alpha planes:
//! the vertex budget holds by construction (with bounded
//! coarsening), neither closed-form deformer can fold a mesh
//! (signed triangle area keeps its sign over the full
//! parameter ranges), deformation in image space survives
//! re-layout (placement applied afterwards, in any form, does
//! not change the image-space result), and the builder is
//! deterministic (same alpha in, identical mesh out).

use torogao_rig::automesh::{
    MAX_AUTO_VERTICES, PartClass, Placement, auto_mesh, ellipse_squash, place, sphere_turn, unplace,
};
use torogao_rig::math::Vec2;
use torogao_rig::model::{Drawable, Mesh, Part};

/// A filled disc of radius `r` centred in a `w` x `h` plane.
fn disc_alpha(w: u32, h: u32, r: f32) -> Vec<u8> {
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let mut alpha = vec![0u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            if dx * dx + dy * dy <= r * r {
                alpha[(y * w + x) as usize] = 255;
            }
        }
    }
    alpha
}

fn signed_area(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

/// Every triangle's signed area keeps the sign it had in
/// `before` (and none collapses to zero).
fn assert_no_fold(before: &[Vec2], after: &[Vec2], indices: &[u32]) {
    for tri in indices.chunks_exact(3) {
        let (i, j, k) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let a0 = signed_area(before[i], before[j], before[k]);
        let a1 = signed_area(after[i], after[j], after[k]);
        assert!(a0 != 0.0, "rest mesh has a degenerate triangle");
        assert!(
            a1 * a0 > 0.0,
            "triangle folded: rest area {a0}, deformed area {a1}"
        );
    }
}

fn empty_part() -> Part {
    Part {
        mesh: Mesh {
            verts: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            origin: Vec2::ZERO,
        },
        drawable: Drawable::default(),
        texture_slots: [None, None, None],
    }
}

#[test]
fn empty_and_mismatched_planes_are_refused() {
    assert!(auto_mesh(&[], 0, 0, PartClass::Default).is_none());
    assert!(auto_mesh(&[0u8; 16], 4, 4, PartClass::Default).is_none());
    assert!(auto_mesh(&[0u8; 15], 4, 4, PartClass::Default).is_none());
    assert!(auto_mesh(&[0u8; 17], 4, 4, PartClass::Default).is_none());
}

#[test]
fn mesh_shape_invariants_hold() {
    let alpha = disc_alpha(200, 160, 60.0);
    let built = auto_mesh(&alpha, 200, 160, PartClass::Default).expect("disc meshes");
    let mesh = &built.mesh;
    assert!(mesh.verts.len() <= MAX_AUTO_VERTICES);
    assert_eq!(mesh.verts.len(), mesh.uvs.len());
    assert_eq!(mesh.indices.len() % 3, 0);
    assert!(
        mesh.indices
            .iter()
            .all(|&i| (i as usize) < mesh.verts.len())
    );
    for (v, uv) in mesh.verts.iter().zip(mesh.uvs.iter()) {
        assert_eq!(uv.x, v.x / 200.0);
        assert_eq!(uv.y, v.y / 160.0);
    }
    assert!(built.bbox[2] >= 119 && built.bbox[2] <= 121);
    assert!(built.bbox[3] >= 119 && built.bbox[3] <= 121);
}

#[test]
fn vertex_budget_coarsens_boundedly() {
    let alpha = vec![255u8; 4096 * 4096];
    let built = auto_mesh(&alpha, 4096, 4096, PartClass::Default).expect("plane meshes");
    assert!(built.mesh.verts.len() <= MAX_AUTO_VERTICES);
    assert!(
        built.spacing > PartClass::Default.spacing(),
        "coarsening must be reported, spacing {}",
        built.spacing
    );
}

#[test]
fn class_spacing_table_is_the_census_table() {
    assert_eq!(PartClass::Face.spacing(), 6);
    assert_eq!(PartClass::Torso.spacing(), 8);
    assert_eq!(PartClass::Hair.spacing(), 8);
    assert_eq!(PartClass::Default.spacing(), 10);
    let alpha = disc_alpha(240, 240, 100.0);
    let face = auto_mesh(&alpha, 240, 240, PartClass::Face).unwrap();
    let plain = auto_mesh(&alpha, 240, 240, PartClass::Default).unwrap();
    assert!(face.mesh.verts.len() >= plain.mesh.verts.len());
}

#[test]
fn deterministic_same_alpha_same_mesh() {
    let alpha = disc_alpha(180, 140, 55.0);
    let a = auto_mesh(&alpha, 180, 140, PartClass::Hair).unwrap();
    let b = auto_mesh(&alpha, 180, 140, PartClass::Hair).unwrap();
    assert_eq!(a.mesh.verts, b.mesh.verts);
    assert_eq!(a.mesh.uvs, b.mesh.uvs);
    assert_eq!(a.mesh.indices, b.mesh.indices);
    assert_eq!(a.spacing, b.spacing);
    assert_eq!(a.bbox, b.bbox);
}

#[test]
fn sphere_turn_never_folds() {
    let alpha = disc_alpha(240, 240, 110.0);
    let built = auto_mesh(&alpha, 240, 240, PartClass::Face).unwrap();
    let centre = Vec2::new(120.0, 120.0);
    let mut angle = -30.0f32;
    while angle <= 30.0 {
        let mut verts = built.mesh.verts.clone();
        sphere_turn(&mut verts, centre, 115.0, angle);
        assert_no_fold(&built.mesh.verts, &verts, &built.mesh.indices);
        angle += 5.0;
    }
}

#[test]
fn ellipse_squash_never_folds_and_preserves_vertical_order() {
    let alpha = disc_alpha(240, 240, 110.0);
    let built = auto_mesh(&alpha, 240, 240, PartClass::Face).unwrap();
    for residual in [0.10f32, 0.12, 0.5, 1.0] {
        let mut verts = built.mesh.verts.clone();
        ellipse_squash(
            &mut verts,
            Vec2::new(120.0, 120.0),
            Vec2::new(80.0, 40.0),
            residual,
        );
        assert_no_fold(&built.mesh.verts, &verts, &built.mesh.indices);
        let mut pairs: Vec<(Vec2, Vec2)> = built
            .mesh
            .verts
            .iter()
            .copied()
            .zip(verts.iter().copied())
            .collect();
        pairs.sort_by(|a, b| a.0.x.total_cmp(&b.0.x).then(a.0.y.total_cmp(&b.0.y)));
        for w in pairs.windows(2) {
            if w[0].0.x == w[1].0.x {
                assert!(w[0].1.y <= w[1].1.y, "vertical order broke");
            }
        }
    }
}

#[test]
fn deformation_survives_relayout() {
    let alpha = disc_alpha(240, 240, 110.0);
    let built = auto_mesh(&alpha, 240, 240, PartClass::Default).unwrap();
    let mut deformed = built.mesh.verts.clone();
    sphere_turn(&mut deformed, Vec2::new(120.0, 120.0), 115.0, 25.0);
    ellipse_squash(
        &mut deformed,
        Vec2::new(120.0, 110.0),
        Vec2::new(70.0, 30.0),
        0.10,
    );
    for placement in [
        Placement {
            scale: 1.0,
            rotation_degrees: 0.0,
            translation: Vec2::ZERO,
        },
        Placement {
            scale: 1.7,
            rotation_degrees: -20.0,
            translation: Vec2::new(300.0, 45.0),
        },
        Placement {
            scale: 0.5,
            rotation_degrees: 90.0,
            translation: Vec2::new(-80.0, 512.0),
        },
    ] {
        let placed = place(&deformed, placement);
        let back = unplace(&placed, placement);
        for (want, got) in deformed.iter().zip(back.iter()) {
            assert!(
                (want.x - got.x).abs() < 1e-3,
                "x drift: {want:?} vs {got:?}"
            );
            assert!(
                (want.y - got.y).abs() < 1e-3,
                "y drift: {want:?} vs {got:?}"
            );
        }
    }
}

#[test]
fn part_fill_auto_mesh_default_fill() {
    let alpha = disc_alpha(120, 120, 40.0);
    let mut part = empty_part();
    assert!(part.fill_auto_mesh(&alpha, 120, 120, PartClass::Default));
    assert!(!part.mesh.verts.is_empty());
    let mut empty = empty_part();
    assert!(!empty.fill_auto_mesh(&[0u8; 4], 2, 2, PartClass::Default));
    assert!(empty.mesh.verts.is_empty());
}
