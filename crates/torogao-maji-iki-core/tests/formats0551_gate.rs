//! Gate tests for the 0.551 persisted-format recovery
//! (`formats0551`). Known-answer vectors were computed with
//! independent implementations (Python hashlib / zlib / a direct
//! transcription of the FNV variant) before the Rust code was
//! written; golden strings for the text formats were derived by
//! hand from the decompiled builders. No artefact produced by
//! the original exists in the estate holdings, so no test here
//! claims artefact provenance — round-trip identity is proven
//! within the implementation and against the independent KATs.

use torogao_maji_iki_core::formats0551::*;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn sha256_known_answers() {
    assert_eq!(
        hex(&sha256(b"")),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hex(&sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let long = vec![b'a'; 1_000_000];
    assert_eq!(
        hex(&sha256(&long)),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

#[test]
fn body_id_known_answer() {
    let lines = vec!["F 0.5 -0.25 3 12".to_string(), "R 1234".to_string()];
    assert_eq!(replay_body_id(&lines), "df723308dc524b7e");
    assert_eq!(replay_body_id(&[]), "e3b0c44298fc1c14");
}

#[test]
fn body_lines_filters_comments_and_empties() {
    let text = "#DETREPLAY v2-run\n#format=2\n\nF 0 0 0 1\nR x\n";
    assert_eq!(
        replay_body_lines(text),
        vec!["F 0 0 0 1".to_string(), "R x".to_string()]
    );
    // A rebuilt text's own body lines hash to its #id.
    let header = sample_header();
    let runs = vec!["F 0.5 -0.25 3 12".to_string(), "R 1234".to_string()];
    let text = build_replay_text(&header, &runs);
    assert!(text.contains("#id=df723308dc524b7e\n"));
    assert_eq!(replay_body_lines(&text), runs);
}

#[test]
fn base64_vectors_and_roundtrip() {
    assert_eq!(base64_encode(b""), "");
    assert_eq!(base64_encode(b"f"), "Zg==");
    assert_eq!(base64_encode(b"fo"), "Zm8=");
    assert_eq!(base64_encode(b"foo"), "Zm9v");
    assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
    assert_eq!(base64_decode("Zm9v").unwrap(), b"foo");
    // Convert.FromBase64String ignores whitespace.
    assert_eq!(base64_decode(" Zm9v\r\n").unwrap(), b"foo");
    assert_eq!(base64_decode("Zm9").unwrap_err(), FormatError::BadBase64);
    assert_eq!(base64_decode("Zm9!").unwrap_err(), FormatError::BadBase64);
    assert_eq!(
        base64_decode("Zg==Zg==").unwrap_err(),
        FormatError::BadBase64
    );
    let data: Vec<u8> = (0..=255).collect();
    assert_eq!(base64_decode(&base64_encode(&data)).unwrap(), data);
}

#[test]
fn gzip_decodes_an_independent_member() {
    // Member produced by Python's gzip (zlib deflate, mtime 0)
    // over the payload below; hex captured before this Rust code
    // existed.
    let member = [
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xf3, 0x4d, 0xcc, 0xca, 0xf4,
        0xcc, 0xce, 0x54, 0x28, 0x2e, 0x49, 0x2c, 0x2a, 0xd1, 0x05, 0x92, 0x25, 0xa9, 0x0a, 0x49,
        0x39, 0xf9, 0x49, 0x0a, 0xde, 0x8e, 0x21, 0x0a, 0x06, 0x86, 0x46, 0xc6, 0x26, 0xa6, 0x66,
        0xe6, 0x16, 0x96, 0x00, 0xf4, 0x52, 0xed, 0xee, 0x27, 0x00, 0x00, 0x00,
    ];
    let raw = gzip_decode(&member).unwrap();
    assert_eq!(raw, b"MajiIki start-state blob KAT 0123456789");
    assert_eq!(crc32(&raw), 0xeeed52f4);
}

#[test]
fn gzip_roundtrip_identity() {
    for payload in [
        Vec::new(),
        b"x".to_vec(),
        b"MajiIki start-state blob KAT 0123456789".to_vec(),
        (0..200_000u32)
            .map(|i| (i % 251) as u8)
            .collect::<Vec<u8>>(),
    ] {
        let member = gzip_encode(&payload);
        assert_eq!(gzip_decode(&member).unwrap(), payload);
        // Encode is deterministic: decode-then-encode reproduces
        // the member byte-for-byte.
        assert_eq!(gzip_encode(&gzip_decode(&member).unwrap()), member);
    }
}

#[test]
fn gzip_refusals() {
    let mut member = gzip_encode(b"payload");
    let last = member.len() - 1;
    member[last] ^= 0xff; // corrupt ISIZE
    assert_eq!(
        gzip_decode(&member).unwrap_err(),
        FormatError::GzipSizeMismatch
    );
    let mut member = gzip_encode(b"payload");
    let crc_at = member.len() - 8;
    member[crc_at] ^= 0xff;
    assert_eq!(
        gzip_decode(&member).unwrap_err(),
        FormatError::GzipCrcMismatch
    );
    assert_eq!(
        gzip_decode(b"not gzip").unwrap_err(),
        FormatError::BadGzipHeader
    );
    let mut member = gzip_encode(b"payload");
    member.push(0); // trailing byte after the trailer
    assert_eq!(
        gzip_decode(&member).unwrap_err(),
        FormatError::BadGzipHeader
    );
}

#[test]
fn start_state_text_roundtrip() {
    let raw = b"\x00\x01binary blob\xff\xfe".repeat(40);
    let text = start_state_to_text(&raw);
    assert_eq!(start_state_from_text(&text).unwrap(), raw);
    assert_eq!(
        start_state_from_text("!!!").unwrap_err(),
        FormatError::BadBase64
    );
}

#[test]
fn f32_r_rendering() {
    let cases: [(f32, &str); 14] = [
        (0.0, "0"),
        (-0.0, "-0"),
        (0.5, "0.5"),
        (-0.25, "-0.25"),
        (1.0 / 3.0, "0.33333334"),
        (1234.5, "1234.5"),
        (100.0, "100"),
        (0.0001, "0.0001"),
        (1e-5, "1E-05"),
        (2.5e-7, "2.5E-07"),
        (1234567.0, "1234567"),
        (12345678.0, "12345678"),
        (1e20, "1E+20"),
        (-42.0, "-42"),
    ];
    for (value, expected) in cases {
        assert_eq!(format_f32_r(value), expected, "value {value}");
    }
    // Round-trip sweep over deterministic pseudo-random bit
    // patterns: rendering then parsing must return the same bits.
    let mut state: u32 = 0x1234_5678;
    for _ in 0..4096 {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let value = f32::from_bits(state);
        if value.is_nan() || value.is_infinite() {
            continue;
        }
        let rendered = format_f32_r(value);
        let back: f32 = rendered.parse().expect("rendered parses");
        assert_eq!(back.to_bits(), value.to_bits(), "rendered {rendered}");
    }
}

#[test]
fn capture_mask_packing() {
    assert_eq!(
        capture_mask(false, false, false, false, false, false, false),
        0
    );
    assert_eq!(
        capture_mask(true, false, false, false, false, false, false),
        1
    );
    assert_eq!(
        capture_mask(false, true, false, false, false, false, false),
        2
    );
    assert_eq!(
        capture_mask(false, false, true, false, false, false, false),
        4
    );
    assert_eq!(
        capture_mask(false, false, false, true, false, false, false),
        8
    );
    assert_eq!(
        capture_mask(false, false, false, false, true, false, false),
        16
    );
    assert_eq!(
        capture_mask(false, false, false, false, false, true, false),
        32
    );
    assert_eq!(
        capture_mask(false, false, false, false, false, false, true),
        64
    );
    assert_eq!(capture_mask(true, true, true, true, true, true, true), 127);
}

#[test]
fn header_safe_strips_controls() {
    assert_eq!(header_safe("a\tb\nc\u{7}d"), "abcd");
    assert_eq!(header_safe("plain"), "plain");
    assert_eq!(header_safe(""), "");
}

#[test]
fn recorder_stream_matches_the_original_rules() {
    let mut rec = ReplayRecorder::new_armed();
    // Paused frames before the first capture change nothing.
    assert_eq!(
        rec.commit_frame(true, None, FrameSideBand::default(), false),
        CommitOutcome::PausedContinued
    );
    assert!(rec.runs().is_empty());
    // Three identical frames collapse into one F run of count 3.
    for _ in 0..3 {
        assert_eq!(
            rec.commit_frame(true, Some((0.5, -0.25, 3)), FrameSideBand::default(), false),
            CommitOutcome::Advanced
        );
    }
    // A mask change closes the run; a roll closes the next one.
    rec.commit_frame(true, Some((0.5, -0.25, 1)), FrameSideBand::default(), false);
    rec.record_roll("1234");
    assert_eq!(rec.runs(), ["F 0.5 -0.25 3 3", "F 0.5 -0.25 1 1", "R 1234"]);
    // A directive consumes its frame (no F extension) and stands
    // alone; side-band ops flush the open run and follow in
    // M, C, G order.
    rec.commit_frame(true, Some((1.0, 1.0, 0)), FrameSideBand::default(), false);
    let side = FrameSideBand {
        directive: Some("RESET_LATCHED".to_string()),
        ..FrameSideBand::default()
    };
    rec.commit_frame(true, Some((1.0, 1.0, 0)), side, false);
    let side = FrameSideBand {
        mouse_ops: vec!["click 2".to_string()],
        picks: vec!["hand7".to_string()],
        guide_ops: vec!["open".to_string()],
        ..FrameSideBand::default()
    };
    rec.commit_frame(true, Some((2.0, 2.0, 5)), side, false);
    assert_eq!(
        rec.runs(),
        [
            "F 0.5 -0.25 3 3",
            "F 0.5 -0.25 1 1",
            "R 1234",
            "F 1 1 0 1",
            "D RESET_LATCHED",
            "F 2 2 5 1",
            "M click 2",
            "C hand7",
            "G open",
        ]
    );
    // A non-advancing frame enters pause and flushes the open run.
    rec.commit_frame(true, Some((3.0, 3.0, 0)), FrameSideBand::default(), false);
    assert_eq!(
        rec.commit_frame(false, Some((3.0, 3.0, 0)), FrameSideBand::default(), false),
        CommitOutcome::PausedEntered
    );
    assert_eq!(rec.open_run_line(), None);
    assert_eq!(rec.runs().last().map(String::as_str), Some("F 3 3 0 1"));
    assert_eq!(rec.frames_total(), 8);
}

#[test]
fn recorder_ta_snapshot_cadence() {
    let mut rec = ReplayRecorder::new_armed();
    for i in 0..600 {
        let side = FrameSideBand {
            ta_snapshot: if i == 599 {
                Some("snap".to_string())
            } else {
                None
            },
            ..FrameSideBand::default()
        };
        rec.commit_frame(true, Some((0.0, 0.0, 0)), side, true);
    }
    assert_eq!(rec.ta_frames(), 600);
    assert_eq!(rec.runs(), ["F 0 0 0 600", "K snap"]);
}

fn sample_header() -> ReplayTextHeader {
    ReplayTextHeader {
        build: "0.551".to_string(),
        end_defeat_watch: false,
        recorded_at: "2026-12-20 12:00".to_string(),
        stage: 3,
        seed: 42,
        reset_seed: 7,
        frames: 2,
        ta_frames: 1,
        floor: 5,
        cleared: true,
        fuck_count: 0,
        score: -1,
        score_exp: -1,
        acme_max: 9,
        acme_max_exp: 11,
        clear_rank: "S".to_string(),
        inmon_lv: 4,
        hands: "1,2".to_string(),
        zetcho: "".to_string(),
        zetcho_owned: "".to_string(),
        premium: 1,
        loop_count: 2,
        tier: 1,
        jailbreak: "".to_string(),
        jailbreak_ok: false,
        autoplay: false,
        nick: "tester".to_string(),
        rank: None,
        dev_data: None,
        dev_knobs: String::new(),
        start_state: None,
    }
}

#[test]
fn replay_text_golden() {
    let runs = vec!["F 0.5 -0.25 3 12".to_string(), "R 1234".to_string()];
    let text = build_replay_text(&sample_header(), &runs);
    let expected = concat!(
        "#DETREPLAY v2-run\n",
        "#format=2\n",
        "#build=0.551\n",
        "#replay_ver=34\n",
        "#bgm_floor_reset=0\n",
        "#recorded_at=2026-12-20 12:00\n",
        "#stage=3\n",
        "#seed=42\n",
        "#reset_seed=7\n",
        "#frames=2\n",
        "#ta_frames=1\n",
        "#floor=5\n",
        "#cleared=1\n",
        "#fuck=0\n",
        "#score=-1\n",
        "#score_exp=-1\n",
        "#acme_max=9\n",
        "#acme_max_exp=11\n",
        "#clear_rank=S\n",
        "#inmon_lv=4\n",
        "#hands=1,2\n",
        "#zetcho=\n",
        "#zetcho_owned=\n",
        "#premium=1\n",
        "#loop=2\n",
        "#tier=1\n",
        "#jailbreak=\n",
        "#jailbreak_ok=0\n",
        "#autoplay=0\n",
        "#nick=tester\n",
        "#id=df723308dc524b7e\n",
        "F 0.5 -0.25 3 12\n",
        "R 1234\n",
    );
    assert_eq!(text, expected);
}

#[test]
fn replay_text_optional_lines() {
    let mut header = sample_header();
    header.end_defeat_watch = true;
    header.rank = Some(("rule\tA".to_string(), "caps".to_string()));
    header.dev_data = Some("dev".to_string());
    header.dev_knobs = "knob=1".to_string();
    header.start_state = Some("BLOB".to_string());
    let text = build_replay_text(&header, &[]);
    assert!(text.contains("#end=defeat_watch\n#recorded_at="));
    assert!(text.contains("#rank=ruleA\n#rank_caps=caps\n"));
    assert!(text.contains("#data=dev\n#dev_knobs=knob=1\n"));
    assert!(text.contains("#id=e3b0c44298fc1c14\n#start_state=BLOB\n"));
}

#[test]
fn raw_text_golden() {
    let header = RawTextHeader {
        build: "0.551".to_string(),
        run_mode: true,
        stage: 3,
        seed: 42,
        reset_seed: 7,
        loop_count: 2,
        tier: 1,
        dev_data: None,
        dev_knobs: String::new(),
        start_state: None,
        frames: 2,
    };
    let runs = vec!["F 0.5 -0.25 3 12".to_string()];
    let text = build_raw_text(&header, &runs, Some("F 1 1 0 4"));
    let expected = concat!(
        "#DETREPLAY v1 raw (frame0 = BattleReStart の次の sim駆動フレーム)\n",
        "#build=0.551\n",
        "#replay_ver=34\n",
        "#mode=run (frame0 = 入場アンカーの次の論理フレーム・D 行=状態を書き換える directive)\n",
        "#stage=3\n",
        "#seed=42\n",
        "#reset_seed=7\n",
        "#loop=2\n",
        "#tier=1\n",
        "#frames=2\n",
        "F 0.5 -0.25 3 12\n",
        "F 1 1 0 4\n",
    );
    assert_eq!(text, expected);
    // Non-run mode carries none of the run header block.
    let mut header2 = header.clone();
    header2.run_mode = false;
    let text2 = build_raw_text(&header2, &runs, None);
    assert!(!text2.contains("#stage="));
    assert!(text2.ends_with("#frames=2\nF 0.5 -0.25 3 12\n"));
}

#[test]
fn play_row_serialize_golden() {
    let mut row = PlayRow {
        ver: "0.551".to_string(),
        boot: 3,
        last: "20261220".to_string(),
        ..PlayRow::default()
    };
    row.enter[0] = 2;
    row.clear[0] = 1;
    row.input = [5, 0, 1, 0];
    assert_eq!(
        serialize_play_row(&row, 3661.4),
        "v=0.551;t=3661;boot=3;k0=2/1/0/0;in=5/0/1/0;last=20261220"
    );
    // Round half to even, as Mathf.RoundToInt does.
    assert_eq!(round_half_even_i32(2.5), 2);
    assert_eq!(round_half_even_i32(3.5), 4);
    assert_eq!(round_half_even_i32(-2.5), -2);
}

#[test]
fn play_row_parse_is_lenient_like_the_original() {
    let mut row = PlayRow::default();
    parse_play_row(
        "v=0.551;t=3661;boot=3;k0=2/1/0/0;k5=9/8/7/6;in=5/0/1/0;last=20261220;junk;k9=1/1/1/1;boot=oops",
        &mut row,
    );
    assert_eq!(row.ver, "0.551");
    // The trailing malformed boot= reassigns through TryParse: 0.
    assert_eq!(row.boot, 0);
    assert_eq!(row.enter[0], 2);
    assert_eq!(row.clear[0], 1);
    assert_eq!(row.enter[5], 9);
    assert_eq!(row.max_floor[5], 6);
    assert_eq!(row.input, [5, 0, 1, 0]);
    assert_eq!(row.last, "20261220");
    // Serialize-then-parse returns the counters (t is write-only).
    let mut original = PlayRow {
        ver: "0.551".to_string(),
        boot: 3,
        last: "20261220".to_string(),
        ..PlayRow::default()
    };
    original.death[2] = 4;
    let text = serialize_play_row(&original, 10.0);
    let mut back = PlayRow::default();
    parse_play_row(&text, &mut back);
    assert_eq!(back, original);
}

#[test]
fn play_log_container_rules() {
    assert_eq!(
        play_log_rows("v=a\n\nv=b\n"),
        vec!["v=a".to_string(), "v=b".to_string()]
    );
    let existing = "v=0.500;boot=1\nv=0.551;boot=3";
    let loaded = load_play_row(existing, "0.551");
    assert_eq!(loaded.boot, 3);
    let mut row = PlayRow {
        ver: "0.551".to_string(),
        boot: 4,
        ..PlayRow::default()
    };
    // Replace in place.
    assert_eq!(
        flush_play_log(existing, &row, 0.0),
        "v=0.500;boot=1\nv=0.551;t=0;boot=4"
    );
    // Append a fifth distinct version: the oldest falls off.
    row.ver = "0.600".to_string();
    let five = "v=1\nv=2\nv=3\nv=4";
    assert_eq!(
        flush_play_log(five, &row, 0.0),
        "v=2\nv=3\nv=4\nv=0.600;t=0;boot=4"
    );
}

#[test]
fn run_trace_line_and_checksum_kats() {
    assert_eq!(
        trace_line(12, "Save.sound", "1\t2"),
        "12\tSave.sound\t1 2\n"
    );
    assert_eq!(entity_set_data_value(&[]), "0#811c9dc5");
    assert_eq!(entity_set_data_value(&[0]), "1#117697cd");
    assert_eq!(entity_set_data_value(&[1, 2, 3]), "3#fd77935d");
    assert_eq!(entity_set_data_value(&[-1, 70000, -123456]), "3#73daefe2");
    assert_eq!(entity_set_active_value(3, &[7, 8]), "3,7,8");
    assert_eq!(entity_set_active_value(2, &[7, 8, 9]), "2,7,8");
    assert_eq!(entity_set_active_value(0, &[]), "0");
}

#[test]
fn trace_differ_emits_only_on_change() {
    let mut differ = TraceDiffer::new();
    assert_eq!(
        differ.emit_field(0, "Save.sound", "1"),
        Some("0\tSave.sound\t1\n".to_string())
    );
    assert_eq!(differ.emit_field(1, "Save.sound", "1"), None);
    assert_eq!(
        differ.emit_field(2, "Save.sound", "0"),
        Some("2\tSave.sound\t0\n".to_string())
    );
    let lines = differ.emit_set(3, "Field.units", &[1, 2, 3], 2, &[7, 8]);
    assert_eq!(
        lines,
        [
            "3\tField.units.data\t3#fd77935d\n".to_string(),
            "3\tField.units.activeIdx\t2,7,8\n".to_string(),
        ]
    );
    assert!(
        differ
            .emit_set(4, "Field.units", &[1, 2, 3], 2, &[7, 8])
            .is_empty()
    );
    assert_eq!(
        differ.emit_pool(5, "Hands", "0:1,2>9|x;"),
        Some("5\tPool.Hands\t0:1,2>9|x;\n".to_string())
    );
    assert_eq!(differ.emit_pool(6, "Hands", "0:1,2>9|x;"), None);
    assert_eq!(
        differ.emit_pool(7, "Hands", ""),
        Some("7\tPool.Hands\t-\n".to_string())
    );
    let notes = vec![("Pos.a".to_string(), "1,2".to_string())];
    assert_eq!(differ.emit_notes(8, &notes), ["8\tPos.a\t1,2\n"]);
    assert!(differ.emit_notes(9, &notes).is_empty());
    assert_eq!(
        pool_object_segment(0, Some(("1", "2")), Some("9"), &["x".to_string()]),
        "0:1,2>9|x;"
    );
    assert_eq!(pool_object_segment(3, None, None, &[]), "3;");
}
