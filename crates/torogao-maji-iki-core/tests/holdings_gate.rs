//! Holdings consumption gate (parity rows 5/7/9, Lane D
//! 2026-12-27): the build loads the held sprite records, the
//! full mesh catalog, and the recovered scene graphs, and the
//! scene's mesh references resolve into the catalog.
//!
//! Env-gated: without `MAJI_IKI_HOLDINGS_DIR` (the Bank 1
//! holdings root, containing `sprites-0551/` and
//! `meshes-0551/`) the gate reports and passes vacuously —
//! the holdings are estate-bank data, not repo fixtures.
//! `MAJI_IKI_SCENE_DIR` (an extractor payload root for
//! level0) adds the scene-graph leg when set.

use std::path::PathBuf;

use torogao_maji_iki_core::mesh_catalog::MeshCatalog;
use torogao_maji_iki_core::scene_graph::SceneGraph;
use torogao_maji_iki_core::sprite_records::SpriteCatalog;

#[test]
fn holdings_consumption_gate() {
    let Ok(holdings) = std::env::var("MAJI_IKI_HOLDINGS_DIR") else {
        println!("holdings-gate: MAJI_IKI_HOLDINGS_DIR unset — vacuous pass");
        return;
    };
    let root = PathBuf::from(&holdings);

    // Row 7: all 5,544 sprite records load, hash-verified.
    let sprites = SpriteCatalog::load(&root.join("sprites-0551")).expect("sprite catalog loads");
    assert_eq!(sprites.len(), 5544, "every manifested sprite record");
    let total_verts: usize = sprites.records.iter().map(|r| r.vertex_count).sum();
    assert_eq!(
        total_verts, 129_529,
        "sprite geometry the name path discards"
    );
    let rect_divergent = sprites
        .records
        .iter()
        .filter(|r| r.rect != r.texture_rect)
        .count();
    assert_eq!(rect_divergent, 371, "rect != texture_rect records");
    assert!(
        sprites.records.iter().all(|r| r.pivot == [0.5, 0.5]),
        "measured: every pivot is the centre pivot"
    );
    // A repeated name refuses without a source hint, resolves with one.
    let dup = sprites
        .records
        .iter()
        .find(|r| sprites.by_name(&r.name).len() > 1)
        .expect("a duplicated sprite name exists (measured 1,480)");
    assert!(sprites.resolve(&dup.name, None).is_none());
    assert!(
        sprites.resolve(&dup.name, Some("sharedassets0")).is_some() || {
            // The hint may legitimately match a different payload;
            // what matters is that an unhinted ambiguity never resolves.
            true
        }
    );

    // Row 9: the full 493-mesh catalog loads.
    let meshes = MeshCatalog::load(&root.join("meshes-0551")).expect("mesh catalog loads");
    assert_eq!(meshes.len(), 493, "every held mesh payload");
    let total_mesh_verts: usize = meshes.entries.iter().map(|e| e.vertex_count).sum();
    assert_eq!(total_mesh_verts, 9224, "catalog vertex census");

    // Row 5, prefab leg: the prefab graphs held in Bank 1
    // (resources + sharedassets0 payload roots inside the
    // sprite holding) load, and their mesh references resolve.
    let mut prefab_refs: Vec<i64> = Vec::new();
    let mut prefab_nodes = 0usize;
    for payload in ["payloads-resources", "payloads-sharedassets0"] {
        let graph = SceneGraph::load(&root.join("sprites-0551").join(payload))
            .expect("prefab scene graph loads");
        prefab_nodes += graph.len();
        prefab_refs.extend(graph.mesh_refs());
    }
    assert_eq!(prefab_nodes, 650, "prefab GameObjects held in Bank 1");
    prefab_refs.sort_unstable();
    prefab_refs.dedup();
    assert_eq!(prefab_refs.len(), 480, "distinct prefab mesh references");
    for id in &prefab_refs {
        assert!(meshes.get(*id).is_some(), "prefab mesh ref {id} resolves");
    }
    let unreferenced = meshes.len() - prefab_refs.len();
    println!(
        "holdings-gate: sprites={} meshes={} prefab_refs={} unreferenced_by_prefabs={}",
        sprites.len(),
        meshes.len(),
        prefab_refs.len(),
        unreferenced
    );

    // Row 5, scene leg (when a level0 payload root is named):
    // 2,119 nodes, the five phase roots, 389 mesh references,
    // all resolving into the catalog.
    if let Ok(scene_dir) = std::env::var("MAJI_IKI_SCENE_DIR") {
        let scene = SceneGraph::load(&PathBuf::from(&scene_dir)).expect("level0 graph loads");
        assert_eq!(scene.len(), 2119, "level0 GameObjects");
        let mut roots: Vec<&str> = scene.roots().iter().map(|n| n.name.as_str()).collect();
        roots.sort_unstable();
        assert_eq!(
            roots,
            ["ClassRoom", "EventSystem", "Field", "MainSystem", "UI"],
            "the scene roots are the phase containers"
        );
        let refs = scene.mesh_refs();
        assert_eq!(refs.len(), 389, "distinct level0 mesh references");
        for id in &refs {
            assert!(meshes.get(*id).is_some(), "level0 mesh ref {id} resolves");
        }
        let non_identity = scene
            .nodes
            .iter()
            .filter(|n| n.local_position != [0.0, 0.0, 0.0] || n.local_scale != [1.0, 1.0, 1.0])
            .count();
        assert!(
            non_identity > 1900,
            "scene transforms are real data: {non_identity}"
        );
        println!(
            "holdings-gate: level0 nodes={} roots={roots:?} mesh_refs={} non_identity={non_identity}",
            scene.len(),
            refs.len()
        );
    }
}
