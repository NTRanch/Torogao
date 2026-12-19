//! hypnosis-import-dialogue: the S1 dialogue importer.
//!
//! Usage:
//!   hypnosis-import-dialogue --typetrees DIR --out DIR
//!       [--world-data S3_JSON --world-edges FILE] [--cmdu FILE]
//!
//! Writes one frozen dialogue document (JSON) per graph into the
//! output directory, prints the import census, and lists every
//! refused HotCall by name. Exit code is non-zero only when the
//! import itself fails; refusals are data, reported in full.

use std::collections::BTreeSet;
use std::path::PathBuf;

use torogao_dialogue::fnv1a_hex;
use torogao_hypnosis::import::{document_file_name, import_typetrees, world_edges};

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(typetrees) = arg_value(&args, "--typetrees") else {
        eprintln!(
            "usage: hypnosis-import-dialogue --typetrees DIR --out DIR [--world-data F --world-edges F] [--cmdu F]"
        );
        std::process::exit(2);
    };
    let Some(out) = arg_value(&args, "--out") else {
        eprintln!(
            "usage: hypnosis-import-dialogue --typetrees DIR --out DIR [--world-data F --world-edges F] [--cmdu F]"
        );
        std::process::exit(2);
    };
    let report = match import_typetrees(&PathBuf::from(&typetrees)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("import failed: {e}");
            std::process::exit(1);
        }
    };

    let out_dir = PathBuf::from(&out);
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        eprintln!("create {}: {e}", out_dir.display());
        std::process::exit(1);
    }
    let mut names = BTreeSet::new();
    let mut corpus = String::new();
    for doc in &report.documents {
        let file_name = document_file_name(&doc.graph_id);
        assert!(
            names.insert(file_name.clone()),
            "file name collision: {file_name}"
        );
        let json = doc.to_canonical_json();
        corpus.push_str(&json);
        if let Err(e) = std::fs::write(out_dir.join(&file_name), format!("{json}\n")) {
            eprintln!("write {file_name}: {e}");
            std::process::exit(1);
        }
    }

    let total_nodes: usize = report.documents.iter().map(|d| d.nodes.len()).sum();
    let chat_count = report
        .documents
        .iter()
        .filter(|d| d.name.starts_with("Chat"))
        .count();
    println!(
        "graphs frozen: {} (Chat-prefixed: {})",
        report.documents.len(),
        chat_count
    );
    println!(
        "nodes converted: {total_nodes} (node objects in population: {}, orphans not in any graph: {})",
        report.total_node_objects, report.orphan_nodes
    );
    println!("dangling edges skipped: {}", report.dangling_edges);
    println!("corpus hash (fnv1a): {}", fnv1a_hex(corpus.as_bytes()));
    println!("cmdu deltas: {}", report.cmdu_deltas.len());
    println!("refusals: {}", report.refusals.len());
    for r in &report.refusals {
        println!(
            "  REFUSED {} in {} node {} ({})",
            r.hotcall, r.graph_id, r.node_id, r.reason
        );
    }
    for a in &report.anomalies {
        println!("  ANOMALY {a}");
    }

    if let Some(cmdu_path) = arg_value(&args, "--cmdu") {
        let payload = serde_json::json!({
            "schema": "hypnosis-master/s1-cmdu-deltas/1",
            "count": report.cmdu_deltas.len(),
            "deltas": report.cmdu_deltas,
        });
        if let Err(e) = std::fs::write(&cmdu_path, serde_json::to_string_pretty(&payload).unwrap())
        {
            eprintln!("write {cmdu_path}: {e}");
            std::process::exit(1);
        }
        println!("cmdu deltas written: {cmdu_path}");
    }

    if let (Some(world_data), Some(world_edges_path)) = (
        arg_value(&args, "--world-data"),
        arg_value(&args, "--world-edges"),
    ) {
        let text = std::fs::read_to_string(&world_data).expect("read world data");
        let data: serde_json::Value = serde_json::from_str(&text).expect("parse world data");
        let rooms: Vec<(String, String)> = data
            .get("rooms")
            .and_then(serde_json::Value::as_array)
            .map(|rs| {
                rs.iter()
                    .map(|r| {
                        (
                            r.get("ID")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            r.get("NodeChat")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let entrances: Vec<(String, String)> = data
            .get("door_entrances")
            .and_then(serde_json::Value::as_array)
            .map(|rs| {
                rs.iter()
                    .map(|r| {
                        (
                            r.get("ID")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            r.get("NodeDoor")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (edges, reachable, unresolved) = world_edges(&report.documents, &rooms, &entrances);
        // The graphs make MainCity a sink (city exits run through
        // the city-place UI, config-side); the home cluster's own
        // reachability is the graph-side number S3 builds on.
        let home_reachable: Vec<String> = {
            let mut seen = std::collections::BTreeSet::new();
            let mut queue = vec!["RoomHomeFloor1".to_string()];
            while let Some(room) = queue.pop() {
                if seen.insert(room.clone()) {
                    queue.extend(
                        edges
                            .iter()
                            .filter(|e| e.from_room == room)
                            .map(|e| e.to_room.clone()),
                    );
                }
            }
            seen.into_iter().collect()
        };
        let payload = serde_json::json!({
            "schema": "hypnosis-master/s1-world-edges/1",
            "source": "NodeRoom/NodeDoor graph EnterRoom effects + Jump targets in the frozen dialogue documents",
            "room_count": rooms.len(),
            "edge_count": edges.len(),
            "edges": edges,
            "reachable_from_main_city": reachable,
            "reachable_count": reachable.len(),
            "unresolved_entrances": unresolved,
            "reachable_from_home_floor1": home_reachable,
            "note": "Graph-carried edges only. MainCity has no outgoing graph edges: city exits run through the city-place UI (config-side, see the S3 world data adjacency). Three Out entrances name door graphs absent from the population (unresolved_entrances).",
        });
        if let Err(e) = std::fs::write(
            &world_edges_path,
            serde_json::to_string_pretty(&payload).unwrap(),
        ) {
            eprintln!("write {world_edges_path}: {e}");
            std::process::exit(1);
        }
        println!(
            "world edges written: {world_edges_path} ({} edges, {}/{} rooms reachable from MainCity)",
            edges.len(),
            reachable.len(),
            rooms.len()
        );
    }
}
