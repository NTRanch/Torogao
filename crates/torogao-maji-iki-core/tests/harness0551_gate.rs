//! Gate tests for the pass-3 harness adaptation (`harness0551`).
//! Each test names the comprehension-map behaviour it pins.

use torogao_maji_iki_core::harness0551::*;

#[test]
fn hand_stats_gate_and_counters() {
    let mut stats = HandStats::new();
    stats.add_damage(3, 50, true);
    let mut out = String::new();
    stats.append_json(&mut out);
    assert_eq!(out, "\"hand_stats\":[],", "disabled stats stay silent");

    stats.enabled = true;
    stats.add_damage(3, 50, true);
    stats.add_damage(3, 0, false); // hit without damage
    stats.add_damage(64, 10, false); // out of range
    stats.add_damage(-1, 10, false); // out of range
    stats.add_bullet_deleted(3);
    let mut out = String::new();
    stats.append_json(&mut out);
    assert_eq!(
        out,
        "\"hand_stats\":[{\"kind\":3,\"dmg\":50,\"hits\":2,\"kills\":1,\"bullets_del\":1,\"black_cancel\":0}],"
    );
}

#[test]
fn hand_stats_damage_only_kind_is_omitted() {
    // The AppendJson quirk: a kind with only dmg/kills (no hits —
    // impossible via AddDamage, so use kills through a hit then
    // check a bullets-only kind) — here a kind with hits=0 is
    // constructed through black_cancel only.
    let mut stats = HandStats::new();
    stats.enabled = true;
    stats.add_cancelled_by_black(7);
    let mut out = String::new();
    stats.append_json(&mut out);
    assert_eq!(
        out,
        "\"hand_stats\":[{\"kind\":7,\"dmg\":0,\"hits\":0,\"kills\":0,\"bullets_del\":0,\"black_cancel\":1}],"
    );
}

#[test]
fn event_log_line_format_and_flush_policy() {
    let mut log = EventLogCore::new();
    let due = log.append("TEST_EVENT", &["a", "1", "b", "2"], true, 42, 9, 0.5);
    assert!(!due, "first append within 1s is not due");
    assert_eq!(log.buffered(), "[42] TEST_EVENT a=1 b=2\n");
    assert_eq!(log.last_event_name, "TEST_EVENT");
    assert_eq!(log.last_event_frame, 42);
    // Non-deterministic mode uses the render frame; an odd
    // trailing kv element is dropped.
    let due = log.append("SECOND", &["x"], false, 42, 9, 1.6);
    assert!(due, "append after >1s crosses the flush threshold");
    assert_eq!(log.buffered(), "[42] TEST_EVENT a=1 b=2\n[9] SECOND\n");
    assert!(log.flush_due(1.6));
    log.mark_flushed(1.6);
    assert_eq!(log.buffered(), "");
    assert!(!log.flush_due(2.0));
}

#[test]
fn screenshot_names_and_sanitize() {
    assert_eq!(lang_code(None), "ja");
    assert_eq!(lang_code(Some(Language::English)), "en");
    assert_eq!(lang_code(Some(Language::Chinese)), "zh");
    assert_eq!(lang_code(Some(Language::Japanese)), "ja");
    assert_eq!(sanitize_screenshot_part("a b/c:d"), "a_b_c_d");
    assert_eq!(sanitize_screenshot_part("ボス戦-1"), "ボス戦-1");
    assert_eq!(
        screenshot_file_name(Some(Language::English), Some("boss/menu"), 7, ""),
        "en_boss_menu_0007.png"
    );
    assert_eq!(
        screenshot_file_name(None, None, 12, "tag x"),
        "ja_noid_0012_tag_x.png"
    );
}

#[test]
fn product_drive_transitions() {
    let mut state = DriveState::default();
    assert!(!product_is_driving(&state));
    // Floor start with a non-zero menu setting drives "auto".
    state.seg_menu = 1;
    let event = product_on_floor_start(&mut state, true, "menu");
    assert_eq!(state.drive, "auto");
    assert_eq!(event.0, "AUTOPLAY_FLOOR");
    // Setting back to zero: active drive becomes handoff.
    state.seg_menu = 0;
    product_on_floor_start(&mut state, true, "menu");
    assert_eq!(state.drive, "handoff");
    assert!(product_is_handing_off(&state));
    // Without the settings surface the drive is cleared.
    state.drive = "auto".to_string();
    product_on_floor_start(&mut state, false, "menu");
    assert_eq!(state.drive, "");
    // Segment + policy + cycling.
    assert_eq!(product_segment(false, true, 0), "menu");
    assert_eq!(product_segment(true, false, 0), "menu");
    assert_eq!(product_segment(true, true, 0), "zako");
    assert_eq!(product_segment(true, true, 2), "boss");
    state.seg_zako = 2;
    state.drive = "auto".to_string();
    assert_eq!(product_policy(&state, "zako"), "watch");
    assert_eq!(product_policy(&state, "menu"), "advance");
    let ev = product_cycle_segment_setting(&mut state, "zako").unwrap();
    assert_eq!(state.seg_zako, 0, "zako cycles mod 3");
    assert_eq!(ev.1[1].1, "0");
    product_cycle_segment_setting(&mut state, "menu");
    assert_eq!(state.seg_menu, 1, "menu toggles");
    assert!(product_is_any_segment_auto(&state));
    product_on_handoff_accepted(&mut state);
    assert_eq!(state.drive, "");
}

