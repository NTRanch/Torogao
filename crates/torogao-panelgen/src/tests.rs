//! Acceptance battery for torogao-panelgen/1.
//!
//! The invariants asserted here were pre-stated in the build record
//! before the generator was run against them:
//!
//! 1. Determinism (D-1397): identical parameters produce
//!    byte-identical canonical serializations across repeated runs.
//! 2. Seed sensitivity: a different seed produces different bytes.
//! 3. Closed solids: every solid is edge-manifold (each undirected
//!    edge shared by exactly 2 triangles), has Euler characteristic
//!    2, and has positive signed volume (outward winding).
//! 4. Containment: every vertex lies inside the panel footprint and
//!    at or below base_thickness + relief_height.
//! 5. No interpenetration: feature footprints are pairwise disjoint
//!    (each lies strictly inside its own grid cell).
//! 6. Density monotonicity: for a fixed seed, feature count is
//!    non-decreasing as detail_density rises.
//! 7. Relief monotonicity: for a fixed seed, max height is
//!    non-decreasing as relief_height rises.
//! 8. Pass layering: more passes never produce fewer features.
//! 9. Taper response: taper 0 gives straight walls (top footprint
//!    equals bottom footprint); taper > 0 shrinks the top.
//! 10. Refusals: every out-of-range parameter is rejected with its
//!     stable typed code, before any output exists.

use super::*;
use std::collections::{HashMap, HashSet};

fn params_with(seed: u64) -> PanelParams {
    PanelParams {
        seed,
        ..PanelParams::defaults()
    }
}

/// Signed volume of one solid; positive iff winding is outward.
fn solid_signed_volume(mesh: &PanelMesh, solid: usize) -> f32 {
    let mut volume = 0.0f32;
    for tri in &mesh.triangles()[mesh.solid_triangles()[solid].clone()] {
        let a = mesh.positions()[tri[0] as usize];
        let b = mesh.positions()[tri[1] as usize];
        let c = mesh.positions()[tri[2] as usize];
        let cross = [
            b[1] * c[2] - b[2] * c[1],
            b[2] * c[0] - b[0] * c[2],
            b[0] * c[1] - b[1] * c[0],
        ];
        volume += (a[0] * cross[0] + a[1] * cross[1] + a[2] * cross[2]) / 6.0;
    }
    volume
}

#[test]
fn twin_run_byte_identity() {
    let params = params_with(42);
    let first = generate(&params)
        .expect("valid params")
        .serialize_canonical();
    let second = generate(&params)
        .expect("valid params")
        .serialize_canonical();
    assert_eq!(first, second, "same params must give identical bytes");
    assert!(first.starts_with(b"torogao-panelgen/1\n"));
}

#[test]
fn seed_changes_output() {
    let a = generate(&params_with(1)).unwrap().serialize_canonical();
    let b = generate(&params_with(2)).unwrap().serialize_canonical();
    assert_ne!(a, b, "different seeds must give different panels");
}

#[test]
fn every_solid_is_closed_manifold_with_outward_winding() {
    let mesh = generate(&params_with(7)).unwrap();
    assert!(mesh.solid_count() > 1, "battery needs features present");
    for solid in 0..mesh.solid_count() {
        let tri_range = mesh.solid_triangles()[solid].clone();
        let vert_range = mesh.solid_vertices()[solid].clone();
        let mut edge_use: HashMap<(u32, u32), u32> = HashMap::new();
        let mut verts: HashSet<u32> = HashSet::new();
        for tri in &mesh.triangles()[tri_range.clone()] {
            for i in 0..3 {
                let a = tri[i];
                let b = tri[(i + 1) % 3];
                *edge_use.entry((a.min(b), a.max(b))).or_insert(0) += 1;
                verts.insert(a);
            }
        }
        assert!(
            edge_use.values().all(|&n| n == 2),
            "solid {solid}: every edge must be shared by exactly 2 triangles"
        );
        let v = verts.len() as i64;
        let e = edge_use.len() as i64;
        let f = tri_range.len() as i64;
        assert_eq!(
            v - e + f,
            2,
            "solid {solid}: Euler characteristic must be 2"
        );
        assert_eq!(vert_range.len(), verts.len());
        assert!(
            solid_signed_volume(&mesh, solid) > 0.0,
            "solid {solid}: signed volume must be positive (outward winding)"
        );
    }
}

