//! Parity fixtures from BLOSM-READ §7.3 — the port is judged
//! against these. Expected values are derived from the Python
//! logic as read, stated in the read or computed by hand from its
//! rules; the port does not grade its own homework.

use std::collections::BTreeMap;

use blosm::hash::sha256_hex;
use blosm::math::{Mat4, V3};
use blosm::osm_dispatch::{Dispatch, ManagerKind, dispatch};
use blosm::osm_geometry::{
    HeightDefaults, RoofShape, build_building, resolve_heights, resolve_roof_shape,
};
use blosm::osm_model::{
    MemberKind, MemberRec, NodeRec, RelationRec, Tags, TransverseMercator, WayRec,
    stitch_multipolygon,
};
use blosm::osm_record::{Record, ordered_snapshots, parse_pbf_stream, parse_xml};
use blosm::osm_select::{Bounds, Store, validate_bounds};
use blosm::pipeline::{ImportOptions, build_package};
use blosm::terrain_grid::{Primitive, TileSource, build_terrain, hgt_file_name, hgt_intervals};
use blosm::tiles_core::{
    AreaFrame, BoundingVolume, ContentKind, Obb, TileNode, bbox_intersects_bbox_parity,
    bbox_intersects_bbox_sat, ecef, traverse,
};

fn tags(pairs: &[(&str, &str)]) -> Tags {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn node(id: i64, lat: f64, lon: f64) -> NodeRec {
    NodeRec {
        id,
        lat,
        lon,
        tags: Tags::new(),
    }
}

fn rel_close(actual: f64, expected: f64, tol: f64) -> bool {
    (actual - expected).abs() <= tol * expected.abs().max(1.0)
}

// ---------------------------------------------------------------------------
// P-1: projection (§4.3)
// ---------------------------------------------------------------------------

#[test]
fn p1_projection() {
    let proj = TransverseMercator::new(52.52, 13.405);
    let (x, y) = proj.project(52.53, 13.405);
    assert!(rel_close(x, 0.0, 1e-6), "x={x}");
    assert!(rel_close(y, 1113.1949079326664, 1e-6), "y={y}");
    let (x, y) = proj.project(52.52, 13.415);
    assert!(rel_close(x, 677.3618008320572, 1e-6), "x={x}");
    assert!(rel_close(y, 0.04690844269863659, 1e-6), "y={y}");
    let proj = TransverseMercator::new(0.0, 0.0);
    let (x, y) = proj.project(0.001, 0.001);
    assert!(rel_close(x, 111.31949078185097, 1e-6), "x={x}");
    assert!(rel_close(y, 111.3194908102285, 1e-6), "y={y}");
}

// ---------------------------------------------------------------------------
// V-1..V-5: way validity (§4.2)
// ---------------------------------------------------------------------------

#[test]
fn v_way_validity() {
    let present = |id: i64| (1..=4).contains(&id);
    // V-1: refs [1,2,3,4,1] => closed, n = 4.
    let way = WayRec {
        id: 1,
        refs: vec![1, 2, 3, 4, 1],
        tags: Tags::new(),
    };
    let v = way.validate(present);
    assert!(v.valid && v.closed && v.n == 4, "{v:?}");
    // V-2: refs [1,1] => invalid.
    let way = WayRec {
        id: 2,
        refs: vec![1, 1],
        tags: Tags::new(),
    };
    assert!(!way.validate(present).valid);
    // V-3: refs [1,2,1] => invalid (closed, total 3).
    let way = WayRec {
        id: 3,
        refs: vec![1, 2, 1],
        tags: Tags::new(),
    };
    assert!(!way.validate(present).valid);
    // V-4: refs [1,2,3] with node 3 absent => invalid.
    let way = WayRec {
        id: 4,
        refs: vec![1, 2, 3],
        tags: Tags::new(),
    };
    assert!(!way.validate(|id| id != 3).valid);
    // V-5: refs [1,2] both present => valid open, n = 2.
    let way = WayRec {
        id: 5,
        refs: vec![1, 2],
        tags: Tags::new(),
    };
    let v = way.validate(present);
    assert!(v.valid && !v.closed && v.n == 2, "{v:?}");
}

// ---------------------------------------------------------------------------
// S-1..S-4: multipolygon stitching (§4.5)
// ---------------------------------------------------------------------------

fn stitch_fixture() -> (Vec<WayRec>, Vec<NodeRec>) {
    let nodes: Vec<NodeRec> = (1..=9).map(|id| node(id, 0.0, 0.0)).collect();
    let ways = vec![
        WayRec {
            id: 10,
            refs: vec![1, 2, 3, 4],
            tags: Tags::new(),
        },
        WayRec {
            id: 11,
            refs: vec![4, 5, 6, 1],
            tags: Tags::new(),
        },
        WayRec {
            id: 12,
            refs: vec![7, 8, 9, 7],
            tags: Tags::new(),
        },
    ];
    (ways, nodes)
}

#[test]
fn s1_stitching_two_open_ways_plus_inner() {
    let (ways, nodes) = stitch_fixture();
    let relation = RelationRec {
        id: 100,
        members: vec![
            MemberRec {
                kind: MemberKind::Way,
                ref_id: 10,
                role: "outer".to_string(),
            },
            MemberRec {
                kind: MemberKind::Way,
                ref_id: 11,
                role: "outer".to_string(),
            },
            MemberRec {
                kind: MemberKind::Way,
                ref_id: 12,
                role: "inner".to_string(),
            },
        ],
        tags: tags(&[("type", "multipolygon")]),
    };
    let result = stitch_multipolygon(
        &relation,
        |id| ways.iter().find(|w| w.id == id).cloned(),
        |id| nodes.iter().any(|n| n.id == id),
    );
    assert!(result.is_valid(), "{result:?}");
    assert_eq!(result.outer_rings.len(), 1);
    // Hand-computed from §4.5: chain [1,2,3,4] closed by [4,5,6,1].
    assert_eq!(result.outer_rings[0].nodes, vec![1, 2, 3, 4, 5, 6, 1]);
    assert_eq!(result.inner_rings.len(), 1);
    assert_eq!(result.inner_rings[0].nodes, vec![7, 8, 9]);
    assert_eq!(result.geometry_kind(), "multipolygon");
    assert!(result.has_inner());
}

#[test]
fn s2_no_outer_is_invalid() {
    let (ways, nodes) = stitch_fixture();
    let relation = RelationRec {
        id: 100,
        members: vec![MemberRec {
            kind: MemberKind::Way,
            ref_id: 12,
            role: "inner".to_string(),
        }],
        tags: tags(&[("type", "multipolygon")]),
    };
    let result = stitch_multipolygon(
        &relation,
        |id| ways.iter().find(|w| w.id == id).cloned(),
        |id| nodes.iter().any(|n| n.id == id),
    );
    assert!(result.no_outer);
    assert!(!result.is_valid());
}

#[test]
fn s3_open_chain_degrades_for_water_only() {
    // Nodes and ways: an open outer chain plus one closed ring.
    let mut records = Vec::new();
    for (id, lat, lon) in [
        (1, 0.0, 0.0),
        (2, 0.0, 1.0),
        (3, 1.0, 1.0),
        (4, 5.0, 5.0),
        (5, 5.0, 6.0),
        (6, 6.0, 6.0),
    ] {
        records.push(Record::Node(node(id, lat, lon)));
    }
    records.push(Record::Way(WayRec {
        id: 10,
        refs: vec![1, 2, 3],
        tags: Tags::new(),
    }));
    records.push(Record::Way(WayRec {
        id: 11,
        refs: vec![4, 5, 6, 4],
        tags: Tags::new(),
    }));
    let members = vec![
        MemberRec {
            kind: MemberKind::Way,
            ref_id: 10,
            role: "outer".to_string(),
        },
        MemberRec {
            kind: MemberKind::Way,
            ref_id: 11,
            role: "outer".to_string(),
        },
    ];
    // Water: degrades — a linestring piece for the open chain and a
    // polygon piece for the closed ring.
    let mut water_records = records.clone();
    water_records.push(Record::Relation(RelationRec {
        id: 100,
        members: members.clone(),
        tags: tags(&[("type", "multipolygon"), ("natural", "water")]),
    }));
    let outcome = build_package(&water_records, &ImportOptions::default()).unwrap();
    let names: Vec<&str> = outcome
        .package
        .pieces
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert!(
        names.iter().any(|n| n.contains("chain0")),
        "expected a degraded linestring piece, got {names:?}"
    );
    assert!(
        names.contains(&"water/100"),
        "expected the closed ring as a polygon piece, got {names:?}"
    );
    // Building manager: invalid, no pieces.
    let mut building_records = records;
    building_records.push(Record::Relation(RelationRec {
        id: 100,
        members,
        tags: tags(&[("type", "multipolygon"), ("building", "yes")]),
    }));
    let outcome = build_package(&building_records, &ImportOptions::default()).unwrap();
    assert!(
        outcome.package.pieces.is_empty(),
        "building manager must not emit pieces for a broken ring: {:?}",
        outcome
            .package
            .pieces
            .iter()
            .map(|p| &p.name)
            .collect::<Vec<_>>()
    );
}

#[test]
fn s4_close_attempt_too_small_stays_open() {
    let nodes: Vec<NodeRec> = vec![node(1, 0.0, 0.0), node(2, 0.0, 1.0)];
    let ways = [
        WayRec {
            id: 10,
            refs: vec![1, 2],
            tags: Tags::new(),
        },
        WayRec {
            id: 11,
            refs: vec![2, 1],
            tags: Tags::new(),
        },
    ];
    let relation = RelationRec {
        id: 100,
        members: vec![
            MemberRec {
                kind: MemberKind::Way,
                ref_id: 10,
                role: "outer".to_string(),
            },
            MemberRec {
                kind: MemberKind::Way,
                ref_id: 11,
                role: "outer".to_string(),
            },
        ],
        tags: tags(&[("type", "multipolygon")]),
    };
    let result = stitch_multipolygon(
        &relation,
        |id| ways.iter().find(|w| w.id == id).cloned(),
        |id| nodes.iter().any(|n| n.id == id),
    );
    // n_first (2) + n_closing (2) = 4, not > 4: the chain stays open.
    assert!(!result.is_valid());
    assert_eq!(result.open_chains, vec![vec![1, 2]]);
}

// ---------------------------------------------------------------------------
// B-1..B-5: selection (§4.4)
// ---------------------------------------------------------------------------

fn bounds() -> Bounds {
    Bounds {
        west: 0.0,
        south: 0.0,
        east: 1.0,
        north: 1.0,
    }
}

#[test]
fn b1_filled_way_enclosing_sw_corner_is_selected() {
    let mut store = Store::new(false);
    let records = vec![
        Record::Node(node(1, -1.0, -1.0)),
        Record::Node(node(2, -1.0, 2.0)),
        Record::Node(node(3, 2.0, 2.0)),
        Record::Node(node(4, 2.0, -1.0)),
        Record::Way(WayRec {
            id: 10,
            refs: vec![1, 2, 3, 4, 1],
            tags: tags(&[("building", "yes")]),
        }),
    ];
    store.add_file(&records, None).unwrap();
    let selection = store.select(&bounds()).unwrap();
    assert!(selection.selected_ways.contains(&10));
}

#[test]
fn b2_segment_crossing_selects_wholly_outside_does_not() {
    let mut store = Store::new(false);
    let records = vec![
        Record::Node(node(1, 0.5, -1.0)),
        Record::Node(node(2, 0.5, 2.0)),
        Record::Node(node(3, 2.0, -2.0)),
        Record::Node(node(4, 2.0, -1.0)),
        Record::Way(WayRec {
            id: 10,
            refs: vec![1, 2],
            tags: Tags::new(),
        }),
        Record::Way(WayRec {
            id: 11,
            refs: vec![3, 4],
            tags: Tags::new(),
        }),
    ];
    store.add_file(&records, None).unwrap();
    let selection = store.select(&bounds()).unwrap();
    assert!(selection.selected_ways.contains(&10));
    assert!(!selection.selected_ways.contains(&11));
}

#[test]
fn b3_relation_marks_all_member_geometry_needed() {
    let mut store = Store::new(false);
    let records = vec![
        Record::Node(node(1, 0.5, -1.0)),
        Record::Node(node(2, 0.5, 2.0)),
        Record::Node(node(3, 5.0, 5.0)),
        Record::Node(node(4, 5.0, 6.0)),
        Record::Way(WayRec {
            id: 10,
            refs: vec![1, 2],
            tags: Tags::new(),
        }),
        Record::Way(WayRec {
            id: 11,
            refs: vec![3, 4],
            tags: Tags::new(),
        }),
        Record::Relation(RelationRec {
            id: 100,
            members: vec![
                MemberRec {
                    kind: MemberKind::Way,
                    ref_id: 10,
                    role: "outer".to_string(),
                },
                MemberRec {
                    kind: MemberKind::Way,
                    ref_id: 11,
                    role: "outer".to_string(),
                },
            ],
            tags: tags(&[("type", "multipolygon")]),
        }),
    ];
    store.add_file(&records, None).unwrap();
    let selection = store.select(&bounds()).unwrap();
    assert!(selection.selected_relations.contains(&100));
    assert!(
        selection.needed_ways.contains(&11),
        "out-of-bounds member way is needed"
    );
    assert!(selection.needed_nodes.contains(&3));
    assert!(selection.needed_nodes.contains(&4));
}

#[test]
fn b4_merge_mode_newer_wins_equal_timestamps_error() {
    let mut store = Store::new(true);
    let mk = |value: &str| {
        vec![Record::Way(WayRec {
            id: 7,
            refs: vec![],
            tags: tags(&[("a", value)]),
        })]
    };
    store.add_file(&mk("1"), Some(100)).unwrap();
    store.add_file(&mk("2"), Some(200)).unwrap();
    assert_eq!(store.way(7).unwrap().tags["a"], "2");
    let err = store.add_file(&mk("3"), Some(200));
    assert!(
        err.is_err(),
        "equal timestamps with different content must error"
    );
}

#[test]
fn b5_inverted_bounds_rejected() {
    let bad = Bounds {
        west: 2.0,
        south: 0.0,
        east: 1.0,
        north: 1.0,
    };
    assert!(validate_bounds(&bad).is_err());
}

// ---------------------------------------------------------------------------
// H-1..H-7: buildings (§4.8)
// ---------------------------------------------------------------------------

fn square() -> Vec<(f64, f64)> {
    vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
}

fn defaults() -> HeightDefaults {
    HeightDefaults {
        level_height: 3.0,
        levels: None,
    }
}

#[test]
fn h1_height_tag_flat_roof() {
    let solid = build_building(
        &square(),
        &tags(&[("height", "10"), ("roof:shape", "flat")]),
        false,
        &defaults(),
    )
    .unwrap();
    assert_eq!(solid.heights.z1, 0.0);
    assert_eq!(solid.heights.roof_height, 0.0);
    assert_eq!(solid.heights.wall_height, 10.0);
    assert_eq!(solid.heights.z2, 10.0);
    assert_eq!(solid.footprint.len(), 4);
}

#[test]
fn h2_levels_derived_height() {
    let heights = resolve_heights(
        &tags(&[("building:levels", "2")]),
        RoofShape::Flat,
        &defaults(),
    )
    .unwrap();
    assert_eq!(heights.z2, 7.5); // 3.0 * (2 - 1 + 1.5)
}

#[test]
fn h3_zero_height_dropped() {
    let result = build_building(&square(), &tags(&[("height", "0")]), false, &defaults());
    assert!(result.is_err());
}

#[test]
fn h4_min_height() {
    let heights = resolve_heights(
        &tags(&[
            ("min_height", "2"),
            ("height", "10"),
            ("roof:shape", "flat"),
        ]),
        RoofShape::Flat,
        &defaults(),
    )
    .unwrap();
    assert_eq!(heights.z1, 2.0);
    assert_eq!(heights.wall_height, 8.0);
}

#[test]
fn h5_roof_levels() {
    let heights = resolve_heights(
        &tags(&[("roof:levels", "1"), ("height", "12")]),
        RoofShape::Flat,
        &defaults(),
    )
    .unwrap();
    assert_eq!(heights.roof_height, 3.0);
    assert_eq!(heights.wall_height, 9.0);
}

#[test]
fn h6_collinear_vertex_removed() {
    let ring = vec![
        (0.0, 0.0),
        (5.0, 0.0),
        (10.0, 0.0),
        (10.0, 10.0),
        (0.0, 10.0),
    ];
    let solid = build_building(&ring, &tags(&[("height", "10")]), false, &defaults()).unwrap();
    assert_eq!(solid.footprint.len(), 4);
    assert!(!solid.footprint.contains(&(5.0, 0.0)));
}

#[test]
fn h7_multipolygon_with_hole_forces_flat_roof() {
    let shape = resolve_roof_shape(&tags(&[("roof:shape", "gabled")]), true);
    assert_eq!(shape, Some(RoofShape::Flat));
}

// ---------------------------------------------------------------------------
// T-1..T-4: terrain (§5)
// ---------------------------------------------------------------------------

#[test]
fn t1_intervals_and_tile_name() {
    assert_eq!(hgt_intervals(31.2, 32.7), vec![(31.2, 32.0), (32.0, 32.7)]);
    assert_eq!(hgt_file_name(31.2, 6.8), "N31E006");
}

/// A ramp source: post value = global sample column + 10 * row from
/// south, continuous across the seam between tiles 6 and 7.
struct RampSource;

impl TileSource for RampSource {
    fn tile_size(&self) -> usize {
        4
    }

    fn tile_posts(&self, _sw_lat: i32, sw_lon: i32) -> Option<Vec<i16>> {
        let mut posts = Vec::with_capacity(25);
        for stored_row in 0..5 {
            let row_from_south = 4 - stored_row;
            for col in 0..5 {
                let value = (sw_lon - 6) * 4 + col + row_from_south * 10;
                posts.push(value as i16);
            }
        }
        Some(posts)
    }
}

#[test]
fn t2_seam_vertices_shared_and_formula_count() {
    let projection = TransverseMercator::new(31.5, 7.0);
    let grid = build_terrain(
        &RampSource,
        (6.0, 31.0, 8.0, 32.0),
        &projection,
        2,
        Primitive::Quad,
    )
    .unwrap();
    // cols = 1 + (2 + 2), rows = 1 + 2: the §5.2 formula.
    assert_eq!((grid.cols, grid.rows), (5, 3));
    assert_eq!(grid.vertices.len(), 15);
    // The seam column is grid col 2; its north-edge vertex (row 0)
    // is the ramp post at global column 4, row-from-south 4: 44.
    // A duplicated seam would double-count vertices and break the
    // formula count above; the value must be the single shared post.
    assert_eq!(grid.vertices[2].z, 44.0);
    assert_eq!(grid.height_offset, 0.0);
}

struct FlatSource {
    posts: Vec<i16>,
}

impl TileSource for FlatSource {
    fn tile_size(&self) -> usize {
        4
    }

    fn tile_posts(&self, _sw_lat: i32, _sw_lon: i32) -> Option<Vec<i16>> {
        Some(self.posts.clone())
    }
}

#[test]
fn t3_void_clamps_and_normalisation() {
    // All posts 50 except one void at sample (col 0, row-from-south
    // 0) = stored row 4, col 0.
    let mut posts = vec![50i16; 25];
    posts[4 * 5] = -32768;
    let source = FlatSource { posts };
    let projection = TransverseMercator::new(31.5, 6.5);
    let grid = build_terrain(
        &source,
        (6.0, 31.0, 7.0, 32.0),
        &projection,
        4,
        Primitive::Quad,
    )
    .unwrap();
    assert_eq!((grid.cols, grid.rows), (2, 2));
    // The void vertex (grid col 0, south row 0 = grid row 1) is 0
    // after clamping; normalisation then keeps the grid minimum at
    // exactly 0.
    assert_eq!(grid.vertices[2].z, 0.0);
    let min_z = grid
        .vertices
        .iter()
        .map(|v| v.z)
        .fold(f64::INFINITY, f64::min);
    assert_eq!(min_z, 0.0);
    // Without the void: minimum 50 normalises to 0 with offset -50.
    let source = FlatSource {
        posts: vec![50i16; 25],
    };
    let grid = build_terrain(
        &source,
        (6.0, 31.0, 7.0, 32.0),
        &projection,
        4,
        Primitive::Quad,
    )
    .unwrap();
    assert_eq!(grid.height_offset, -50.0);
    assert_eq!(grid.vertices[0].z, 0.0);
}

#[test]
fn t4_triangle_fixed_diagonal() {
    let source = FlatSource {
        posts: vec![10i16; 25],
    };
    let projection = TransverseMercator::new(31.5, 6.5);
    let grid = build_terrain(
        &source,
        (6.0, 31.0, 7.0, 32.0),
        &projection,
        4,
        Primitive::Triangle,
    )
    .unwrap();
    assert_eq!(grid.faces, vec![vec![0, 1, 2], vec![1, 3, 2]]);
}

// ---------------------------------------------------------------------------
// G-1..G-5: 3D tiles (§6)
// ---------------------------------------------------------------------------

#[test]
fn g1_ecef_cardinal_points() {
    let p = ecef(0.0, 0.0, 0.0);
    assert_eq!(p, V3::new(6378137.0, 0.0, 0.0));
    let p = ecef(90.0, 45.0, 0.0);
    assert!(p.x.abs() < 1e-6 && p.y.abs() < 1e-6, "{p:?}");
    assert!((p.z - 6_356_752.314_245_179).abs() < 1e-6, "{p:?}");
}

fn g2_tree(child_c_content: ContentKind) -> TileNode {
    let overlapping_box = BoundingVolume::Box(Obb {
        centre: ecef(0.5, 0.5, 0.0),
        axes: [
            V3::new(1.0, 0.0, 0.0),
            V3::new(0.0, 1.0, 0.0),
            V3::new(0.0, 0.0, 1.0),
        ],
        half: [1000.0, 1000.0, 1000.0],
    });
    TileNode {
        bounding_volume: overlapping_box,
        geometric_error: 500.0,
        content: None,
        transform: None,
        children: vec![
            TileNode {
                bounding_volume: overlapping_box,
                geometric_error: 30.0,
                content: Some(ContentKind::Glb),
                transform: None,
                children: vec![],
                content_unavailable: false,
            },
            TileNode {
                bounding_volume: BoundingVolume::Region {
                    west: 10.0,
                    south: 10.0,
                    east: 11.0,
                    north: 11.0,
                    min_height: 0.0,
                    max_height: 100.0,
                },
                geometric_error: 30.0,
                content: Some(ContentKind::Glb),
                transform: None,
                children: vec![],
                content_unavailable: false,
            },
            TileNode {
                bounding_volume: overlapping_box,
                geometric_error: 500.0,
                content: Some(child_c_content),
                transform: None,
                children: vec![],
                content_unavailable: false,
            },
        ],
        content_unavailable: false,
    }
}

#[test]
fn g2_traversal_lod_rule() {
    let frame = AreaFrame::from_extent(0.0, 0.0, 1.0, 1.0);
    // lod2 threshold is 60 m.
    let result = traverse(&g2_tree(ContentKind::Glb), &frame, 2);
    assert_eq!(result.fetched, vec![(vec![0], ContentKind::Glb)]);
    // Variant: child C with .json content => the json is fetched.
    let result = traverse(&g2_tree(ContentKind::Json), &frame, 2);
    assert_eq!(
        result.fetched,
        vec![(vec![0], ContentKind::Glb), (vec![2], ContentKind::Json)]
    );
}

#[test]
fn g3_transform_accumulation_column_major() {
    let frame = AreaFrame::from_extent(0.0, 0.0, 1.0, 1.0);
    let mut tree = g2_tree(ContentKind::Glb);
    tree.transform = Some(Mat4::translation(V3::new(10.0, 0.0, 0.0)));
    tree.children[0].transform = Some(Mat4::translation(V3::new(0.0, 5.0, 0.0)));
    let result = traverse(&tree, &frame, 2);
    assert_eq!(result.transforms.len(), 1);
    let world = result.transforms[0];
    // Accumulated in §6.4's order: parent * local.
    assert_eq!(world.translation_part(), V3::new(10.0, 5.0, 0.0));
}

#[test]
fn g4_region_ignores_heights() {
    let frame = AreaFrame::from_extent(0.0, 0.0, 1.0, 1.0);
    // Disjoint lon/lat, heights overlapping the frame band: pruned
    // (the test is 2D only, §6.3).
    let region = BoundingVolume::Region {
        west: 5.0,
        south: 5.0,
        east: 6.0,
        north: 6.0,
        min_height: 0.0,
        max_height: 100.0,
    };
    assert!(!frame.overlaps(&region));
    // Overlapping lon/lat, heights far outside the band: still
    // overlaps — heights are ignored entirely.
    let region = BoundingVolume::Region {
        west: 0.5,
        south: 0.5,
        east: 1.5,
        north: 1.5,
        min_height: 100_000.0,
        max_height: 200_000.0,
    };
    assert!(frame.overlaps(&region));
}

#[test]
fn g4_box_parity_and_sat_agree_on_plain_overlap() {
    // The parity test and the SAT test agree on an ordinary
    // vertex-free edge-crossing overlap (see the adversarial suite
    // and the record for the G-4 box discussion).
    let a = Obb {
        centre: V3::ZERO,
        axes: [
            V3::new(1.0, 0.0, 0.0),
            V3::new(0.0, 1.0, 0.0),
            V3::new(0.0, 0.0, 1.0),
        ],
        half: [2.0, 0.25, 0.25],
    };
    let b = Obb {
        centre: V3::ZERO,
        axes: [
            V3::new(0.0, 1.0, 0.0),
            V3::new(1.0, 0.0, 0.0),
            V3::new(0.0, 0.0, 1.0),
        ],
        half: [2.0, 0.25, 0.25],
    };
    assert!(bbox_intersects_bbox_parity(&a, &b));
    assert!(bbox_intersects_bbox_sat(&a, &b));
    let far = Obb {
        centre: V3::new(100.0, 0.0, 0.0),
        ..b
    };
    assert!(!bbox_intersects_bbox_parity(&a, &far));
    assert!(!bbox_intersects_bbox_sat(&a, &far));
}

#[test]
fn g5_rtc_translation() {
    let t = blosm::tiles_place::rtc_translation(V3::new(10.0, 20.0, 30.0), V3::new(1.0, 2.0, 3.0));
    assert_eq!(t, V3::new(9.0, 18.0, 27.0));
}

// ---------------------------------------------------------------------------
// Readers + ordering (§4.1), hashes
// ---------------------------------------------------------------------------

#[test]
fn xml_reader_stream() {
    let xml = br#"<?xml version="1.0"?>
<osm version="0.6">
  <bounds minlat="52.5" minlon="13.4" maxlat="52.6" maxlon="13.5"/>
  <node id="1" lat="52.52" lon="13.405"/>
  <node id="2" lat="52.53" lon="13.405"><tag k="name" v="A &amp; B"/></node>
  <way id="10"><nd ref="1"/><nd ref="2"/><tag k="highway" v="residential"/></way>
  <relation id="100"><member type="way" ref="10" role="outer"/><tag k="type" v="multipolygon"/></relation>
  <node id="3" lat="0" lon="0" action="delete"/>
</osm>"#;
    let records = parse_xml(xml).unwrap();
    assert_eq!(records.len(), 5, "{records:?}"); // delete skipped
    match &records[0] {
        Record::Bounds { min_lat, .. } => assert_eq!(*min_lat, 52.5),
        other => panic!("expected bounds, got {other:?}"),
    }
    match &records[2] {
        Record::Node(n) => assert_eq!(n.tags["name"], "A & B"),
        other => panic!("expected node, got {other:?}"),
    }
    match &records[4] {
        Record::Relation(r) => {
            assert_eq!(r.relation_type(), Some("multipolygon"));
            assert_eq!(r.members[0].ref_id, 10);
        }
        other => panic!("expected relation, got {other:?}"),
    }
}

#[test]
fn snapshot_ordering() {
    let files = vec![
        ("a".to_string(), None),
        ("b".to_string(), Some(100)),
        ("c".to_string(), Some(300)),
        ("d".to_string(), Some(200)),
    ];
    // Undated first, then newest first (§4.1).
    assert_eq!(ordered_snapshots(&files), vec!["a", "c", "d", "b"]);
}

#[test]
fn sha256_known_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

/// A minimal hand-encoded PBF: header (bbox + timestamp) and one
/// primitive block (string table, two dense nodes, one way).
#[test]
fn pbf_reader_stream() {
    fn varint(mut value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let mut byte = (value & 0x7f) as u8;
            value >>= 7;
            if value != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if value == 0 {
                break;
            }
        }
        out
    }
    fn zigzag(value: i64) -> u64 {
        ((value << 1) ^ (value >> 63)) as u64
    }
    fn field_varint(field: u32, value: u64) -> Vec<u8> {
        let mut out = varint((field as u64) << 3);
        out.extend(varint(value));
        out
    }
    fn field_bytes(field: u32, data: &[u8]) -> Vec<u8> {
        let mut out = varint(((field as u64) << 3) | 2);
        out.extend(varint(data.len() as u64));
        out.extend_from_slice(data);
        out
    }
    fn blob_frame(blob_type: &str, blob: &[u8]) -> Vec<u8> {
        // Blob: raw_size (1, varint), raw (2, bytes) — uncompressed.
        let mut blob_msg = field_varint(1, blob.len() as u64);
        blob_msg.extend(field_bytes(2, blob));
        // BlobHeader: type (1, bytes), datasize (3, varint).
        let mut header = field_bytes(1, blob_type.as_bytes());
        header.extend(field_varint(3, blob_msg.len() as u64));
        let mut out = Vec::new();
        out.extend_from_slice(&(header.len() as u32).to_be_bytes());
        out.extend(header);
        out.extend(blob_msg);
        out
    }

    // HeaderBlock: bbox (1), required feature (4), timestamp (32).
    let mut bbox = field_varint(1, zigzag(13_400_000_000));
    bbox.extend(field_varint(2, zigzag(13_500_000_000)));
    bbox.extend(field_varint(3, zigzag(52_600_000_000)));
    bbox.extend(field_varint(4, zigzag(52_500_000_000)));
    let mut header_block = field_bytes(1, &bbox);
    header_block.extend(field_bytes(4, b"OsmSchema-V0.6"));
    header_block.extend(field_bytes(4, b"DenseNodes"));
    header_block.extend(field_varint(32, 1_700_000_000));

    // PrimitiveBlock: stringtable (1), group (2), granularity (17).
    let mut string_table = field_bytes(1, b"");
    string_table.extend(field_bytes(1, b"highway"));
    string_table.extend(field_bytes(1, b"residential"));
    // DenseNodes: ids (1, packed sint), lat (8), lon (9).
    let mut dense = Vec::new();
    let mut ids = Vec::new();
    ids.extend(varint(zigzag(1)));
    ids.extend(varint(zigzag(1))); // delta +1 => id 2
    dense.extend(field_bytes(1, &ids));
    let mut lats = Vec::new();
    lats.extend(varint(zigzag(525_200_000))); // granularity 100: 52.52 deg
    lats.extend(varint(zigzag(100_000))); // +0.001 deg
    dense.extend(field_bytes(8, &lats));
    let mut lons = Vec::new();
    lons.extend(varint(zigzag(134_050_000))); // 13.405 deg
    lons.extend(varint(zigzag(0)));
    dense.extend(field_bytes(9, &lons));
    // Way: id (1), keys (2), vals (3), refs (8, packed sint delta).
    let mut way = field_varint(1, 10);
    way.extend(field_bytes(2, &varint(1)));
    way.extend(field_bytes(3, &varint(2)));
    let mut refs = Vec::new();
    refs.extend(varint(zigzag(1)));
    refs.extend(varint(zigzag(1)));
    way.extend(field_bytes(8, &refs));
    // PrimitiveGroup: dense (2), way (3).
    let mut group = field_bytes(2, &dense);
    group.extend(field_bytes(3, &way));
    let mut block = field_bytes(1, &string_table);
    block.extend(field_bytes(2, &group));
    block.extend(field_varint(17, 100));

    let mut file = blob_frame("OSMHeader", &header_block);
    file.extend(blob_frame("OSMData", &block));

    let (records, timestamp) = parse_pbf_stream(&file).unwrap();
    assert_eq!(timestamp.map(|t| t.0), Some(1_700_000_000));
    assert_eq!(records.len(), 4, "{records:?}");
    match &records[1] {
        Record::Node(n) => {
            assert_eq!(n.id, 1);
            assert!((n.lat - 52.52).abs() < 1e-9, "{}", n.lat);
            assert!((n.lon - 13.405).abs() < 1e-9, "{}", n.lon);
        }
        other => panic!("expected node, got {other:?}"),
    }
    match &records[3] {
        Record::Way(w) => {
            assert_eq!(w.refs, vec![1, 2]);
            assert_eq!(w.tags["highway"], "residential");
        }
        other => panic!("expected way, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Dispatch order (§4.6)
// ---------------------------------------------------------------------------

#[test]
fn dispatch_order_of_record() {
    // Building relations before building ways before building:part.
    let d = dispatch(&tags(&[("type", "building"), ("building", "yes")]), true);
    assert_eq!(
        d,
        Dispatch::Routed {
            layer: "buildings".to_string(),
            manager: ManagerKind::Building
        }
    );
    let d = dispatch(&tags(&[("building:part", "yes")]), false);
    assert_eq!(
        d,
        Dispatch::Routed {
            layer: "building_parts".to_string(),
            manager: ManagerKind::BuildingPart
        }
    );
    // Water accepts broken rings.
    let d = dispatch(&tags(&[("natural", "water")]), false);
    assert_eq!(
        d,
        Dispatch::Routed {
            layer: "water".to_string(),
            manager: ManagerKind::Polygon {
                accept_broken: true
            }
        }
    );
    // Highways route to a layer named by value.
    let d = dispatch(&tags(&[("highway", "residential")]), false);
    assert_eq!(
        d,
        Dispatch::Routed {
            layer: "road:residential".to_string(),
            manager: ManagerKind::Linestring
        }
    );
    // The BTreeMap import is used by `tags`.
    let _: BTreeMap<String, String> = tags(&[]);
}
