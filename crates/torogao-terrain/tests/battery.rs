//! The torogao-terrain battery: half validation (closed-form
//! ground truth), half adversarial (planted defects must be
//! caught, out-of-domain inputs refused).
//!
//! Sentinel structure: the cone and pyramid tests are must-pass
//! sentinels (mesh vertices against analytic heights, bitwise on
//! the domain where the closed form is exact in f32); the
//! planted-discontinuity test is a must-fail sentinel (the seam
//! checker must reject meshes baked from inconsistent data).

use torogao_terrain::control::{ControlFields, pack, unpack};
use torogao_terrain::data::{Region, RegionLoc, Terrain};
use torogao_terrain::error::{ParseErrorKind, TerrainError};
use torogao_terrain::fnv1a_64;
use torogao_terrain::mesh::{Mesh, SeamFault, SharedEdge, check_border_continuity, mesh_region};
use torogao_terrain::scatter::{ScatterParams, scatter};
use torogao_terrain::text::{from_text, to_text};

// ----------------------------------------------------------------
// Fixtures
// ----------------------------------------------------------------

/// Build a region whose heights are `f(global_gx, global_gz)`.
fn region_fn(size: u32, loc: RegionLoc, f: impl Fn(i64, i64) -> f32) -> Region {
    let ogx = loc.origin_gx(size);
    let ogz = loc.origin_gz(size);
    let mut heights = Vec::with_capacity((size * size) as usize);
    for lz in 0..size as i64 {
        for lx in 0..size as i64 {
            heights.push(f(ogx + lx, ogz + lz));
        }
    }
    Region::new(size, heights, vec![0; (size * size) as usize]).expect("fixture region is valid")
}

fn terrain_of(size: u32, spacing: f32, regions: Vec<(RegionLoc, Region)>) -> Terrain {
    let mut terrain = Terrain::new(spacing, size).expect("fixture terrain is valid");
    for (loc, region) in regions {
        terrain
            .add_region(loc, region)
            .expect("fixture regions fit");
    }
    terrain
}

fn plane(gx: i64, gz: i64) -> f32 {
    0.5 * gx as f32 + 0.25 * gz as f32
}

fn scatter_params() -> ScatterParams {
    ScatterParams {
        seed: 0x5eed,
        asset_id: 3,
        candidates_per_cell: 8,
        height_min_m: -10.0,
        height_max_m: 10.0,
        slope_max_rad: 1.5,
        base_texture_mask: u32::MAX,
        scale_min: 0.75,
        scale_max: 1.25,
    }
}

// ----------------------------------------------------------------
// Validation
// ----------------------------------------------------------------

#[test]
fn plane_mesh_matches_closed_form_counts_and_samples() {
    let size = 64;
    let loc = RegionLoc { x: 0, z: 0 };
    let terrain = terrain_of(size, 1.0, vec![(loc, region_fn(size, loc, plane))]);
    let mesh = mesh_region(&terrain, loc, 0, 1.0).expect("mesh bakes");
    // Closed-form counts: (n+1)^2 grid + 4n skirt; 6n^2 + 24n indices.
    assert_eq!(mesh.positions.len(), 65 * 65 + 4 * 64);
    assert_eq!(mesh.normals.len(), mesh.positions.len());
    assert_eq!(mesh.control.len(), mesh.positions.len());
    assert_eq!(mesh.indices.len(), 6 * 64 * 64 + 24 * 64);
    // Every grid vertex sits exactly on the plane, except the two
    // far border lines: with no neighbour present they extend the
    // region's own last row/column (edge policy: extend), so their
    // heights are the plane at the clamped sample.
    let side = 65usize;
    for j in 0..side {
        for i in 0..side {
            let vertex = mesh.positions[j * side + i];
            let expected_h = plane((i as i64).min(63), (j as i64).min(63));
            assert_eq!(vertex, [i as f32, expected_h, j as f32]);
        }
    }
    // Skirt vertices are the border ring dropped by the skirt depth.
    for k in 0..Mesh::skirt_vertex_count(64) {
        let skirt = mesh.positions[Mesh::grid_vertex_count(64) + k];
        assert!(
            mesh.positions[..Mesh::grid_vertex_count(64)]
                .iter()
                .any(|p| {
                    p[0] == skirt[0] && p[2] == skirt[2] && (p[1] - skirt[1] - 1.0).abs() < 1e-6
                })
        );
    }
}

