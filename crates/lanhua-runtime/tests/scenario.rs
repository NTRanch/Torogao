//! Scenario tests for the lanhua runtime: a synthetic corpus in
//! the real corpus's shapes (banked operands, indent grammar,
//! field_info-addressed database cells) exercising the proven
//! command tiers end to end, plus the native save round-trip on
//! the resulting state.
//!
//! The corpus-scale gates (walk over the leg-1 bundle, save
//! round-trip on real walked state) run through the
//! `lanhua-walk` driver on primo; these tests pin the semantics.

use lanhua_data::GameData;
use lanhua_data::bundle::{DictSection, GameSection, MapTreeSection};
use lanhua_data::model::*;
use lanhua_runtime::interp::HaltReason;
use lanhua_runtime::walk::walk;
use lanhua_runtime::{Machine, State, WalkConfig};

fn cmd(code: i64, indent: i64, args: &[i64], strings: &[&str]) -> Command {
    Command {
        args: args.to_vec(),
        code,
        indent,
        route: None,
        strings: strings.iter().map(|s| s.to_string()).collect(),
        v35_extra: vec![],
    }
}

fn ce(id: i64, name: &str, ret: Option<i64>, commands: Vec<Command>) -> CeEvent {
    let mut strings1 = vec![String::new(); 11];
    strings1[0] = "arg0".to_string();
    CeEvent {
        byte_array: vec![],
        commands,
        description: String::new(),
        fixed_strings: vec![],
        id,
        int_arrays: vec![],
        name: name.to_string(),
        string_after: String::new(),
        string_arrays: vec![],
        strings1,
        tail_extra: ("ret".to_string(), ret.unwrap_or(4_294_967_295)),
        unknown11: String::new(),
        unknown_a: vec![],
        unknown_b: vec![],
        unknown_c: vec![],
    }
}

fn project(type_name: &str) -> ProjectFile {
    ProjectFile {
        layout: "test".to_string(),
        types: vec![ProjectType {
            name: type_name.to_string(),
            field_names: vec!["hp".to_string(), "label".to_string()],
            data_names: vec!["row0".to_string(), "row1".to_string()],
            description: String::new(),
            field_type_list: vec![0, 1],
            unknown1: vec![],
            string_args: vec![],
            args: vec![],
            defaults: vec![0, 0],
        }],
    }
}

fn empty_project() -> ProjectFile {
    ProjectFile {
        layout: "test".to_string(),
        types: vec![],
    }
}

