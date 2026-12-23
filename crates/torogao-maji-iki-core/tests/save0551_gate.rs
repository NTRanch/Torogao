//! §1.12 gate battery: the 0.551 save-format delta.
//!
//! Validation half: migration correctness, per-field
//! round-trips, load → save → load identity across the
//! 24..=42 span, and the five new persistence surfaces.
//! Adversarial half: out-of-span versions refused by name,
//! truncated saves, tampered replays, unknown fields.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use torogao_maji_iki_core::save::{
    Category, CategoryData, GameState, Record, Value, load_save, write_save,
};
use torogao_maji_iki_core::save0551::{
    AUTOPLAY_FILES, BackupOutcome, BestKind, DetChecksumSample, MIGRATE_INHERIT_KEYS,
    NEW_FIELDS_0551, PLA_DATA_VERSION_FLOOR, PLAYLOG_KEEP_VERSIONS, PlayLogRow, REPLAY_KEEP,
    REPLAY_KEEP_SHARED, REPLAY_VERSION, Replay, ReplayStartState, SAVE_DATA_VER_0551,
    SAVE_DATA_VER_MIN, ShareIndexEntry, ShareMarker, append_playlog, autoplay_dir,
    check_version_span, decode_replay, det_beat_line, det_hole_line, download_part_name,
    encode_replay, enforce_replay_retention, external_backup, load_and_migrate, migrate_to_0551,
    parse_share_index, playlog_rows, replay_best_name, replay_rotation_name,
    replay_share_upload_allowed, retention_prune, save_data_ver_of, share_index_fallback_name,
    share_index_json, share_marker_present, upload_staging_name, viewer_env_from_pla,
    write_save_migrated, write_share_marker,
};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("maji-save0551-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn set_sys_ver(state: &mut GameState, v: i64) {
    if let Some(CategoryData::Record(sys)) = state.categories.get_mut(&Category::Sys) {
        sys.insert("SaveDataVer".to_string(), Value::Int(v));
    }
}

fn set_pla(state: &mut GameState, key: &str, v: Value) {
    if let Some(CategoryData::Record(pla)) = state.categories.get_mut(&Category::Pla) {
        pla.insert(key.to_string(), v);
    }
}

fn pla_get(state: &GameState, key: &str) -> Option<Value> {
    state.pla().and_then(|r| r.get(key)).cloned()
}

// ---------------------------------------------------------------
// Validation: migration and the version span
// ---------------------------------------------------------------

#[test]
fn fresh_state_is_baseline_24_and_span_bounds_hold() {
    let state = GameState::new();
    assert_eq!(save_data_ver_of(&state).unwrap(), SAVE_DATA_VER_MIN);
    assert!(check_version_span(SAVE_DATA_VER_MIN).is_ok());
    assert!(check_version_span(SAVE_DATA_VER_0551).is_ok());
}

#[test]
fn migration_adds_all_eleven_fields_with_defaults() {
    let mut state = GameState::new();
    let report = migrate_to_0551(&mut state).unwrap();
    assert_eq!(report.from_version, 24);
    assert_eq!(report.to_version, 42);
    assert_eq!(report.fields_added.len(), 11);
    for (name, _) in NEW_FIELDS_0551 {
        assert!(report.fields_added.contains(&name), "report names {name}");
        assert!(pla_get(&state, name).is_some(), "field {name} present");
    }
    // Defaults by kind: strings empty, ints zero.
    assert_eq!(
        pla_get(&state, "play_log_csv"),
        Some(Value::Text(String::new()))
    );
    assert_eq!(pla_get(&state, "replay_record_off"), Some(Value::Int(0)));
    assert_eq!(
        pla_get(&state, "_autoplay_drive"),
        Some(Value::Text(String::new()))
    );
    // The pre-version is retained; the version is forced to 42.
    assert_eq!(save_data_ver_of(&state).unwrap(), 42);
    let sys = match state.categories.get(&Category::Sys) {
        Some(CategoryData::Record(r)) => r,
        _ => panic!("Sys missing"),
    };
    assert_eq!(sys.get("SaveDataPreVer"), Some(&Value::Int(24)));
}

