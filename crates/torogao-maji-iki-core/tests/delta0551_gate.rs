//! Gate tests for the Maji_Iki 0.551 delta adaptation
//! (`delta0551` module). Each test names the comprehension-map
//! behaviour it pins.

use std::collections::BTreeMap;

use torogao_maji_iki_core::delta0551::*;

fn row(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|s| s.to_string()).collect()
}

#[test]
fn default_rig_has_36_bones_and_four_roots() {
    let rig = PoseRig::create_default();
    assert_eq!(rig.bones.len(), 36);
    let roots: Vec<i32> = rig
        .bones
        .iter()
        .filter(|b| b.parent_part_id == -1)
        .map(|b| b.part_id)
        .collect();
    assert_eq!(roots, vec![17, 19, 1001, 2001]);
    assert_eq!(rig.find(1007).unwrap().parent_part_id, 1002);
    assert!(rig.find(999).is_none());
}

#[test]
fn rig_children_and_descendants_follow_table_order() {
    let rig = PoseRig::create_default();
    let mut out = Vec::new();
    rig.collect_children(18, &mut out);
    assert_eq!(out, vec![8, 4, 22, 23, 26]);
    // Stack walk: self first, last child subtree first.
    let desc = rig.self_and_descendants(20);
    assert_eq!(desc, vec![20, 33, 36, 34, 35]);
    assert_eq!(rig.self_and_descendants(2007), vec![2007]);
}

#[test]
fn adv_frame_voice_on_pass() {
    let mut f = AdvAnimFrame::default();
    assert!(f.voice_on_pass(3));
    f.voice_every = 2;
    assert!(f.voice_on_pass(4));
    assert!(!f.voice_on_pass(3));
}

#[test]
fn duration_effects_grammar() {
    let mut f = AdvAnimFrame::default();
    let d = parse_duration_with_effects(
        "12yy1ty0ky2br1gcpt3bk1sio2ae12wik34wif56oo01/3se12345v50",
        &mut f,
    );
    assert_eq!(d, 12);
    assert_eq!(f.shake_yoko, 1);
    assert_eq!(f.shake_tate, 0);
    assert_eq!(f.shake_scale, 2);
    assert_eq!(f.breathe, 1);
    assert_eq!(f.se_gucyu_level, 0);
    assert_eq!(f.se_piston_level, 3);
    assert_eq!(f.se_bukkake_level, 1);
    assert_eq!(f.se_shiofuki_level, 2);
    assert_eq!(f.aegi_voice_chara, 1);
    assert_eq!(f.aegi_voice_level, 2);
    assert!(f.aegi_voice_soft);
    assert_eq!(f.iku_voice_chara, 3);
    assert_eq!(f.iku_voice_level, 4);
    assert!(f.iku_voice_soft);
    assert_eq!(f.iku_fin_voice_chara, 5);
    assert_eq!(f.iku_fin_voice_level, 6);
    assert_eq!(f.oho_voice_chara, 0);
    assert_eq!(f.oho_voice_level, 1);
    assert_eq!(f.voice_every, 3);
    assert_eq!(f.one_shot_se_id, "12345");
    assert_eq!(f.one_shot_se_volume, 50);
    assert_eq!(parse_duration_with_effects("", &mut f), 0);
    assert_eq!(parse_duration_with_effects("-5", &mut f), -5);
}

#[test]
fn adv_controller_parse_and_loop() {
    let mut c = AdvAnimController::default();
    c.parse(Some("10|2|20|3|LOOP:1"));
    assert_eq!(c.frames.len(), 2);
    assert!(c.is_loop);
    assert_eq!(c.loop_start_index, 1);
    assert_eq!(c.current_image_id(), 10);
    // Frame 0 holds 2 ticks.
    c.update();
    assert_eq!(c.current_frame_index, 0);
    c.update();
    assert_eq!(c.current_frame_index, 1);
    assert!(c.frame_changed);
    // Frame 1 holds 3 ticks, then loops back to index 1.
    c.update();
    c.update();
    assert_eq!(c.loop_count, 0);
    c.update();
    assert_eq!(c.loop_count, 1);
    assert_eq!(c.current_frame_index, 1);
    c.restart();
    assert_eq!(c.current_frame_index, 0);
    assert_eq!(c.loop_count, 0);
}

#[test]
fn adv_controller_once_and_hidden() {
    let mut c = AdvAnimController::default();
    c.parse(Some("7|1|8|1|ONCE"));
    assert!(!c.is_loop);
    c.update();
    assert_eq!(c.current_frame_index, 1);
    c.update();
    assert_eq!(c.current_frame_index, 1);
    assert!(!c.is_playing);
    assert!(!c.frame_changed);

    c.parse(Some("非表示"));
    assert_eq!(c.frames.len(), 1);
    assert!(!c.is_playing);
    c.parse(Some("42"));
    assert_eq!(c.current_image_id(), 42);
    assert!(!c.is_playing);
    c.parse(None);
    assert_eq!(c.current_image_id(), 0);
}