fn database(with_rows: bool) -> Database {
    let types = if with_rows {
        vec![DbType {
            field_info: vec![1000, 2000],
            note: None,
            records: vec![
                DbRecord {
                    ints: vec![10],
                    strings: vec!["abc".to_string()],
                },
                DbRecord {
                    ints: vec![20],
                    strings: vec!["def".to_string()],
                },
            ],
            separator: Some(0),
            unknown1: Some(0),
        }]
    } else {
        vec![]
    };
    Database {
        layout: "test".to_string(),
        types,
        utf8_flag: 1,
        version: 100,
    }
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

fn game(events: Vec<CeEvent>) -> GameData {
    let codes: serde_json::Map<String, serde_json::Value> = [
        ("0", "blank line"),
        ("101", "show text"),
        ("111", "conditional branch"),
        ("112", "string conditional branch"),
        ("121", "set variable"),
        ("122", "set string"),
        ("170", "loop start"),
        ("171", "break"),
        ("179", "multi-way branch"),
        ("180", "case marker"),
        ("212", "jump to label"),
        ("213", "label definition"),
        ("250", "database cell read/write"),
        ("300", "call common event"),
        ("401", "branch case marker"),
        ("420", "else marker"),
        ("498", "block end (loop)"),
        ("499", "block end (branch)"),
    ]
    .iter()
    .map(|(k, name)| {
        (
            k.to_string(),
            serde_json::json!({
                "count": 1, "name_en": name, "confidence": "high", "arg_layout": ""
            }),
        )
    })
    .collect();
    GameData {
        meta: BundleMeta {
            format_version: 1,
            title: "scenario".to_string(),
            source_hashes: Default::default(),
            source_stats: Default::default(),
            text_hashes: Default::default(),
            command_dict_sha256: "00".to_string(),
            database_dict_sha256: "11".to_string(),
            counts: CorpusCounts::default(),
            asset_count_packed: 0,
            asset_bytes_packed: 0,
        },
        dict: DictSection {
            command: serde_json::json!({ "codes": codes, "route_commands": {} }),
            database: serde_json::json!({ "databases": {} }),
        },
        projects: vec![
            project("TestType"),
            empty_project(),
            empty_project(),
            empty_project(),
        ],
        databases: vec![
            database(true),
            database(false),
            database(false),
            database(false),
        ],
        common_events: CommonEvents {
            events,
            terminator: 0,
            utf8_flag: 1,
            version: 100,
        },
        maps: vec![],
        map_tree: MapTreeSection {
            tree: MapTree {
                end_byte: 0,
                nodes: vec![],
                version: 0,
            },
            open_status: OpenStatus {
                end_byte: 0,
                flags: vec![],
            },
        },
        tilesets: TileSets {
            end_byte: 0,
            header_byte: 0,
            header_unknown: 0,
            tilesets: vec![],
        },
        game: GameSection {
            config: GameConfig {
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
                title: String::new(),
                title_msg: String::new(),
                title_plus: String::new(),
                unknown1: vec![],
                unknown_size: 0,
                word_data: vec![],
                word_size: 0,
            },
            wolf: GameWolf {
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
            },
        },
        text_files: vec![],
        strings: vec![],
        assets: vec![],
    }
}

fn main_event() -> CeEvent {
    ce(
        0,
        "main",
        None,
        vec![
            // v0 = 10; v0 += 5; v1 = v0; v1 *= 2; v2 = 7; v2 %= 4;
            // v3 = 100; v3 /= 7
            cmd(121, 0, &[2_000_000, 10, 0, 0], &[]),
            cmd(121, 0, &[2_000_000, 5, 0, 256], &[]),
            cmd(121, 0, &[2_000_001, 2_000_000, 0, 0], &[]),
            cmd(121, 0, &[2_000_001, 2, 0, 768], &[]),
            cmd(121, 0, &[2_000_002, 7, 0, 0], &[]),
            cmd(121, 0, &[2_000_002, 4, 0, 1280], &[]),
            cmd(121, 0, &[2_000_003, 100, 0, 0], &[]),
            cmd(121, 0, &[2_000_003, 7, 0, 1024], &[]),
            // if v0 == 15 { v10 = 1 } else { v10 = 2 }
            cmd(111, 0, &[1, 2_000_000, 15, 2], &[]),
            cmd(401, 0, &[1], &[]),
            cmd(121, 1, &[2_000_010, 1, 0, 0], &[]),
            cmd(420, 0, &[0], &[]),
            cmd(121, 1, &[2_000_010, 2, 0, 0], &[]),
            cmd(499, 0, &[], &[]),
            // loop: counter 0..5, sum += counter, break at >= 5
            cmd(121, 0, &[2_000_020, 0, 0, 0], &[]),
            cmd(121, 0, &[2_000_021, 0, 0, 0], &[]),
            cmd(170, 0, &[], &[]),
            cmd(121, 1, &[2_000_020, 1, 0, 256], &[]),
            cmd(121, 1, &[2_000_021, 2_000_020, 0, 256], &[]),
            cmd(111, 1, &[1, 2_000_020, 5, 1], &[]),
            cmd(401, 1, &[1], &[]),
            cmd(171, 2, &[], &[]),
            cmd(499, 1, &[], &[]),
            cmd(498, 0, &[], &[]),
            // switch (v30 = 2) { case 1: v31 = 100; case 2: v31 = 200 }
            cmd(121, 0, &[2_000_030, 2, 0, 0], &[]),
            cmd(179, 0, &[2_000_030], &[]),
            cmd(180, 1, &[1], &[]),
            cmd(121, 1, &[2_000_031, 100, 0, 0], &[]),
            cmd(180, 1, &[2], &[]),
            cmd(121, 1, &[2_000_031, 200, 0, 0], &[]),
            cmd(498, 0, &[], &[]),
            // strings: s0 = "hello"; s0 += " world"; s1 = copy of s0
            cmd(122, 0, &[3_000_000, 0], &["hello"]),
            cmd(122, 0, &[3_000_000, 256], &[" world"]),
            cmd(122, 0, &[3_000_001, 0, 3_000_000], &[]),
            // if s0 == "hello world" { v40 = 1 }
            cmd(112, 0, &[1, 3_000_000], &["hello world"]),
            cmd(401, 0, &[1], &[]),
            cmd(121, 1, &[2_000_040, 1, 0, 0], &[]),
            cmd(499, 0, &[], &[]),
            // call callee(7); return lands in self[3]; v50 = self[3]
            cmd(300, 0, &[0, 7], &["callee"]),
            cmd(121, 0, &[2_000_050, 1_100_003, 0, 0], &[]),
            // DB write with a literal: TestType row1.hp = 42
            cmd(250, 0, &[0, 1, 0, 0, 42], &["", "TestType", "", "hp"]),
        ],
    )
}

fn callee_event() -> CeEvent {
    ce(
        1,
        "callee",
        Some(3),
        vec![
            // self[3] += self[0]  (the argument)
            cmd(121, 0, &[1_100_003, 1_100_000, 0, 256], &[]),
            cmd(121, 0, &[1_100_004, 5, 0, 0], &[]),
        ],
    )
}

fn scenario_machine() -> Machine {
    let stubber = ce(
        2,
        "stubber",
        None,
        vec![
            cmd(121, 0, &[2_000_060, 1, 0, 0], &[]),
            // value operand is an address -> direction unresolved stub
            cmd(
                250,
                0,
                &[0, 0, 0, 0, 2_000_000],
                &["", "TestType", "", "hp"],
            ),
            cmd(121, 0, &[2_000_060, 2, 0, 0], &[]),
        ],
    );
    let jumper = ce(
        3,
        "jumper",
        None,
        vec![
            cmd(212, 0, &[], &["target"]),
            cmd(121, 0, &[2_000_070, 1, 0, 0], &[]),
            cmd(213, 0, &[], &["target"]),
            cmd(121, 0, &[2_000_070, 2, 0, 0], &[]),
        ],
    );
    let divzero = ce(
        4,
        "divzero",
        None,
        vec![
            cmd(121, 0, &[2_000_080, 10, 0, 0], &[]),
            cmd(121, 0, &[2_000_080, 0, 0, 1024], &[]),
        ],
    );
    Machine::new(game(vec![
        main_event(),
        callee_event(),
        stubber,
        jumper,
        divzero,
    ]))
    .unwrap()
}

#[test]
fn proven_tiers_execute_end_to_end() {
    let mut m = scenario_machine();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    let s = &m.state;
    assert_eq!(s.get_int(2_000_000), 15);
    assert_eq!(s.get_int(2_000_001), 30);
    assert_eq!(s.get_int(2_000_002), 3);
    assert_eq!(s.get_int(2_000_003), 14);
    assert_eq!(s.get_int(2_000_010), 1);
    assert_eq!(s.get_int(2_000_020), 5);
    assert_eq!(s.get_int(2_000_021), 15);
    assert_eq!(s.get_int(2_000_031), 200);
    assert_eq!(s.get_string(3_000_000), "hello world");
    assert_eq!(s.get_string(3_000_001), "hello world");
    assert_eq!(s.get_int(2_000_040), 1);
    assert_eq!(s.get_int(2_000_050), 7);
    assert_eq!(s.databases[0].types[0].records[1].ints[0], 42);
    assert_eq!(m.coverage.calls, 1);
    assert_eq!(m.coverage.returns_delivered, 1);
    assert_eq!(m.coverage.stub_total, 0);
    assert_eq!(m.coverage.state_error_total, 0);
}

#[test]
fn stub_halts_the_event_and_is_named() {
    let mut m = scenario_machine();
    let out = m.run_common_event(2);
    assert_eq!(out.reason, HaltReason::Stub);
    // The command after the stub never ran.
    assert_eq!(m.state.get_int(2_000_060), 1);
    assert_eq!(m.coverage.stub_total, 1);
    let entry = &m.coverage.stub_log[0];
    assert_eq!(entry.code, 250);
    assert!(entry.reason.contains("direction unresolved"), "{entry:?}");
    assert_eq!(entry.name_en, "database cell read/write");
}

#[test]
fn label_jump_and_division_by_zero() {
    let mut m = scenario_machine();
    let out = m.run_common_event(3);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.get_int(2_000_070), 2);

    let out = m.run_common_event(4);
    assert_eq!(out.reason, HaltReason::StateError);
    assert_eq!(m.coverage.state_error_total, 1);
    assert_eq!(m.coverage.state_errors[0].kind, "division_by_zero");
    // The failed division did not write.
    assert_eq!(m.state.get_int(2_000_080), 10);
}

