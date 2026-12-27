//! Gate tests for the pass-3 replay-share adaptation
//! (`share0551`).

use std::collections::HashSet;
use torogao_maji_iki_core::share0551::*;

#[test]
fn header_parse_defaults_and_rules() {
    let text = "#build=1.0\n#replay_ver=34\n#stage=3\n#frames=1000\n#ta_frames=-1\n#cleared=1\n#score=12\n#score_exp=3\n#hands=a,b\n#loop=oops\n#tier=0\n#id=abc\nF 0 0 0\n#stage=9\n";
    let h = parse_replay_header(text);
    assert_eq!(h.stage, 3, "parsing stops at the first body line");
    assert_eq!(h.replay_ver, 34);
    assert!(h.bgm_floor_reset, "default true; only \"0\" clears");
    assert_eq!(h.time_frames(), 1000, "ta_frames -1 falls back to frames");
    assert!(h.cleared);
    assert_eq!(h.hands, vec!["a".to_string(), "b".to_string()]);
    assert_eq!(h.loop_, -1, "unparseable loop reads -1");
    assert_eq!(h.tier, 1, "tier below 1 reads 1");
    assert_eq!(h.score, 12);
    assert_eq!(h.inmon_lv, -1, "absent inmon_lv defaults to -1");
    let h2 = parse_replay_header("#bgm_floor_reset=0\n#stage=0\n");
    assert!(!h2.bgm_floor_reset);
    assert_eq!(h2.stage, 20, "stage 0 keeps the 20 default");
    assert!(is_playable_ver(34));
    assert!(!is_playable_ver(33));
    assert_eq!(
        compare_score(2, 0, 1, 99),
        std::cmp::Ordering::Greater,
        "score compare is lexicographic"
    );
    assert_eq!(best_key(3, "B"), "3:B");
}

#[test]
fn best_slot_policy() {
    let run = RunResult {
        score: 10,
        score_exp: 1,
        cleared: true,
        ta_frames: 500,
        acme_max: 7,
        acme_max_exp: 2,
    };
    // Stage 20: only the B slot, by score.
    let updates = best_updates_for_write(20, &run, None, None, None);
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].slot, "B");
    assert_eq!(updates[0].new_desc, "10:1");
    assert_eq!(updates[0].old_desc, "-");
    // Other stages: T and A can both fire.
    let updates = best_updates_for_write(3, &run, None, None, None);
    assert_eq!(updates.len(), 2);
    assert_eq!(updates[0].slot, "T");
    assert_eq!(updates[1].slot, "A");
    // A slower TA run does not take T; a worse acme does not take A.
    let best_t = ReplayHeader {
        ta_frames: 400,
        ..ReplayHeader::default()
    };
    let best_a = ReplayHeader {
        acme_max: 9,
        ..ReplayHeader::default()
    };
    let updates = best_updates_for_write(3, &run, None, Some(&best_t), Some(&best_a));
    assert!(updates.is_empty());
    // Negative scores never take B.
    let mut run2 = run;
    run2.score = -1;
    assert!(best_updates_for_write(20, &run2, None, None, None).is_empty());
    // ForSlot resolution.
    let best = vec![ReplayHeader::default(); 3];
    let list = vec![ReplayHeader::default(); 2];
    assert_eq!(for_slot("B", &best, &list), Some((true, 0)));
    assert_eq!(for_slot("2", &best, &list), Some((false, 1)));
    assert_eq!(for_slot("3", &best, &list), None);
    assert_eq!(for_slot("x", &best, &list), None);
}

#[test]
fn migrated_text_transform() {
    let src = "#id=srcid\n#stage=3\n#seed=42\n#nick=old\n#other=x\nbody line\n";
    let new = "#id=newid\n#stage=9\n#seed=1\n#extra=y\nF 1 1 1\n";
    // The new text's body id must match its #id for the
    // self-check; compute it the way the game would.
    let body_id = torogao_maji_iki_core::formats0551::replay_body_id(
        &torogao_maji_iki_core::formats0551::replay_body_lines(new),
    );
    let new = new.replace("newid", &body_id);
    let (out, id) = write_migrated_text(&new, src).expect("migration succeeds");
    assert_eq!(id, body_id);
    assert!(
        out.contains("#stage=3\n"),
        "inherit keys take the source value: {out}"
    );
    assert!(out.contains("#seed=42\n"));
    assert!(out.contains("#extra=y\n"), "non-inherit keys pass through");
    assert!(
        out.contains(&format!("#id={body_id}\n#migrated_from=srcid\n")),
        "migrated_from follows the id line: {out}"
    );
    // A tampered id fails the self-check.
    assert!(write_migrated_text("#id=zzz\nF 1 1 1\n", src).is_none());
}

