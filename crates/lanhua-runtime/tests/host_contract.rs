//! The G-T1 adoption gate: lanhua's core behind torogao-runtime's
//! GameCore contract, proven by the runtime's own conformance
//! suite (`contract::check_core`) over the scenario corpus (the
//! fixture builders below are tests/scenario.rs's, verbatim),
//! plus the adapter's verdict-level behaviour: named refusals,
//! the choice queue, the tick-bound save blob, and vocabulary
//! the core does not consume.

use lanhua_data::GameData;
use lanhua_data::bundle::{DictSection, GameSection, MapTreeSection};
use lanhua_data::model::*;
use lanhua_runtime::LanhuaCore;
use torogao_runtime::contract::check_core;
use torogao_runtime::{Command as HostCommand, GameCore, SaveBlob, Session, Verdict};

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

fn host_game() -> GameData {
    game(vec![main_event(), callee_event()])
}

fn invoke(verb: &str, args: &[i64]) -> HostCommand {
    HostCommand::Invoke {
        verb: verb.to_string(),
        args: args.to_vec(),
    }
}

#[test]
fn lanhua_core_passes_the_runtime_conformance_suite() {
    let corpus: Vec<Vec<HostCommand>> = vec![
        vec![invoke("run_common_event", &[0])],
        vec![HostCommand::Advance],
        vec![invoke("run_common_event", &[1])],
        vec![invoke("transfer", &[7, 3, 4])],
        vec![HostCommand::Event {
            id: "0".to_string(),
        }],
        vec![HostCommand::Advance],
    ];
    let report = check_core(&|| LanhuaCore::new(host_game()).unwrap(), &corpus, 3);
    assert!(
        report.all_passed(),
        "conformance failures:\n{}",
        report.summary()
    );
}

#[test]
fn adapter_verdicts_are_named() {
    let mut session = Session::new(LanhuaCore::new(host_game()).unwrap());
    let report = session.step(&[
        invoke("run_common_event", &[99]),
        invoke("run_map_page", &[0, 0, 0]),
        invoke("dance", &[]),
        HostCommand::Choice {
            id: "c".to_string(),
            option: Some("1".to_string()),
        },
        HostCommand::KeyPress {
            key: torogao_runtime::command::Key::Confirm,
        },
    ]);
    assert!(matches!(report.verdicts[0], Verdict::Refused { .. }));
    assert!(matches!(report.verdicts[1], Verdict::Refused { .. }));
    assert!(matches!(report.verdicts[2], Verdict::Refused { .. }));
    assert_eq!(report.verdicts[3], Verdict::Applied);
    assert!(matches!(report.verdicts[4], Verdict::Ignored { .. }));
    assert_eq!(report.tick, 1);
}

#[test]
fn blob_binds_the_tick_and_load_is_transactional() {
    let mut core = LanhuaCore::new(host_game()).unwrap();
    core.step(&[invoke("run_common_event", &[0])]);
    let blob = core.save().unwrap();
    assert!(blob.as_str().starts_with("lanhua-host-save/1\ntick=1\n"));
    let hash_at_save = core.state_hash();
    core.step(&[invoke("transfer", &[1, 1, 1])]);
    assert_ne!(core.state_hash(), hash_at_save);
    core.load(&blob).unwrap();
    assert_eq!(core.state_hash(), hash_at_save);
    assert_eq!(core.tick(), 1);
    let bad = SaveBlob("lanhua-host-save/1\ntick=9\nzz".to_string());
    assert!(core.load(&bad).is_err());
    assert_eq!(core.state_hash(), hash_at_save);
    assert_eq!(core.tick(), 1);
}

// ---- GT23 leg 2: the shell-adoption surface ---------------------

fn choice_event() -> CeEvent {
    ce(
        2,
        "chooser",
        None,
        vec![
            // choice { case 1: v90 = 111; case 2: v90 = 222 }
            cmd(102, 0, &[], &["yes", "no"]),
            cmd(401, 0, &[1], &[]),
            cmd(121, 1, &[2_000_090, 111, 0, 0], &[]),
            cmd(401, 0, &[2], &[]),
            cmd(121, 1, &[2_000_090, 222, 0, 0], &[]),
            cmd(499, 0, &[], &[]),
        ],
    )
}

fn host_game_with_choice() -> GameData {
    game(vec![main_event(), callee_event(), choice_event()])
}

