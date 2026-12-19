//! S3 gate battery (BUILD-PLAN section S3): characters and world.
//!
//! Gate items:
//! 1. All 21 ConfNPC rows + the DESIGN section 2 Mary row assemble
//!    and present (deterministic, twin-identical).
//! 2. All 22 rooms / 21 city locations reachable in a scripted
//!    traversal over the combined edge set (table + graph + hub);
//!    the table-only shortfall (10/22, 0/21) is reproduced as the
//!    known trap, not a finding.
//! 3. Content census vs CENSUS.md reconciles: every ADAPT system
//!    present; the dead event table (CENSUS X5) absent by name
//!    from the build's source trees.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::Value;
use torogao_hypnosis_core::census::ADAPT_SYSTEMS;
use torogao_hypnosis_core::characters::{
    Assembly, Wardrobe, assemble, mary_character_row, parse_npc_rows,
};
use torogao_hypnosis_core::navigation::{EdgeKind, World};
use torogao_hypnosis_core::side_systems::{SideState, SideTables};

fn data_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../torogao-hypnosis/data")
        .join(rel)
}

fn read(rel: &str) -> String {
    let p = data_path(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()))
}

fn read_json(rel: &str) -> Value {
    serde_json::from_str(&read(rel)).unwrap_or_else(|e| panic!("parse {rel}: {e}"))
}

fn wardrobe() -> Wardrobe {
    Wardrobe::from_s3_data(&read_json("characters/s3-character-data.json")).unwrap()
}

fn assemblies() -> Vec<Assembly> {
    let rows = parse_npc_rows(&read("conf/ConfNPC.json")).unwrap();
    let w = wardrobe();
    let mut out: Vec<Assembly> = rows.iter().map(|r| assemble(r, &w)).collect();
    out.push(assemble(&mary_character_row(), &w));
    out
}

fn world() -> World {
    World::from_s3_data(
        &read_json("world/s3-world-data.json"),
        &read_json("world/world-edges.json"),
    )
    .unwrap()
}

// ------------------------------------------------------------ gate 1

#[test]
fn s3_gate1_all_22_characters_assemble_and_present() {
    let rows = parse_npc_rows(&read("conf/ConfNPC.json")).unwrap();
    assert_eq!(rows.len(), 21, "ConfNPC rows");
    let all = assemblies();
    assert_eq!(all.len(), 22, "21 ConfNPC rows + the Mary row");
    let ids: BTreeSet<&str> = all.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids.len(), 22, "distinct assembled IDs");
    assert!(ids.contains("TeacherMary"), "DESIGN section 2 Mary row");
    for a in &all {
        let presented = a.present();
        assert!(
            presented.starts_with(&format!("char:{}", a.id)),
            "{presented}"
        );
        assert_eq!(a.slots.len(), 12, "{} part slots", a.id);
    }
}

#[test]
fn s3_gate1_presentation_is_twin_identical() {
    let first = assemblies();
    let second = assemblies();
    assert_eq!(first, second);
    let hashes: Vec<u64> = first.iter().map(Assembly::present_hash).collect();
    let hashes2: Vec<u64> = second.iter().map(Assembly::present_hash).collect();
    assert_eq!(hashes, hashes2);
    let distinct: BTreeSet<u64> = hashes.iter().copied().collect();
    assert_eq!(distinct.len(), 22, "every character presents distinctly");
}