#[test]
fn export_share_text_transform() {
    let text = "#id=old\n#stage=3\n#start_state=PAYLOAD\nF 1 1 1\n";
    let body_id = torogao_maji_iki_core::formats0551::replay_body_id(
        &torogao_maji_iki_core::formats0551::replay_body_lines(text),
    );
    let mut header = parse_replay_header(text);
    header.id = body_id.clone();
    let strip = |_: &str| Some("STRIPPED".to_string());
    let peek = |_: &str| Some(String::new());
    let out = export_for_share_text(text, &header, false, false, &strip, &peek).unwrap();
    assert!(
        out.contains(&format!("#id={body_id}\n#start_state=STRIPPED\n")),
        "{out}"
    );
    assert!(!out.contains("#id=old"));
    // A clabo id left in the start state fails the self-check.
    let peek_bad = |_: &str| Some("leftover".to_string());
    assert_eq!(
        export_for_share_text(text, &header, false, false, &strip, &peek_bad),
        Err(ExportFail::SelfCheck)
    );
    // A strip failure is its own reason.
    let strip_none = |_: &str| None;
    assert_eq!(
        export_for_share_text(text, &header, false, false, &strip_none, &peek),
        Err(ExportFail::StartState)
    );
    assert!(verify_replay_id(text, &body_id));
    assert!(!verify_replay_id(text, "deadbeefdeadbeef"));
}

struct MockCal;

impl ShareCal for MockCal {
    fn dungeon_data(&self, stage: i32) -> i32 {
        match stage {
            1 => 25, // rank 2
            3 => 40, // rank 4
            _ => -1,
        }
    }
    fn boss_rank_count(&self, _stage: i32) -> i32 {
        4
    }
    fn shelf_tier(&self, _stage: i32) -> i32 {
        1
    }
    fn tier_boss_rank(&self, _stage: i32, _tier: i32) -> i32 {
        0
    }
    fn tier_boss_floor_step(&self, _stage: i32) -> i32 {
        10
    }
    fn replay_loop_pattern(&self, loop_: i32) -> i32 {
        loop_
    }
}

fn entry(id: &str, stage: i32) -> ShareEntry {
    ShareEntry {
        id: id.to_string(),
        replay_ver: 34,
        stage,
        clear_rank: 3,
        cleared: 1,
        floor: 5,
        frames: 600,
        ta_frames: -1,
        inmon_lv: 1,
        premium: 0,
        loop_: -1,
        tier: 1,
        ..ShareEntry::default()
    }
}

#[test]
fn index_filter_and_rank_arithmetic() {
    let cal = MockCal;
    assert_eq!(share_rank(Some(&cal), 1), 2);
    assert_eq!(share_rank(Some(&cal), 2), -1);
    assert_eq!(share_rank(None, 1), -1);
    assert_eq!(share_max_rank(None, 1), 0);
    assert_eq!(share_shelf_tier(None, 1), 1);
    assert_eq!(
        share_need(Some(&cal), 1),
        3,
        "need = rank+1 capped at max+1"
    );
    assert_eq!(clear_rank_at_run_end(Some(&cal), 20), -1);
    assert_eq!(clear_rank_at_run_end(Some(&cal), 3), 4);
    assert!(in_offer_range(Some(&cal), 1));
    assert!(!in_offer_range(Some(&cal), 2));
    // Filter: unplayable file skipped whole; hidden/dup/version
    // rules per entry.
    let e1 = entry("aaaaaaaaaaaaaaaa", 1);
    let mut e2 = entry("bbbbbbbbbbbbbbbb", 1);
    e2.hidden = 1;
    let mut e3 = entry("aaaaaaaaaaaaaaaa", 1);
    e3.floor = 9;
    let mut e4 = entry("cccccccccccccccc", 1);
    e4.replay_ver = 20;
    let (kept, skipped) = filter_index_entries(34, &[e1.clone(), e2, e3, e4]);
    assert!(!skipped);
    assert_eq!(
        kept.len(),
        1,
        "hidden, duplicate, and old-version entries drop"
    );
    assert_eq!(kept[0].floor, 5, "first duplicate wins");
    let (_, skipped) = filter_index_entries(20, &[e1]);
    assert!(skipped, "unplayable file version skips the file");
    assert_eq!(ver_of(&kept, "aaaaaaaaaaaaaaaa"), 34);
    assert_eq!(
        ver_of(&kept, "zzzzzzzzzzzzzzzz"),
        34,
        "unknown id reads current version"
    );
    assert_eq!(count_for_stage(&kept, 1), 1);
    assert_eq!(count_for_stage(&kept, 2), 0);
}