#[test]
fn adv_shake_levels() {
    let mut c = AdvAnimController::default();
    c.parse(Some("1|10yy2br0"));
    let s = c.compute_shake();
    assert!(s.active);
    assert_eq!(s.offset_x, 0.0); // sin(0) at counter 0
    c.update();
    let s = c.compute_shake();
    assert!(s.offset_x > 0.0);
    assert!(s.scale_y >= 1.0);
}

fn pose(name: &str) -> PoseData {
    PoseData {
        name: name.to_string(),
        flip_y: true,
        base_pos: [1.0, 2.0, 3.0],
        play_mode: PosePlayMode::Keyframe,
        author_driven_reactions: true,
    }
}

#[test]
fn pose_runtime_variant_and_cache() {
    let mut rt = PoseRuntime::new(|path: &str| {
        if path == SEIKOU_ROOM_RESOURCE || path == "SexPose/Alt" {
            Some(pose(path))
        } else {
            None
        }
    });
    assert!(rt.is_flip_y());
    assert!(rt.is_keyframe_mode());
    assert!(rt.is_author_reactions());
    assert_eq!(rt.base_pos([9.0, 9.0, 9.0]), [1.0, 2.0, 3.0]);
    assert!(rt.set_variant("Alt"));
    assert_eq!(rt.variant_name(), "Alt");
    assert!(!rt.set_variant("Missing"));
    assert_eq!(rt.variant_name(), "Alt");
    assert!(rt.set_variant("SeikouRoom"));
    assert_eq!(rt.variant_name(), "");
    // Editor selection epoch.
    rt.editor.set_part(5);
    let epoch = rt.editor.epoch;
    rt.editor.set_part(5);
    assert_eq!(rt.editor.epoch, epoch);
    rt.editor.set_part(6);
    assert_eq!(rt.editor.epoch, epoch + 1);
    // Clip edit U: default loop 628 over 628-duration clip.
    rt.scrub_t = 0.5;
    rt.editor.clip_anchor_t = 0.0;
    assert!((rt.compute_clip_edit_u(0.0, 628) - 0.5).abs() < 1e-6);
    assert_eq!(rt.compute_clip_edit_u(1256.0, 628), 1.0);
}

#[test]
fn frame_spurt_set_and_fire_cycle() {
    let mut spurt = FrameSpurt::default();
    assert!(!spurt.built());
    spurt.build(true);
    assert!(spurt.built());
    spurt.set(
        3,
        SpurtParams {
            linked: false,
            interval: 0,
            ticks: 2,
            max_on: 4,
            span_pct: 50,
        },
    );
    assert!(spurt.active());
    // Interval 0 fires exactly once.
    assert_eq!(spurt.tick(None, 1), 1);
    assert_eq!(spurt.tick(None, 1), 0);
    assert_ne!(spurt.summary(), "-");
    spurt.hide();
    assert!(!spurt.active());
    assert_eq!(spurt.summary(), "-");
}

#[test]
fn spurt_level_curve() {
    assert_eq!(spurt_level(10.0, 40, 4000, 20), 1.0);
    let mid = spurt_level(400.0, 40, 4000, 20);
    assert!(mid > 1.0 && mid < 20.0);
    assert_eq!(spurt_level(1_000_000.0, 40, 4000, 20), 20.0);
}

#[test]
fn refresh_routing() {
    let surface = FrameCellSurface {
        phone_mode: true,
        phone_present: true,
        slit_active: false,
        phone_uv_captured: true,
        wipe_active: true,
        wipe_row_index: 2,
        actual_index: 5,
    };
    let actions = refresh_frame_cell_live(&surface, false);
    assert_eq!(
        actions,
        vec![
            FrameCellAction::RestorePhoneUvDefault,
            FrameCellAction::ApplyWipeCell(2),
            FrameCellAction::ApplyWipeCounter(2),
            FrameCellAction::ApplyWipeSpurt(2),
            FrameCellAction::ApplyPhoneCounter(5),
            FrameCellAction::ApplyPhoneSpurt(5),
        ]
    );
    let actions = refresh_frame_cell_live(&surface, true);
    assert!(actions.contains(&FrameCellAction::ApplyPhoneCell));
    assert!(!actions.contains(&FrameCellAction::RestorePhoneUvDefault));
}

