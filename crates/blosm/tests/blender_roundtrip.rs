//! Round-trip fixtures (Owner steering 2): estate model →
//! Blender-shaped output → re-import → equality on the geometry
//! facts of record: vertex sets, surface areas, piece names,
//! layers, tags, and anchors. Where the adapter converts (the
//! multipolygon fill), equality is on the *facts* — vertex set and
//! filled area — not on the triangulation, which is the adapter's
//! own choice.

use blosm::blender::{export_scene, import_scene};
use blosm::osm_model::Tags;
use blosm::set_package::{AnchorPoint, EnvSetPackage, IndexedMesh, SetPiece};

fn tags(pairs: &[(&str, &str)]) -> Tags {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn sorted_positions(mesh: &IndexedMesh) -> Vec<[i64; 3]> {
    let mut out: Vec<[i64; 3]> = mesh
        .positions
        .iter()
        .map(|p| {
            [
                (p[0] * 1e6).round() as i64,
                (p[1] * 1e6).round() as i64,
                (p[2] * 1e6).round() as i64,
            ]
        })
        .collect();
    out.sort();
    out
}

fn roundtrip(piece: SetPiece) -> SetPiece {
    let package = EnvSetPackage {
        env_id: "rt".to_string(),
        pieces: vec![piece],
    };
    let scene = export_scene(&package).unwrap();
    let back = import_scene(&scene, "rt");
    assert_eq!(back.pieces.len(), 1);
    back.pieces.into_iter().next().unwrap()
}

fn assert_facts_equal(before: &SetPiece, after: &SetPiece) {
    assert_eq!(before.name, after.name);
    assert_eq!(before.layer, after.layer);
    assert_eq!(before.tags, after.tags);
    assert_eq!(
        sorted_positions(&before.mesh),
        sorted_positions(&after.mesh)
    );
    let area_before = before.mesh.surface_area();
    let area_after = after.mesh.surface_area();
    assert!(
        (area_before - area_after).abs() < 1e-6,
        "area {area_before} vs {area_after}"
    );
    assert_eq!(
        before.origin().unwrap().position,
        after.origin().unwrap().position
    );
}

#[test]
fn rt1_building_solid() {
    // H-1's building: 10x10 footprint, height 10, flat roof.
    let piece = SetPiece {
        name: "building/1".to_string(),
        layer: "buildings".to_string(),
        mesh: IndexedMesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 10.0, 0.0],
                [0.0, 10.0, 0.0],
                [0.0, 0.0, 10.0],
                [10.0, 0.0, 10.0],
                [10.0, 10.0, 10.0],
                [0.0, 10.0, 10.0],
            ],
            faces: vec![
                vec![0, 1, 5, 4],
                vec![1, 2, 6, 5],
                vec![2, 3, 7, 6],
                vec![3, 0, 4, 7],
                vec![4, 5, 6, 7],
            ],
            edges: vec![],
        },
        anchors: vec![AnchorPoint {
            name: "origin".to_string(),
            position: [5.0, 5.0, 0.0],
        }],
        tags: tags(&[("building", "yes"), ("height", "10")]),
        height_offset: 0.0,
    };
    let back = roundtrip(piece.clone());
    assert_facts_equal(&piece, &back);
    // Non-coplanar faces pass through the adapter unchanged.
    assert_eq!(piece.mesh.faces, back.mesh.faces);
}

#[test]
fn rt2_multipolygon_with_hole_fill() {
    // Outer 20x20, hole 4x4: filled area must be 400 - 16 = 384.
    let piece = SetPiece {
        name: "water/7".to_string(),
        layer: "water".to_string(),
        mesh: IndexedMesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [20.0, 0.0, 0.0],
                [20.0, 20.0, 0.0],
                [0.0, 20.0, 0.0],
                [8.0, 8.0, 0.0],
                [12.0, 8.0, 0.0],
                [12.0, 12.0, 0.0],
                [8.0, 12.0, 0.0],
            ],
            faces: vec![vec![0, 1, 2, 3], vec![4, 5, 6, 7]],
            edges: vec![],
        },
        anchors: vec![AnchorPoint {
            name: "origin".to_string(),
            position: [0.0, 0.0, 0.0],
        }],
        tags: tags(&[("natural", "water")]),
        height_offset: 0.0,
    };
    let scene = export_scene(&EnvSetPackage {
        env_id: "rt".to_string(),
        pieces: vec![piece.clone()],
    })
    .unwrap();
    let object = &scene.objects[0];
    // The adapter triangulated: every face is a triangle, and the
    // filled area is the ring-set area.
    assert!(object.mesh.faces.iter().all(|f| f.len() == 3));
    let filled = IndexedMesh {
        positions: object.mesh.verts.clone(),
        faces: object.mesh.faces.clone(),
        edges: vec![],
    };
    assert!(
        (filled.surface_area() - 384.0).abs() < 1e-6,
        "filled area {}",
        filled.surface_area()
    );
    let back = import_scene(&scene, "rt")
        .pieces
        .into_iter()
        .next()
        .unwrap();
    // Equality on the facts for a ring set: identity fields, the
    // vertex set, and the filled area (the source mesh's loops are
    // a ring set, not faces, so its naive loop-area sum is not the
    // filled area and is not compared).
    assert_eq!(piece.name, back.name);
    assert_eq!(piece.layer, back.layer);
    assert_eq!(piece.tags, back.tags);
    assert_eq!(sorted_positions(&piece.mesh), sorted_positions(&back.mesh));
    assert!((back.mesh.surface_area() - 384.0).abs() < 1e-6);
    assert_eq!(
        piece.origin().unwrap().position,
        back.origin().unwrap().position
    );
}