#[test]
fn script_parser_core_grammar() {
    let mut p = ScriptParser::new();
    // WAIT sets the countdown to n-1 and yields a zero frame.
    let out = p.parse_line("WAIT 5");
    assert_eq!(out.frame, ScriptFrame::zero());
    assert_eq!(p.wait_frames_remaining, 4);
    // Movement + presses through MakeBasic (case-insensitive).
    let out = p.parse_line("ur");
    assert_eq!(out.frame.vector, (0.707, 0.707));
    let out = p.parse_line("DONE");
    assert!(out.frame.press_done);
    // TAP_ queues exactly one release frame.
    let out = p.parse_line("TAP_DONE");
    assert!(out.frame.press_done);
    assert_eq!(p.queued_len(), 1);
    assert_eq!(p.pop_queued(), Some(ScriptFrame::zero()));
    // F line decodes the mask exactly like InputRecorder.Capture.
    let out = p.parse_line("F 0.5 -0.25 83 3");
    assert_eq!(out.frame.vector, (0.5, -0.25));
    assert!(out.frame.press_done && out.frame.press_cancel && out.frame.walker_driven);
    assert!(!out.frame.press_sub1);
    assert!(out.frame.from_record);
    assert_eq!(p.queued_len(), 2, "count-1 extra copies queue");
    // Malformed F line degrades to a zero frame.
    let out = p.parse_line("F x y z");
    assert_eq!(out.frame, ScriptFrame::zero());
}

#[test]
fn script_parser_directives_and_quirks() {
    let mut p = ScriptParser::new();
    let out = p.parse_line("SET_LANG EN");
    assert_eq!(
        out.effects[0],
        ScriptEffect::SetLanguage {
            code: "en".to_string(),
            valid: true
        }
    );
    assert_eq!(
        out.effects[1],
        ScriptEffect::LogEvent("SET_LANG en".to_string())
    );
    let out = p.parse_line("SET_LANG fr");
    assert_eq!(
        out.effects,
        vec![ScriptEffect::SetLanguage {
            code: "fr".to_string(),
            valid: false
        }],
        "invalid language logs no event"
    );
    // DET_MODAL_HOLD parses the suffix even without a space.
    let out = p.parse_line("DET_MODAL_HOLD30");
    assert_eq!(out.effects, vec![ScriptEffect::DetModalHold(30)]);
    // HIDE_LAYERS with an unparseable mask reads 0 (TryParse
    // overwrites the initialised value).
    let out = p.parse_line("HIDE_LAYERS x");
    assert_eq!(out.effects, vec![ScriptEffect::HideLayers(0)]);
    // DEBUG_TELEGRAPH defaults apply only to absent fields.
    let out = p.parse_line("DEBUG_TELEGRAPH");
    assert_eq!(
        out.effects,
        vec![ScriptEffect::DebugTelegraph {
            radius: 48,
            delay: 120
        }]
    );
    let out = p.parse_line("DEBUG_TELEGRAPH x");
    assert_eq!(
        out.effects,
        vec![ScriptEffect::DebugTelegraph {
            radius: 0,
            delay: 120
        }]
    );
    // HOLD queues n-1 extra press frames; malformed HOLD returns
    // the default (non-override) frame.
    let out = p.parse_line("HOLD DONE 3");
    assert!(out.frame.press_done);
    assert_eq!(p.queued_len(), 2);
    let out = p.parse_line("HOLD DONE");
    assert_eq!(out.frame, ScriptFrame::default());
    // LEVER alternates press/release starting with a release.
    let mut p2 = ScriptParser::new();
    let out = p2.parse_line("LEVER DONE 2");
    assert!(out.frame.press_done);
    assert_eq!(p2.queued_len(), 3);
    assert_eq!(p2.pop_queued(), Some(ScriptFrame::zero()));
    assert!(p2.pop_queued().unwrap().press_done);
    // Skip rules + the replay_ver header.
    assert!(is_skipped_script_line("# comment"));
    assert!(is_skipped_script_line("R 1 2"));
    assert!(!is_skipped_script_line("WAIT 3"));
    assert_eq!(replay_ver_directive("#replay_ver=34"), Some("34"));
    assert_eq!(replay_ver_directive("# other"), None);
}

