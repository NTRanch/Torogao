//! S1 gate test for the Hypnosis Master dialogue import.
//!
//! Gate (BUILD-PLAN §S1): all Chat graphs import and freeze; the
//! vocabulary covers the censused HotCalls with every refusal
//! named; frozen graphs traverse byte-identically across twin
//! runs; ChatStudent1 keeps its Talk/Train option set; the
//! ChatHouseWife Evt1/Evt2/Evt3 options survive import.
//!
//! Runs against the extraction seat's typetree population when it
//! is present (the build machine); skips cleanly elsewhere.

use std::path::PathBuf;

use torogao_dialogue::{DenyAll, NodeKind, fnv1a_hex, trace_canonical_json, traverse};
use torogao_hypnosis::import::import_typetrees;

fn typetrees_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var("HYP_TYPETREES").unwrap_or_else(|_| {
        format!(
            "{}/.local/share/pax/hypnosis-master-extract-20261219/extract/typetrees",
            std::env::var("HOME").unwrap_or_default()
        )
    }));
    dir.is_dir().then_some(dir)
}

#[test]
fn s1_gate_full_import() {
    let Some(dir) = typetrees_dir() else {
        eprintln!("typetree population not present; S1 import gate skipped");
        return;
    };
    let first = import_typetrees(&dir).expect("first import");
    let second = import_typetrees(&dir).expect("second import");

    // Census: 256 graph containers in the population (130 of them
    // Chat-prefixed documents; the plan's ~140 Chat estimate was a
    // partial sweep — the artefact governs).
    assert_eq!(first.documents.len(), 256);
    let chat = first
        .documents
        .iter()
        .filter(|d| d.name.starts_with("Chat"))
        .count();
    assert_eq!(chat, 130);
    assert_eq!(first.total_node_objects, 3327);
    assert_eq!(first.orphan_nodes, 0);
    assert_eq!(first.dangling_edges, 0);
    assert!(
        first.anomalies.is_empty(),
        "anomalies: {:?}",
        first.anomalies
    );

    // Exactly one refusal, named: FunSetEndContinuData.
    assert_eq!(first.refusals.len(), 1);
    assert_eq!(first.refusals[0].hotcall, "FunSetEndContinuData");
    assert_eq!(first.refusals[0].graph_id, "TaskEndGameCG");

    // CMDu delta population: 4 FunAddCMDu + 20 FunAddChuiMiandJingDu.
    assert_eq!(first.cmdu_deltas.len(), 24);
    assert!(first.cmdu_deltas.iter().all(|d| d.delta == 10));

    // Twin run: the frozen corpus is byte-identical.
    let corpus_hash = |docs: &[torogao_dialogue::DialogueDocument]| {
        let mut corpus = String::new();
        for doc in docs {
            corpus.push_str(&doc.to_canonical_json());
        }
        fnv1a_hex(corpus.as_bytes())
    };
    assert_eq!(
        corpus_hash(&first.documents),
        corpus_hash(&second.documents)
    );

    // Twin run: interpreter traces are byte-identical per graph.
    for doc in &first.documents {
        let a = trace_canonical_json(&traverse(doc, &DenyAll, &[]));
        let b = trace_canonical_json(&traverse(doc, &DenyAll, &[]));
        assert_eq!(a, b, "trace drift in {}", doc.graph_id);
    }

    // Regression fixture: ChatStudent1's Talk/Train option set.
    let student = first
        .documents
        .iter()
        .find(|d| d.name == "ChatStudent1")
        .expect("ChatStudent1 graph");
    let labels: Vec<String> = student
        .nodes
        .iter()
        .find_map(|n| match &n.kind {
            NodeKind::Option { options } => {
                Some(options.iter().map(|o| o.label_key.clone()).collect())
            }
            _ => None,
        })
        .expect("ChatStudent1 option node");
    assert_eq!(labels, ["Talk", "Train", "DoNothing"]);

    // ChatHouseWife: the Evt1/Evt2/Evt3 options survive import
    // (TempDes fallback carried on every choice).
    let wife = first
        .documents
        .iter()
        .find(|d| d.name == "ChatHouseWife")
        .expect("ChatHouseWife graph");
    let all_labels: Vec<&str> = wife
        .nodes
        .iter()
        .flat_map(|n| match &n.kind {
            NodeKind::Option { options } => options.iter().map(|o| o.label_key.as_str()).collect(),
            _ => Vec::new(),
        })
        .collect();
    for evt in ["Evt1", "Evt2", "Evt3"] {
        assert!(all_labels.contains(&evt), "ChatHouseWife lost {evt}");
    }
}