#[test]
fn rt3_linestring_edges() {
    let piece = SetPiece {
        name: "road:residential/9".to_string(),
        layer: "road:residential".to_string(),
        mesh: IndexedMesh {
            positions: vec![[0.0, 0.0, 0.0], [5.0, 1.0, 0.0], [9.0, 1.0, 0.0]],
            faces: vec![],
            edges: vec![[0, 1], [1, 2]],
        },
        anchors: vec![AnchorPoint {
            name: "origin".to_string(),
            position: [0.0, 0.0, 0.0],
        }],
        tags: tags(&[("highway", "residential")]),
        height_offset: 0.0,
    };
    let back = roundtrip(piece.clone());
    assert_facts_equal(&piece, &back);
    assert_eq!(piece.mesh.edges, back.mesh.edges);
}

#[test]
fn rt4_terrain_grid() {
    // A non-flat 3x3 grid: faces pass through unchanged.
    let mut positions = Vec::new();
    for row in 0..3 {
        for col in 0..3 {
            positions.push([col as f64 * 10.0, row as f64 * 10.0, (col + row) as f64]);
        }
    }
    let piece = SetPiece {
        name: "terrain".to_string(),
        layer: "terrain".to_string(),
        mesh: IndexedMesh {
            positions,
            faces: vec![
                vec![0, 1, 4, 3],
                vec![1, 2, 5, 4],
                vec![3, 4, 7, 6],
                vec![4, 5, 8, 7],
            ],
            edges: vec![],
        },
        anchors: vec![AnchorPoint {
            name: "origin".to_string(),
            position: [0.0, 0.0, 0.0],
        }],
        tags: Tags::new(),
        height_offset: -3.0,
    };
    let back = roundtrip(piece.clone());
    assert_facts_equal(&piece, &back);
    assert_eq!(piece.mesh.faces, back.mesh.faces);
}

#[test]
fn rt5_single_ring_polygon_ngon_preserved() {
    // A single-ring polygon is handed to BMesh as one ngon loop
    // (§4.7), and comes back as the same loop.
    let piece = SetPiece {
        name: "forest/3".to_string(),
        layer: "forest".to_string(),
        mesh: IndexedMesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [6.0, 0.0, 0.0],
                [6.0, 6.0, 0.0],
                [3.0, 9.0, 0.0],
                [0.0, 6.0, 0.0],
            ],
            faces: vec![vec![0, 1, 2, 3, 4]],
            edges: vec![],
        },
        anchors: vec![AnchorPoint {
            name: "origin".to_string(),
            position: [0.0, 0.0, 0.0],
        }],
        tags: tags(&[("natural", "wood")]),
        height_offset: 0.0,
    };
    let back = roundtrip(piece.clone());
    assert_facts_equal(&piece, &back);
    assert_eq!(piece.mesh.faces, back.mesh.faces);
}

#[test]
fn rt_scene_structure_of_record() {
    // Collections group by layer; one material per layer id; tags
    // ride as custom properties (§4.7).
    let piece = SetPiece {
        name: "building/1".to_string(),
        layer: "buildings".to_string(),
        mesh: IndexedMesh {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            faces: vec![vec![0, 1, 2]],
            edges: vec![],
        },
        anchors: vec![AnchorPoint {
            name: "origin".to_string(),
            position: [0.0, 0.0, 0.0],
        }],
        tags: tags(&[("building", "yes")]),
        height_offset: 0.0,
    };
    let scene = export_scene(&EnvSetPackage {
        env_id: "rt".to_string(),
        pieces: vec![piece],
    })
    .unwrap();
    assert_eq!(scene.collections, vec!["buildings"]);
    assert_eq!(scene.materials, vec!["buildings"]);
    assert_eq!(scene.objects[0].custom_properties["building"], "yes");
    assert_eq!(scene.objects[0].material.as_deref(), Some("buildings"));
}