#[test]
fn sentinel_cone_axis_samples_are_bitwise_exact() {
    // MUST-PASS SENTINEL. Cone h = max(0, 32 - r) about grid
    // (64, 64) in a 128 region. On the two axis lines through the
    // centre the closed form is exact in f32, so mesh heights must
    // equal it bitwise; counts must equal the closed forms.
    let size = 128;
    let loc = RegionLoc { x: 0, z: 0 };
    let region = region_fn(size, loc, |gx, gz| {
        let dx = (gx - 64) as f64;
        let dz = (gz - 64) as f64;
        (32.0 - (dx * dx + dz * dz).sqrt()).max(0.0) as f32
    });
    let terrain = terrain_of(size, 1.0, vec![(loc, region)]);
    let mesh = mesh_region(&terrain, loc, 0, 2.0).expect("mesh bakes");
    assert_eq!(mesh.positions.len(), 129 * 129 + 4 * 128);
    assert_eq!(mesh.indices.len(), 6 * 128 * 128 + 24 * 128);
    let side = 129usize;
    for d in -64i64..=64 {
        let expected = (32.0f64 - (d as f64).abs()).max(0.0) as f32;
        // Along z = 64 (varying x) and along x = 64 (varying z).
        let along_x = mesh.positions[64 * side + (64 + d) as usize];
        let along_z = mesh.positions[(64 + d) as usize * side + 64];
        assert_eq!(
            along_x[1].to_bits(),
            expected.to_bits(),
            "cone axis x at d={d}"
        );
        assert_eq!(
            along_z[1].to_bits(),
            expected.to_bits(),
            "cone axis z at d={d}"
        );
        assert_eq!(along_x[0], (64 + d) as f32);
        assert_eq!(along_z[2], (64 + d) as f32);
    }
    // Every mesh normal is finite and unit length.
    for normal in &mesh.normals {
        assert!(normal.iter().all(|c| c.is_finite()));
        let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-5);
    }
}

#[test]
fn sentinel_pyramid_is_exact_on_the_whole_grid() {
    // Companion sentinel: the pyramid h = 32 - max(|dx|, |dz|) is
    // integer-valued, hence exact in f32 at every grid vertex.
    let size = 128;
    let loc = RegionLoc { x: 0, z: 0 };
    let region = region_fn(size, loc, |gx, gz| {
        let dx = (gx - 64).abs();
        let dz = (gz - 64).abs();
        (32 - dx.max(dz)).max(0) as f32
    });
    let terrain = terrain_of(size, 1.0, vec![(loc, region)]);
    let mesh = mesh_region(&terrain, loc, 0, 1.0).expect("mesh bakes");
    let side = 129usize;
    for j in 0..side {
        for i in 0..side {
            let dx = (i as i64 - 64).abs();
            let dz = (j as i64 - 64).abs();
            let expected = (32 - dx.max(dz)).max(0) as f32;
            assert_eq!(
                mesh.positions[j * side + i][1].to_bits(),
                expected.to_bits()
            );
        }
    }
}

