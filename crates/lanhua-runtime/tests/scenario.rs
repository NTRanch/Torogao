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
            // (count-word form: args[1] = 1 int argument follows)
            cmd(300, 0, &[0, 1, 7], &["callee"]),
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
            // direction phase 2 is outside the proven range -> stub
            cmd(
                250,
                0,
                &[0, 0, 0, 8192, 2_000_000],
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
    assert!(entry.reason.contains("direction phase"), "{entry:?}");
    assert_eq!(entry.name_en, "database cell read/write");
}

#[test]
fn range_form_121_applies_to_consecutive_cells() {
    // Op bit 16 = range form (FUN_00a19250 loop bound = args[4]):
    // assign 7 to cells 2000005..=2000007, leaving 2000008 alone.
    let ev = ce(
        90,
        "range",
        None,
        vec![cmd(121, 0, &[2_000_005, 7, 0, 65536, 2], &[])],
    );
    let mut m = Machine::new(game(vec![ev])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.get_int(2_000_005), 7);
    assert_eq!(m.state.get_int(2_000_006), 7);
    assert_eq!(m.state.get_int(2_000_007), 7);
    assert_eq!(m.state.get_int(2_000_008), 0);
    assert_eq!(m.coverage.stub_total, 0);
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

// -- code 250 direction (code-250 lane) --------------------------
//
// arg3 packing for the fixture's DataBase-resident TestType:
// kind nibble 2 (DataBase), phase 0 write / phase 1 read,
// operator in bits 4..8. TestType fields: hp (int ordinal 0),
// label (string ordinal 0); rows: row0 hp=10 label="abc",
// row1 hp=20 label="def".

fn db_event(id: i64, commands: Vec<Command>) -> CeEvent {
    ce(id, "db", None, commands)
}

#[test]
fn db250_write_forms() {
    let ev = db_event(
        0,
        vec![
            // var2000000 = 5
            cmd(121, 0, &[2_000_000, 5, 0, 0], &[]),
            // write assign, literal: row1.hp = 42 (arg3: kind2, op0, ph0)
            cmd(250, 0, &[0, 1, 0, 512, 42], &["", "TestType", "", "hp"]),
            // write add, banked: row0.hp = 10 + var(5) = 15 (op1)
            cmd(
                250,
                0,
                &[0, 0, 0, 528, 2_000_000],
                &["", "TestType", "", "hp"],
            ),
            // write subtract: row0.hp = 15 - 3 = 12 (op2, literal)
            cmd(250, 0, &[0, 0, 0, 544, 3], &["", "TestType", "", "hp"]),
            // write divide by literal zero: divisor acts as 1,
            // row0.hp stays 12 (op4)
            cmd(250, 0, &[0, 0, 0, 576, 0], &["", "TestType", "", "hp"]),
            // write max: row0.hp = max(12, 30) = 30 (op6)
            cmd(250, 0, &[0, 0, 0, 608, 30], &["", "TestType", "", "hp"]),
            // field by stored name (arg2 = -3): row0.hp = 77
            cmd(
                250,
                0,
                &[0, 0, 4_294_967_293, 512, 77],
                &["", "TestType", "", "hp"],
            ),
        ],
    );
    let mut m = Machine::new(game(vec![ev])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    let d = &m.state.databases[0].types[0];
    assert_eq!(d.records[1].ints[0], 42);
    assert_eq!(d.records[0].ints[0], 77);
    assert_eq!(m.coverage.stub_total, 0);
}

#[test]
fn db250_read_forms() {
    let ev = db_event(
        0,
        vec![
            // var2000010 = 100
            cmd(121, 0, &[2_000_010, 100, 0, 0], &[]),
            // read assign: var2000011 = row0.hp (10) (ph1, op0)
            cmd(
                250,
                0,
                &[0, 0, 0, 4608, 2_000_011],
                &["", "TestType", "", "hp"],
            ),
            // read add: var2000010 = 100 + row1.hp (20) = 120 (op1)
            cmd(
                250,
                0,
                &[0, 1, 0, 4624, 2_000_010],
                &["", "TestType", "", "hp"],
            ),
            // read subtract: var2000010 = 120 - row0.hp (10) = 110
            // (op2; operand order is variable - cell)
            cmd(
                250,
                0,
                &[0, 0, 0, 4640, 2_000_010],
                &["", "TestType", "", "hp"],
            ),
            // record by stored name (arg1 = -3): var2000012 = row1.hp
            cmd(
                250,
                0,
                &[0, 4_294_967_293, 0, 4608, 2_000_012],
                &["", "TestType", "row1", "hp"],
            ),
        ],
    );
    let mut m = Machine::new(game(vec![ev])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.get_int(2_000_011), 10);
    assert_eq!(m.state.get_int(2_000_010), 110);
    assert_eq!(m.state.get_int(2_000_012), 20);
    assert_eq!(m.coverage.stub_total, 0);
}

#[test]
fn db250_string_cells() {
    let ev = db_event(
        0,
        vec![
            // string read assign: s3000000 = row0.label ("abc")
            cmd(
                250,
                0,
                &[0, 0, 1, 4608, 3_000_000],
                &["", "TestType", "", "label"],
            ),
            // s3000001 = "X"
            cmd(122, 0, &[3_000_001, 0], &["X"]),
            // string read append (op1): s3000001 = "X" + row1.label
            cmd(
                250,
                0,
                &[0, 1, 1, 4624, 3_000_001],
                &["", "TestType", "", "label"],
            ),
            // s3000002 = "zz"
            cmd(122, 0, &[3_000_002, 0], &["zz"]),
            // string write assign: row0.label = s3000002
            cmd(
                250,
                0,
                &[0, 0, 1, 512, 3_000_002],
                &["", "TestType", "", "label"],
            ),
        ],
    );
    let mut m = Machine::new(game(vec![ev])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.get_string(3_000_000), "abc");
    assert_eq!(m.state.get_string(3_000_001), "Xdef");
    assert_eq!(m.state.databases[0].types[0].records[0].strings[0], "zz");
    assert_eq!(m.coverage.stub_total, 0);
}

#[test]
fn db250_kind_zero_hits_cdatabase() {
    let ev = db_event(
        0,
        vec![
            // kind nibble 0 = CDataBase (slot 1): row1.hp = 33
            cmd(250, 0, &[0, 1, 0, 0, 33], &["", "TestType", "", "hp"]),
            // read it back into var2000020
            cmd(
                250,
                0,
                &[0, 1, 0, 4096, 2_000_020],
                &["", "TestType", "", "hp"],
            ),
        ],
    );
    let mut g = game(vec![ev]);
    g.projects[0] = empty_project();
    g.databases[0] = database(false);
    g.projects[1] = project("TestType");
    g.databases[1] = database(true);
    let mut m = Machine::new(g).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.databases[1].types[0].records[1].ints[0], 33);
    assert_eq!(m.state.get_int(2_000_020), 33);
    assert_eq!(m.coverage.stub_total, 0);
}

#[test]
fn db252_phase2_sets_cell_and_grows() {
    let ev = db_event(
        0,
        vec![
            // 252 phase 2 (arg3 0x2000), kind 0 = CDataBase slot 1:
            // set row1.hp = 55 on the existing record
            cmd(252, 0, &[0, 1, 0, 8192, 55], &["", "TestType", "", "hp"]),
            // set record 5 (past the end): grows with defaults,
            // hp = 123; record 2 keeps the default 0
            cmd(252, 0, &[0, 5, 0, 8192, 123], &["", "TestType", "", "hp"]),
        ],
    );
    let mut g = game(vec![ev]);
    g.projects[0] = empty_project();
    g.databases[0] = database(false);
    g.projects[1] = project("TestType");
    g.databases[1] = database(true);
    let mut m = Machine::new(g).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    let d = &m.state.databases[1].types[0];
    assert_eq!(d.records.len(), 6);
    assert_eq!(d.records[1].ints[0], 55);
    assert_eq!(d.records[5].ints[0], 123);
    assert_eq!(d.records[2].ints[0], 0);
    assert_eq!(m.coverage.stub_total, 0);
}

#[test]
fn db252_phase3_stays_a_named_stub() {
    let ev = db_event(
        0,
        vec![
            cmd(121, 0, &[2_000_030, 1, 0, 0], &[]),
            // 252 phase 3 (arg3 0x3000): unresolved, named stub
            cmd(252, 0, &[0, 0, 0, 12288, 1], &["", "TestType", "", "hp"]),
            cmd(121, 0, &[2_000_030, 2, 0, 0], &[]),
        ],
    );
    let mut m = Machine::new(game(vec![ev])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Stub);
    assert_eq!(m.state.get_int(2_000_030), 1);
    assert_eq!(m.coverage.stub_total, 1);
    let entry = &m.coverage.stub_log[0];
    assert_eq!(entry.code, 252);
    assert!(entry.reason.contains("phase-3"), "{entry:?}");
}

#[test]
fn code99_is_stepped_over_not_a_stub() {
    // Code 99 has no case in GamePro.exe's dispatcher switch
    // (FUN_00a13cf0): the original advances past it. The command
    // after it must run and nothing may stub.
    let ev = ce(
        91,
        "stepover",
        None,
        vec![
            cmd(99, 0, &[0], &[]),
            cmd(121, 0, &[2_000_090, 5, 0, 0], &[]),
        ],
    );
    let mut m = Machine::new(game(vec![ev])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.get_int(2_000_090), 5);
    assert_eq!(m.coverage.stub_total, 0);
}

// ---------------------------------------------------------------------
// Leg 4: call binding, door transfers, 112 resolution, code 140 forms.
// ---------------------------------------------------------------------

#[test]
fn call_binds_count_word_arguments() {
    // The 300 count word (FUN_00a28310): low nibble = int-arg
    // count, bits 4..7 = string-arg count. The callee must see
    // args[2..] as its self variables 0.., NOT the count word
    // itself (the pre-leg-4 binding shifted everything by one).
    let callee = ce(
        1,
        "Echo",
        None,
        vec![
            cmd(121, 0, &[1_600_101, 1_100_000, 0, 0], &[]),
            cmd(121, 0, &[1_600_102, 1_100_001, 0, 0], &[]),
            cmd(122, 0, &[3_000_010, 0], &["\\cself[0]"]),
            cmd(112, 0, &[1, 3_000_010], &["hello"]),
            cmd(401, 0, &[1], &[]),
            cmd(121, 1, &[1_600_103, 1, 0, 0], &[]),
            cmd(499, 0, &[], &[]),
        ],
    );
    let caller = ce(
        0,
        "caller",
        None,
        vec![cmd(300, 0, &[0, 0x12, 7, 8], &["Echo", "hello"])],
    );
    let mut m = Machine::new(game(vec![caller, callee])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.get_int(1_600_101), 7);
    assert_eq!(m.state.get_int(1_600_102), 8);
    assert_eq!(m.state.get_int(1_600_103), 1);
    assert_eq!(m.coverage.stub_total, 0);
}

#[test]
fn call_return_value_lands_in_named_variable() {
    // Count word bit 24: the word after the int arguments names
    // the caller variable that receives the callee's result.
    let callee = ce(
        1,
        "Ret",
        Some(0),
        vec![cmd(121, 0, &[1_100_000, 99, 0, 0], &[])],
    );
    let caller = ce(
        0,
        "caller",
        None,
        vec![cmd(300, 0, &[0, 0x100_0001, 5, 1_600_020], &["Ret"])],
    );
    let mut m = Machine::new(game(vec![caller, callee])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.get_int(1_600_020), 99);
}

#[test]
fn door_call_transfers_after_callee() {
    // The ■場所移動コモン convention: (map, x, y) are the call's
    // first three int arguments; the transfer lands when the
    // callee ends, with the facing from the 向N string argument.
    let callee = ce(1, "■場所移動コモン", None, vec![cmd(0, 0, &[], &[])]);
    let caller = ce(
        0,
        "doorpage",
        None,
        vec![cmd(
            300,
            0,
            &[0, 61508, 5, 24, 22, 2_800_002, 0, 0, 0, 0],
            &["■場所移動コモン", "", "", "", "向6"],
        )],
    );
    let mut m = Machine::new(game(vec![caller, callee])).unwrap();
    m.invocation = lanhua_runtime::Invocation::PlayerTouch;
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.current_map, Some(5));
    assert_eq!(m.state.player_x, 24);
    assert_eq!(m.state.player_y, 22);
    assert_eq!(m.state.facing, 6);
    assert_eq!(m.coverage.door_transfers, 1);
}

