//! S5 gate: cell-level manifest diff over the shipped text
//! tables, proven from the tables themselves (estate pattern:
//! counts are derived by the loader, never restated by hand).
//!
//! Expected reconciliation (census + translation + review of
//! record): dialogue 731 cells = (a) 202 + (b) 469 + (c) 27 +
//! (d) 33; source-present (CN) 671, all EN-filled: 469
//! translated + 202 class-(a), of which 87 carry review
//! replacements and 115 stand as shipped (incl. the 11
//! keep-with-note cells); class-(d) 33 ship with EN present;
//! class-(c) 27 stay empty in all languages. Localization
//! loads 1,368 shipped rows + 3 build-added Evt rows.

use torogao_hypnosis::core::data::{DialogueTable, EnOrigin, Language, LocalizationTable};

const LOCALIZATION_TSV: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/data/text/localization.tsv"
));
const DIALOGUE_TSV: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/data/dialogue/dialogue.tsv"
));

fn localization() -> LocalizationTable {
    LocalizationTable::from_tsv(LOCALIZATION_TSV).expect("localization.tsv parses")
}

fn dialogue() -> DialogueTable {
    DialogueTable::from_tsv(DIALOGUE_TSV).expect("dialogue.tsv parses")
}

#[test]
fn localization_loads_1368_shipped_plus_3_build_added() {
    let table = localization();
    assert_eq!(table.len(), 1371);
    assert_eq!(table.rows().iter().filter(|r| !r.build_added).count(), 1368);
    assert_eq!(table.rows().iter().filter(|r| r.build_added).count(), 3);
    // Every shipped row is complete in all five languages.
    for row in table.rows().iter().filter(|r| !r.build_added) {
        for lang in [
            Language::Cn,
            Language::En,
            Language::Jp,
            Language::Hk,
            Language::Kr,
        ] {
            assert!(
                !row.text.get(lang).trim().is_empty(),
                "shipped row {} empty in {lang:?}",
                row.id
            );
        }
    }
    // The build-added Evt rows (ChatHouseWife option keys).
    assert_eq!(table.get("Evt1", Language::En), Some("Event 1"));
    assert_eq!(table.get("Evt2", Language::En), Some("Event 2"));
    assert_eq!(table.get("Evt3", Language::En), Some("Event 3"));
    assert_eq!(table.get("Evt1", Language::Cn), Some("事件1"));
    assert!(table.row("Evt2").unwrap().build_added);
}

#[test]
fn localization_decoding_is_correct_on_sampled_rows() {
    // Proof the UTF-16 decoding is right: CJK cells are the
    // semantically exact counterparts of the EN cell, not the
    // extraction export's '?'-mangled mojibake.
    let table = localization();
    assert_eq!(table.get("ShenMiShangDIan", Language::Cn), Some("神秘商店"));
    assert_eq!(table.get("ShenMiShangDIan", Language::Jp), Some("謎の店"));
    assert_eq!(
        table.get("ShenMiShangDIan", Language::Kr),
        Some("신비한 상점")
    );
    assert_eq!(
        table.get("ShenMiShangDIan", Language::En),
        Some("Mystery shop")
    );
    assert_eq!(table.get("ItemShop", Language::Cn), Some("道具店"));
    assert_eq!(table.get("ItemShop", Language::Jp), Some("小道具屋"));
    // Simplified vs traditional told apart on a differing pair.
    assert_eq!(table.get("MyLoveHouse", Language::Cn), Some("我的房间"));
    assert_eq!(table.get("MyLoveHouse", Language::Hk), Some("我的房間"));
    // No cell in the whole table carries the export artefact.
    for row in table.rows() {
        for lang in [Language::Cn, Language::Jp, Language::Hk, Language::Kr] {
            assert!(
                !row.text.get(lang).contains('\u{fffd}'),
                "row {} has replacement chars in {lang:?}",
                row.id
            );
        }
    }
}