#[test]
fn vertices_stay_inside_the_panel_envelope() {
    let params = params_with(9);
    let mesh = generate(&params).unwrap();
    let z_max = params.base_thickness + params.relief_height;
    for p in mesh.positions() {
        assert!(
            p[0].abs() <= params.width / 2.0 + 1e-4,
            "x outside footprint: {p:?}"
        );
        assert!(
            p[1].abs() <= params.depth / 2.0 + 1e-4,
            "y outside footprint: {p:?}"
        );
        assert!(
            p[2] >= 0.0 && p[2] <= z_max + 1e-4,
            "z outside envelope: {p:?}"
        );
    }
    // The tallest feature of pass 0 draws height in [0.25, 1.0) of the
    // relief cap, so the realised max must exceed the slab alone.
    assert!(mesh.max_height() > params.base_thickness);
    assert!(mesh.max_height() <= z_max);
}

#[test]
fn feature_footprints_are_pairwise_disjoint() {
    let mesh = generate(&params_with(11)).unwrap();
    // Bottom rectangles of the feature solids (verts 0..4 of each).
    let mut rects: Vec<(f32, f32, f32, f32)> = Vec::new();
    for solid in 1..mesh.solid_count() {
        let vr = mesh.solid_vertices()[solid].clone();
        let xs: Vec<f32> = mesh.positions()[vr.clone()].iter().map(|p| p[0]).collect();
        let ys: Vec<f32> = mesh.positions()[vr].iter().map(|p| p[1]).collect();
        let (x0, x1) = (
            xs.iter().fold(f32::MAX, |a, &b| a.min(b)),
            xs.iter().fold(f32::MIN, |a, &b| a.max(b)),
        );
        let (y0, y1) = (
            ys.iter().fold(f32::MAX, |a, &b| a.min(b)),
            ys.iter().fold(f32::MIN, |a, &b| a.max(b)),
        );
        rects.push((x0, y0, x1, y1));
    }
    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            let (a, b) = (rects[i], rects[j]);
            let overlap = a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3;
            assert!(
                !overlap,
                "features {i} and {j} interpenetrate: {a:?} vs {b:?}"
            );
        }
    }
}

#[test]
fn density_is_monotone_for_a_fixed_seed() {
    let mut last = 0usize;
    for density in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
        let mut params = params_with(1234);
        params.detail_density = density;
        let count = generate(&params).unwrap().feature_count();
        assert!(
            count >= last,
            "density {density}: feature count {count} fell below previous {last}"
        );
        last = count;
    }
    let mut params = params_with(1234);
    params.detail_density = 0.0;
    assert_eq!(generate(&params).unwrap().feature_count(), 0);
    params.detail_density = 1.0;
    let cells = (params.cells_across * params.cells_down()) as usize;
    assert_eq!(generate(&params).unwrap().feature_count(), cells);
}

#[test]
fn relief_height_is_monotone_for_a_fixed_seed() {
    let mut last = 0.0f32;
    for relief in [0.5f32, 2.0, 6.0, 20.0] {
        let mut params = params_with(77);
        params.relief_height = relief;
        let height = generate(&params).unwrap().max_height();
        assert!(
            height >= last,
            "relief {relief}: max height {height} fell below previous {last}"
        );
        last = height;
    }
    let mut params = params_with(77);
    params.relief_height = 0.0;
    let flat = generate(&params).unwrap();
    assert_eq!(flat.feature_count(), 0, "zero relief emits the slab only");
    assert_eq!(flat.max_height(), params.base_thickness);
}