#[test]
fn string_switch_resolves_stored_template() {
    // 112 resolves BOTH sides: the stored string is a `\udb[0:1]`
    // template (the two-part form resolves to the record's data
    // name, "row1" in this fixture), and so is the case template.
    let ev = ce(
        0,
        "bothsides",
        None,
        vec![
            cmd(122, 0, &[1_600_008, 0], &["\\udb[0:1]"]),
            cmd(112, 0, &[1, 1_600_008], &["\\udb[0:1]"]),
            cmd(401, 0, &[1], &[]),
            cmd(121, 1, &[2_000_021, 1, 0, 0], &[]),
            cmd(499, 0, &[], &[]),
        ],
    );
    let mut m = Machine::new(game(vec![ev])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.get_int(2_000_021), 1);
    assert_eq!(m.coverage.stub_total, 0);
}

#[test]
fn code140_immediate_form_transfers() {
    // args[0] bits 24..27 == 0: map = (args[0] >> 8) & 0xffff.
    // Worker mode 2 takes the position from resolve(args[1]) /
    // resolve(args[3]); worker mode 0 stores the map only and
    // the position is kept.
    let ev = ce(
        0,
        "t140",
        None,
        vec![
            cmd(140, 0, &[(7 << 8) | (2 << 4), 10, 0, 12], &[]),
            cmd(140, 0, &[9 << 8, 0, 0, 0], &[]),
        ],
    );
    let mut m = Machine::new(game(vec![ev])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.current_map, Some(9));
    assert_eq!(m.state.player_x, 10);
    assert_eq!(m.state.player_y, 12);
}

