//! Specimen gates against Delilah's real banks.
//!
//! These tests need the specimen data directory (the three
//! bank files plus the hash-verified decoded WAV set),
//! named by the `GT6_DATA_DIR` environment variable. When
//! it is unset they print a skip line and pass — the same
//! self-skip contract the estate's other specimen gates
//! use. The gate run of record sets it.

use std::collections::BTreeSet;
use std::path::PathBuf;

use torogao_event_audio::graph::{Graph, Instrument};
use torogao_event_audio::runtime::Engine;
use torogao_event_audio::strings;

fn data_dir() -> Option<PathBuf> {
    std::env::var_os("GT6_DATA_DIR").map(PathBuf::from)
}

fn build() -> Option<Graph> {
    let dir = data_dir()?;
    let strings_bytes = std::fs::read(dir.join("PlayerBaseSound.strings.bank")).ok()?;
    let strings_bank = strings::parse_bank(&strings_bytes).expect("strings bank decodes");
    let mut banks = Vec::new();
    for name in ["PlayerBaseSound", "StageBGM"] {
        let bytes = std::fs::read(dir.join(format!("{name}.bank"))).ok()?;
        banks.push((name.to_string(), bytes));
    }
    Some(Graph::build(&strings_bank, banks).expect("graph builds"))
}

#[test]
fn strings_census_reconciles() {
    let Some(dir) = data_dir() else {
        println!("skip: GT6_DATA_DIR unset");
        return;
    };
    let bytes = std::fs::read(dir.join("PlayerBaseSound.strings.bank")).unwrap();
    let bank = strings::parse_bank(&bytes).expect("strings bank decodes");
    assert_eq!(bank.entries.len(), 994);
    let counts = bank.class_counts();
    assert_eq!(counts["event"], 978);
    assert_eq!(counts["bus"], 10);
    assert_eq!(counts["snapshot"], 2);
    assert_eq!(counts["parameter"], 1);
    assert_eq!(counts["bank"], 3);
}

#[test]
fn graph_census_reconciles() {
    let Some(graph) = build() else {
        println!("skip: GT6_DATA_DIR unset");
        return;
    };
    let pb = &graph.banks[0];
    let c = &pb.census;
    assert_eq!(c.events, 960);
    assert_eq!(c.snapshots, 2);
    assert_eq!(c.events_with_instruments, 960);
    assert_eq!(c.wav_count, 1150);
    assert_eq!(c.subsound_count, 1150);
    assert!(c.wav_ordinals_exact);
    assert_eq!(c.single_outcomes, 849);
    assert_eq!(c.playlist_entries, 421);
    assert_eq!(c.playlist_empty_entries, 31);
    assert_eq!(c.waib_total, 1270);
    assert_eq!(c.waib_accounted, 1270);
    assert_eq!(c.duplicate_guids, 0);
    assert_eq!(c.wav_bad_size, 0);
    assert!(c.unresolved_refs.is_empty(), "{:?}", c.unresolved_refs);

    let bgm = &graph.banks[1];
    let c = &bgm.census;
    assert_eq!(c.events, 18);
    assert_eq!(c.wav_count, 18);
    assert_eq!(c.subsound_count, 18);
    assert!(c.wav_ordinals_exact);
    assert_eq!(c.waib_accounted, c.waib_total);
    assert!(c.unresolved_refs.is_empty(), "{:?}", c.unresolved_refs);

    // The strings directory and the banks agree on the
    // event total.
    let total: usize = graph.banks.iter().map(|b| b.census.events).sum();
    assert_eq!(total, 978);
    assert_eq!(graph.parameters.len(), 1);
    assert_eq!(graph.parameters[0].1, "parameter:/Sex scene");
}