#[test]
fn candidates_filter_and_sort() {
    let cal = MockCal;
    let save = ShareSaveView {
        inmon_lv: 5,
        loop_counter: 0,
        unlocked_hands: &[],
        my_premium: 0,
        my_loop_pattern: -1,
    };
    let mut a = entry("aaaaaaaaaaaaaaaa", 1);
    a.helpful = 1;
    let mut b = entry("bbbbbbbbbbbbbbbb", 1);
    b.inmon_lv = 4; // further from the player's 5 than a's 1? |1-5|=4 vs |4-5|=1 -> b first
    let mut official = entry("cccccccccccccccc", 1);
    official.official = 1;
    let mut uncleared = entry("dddddddddddddddd", 1);
    uncleared.cleared = 0;
    let mut low_rank = entry("eeeeeeeeeeeeeeee", 1);
    low_rank.clear_rank = 1; // below need 3
    let list = vec![a, b, official, uncleared, low_rank];
    let out = share_candidates(&list, 1, &cal, &save, false, -1);
    assert_eq!(
        out.len(),
        2,
        "official drops when community records qualify"
    );
    assert_eq!(
        out[0].id, "bbbbbbbbbbbbbbbb",
        "closer inmon level sorts first"
    );
    assert_eq!(out[1].id, "aaaaaaaaaaaaaaaa");
    // With only the official record, it survives (the drop rule
    // needs a qualifying community record).
    let mut off = entry("cccccccccccccccc", 1);
    off.official = 1;
    let out = share_candidates(&[off], 1, &cal, &save, false, -1);
    assert_eq!(out.len(), 1, "official alone: kept");
}

#[test]
fn defeat_bookkeeping() {
    // Note a defeat on stage 2, floor 7, boss seen.
    let mut state = DefeatState {
        boss_seen_this_floor: true,
        ..DefeatState::default()
    };
    let out = state.note_return("通常処理", 2, false, 7);
    assert!(out.save_dirty);
    assert_eq!(state.last_defeat_stage, 2);
    assert_eq!(state.last_defeat_floor, 7);
    assert_eq!(state.last_defeat_boss, 1);
    assert_eq!(state.defeat_streak(2), 1);
    assert_eq!(state.defeat_floor_for(2), 7);
    assert_eq!(state.defeat_floor_for(3), -1, "stage mismatch reads -1");
    assert!(state.notice_pending);
    // The return-processing func clears the floor on stage change
    // and does not grow the streak.
    let out = state.note_return("帰還処理", 3, false, 0);
    assert_eq!(state.last_defeat_floor, -1);
    assert_eq!(state.defeat_streak(3), 0);
    assert!(
        out.events
            .iter()
            .any(|(n, _)| *n == "REPLAY_SHARE_DEFEAT_FLOOR_CLEAR")
    );
    // A replay in progress suppresses bookkeeping.
    let before = state.dungeon_defeat_streak;
    state.note_return("通常処理", 2, true, 5);
    assert_eq!(state.dungeon_defeat_streak, before);
    // Seek: shallow shared records report the skip.
    state.note_return("通常処理", 2, false, 7);
    let mut info = ReplayHeader {
        shared: true,
        stage: 2,
        floor: 3,
        id: "x".to_string(),
        ..ReplayHeader::default()
    };
    let (floor, event) = state.seek_floor_for(&info);
    assert_eq!(floor, -1);
    assert_eq!(event.unwrap().0, "REPLAY_SEEK_SKIP");
    info.floor = 9;
    assert_eq!(state.seek_floor_for(&info).0, 7);
    // Borrowed records never seek.
    info.borrow = true;
    state.apply_seek(&mut info, true);
    assert_eq!(info.seek_floor, -1);
}