#[test]
fn plane_normals_match_the_closed_form_gradient() {
    let size = 64;
    let loc = RegionLoc { x: 0, z: 0 };
    let terrain = terrain_of(size, 1.0, vec![(loc, region_fn(size, loc, plane))]);
    let mesh = mesh_region(&terrain, loc, 0, 1.0).expect("mesh bakes");
    // n = normalize(-dhdx, 1, -dhdz) with dhdx = 0.5, dhdz = 0.25.
    let len = (0.25f32 + 1.0 + 0.0625).sqrt();
    let expected = [-0.5 / len, 1.0 / len, -0.25 / len];
    let side = 65usize;
    // Vertices whose whole central-difference stencil lies on
    // samples this region owns: the last row/column's outward
    // difference uses the extend edge policy by design.
    for j in 1..side - 2 {
        for i in 1..side - 2 {
            let normal = mesh.normals[j * side + i];
            for axis in 0..3 {
                assert!(
                    (normal[axis] - expected[axis]).abs() < 1e-6,
                    "normal at ({i}, {j})"
                );
            }
        }
    }
}

#[test]
fn flat_mesh_triangles_all_face_up() {
    let size = 64;
    let loc = RegionLoc { x: 0, z: 0 };
    let terrain = terrain_of(size, 1.0, vec![(loc, region_fn(size, loc, |_, _| 2.0))]);
    let mesh = mesh_region(&terrain, loc, 0, 1.0).expect("mesh bakes");
    let grid_indices = 6 * 64 * 64;
    for tri in mesh.indices[..grid_indices].chunks_exact(3) {
        let a = mesh.positions[tri[0] as usize];
        let b = mesh.positions[tri[1] as usize];
        let c = mesh.positions[tri[2] as usize];
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cross = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        assert_eq!(cross[0], 0.0);
        assert!(cross[1] > 0.0, "grid triangle must wind +Y");
        assert_eq!(cross[2], 0.0);
    }
}

#[test]
fn two_region_plane_seam_is_bitwise_continuous() {
    let size = 64;
    let west = RegionLoc { x: 0, z: 0 };
    let east = RegionLoc { x: 1, z: 0 };
    let north = RegionLoc { x: 0, z: 0 };
    let south = RegionLoc { x: 0, z: 1 };
    let diag = RegionLoc { x: 1, z: 1 };
    let terrain = terrain_of(
        size,
        1.0,
        vec![
            (west, region_fn(size, west, plane)),
            (east, region_fn(size, east, plane)),
            (south, region_fn(size, south, plane)),
            (diag, region_fn(size, diag, plane)),
        ],
    );
    let mesh_west = mesh_region(&terrain, west, 0, 1.0).expect("mesh bakes");
    let mesh_east = mesh_region(&terrain, east, 0, 1.0).expect("mesh bakes");
    let mesh_south = mesh_region(&terrain, south, 0, 1.0).expect("mesh bakes");
    check_border_continuity(&mesh_west, &mesh_east, SharedEdge::EastWest)
        .expect("east-west seam is continuous");
    check_border_continuity(
        &mesh_region(&terrain, north, 0, 1.0).expect("mesh bakes"),
        &mesh_south,
        SharedEdge::NorthSouth,
    )
    .expect("north-south seam is continuous");
}

#[test]
fn lod1_counts_match_the_closed_form() {
    let size = 64;
    let loc = RegionLoc { x: 0, z: 0 };
    let terrain = terrain_of(size, 1.0, vec![(loc, region_fn(size, loc, plane))]);
    let mesh = mesh_region(&terrain, loc, 1, 1.0).expect("mesh bakes");
    assert_eq!(mesh.cells_per_side, 32);
    assert_eq!(mesh.positions.len(), 33 * 33 + 4 * 32);
    assert_eq!(mesh.indices.len(), 6 * 32 * 32 + 24 * 32);
    // LOD1 vertices are the even samples of the plane, exactly;
    // the far lines extend the home edge sample, as at LOD0.
    let side = 33usize;
    for j in 0..side {
        for i in 0..side {
            let vertex = mesh.positions[j * side + i];
            let expected_h = plane((2 * i as i64).min(63), (2 * j as i64).min(63));
            assert_eq!(vertex, [2.0 * i as f32, expected_h, 2.0 * j as f32]);
        }
    }
}

