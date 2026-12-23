//! End-to-end fixture test: build a miniature seat (tiny wolfparse
//! output, tiny dictionaries, a two-block Text file, a nine-file
//! game tree with a Phase 1 manifest), convert it twice, and
//! require byte-identical outputs; then verify, then corrupt the
//! bundle and require verify to fail.

use std::path::{Path, PathBuf};
use std::process::Command as ProcCommand;

use lanhua_data::model::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn envelope(source_file: &str, data: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "format": "fixture",
        "source_file": source_file,
        "source_len": 0,
        "stats": {"strings": 0},
        "data": data,
    }))
    .unwrap()
}

fn byte_stats() -> ByteStats {
    ByteStats {
        distinct: 0,
        entropy_milli: 0,
        len: 0,
        max: 0,
        min: 0,
        prefix_hex: String::new(),
        sha256: String::new(),
        zero_count: 0,
    }
}

fn fixture_db() -> Database {
    Database {
        layout: "pro".to_string(),
        types: vec![DbType {
            field_info: vec![1000, 2000],
            note: None,
            records: vec![
                DbRecord {
                    ints: vec![7],
                    strings: vec!["テスト".to_string()],
                },
                DbRecord {
                    ints: vec![0],
                    strings: vec![String::new()],
                },
            ],
            separator: Some(-2),
            unknown1: Some(0),
        }],
        utf8_flag: 85,
        version: 196,
    }
}

fn fixture_project() -> ProjectFile {
    ProjectFile {
        layout: "pro".to_string(),
        types: vec![ProjectType {
            name: "種別".to_string(),
            field_names: vec!["数値".to_string(), "名前".to_string()],
            data_names: vec!["甲".to_string(), "乙".to_string()],
            description: String::new(),
            field_type_list: vec![0, 1],
            unknown1: vec![],
            string_args: vec![vec![], vec![]],
            args: vec![vec![], vec![]],
            defaults: vec![0, 0],
        }],
    }
}