#[test]
fn answer_queue_drives_choices_in_order() {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;
    let answers: Rc<RefCell<VecDeque<usize>>> = Rc::new(RefCell::new(VecDeque::from(vec![1, 0])));
    let mut core =
        LanhuaCore::with_answer_queue(host_game_with_choice(), Rc::clone(&answers)).unwrap();
    // First queued answer (1) takes case 2.
    core.step(&[invoke("run_common_event", &[2])]);
    assert_eq!(core.machine().state.get_int(2_000_090), 222);
    assert_eq!(core.machine().choice_log.len(), 1);
    assert_eq!(core.machine().choice_log[0].chosen, 1);
    // Second queued answer (0) takes case 1.
    core.step(&[invoke("run_common_event", &[2])]);
    assert_eq!(core.machine().state.get_int(2_000_090), 111);
    assert_eq!(core.machine().choice_log[1].chosen, 0);
    // Queue drained: the headless policy (first option) stands.
    core.step(&[invoke("run_common_event", &[2])]);
    assert_eq!(core.machine().state.get_int(2_000_090), 111);
    assert_eq!(core.machine().choice_log[2].chosen, 0);
    // A Command::Choice is taken only when the queue is empty.
    answers.borrow_mut().push_back(1);
    core.step(&[HostCommand::Choice {
        id: "c".to_string(),
        option: Some("0".to_string()),
    }]);
    core.step(&[invoke("run_common_event", &[2])]);
    assert_eq!(core.machine().choice_log[3].chosen, 1);
    assert_eq!(core.machine().state.get_int(2_000_090), 222);
}

#[test]
fn shell_verbs_place_warp_and_ambient_flag() {
    let mut core = LanhuaCore::new(host_game()).unwrap();
    let report = core.step(&[invoke("place", &[7, 3, 4, 6])]);
    assert_eq!(report.verdicts[0], Verdict::Applied);
    let state = &core.machine().state;
    assert_eq!(state.current_map, Some(7));
    assert_eq!(state.player_x, 3);
    assert_eq!(state.player_y, 4);
    assert_eq!(state.facing, 6);
    let report = core.step(&[invoke("warp", &[9, 1, 2])]);
    assert_eq!(report.verdicts[0], Verdict::Applied);
    let state = &core.machine().state;
    assert_eq!(state.get_int(1_600_080), 9);
    assert_eq!(state.get_int(1_600_081), 1);
    assert_eq!(state.get_int(1_600_082), 2);
    assert_eq!(state.current_map, Some(9));
    assert_eq!(state.player_x, 1);
    assert_eq!(state.player_y, 2);
    // The ambient flag is accepted (and refused on its merits:
    // the scenario game has no maps); wrong arities refuse.
    let report = core.step(&[invoke("run_map_page", &[0, 0, 0, 1])]);
    assert!(matches!(report.verdicts[0], Verdict::Refused { .. }));
    let report = core.step(&[invoke("run_map_page", &[0, 0, 0, 1, 5])]);
    assert!(matches!(report.verdicts[0], Verdict::Refused { .. }));
    let report = core.step(&[invoke("place", &[1, 2, 3])]);
    assert!(matches!(report.verdicts[0], Verdict::Refused { .. }));
    let report = core.step(&[invoke("warp", &[1, 2])]);
    assert!(matches!(report.verdicts[0], Verdict::Refused { .. }));
}

#[test]
fn blob_helpers_round_trip() {
    use lanhua_runtime::host::{decode_save_blob, encode_save_blob};
    let text = encode_save_blob(7, &[0xde, 0xad, 0xbe, 0xef]);
    assert_eq!(text, "lanhua-host-save/1\ntick=7\ndeadbeef");
    assert_eq!(
        decode_save_blob(&SaveBlob(text)),
        Some((7, vec![0xde, 0xad, 0xbe, 0xef]))
    );
    assert_eq!(decode_save_blob(&SaveBlob("nope".to_string())), None);
    // A core's own save blob decodes, at the core's tick.
    let mut core = LanhuaCore::new(host_game()).unwrap();
    core.step(&[invoke("run_common_event", &[0])]);
    let blob = core.save().unwrap();
    let (tick, bytes) = decode_save_blob(&blob).expect("core blob decodes");
    assert_eq!(tick, 1);
    assert!(lanhua_runtime::State::from_save_bytes(&bytes).is_ok());
}
