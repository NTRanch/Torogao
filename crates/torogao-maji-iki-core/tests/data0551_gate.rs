//! CG-5/CG-6 gate battery (2026-12-25): the 0.551 adoption gate.
//!
//! CG-5a: the tracked fixtures are the adopted 0.551 text set.
//! Per-table row counts reconcile 0.470 -> 0.551 (5,273 -> 6,935
//! data rows), the adopted-set cell census is exact (15,615
//! JA-present cells, zero EN gaps, zero ZH gaps), and every
//! fixture file is pinned by SHA-256 so the fixtures cannot
//! drift from the adopted set without this gate failing.
//!
//! CG-5b: the ZH columns were completed by the identical S5
//! method as the EN completion; the zero-ZH-gap assertion in the
//! cell census is its gate.
//!
//! CG-6: the hardcoded-text table (scene-embedded strings from
//! level0 + sharedassets0.assets) loads with its censused counts
//! per source and class, and its source-reconciled spot rows
//! match the extraction of record.

use std::path::PathBuf;
use torogao_maji_iki_core::data::{
    FileId, HARDCODED_TEXT_FILE, HARDCODED_TEXT_ROWS, load_hardcoded_text, parse_csv,
};
use torogao_maji_iki_core::save::sha256_hex;

fn csv_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("MAJI_IKI_CSV_DIR") {
        return PathBuf::from(dir);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/csv")
}

/// The hardcoded-text fixture lives outside `csv_dir`: the prove
/// gate's declared asset population is exactly the 18 census CSV
/// tables plus the 9 S1 documents, and its on-disk enumeration
/// must keep agreeing with that declaration.
fn hardcoded_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hardcoded")
}

/// (file, data rows in the 0.470 set, data rows in the 0.551 set).
const ROW_DELTAS: [(FileId, usize, usize); 18] = [
    (FileId::Adv, 675, 921),
    (FileId::Fadv, 484, 772),
    (FileId::Handbook, 176, 308),
    (FileId::KabeMes, 9, 9),
    (FileId::LocalText, 442, 739),
    (FileId::LvupSkillEichi, 11, 11),
    (FileId::LvupSkillFetish, 11, 12),
    (FileId::LvupSkillHands, 37, 40),
    (FileId::LvupSkillKaiseki, 13, 15),
    (FileId::LvupSkillKinshoko, 52, 55),
    (FileId::LvupSkillMap, 19, 19),
    (FileId::LvupSkillMenu, 320, 378),
    (FileId::LvupSkillNyuyoku, 7, 7),
    (FileId::LvupSkillSeiko, 10, 10),
    (FileId::LvupSkillSuimin, 14, 14),
    (FileId::Mes, 199, 373),
    (FileId::Prof, 270, 270),
    (FileId::Sadv, 2524, 2982),
];

/// SHA-256 of every adopted fixture file: the drift pin. Any
/// byte change to a fixture fails this gate; re-pinning requires
/// re-running the CG-5 adoption of record. The hardcoded-text
/// fixture is pinned separately in the CG-6 test below.
const FIXTURE_SHA256: [(&str, &str); 18] = [
    (
        "Adv_Text_csv.csv",
        "676b5611aed61469a48e324b198154fef32a1ca80d81056c3e3cdad61620ae5d",
    ),
    (
        "Fadv_Text_csv.csv",
        "0f077af9f485b46f5d96fd1bb7710113461b0955726c947b5ca84cc8995432a7",
    ),
    (
        "Handbook_Text_csv.csv",
        "d1b2ccde79171411b64f81c7301e935369c4702f80e370a83cbd45121852777f",
    ),
    (
        "KabeMes_Text_csv.csv",
        "24a255f3012cd7b48e19b82d5e334d9812a3b5930e425a5fc9eb71b9ad30fa51",
    ),
    (
        "LocalText_csv.csv",
        "9c0526c6d389480ead0f7e4af648ef640def4d6421740ec726fda6ea8476c635",
    ),
    (
        "LvupSkill_Eichi_Text_csv.csv",
        "9b18b86226ae284652f115cb45943e293b11e1aade869ed05adbce558bcb75a8",
    ),
    (
        "LvupSkill_Fetish_Text_csv.csv",
        "76195131dcaec7d501f547c3c30230e750e136992dce26b220ee24b8fe280e57",
    ),
    (
        "LvupSkill_Hands_Text_csv.csv",
        "11e362961bfbd580c6d0ac6dacb68fc3d9e8564164a6cf1dbee71cbf13eb1549",
    ),
    (
        "LvupSkill_Kaiseki_Text_csv.csv",
        "0ad98703c98e08926bc30197803a901bca896499e3a142c03654f794e98b1393",
    ),
    (
        "LvupSkill_Kinshoko_Text_csv.csv",
        "6aa20c599918e42380c5846fb7c1dcb6cd94b5074c495e1cae68fa7cc0da8ad4",
    ),
    (
        "LvupSkill_Map_Text_csv.csv",
        "1fb28f038013e544a2aadbdb1c0896207d82dff17435e6f0c73fd5abd175b7af",
    ),
    (
        "LvupSkill_Menu_Text_csv.csv",
        "d6f9868eeb7a22b08152b3447f656c8ce5c53e80fb67c6cce7c037de5ef85354",
    ),
    (
        "LvupSkill_Nyuyoku_Text_csv.csv",
        "522bd404786e008463b5be26f0f146e9bfe138a0d59843618c4f187df82be93e",
    ),
    (
        "LvupSkill_Seiko_Text_csv.csv",
        "f8b8cbabfffdc585445aa8208e8b025187b7b1e9f5d55549743d8a2e9de52052",
    ),
    (
        "LvupSkill_Suimin_Text_csv.csv",
        "c544ed49b765e67e418c5bc8c0d9a74f78e479e5007a5973fc2b25effd2cadc4",
    ),
    (
        "Mes_Text_csv.csv",
        "c4e1d5d13809b64ce2dacbe4c3a9768b7a83b4b5910ddf68fb50204a83aa3570",
    ),
    (
        "Prof_Text_csv.csv",
        "83542e3fe5f2b1224849445cf5cd3f081c221eb9a98ba0b8e6c0de301938107f",
    ),
    (
        "Sadv_Text_csv.csv",
        "b410a7e94644a56de367e419446480c01584ad9428197874ef613cf0c581ae12",
    ),
];