#[test]
fn borrow_end_skip_order_and_done() {
    let base = BorrowEndInput {
        id: "aaaaaaaaaaaaaaaa".to_string(),
        handover: false,
        cleared: true,
        save_present: true,
        still_playing: false,
        stage: 1,
        clear_rank: 3,
        record_tier: 1,
        borrow_used_today: false,
        rank_up_succeeds: true,
        need: 3,
        rank_for: 2,
        shelf_tier: 1,
        max_rank: 4,
        dungeon_data: 25,
        current_borrowed_bits: 0,
        loop_counter: 7,
        loop_day: 2,
    };
    let skip_reason = |input: &BorrowEndInput| match borrow_play_end(input) {
        BorrowEnd::Skip { reason, .. } => reason,
        BorrowEnd::Done { .. } => panic!("expected skip"),
    };
    let mut i1 = base.clone();
    i1.handover = true;
    i1.cleared = false;
    assert_eq!(
        skip_reason(&i1),
        "handover",
        "handover precedes not_cleared"
    );
    let mut i2 = base.clone();
    i2.cleared = false;
    assert_eq!(skip_reason(&i2), "not_cleared");
    let mut i3 = base.clone();
    i3.clear_rank = 2;
    assert_eq!(skip_reason(&i3), "record_rank");
    let mut i4 = base.clone();
    i4.borrow_used_today = true;
    assert_eq!(skip_reason(&i4), "used_today");
    let mut i5 = base.clone();
    i5.rank_up_succeeds = false;
    assert_eq!(skip_reason(&i5), "no_rankup");
    // Success: bit (stage-1)*4 + (need-1) = 2, loop/day stamped.
    match borrow_play_end(&base) {
        BorrowEnd::Done {
            borrowed_bits,
            borrow_used_loop,
            borrow_used_day,
            event,
        } => {
            assert_eq!(borrowed_bits, 1 << 2);
            assert_eq!(borrow_used_loop, 7);
            assert_eq!(borrow_used_day, 2);
            assert_eq!(event.0, "REPLAY_BORROW_DONE");
        }
        BorrowEnd::Skip { reason, .. } => panic!("unexpected skip {reason}"),
    }
    // CanBorrowNow needs every gate.
    let now = BorrowNowInput {
        present: true,
        replay_busy: false,
        last_defeat_stage: 2,
        endpoint_empty: false,
        defeat_streak: 1,
        borrow_used_today: false,
        shelf_tier: 1,
        in_offer_range: true,
        candidates_nonempty: true,
    };
    assert!(can_borrow_now(&now));
    let mut used = now.clone();
    used.borrow_used_today = true;
    assert!(!can_borrow_now(&used));
}