#[test]
fn replay_files_surface() {
    assert_eq!(viewer_stage_func(3), "リプレイ禁書庫03");
    assert_eq!(viewer_stage_func(20), "リプレイ禁書庫20");
    assert_eq!(parse_viewer_stage_func("リプレイ禁書庫20"), 20);
    assert_eq!(parse_viewer_stage_func("禁書庫選択"), -1);
    assert_eq!(rotate_prefix(20), "mushoku_");
    assert_eq!(rotate_prefix(3), "s03_");
    assert_eq!(best_slots(20), &[SLOT_BEST]);
    assert_eq!(best_slots(3), &[SLOT_TIME, SLOT_ACME]);
    assert_eq!(best_file(20, "B").unwrap(), "best_mushoku.detreplay.gz");
    assert_eq!(best_file(3, "T").unwrap(), "best_s03_time.detreplay.gz");
    assert!(best_file(3, "B").is_none());
    assert!(is_playable_ver(34));
    assert!(!is_playable_ver(33));
    assert_eq!(compare_score(2, 0, 1, 99), 1);
    assert_eq!(compare_score(1, 5, 1, 5), 0);
    assert_eq!(compare_score(1, 4, 1, 5), -1);
    // Body id: first 8 bytes of SHA-256 over "a\nb\n".
    let lines = body_lines("#h=1\n\nfoo\n#x\nbar\n");
    assert_eq!(lines, vec!["foo", "bar"]);
    let id = body_id(&lines);
    assert_eq!(id.len(), 16);
    assert_eq!(id, body_id(&["foo", "bar"]));
    assert_ne!(id, body_id(&["bar", "foo"]));
}

#[test]
fn replay_header_parse() {
    let text = "#DETREPLAY v2-run\n#build=0.551\n#replay_ver=34\n#stage=3\n#frames=120\n#ta_frames=-1\n#cleared=1\n#score=7\n#hands=a,b\n#tier=0\nbody line\n#stage=9\n";
    let info = parse_replay_header(text, "p", false);
    assert_eq!(info.replay_ver, 34);
    assert_eq!(info.stage, 3); // header block stops at the body line
    assert_eq!(info.frames, 120);
    assert_eq!(info.time_frames(), 120);
    assert!(info.cleared);
    assert_eq!(info.hands, vec!["a".to_string(), "b".to_string()]);
    assert_eq!(info.tier, 1); // 0 clamps to 1
    assert!(is_playable(&info));
}

#[test]
fn best_update_policy() {
    let none = |_: &str| None;
    let r = RunResult {
        frames: 10,
        ta_frames: 50,
        cleared: true,
        score: 3,
        score_exp: 1,
        acme_max: 2,
        acme_max_exp: 0,
    };
    assert_eq!(best_updates(20, &r, &none), vec![SLOT_BEST]);
    assert_eq!(best_updates(3, &r, &none), vec![SLOT_TIME, SLOT_ACME]);
    let holder = ReplayInfo {
        score: 9,
        score_exp: 0,
        ..Default::default()
    };
    let some = |_: &str| Some(holder.clone());
    assert!(best_updates(20, &r, &some).is_empty());
    // Prune keeps the newest 5.
    let files = vec![("a", 1), ("b", 5), ("c", 3), ("d", 2), ("e", 4), ("f", 6)];
    assert_eq!(prune_candidates(files, 5), vec!["a"]);
}

#[test]
fn row_keys_disambiguate() {
    // Unique id wins.
    let rows = vec![row(&["A", "", "", "", "", "", "", "", "", "F1"])];
    assert_eq!(row_key(&rows, 0, false, 13), "A");
    // Duplicate id falls back to form.
    let rows = vec![
        row(&["A", "", "", "", "", "", "", "", "", "F1"]),
        row(&["A", "", "", "", "", "", "", "", "", "F2"]),
    ];
    let (keys, dup) = ensure_row_keys(&rows);
    assert_eq!(keys, vec!["F1".to_string(), "F2".to_string()]);
    assert_eq!(dup, 0);
    // Duplicate id + duplicate form disambiguated by aux column 10.
    let rows = vec![
        row(&["A", "", "", "", "", "", "", "", "", "F", "X"]),
        row(&["A", "", "", "", "", "", "", "", "", "F", "Y"]),
    ];
    let (keys, dup) = ensure_row_keys(&rows);
    assert_eq!(keys, vec!["F#X".to_string(), "F#Y".to_string()]);
    assert_eq!(dup, 0);
    // Unresolvable duplicates are counted.
    let rows = vec![
        row(&["A", "", "", "", "", "", "", "", "", "F", "X"]),
        row(&["A", "", "", "", "", "", "", "", "", "F", "X"]),
    ];
    let (_, dup) = ensure_row_keys(&rows);
    assert_eq!(dup, 2);
    // Empty id keys by form.
    let rows = vec![row(&["", "", "", "", "", "", "", "", "", "F9"])];
    assert_eq!(row_key(&rows, 0, false, 13), "F9");
}

#[test]
fn legacy_row_key_rules() {
    let r = row(&["性癖選択", "", "", "", "", "", "", "", "", "性癖選択・x"]);
    assert_eq!(legacy_row_key(&r, 12), "性癖選択・x");
    assert_eq!(legacy_row_key(&r, 11), "性癖選択");
    let r = row(&["何か", "", "", "", "", "", "", "", "", "性癖ランキング"]);
    assert_eq!(legacy_row_key(&r, 13), "性癖ランキング");
}