#[test]
fn code140_se_form_does_not_transfer() {
    // The SE-filename form: the destination cell's int was never
    // written and its string cell holds an SE filename (loaded
    // by the preceding 122 here; a 250 in the real corpus). The
    // command is understood and stepped over — no transfer.
    let ev = ce(
        0,
        "se140",
        None,
        vec![
            cmd(122, 0, &[1_600_080, 0], &["SE/door.mp3"]),
            cmd(140, 0, &[16_777_248, 0, 1_600_080, 0], &[]),
        ],
    );
    let mut m = Machine::new(game(vec![ev])).unwrap();
    let out = m.run_common_event(0);
    eprintln!("SEFORM stubs: {:?}", m.coverage.stub_log);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.current_map, None);
    assert_eq!(m.coverage.code140_se_forms, 1);
    assert_eq!(m.coverage.stub_total, 0);
}

#[test]
fn door_call_is_inert_under_ambient_invocation() {
    // The Map263 lesson (leg 4): an ambient run (map-entry sweep,
    // coverage walk) executes the door callee's housekeeping but
    // the bound transfer does not fire. Same fixture as
    // `door_call_transfers_after_callee`, no invocation set.
    let callee = ce(1, "■場所移動コモン", None, vec![cmd(0, 0, &[], &[])]);
    let caller = ce(
        0,
        "doorpage",
        None,
        vec![cmd(
            300,
            0,
            &[0, 61508, 5, 24, 22, 2_800_002, 0, 0, 0, 0],
            &["■場所移動コモン", "", "", "", "向6"],
        )],
    );
    let mut m = Machine::new(game(vec![caller, callee])).unwrap();
    let out = m.run_common_event(0);
    assert_eq!(out.reason, HaltReason::Complete);
    assert_eq!(m.state.current_map, None, "no transfer fired");
    assert_eq!(m.coverage.door_transfers, 0);
    assert_eq!(m.coverage.door_calls_inert, 1);
}