#[test]
fn control_words_round_trip_and_reach_the_mesh() {
    let fields = ControlFields {
        base_texture: 29,
        overlay_texture: 12,
        blend: 77,
        uv_rotation_steps: 3,
        uv_scale_index: 6,
        hole: false,
        navigation: true,
        autoshader: false,
    };
    let word = pack(fields).expect("fields in range");
    assert_eq!(unpack(word), fields);

    let size = 64;
    let count = (size * size) as usize;
    let region = Region::new(size, vec![0.0; count], vec![word; count]).expect("valid region");
    let loc = RegionLoc { x: 0, z: 0 };
    let terrain = terrain_of(size, 1.0, vec![(loc, region)]);
    let mesh = mesh_region(&terrain, loc, 0, 1.0).expect("mesh bakes");
    assert!(mesh.control.iter().all(|&w| w == word));
}

#[test]
fn bilinear_midpoint_equals_the_plane_value() {
    let size = 64;
    let loc = RegionLoc { x: 0, z: 0 };
    let terrain = terrain_of(size, 1.0, vec![(loc, region_fn(size, loc, plane))]);
    assert_eq!(
        terrain.height_at_world(10.5, 20.5),
        Some(0.5 * 10.5 + 0.25 * 20.5)
    );
    assert_eq!(
        terrain.height_at_world(-0.5, 0.0),
        None,
        "outside the terrain is absent"
    );
}

#[test]
fn scatter_counts_the_interior_cell_exactly() {
    // 3x3 regions of flat terrain: the centre cell (0,0) is fully
    // interior, so every candidate there is accepted: the count
    // is candidates_per_cell, closed form.
    let size = 64;
    let mut regions = Vec::new();
    for z in -1..=1 {
        for x in -1..=1 {
            let loc = RegionLoc { x, z };
            regions.push((loc, region_fn(size, loc, |_, _| 0.0)));
        }
    }
    let terrain = terrain_of(size, 1.0, regions);
    let params = scatter_params();
    let list = scatter(&terrain, &params).expect("scatter runs");
    let in_centre = list
        .instances
        .iter()
        .filter(|i| (0.0..32.0).contains(&i.position[0]) && (0.0..32.0).contains(&i.position[2]))
        .count();
    assert_eq!(in_centre, params.candidates_per_cell as usize);
    for instance in &list.instances {
        assert!((-64.0..=128.0).contains(&instance.position[0]));
        assert!((-64.0..=128.0).contains(&instance.position[2]));
        assert_eq!(
            terrain.height_at_world(instance.position[0], instance.position[2]),
            Some(instance.position[1]),
            "instance y is the terrain height at its position"
        );
        assert!((params.scale_min..=params.scale_max).contains(&instance.scale));
    }
}

#[test]
fn scatter_filters_reject_steep_and_out_of_range_terrain() {
    let size = 64;
    let loc = RegionLoc { x: 0, z: 0 };
    // Slope atan(4) ~ 1.33 rad > slope_max 0.5: nothing is placed.
    let steep = terrain_of(
        size,
        1.0,
        vec![(loc, region_fn(size, loc, |gx, _| 4.0 * gx as f32))],
    );
    let mut params = scatter_params();
    params.slope_max_rad = 0.5;
    params.height_min_m = -1000.0;
    params.height_max_m = 1000.0;
    assert_eq!(
        scatter(&steep, &params)
            .expect("scatter runs")
            .instances
            .len(),
        0
    );
    // Flat but above the height window: nothing is placed.
    let high = terrain_of(size, 1.0, vec![(loc, region_fn(size, loc, |_, _| 50.0))]);
    assert_eq!(
        scatter(&high, &scatter_params())
            .expect("scatter runs")
            .instances
            .len(),
        0
    );
}