#[test]
fn migration_preserves_existing_values_and_high_data_version() {
    let mut state = GameState::new();
    set_pla(&mut state, "replay_mode", Value::Text("ranked".into()));
    set_pla(&mut state, "replay_share_upload", Value::Int(1));
    set_pla(&mut state, "DataVersion", Value::Int(22));
    set_pla(&mut state, "Lv", Value::Int(9));
    let report = migrate_to_0551(&mut state).unwrap();
    assert_eq!(report.fields_added.len(), 9, "only the absent fields");
    assert_eq!(
        pla_get(&state, "replay_mode"),
        Some(Value::Text("ranked".into()))
    );
    assert_eq!(pla_get(&state, "replay_share_upload"), Some(Value::Int(1)));
    assert_eq!(pla_get(&state, "DataVersion"), Some(Value::Int(22)));
    assert_eq!(pla_get(&state, "Lv"), Some(Value::Int(9)));
    assert!(replay_share_upload_allowed(&state));
}

#[test]
fn migration_floors_pla_data_version_at_18() {
    let mut state = GameState::new();
    set_pla(&mut state, "DataVersion", Value::Int(3));
    let report = migrate_to_0551(&mut state).unwrap();
    assert_eq!(report.pla_data_version_before, 3);
    assert_eq!(report.pla_data_version_after, PLA_DATA_VERSION_FLOOR);
    assert_eq!(pla_get(&state, "DataVersion"), Some(Value::Int(18)));
    assert!(!replay_share_upload_allowed(&state));
}

#[test]
fn migration_is_idempotent() {
    let mut state = GameState::new();
    migrate_to_0551(&mut state).unwrap();
    let snapshot = state.clone();
    let report = migrate_to_0551(&mut state).unwrap();
    assert!(report.already_current);
    assert_eq!(state, snapshot);
}

#[test]
fn migrated_state_round_trips_through_disk_with_42_names() {
    let slot = temp_dir("roundtrip");
    let mut state = GameState::new();
    set_pla(&mut state, "Lv", Value::Int(12));
    write_save(&slot, &state).unwrap();
    // Baseline files carry the 24 version in their names.
    assert!(slot.join("Pla24_1.dat").exists());

    let (loaded, report) = load_and_migrate(&slot).unwrap();
    assert_eq!(report.from_version, 24);
    assert_eq!(save_data_ver_of(&loaded.state).unwrap(), 42);

    let slot2 = temp_dir("roundtrip2");
    write_save(&slot2, &loaded.state).unwrap();
    assert!(slot2.join("Pla42_1.dat").exists(), "42-named Pla file");
    let reloaded = load_save(&slot2).unwrap();
    assert_eq!(reloaded.state, loaded.state, "load-save-load identity");
    let _ = fs::remove_dir_all(&slot);
    let _ = fs::remove_dir_all(&slot2);
}

#[test]
fn per_field_round_trip_all_eleven() {
    let slot = temp_dir("perfield");
    let mut state = GameState::new();
    let distinct: [(&str, Value); 11] = [
        ("play_log_csv", Value::Text("v=1;t=2".into())),
        ("replay_mode", Value::Text("time".into())),
        ("replay_share_list_mode", Value::Text("friends".into())),
        ("replay_record_off", Value::Int(1)),
        ("autoplay_seg_menu", Value::Int(2)),
        ("autoplay_seg_zako", Value::Int(3)),
        ("autoplay_seg_boss", Value::Int(4)),
        ("replay_share_notified_bits", Value::Int(0b1010)),
        ("replay_share_upload", Value::Int(1)),
        ("replay_rank_upload", Value::Int(1)),
        ("_autoplay_drive", Value::Text("D".into())),
    ];
    for (k, v) in &distinct {
        set_pla(&mut state, k, v.clone());
    }
    let report = write_save_migrated(&slot, &state).unwrap();
    assert_eq!(report.fields_added.len(), 0, "all fields already set");
    let (loaded, _) = load_and_migrate(&slot).unwrap();
    for (k, v) in &distinct {
        assert_eq!(pla_get(&loaded.state, k).as_ref(), Some(v), "field {k}");
    }
    let _ = fs::remove_dir_all(&slot);
}