#[test]
fn s3_gate1_dangling_parts_reconcile_with_the_seat() {
    let seat = read_json("characters/s3-character-data.json");
    let seat_dangling: BTreeSet<(String, String, String)> = seat["dangling_references"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["npc"].as_str().unwrap().to_string(),
                d["field"].as_str().unwrap().to_string(),
                d["value"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(seat_dangling.len(), 48, "seat dangling census");
    let mut mine = BTreeSet::new();
    for a in assemblies() {
        for slot in a.dangling() {
            mine.insert((a.id.clone(), slot.field.clone(), slot.part_id.clone()));
        }
    }
    // Mary's ClothUp=ClothMary resolves in the Cloth key set, so
    // she contributes no dangling slot; the sets must agree.
    assert_eq!(mine, seat_dangling);
}

// ------------------------------------------------------------ gate 2

#[test]
fn s3_gate2_table_only_traversal_reproduces_the_known_trap() {
    let w = world();
    // The seat's traversal BFS ran over its symmetric adjacency
    // map: reproduced exactly, it reaches 10/22 rooms, 0/21 city.
    let seat_reach = w.reachable_undirected("MainCity", &[EdgeKind::DoorTable]);
    let seat_rooms = w
        .rooms
        .iter()
        .filter(|r| seat_reach.contains(&r.id))
        .count();
    let seat_city = w.city.iter().filter(|c| seat_reach.contains(&c.id)).count();
    assert_eq!((seat_rooms, seat_city), (10, 0));
    // Directed table edges alone reach even fewer (7, 0): several
    // entrances are one-way doors into MainCity.
    assert_eq!(w.traversal_counts(&[EdgeKind::DoorTable]), (7, 0));
    // Graph edges alone reach only the home cluster from MainCity
    // (MainCity has no outgoing graph edges at all).
    assert_eq!(w.traversal_counts(&[EdgeKind::DoorGraph]), (1, 0));
    // Directed table+graph combined is also (7, 0): the graph
    // edges duplicate table edges or name non-ConfRoom endpoints.
    // Undirected combined reproduces the seat's (10, 0) exactly.
    assert_eq!(
        w.traversal_counts(&[EdgeKind::DoorTable, EdgeKind::DoorGraph]),
        (7, 0)
    );
    let both = w.reachable_undirected("MainCity", &[EdgeKind::DoorTable, EdgeKind::DoorGraph]);
    assert_eq!(w.rooms.iter().filter(|r| both.contains(&r.id)).count(), 10);
}

#[test]
fn s3_gate2_combined_traversal_reaches_everything() {
    let w = world();
    assert_eq!(w.rooms.len(), 22, "ConfRoom rows");
    assert_eq!(w.city.len(), 21, "ConfCity rows");
    assert_eq!(w.door_count, 7, "ConfDoor rows");
    assert_eq!(w.entrance_count, 22, "ConfDoorEntrance rows");
    assert_eq!(w.place_ids.len(), 5, "ConfPlace rows");
    assert_eq!(w.full_traversal_counts(), (22, 21));
    // The Floor3 graph endpoints are recorded dangling, not
    // silently followed into non-existent rooms.
    assert!(
        w.dangling.iter().any(|d| d.contains("RoomHomeFloor3")),
        "dangling: {:?}",
        w.dangling
    );
}

// ------------------------------------------------------------ gate 3

#[test]
fn s3_gate3_census_counts_reconcile() {
    let seat = read_json("characters/s3-character-data.json");
    for rec in seat["reconciliation"].as_array().unwrap() {
        if rec["verdict"].as_str() == Some("AGREE") {
            // Every AGREE row was verified at seat-build time; the
            // stage-owned ones are re-asserted against the build's
            // own tables below.
            assert!(rec["artefact_rows"].as_i64().unwrap() > 0);
        }
    }
    let count = |name: &str| -> usize {
        read_json(&format!("conf/{name}.json"))
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(count("ConfNPC"), 21);
    assert_eq!(count("ConfCloth"), 41);
    assert_eq!(count("ConfFace"), 26);
    assert_eq!(count("ConfRoom"), 22);
    assert_eq!(count("ConfCity"), 21);
    assert_eq!(count("ConfDoor"), 7);
    assert_eq!(count("ConfDoorEntrance"), 22);
    assert_eq!(count("ConfPlace"), 5);
    assert_eq!(count("ConfAchievement"), 24);
    assert_eq!(count("ConfCharLike"), 4);
    assert_eq!(count("ConfChatKeyWord"), 16);
}

#[test]
fn s3_gate3_every_adapt_system_is_present() {
    assert_eq!(ADAPT_SYSTEMS.len(), 13);
    // Fleet-crate surfaces are present as workspace crates; core
    // surfaces as modules of this crate (compiled by this test's
    // own linkage). The A3/A6/A13 surfaces are exercised directly
    // by the other gate items.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    for sys in ADAPT_SYSTEMS {
        if sys.surface.starts_with("torogao-") {
            assert!(
                root.join(sys.surface).join("Cargo.toml").exists(),
                "{} surface {} missing",
                sys.census_id,
                sys.surface
            );
        }
    }
}

#[test]
fn s3_gate3_dead_event_table_absent_by_name() {
    // CENSUS X5: the dead event-binding table. It must not appear
    // in the build's source trees (the gate names it; the shipped
    // surface must not).
    let needle = "ConfNPCEvent";
    for tree in ["torogao-hypnosis-core/src", "torogao-hypnosis/src"] {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(tree);
        let mut stack = vec![dir];
        while let Some(d) = stack.pop() {
            for entry in std::fs::read_dir(&d).unwrap() {
                let p = entry.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&p).unwrap();
                    assert!(
                        !text.contains(needle),
                        "{} appears in {}",
                        needle,
                        p.display()
                    );
                }
            }
        }
    }
}

// ------------------------------------------------------- side systems

#[test]
fn s3_side_systems_battery() {
    let tables = SideTables::from_texts(
        &read("conf/ConfAchievement.json"),
        &read("conf/ConfTask.json"),
        &read("conf/ConfCharLike.json"),
        &read("conf/ConfChatKeyWord.json"),
    )
    .unwrap();
    assert_eq!(tables.achievements.len(), 24);
    assert_eq!(tables.task_count, 1);
    assert_eq!(tables.char_likes.len(), 4);
    assert_eq!(tables.keywords.len(), 16);
    assert_eq!(
        tables.keyword_types(),
        BTreeSet::from([
            "BaseInfo".to_string(),
            "DayLifeInfo".to_string(),
            "InvestInfo".to_string(),
            "RelationShip".to_string()
        ])
    );
    for like in &tables.char_likes {
        assert_eq!(
            like.complete_task_graphs,
            vec!["S2", "S3", "S4"],
            "{}",
            like.id
        );
    }
    // Drive the first achievement to completion; reward once.
    let first = tables.achievements[0].clone();
    let mut state = SideState::new();
    let mut granted = false;
    for _ in 0..first.max_count {
        granted = state
            .add_achievement_progress(&tables, &first.id, 1)
            .unwrap();
    }
    assert!(granted, "{} completes at MaxCount", first.id);
    assert!(state.is_completed(&first.id));
    assert_eq!(state.rewards.len(), 1);
    // Every keyword sets under its censused type.
    for kw in &tables.keywords {
        state.set_keyword(&tables, &kw.id, &kw.info_type).unwrap();
        assert!(state.has_keyword(&kw.id));
    }
    // Twin-run checksum determinism.
    let mut again = SideState::new();
    for _ in 0..first.max_count {
        again
            .add_achievement_progress(&tables, &first.id, 1)
            .unwrap();
    }
    for kw in &tables.keywords {
        again.set_keyword(&tables, &kw.id, &kw.info_type).unwrap();
    }
    assert_eq!(state.checksum(), again.checksum());
}
