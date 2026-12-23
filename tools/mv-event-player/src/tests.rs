use super::*;

struct ScriptIo {
    log: Vec<String>,
    picks: Vec<usize>,
}
impl Io for ScriptIo {
    fn say(&mut self, text: &str) {
        self.log.push(text.to_string());
    }
    fn advance(&mut self) {}
    fn choose(&mut self, _options: &[String]) -> usize {
        self.picks.pop().unwrap_or(0)
    }
}

fn cmd(code: i64, indent: i64, params: Vec<Value>) -> Cmd {
    Cmd {
        code,
        indent,
        params,
    }
}
fn n(v: i64) -> Value {
    Value::Num(v as f64)
}
fn s(v: &str) -> Value {
    Value::Str(v.to_string())
}

fn empty_game() -> Game {
    let pack = json::parse(
        r#"{"title":"t","startMapId":1,"startX":0,"startY":0,"switches":["","sw1"],"variables":["","v1","v2"],"partyMembers":[1],
        "maps":[{"id":1,"name":"m1","w":2,"h":2,"tiles":[0,0,0,0],"events":[]},
                {"id":2,"name":"m2","w":2,"h":2,"tiles":[0,0,0,0],"events":[]}],
        "commonEvents":[]}"#,
    )
    .unwrap();
    Game::load(&pack, None)
}

#[test]
fn var_ops_and_conditional() {
    let mut g = empty_game();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    // v1 = 5; if v1 == 5 { v2 = 1 } else { v2 = 2 }
    let list = vec![
        cmd(122, 0, vec![n(1), n(1), n(0), n(0), n(5)]),
        cmd(111, 0, vec![n(1), n(1), n(0), n(5), n(0)]),
        cmd(122, 1, vec![n(2), n(2), n(0), n(0), n(1)]),
        cmd(411, 0, vec![]),
        cmd(122, 1, vec![n(2), n(2), n(0), n(0), n(2)]),
        cmd(412, 0, vec![]),
    ];
    run_list(&mut g, &mut io, 1, 1, list);
    assert_eq!(g.var(1), 5);
    assert_eq!(g.var(2), 1);
}

#[test]
fn conditional_false_takes_else() {
    let mut g = empty_game();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    let list = vec![
        cmd(122, 0, vec![n(1), n(1), n(0), n(0), n(3)]),
        cmd(111, 0, vec![n(1), n(1), n(0), n(5), n(0)]),
        cmd(122, 1, vec![n(2), n(2), n(0), n(0), n(1)]),
        cmd(411, 0, vec![]),
        cmd(122, 1, vec![n(2), n(2), n(0), n(0), n(2)]),
        cmd(412, 0, vec![]),
    ];
    run_list(&mut g, &mut io, 1, 1, list);
    assert_eq!(g.var(2), 2);
}

#[test]
fn text_and_choice_branch() {
    let mut g = empty_game();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![1],
    };
    let list = vec![
        cmd(101, 0, vec![s(""), n(0), n(0), n(2)]),
        cmd(401, 0, vec![s("hello")]),
        cmd(
            102,
            0,
            vec![Value::Arr(vec![s("a"), s("b")]), n(0), n(0), n(0), n(0)],
        ),
        cmd(402, 0, vec![n(0), s("a")]),
        cmd(122, 1, vec![n(1), n(1), n(0), n(0), n(10)]),
        cmd(402, 0, vec![n(1), s("b")]),
        cmd(122, 1, vec![n(1), n(1), n(0), n(0), n(20)]),
        cmd(404, 0, vec![]),
    ];
    run_list(&mut g, &mut io, 1, 1, list);
    assert_eq!(g.var(1), 20);
    assert!(io.log.iter().any(|l| l == "hello"));
    assert_eq!(g.stats.choices, 1);
    assert_eq!(g.stats.messages, 1);
}