// ---------------------------------------------------------------
// Validation: PlayLog
// ---------------------------------------------------------------

fn sample_row(version: &str) -> PlayLogRow {
    PlayLogRow {
        version: version.into(),
        play_seconds: 3661,
        boot: 7,
        libs: vec![torogao_maji_iki_core::save0551::PlayLogLib {
            key: "main".into(),
            enter: 10,
            clear: 4,
            death: 2,
            max_floor: 9,
        }],
        input_key: 100,
        input_mouse: 50,
        input_pad: 25,
        input_touch: 0,
        last: "20261220".into(),
    }
}

#[test]
fn playlog_row_format_parse_round_trip() {
    let row = sample_row("0.551");
    let line = row.to_line();
    assert_eq!(
        line,
        "v=0.551;t=3661;boot=7;kmain=10/4/2/9;in=100/50/25/0;last=20261220"
    );
    assert_eq!(PlayLogRow::parse(&line).unwrap(), row);
}

#[test]
fn playlog_append_retains_four_rows() {
    let mut pla = Record::new();
    for i in 0..6 {
        append_playlog(&mut pla, &sample_row(&format!("v{i}"))).unwrap();
    }
    let csv = match pla.get("play_log_csv") {
        Some(Value::Text(s)) => s.clone(),
        _ => panic!("play_log_csv missing"),
    };
    let rows = playlog_rows(&csv).unwrap();
    assert_eq!(rows.len(), PLAYLOG_KEEP_VERSIONS);
    assert_eq!(rows[0].version, "v2");
    assert_eq!(rows[3].version, "v5");
}

// ---------------------------------------------------------------
// Validation: replay surface
// ---------------------------------------------------------------

fn sample_replay() -> Replay {
    let mut tables = BTreeMap::new();
    for cat in torogao_maji_iki_core::save0551::START_STATE_TABLES {
        tables.insert(cat, vec![vec![Value::Int(1), Value::Text("x".into())]]);
    }
    let mut pla = Record::new();
    pla.insert("Lv".into(), Value::Int(7));
    pla.insert("nickname".into(), Value::Text("ace".into()));
    let mut inherit = Record::new();
    for key in MIGRATE_INHERIT_KEYS {
        inherit.insert(key.to_string(), Value::Int(3));
    }
    inherit.insert("nick".to_string(), Value::Text("a=b%c\nd".into()));
    inherit.insert("autoplay".to_string(), Value::Flag(true));
    Replay {
        inherit,
        start_state: ReplayStartState {
            data_version: 10,
            pla,
            tables,
            viewer_env: Record::new(),
            run_accum: Record::new(),
        },
        body: b"recorded-body-bytes".to_vec(),
    }
}

#[test]
fn replay_round_trip_with_full_inherit_set() {
    let replay = sample_replay();
    let gz = encode_replay(&replay).unwrap();
    let back = decode_replay(&gz).unwrap();
    assert_eq!(back, replay);
    assert_eq!(back.body_id(), replay.body_id());
}

#[test]
fn replay_names_follow_the_census_shapes() {
    assert_eq!(
        replay_rotation_name(3, "20261220_051500").unwrap(),
        "s03_20261220_051500.detreplay.gz"
    );
    assert_eq!(
        replay_rotation_name(20, "20261220_051500").unwrap(),
        "mushoku_20261220_051500.detreplay.gz"
    );
    assert_eq!(
        replay_best_name(3, BestKind::Time).unwrap(),
        "best_s03_time.detreplay.gz"
    );
    assert_eq!(
        replay_best_name(3, BestKind::Acme).unwrap(),
        "best_s03_acme.detreplay.gz"
    );
    assert_eq!(
        replay_best_name(20, BestKind::Best).unwrap(),
        "best_mushoku.detreplay.gz"
    );
    assert!(replay_best_name(20, BestKind::Time).is_err());
    assert!(replay_best_name(3, BestKind::Best).is_err());
    assert!(replay_rotation_name(3, "not-a-stamp").is_err());
}