fn build_seat(root: &Path) {
    let out = root.join("wolfparse/out");
    for db in DB_ORDER {
        write(
            &out.join(format!("{db}.dat.json")),
            &envelope(
                &format!("{db}.dat"),
                serde_json::to_value(fixture_db()).unwrap(),
            ),
        );
        write(
            &out.join(format!("{db}.project.json")),
            &envelope(
                &format!("{db}.project"),
                serde_json::to_value(fixture_project()).unwrap(),
            ),
        );
    }
    let ce = CommonEvents {
        events: vec![CeEvent {
            byte_array: vec![],
            commands: vec![
                Command {
                    args: vec![],
                    code: 0,
                    indent: 0,
                    route: None,
                    strings: vec![],
                    v35_extra: vec![],
                },
                Command {
                    args: vec![1],
                    code: 121,
                    indent: 0,
                    route: None,
                    strings: vec![],
                    v35_extra: vec![],
                },
            ],
            description: String::new(),
            fixed_strings: vec![],
            id: 0,
            int_arrays: vec![],
            name: "テスト".to_string(),
            string_after: String::new(),
            string_arrays: vec![],
            strings1: vec!["引数".to_string()],
            tail_extra: ("戻り値".to_string(), 50),
            unknown11: String::new(),
            unknown_a: vec![],
            unknown_b: vec![],
            unknown_c: vec![],
        }],
        terminator: 146,
        utf8_flag: 85,
        version: 204,
    };
    write(
        &out.join("CommonEvent.dat.json"),
        &envelope("CommonEvent.dat", serde_json::to_value(&ce).unwrap()),
    );
    let map = MapData {
        events: vec![MapEvent {
            id: 0,
            name: "初期".to_string(),
            pages: vec![MapPage {
                collision_height: 0,
                collision_width: 0,
                commands: vec![Command {
                    args: vec![],
                    code: 0,
                    indent: 0,
                    route: None,
                    strings: vec![],
                    v35_extra: vec![],
                }],
                conditions: vec![0; 37],
                features: 0,
                flags: 0,
                graphic: String::new(),
                graphic_direction: 2,
                graphic_frame: 1,
                graphic_opacity: 255,
                graphic_render_mode: 0,
                movement: vec![3, 3, 3, 0],
                page_transfer: None,
                route: vec![],
                route_flags: 0,
                shadow_graphic_num: 0,
                unknown1: 0,
            }],
            x: 1,
            y: 2,
        }],
        header_flag: 105,
        height: 2,
        layer_count: 1,
        name: "マップ".to_string(),
        tiles: Some(vec![1, 2, 3, 4]),
        tileset_id: 0,
        unknown_v35: Some(5),
        utf8_flag: 85,
        version: 103,
        width: 2,
    };
    write(
        &out.join("Map000.mps.json"),
        &envelope("Map000.mps", serde_json::to_value(&map).unwrap()),
    );
    let tree = MapTree {
        end_byte: 0,
        nodes: vec![TreeNode { id: 0, parent: -1 }],
        version: 0,
    };
    write(
        &out.join("MapTree.dat.json"),
        &envelope("MapTree.dat", serde_json::to_value(&tree).unwrap()),
    );
    let status = OpenStatus {
        end_byte: 0,
        flags: vec![1, 0],
    };
    write(
        &out.join("MapTreeOpenStatus.dat.json"),
        &envelope(
            "MapTreeOpenStatus.dat",
            serde_json::to_value(&status).unwrap(),
        ),
    );
    let tilesets = TileSets {
        end_byte: 0,
        header_byte: 0,
        header_unknown: 0,
        tilesets: vec![TileSet {
            autotile_graphics: vec![],
            chip_graphic: "MapChip/x.png".to_string(),
            name: "チップ".to_string(),
            tile_attributes: vec![0, 0],
            tile_settings: vec![10, 20],
        }],
    };
    write(
        &out.join("TileSetData.dat.json"),
        &envelope("TileSetData.dat", serde_json::to_value(&tilesets).unwrap()),
    );
    let config = GameConfig {
        decrypt_key: vec![],
        default_pc_graphic: String::new(),
        end_byte: 0,
        file_size_field: 0,
        font_name: String::new(),
        gauge: String::new(),
        int_offset1: 0,
        int_offset2: 0,
        magic_string: String::new(),
        pro_tail: byte_stats(),
        road: String::new(),
        startup_msg: String::new(),
        string14: String::new(),
        string_count: 0,
        sub_fonts: vec![],
        title: "藍華絢濫".to_string(),
        title_msg: String::new(),
        title_plus: String::new(),
        unknown1: vec![],
        unknown_size: 0,
        word_data: vec![],
        word_size: 0,
    };
    write(
        &out.join("Game.dat.json"),
        &envelope("Game.dat", serde_json::to_value(&config).unwrap()),
    );
    let wolf = GameWolf {
        aes_iv_hex: String::new(),
        aes_key_hex: String::new(),
        crypt_version: 0,
        derived_key_hex: String::new(),
        derived_key_len: 0,
        file_len: 0,
        header_hex: String::new(),
        key_len: 0,
        pool: byte_stats(),
        route: String::new(),
        sample_base: 0,
        seed_bytes_hex: String::new(),
        size: 0,
        size_key_bytes_hex: String::new(),
        size_v1: 0,
        size_v2: 0,
        size_v3: 0,
        size_v4: 0,
        stride: 0,
        stride_seed: 0,
        trailing_byte: 0,
    };
    write(
        &out.join("Game.wolf.json"),
        &envelope("Game.wolf", serde_json::to_value(&wolf).unwrap()),
    );

    // Cured Text corpus: one file, one JP block.
    let text = "\u{FEFF}[JP]\r\n本文\r\n[ENG]\r\nBody\r\n";
    write(
        &root.join("translation/Text-cured/Main/test.txt"),
        text.as_bytes(),
    );

    // Game tree + Phase 1 manifest.
    let game = root.join("game");
    let files: [(&str, &[u8]); 9] = [
        ("Data/Picture/a.png", &[1, 2, 3]),
        ("Data/Text/orig.txt", b"orig"),
        ("Data/BasicData/Game.dat", b"dat"),
        ("Data/MapData/Map000.mps", b"mps"),
        ("Data/BasicData.wolf", b"wolf"),
        ("GamePro.exe", b"MZ"),
        ("Save/SystemData.sav", b"sav"),
        ("manual.txt", b"manual"),
        ("Game.ini", b"[Game]"),
    ];
    let mut manifest = String::new();
    for (rel, bytes) in &files {
        write(&game.join(rel), bytes);
        if rel.starts_with("Data/") {
            manifest.push_str(&format!("{}  {}\n", sha256_hex(bytes), rel));
        }
    }
    write(&root.join("extracted-manifest.sha256"), manifest.as_bytes());

    // Dictionaries.
    let dict_dir = root.join("dict");
    let cmd = json!({
        "corpus": {"commands_total": 3, "common_event_commands": 2, "map_page_commands": 1},
        "codes": {"0": {}, "121": {}},
        "route_commands": {},
    });
    write(
        &dict_dir.join("command-dictionary.json"),
        &serde_json::to_vec(&cmd).unwrap(),
    );
    let mut dbs = serde_json::Map::new();
    for db in DB_ORDER {
        dbs.insert(
            db.to_string(),
            json!({"types": [{"id": 0, "record_count": 2, "fields": [
                {"idx": 0, "storage": "int", "storage_ordinal": 0},
                {"idx": 1, "storage": "string", "storage_ordinal": 0},
            ]}]}),
        );
    }
    write(
        &dict_dir.join("database-dictionary.json"),
        &serde_json::to_vec(&json!({"databases": dbs})).unwrap(),
    );

    // Expectations from the fixture's own census.
    let exp = json!({
        "wolfparse_files": 15,
        "db_types": [1, 1, 1, 1],
        "db_records": [2, 2, 2, 2],
        "ce_events": 1,
        "ce_commands": 2,
        "maps": 1,
        "map_events": 1,
        "map_pages": 1,
        "map_commands": 1,
        "tilesets": 1,
        "tiles": 2,
        "text_files": 1,
        "text_jp_blocks": 1,
        "game_tree_files": 9,
        "manifest_entries": 5,
    });
    write(
        &root.join("expectations.json"),
        &serde_json::to_vec(&exp).unwrap(),
    );
}