#[test]
fn voice_chain_closes_with_the_orc_permutation() {
    let Some(graph) = build() else {
        println!("skip: GT6_DATA_DIR unset");
        return;
    };
    let engine = Engine::new(&graph);
    let mut leaf_exact = 0usize;
    let mut orc_resolved: BTreeSet<String> = BTreeSet::new();
    let mut voice_events = 0usize;
    for bank in &graph.banks {
        for ev in &bank.events {
            let Some(path) = &ev.path else { continue };
            if !path.starts_with("event:/Voice/") {
                continue;
            }
            voice_events += 1;
            let outcome = engine.play(path, &[], 0).expect("voice event plays");
            assert_eq!(outcome.cmds.len(), 1, "{path}");
            let cmd = &outcome.cmds[0];
            let leaf = path.rsplit('/').next().unwrap_or("");
            if cmd.name == leaf {
                leaf_exact += 1;
            } else {
                // The only tolerated mismatch class: the
                // nine Orc Chapter1 events.
                assert!(
                    path.starts_with("event:/Voice/Orc/Chapter1_DefeatBossCG_"),
                    "unexpected voice mismatch: {path} -> {}",
                    cmd.name
                );
                orc_resolved.insert(cmd.name.clone());
            }
        }
    }
    assert_eq!(voice_events, 436);
    assert_eq!(leaf_exact, 427);
    let want: BTreeSet<String> = (1..=9).map(|i| format!("CV_Orc_{i}")).collect();
    assert_eq!(orc_resolved, want);
}

#[test]
fn multi_pick_is_deterministic_and_parameter_engages() {
    let Some(graph) = build() else {
        println!("skip: GT6_DATA_DIR unset");
        return;
    };
    let engine = Engine::new(&graph);
    // Discover a multi-instrument event from the graph.
    let mut multi_path: Option<String> = None;
    for bank in &graph.banks {
        for ev in &bank.events {
            if ev
                .instruments
                .iter()
                .any(|i| matches!(i, Instrument::Multi { .. }))
            {
                multi_path = ev.path.clone();
                break;
            }
        }
        if multi_path.is_some() {
            break;
        }
    }
    let multi_path = multi_path.expect("the specimen has multi events");
    let a = engine.play(&multi_path, &[], 7).expect("multi plays");
    let b = engine.play(&multi_path, &[], 7).expect("multi plays again");
    assert_eq!(a.cmds, b.cmds, "same seed, same plan");
    assert_eq!(a.cmds.len(), 1);
    assert_eq!(a.cmds[0].via, "multi");

    // The project's one parameter engages its snapshot,
    // and the snapshot's SNAB table is exact.
    let gains = graph
        .snapshot_gains("snapshot:/Sex scene")
        .expect("Sex scene snapshot has a SNAB table");
    let bgm_guid = graph
        .paths
        .iter()
        .find(|(_, p)| p.as_str() == "bus:/BGM")
        .map(|(g, _)| *g)
        .expect("bus:/BGM registered");
    let bgm_gain = gains
        .iter()
        .find(|(bus, _)| *bus == bgm_guid)
        .map(|(_, db)| *db)
        .expect("Sex scene snapshot names bus:/BGM");
    assert!((bgm_gain - -14.5).abs() < 0.01, "BGM duck is {bgm_gain}");

    // A StageBGM event routes through bus:/BGM, so engaging
    // the parameter drops its strip gain by exactly the
    // SNAB value; resolution is unchanged.
    let bgm_event = graph.banks[1]
        .events
        .iter()
        .find(|e| !e.is_snapshot)
        .and_then(|e| e.path.clone())
        .expect("a StageBGM event path");
    let without = engine.play(&bgm_event, &[], 0).unwrap();
    let with = engine
        .play(&bgm_event, &[("Sex scene", 1.0)], 0)
        .unwrap();
    assert_eq!(
        with.active_snapshots,
        vec!["snapshot:/Sex scene".to_string()]
    );
    assert!(without.active_snapshots.is_empty());
    assert_eq!(with.cmds.len(), without.cmds.len());
    assert_eq!(with.cmds[0].subsound, without.cmds[0].subsound);
    // The snapshot gain REPLACES the bus's base gain:
    // with = without - base(bus:/BGM) + (-14.5).
    let base_bgm_db = graph
        .strips
        .get(&bgm_guid)
        .and_then(|s| s.gain_db)
        .expect("bus:/BGM strip has a gain");
    let expected = without.cmds[0].strip_gain_db - base_bgm_db + bgm_gain;
    assert!(
        (with.cmds[0].strip_gain_db - expected).abs() < 0.01,
        "with={} expected={expected}",
        with.cmds[0].strip_gain_db
    );
    assert!(
        with.cmds[0]
            .bus_path
            .iter()
            .any(|p| p == "bus:/BGM"),
        "BGM event chain passes bus:/BGM: {:?}",
        with.cmds[0].bus_path
    );

    // Unknown parameters refuse by name.
    assert!(engine.play(&multi_path, &[("Nope", 1.0)], 0).is_err());
}