#[test]
fn text_round_trip_is_canonical_across_insertion_orders() {
    let size = 64;
    let a = RegionLoc { x: 0, z: 0 };
    let b = RegionLoc { x: -1, z: 3 };
    let c = RegionLoc { x: 2, z: -2 };
    let build = |order: Vec<RegionLoc>| {
        terrain_of(
            size,
            2.5,
            order
                .into_iter()
                .map(|loc| (loc, region_fn(size, loc, |gx, gz| (gx - gz) as f32 * 0.125)))
                .collect(),
        )
    };
    let t1 = build(vec![a, b, c]);
    let t2 = build(vec![c, a, b]);
    let doc1 = to_text(&t1);
    assert_eq!(
        doc1,
        to_text(&t2),
        "insertion order cannot change the document"
    );
    let parsed = from_text(&doc1).expect("document parses");
    assert_eq!(parsed, t1);
    assert_eq!(to_text(&parsed), doc1, "round trip is byte-stable");
    // Region headers appear in canonical order.
    let headers: Vec<&str> = doc1.lines().filter(|l| l.starts_with("region ")).collect();
    assert_eq!(headers, vec!["region -1 3", "region 0 0", "region 2 -2"]);
}

#[test]
fn twin_run_outputs_are_byte_identical() {
    let size = 64;
    let west = RegionLoc { x: 0, z: 0 };
    let east = RegionLoc { x: 1, z: 0 };
    let build = || {
        terrain_of(
            size,
            1.0,
            vec![
                (west, region_fn(size, west, plane)),
                (
                    east,
                    region_fn(size, east, |gx, gz| {
                        plane(gx, gz) + ((gx * gz) % 7) as f32 * 0.5
                    }),
                ),
            ],
        )
    };
    let run = || {
        let terrain = build();
        let m0 = mesh_region(&terrain, west, 0, 1.5).expect("mesh bakes");
        let m1 = mesh_region(&terrain, east, 1, 1.5).expect("mesh bakes");
        let list = scatter(&terrain, &scatter_params()).expect("scatter runs");
        (
            m0.to_bytes(),
            m1.to_bytes(),
            list.to_bytes(),
            to_text(&terrain).into_bytes(),
        )
    };
    let (a0, a1, a2, a3) = run();
    let (b0, b1, b2, b3) = run();
    assert_eq!(a0, b0);
    assert_eq!(a1, b1);
    assert_eq!(a2, b2);
    assert_eq!(a3, b3);
    // Digests are printed so the gate log carries them as evidence.
    println!("twin-run mesh-west-lod0 fnv1a64 {:016x}", fnv1a_64(&a0));
    println!("twin-run mesh-east-lod1 fnv1a64 {:016x}", fnv1a_64(&a1));
    println!("twin-run scatter fnv1a64 {:016x}", fnv1a_64(&a2));
    println!("twin-run text fnv1a64 {:016x}", fnv1a_64(&a3));
}

// ----------------------------------------------------------------
// Adversarial
// ----------------------------------------------------------------

#[test]
fn empty_terrain_refuses_and_empties_cleanly() {
    let terrain = Terrain::new(1.0, 64).expect("valid terrain");
    let loc = RegionLoc { x: 0, z: 0 };
    assert_eq!(terrain.height_at_grid(0, 0), None);
    assert_eq!(terrain.height_at_world(0.0, 0.0), None);
    assert_eq!(
        mesh_region(&terrain, loc, 0, 1.0).unwrap_err(),
        TerrainError::MissingRegion { loc }
    );
    let list = scatter(&terrain, &scatter_params()).expect("scatter runs");
    assert!(list.instances.is_empty());
}

#[test]
fn far_edge_extends_when_the_neighbour_is_absent() {
    let size = 64;
    let loc = RegionLoc { x: 0, z: 0 };
    let region = region_fn(size, loc, |gx, _| if gx == 63 { 9.0 } else { 0.0 });
    let terrain = terrain_of(size, 1.0, vec![(loc, region)]);
    let mesh = mesh_region(&terrain, loc, 0, 1.0).expect("mesh bakes");
    let side = 65usize;
    for j in 0..side {
        assert_eq!(
            mesh.positions[j * side + 64][1],
            9.0,
            "east border extends the edge line"
        );
    }
}