#[test]
fn dialogue_population_reconciles_with_the_census() {
    let table = dialogue();
    assert_eq!(table.len(), 731);
    let count = |class: char| table.cells().iter().filter(|c| c.class == class).count();
    assert_eq!(count('a'), 202);
    assert_eq!(count('b'), 469);
    assert_eq!(count('c'), 27);
    assert_eq!(count('d'), 33);
    // Node identity is unique: (graph, node file) keys the table.
    let mut keys: Vec<(&str, &str)> = table
        .cells()
        .iter()
        .map(|c| (c.graph.as_str(), c.node_file.as_str()))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), 731);
}

#[test]
fn dialogue_en_fill_is_671_of_671_with_review_folded_in() {
    let table = dialogue();
    assert_eq!(table.source_present_count(), 671);
    assert_eq!(table.en_filled_source_present_count(), 671);
    let origin = |o: EnOrigin| table.cells().iter().filter(|c| c.en_origin == o).count();
    // Every translation entry consumed exactly once: 469 cells.
    assert_eq!(origin(EnOrigin::Translated), 469);
    // Every review replacement applied exactly once: 87 cells.
    assert_eq!(origin(EnOrigin::ReviewReplacement), 87);
    // Class-(a) shipped keeps: 202 - 87 = 115 (incl. 11 noted).
    assert_eq!(
        table
            .cells()
            .iter()
            .filter(|c| c.class == 'a' && c.en_origin == EnOrigin::Shipped)
            .count(),
        115
    );
    // Class-(d) ships with EN present in all 33 cells.
    assert_eq!(
        table
            .cells()
            .iter()
            .filter(|c| c.class == 'd' && !c.text.en.trim().is_empty())
            .count(),
        33
    );
    // No source-present cell ships with an empty EN.
    for cell in table.cells() {
        if !cell.text.cn.trim().is_empty() {
            assert!(
                !cell.text.en.trim().is_empty(),
                "source-present cell {} ships empty EN",
                cell.node_file
            );
        }
    }
}

#[test]
fn dialogue_structurally_empty_cells_were_not_filled() {
    let table = dialogue();
    let class_c: Vec<_> = table.cells().iter().filter(|c| c.class == 'c').collect();
    assert_eq!(class_c.len(), 27);
    for cell in class_c {
        assert!(
            cell.text.is_empty_all(),
            "class-(c) cell {} was filled",
            cell.node_file
        );
        assert_eq!(cell.en_origin, EnOrigin::None);
    }
}

#[test]
fn dialogue_spot_checks_translation_and_replacement() {
    let table = dialogue();
    // A translated class-(b) cell (BossGirl, from the manifest).
    let cell = table
        .get(
            "ChatBossGirl1级催眠#daf14f92",
            "daf14f923bea770699f0cbd66ba0792c.je__-2617079717281379991.json",
        )
        .expect("translated cell present");
    assert_eq!(cell.class, 'b');
    assert_eq!(cell.en_origin, EnOrigin::Translated);
    assert_eq!(cell.text.en, "This keeps happening to me at work lately.");
    // A review-replaced class-(a) cell (Fboy placeholder junk).
    let cell = table
        .get(
            "ChatFboy在家门口",
            "475dbbecd1b7f545d2081d0eb5e082b9.je__7260192767914712729.json",
        )
        .expect("replaced cell present");
    assert_eq!(cell.class, 'a');
    assert_eq!(cell.en_origin, EnOrigin::ReviewReplacement);
    assert_eq!(cell.text.en, "Already spoken today");
    // The two stamped strings the review hunted: every
    // class-(a) instance was replaced (they mismatched the CN
    // source). They survive only where they genuinely translate
    // the source of record — the "Cousin…" line in class-(d)
    // cells, whose HK/JP/KR siblings carry exactly that line,
    // and "Exercise…" cells whose CN is that very sentence —
    // always as shipped text, never as a translation or a
    // replacement product.
    for cell in table.cells() {
        if cell
            .text
            .en
            .starts_with("Cousin had a very comfortable look")
        {
            assert_eq!(
                cell.class, 'd',
                "Cousin line survives outside class (d): {}",
                cell.node_file
            );
            assert_eq!(cell.en_origin, EnOrigin::Shipped);
        }
        if cell.text.en.trim() == "Exercise Can Contribute to Your Health" {
            assert_eq!(cell.en_origin, EnOrigin::Shipped);
        }
    }
}