fn run(bin: &Path, args: &[&str]) -> (bool, String) {
    let out = ProcCommand::new(bin).args(args).output().unwrap();
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[test]
fn mini_fixture_converts_deterministically_and_verifies() {
    let root: PathBuf = std::env::temp_dir().join(format!("lanhua-fixture-{}", std::process::id()));
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    build_seat(&root);
    let bin = Path::new(env!("CARGO_BIN_EXE_lanhua-convert"));
    let seat = root.to_str().unwrap().to_string();
    let dict = root.join("dict").to_str().unwrap().to_string();
    let expect = root.join("expectations.json").to_str().unwrap().to_string();

    let out1 = root.join("out1");
    let out2 = root.join("out2");
    for out in [&out1, &out2] {
        let (ok, log) = run(
            bin,
            &[
                "convert",
                "--seat",
                &seat,
                "--dict-dir",
                &dict,
                "--out",
                out.to_str().unwrap(),
                "--expect",
                &expect,
            ],
        );
        assert!(ok, "convert failed: {log}");
    }
    for name in [
        "lanhua.bundle",
        "lanhua.assets",
        "manifest.json",
        "string-table.jsonl",
    ] {
        let a = std::fs::read(out1.join(name)).unwrap();
        let b = std::fs::read(out2.join(name)).unwrap();
        assert_eq!(a, b, "{name} is not deterministic");
    }

    let (ok, log) = run(
        bin,
        &[
            "verify",
            "--bundle",
            out1.join("lanhua.bundle").to_str().unwrap(),
            "--assets",
            out1.join("lanhua.assets").to_str().unwrap(),
        ],
    );
    assert!(ok, "verify failed: {log}");
    assert!(log.contains("verify OK"), "unexpected verify output: {log}");

    // Corruption must fail verify, not slip through.
    let mut bytes = std::fs::read(out1.join("lanhua.bundle")).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    let bad = root.join("bad.bundle");
    std::fs::write(&bad, &bytes).unwrap();
    let (ok, _) = run(
        bin,
        &[
            "verify",
            "--bundle",
            bad.to_str().unwrap(),
            "--assets",
            out1.join("lanhua.assets").to_str().unwrap(),
        ],
    );
    assert!(!ok, "verify accepted a corrupted bundle");

    std::fs::remove_dir_all(&root).ok();
}