#[test]
fn border_cliff_meshes_without_nan_and_keeps_its_step() {
    // West region flat 0 with a raised last column; east region
    // flat 10. The shared border samples belong to the east
    // region (height 10), so sampling keeps an exact step between
    // grid columns 62 (h=0) and 63 (h=10).
    let size = 64;
    let west = RegionLoc { x: 0, z: 0 };
    let east = RegionLoc { x: 1, z: 0 };
    let west_region = region_fn(size, west, |gx, _| if gx == 63 { 10.0 } else { 0.0 });
    let east_region = region_fn(size, east, |_, _| 10.0);
    let terrain = terrain_of(size, 1.0, vec![(west, west_region), (east, east_region)]);
    assert_eq!(terrain.height_at_grid(62, 5), Some(0.0));
    assert_eq!(terrain.height_at_grid(63, 5), Some(10.0));
    assert_eq!(terrain.height_at_grid(64, 5), Some(10.0));
    for loc in [west, east] {
        let mesh = mesh_region(&terrain, loc, 0, 1.0).expect("mesh bakes");
        assert_eq!(mesh.positions.len(), 65 * 65 + 4 * 64);
        assert!(mesh.normals.iter().flatten().all(|c| c.is_finite()));
        assert!(mesh.positions.iter().flatten().all(|c| c.is_finite()));
    }
    check_border_continuity(
        &mesh_region(&terrain, west, 0, 1.0).expect("mesh bakes"),
        &mesh_region(&terrain, east, 0, 1.0).expect("mesh bakes"),
        SharedEdge::EastWest,
    )
    .expect("even a cliff is continuous where the samples agree");
}

#[test]
fn sentinel_planted_seam_discontinuity_is_caught() {
    // MUST-FAIL SENTINEL. Mesh the west region against the true
    // east neighbour, then mesh the east region from a mutated
    // terrain whose border column differs: the checker must
    // reject the pair, and must also reject a LOD mismatch.
    let size = 64;
    let west = RegionLoc { x: 0, z: 0 };
    let east = RegionLoc { x: 1, z: 0 };
    let true_terrain = terrain_of(
        size,
        1.0,
        vec![
            (west, region_fn(size, west, plane)),
            (east, region_fn(size, east, plane)),
        ],
    );
    let mutated_terrain = terrain_of(
        size,
        1.0,
        vec![
            (west, region_fn(size, west, plane)),
            (
                east,
                region_fn(size, east, |gx, gz| {
                    plane(gx, gz) + if gx == 64 { 3.0 } else { 0.0 }
                }),
            ),
        ],
    );
    let mesh_west = mesh_region(&true_terrain, west, 0, 1.0).expect("mesh bakes");
    let mesh_east_mutated = mesh_region(&mutated_terrain, east, 0, 1.0).expect("mesh bakes");
    match check_border_continuity(&mesh_west, &mesh_east_mutated, SharedEdge::EastWest) {
        Err(SeamFault::PositionMismatch {
            a_position,
            b_position,
            ..
        }) => {
            assert_eq!(a_position[1], plane(64, a_position[2] as i64));
            assert_eq!(b_position[1], a_position[1] + 3.0);
        }
        other => panic!("planted discontinuity must be caught, got {other:?}"),
    }
    let mesh_east_lod1 = mesh_region(&true_terrain, east, 1, 1.0).expect("mesh bakes");
    assert!(matches!(
        check_border_continuity(&mesh_west, &mesh_east_lod1, SharedEdge::EastWest),
        Err(SeamFault::CountMismatch { .. })
    ));
}