#[test]
fn map_key_alias_chain() {
    let mut aliases: BTreeMap<i32, BTreeMap<String, String>> = BTreeMap::new();
    aliases
        .entry(30)
        .or_default()
        .insert("old".to_string(), "mid".to_string());
    aliases
        .entry(32)
        .or_default()
        .insert("mid".to_string(), "new".to_string());
    assert_eq!(map_key(&aliases, 30, "old@5"), "new@5");
    assert_eq!(map_key(&aliases, 31, "old"), "old");
    assert_eq!(map_key(&aliases, 30, ""), "");
}

#[test]
fn row_confirm_contexts() {
    assert!(is_row_confirm("探索開始", false, 0, false));
    assert!(!is_row_confirm("タイトル", false, 0, false));
    assert!(!is_row_confirm("探索開始", true, 0, false));
    assert!(!is_row_confirm("探索開始", false, 1, false));
    assert!(!is_row_confirm("探索開始", false, 0, true));
}

#[test]
fn pick_application() {
    let aliases = BTreeMap::new();
    let no_slot = |_: &str, _: i32| None;
    let slot7 = |_: &str, _: i32| Some(7);
    let ctx = |menu: &str, key: &str, occ: i32, synth: bool, pending: bool| PickContext {
        current_menu: menu.to_string(),
        current_key: key.to_string(),
        current_occurrence: occ,
        is_synth_menu: synth,
        resummon_pending_nonempty: pending,
    };
    assert_eq!(
        apply_pick(
            "menu|key|0",
            34,
            &aliases,
            &ctx("menu", "key", 0, false, false),
            &no_slot
        ),
        PickOutcome::AlreadyThere
    );
    assert_eq!(
        apply_pick(
            "menu|key|0",
            34,
            &aliases,
            &ctx("other", "key", 0, false, false),
            &no_slot
        ),
        PickOutcome::MenuMismatch
    );
    assert_eq!(
        apply_pick(
            "garbage",
            34,
            &aliases,
            &ctx("menu", "key", 0, false, false),
            &no_slot
        ),
        PickOutcome::Ignored
    );
    assert_eq!(
        apply_pick(
            "menu|key|0",
            34,
            &aliases,
            &ctx("menu", "zz", 0, false, false),
            &slot7
        ),
        PickOutcome::Remapped(7)
    );
    assert_eq!(
        apply_pick(
            "探索再召喚|key|0",
            34,
            &aliases,
            &ctx("探索再召喚", "key", 1, true, true),
            &no_slot
        ),
        PickOutcome::RowKeep
    );
    assert_eq!(
        apply_pick(
            "menu|key|0",
            34,
            &aliases,
            &ctx("menu", "zz", 0, false, false),
            &no_slot
        ),
        PickOutcome::Missing
    );
}

struct FakeField {
    skills: BTreeMap<String, String>,
}

impl ResummonField for FakeField {
    fn hand_skill(&self, uid: &str) -> String {
        self.skills.get(uid).cloned().unwrap_or_default()
    }
    fn replace_hand_kind(&mut self, uid: &str, key: &str) -> String {
        let new_uid = format!("{uid}+");
        self.skills.insert(new_uid.clone(), key.to_string());
        new_uid
    }
    fn cursor_synth_uid(&self) -> String {
        "u1".to_string()
    }
}

#[test]
fn resummon_arm_finish_fix() {
    let mut state = ResummonState::default();
    state.arm(
        vec!["k1".to_string(), "k2".to_string()],
        "skillT".to_string(),
    );
    state.finish("u1");
    assert_eq!(state.pending.len(), 1);
    assert_eq!(state.pending[0].1.len(), 3); // candidates + target skill
    let mut field = FakeField {
        skills: BTreeMap::from([("u1".to_string(), "other".to_string())]),
    };
    assert!(state.try_fix_pick("k2", &mut field));
    assert_eq!(state.pending[0].0, "u1+");
    // Already-correct skill refuses the fix.
    let mut state2 = ResummonState::default();
    state2.arm(vec!["k1".to_string()], "t".to_string());
    state2.finish("u1");
    let mut field2 = FakeField {
        skills: BTreeMap::from([("u1".to_string(), "k1".to_string())]),
    };
    assert!(!state2.try_fix_at_cursor_row("k1", &mut field2));
}

#[test]
fn roll_matching() {
    let aliases = BTreeMap::new();
    let now = vec!["a".to_string(), "b".to_string()];
    match match_roll("m", "m|b,a", &now, 34, &aliases) {
        RollMatch::Ok { same_order } => assert!(!same_order),
        other => panic!("unexpected {other:?}"),
    }
    match match_roll("m", "m|a,b", &now, 34, &aliases) {
        RollMatch::Ok { same_order } => assert!(same_order),
        other => panic!("unexpected {other:?}"),
    }
    match match_roll("m", "x|a,b", &now, 34, &aliases) {
        RollMatch::Mismatch { mode_matches } => assert!(!mode_matches),
        other => panic!("unexpected {other:?}"),
    }
    assert!(same_members(
        &["a".to_string(), "a".to_string(), "b".to_string()],
        &["b".to_string(), "a".to_string(), "a".to_string()]
    ));
}