#[test]
fn switch_and_transfer() {
    let mut g = empty_game();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    let list = vec![
        cmd(121, 0, vec![n(1), n(1), n(0)]),
        cmd(201, 0, vec![n(0), n(2), n(1), n(1), n(0), n(0)]),
    ];
    run_list(&mut g, &mut io, 1, 1, list);
    assert!(g.sw(1));
    assert_eq!(g.map_id, 2);
    assert_eq!(g.stats.transfers, 1);
}

#[test]
fn picture_show_records_and_counts_missing_asset() {
    let mut g = empty_game();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    let list = vec![cmd(
        231,
        0,
        vec![
            n(1),
            s("scene1"),
            n(0),
            n(0),
            n(0),
            n(0),
            n(100),
            n(100),
            n(255),
            n(0),
            n(0),
        ],
    )];
    run_list(&mut g, &mut io, 1, 1, list);
    assert_eq!(g.pictures.get(&1).map(|x| x.as_str()), Some("scene1"));
    assert_eq!(g.stats.pictures_missing, 1); // no --assets dir in test
}

/// Content-integrity gate: loads the real extracted content pack when
/// EI_CONTENT is set (gate script sets it); skipped otherwise.
#[test]
fn content_pack_integrity() {
    let Ok(path) = std::env::var("EI_CONTENT") else {
        return;
    };
    let text = std::fs::read_to_string(&path).unwrap();
    let pack = json::parse(&text).unwrap();
    let g = Game::load(&pack, None);
    assert_eq!(g.maps.len(), 59, "all 59 maps present");
    let events: usize = g.maps.values().map(|m| m.events.len()).sum();
    assert_eq!(events, 772, "all 772 events present");
    let cmds: usize = g
        .maps
        .values()
        .flat_map(|m| &m.events)
        .flat_map(|e| &e.pages)
        .map(|p| p.list.len())
        .sum::<usize>()
        + g.commons.values().map(|c| c.list.len()).sum::<usize>();
    assert!(cmds > 80_000, "command corpus present: {cmds}");
}

// ---- execution-proof extension tests (2026-12-23 lead lane) ----

fn game_with_event() -> Game {
    let tiles = vec!["0"; 400].join(",");
    let text = format!(
        r#"{{"title":"t","startMapId":1,"startX":0,"startY":0,"switches":["","sw1"],"variables":["","v1"],"partyMembers":[1],
        "maps":[{{"id":1,"name":"m1","w":20,"h":20,"tiles":[{tiles}],"events":[{{"id":5,"name":"ev","x":1,"y":1,"pages":[]}}]}}],
        "commonEvents":[]}}"#
    );
    let pack = json::parse(&text).unwrap();
    Game::load(&pack, None)
}

fn route_cmd(target: i64, route_json: &str) -> Cmd {
    cmd(205, 0, vec![n(target), json::parse(route_json).unwrap()])
}

#[test]
fn route_executes_on_this_event() {
    let mut g = game_with_event();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    let list = vec![route_cmd(
        -1,
        r#"{"list":[{"code":1},{"code":1},{"code":3},{"code":19},{"code":37},{"code":29,"parameters":[5]},{"code":15,"parameters":[30]},{"code":0}],"repeat":false,"skippable":false,"wait":true}"#,
    )];
    run_list(&mut g, &mut io, 1, 5, list);
    let st = g.ev_state[&(1, 5)];
    assert_eq!((st.x, st.y), (2, 3), "two downs + one right from (1,1)");
    assert_eq!(st.dir, (0, -1), "turn up");
    assert!(st.through);
    assert_eq!(st.speed, 5);
    assert_eq!(g.stats.routes_executed, 1);
    assert_eq!(g.stats.route_steps, 7);
    assert_eq!(g.stats.route_wait_frames, 30);
}

#[test]
fn route_executes_on_player() {
    let mut g = game_with_event();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    let list = vec![route_cmd(
        0,
        r#"{"list":[{"code":3},{"code":3},{"code":16},{"code":0}],"repeat":false,"skippable":false,"wait":true}"#,
    )];
    run_list(&mut g, &mut io, 1, 5, list);
    assert_eq!((g.px, g.py), (2, 0));
    assert_eq!(g.facing, (0, 1), "turn down");
}