#[test]
fn missing_diagonal_corner_extends_from_each_home_edge() {
    // With regions (0,0) and (1,0) present but (1,1) absent, the
    // shared corner sample (64, 64) has no owner: each mesh
    // extends from its own home edge, giving the two named
    // closed-form values. The skirt covers the step; the seam
    // checker reports the corner honestly rather than hiding it.
    let size = 64;
    let west = RegionLoc { x: 0, z: 0 };
    let east = RegionLoc { x: 1, z: 0 };
    let terrain = terrain_of(
        size,
        1.0,
        vec![
            (west, region_fn(size, west, plane)),
            (east, region_fn(size, east, plane)),
        ],
    );
    let mesh_west = mesh_region(&terrain, west, 0, 1.0).expect("mesh bakes");
    let mesh_east = mesh_region(&terrain, east, 0, 1.0).expect("mesh bakes");
    let side = 65usize;
    // West mesh SE corner: clamped into (0,0) -> sample (63, 63).
    assert_eq!(mesh_west.positions[64 * side + 64][1], plane(63, 63));
    // East mesh SW corner: clamped into (1,0) -> sample (64, 63).
    assert_eq!(mesh_east.positions[64 * side][1], plane(64, 63));
    // The rest of the shared border agrees bitwise; only the
    // corner differs, and the checker says so.
    assert!(matches!(
        check_border_continuity(&mesh_west, &mesh_east, SharedEdge::EastWest),
        Err(SeamFault::PositionMismatch { index: 64, .. })
    ));
}

#[test]
fn out_of_domain_inputs_are_refused() {
    // Region sizes outside the accepted set.
    assert!(matches!(
        Terrain::new(1.0, 2048),
        Err(TerrainError::InvalidRegionSize { given: 2048 })
    ));
    assert!(Region::new(2048, vec![], vec![]).is_err());
    // Spacing outside its bounds, and non-finite spacing.
    assert!(Terrain::new(0.1, 64).is_err());
    assert!(Terrain::new(101.0, 64).is_err());
    assert!(Terrain::new(f32::NAN, 64).is_err());
    // NaN height at construction.
    let mut heights = vec![0.0f32; 64 * 64];
    heights[17] = f32::NAN;
    assert_eq!(
        Region::new(64, heights, vec![0; 64 * 64]).unwrap_err(),
        TerrainError::NonFiniteHeight { index: 17 }
    );
    // Wrong sample count.
    assert!(matches!(
        Region::new(64, vec![0.0; 10], vec![0; 64 * 64]),
        Err(TerrainError::RegionSampleCount {
            expected: 4096,
            given: 10
        })
    ));
    // LOD and skirt bounds.
    let size = 64;
    let loc = RegionLoc { x: 0, z: 0 };
    let terrain = terrain_of(size, 1.0, vec![(loc, region_fn(size, loc, plane))]);
    assert!(matches!(
        mesh_region(&terrain, loc, 5, 1.0),
        Err(TerrainError::InvalidLod { .. })
    ));
    assert!(matches!(
        mesh_region(&terrain, loc, 0, 0.0),
        Err(TerrainError::InvalidSkirtDepth { .. })
    ));
    assert!(matches!(
        mesh_region(&terrain, loc, 0, f32::INFINITY),
        Err(TerrainError::InvalidSkirtDepth { .. })
    ));
    // Duplicate and mismatched regions.
    let mut terrain2 = Terrain::new(1.0, 64).expect("valid terrain");
    terrain2
        .add_region(loc, region_fn(64, loc, plane))
        .expect("fits");
    assert_eq!(
        terrain2
            .add_region(loc, region_fn(64, loc, plane))
            .unwrap_err(),
        TerrainError::DuplicateRegion { loc }
    );
    assert!(matches!(
        terrain2.add_region(
            RegionLoc { x: 5, z: 5 },
            region_fn(128, RegionLoc { x: 5, z: 5 }, plane)
        ),
        Err(TerrainError::RegionSizeMismatch { .. })
    ));
}