// -- Start state ------------------------------------------------------------

struct FakeSave {
    blob: SnapshotBlob,
    env: ViewerEnv,
    run: String,
    accum: RunAccum,
}

fn blob(clabo: &str, section_v: &str) -> SnapshotBlob {
    let mut sections = BTreeMap::new();
    sections.insert("skill".to_string(), vec![section_v.to_string()]);
    SnapshotBlob {
        data_version: 3,
        player: PlayerState {
            clabo_id: clabo.to_string(),
            tutorial_pause_on: 0,
            inmon_lv: 1,
        },
        sections,
    }
}

impl StartStateHost for FakeSave {
    fn capture_blob(&self) -> SnapshotBlob {
        self.blob.clone()
    }
    fn apply_blob(&mut self, blob: &SnapshotBlob, viewer_env: Option<&ViewerEnv>) {
        self.blob = blob.clone();
        if let Some(env) = viewer_env {
            self.env = env.clone();
        }
    }
    fn env(&self) -> ViewerEnv {
        self.env.clone()
    }
    fn run_id(&self) -> String {
        self.run.clone()
    }
    fn set_run_id(&mut self, id: &str) {
        self.run = id.to_string();
    }
    fn accum(&self) -> RunAccum {
        self.accum.clone()
    }
    fn set_accum(&mut self, accum: &RunAccum) {
        self.accum = accum.clone();
    }
}

#[test]
fn start_state_apply_and_restore() {
    let mut save = FakeSave {
        blob: blob("viewer", "orig"),
        env: ViewerEnv {
            nickname: "viewer".to_string(),
            ..Default::default()
        },
        run: "run-a".to_string(),
        accum: RunAccum {
            h_tama_get_count: 2,
            get_h_tama: 3,
            ..Default::default()
        },
    };
    let mut session = StartStateSession::default();
    assert_eq!(session.world_id(), 0);
    session.apply(&mut save, &blob("guest", "replay"), 100);
    assert!(session.active());
    assert_eq!(session.world_id(), 1);
    assert_eq!(save.blob.player.clabo_id, "guest");
    // Tick restore needs the home menu and a moved anchor.
    assert!(!session.tick_restore(&mut save, "ホーム", 100));
    assert!(session.tick_restore(&mut save, "ホーム", 101));
    assert!(!session.active());
    assert_eq!(save.blob.player.clabo_id, "viewer");
    assert_eq!(save.run, "run-a");
    // Force restore also restores accumulators.
    save.accum.h_tama_get_count = 99;
    session.apply(&mut save, &blob("guest", "replay"), 200);
    save.accum.h_tama_get_count = 7;
    assert!(session.force_restore(&mut save));
    assert_eq!(save.accum.h_tama_get_count, 99);
    // Share strip + peek.
    let stripped = StartStateSession::strip_for_share(&blob("secret", "x"));
    assert_eq!(stripped.player.clabo_id, "");
    assert_eq!(StartStateSession::peek_clabo_id(&blob("abc", "x")), "abc");
    // copy_into replaces.
    let mut dst = vec!["a".to_string()];
    copy_into(&mut dst, &["b".to_string(), "c".to_string()]);
    assert_eq!(dst, vec!["b".to_string(), "c".to_string()]);
}

// -- InputRecorder ------------------------------------------------------------

#[test]
fn recorder_lifecycle() {
    let mut rec = InputRecorder::default();
    assert!(!rec.is_recording_run());
    rec.on_run_anchor(
        RecordTags {
            run_stage: 3,
            run_seed: 42,
            ..Default::default()
        },
        true,
        None,
    );
    assert!(rec.is_recording_run());
    assert_eq!(rec.current_run_stage(), 3);
    rec.note_rank_run("rule", "caps");
    rec.record_pick(10, "m|k|0");
    rec.record_pick(10, "m|k|1");
    rec.record_pick(11, "m|k|2"); // new frame replaces the pending set
    assert_eq!(rec.pending_picks(), &["m|k|2".to_string()]);
    rec.record_mouse_op(11, "click", 2);
    assert_eq!(rec.pending_mouse_ops(), &["click 2".to_string()]);
    rec.record_directive("DET_ALIGN");
    rec.note_progress(4, true, (5, 6));
    rec.note_progress(2, false, (3, 0));
    // Suspend + resolve.
    assert!(rec.suspend_for_defeat_watch());
    assert!(rec.has_suspended_run());
    assert!(rec.resolve_suspended(true, true).is_none()); // player active blocks
    let kept = rec.resolve_suspended(true, false).unwrap();
    assert_eq!(kept.stage, 3);
    assert_eq!(kept.result.acme_max, 5);
    // Desync only sticks for migrations.
    rec.on_run_anchor(RecordTags::default(), false, Some("src".to_string()));
    assert!(rec.is_migrating());
    rec.on_playback_desync("rng");
    rec.on_playback_desync("later");
    let out = rec.finish_run();
    assert_eq!(out.migrate_failed_desync.as_deref(), Some("rng"));
    assert_eq!(out.migrate_source_path.as_deref(), Some("src"));
    // Abort.
    rec.on_run_anchor(
        RecordTags {
            run_stage: 7,
            ..Default::default()
        },
        false,
        None,
    );
    assert_eq!(rec.abort_run("x"), Some((0, 7)));
    assert!(!rec.is_recording_run());
    // Chaos run end.
    rec.on_run_anchor(RecordTags::default(), false, None);
    assert!(rec.tick_run_end(false, "探索完全完了").is_none());
    let out = rec.tick_run_end(true, "探索完全完了").unwrap();
    assert!(out.result.cleared);
}

