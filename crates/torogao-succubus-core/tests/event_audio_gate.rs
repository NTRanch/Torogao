//! G-T6 gate G3: the shipped build's GUID-exact voice
//! table (`LINE_VOICE`, recovered from the title's own
//! serialized dialogue data) cross-checked against the
//! event graph in `torogao-event-audio`.
//!
//! The two recoveries are independent: `LINE_VOICE` came
//! from the dialogue data's sound GUIDs through the
//! strings-bank directory; the graph resolves event →
//! timeline → instrument → WAV chunk → FSB5 subsound from
//! the bank object store. They must agree on all 436
//! voiced lines, with exactly one named divergence: the
//! nine `LINE_VOICE_UNSHIPPED` events, whose path leaves
//! name no subsound in the bank. The graph shows why —
//! those events are wired to the `CV_Orc_1..9` clips, a
//! clean permutation — so the graph's resolution is the
//! more complete statement, and this test pins it.
//!
//! Needs the specimen data directory in `GT6_DATA_DIR`;
//! self-skips when unset, like the estate's other
//! specimen gates.

use std::collections::BTreeSet;
use std::path::PathBuf;

use torogao_event_audio::graph::Graph;
use torogao_event_audio::runtime::Engine;
use torogao_event_audio::strings;
use torogao_succubus_core::audio::{LINE_VOICE, LINE_VOICE_UNSHIPPED};

fn build() -> Option<Graph> {
    let dir = PathBuf::from(std::env::var_os("GT6_DATA_DIR")?);
    let strings_bytes = std::fs::read(dir.join("PlayerBaseSound.strings.bank")).ok()?;
    let strings_bank = strings::parse_bank(&strings_bytes).expect("strings bank decodes");
    let mut banks = Vec::new();
    for name in ["PlayerBaseSound", "StageBGM"] {
        let bytes = std::fs::read(dir.join(format!("{name}.bank"))).ok()?;
        banks.push((name.to_string(), bytes));
    }
    Some(Graph::build(&strings_bank, banks).expect("graph builds"))
}

/// Sorted multiset difference: elements of `a` not covered
/// by `b`.
fn multiset_minus(a: &[String], b: &[String]) -> Vec<String> {
    let mut rest: Vec<String> = b.to_vec();
    let mut out = Vec::new();
    for item in a {
        match rest.iter().position(|x| x == item) {
            Some(i) => {
                rest.remove(i);
            }
            None => out.push(item.clone()),
        }
    }
    out.sort();
    out
}

#[test]
fn line_voice_agrees_with_event_graph() {
    let Some(graph) = build() else {
        println!("skip: GT6_DATA_DIR unset");
        return;
    };
    let engine = Engine::new(&graph);

    // The shipped table's 436 names.
    let line_names: Vec<String> = LINE_VOICE
        .iter()
        .flat_map(|group| group.iter())
        .filter_map(|name| name.map(|s| s.to_string()))
        .collect();
    assert_eq!(line_names.len(), 436);

    // The graph's voice resolutions: every event:/Voice/*
    // event plays exactly one sound.
    let mut graph_names: Vec<String> = Vec::new();
    for bank in &graph.banks {
        for ev in &bank.events {
            let Some(path) = &ev.path else { continue };
            if !path.starts_with("event:/Voice/") {
                continue;
            }
            let outcome = engine.play(path, &[], 0).expect("voice event plays");
            assert_eq!(outcome.cmds.len(), 1, "{path}");
            graph_names.push(outcome.cmds[0].name.clone());
        }
    }
    assert_eq!(graph_names.len(), 436);

    // The only divergence, in both directions, is the
    // nine-event Orc set.
    let unshipped_leaves: Vec<String> = LINE_VOICE_UNSHIPPED
        .iter()
        .map(|(_, _, path)| {
            path.rsplit('/').next().unwrap_or("").to_string()
        })
        .collect();
    assert_eq!(unshipped_leaves.len(), 9);
    assert_eq!(
        multiset_minus(&line_names, &graph_names),
        {
            let mut v = unshipped_leaves.clone();
            v.sort();
            v
        },
        "table-only names are exactly the unshipped leaves"
    );
    let cv_orc: BTreeSet<String> = (1..=9).map(|i| format!("CV_Orc_{i}")).collect();
    assert_eq!(
        multiset_minus(&graph_names, &line_names)
            .into_iter()
            .collect::<BTreeSet<_>>(),
        cv_orc,
        "graph-only names are exactly CV_Orc_1..9"
    );

    // And each unshipped event, played by path, lands on a
    // distinct CV_Orc clip.
    let mut landed: BTreeSet<String> = BTreeSet::new();
    for (_, _, path) in LINE_VOICE_UNSHIPPED {
        let outcome = engine.play(path, &[], 0).expect("unshipped event plays");
        assert_eq!(outcome.cmds.len(), 1, "{path}");
        landed.insert(outcome.cmds[0].name.clone());
    }
    assert_eq!(landed, cv_orc);
}
