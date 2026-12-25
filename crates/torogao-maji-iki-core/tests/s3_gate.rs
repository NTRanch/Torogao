//! S3 gate battery: the real gate, run against the adopted
//! 0.551 CSV tables and the save system.
//!
//! CSV gate: set `MAJI_IKI_CSV_DIR` to the directory holding the
//! 18 completed tables (default: the tracked fixtures at
//! `tests/fixtures/csv` in this crate — the adopted 0.551 set
//! with the S5 EN completion carried forward and the ZH columns
//! completed by the identical method, CG-5 2026-12-25; see
//! `tests/fixtures/README.md`). Every file must load
//! schema-clean with its censused row count; the corpus total
//! must be 6,935 data rows and both the JA-present/EN-empty and
//! the JA-present/ZH-empty cell counts must be zero.
//!
//! Save battery: round-trip identity, backup-generation recovery
//! on a corrupted primary, and slot archive export/import
//! identity are covered by the `save` unit tests; this file adds
//! the CSV accounting so one `cargo test` run reports both halves
//! of the gate.

use std::path::PathBuf;
use torogao_maji_iki_core::data::{FileId, load_tables};
use torogao_maji_iki_core::save::{
    GameState, SlotInfo, Value, archive_slot, export_gzip, import_gzip, list_slots, load_save,
    slot_info, swap_slots, write_save,
};

fn csv_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("MAJI_IKI_CSV_DIR") {
        return PathBuf::from(dir);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/csv")
}

#[test]
fn s3_gate_csv_corpus_accounts_6935_rows() {
    let dir = csv_dir();
    let tables = load_tables(&dir).unwrap_or_else(|e| {
        panic!("CSV gate failed loading {}: {e}", dir.display());
    });
    let mut total = 0usize;
    for id in FileId::ALL {
        let n = tables.row_count(id);
        assert_eq!(
            n,
            id.expected_rows(),
            "row accounting for {}",
            id.file_name()
        );
        total += n;
        println!("gate csv {}: {} rows", id.file_name(), n);
    }
    assert_eq!(total, 6935);
    assert_eq!(tables.total_rows(), 6935);
    assert_eq!(
        tables.ja_present_en_empty_cells(),
        0,
        "completed tables must have no JA-present/EN-empty cells"
    );
    assert_eq!(
        tables.ja_present_zh_empty_cells(),
        0,
        "completed tables must have no JA-present/ZH-empty cells"
    );
    println!("gate csv total: {total} data rows, schema-clean");
}

#[test]
fn s3_gate_save_battery_counts() {
    // Battery accounting: each scenario below is one case; the
    // counts are asserted, not merely printed.
    let mut cases = 0usize;

    let root = std::env::temp_dir().join(format!("maji-iki-s3-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let mut state = GameState::new();
    if let Some(torogao_maji_iki_core::save::CategoryData::Record(pla)) = state
        .categories
        .get_mut(&torogao_maji_iki_core::save::Category::Pla)
    {
        pla.insert("loop_counter".into(), Value::Int(2));
        pla.insert("loop_day".into(), Value::Int(5));
        pla.insert("Lv".into(), Value::Int(20));
        pla.insert("Inmon_Lv".into(), Value::Int(6));
    }

    // Case 1: write/load/verify identity across all 12 categories.
    let slot = root.join("Gate");
    write_save(&slot, &state).unwrap();
    cases += 1;
    let loaded = load_save(&slot).unwrap();
    assert_eq!(loaded.state, state);
    cases += 1;
    let info: SlotInfo = slot_info(&slot).unwrap();
    assert_eq!(
        (info.loop_count, info.loop_day, info.pla_lv, info.inmon_lv),
        (2, 5, 20, 6)
    );
    cases += 1;

    // Case 2: GZip slot archive export/import identity.
    let gz = root.join("gate.gz");
    export_gzip(&slot, &gz).unwrap();
    let restored = root.join("Restored");
    import_gzip(&gz, &restored).unwrap();
    assert_eq!(load_save(&restored).unwrap().state, state);
    cases += 1;

    // Case 3: archive + swap keep identities.
    let archived = archive_slot(&slot).unwrap();
    assert_eq!(load_save(&archived).unwrap().state, state);
    cases += 1;
    let other = root.join("Other");
    write_save(&other, &GameState::new()).unwrap();
    swap_slots(&slot, &other).unwrap();
    assert_eq!(load_save(&other).unwrap().state, state);
    cases += 1;

    let slots = list_slots(&root).unwrap();
    assert!(slots.iter().any(|s| s.name == "Other" && s.loop_count == 2));
    cases += 1;

    println!("gate save battery: {cases} cases passed");
    assert_eq!(cases, 7);
    let _ = std::fs::remove_dir_all(&root);
}