#[test]
fn region_count_cap_is_enforced() {
    let size = 64;
    let mut terrain = Terrain::new(1.0, size).expect("valid terrain");
    let mut added = 0usize;
    'outer: for z in 0..64i32 {
        for x in 0..64i32 {
            let loc = RegionLoc { x, z };
            terrain
                .add_region(loc, region_fn(size, loc, |_, _| 0.0))
                .expect("under the cap");
            added += 1;
            if added == torogao_terrain::REGIONS_MAX {
                break 'outer;
            }
        }
    }
    assert_eq!(terrain.region_count(), torogao_terrain::REGIONS_MAX);
    let extra = RegionLoc { x: 100, z: 100 };
    assert_eq!(
        terrain
            .add_region(extra, region_fn(size, extra, |_, _| 0.0))
            .unwrap_err(),
        TerrainError::TooManyRegions {
            max: torogao_terrain::REGIONS_MAX
        }
    );
}

#[test]
fn scatter_instance_cap_is_enforced_without_a_partial_list() {
    // 3x3 regions of 256 at spacing 1: a 768 m square of flat
    // terrain and 4096 candidates per cell would accept far more
    // than INSTANCES_MAX; the call must fail whole.
    let size = 256;
    let mut regions = Vec::new();
    for z in 0..3 {
        for x in 0..3 {
            let loc = RegionLoc { x, z };
            regions.push((loc, region_fn(size, loc, |_, _| 0.0)));
        }
    }
    let terrain = terrain_of(size, 1.0, regions);
    let mut params = scatter_params();
    params.candidates_per_cell = torogao_terrain::CANDIDATES_PER_CELL_MAX;
    params.slope_max_rad = core::f32::consts::FRAC_PI_2;
    assert_eq!(
        scatter(&terrain, &params).unwrap_err(),
        TerrainError::TooManyInstances {
            max: torogao_terrain::INSTANCES_MAX
        }
    );
}

#[test]
fn malformed_text_is_refused_with_named_kinds() {
    let size = 64;
    let a = RegionLoc { x: 0, z: 0 };
    let b = RegionLoc { x: 1, z: 0 };
    let terrain = terrain_of(
        size,
        1.0,
        vec![
            (a, region_fn(size, a, plane)),
            (b, region_fn(size, b, plane)),
        ],
    );
    let document = to_text(&terrain);

    let bad_magic = document.replacen("torogao-terrain/1", "torogao-terrain/9", 1);
    assert!(matches!(
        from_text(&bad_magic),
        Err(TerrainError::Parse {
            kind: ParseErrorKind::BadMagic,
            ..
        })
    ));

    // A heights row with one value missing.
    let mut lines: Vec<&str> = document.lines().collect();
    let heights_row = lines
        .iter()
        .position(|l| *l == "heights")
        .expect("heights marker")
        + 1;
    let short_row = lines[heights_row]
        .rsplit_once(' ')
        .expect("row has spaces")
        .0
        .to_string();
    lines[heights_row] = &short_row;
    let short_doc = lines.join("\n");
    assert!(matches!(
        from_text(&short_doc),
        Err(TerrainError::Parse {
            kind: ParseErrorKind::BadRowWidth,
            ..
        })
    ));

    // A NaN literal in a heights row.
    let nan_doc = document.replacen("0.5", "NaN", 1);
    assert!(from_text(&nan_doc).is_err());

    // Regions out of canonical order: swap the two region blocks.
    let marker = "region 1 0\n";
    let split = document.find(marker).expect("second region block");
    let (head, tail) = document.split_at(split);
    let header_end = head.find("region 0 0\n").expect("first region block");
    let (prefix, first_block) = head.split_at(header_end);
    let unsorted = format!("{prefix}{tail}{first_block}");
    assert!(matches!(
        from_text(&unsorted),
        Err(TerrainError::Parse {
            kind: ParseErrorKind::BadRegionHeader,
            ..
        })
    ));

    // Trailing garbage after the last block.
    let trailing = format!("{document}junk\n");
    assert!(matches!(
        from_text(&trailing),
        Err(TerrainError::Parse {
            kind: ParseErrorKind::TrailingData,
            ..
        })
    ));
}