#[test]
fn route_switch_steps_flip_switches() {
    let mut g = game_with_event();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    let list = vec![route_cmd(
        -1,
        r#"{"list":[{"code":27,"parameters":[1]},{"code":0}],"repeat":false,"skippable":false,"wait":false}"#,
    )];
    run_list(&mut g, &mut io, 1, 5, list);
    assert!(g.sw(1));
}

#[test]
fn video_state_machine_executes() {
    let dir = std::env::temp_dir().join(format!("ei-vid-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("vid1.webm"), b"0123456789").unwrap();
    let mut g = empty_game();
    g.movies_dir = Some(dir.clone());
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    let list = vec![
        cmd(355, 0, vec![s("ysp.VideoPlayer.newVideo('vid1.webm', 1)")]),
        cmd(655, 0, vec![s("ysp.VideoPlayer.playVideoById(1)")]),
        cmd(655, 0, vec![s("ysp.VideoPlayer.setLoopById(1)")]),
    ];
    run_list(&mut g, &mut io, 1, 1, list);
    assert_eq!(g.stats.scripts_executed, 1);
    assert_eq!(g.stats.video_news, 1);
    assert_eq!(g.stats.video_plays, 1);
    assert_eq!(g.stats.video_loops, 1);
    assert_eq!(g.video_files.get("vid1.webm"), Some(&10));
    let v = &g.videos[&1];
    assert!(v.playing && v.looping);
    let mut io2 = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    run_list(
        &mut g,
        &mut io2,
        1,
        1,
        vec![cmd(355, 0, vec![s("ysp.VideoPlayer.stopVideoById(1)")])],
    );
    assert!(!g.videos[&1].playing);
    assert_eq!(g.stats.video_stops, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn script_move_speed_variants_execute() {
    let mut g = empty_game();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    run_list(
        &mut g,
        &mut io,
        1,
        1,
        vec![cmd(355, 0, vec![s("$gamePlayer.setMoveSpeed(3);")])],
    );
    assert_eq!(g.player_speed, 3);
    run_list(
        &mut g,
        &mut io,
        1,
        1,
        vec![cmd(355, 0, vec![s("$gamePlayer.setMoveSpeed(4)")])],
    );
    assert_eq!(g.player_speed, 4);
    assert_eq!(g.stats.scripts_executed, 2);
    assert_eq!(g.stats.scripts_unhandled, 0);
}

#[test]
fn script_external_open_is_dispositioned_not_executed() {
    let mut g = empty_game();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    run_list(
        &mut g,
        &mut io,
        1,
        1,
        vec![cmd(
            355,
            0,
            vec![s(
                "require('nw.gui').Shell.openExternal('https://example.invalid/x');",
            )],
        )],
    );
    assert_eq!(g.stats.scripts_dispositioned, 1);
    assert_eq!(g.stats.scripts_executed, 0);
    assert!(g.trace.iter().any(|t| t.contains("dispositioned")));
}

#[test]
fn script_unknown_is_unhandled_not_dropped() {
    let mut g = empty_game();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    run_list(
        &mut g,
        &mut io,
        1,
        1,
        vec![cmd(355, 0, vec![s("$gameParty.gainGold(1)")])],
    );
    assert_eq!(g.stats.scripts_unhandled, 1);
    assert_eq!(g.stats.scripts_executed, 0);
}

#[test]
fn plugin_command_tint_executes() {
    let mut g = empty_game();
    let mut io = ScriptIo {
        log: vec![],
        picks: vec![],
    };
    run_list(
        &mut g,
        &mut io,
        1,
        1,
        vec![cmd(356, 0, vec![s("tint set #444444")])],
    );
    assert_eq!(g.tint, "#444444");
    assert_eq!(g.stats.plugin_cmds_executed, 1);
    run_list(
        &mut g,
        &mut io,
        1,
        1,
        vec![cmd(356, 0, vec![s("dance party now")])],
    );
    assert_eq!(g.stats.plugin_cmds_unhandled, 1);
}