// -- PlayLog ------------------------------------------------------------------

#[test]
fn playlog_counters() {
    let mut log = PlayLog::new("0.551");
    log.on_boot("20261220");
    log.on_boot("20261220"); // once only
    assert_eq!(log.row().boot, 1);
    log.note_enter(0, "20261220");
    log.note_enter(0, "20261220");
    log.note_clear(0, "20261220");
    log.note_death(9, "20261220"); // out of range: ignored
    log.note_floor(0, 12, "20261220");
    log.note_floor(0, 5, "20261220");
    assert_eq!(log.current_enter(0), 2);
    assert_eq!(log.current_clear(0), 1);
    assert_eq!(log.row().max_floor[0], 12);
    assert_eq!(log.row().last, "20261220");
    assert!(log.is_dirty());
    assert_eq!(lib_from_stage(7), 4);
    assert_eq!(lib_from_stage(20), 5);
    assert_eq!(lib_from_stage(6), -1);
    assert_eq!(current_lib(350.0), 2);
    assert_eq!(count_at_least(&[0, 1, 2, 2], 2), 2);
}

#[test]
fn playlog_input_classifier_edges() {
    let mut clf = InputClassifier::default();
    let a = clf.classify(RawInput {
        pad_stick_active: true,
        ..Default::default()
    });
    assert!(a[INPUT_PAD]);
    let a = clf.classify(RawInput {
        pad_stick_active: true,
        ..Default::default()
    });
    assert!(!a[INPUT_PAD]); // held stick does not recount
    let a = clf.classify(RawInput {
        key_any: true,
        touch: true,
        ..Default::default()
    });
    assert!(a[INPUT_KEY] && a[INPUT_TOUCH]);
    let log = PlayLog::new("0.551");
    let mut row = log.row().clone();
    note_input(&mut row, a);
    assert_eq!(row.input[INPUT_KEY], 1);
}

#[test]
fn playlog_snapshot_and_report() {
    let s = PlaySnapshot {
        loop_counter: 1,
        loop_day: 2,
        loop_time: 3,
        inmon_lv: 4,
        acme_lv: 5,
        acme_count_total: 6,
        study_power: [1, 2, 3, 4, 5, 6],
        deck_hands: 7,
        use_hands: 8,
        use_hands_max: 9,
        magic_key: 10,
        h_tama_get_count: 11,
        drink_count_total: 12,
        chaos_direct_count: 13,
        kinshoko_mix_clear: 14,
        chaos_stage_cleared: 15,
        mode_haitenai: 16,
        zetcho_revealed_by_century: [1, 2, 3, 4, 5],
        yoko_counts: [1, 2, 3],
        fadv_at_least_1: 4,
        fadv_total: 9,
        story_counts: [2, 1],
        language_id: 0,
        total_play_seconds: 100,
        survey_answer_count: 1,
        guide_seen: "g".to_string(),
    };
    let line = play_snapshot(&s);
    assert!(line.starts_with("loop=1;day=2/3;inmon=4;acme=5/6;study=1/2/3/4/5/6;hands=7/8/9;"));
    assert!(line.contains("zlink=1/2/3/4/5;yoko=1/2/3;fadv=4/9;story=2/1;"));
    assert!(line.ends_with("guide=g"));
    let report = build_report(&["v=0.551;boot=1".to_string()], &line);
    assert!(report.contains("[versions]\nv=0.551;boot=1\n"));
    assert!(report.contains("[snapshot]\n"));
}

// -- RunTrace -----------------------------------------------------------------