#[test]
fn sent_sets_and_text_helpers() {
    assert!(is_safe_id("0123456789abcdef"));
    assert!(!is_safe_id("0123456789ABCDEF"));
    assert!(!is_safe_id("abc"));
    let set = parse_sent_set("0123456789abcdef\nnot-an-id\n  fedcba9876543210 \n");
    assert_eq!(set.len(), 2);
    let mut set2: HashSet<String> = HashSet::new();
    assert!(mark_sent(&mut set2, "aaaaaaaaaaaaaaaa"));
    assert!(!mark_sent(&mut set2, "aaaaaaaaaaaaaaaa"));
    assert_eq!(display_width("abあ"), 4);
    assert_eq!(parse_shelf_row("みんなのリプレイ3"), 3);
    assert_eq!(parse_shelf_row("みんなのリプレイ6"), -1);
    assert_eq!(parse_shelf_row("みんなのリプレイ"), -1);
    assert_eq!(parse_shelf_row("みんなのリプレイ 2"), -1);
    assert_eq!(dump_per_stage(|i| i * 10), "1:10;2:20;3:30;4:40");
    assert_eq!(shelf_column_dump(&[1, 2, 3, 4, 5, 6]), "1,2,3,4,5");
    // Bundle staleness.
    assert_eq!(bundle_age_sec(None, 100), -1);
    assert_eq!(bundle_age_sec(Some(50), 100), 50);
    assert!(bundle_refresh_due(
        true,
        false,
        "https://x",
        "https://x",
        3600
    ));
    assert!(!bundle_refresh_due(
        true,
        false,
        "https://x",
        "https://x",
        3599
    ));
    assert!(bundle_refresh_due(
        true,
        false,
        "https://x",
        "https://x",
        -1
    ));
    assert!(!bundle_refresh_due(
        true,
        false,
        "https://x",
        "https://y",
        7200
    ));
    assert!(!bundle_refresh_due(
        true,
        true,
        "https://x",
        "https://x",
        7200
    ));
}

struct MockText;

impl ShareText for MockText {
    fn local(&self, key: &str) -> String {
        match key {
            "replay_share_row_title" => "lv{0} f{1} {2}:{3}".to_string(),
            "replay_share_row_can" => "CAN".to_string(),
            "replay_share_row_lv_diff" => "lv+{0}".to_string(),
            "replay_share_row_hands_missing" => "hands-{0}".to_string(),
            "replay_share_row_official" => "OFFICIAL".to_string(),
            "replay_share_row_helpful" => "helpful {0}".to_string(),
            "replay_share_ask_title" => "ASK".to_string(),
            "replay_share_ask_body" => "BODY".to_string(),
            "rank_upload_ask_title" => "RASK".to_string(),
            "rank_upload_ask_body" => "RBODY".to_string(),
            "replay_share_fb_title" => "FBT".to_string(),
            "replay_share_fb_body" => "FBB".to_string(),
            "replay_borrow_confirm_title" => "borrow {0} to {1}".to_string(),
            "replay_borrow_confirm_body" => "BBODY".to_string(),
            _ => String::new(),
        }
    }
}

#[test]
fn replace_tags_substitution() {
    let texts = MockText;
    let save = ShareSaveView {
        inmon_lv: 5,
        loop_counter: 0,
        unlocked_hands: &[],
        my_premium: 0,
        my_loop_pattern: -1,
    };
    let mut row = entry("aaaaaaaaaaaaaaaa", 1);
    row.inmon_lv = 9;
    row.floor = 12;
    row.frames = 3661;
    row.helpful = 3;
    let rows: [Option<&ShareEntry>; 5] = [Some(&row), None, None, None, None];
    let ctx = ReplaceCtx {
        ask_is_rank: false,
        posted_text: Some("POSTED!"),
        borrow_stage_name: "Stage1".to_string(),
        borrow_need_minus_1: 2,
        share_stage_name: "S1".to_string(),
        rows,
        save: &save,
    };
    let out = replace_tags(
        "[SHAREASKTITLE]/[SHAREASKBODY]/[RANKPOSTED]/[BORROWTITLE]/[SHARESTAGE]/[SHARE1]/[SHARE1DESC]/[SHARE2]",
        &ctx,
        &texts,
    );
    assert_eq!(
        out,
        "ASK/BODY/POSTED!/borrow Stage1 to 2/S1/lv9 f12 1:01/lv+4\u{3000}helpful 3/"
    );
    // Row title time: 3661 frames at 60 fps = 61 s = 1:01.
    // Diff: lv gap 4; helpful suffix fits within width 40.
    // An official row always carries its suffix.
    let mut off = entry("bbbbbbbbbbbbbbbb", 1);
    off.official = 1;
    off.inmon_lv = 5;
    let rows2: [Option<&ShareEntry>; 5] = [Some(&off), None, None, None, None];
    let ctx2 = ReplaceCtx { rows: rows2, ..ctx };
    let out = replace_tags("[SHARE1DESC]", &ctx2, &texts);
    assert_eq!(out, "CAN\u{3000}OFFICIAL");
}