#[test]
fn save_round_trip_on_scenario_state() {
    let mut m = scenario_machine();
    m.run_common_event(0);
    m.run_common_event(2);
    let bytes1 = m.state.save_bytes().unwrap();
    let loaded = State::from_save_bytes(&bytes1).unwrap();
    assert_eq!(loaded, m.state);
    let bytes2 = loaded.save_bytes().unwrap();
    assert_eq!(bytes1, bytes2);
    // Corruption is a named error, never a panic.
    let mut bad = bytes1.clone();
    let n = bad.len();
    bad[n - 1] ^= 0xFF;
    assert!(State::from_save_bytes(&bad).is_err());
    assert!(State::from_save_bytes(&bytes1[..bytes1.len() / 2]).is_err());
    assert!(State::from_save_bytes(b"XXXX").is_err());
}

#[test]
fn string_switch_and_inert_180_labels() {
    // 112 as a multi-way string switch: two cases + else.
    let switch = ce(
        0,
        "strswitch",
        None,
        vec![
            cmd(122, 0, &[3_000_000, 0], &["beta"]),
            cmd(112, 0, &[2, 3_000_000, 3_000_000], &["alpha", "beta"]),
            cmd(401, 0, &[1], &[]),
            cmd(121, 1, &[2_000_090, 1, 0, 0], &[]),
            cmd(401, 0, &[2], &[]),
            cmd(121, 1, &[2_000_090, 2, 0, 0], &[]),
            cmd(420, 0, &[0], &[]),
            cmd(121, 1, &[2_000_090, 3, 0, 0], &[]),
            cmd(499, 0, &[], &[]),
            // An inert 180 label inside a branch body and at top
            // level: execution flows through both.
            cmd(111, 0, &[1, 2_000_090, 2, 2], &[]),
            cmd(401, 0, &[1], &[]),
            cmd(180, 1, &[30], &[]),
            cmd(121, 1, &[2_000_091, 7, 0, 0], &[]),
            cmd(499, 0, &[], &[]),
            cmd(180, 0, &[60], &[]),
            cmd(121, 0, &[2_000_092, 9, 0, 0], &[]),
        ],
    );
    let mut m = Machine::new(game(vec![switch])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.get_int(2_000_090), 2);
    assert_eq!(m.state.get_int(2_000_091), 7);
    assert_eq!(m.state.get_int(2_000_092), 9);
    assert_eq!(m.coverage.stub_total, 0);
    assert_eq!(m.coverage.state_error_total, 0);
}

#[test]
fn walk_is_deterministic_on_the_scenario_corpus() {
    let run = || {
        let outcome = walk(
            game(vec![main_event(), callee_event()]),
            &WalkConfig {
                per_event_steps: 10_000,
                total_step_budget: 0,
                max_call_depth: 8,
                map_stride: 25,
            },
        )
        .unwrap();
        outcome.report.final_state_hash
    };
    assert_eq!(run(), run());
}