#[test]
fn data0551_row_counts_reconcile_0470_to_0551() {
    let (mut total_0470, mut total_0551) = (0usize, 0usize);
    for (id, rows_0470, rows_0551) in ROW_DELTAS {
        assert_eq!(
            id.expected_rows(),
            rows_0551,
            "adopted row count for {}",
            id.file_name()
        );
        total_0470 += rows_0470;
        total_0551 += rows_0551;
        println!(
            "gate delta {}: {rows_0470} -> {rows_0551} rows",
            id.file_name()
        );
    }
    assert_eq!(total_0470, 5273);
    assert_eq!(total_0551, 6935);
    println!("gate delta total: 5273 -> 6935 data rows (+1662 net)");
}

#[test]
fn data0551_cell_census_zero_gaps() {
    let dir = csv_dir();
    let (mut ja_present, mut en_gaps, mut zh_gaps) = (0usize, 0usize, 0usize);
    for id in FileId::ALL {
        let path = dir.join(id.file_name());
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let rows = parse_csv(id.file_name(), &text).unwrap();
        let (header, data) = rows.split_first().expect("header row");
        assert_eq!(data.len(), id.expected_rows(), "{}", id.file_name());
        for (j, col) in header.iter().enumerate() {
            if let Some(base) = col.strip_suffix("_ja") {
                let en_j = header
                    .iter()
                    .position(|c| c == &format!("{base}_en"))
                    .expect("en column");
                let zh_j = header
                    .iter()
                    .position(|c| c == &format!("{base}_zh"))
                    .expect("zh column");
                for row in data {
                    if !row[j].trim().is_empty() {
                        ja_present += 1;
                        if row[en_j].trim().is_empty() {
                            en_gaps += 1;
                        }
                        if row[zh_j].trim().is_empty() {
                            zh_gaps += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(ja_present, 15615, "JA-present cells in the adopted set");
    assert_eq!(en_gaps, 0, "EN gaps in the adopted set");
    assert_eq!(zh_gaps, 0, "ZH gaps in the adopted set");
    println!("gate census: {ja_present} JA-present cells, 0 EN gaps, 0 ZH gaps");
}

#[test]
fn data0551_fixtures_match_pinned_sha256() {
    let dir = csv_dir();
    for (name, expected) in FIXTURE_SHA256 {
        let path = dir.join(name);
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        assert_eq!(sha256_hex(&bytes), expected, "sha256 of fixture {name}");
        println!("gate pin {name}: sha256 verified");
    }
}

#[test]
fn cg6_hardcoded_text_table_census() {
    let dir = hardcoded_dir();
    // Drift pin for the hardcoded-text fixture itself.
    let bytes = std::fs::read(dir.join(HARDCODED_TEXT_FILE)).unwrap();
    assert_eq!(
        sha256_hex(&bytes),
        "27f9242ced9866c9c42c1a07c4e7d2211b56693765912cdd038eb9ae6ae72e03",
        "sha256 of fixture {HARDCODED_TEXT_FILE}"
    );
    let table = load_hardcoded_text(&dir).unwrap_or_else(|e| {
        panic!("hardcoded-text gate failed loading {}: {e}", dir.display());
    });
    assert_eq!(table.len(), HARDCODED_TEXT_ROWS);
    // Per-source census of record (CG-6 extraction, 2026-12-25).
    assert_eq!(table.count("level0", "GameObject"), 2119);
    assert_eq!(table.count("level0", "TextMesh"), 554);
    assert_eq!(table.count("level0", "BigChara"), 384);
    assert_eq!(
        table.count("level0", "UnityEngine.EventSystems.StandaloneInputModule"),
        4
    );
    assert_eq!(table.count("sharedassets0.assets", "GameObject"), 146);
    assert_eq!(table.count("sharedassets0.assets", "TextMesh"), 25);
    let shared_mb = table
        .rows
        .iter()
        .filter(|r| {
            r.source_file == "sharedassets0.assets"
                && r.class != "GameObject"
                && r.class != "TextMesh"
        })
        .count();
    assert_eq!(shared_mb, 0, "sharedassets0.assets MonoBehaviour leaves");
    // Source-reconciled spot rows from the extraction of record.
    assert_eq!(
        table.get("level0", 7177, "m_Text"),
        Some("ソフィア魔法学園"),
        "Alina profile school name, TextMesh 7177"
    );
    assert_eq!(
        table.get("level0", 574, "m_Name"),
        Some("MenuTouch3(挿入用)"),
        "GameObject 574 name"
    );
    assert_eq!(
        table.get("level0", 8532, "AegiMes[0]"),
        Some("あっ♡"),
        "BigChara 8532 first AegiMes leaf"
    );
    println!(
        "gate cg6: {} hardcoded strings censused from {}",
        table.len(),
        HARDCODED_TEXT_FILE
    );
}