#[test]
fn retention_prune_keeps_newest_per_stage() {
    let mut names: Vec<String> = (0..8)
        .map(|i| format!("s03_2026122{i}_010000.detreplay.gz"))
        .collect();
    names.push("best_s03_time.detreplay.gz".into());
    names.push("s07_20261220_010000.detreplay.gz".into());
    let doomed = retention_prune(&names, REPLAY_KEEP);
    assert_eq!(doomed.len(), 3, "8 rotation files, keep 5");
    assert!(doomed.iter().all(|n| n.starts_with("s03_")));
    assert!(!doomed.contains(&"s03_20261227_010000.detreplay.gz".to_string()));
    assert_eq!(REPLAY_KEEP, 5);
    assert_eq!(REPLAY_KEEP_SHARED, 10);
}

#[test]
fn retention_enforced_on_disk() {
    let dir = temp_dir("retention");
    for i in 0..7 {
        fs::write(
            dir.join(format!("s03_2026122{i}_010000.detreplay.gz")),
            b"x",
        )
        .unwrap();
    }
    let removed = enforce_replay_retention(&dir, REPLAY_KEEP).unwrap();
    assert_eq!(removed.len(), 2);
    let remaining = fs::read_dir(&dir).unwrap().count();
    assert_eq!(remaining, 5);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn viewer_env_collects_the_known_keys() {
    let mut pla = Record::new();
    pla.insert("sound".into(), Value::Int(1));
    pla.insert("nickname".into(), Value::Text("ace".into()));
    pla.insert("Lv".into(), Value::Int(7));
    let env = viewer_env_from_pla(&pla);
    assert_eq!(env.len(), 2);
    assert!(env.contains_key("sound"));
    assert!(!env.contains_key("Lv"));
}

// ---------------------------------------------------------------
// Validation: autoplay + DetChecksum, share index, backup
// ---------------------------------------------------------------

#[test]
fn autoplay_surface_constants() {
    assert_eq!(AUTOPLAY_FILES.len(), 10);
    assert!(AUTOPLAY_FILES.contains(&"event.log"));
    assert!(AUTOPLAY_FILES.contains(&"config.json"));
    let dir = autoplay_dir(PathBuf::from("/game/Magi-Iki_Data").as_path());
    assert_eq!(dir, PathBuf::from("/game/.autoplay"));
}

#[test]
fn det_lines_carry_the_enumerated_fields() {
    let sample = DetChecksumSample {
        player_pos: (12.34567, -3.0),
        active_enemies: 4,
        enemy_pos_hash: 987,
        sum_hp: 1234,
        sum_attack_wait: 55,
        rng_state_raw: 42,
        field_loop_counter: 1.5,
        acme_exp: 77,
        break_counter: 2,
    };
    assert_eq!(
        sample.to_line(),
        "DET_CHECKSUM pos=12.3457,-3.0000 enemies=4 ehash=987 sum_hp=1234 \
         sum_wait=55 rng=42 loop=1.500000 acme_exp=77 breaks=2"
    );
    assert_eq!(
        det_beat_line(9, 123.45678, "bgm01"),
        "DET_BEAT index=9 time=123.4568 id=bgm01"
    );
    assert_eq!(det_hole_line(0b1011), "DET_HOLE state=11");
}

#[test]
fn share_index_round_trip_and_names() {
    let entries = vec![ShareIndexEntry {
        file: "s03_20261220_051500.detreplay.gz".into(),
        replay_ver: REPLAY_VERSION,
        body_id: "abc123".into(),
    }];
    let json = share_index_json(&entries);
    assert_eq!(parse_share_index(&json).unwrap(), entries);
    assert_eq!(share_index_fallback_name(3), "replay_share_index_v3.json");
    assert_eq!(download_part_name("a.detreplay.gz"), "a.detreplay.gz.part");
    assert_eq!(
        upload_staging_name(639029664000000000),
        "replay_share_upload_639029664000000000.detreplay.gz"
    );
}

#[test]
fn share_markers_write_and_read_back() {
    let dir = temp_dir("markers");
    assert!(!share_marker_present(&dir, ShareMarker::FeedbackSent));
    write_share_marker(&dir, ShareMarker::FeedbackSent).unwrap();
    assert!(share_marker_present(&dir, ShareMarker::FeedbackSent));
    assert!(!share_marker_present(&dir, ShareMarker::BorrowSent));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn external_backup_rotates_and_excludes_run() {
    let slot = temp_dir("backup-slot");
    let state = GameState::new();
    let mut with_run = state.clone();
    let mut run = Record::new();
    run.insert("floor".into(), Value::Int(3));
    with_run.run = Some(run);
    write_save(&slot, &with_run).unwrap();
    assert!(slot.join("Run.dat").exists());

    let parent = temp_dir("backup-parent");
    // Clean slot: no backup.
    assert_eq!(
        external_backup(&slot, &parent, false, false, None).unwrap(),
        BackupOutcome::SkippedClean
    );
    // Too soon: no backup.
    assert_eq!(
        external_backup(&slot, &parent, false, true, Some(30)).unwrap(),
        BackupOutcome::SkippedTooSoon
    );
    // Dirty and due: backup lands, Run.dat excluded.
    let outcome = external_backup(&slot, &parent, false, true, None).unwrap();
    let latest = match outcome {
        BackupOutcome::Done(p) => p,
        other => panic!("expected Done, got {other:?}"),
    };
    assert!(latest.join("Sys.dat").exists());
    assert!(!latest.join("Run.dat").exists());
    // A second due backup rotates without leaving staging dirs.
    let outcome2 = external_backup(&slot, &parent, false, true, Some(3600)).unwrap();
    assert!(matches!(outcome2, BackupOutcome::Done(_)));
    let root = parent.join("SaveBackup");
    assert!(root.join("latest").exists());
    assert!(!root.join("_tmp").exists());
    assert!(!root.join("_old").exists());
    let _ = fs::remove_dir_all(&slot);
    let _ = fs::remove_dir_all(&parent);
}

// ---------------------------------------------------------------
// Adversarial
// ---------------------------------------------------------------

#[test]
fn version_below_span_refused_by_name() {
    let e = check_version_span(23).unwrap_err();
    assert!(
        e.message.contains("23") && e.message.contains("below"),
        "{e}"
    );
    let mut state = GameState::new();
    set_sys_ver(&mut state, 23);
    let e = migrate_to_0551(&mut state).unwrap_err();
    assert!(e.message.contains("below"), "{e}");
}

#[test]
fn version_above_span_refused_by_name() {
    let e = check_version_span(43).unwrap_err();
    assert!(
        e.message.contains("43") && e.message.contains("above"),
        "{e}"
    );
    // And through the disk path: a v43 slot loads at the
    // baseline layer but the migrate entry point refuses it.
    let slot = temp_dir("v43");
    let mut state = GameState::new();
    set_sys_ver(&mut state, 43);
    write_save(&slot, &state).unwrap();
    let e = load_and_migrate(&slot).unwrap_err();
    assert!(e.message.contains("above"), "{e}");
    let _ = fs::remove_dir_all(&slot);
}

#[test]
fn truncated_save_fails_load() {
    let slot = temp_dir("truncated");
    let mut state = GameState::new();
    migrate_to_0551(&mut state).unwrap();
    write_save(&slot, &state).unwrap();
    let pla_path = slot.join("Pla42_1.dat");
    let bytes = fs::read(&pla_path).unwrap();
    fs::write(&pla_path, &bytes[..bytes.len() / 2]).unwrap();
    assert!(load_save(&slot).is_err());
    let _ = fs::remove_dir_all(&slot);
}

#[test]
fn replay_truncated_gzip_refused() {
    let gz = encode_replay(&sample_replay()).unwrap();
    let cut = &gz[..gz.len() / 2];
    assert!(decode_replay(cut).is_err());
}

#[test]
fn replay_wrong_version_refused_by_name() {
    use torogao_maji_iki_core::save::gzip_compress;
    for (ver, word) in [(33, "below"), (35, "newer")] {
        let text = format!("MJREPLAY1\nreplay_version={ver}\nbody_id=x\nstart_state=\nbody=\n");
        let gz = gzip_compress(text.as_bytes());
        let e = decode_replay(&gz).unwrap_err();
        assert!(
            e.message.contains(word) && e.message.contains("34"),
            "ver {ver}: {e}"
        );
    }
}

#[test]
fn replay_wrong_version_with_valid_blob_refused_by_name() {
    use torogao_maji_iki_core::save::{gzip_compress, gzip_decompress};
    let real = encode_replay(&sample_replay()).unwrap();
    let text = String::from_utf8(gzip_decompress(&real).unwrap()).unwrap();
    let older = text.replacen("replay_version=34", "replay_version=33", 1);
    assert_ne!(older, text);
    let gz = gzip_compress(older.as_bytes());
    let e = decode_replay(&gz).unwrap_err();
    assert!(
        e.message.contains("below") && e.message.contains("34"),
        "{e}"
    );
}

#[test]
fn replay_current_version_garbage_blob_refused_as_blob() {
    use torogao_maji_iki_core::save::gzip_compress;
    // "AAAA" is base64 for three zero bytes: too short for even
    // the blob's data_version word, so the blob parse error --
    // not a version refusal -- is the correct refusal at v34.
    let text = "MJREPLAY1\nreplay_version=34\nbody_id=x\nstart_state=AAAA\nbody=\n";
    let gz = gzip_compress(text.as_bytes());
    let e = decode_replay(&gz).unwrap_err();
    assert!(
        e.message.contains("unexpected end of replay start state"),
        "{e}"
    );
}

#[test]
fn replay_body_id_mismatch_refused() {
    use torogao_maji_iki_core::save::{gzip_compress, gzip_decompress};
    let replay = sample_replay();
    let real = encode_replay(&replay).unwrap();
    let text = String::from_utf8(gzip_decompress(&real).unwrap()).unwrap();
    // Forge the header: claim a body id that is not the body's.
    let forged = text.replacen(&format!("body_id={}", replay.body_id()), "body_id=0000", 1);
    let gz2 = gzip_compress(forged.as_bytes());
    let e = decode_replay(&gz2).unwrap_err();
    assert!(e.message.contains("body id mismatch"), "{e}");
}

#[test]
fn playlog_unknown_field_refused_by_name() {
    let e = PlayLogRow::parse("v=1;t=2;boot=3;in=1/2/3/4;last=20261220;x=9").unwrap_err();
    assert!(e.message.contains("\"x\""), "{e}");
    let e = PlayLogRow::parse("v=1;t=2;boot=3;in=1/2/3;last=20261220").unwrap_err();
    assert!(e.message.contains("in"), "{e}");
}

#[test]
fn share_index_wrong_version_refused_by_name() {
    let json = "{\"entries\":[{\"file\":\"a.detreplay.gz\",\"replay_ver\":33,\"body_id\":\"x\"}]}";
    let e = parse_share_index(json).unwrap_err();
    assert!(e.message.contains("33"), "{e}");
}

#[test]
fn replay_missing_table_refused_by_name() {
    let mut replay = sample_replay();
    replay.start_state.tables.remove(&Category::KinStock);
    let e = encode_replay(&replay).unwrap_err();
    assert!(e.message.contains("KinStock"), "{e}");
}