#[test]
fn runtrace_session() {
    let mut trace = TraceSession::default();
    assert!(!trace.arm(0, false, true));
    assert!(trace.arm(100, true, true));
    trace.add_target("Save", vec!["b".to_string(), "a".to_string()]);
    assert_eq!(
        trace.targets()[0].fields,
        vec!["a".to_string(), "b".to_string()]
    );
    trace.add_entity_sets("Field", &["hands".to_string(), "enemies".to_string()]);
    assert_eq!(
        trace.set_targets(),
        &["Field.enemies".to_string(), "Field.hands".to_string()]
    );
    trace.build_pool_types(&["Hands".to_string(), "Bullet".to_string()]);
    assert_eq!(
        trace.pool_types(),
        &["Bullet".to_string(), "Hands".to_string()]
    );
    assert_eq!(pool_extra_fields("Hands").len(), 5);
    assert!(pool_extra_fields("Bullet").is_empty());
    trace.note("k", "v1");
    trace.note("k", "v2");
    trace.note_pos("p", 1.5, -2.0);
    let notes = trace.notes_in_order();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0].1, "v2");
    assert_eq!(trace.tick(100 + TRACE_FRAMES), TraceTick::Active);
    assert_eq!(trace.tick(101 + TRACE_FRAMES), TraceTick::Closed);
    assert!(!trace.active());
}

// -- ReplayPlayer transport -----------------------------------------------------

fn playable_info() -> ReplayInfo {
    ReplayInfo {
        replay_ver: 34,
        stage: 3,
        seed: 42,
        ..Default::default()
    }
}

