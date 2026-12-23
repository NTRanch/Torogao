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
    Cmd { code, indent, params }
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
    let mut io = ScriptIo { log: vec![], picks: vec![] };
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
    let mut io = ScriptIo { log: vec![], picks: vec![] };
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
    let mut io = ScriptIo { log: vec![], picks: vec![1] };
    let list = vec![
        cmd(101, 0, vec![s(""), n(0), n(0), n(2)]),
        cmd(401, 0, vec![s("hello")]),
        cmd(102, 0, vec![Value::Arr(vec![s("a"), s("b")]), n(0), n(0), n(0), n(0)]),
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
    let mut io = ScriptIo { log: vec![], picks: vec![] };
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
    let mut io = ScriptIo { log: vec![], picks: vec![] };
    let list = vec![cmd(231, 0, vec![n(1), s("scene1"), n(0), n(0), n(0), n(0), n(100), n(100), n(255), n(0), n(0)])];
    run_list(&mut g, &mut io, 1, 1, list);
    assert_eq!(g.pictures.get(&1).map(|x| x.as_str()), Some("scene1"));
    assert_eq!(g.stats.pictures_missing, 1); // no --assets dir in test
}

/// Content-integrity gate: loads the real extracted content pack when
/// EI_CONTENT is set (gate script sets it); skipped otherwise.
#[test]
fn content_pack_integrity() {
    let Ok(path) = std::env::var("EI_CONTENT") else { return };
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
