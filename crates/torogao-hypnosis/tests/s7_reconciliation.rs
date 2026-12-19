//! S7 integration reconciliation: the S5 dialogue text table
//! (`data/dialogue/dialogue.tsv`) against the S1 frozen dialogue
//! graphs (`data/dialogue/*.json`, torogao-dialogue/1 documents).
//!
//! Keying of record: a frozen node's identity is
//! `<graph_id>:<PathID>` and its text key is
//! `dlg/<graph_id>/<PathID>`, where `graph_id` is the source graph
//! name disambiguated with `#<bundle prefix>` when the source
//! carries the same graph name in more than one bundle
//! (torogao-dialogue document format). The S5 table originally
//! keyed its `graph` column by the undisambiguated source name;
//! the integration lane re-keyed the 113 cells of the 28 split
//! graphs to the full `graph_id` (the suffix is the first eight
//! hex chars of the cell's own `node_file` bundle hash). This test
//! asserts the resulting mapping is a bijection in both
//! directions: every dialogue.tsv cell resolves to a text-bearing
//! frozen node, and every text-bearing frozen node has its cell.

use std::collections::BTreeSet;
use std::path::PathBuf;

use torogao_dialogue::{DialogueDocument, NodeKind};
use torogao_hypnosis::core::data::DialogueTable;

const DIALOGUE_TSV: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/data/dialogue/dialogue.tsv"
));

fn dialogue_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/dialogue")
}

/// Every text-bearing (Say) frozen node, as (graph_id, PathID).
fn frozen_text_nodes() -> BTreeSet<(String, String)> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dialogue_dir())
        .expect("dialogue data dir reads")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 256, "frozen graph population of record");
    let mut nodes = BTreeSet::new();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("frozen graph reads");
        let doc = DialogueDocument::from_canonical_json(&text).expect("frozen graph parses");
        for node in &doc.nodes {
            let NodeKind::Say { text_key, .. } = &node.kind else {
                continue;
            };
            let (graph_id, path_id) = node
                .id
                .split_once(':')
                .expect("node id is <graph_id>:<PathID>");
            assert_eq!(graph_id, doc.graph_id, "node id carries its graph id");
            assert_eq!(
                text_key,
                &format!("dlg/{graph_id}/{path_id}"),
                "text key is dlg/<graph_id>/<PathID>"
            );
            assert!(
                nodes.insert((graph_id.to_string(), path_id.to_string())),
                "duplicate frozen text node {graph_id}:{path_id}"
            );
        }
    }
    nodes
}

#[test]
fn dialogue_tsv_keys_resolve_bijectively_to_frozen_text_nodes() {
    let frozen = frozen_text_nodes();
    assert_eq!(frozen.len(), 731, "text-bearing frozen nodes of record");

    let table = DialogueTable::from_tsv(DIALOGUE_TSV).expect("dialogue.tsv parses");
    assert_eq!(table.len(), 731, "dialogue cells of record");
    let mut cells = BTreeSet::new();
    for cell in table.cells() {
        let key = (cell.graph.clone(), cell.node_pathid.to_string());
        assert!(
            cells.insert(key),
            "duplicate dialogue cell {}:{}",
            cell.graph,
            cell.node_pathid
        );
        // The cell's node file names the same PathID, and for a
        // split graph the graph id's bundle suffix is that file's
        // bundle-hash prefix.
        assert!(
            cell.node_file
                .ends_with(&format!("{}.json", cell.node_pathid)),
            "node_file {} does not name PathID {}",
            cell.node_file,
            cell.node_pathid
        );
        if let Some((_, suffix)) = cell.graph.split_once('#') {
            assert_eq!(
                suffix,
                &cell.node_file[..8],
                "split graph {} suffix is its node_file bundle prefix",
                cell.graph
            );
        }
    }

    let forward: Vec<_> = cells.difference(&frozen).collect();
    assert!(
        forward.is_empty(),
        "dialogue cells with no frozen text node: {forward:?}"
    );
    let reverse: Vec<_> = frozen.difference(&cells).collect();
    assert!(
        reverse.is_empty(),
        "frozen text nodes with no dialogue cell: {reverse:?}"
    );
    assert_eq!(cells, frozen, "cell keys and frozen text nodes coincide");
}
