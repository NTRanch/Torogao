//! Specimen gates on real corpus holdings. Ignored by default:
//! set the env vars to the staged specimen paths and run with
//! `-- --ignored`.
//!
//! Specimens (G-T16 census §1):
//! - GODOT_PLAYER_SPECIMEN_SLUTMAKER: "Slut Maker 0.42.1_64.pck"
//!   (format 3, Godot 4.5.1, 3,398 entries)
//! - GODOT_PLAYER_SPECIMEN_ERONEST: "Sexual Sealing Dungeon
//!   Eronest.pck" (format 1, Godot 3.3.4, 17,359 entries)

use godot_player::ecfg;
use godot_player::pck::Pack;
use godot_player::play;

fn specimen(var: &str) -> Option<(String, Vec<u8>)> {
    let path = std::env::var(var).ok()?;
    let bytes = std::fs::read(&path).expect("specimen readable");
    Some((path, bytes))
}

#[test]
#[ignore = "specimen gate: needs GODOT_PLAYER_SPECIMEN_SLUTMAKER"]
fn slut_maker_census_and_play() {
    let (label, bytes) = specimen("GODOT_PLAYER_SPECIMEN_SLUTMAKER").unwrap();
    let pack = Pack::load(&bytes, &label).unwrap();
    assert_eq!(pack.format_version, 3);
    assert_eq!(pack.engine, [4, 5, 1]);
    assert_eq!(pack.entries.len(), 3398);
    assert_eq!(pack.verified_count(&bytes), (3398, 0));

    let pb = pack.find("project.binary").unwrap();
    let settings = ecfg::parse_project_binary(pack.payload(&bytes, pb).unwrap(), 4);
    assert_eq!(settings.class, "parsed");
    assert_eq!(settings.entries.len(), 50);
    // The main scene is a uid:// reference, resolved through the
    // pack's uid_cache.bin during play.
    assert_eq!(settings.main_scene(), Some("uid://dl01c2652l514"));

    let out = play::play(vec![(label.clone(), bytes.clone())], 3600).unwrap();
    assert_eq!(out.main_scene, "res://Scenes/MainMenu.tscn");
    assert_eq!(out.project_name.as_deref(), Some("Dream game MVP"));
    assert_eq!(out.node_count, 11);
    assert_eq!(out.state_hash, "6886de67fe9e5502");
    let twin = play::play(vec![(label, bytes)], 3600).unwrap();
    assert_eq!(out.state_hash, twin.state_hash);
}

#[test]
#[ignore = "specimen gate: needs GODOT_PLAYER_SPECIMEN_ERONEST"]
fn eronest_census_and_play() {
    let (label, bytes) = specimen("GODOT_PLAYER_SPECIMEN_ERONEST").unwrap();
    let pack = Pack::load(&bytes, &label).unwrap();
    assert_eq!(pack.format_version, 1);
    assert_eq!(pack.engine, [3, 3, 4]);
    assert_eq!(pack.entries.len(), 17359);
    assert_eq!(pack.verified_count(&bytes), (17359, 0));

    let pb = pack
        .entries
        .iter()
        .find(|e| e.path.ends_with("project.binary"))
        .unwrap();
    let settings = ecfg::parse_project_binary(pack.payload(&bytes, pb).unwrap(), 3);
    assert_eq!(settings.class, "parsed");
    assert_eq!(settings.entries.len(), 72);
    assert_eq!(settings.main_scene(), Some("res://Run.tscn"));

    let out = play::play(vec![(label.clone(), bytes.clone())], 3600).unwrap();
    assert_eq!(out.main_scene, "res://Run.tscn");
    assert_eq!(
        out.project_name.as_deref(),
        Some("Sexual Sealing Dungeon Eronest")
    );
    assert_eq!(out.node_count, 7);
    // The main scene's autoplay animation carries a method track
    // calling _title_in at t=0.316667s: the first script-boundary
    // event, at frame 20.
    assert_eq!(out.checkpoint_frame, 20);
    assert!(
        out.trace.iter().any(|l| l.contains("call .:_title_in")),
        "{:?}",
        out.trace
    );
    assert_eq!(out.state_hash, "a3db03ff971f233e");
    let twin = play::play(vec![(label, bytes)], 3600).unwrap();
    assert_eq!(out.state_hash, twin.state_hash);
}