#[test]
fn more_passes_never_remove_features() {
    let mut last = 0usize;
    for passes in [1u8, 2, 3, 4] {
        let mut params = params_with(555);
        params.detail_passes = passes;
        let count = generate(&params).unwrap().feature_count();
        assert!(
            count >= last,
            "passes {passes}: count {count} < previous {last}"
        );
        last = count;
    }
}

#[test]
fn taper_shrinks_the_top_face() {
    // First feature solid of a straight-walled panel: top rectangle
    // spans the same x/y extents as the bottom rectangle.
    let mut straight = params_with(3);
    straight.taper = 0.0;
    let mesh = generate(&straight).unwrap();
    let vr = mesh.solid_vertices()[1].clone();
    let verts = &mesh.positions()[vr];
    let bottom_span = verts[1][0] - verts[0][0];
    let top_span = verts[5][0] - verts[4][0];
    assert!(
        (bottom_span - top_span).abs() < 1e-6,
        "taper 0 must be straight-walled"
    );

    let mut tapered = params_with(3);
    tapered.taper = TAPER_MAX;
    let mesh = generate(&tapered).unwrap();
    let vr = mesh.solid_vertices()[1].clone();
    let verts = &mesh.positions()[vr];
    let bottom_span = verts[1][0] - verts[0][0];
    let top_span = verts[5][0] - verts[4][0];
    assert!(
        top_span < bottom_span * 0.11,
        "taper {TAPER_MAX} must shrink the top to ~10%: {top_span} vs {bottom_span}"
    );
}

#[test]
fn censused_pass_families_all_generate() {
    // The censused trees stack 1, 2, or 4 passes (S0; S1..S12;
    // S13..S23). Each family must generate a valid closed panel.
    for passes in [1u8, 2, 4] {
        let mut params = params_with(2026);
        params.detail_passes = passes;
        let mesh = generate(&params).unwrap();
        assert!(mesh.feature_count() > 0);
        for solid in 0..mesh.solid_count() {
            assert!(solid_signed_volume(&mesh, solid) > 0.0);
        }
    }
}

#[test]
fn out_of_range_parameters_are_refused_with_stable_codes() {
    let base = PanelParams::defaults();
    let cases: Vec<(PanelParams, &str)> = vec![
        (PanelParams { width: 0.0, ..base }, "TPG-WIDTH"),
        (
            PanelParams {
                width: f32::NAN,
                ..base
            },
            "TPG-WIDTH",
        ),
        (
            PanelParams {
                depth: -1.0,
                ..base
            },
            "TPG-DEPTH",
        ),
        (
            PanelParams {
                base_thickness: 0.0,
                ..base
            },
            "TPG-BASE-THICKNESS",
        ),
        (
            PanelParams {
                relief_height: -0.5,
                ..base
            },
            "TPG-RELIEF-HEIGHT",
        ),
        (
            PanelParams {
                detail_passes: 0,
                ..base
            },
            "TPG-DETAIL-PASSES",
        ),
        (
            PanelParams {
                detail_passes: 5,
                ..base
            },
            "TPG-DETAIL-PASSES",
        ),
        (
            PanelParams {
                cells_across: 0,
                ..base
            },
            "TPG-CELLS-ACROSS",
        ),
        (
            PanelParams {
                cells_across: 65,
                ..base
            },
            "TPG-CELLS-ACROSS",
        ),
        (
            PanelParams {
                detail_density: 1.5,
                ..base
            },
            "TPG-DETAIL-DENSITY",
        ),
        (
            PanelParams {
                taper: 0.95,
                ..base
            },
            "TPG-TAPER",
        ),
    ];
    for (params, code) in cases {
        let err = generate(&params).expect_err("out-of-range params must be refused");
        assert_eq!(err.code(), code, "wrong refusal code for {params:?}");
    }
}