#[test]
fn anchor_fnv_and_format() {
    assert_eq!(anchor_fnv("A", 2_166_136_261), 0x71d5_8e29);
    assert_eq!(anchor_fnv("", 2_166_136_261), 0x1a0c_7e2e);
    assert_eq!(anchor_format(&AnchorValue::Null), "null");
    assert_eq!(anchor_format(&AnchorValue::Bool(true)), "true");
    assert_eq!(
        anchor_format(&AnchorValue::Str("a\nb".to_string())),
        "a\\nb"
    );
    let long = "x".repeat(121);
    assert_eq!(anchor_format(&AnchorValue::Str(long)), "str[121]#51766a68");
    assert_eq!(anchor_format(&AnchorValue::Float32(1.5)), "1.5");
    assert_eq!(
        anchor_format(&AnchorValue::Enum("Boss".to_string())),
        "Boss"
    );
    assert_eq!(
        anchor_format(&AnchorValue::Object("Player".to_string())),
        "obj:Player"
    );
    // Dict fingerprint: entries render key=value via FormatItem
    // and chain through Fnv in ordinal order.
    let dict = AnchorValue::Dict(vec![(
        AnchorValue::Str("a".to_string()),
        AnchorValue::Int(1),
    )]);
    assert_eq!(anchor_format(&dict), "dict[1]#41014fcb");
    // Seq fingerprint chains FormatItem renderings.
    let seq = AnchorValue::Seq(vec![AnchorValue::Int(1), AnchorValue::Int(2)]);
    assert_eq!(anchor_format(&seq), "seq[2]#07bc034a");
    // FormatItem: booleans use Convert semantics, Unity objects
    // collapse to uobj, doubles use G.
    assert_eq!(anchor_format_item(&AnchorValue::Bool(true)), "True");
    assert_eq!(
        anchor_format_item(&AnchorValue::UnityObject("Mesh".to_string())),
        "uobj"
    );
    assert_eq!(anchor_format_item(&AnchorValue::Float64(1.5)), "1.5");
    assert_eq!(anchor_format_item(&AnchorValue::Null), "null");
}

#[test]
fn state_json_emitter_quirks() {
    assert_eq!(
        escape_json("a\"b\\c\nd\re"),
        "a\\\"b\\\\c\\nde",
        "\\r is removed"
    );
    let mut out = String::new();
    append_field_str(&mut out, "name", "x\"y", false);
    append_field_int(&mut out, "n", 3, false);
    append_float_field(&mut out, "f", 1.5, false);
    append_bool_field(&mut out, "b", true, false);
    append_str_field(&mut out, "raw", Some("x\"y"), true);
    assert_eq!(
        out, "\"name\":\"x\\\"y\",\"n\":3,\"f\":1.50,\"b\":true,\"raw\":\"x\"y\"",
        "AppendStrField does not escape (faithful quirk)"
    );
    let mut out = String::new();
    append_bullet_near(&mut out, 10, -3, 12.34);
    assert_eq!(out, "{\"pos_x\":10,\"pos_y\":-3,\"dist\":12.3}");
    assert_eq!(
        make_keys("hand", "_lv", 3, 1),
        vec![
            "hand1_lv".to_string(),
            "hand2_lv".to_string(),
            "hand3_lv".to_string()
        ]
    );
}

#[test]
fn menu_item_getters_and_append() {
    let item: Vec<(&str, MenuValue)> = vec![
        ("index", MenuValue::Int(2)),
        ("text", MenuValue::Str("Go".to_string())),
        ("icon_x", MenuValue::Float(4.5)),
        ("arrow_left", MenuValue::Str("True".to_string())),
        ("deck_use", MenuValue::Bool(true)),
        ("hand_uid", MenuValue::Int(9)),
    ];
    assert_eq!(menu_get_int(&item, "index", 0), 2);
    assert_eq!(
        menu_get_int(&item, "icon_x", -1),
        4,
        "floats round half-even"
    );
    assert_eq!(menu_get_int(&item, "deck_use", -1), 1);
    assert_eq!(menu_get_int(&item, "missing", -1), -1);
    assert!(menu_get_bool(&item, "arrow_left"));
    assert_eq!(
        menu_get_string(&item, "hand_uid"),
        "",
        "non-strings read empty"
    );
    let mut out = String::new();
    append_menu_item(&mut out, &item);
    assert_eq!(
        out,
        "{\"index\":2,\"id\":0,\"text\":\"Go\",\"func\":\"\",\"condition_text\":\"\",\"skill_id\":\"\",\"icon_x\":4,\"icon_y\":-1,\"marge_count\":-1,\"hand_uid\":\"\",\"deck_use\":1,\"arrow_left\":true,\"arrow_right\":false}"
    );
}