#[test]
fn transport_start_and_consume() {
    let mut t = ReplayTransport::default();
    // Version gate.
    let mut bad = playable_info();
    bad.replay_ver = 33;
    assert_eq!(
        t.start(
            &bad,
            vec![PlayerLine::Frame(RecordedFrame::neutral(), 1)],
            vec![],
            false,
            true,
            false
        ),
        Err(StartError::NotPlayable)
    );
    let body = vec![
        PlayerLine::Frame(
            RecordedFrame {
                x: 0.5,
                y: 0.0,
                mask: 1,
            },
            3,
        ),
        PlayerLine::Pick("m|k|0".to_string()),
        PlayerLine::Frame(RecordedFrame::neutral(), 1),
    ];
    t.start(
        &playable_info(),
        body,
        vec!["r1".to_string()],
        false,
        true,
        false,
    )
    .unwrap();
    assert_eq!(t.phase(), PlaybackPhase::ToMenu);
    // ToMenu press at home.
    match t.consume_frame("ホーム", false, -1, 0) {
        PlayerAction::Press { func, talk_id } => {
            assert_eq!(func, "禁書庫選択");
            assert_eq!(talk_id, 3);
        }
        other => panic!("unexpected {other:?}"),
    }
    match t.consume_frame("禁書庫選択", false, -1, 1) {
        PlayerAction::Press { func, .. } => assert_eq!(func, "探索選択03"),
        other => panic!("unexpected {other:?}"),
    }
    // WaitAnchor until the anchor arrives.
    assert_eq!(
        t.consume_frame("禁書庫選択", false, 0, 2),
        PlayerAction::Neutral
    );
    // Body: first frame expands to 3, pick rides the last expansion.
    match t.consume_frame("探索開始", false, 5, 5) {
        PlayerAction::Frame(f) => {
            assert_eq!(f.frame.mask, 1);
            assert!(f.picks.is_empty());
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(t.body_frame_this_tick(5).is_some());
    t.consume_frame("探索開始", false, 5, 6);
    match t.consume_frame("探索開始", false, 5, 7) {
        PlayerAction::Frame(f) => assert_eq!(f.picks, vec!["m|k|0".to_string()]),
        other => panic!("unexpected {other:?}"),
    }
    // The unconsumed pick hands over at logic-frame end.
    assert!(t.on_logic_frame_end());
    assert!(t.is_handed_over());
    // Rolls.
    let mut t2 = ReplayTransport::default();
    t2.start(
        &playable_info(),
        vec![PlayerLine::Frame(RecordedFrame::neutral(), 1)],
        vec!["a".to_string(), "b".to_string()],
        false,
        true,
        false,
    )
    .unwrap();
    assert_eq!(t2.next_recorded_roll().as_deref(), Some("a"));
    assert_eq!(t2.next_recorded_roll().as_deref(), Some("b"));
    assert_eq!(t2.next_recorded_roll(), None);
}

#[test]
fn transport_seek_cycle() {
    let mut t = ReplayTransport::default();
    t.start(
        &playable_info(),
        vec![PlayerLine::Frame(RecordedFrame::neutral(), 1)],
        vec![],
        false,
        true,
        false,
    )
    .unwrap();
    t.seek_begin(3, true);
    assert!(t.is_seeking());
    assert_eq!(t.seek_toast_key(), "replay_seek_floor");
    assert_eq!(t.on_floor_start(3, true), Some(SeekEvent::ToBoss));
    assert_eq!(t.seek_toast_key(), "replay_seek_boss");
    assert_eq!(t.on_boss_spawn(3), Some(SeekEvent::LandedBoss));
    assert!(t.take_seek_landed());
    assert!(!t.take_seek_landed());
    // Cancel: release arms, 0.6 s hold cancels.
    t.seek_begin(4, false);
    assert_eq!(t.tick_seek_cancel(false, 0.1, false), None);
    assert_eq!(t.tick_seek_cancel(true, 0.3, false), None);
    assert_eq!(
        t.tick_seek_cancel(true, 0.3, false),
        Some(SeekEvent::Cancelled)
    );
    // Floor missed while boss-seeking lands as boss_missed.
    t.seek_begin(2, true);
    assert_eq!(t.on_floor_start(2, true), Some(SeekEvent::ToBoss));
    assert_eq!(t.on_floor_start(3, false), Some(SeekEvent::BossMissed));
}

#[test]
fn transport_viewer_and_stop() {
    let mut t = ReplayTransport::default();
    t.start(
        &playable_info(),
        vec![PlayerLine::Frame(RecordedFrame::neutral(), 1)],
        vec![],
        false,
        true,
        false,
    )
    .unwrap();
    // Drive to Body.
    t.consume_frame("ホーム", false, -1, 0);
    t.consume_frame("禁書庫選択", false, -1, 1);
    t.consume_frame("探索開始", false, 5, 5);
    assert_eq!(
        t.update_viewer_input(
            ViewerEdges {
                pause: true,
                ..Default::default()
            },
            2,
            None
        ),
        "paused"
    );
    assert!(t.is_viewer_paused());
    assert_eq!(
        t.update_viewer_input(
            ViewerEdges {
                down: true,
                ..Default::default()
            },
            2,
            None
        ),
        "cursor"
    );
    assert_eq!(t.viewer_menu_cursor(), 1);
    assert_eq!(
        t.update_viewer_input(
            ViewerEdges {
                confirm: true,
                ..Default::default()
            },
            2,
            Some("視聴ポーズ再開")
        ),
        "resumed"
    );
    assert!(!t.is_viewer_paused());
    assert!(ReplayTransport::can_stop_now("探索開始", false, false));
    assert!(!ReplayTransport::can_stop_now("ホーム", false, false));
    assert!(!ReplayTransport::can_stop_now("探索開始", true, false));
    t.request_stop();
    let ev = t.tick("探索開始", true, false, true, false);
    assert_eq!(ev, TickEvent::Stopped);
    assert_eq!(t.phase(), PlaybackPhase::None);
    assert_eq!(t.return_to_viewer(), "home");
    assert_eq!(t.toast("hello"), Some("hello"));
    assert_eq!(t.toast(""), None);
}

#[test]
fn transport_snapshot_check() {
    let facts = SnapshotFacts {
        pos_x: 1.0,
        pos_y: 2.0,
        enemies: vec![(true, 10, 3, 4), (false, 99, 0, 0), (true, 5, 1, 1)],
        rng_state: 77,
        acme_exp: 8,
        floor: 3,
    };
    let line = check_snapshot(&facts);
    assert_eq!(line, "1 2 2 15 783 77 8 3");
    let mut t = ReplayTransport::default();
    let body = vec![
        PlayerLine::Frame(RecordedFrame::neutral(), 1),
        PlayerLine::Snapshot(line.clone()),
    ];
    t.start(&playable_info(), body, vec![], false, true, false)
        .unwrap();
    t.consume_frame("ホーム", false, -1, 0);
    t.consume_frame("禁書庫選択", false, -1, 1);
    t.consume_frame("探索開始", false, 5, 5);
    let checks = t.check_after_sim(5, &facts);
    assert_eq!(checks, vec![(line, true)]);
}

#[test]
fn transport_tail_timeout_handover() {
    let mut t = ReplayTransport::default();
    t.start(
        &playable_info(),
        vec![PlayerLine::Frame(RecordedFrame::neutral(), 1)],
        vec![],
        false,
        true,
        false,
    )
    .unwrap();
    t.consume_frame("ホーム", false, -1, 0);
    t.consume_frame("禁書庫選択", false, -1, 1);
    t.consume_frame("探索開始", false, 5, 5);
    // Exhaust the body -> Tail.
    t.consume_frame("探索開始", false, 5, 6);
    assert_eq!(t.phase(), PlaybackPhase::Tail);
    for _ in 0..TAIL_TIMEOUT_FRAMES {
        assert_eq!(
            t.tick("探索開始", true, false, false, false),
            TickEvent::None
        );
    }
    assert_eq!(
        t.tick("探索開始", true, false, false, false),
        TickEvent::HandoverTailTimeout
    );
    assert!(t.is_handed_over());
    assert_eq!(t.apply_directive("DET_ALIGN"), "det_align");
    assert_eq!(t.apply_directive("RESET_LATCHED"), "reset_latched");
    assert_eq!(t.apply_directive("WAT"), "ignored");
    assert_eq!(
        ReplayTransport::debug_play_request("a", "b").as_deref(),
        Some("b")
    );
    assert_eq!(ReplayTransport::debug_play_request("a", "a"), None);
}
