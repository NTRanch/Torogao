//! The adversarial half of the suite (estate 50/50 discipline):
//! hostile and degenerate inputs must fail as typed errors or
//! degrade exactly as the record specifies — never panic, never
//! hang, never silently produce wrong geometry.

use blosm::math::V3;
use blosm::osm_dispatch::{Dispatch, dispatch};
use blosm::osm_geometry::{
    BuildingRefusal, HeightDefaults, RoofShape, build_building, parse_number, resolve_heights,
};
use blosm::osm_model::TransverseMercator;
use blosm::osm_model::{
    MemberKind, MemberRec, NodeRec, RelationRec, Tags, WayRec, stitch_multipolygon,
};
use blosm::osm_record::parse_xml;
use blosm::osm_select::{Bounds, Store, validate_bounds};
use blosm::pbf::{PbfError, inflate, parse_pbf, unzlib};
use blosm::set_package::{GeometrySink, IndexedMesh, PackageSink, SetPiece};
use blosm::terrain_grid::{Primitive, TerrainError, TileSource, build_terrain};
use blosm::tiles_core::{AreaFrame, BoundingVolume, ContentKind, Obb, TileNode, traverse};

fn tags(pairs: &[(&str, &str)]) -> Tags {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

// --- Readers: malformed input is a typed error ------------------------------

#[test]
fn xml_truncated_mid_tag_errors() {
    let xml = br#"<osm><node id="1" lat="52.5" lon="13.4"#;
    assert!(parse_xml(xml).is_err());
}

#[test]
fn xml_bad_number_errors() {
    let xml = br#"<osm><node id="1" lat="north" lon="13.4"/></osm>"#;
    assert!(parse_xml(xml).is_err());
}

#[test]
fn xml_unknown_member_type_errors() {
    let xml = br#"<osm><relation id="1"><member type="portal" ref="2" role=""/></relation></osm>"#;
    assert!(parse_xml(xml).is_err());
}

#[test]
fn pbf_truncated_blob_errors() {
    // A header length prefix with no header behind it.
    let data = [0u8, 0, 0, 16, 1, 2, 3];
    assert_eq!(parse_pbf(&data), Err(PbfError::Truncated));
}

#[test]
fn pbf_bad_wire_type_errors() {
    // BlobHeader containing a field with wire type 7.
    let mut header = vec![(9u8 << 3) | 7];
    header.extend_from_slice(&[0, 0]);
    let mut file = Vec::new();
    file.extend_from_slice(&(header.len() as u32).to_be_bytes());
    file.extend(header);
    assert!(parse_pbf(&file).is_err());
}

#[test]
fn zlib_bad_header_errors() {
    // CMF low nibble 0 is not the deflate method (8).
    assert_eq!(unzlib(&[0x00, 0x00, 1, 2, 3]), Err(PbfError::BadZlib));
    // A valid zlib header over a truncated deflate body.
    assert_eq!(unzlib(&[0x78, 0x9c]), Err(PbfError::BadDeflate));
}

#[test]
fn deflate_back_reference_beyond_output_errors() {
    // Fixed-Huffman block: literal 'A', then a length/distance pair
    // pointing before the start of the output.
    // Bits (LSB-first): BFINAL=1, BTYPE=01 (fixed), literal 'A' is
    // fixed code 0b10010001 (8 bits, code 0x91 -> value 65+48=113? )
    // Constructed by hand below via a tiny bit writer.
    let mut bits: Vec<bool> = Vec::new();
    let mut push = |value: u32, count: u32| {
        for i in 0..count {
            bits.push(((value >> i) & 1) == 1);
        }
    };
    push(1, 1); // BFINAL
    push(1, 2); // BTYPE fixed (01 read LSB-first as bits 1,0)
    // Fixed literal code for 'A' (65): literals 0-143 have 8-bit
    // codes 0x30..0xBF; 'A' => 0x30 + 65 = 0x91, sent MSB-first.
    let code: u32 = 0x30 + 65;
    for i in (0..8).rev() {
        bits.push(((code >> i) & 1) == 1);
    }
    // Length symbol 257 (code 0000001, 7 bits for 256-279 range):
    // symbols 256..279 have 7-bit codes 0000000..0010111; 257 => 1.
    let code: u32 = 1;
    for i in (0..7).rev() {
        bits.push(((code >> i) & 1) == 1);
    }
    // Distance symbol 29 (invalid-ish) — use distance symbol 1
    // with only 1 byte of history and length 3: distance base for
    // symbol 1 is 2 > output length 1 => must error.
    let code: u32 = 1; // distance codes are 5-bit fixed
    for i in (0..5).rev() {
        bits.push(((code >> i) & 1) == 1);
    }
    let mut bytes = vec![0u8; bits.len().div_ceil(8)];
    for (i, bit) in bits.iter().enumerate() {
        if *bit {
            bytes[i / 8] |= 1 << (i % 8);
        }
    }
    assert_eq!(inflate(&bytes), Err(PbfError::BadDeflate));
}

// --- Model: degenerate ways and relations -----------------------------------

#[test]
fn way_with_too_few_refs_is_invalid() {
    let way = WayRec {
        id: 1,
        refs: vec![1],
        tags: Tags::new(),
    };
    assert!(!way.validate(|_| true).valid);
    let way = WayRec {
        id: 2,
        refs: vec![],
        tags: Tags::new(),
    };
    assert!(!way.validate(|_| true).valid);
}

#[test]
fn stitching_skips_missing_and_invalid_members_silently() {
    let nodes: Vec<NodeRec> = (1..=4)
        .map(|id| NodeRec {
            id,
            lat: 0.0,
            lon: 0.0,
            tags: Tags::new(),
        })
        .collect();
    let ways = [WayRec {
        id: 10,
        refs: vec![1, 2, 3, 4, 1],
        tags: Tags::new(),
    }];
    let relation = RelationRec {
        id: 100,
        members: vec![
            MemberRec {
                kind: MemberKind::Way,
                ref_id: 999, // missing
                role: "outer".to_string(),
            },
            MemberRec {
                kind: MemberKind::Way,
                ref_id: 10,
                role: "outer".to_string(),
            },
            MemberRec {
                kind: MemberKind::Relation, // ignored by stitching
                ref_id: 55,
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
    assert!(result.is_valid());
    assert_eq!(result.outer_rings[0].nodes, vec![1, 2, 3, 4]);
}

// --- Selection: hostile bounds and stores -----------------------------------

#[test]
fn bounds_south_above_north_rejected() {
    let bad = Bounds {
        west: 0.0,
        south: 2.0,
        east: 1.0,
        north: 1.0,
    };
    assert!(validate_bounds(&bad).is_err());
}

#[test]
fn non_merge_store_later_file_replaces() {
    let mut store = Store::new(false);
    let mk = |value: &str| {
        vec![blosm::osm_record::Record::Way(WayRec {
            id: 7,
            refs: vec![],
            tags: tags(&[("a", value)]),
        })]
    };
    store.add_file(&mk("1"), Some(100)).unwrap();
    store.add_file(&mk("2"), Some(50)).unwrap(); // older, but not merge mode
    assert_eq!(store.way(7).unwrap().tags["a"], "2");
}

// --- Dispatch: invalidation and ordering traps -------------------------------

#[test]
fn tunnel_yes_invalidates_highway() {
    let d = dispatch(&tags(&[("highway", "motorway"), ("tunnel", "yes")]), false);
    assert_eq!(d, Dispatch::Invalidated);
    // Without tunnel, the same way routes.
    let d = dispatch(&tags(&[("highway", "motorway")]), false);
    assert!(matches!(d, Dispatch::Routed { .. }));
}

#[test]
fn building_key_beats_building_part() {
    // Both keys present: the building condition is registered first.
    let d = dispatch(
        &tags(&[("building", "yes"), ("building:part", "yes")]),
        false,
    );
    match d {
        Dispatch::Routed { layer, .. } => assert_eq!(layer, "buildings"),
        other => panic!("expected buildings routing, got {other:?}"),
    }
}

#[test]
fn unmatched_element_is_stored_not_rendered() {
    let d = dispatch(&tags(&[("name", "Nowhere")]), false);
    assert_eq!(d, Dispatch::Unmatched);
}

// --- Buildings: the refusal paths ---------------------------------------------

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
fn negative_wall_height_refused() {
    let result = resolve_heights(
        &tags(&[("height", "5"), ("min_height", "9")]),
        RoofShape::Flat,
        &defaults(),
    );
    assert_eq!(result, Err(BuildingRefusal::NegativeWallHeight));
}

#[test]
fn unknown_roof_shape_refused_by_name() {
    let result = build_building(
        &square(),
        &tags(&[("height", "10"), ("roof:shape", "wigwam")]),
        false,
        &defaults(),
    );
    assert!(matches!(result, Err(BuildingRefusal::UnknownRoofShape(_))));
}

#[test]
fn ungenerated_roof_shape_refused_by_name() {
    // Gabled resolves heights but its generator is residual (b):
    // the refusal names the shape, it does not silently flatten.
    let result = build_building(
        &square(),
        &tags(&[("height", "10"), ("roof:shape", "gabled")]),
        false,
        &defaults(),
    );
    assert!(matches!(result, Err(BuildingRefusal::UnknownRoofShape(_))));
}

#[test]
fn missing_levels_default_refused() {
    let result = resolve_heights(&tags(&[]), RoofShape::Flat, &defaults());
    assert_eq!(result, Err(BuildingRefusal::MissingDefault("levels")));
}

#[test]
fn parse_number_edges() {
    assert_eq!(parse_number("12.5 m"), Some(12.5));
    assert_eq!(parse_number(" 7 "), Some(7.0));
    assert_eq!(parse_number("abc"), None);
    assert_eq!(parse_number(""), None);
}

// --- Terrain: contract violations ----------------------------------------------

struct EmptySource;

impl TileSource for EmptySource {
    fn tile_size(&self) -> usize {
        4
    }

    fn tile_posts(&self, _sw_lat: i32, _sw_lon: i32) -> Option<Vec<i16>> {
        None
    }
}

struct WrongShapeSource;

impl TileSource for WrongShapeSource {
    fn tile_size(&self) -> usize {
        4
    }

    fn tile_posts(&self, _sw_lat: i32, _sw_lon: i32) -> Option<Vec<i16>> {
        Some(vec![0i16; 10])
    }
}

#[test]
fn terrain_missing_tile_aborts_naming_it() {
    let projection = TransverseMercator::new(31.5, 6.5);
    let result = build_terrain(
        &EmptySource,
        (6.0, 31.0, 7.0, 32.0),
        &projection,
        4,
        Primitive::Quad,
    );
    assert_eq!(
        result,
        Err(TerrainError::MissingTile("N31E006".to_string()))
    );
}

#[test]
fn terrain_bad_decimation_refused() {
    let projection = TransverseMercator::new(31.5, 6.5);
    let result = build_terrain(
        &WrongShapeSource,
        (6.0, 31.0, 7.0, 32.0),
        &projection,
        3, // does not divide size 4
        Primitive::Quad,
    );
    assert!(matches!(result, Err(TerrainError::BadDecimation { .. })));
}

#[test]
fn terrain_bad_tile_shape_refused() {
    let projection = TransverseMercator::new(31.5, 6.5);
    let result = build_terrain(
        &WrongShapeSource,
        (6.0, 31.0, 7.0, 32.0),
        &projection,
        4,
        Primitive::Quad,
    );
    assert!(matches!(result, Err(TerrainError::BadTileShape { .. })));
}

// --- Tiles: failure collection and the heights trap -----------------------------

#[test]
fn traversal_collects_fetch_failures_as_warnings() {
    let frame = AreaFrame::from_extent(0.0, 0.0, 1.0, 1.0);
    let overlapping = BoundingVolume::Box(Obb {
        centre: blosm::tiles_core::ecef(0.5, 0.5, 0.0),
        axes: [
            V3::new(1.0, 0.0, 0.0),
            V3::new(0.0, 1.0, 0.0),
            V3::new(0.0, 0.0, 1.0),
        ],
        half: [1000.0, 1000.0, 1000.0],
    });
    let tree = TileNode {
        bounding_volume: overlapping,
        geometric_error: 500.0,
        content: None,
        transform: None,
        children: vec![TileNode {
            bounding_volume: overlapping,
            geometric_error: 30.0,
            content: Some(ContentKind::Glb),
            transform: None,
            children: vec![],
            content_unavailable: true, // the fetch fails
        }],
        content_unavailable: false,
    };
    let result = traverse(&tree, &frame, 2);
    assert!(result.fetched.is_empty());
    assert_eq!(result.warnings.len(), 1);
}

#[test]
fn traversal_ignores_other_content_kinds() {
    let frame = AreaFrame::from_extent(0.0, 0.0, 1.0, 1.0);
    let overlapping = BoundingVolume::Box(Obb {
        centre: blosm::tiles_core::ecef(0.5, 0.5, 0.0),
        axes: [
            V3::new(1.0, 0.0, 0.0),
            V3::new(0.0, 1.0, 0.0),
            V3::new(0.0, 0.0, 1.0),
        ],
        half: [1000.0, 1000.0, 1000.0],
    });
    let tree = TileNode {
        bounding_volume: overlapping,
        geometric_error: 10.0,
        content: Some(ContentKind::Other),
        transform: None,
        children: vec![],
        content_unavailable: false,
    };
    let result = traverse(&tree, &frame, 2);
    assert!(result.fetched.is_empty());
}

// --- Blender adapter: hostile geometry ------------------------------------------

#[test]
fn blender_fill_refuses_bowtie_ring() {
    // A self-intersecting (bowtie) outer ring with a hole: the fill
    // must refuse, not hang or emit garbage.
    let mesh = IndexedMesh {
        positions: vec![
            [0.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [4.0, 4.0, 0.0],
            [6.0, 4.0, 0.0],
            [6.0, 6.0, 0.0],
            [4.0, 6.0, 0.0],
        ],
        faces: vec![vec![0, 1, 2, 3], vec![4, 5, 6, 7]],
        edges: vec![],
    };
    let piece = SetPiece {
        name: "water/bad".to_string(),
        layer: "water".to_string(),
        mesh,
        anchors: vec![blosm::set_package::AnchorPoint {
            name: "origin".to_string(),
            position: [0.0, 0.0, 0.0],
        }],
        tags: Tags::new(),
        height_offset: 0.0,
    };
    assert!(blosm::blender::piece_to_object(&piece).is_err());
}

// --- Sinks: the duplicate-name contract ------------------------------------------

#[test]
fn package_sink_refuses_duplicate_piece_names() {
    let piece = SetPiece {
        name: "terrain".to_string(),
        layer: "terrain".to_string(),
        mesh: IndexedMesh::default(),
        anchors: vec![],
        tags: Tags::new(),
        height_offset: 0.0,
    };
    let mut sink = PackageSink::new("env");
    assert!(sink.emit_piece(piece.clone()).is_ok());
    assert!(sink.emit_piece(piece).is_err());
}

// --- Second adversarial block: boundary cases named in the record ------------

#[test]
fn pbf_unknown_blob_type_errors() {
    // A well-formed frame whose blob type is neither OSMHeader nor
    // OSMData must refuse, not skip.
    let mut header = Vec::new();
    // BlobHeader: type (1, bytes) = "Nope", datasize (3, varint) = 0.
    header.push(0x0a);
    header.push(4);
    header.extend_from_slice(b"Nope");
    header.push(0x18);
    header.push(0);
    let mut file = Vec::new();
    file.extend_from_slice(&(header.len() as u32).to_be_bytes());
    file.extend(header);
    assert_eq!(parse_pbf(&file), Err(PbfError::BadBlobHeader));
}

#[test]
fn pbf_string_index_out_of_range_errors() {
    // PrimitiveBlock whose way references string index 9 in a
    // 1-entry string table.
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
    fn field_bytes(field: u32, data: &[u8]) -> Vec<u8> {
        let mut out = varint(((field as u64) << 3) | 2);
        out.extend(varint(data.len() as u64));
        out.extend_from_slice(data);
        out
    }
    fn field_varint(field: u32, value: u64) -> Vec<u8> {
        let mut out = varint((field as u64) << 3);
        out.extend(varint(value));
        out
    }
    let string_table = field_bytes(1, b"");
    let mut way = field_varint(1, 5);
    way.extend(field_bytes(2, &varint(9))); // keys = [9]
    way.extend(field_bytes(3, &varint(9))); // vals = [9]
    let group = field_bytes(3, &way);
    let mut block = field_bytes(1, &string_table);
    block.extend(field_bytes(2, &group));
    // Frame it as an OSMData blob (raw).
    let mut blob = field_varint(1, block.len() as u64);
    blob.extend(field_bytes(2, &block));
    let mut header = field_bytes(1, b"OSMData");
    header.extend(field_varint(3, blob.len() as u64));
    let mut file = Vec::new();
    file.extend_from_slice(&(header.len() as u32).to_be_bytes());
    file.extend(header);
    file.extend(blob);
    assert!(matches!(
        parse_pbf(&file),
        Err(PbfError::StringIndexOutOfRange(9))
    ));
}

#[test]
fn deflate_stored_block_length_mismatch_errors() {
    // BFINAL=1, BTYPE=00 (stored), then LEN=5, NLEN wrong.
    let mut data = vec![0b001u8]; // BFINAL=1, BTYPE bits 0,0 (LSB-first)
    data.extend_from_slice(&5u16.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes()); // NLEN != !LEN
    data.extend_from_slice(b"hello");
    assert_eq!(inflate(&data), Err(PbfError::BadDeflate));
}

#[test]
fn selection_way_with_missing_node_is_not_selected() {
    use blosm::osm_record::Record;
    let mut store = Store::new(false);
    let records = vec![
        Record::Node(NodeRec {
            id: 1,
            lat: 0.5,
            lon: 0.5,
            tags: Tags::new(),
        }),
        Record::Way(WayRec {
            id: 10,
            refs: vec![1, 999], // node 999 absent
            tags: Tags::new(),
        }),
    ];
    store.add_file(&records, None).unwrap();
    let selection = store
        .select(&Bounds {
            west: 0.0,
            south: 0.0,
            east: 1.0,
            north: 1.0,
        })
        .unwrap();
    assert!(!selection.selected_ways.contains(&10));
}

#[test]
fn tunnel_without_highway_or_railway_routes_normally() {
    // tunnel=yes only invalidates highway/railway elements (§4.6).
    let d = dispatch(&tags(&[("tunnel", "yes"), ("natural", "water")]), false);
    assert!(matches!(d, Dispatch::Routed { .. }));
}

#[test]
fn terrain_second_missing_tile_is_named() {
    // Extent spanning tiles E006 (present) and E007 (absent): the
    // abort names the absent tile.
    struct OnlyWest;
    impl TileSource for OnlyWest {
        fn tile_size(&self) -> usize {
            4
        }
        fn tile_posts(&self, _sw_lat: i32, sw_lon: i32) -> Option<Vec<i16>> {
            if sw_lon == 6 {
                Some(vec![10i16; 25])
            } else {
                None
            }
        }
    }
    let projection = TransverseMercator::new(31.5, 7.0);
    let result = build_terrain(
        &OnlyWest,
        (6.0, 31.0, 8.0, 32.0),
        &projection,
        2,
        Primitive::Quad,
    );
    assert_eq!(
        result,
        Err(TerrainError::MissingTile("N31E007".to_string()))
    );
}

#[test]
fn xml_delete_element_with_children_is_skipped() {
    let xml =
        br#"<osm><way id="5" action="delete"><nd ref="1"/><tag k="highway" v="x"/></way></osm>"#;
    let records = parse_xml(xml).unwrap();
    assert!(records.is_empty());
}
