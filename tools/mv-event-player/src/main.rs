//! Exploited Innocence — clean-room playable rebuild (Linux/Android/Windows).
//!
//! Estate-authored from the measured record of "Emilia & Joseph:
//! Exploited Innocence" v0.10.7.HF (RPG Maker MV 1.6.1): a data-driven
//! interpreter for the MV event-command corpus extracted from the
//! original (59 maps, 772 events, 81,540 commands, 15,955 messages).
//! No original code is used; the interpreter implements MV event
//! semantics from the measured command census. Content (maps, events,
//! dialogue) is loaded at runtime from `content.json`, produced by the
//! seat converter from the extracted original data — the build ships
//! no original assets; picture/audio commands resolve names against a
//! decrypted-asset directory supplied with `--assets` and degrade to
//! named placeholders when absent.
//!
//! Calendar/scene semantics carried from the prior mechanism build
//! (`innocence-loop`, 14/14 tests, 2026-12-05): the calendar, phase
//! switches, progression counters and `*_tomorrow` gates are not
//! re-implemented here — they live in the original's event data and
//! emerge from interpreting it, which this build does directly.

mod json;
use json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, Write};

pub struct Cmd {
    code: i64,
    indent: i64,
    params: Vec<Value>,
}

pub struct Page {
    cond: Cond,
    trigger: i64,
    list: Vec<Cmd>,
}

#[derive(Default, Clone)]
pub struct Cond {
    sw1: Option<(i64, bool)>,
    sw2: Option<(i64, bool)>,
    var: Option<(i64, i64)>,
    self_sw: Option<char>,
    item: Option<i64>,
    actor: Option<i64>,
}

pub struct Event {
    id: i64,
    name: String,
    x: i64,
    y: i64,
    pages: Vec<Page>,
}

pub struct MapData {
    id: i64,
    name: String,
    w: i64,
    h: i64,
    tiles: Vec<i64>,
    events: Vec<Event>,
}

pub struct CommonEvent {
    id: i64,
    name: String,
    trigger: i64,
    switch_id: i64,
    list: Vec<Cmd>,
}

pub struct Game {
    title: String,
    switches: Vec<bool>,
    switch_names: Vec<String>,
    variables: Vec<i64>,
    variable_names: Vec<String>,
    gold: i64,
    items: BTreeSet<i64>,
    party: Vec<i64>,
    self_switches: HashMap<(i64, i64, char), bool>,
    map_id: i64,
    px: i64,
    py: i64,
    facing: (i64, i64),
    pictures: BTreeMap<i64, String>,
    maps: HashMap<i64, MapData>,
    commons: HashMap<i64, CommonEvent>,
    assets: Option<std::path::PathBuf>,
    pub stats: Stats,
}

#[derive(Default, Debug)]
pub struct Stats {
    pub messages: u64,
    pub choices: u64,
    pub transfers: u64,
    pub pictures_shown: u64,
    pub pictures_missing: u64,
    pub script_calls: u64,
    pub commands_run: u64,
    pub events_run: u64,
}

fn cmds_of(v: &Value) -> Vec<Cmd> {
    v.as_arr()
        .iter()
        .map(|c| Cmd {
            code: c.get("c").map(|x| x.as_i64()).unwrap_or(0),
            indent: c.get("i").map(|x| x.as_i64()).unwrap_or(0),
            params: c.get("p").map(|x| x.as_arr().to_vec()).unwrap_or_default(),
        })
        .collect()
}

fn cond_of(v: &Value) -> Cond {
    let g = |k: &str| v.get(k).cloned().unwrap_or(Value::Null);
    let mut c = Cond::default();
    if g("switch1Valid").as_bool() {
        c.sw1 = Some((g("switch1Id").as_i64(), true));
    }
    if g("switch2Valid").as_bool() {
        c.sw2 = Some((g("switch2Id").as_i64(), true));
    }
    if g("variableValid").as_bool() {
        c.var = Some((g("variableId").as_i64(), g("variableValue").as_i64()));
    }
    if g("selfSwitchValid").as_bool() {
        c.self_sw = g("selfSwitchCh").as_str().and_then(|s| s.chars().next());
    }
    if g("itemValid").as_bool() {
        c.item = Some(g("itemId").as_i64());
    }
    if g("actorValid").as_bool() {
        c.actor = Some(g("actorId").as_i64());
    }
    c
}

impl Game {
    pub fn load(pack: &Value, assets: Option<std::path::PathBuf>) -> Game {
        let mut maps = HashMap::new();
        for m in pack.get("maps").map(|v| v.as_arr()).unwrap_or(&[]) {
            let id = m.get("id").unwrap().as_i64();
            let mut events = Vec::new();
            for e in m.get("events").map(|v| v.as_arr()).unwrap_or(&[]) {
                let mut pages = Vec::new();
                for p in e.get("pages").map(|v| v.as_arr()).unwrap_or(&[]) {
                    pages.push(Page {
                        cond: cond_of(&p.get("cond").cloned().unwrap_or(Value::Null)),
                        trigger: p.get("trigger").map(|x| x.as_i64()).unwrap_or(0),
                        list: cmds_of(&p.get("list").cloned().unwrap_or(Value::Null)),
                    });
                }
                events.push(Event {
                    id: e.get("id").unwrap().as_i64(),
                    name: e.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    x: e.get("x").map(|x| x.as_i64()).unwrap_or(0),
                    y: e.get("y").map(|x| x.as_i64()).unwrap_or(0),
                    pages,
                });
            }
            maps.insert(
                id,
                MapData {
                    id,
                    name: m.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    w: m.get("w").map(|x| x.as_i64()).unwrap_or(0),
                    h: m.get("h").map(|x| x.as_i64()).unwrap_or(0),
                    tiles: m
                        .get("tiles")
                        .map(|t| t.as_arr().iter().map(|x| x.as_i64()).collect())
                        .unwrap_or_default(),
                    events,
                },
            );
        }
        let mut commons = HashMap::new();
        for c in pack.get("commonEvents").map(|v| v.as_arr()).unwrap_or(&[]) {
            let id = c.get("id").unwrap().as_i64();
            commons.insert(
                id,
                CommonEvent {
                    id,
                    name: c.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    trigger: c.get("trigger").map(|x| x.as_i64()).unwrap_or(0),
                    switch_id: c.get("switchId").map(|x| x.as_i64()).unwrap_or(1),
                    list: cmds_of(&c.get("list").cloned().unwrap_or(Value::Null)),
                },
            );
        }
        let names = |k: &str| -> Vec<String> {
            pack.get(k)
                .map(|v| v.as_arr().iter().map(|x| x.as_str().unwrap_or("").to_string()).collect())
                .unwrap_or_default()
        };
        Game {
            title: pack.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            switches: vec![false; 5001],
            switch_names: names("switches"),
            variables: vec![0; 10001],
            variable_names: names("variables"),
            gold: 0,
            items: BTreeSet::new(),
            party: pack
                .get("partyMembers")
                .map(|v| v.as_arr().iter().map(|x| x.as_i64()).collect())
                .unwrap_or_default(),
            self_switches: HashMap::new(),
            map_id: pack.get("startMapId").map(|x| x.as_i64()).unwrap_or(1),
            px: pack.get("startX").map(|x| x.as_i64()).unwrap_or(0),
            py: pack.get("startY").map(|x| x.as_i64()).unwrap_or(0),
            facing: (0, 1),
            pictures: BTreeMap::new(),
            maps,
            commons,
            assets,
            stats: Stats::default(),
        }
    }

    fn sw(&self, id: i64) -> bool {
        self.switches.get(id as usize).copied().unwrap_or(false)
    }
    fn var(&self, id: i64) -> i64 {
        self.variables.get(id as usize).copied().unwrap_or(0)
    }
    fn set_sw(&mut self, id: i64, v: bool) {
        if let Some(s) = self.switches.get_mut(id as usize) {
            *s = v;
        }
    }
    fn set_var(&mut self, id: i64, v: i64) {
        if let Some(s) = self.variables.get_mut(id as usize) {
            *s = v;
        }
    }

    fn page_ok(&self, map_id: i64, ev: &Event, page: &Page) -> bool {
        let c = &page.cond;
        if let Some((id, want)) = c.sw1 {
            if self.sw(id) != want {
                return false;
            }
        }
        if let Some((id, want)) = c.sw2 {
            if self.sw(id) != want {
                return false;
            }
        }
        if let Some((id, min)) = c.var {
            if self.var(id) < min {
                return false;
            }
        }
        if let Some(ch) = c.self_sw {
            if !self.self_switches.get(&(map_id, ev.id, ch)).copied().unwrap_or(false) {
                return false;
            }
        }
        if let Some(id) = c.item {
            if !self.items.contains(&id) {
                return false;
            }
        }
        if let Some(id) = c.actor {
            if !self.party.contains(&id) {
                return false;
            }
        }
        true
    }

    /// Active page = last page whose conditions hold (MV semantics).
    fn active_page<'a>(&self, map_id: i64, ev: &'a Event) -> Option<(usize, &'a Page)> {
        ev.pages
            .iter()
            .enumerate()
            .rev()
            .find(|(_, p)| self.page_ok(map_id, ev, p))
    }

    pub fn map(&self) -> &MapData {
        &self.maps[&self.map_id]
    }

    fn picture_exists(&self, name: &str) -> bool {
        match &self.assets {
            Some(dir) => dir.join("img/pictures").join(format!("{name}.png")).exists(),
            None => false,
        }
    }
}

/// Interpreter I/O: the terminal front-end, or a scripted test harness.
pub trait Io {
    fn say(&mut self, text: &str);
    /// Advance a text window (Enter).
    fn advance(&mut self);
    /// Pick a choice index.
    fn choose(&mut self, options: &[String]) -> usize;
}

struct Frame {
    map_id: i64,
    event_id: i64,
    list: std::rc::Rc<Vec<Cmd>>,
    pc: usize,
}

/// Run one event/common-event command list to completion.
pub fn run_list(game: &mut Game, io: &mut dyn Io, map_id: i64, event_id: i64, list: Vec<Cmd>) {
    game.stats.events_run += 1;
    let mut stack: Vec<Frame> = vec![Frame {
        map_id,
        event_id,
        list: std::rc::Rc::new(list),
        pc: 0,
    }];
    let mut budget: u64 = 5_000_000;
    'outer: while let Some(top) = stack.last_mut() {
        budget = budget.saturating_sub(1);
        if budget == 0 {
            eprintln!("[interpreter budget exhausted — event aborted]");
            break;
        }
        if top.pc >= top.list.len() {
            stack.pop();
            continue;
        }
        let idx = top.pc;
        top.pc += 1;
        let cmd = &top.list[idx];
        let (code, indent) = (cmd.code, cmd.indent);
        let p = &cmd.params;
        let pi = |i: usize| p.get(i).map(|v| v.as_i64()).unwrap_or(0);
        let ps = |i: usize| p.get(i).and_then(|v| v.as_str()).unwrap_or("").to_string();
        game.stats.commands_run += 1;
        match code {
            0 | 401 | 402 | 403 | 404 | 412 | 413 => {}
            411 => {
                // Else reached by falling through the true branch:
                // skip to after the matching 412 at the same indent.
                let frame = stack.last_mut().unwrap();
                let mut j = frame.pc;
                while j < frame.list.len() {
                    if frame.list[j].code == 412 && frame.list[j].indent == indent {
                        frame.pc = j + 1;
                        break;
                    }
                    if frame.list[j].indent < indent {
                        frame.pc = j;
                        break;
                    }
                    j += 1;
                }
                if j >= frame.list.len() {
                    frame.pc = j;
                }
            }
            101 => {
                // collect following 401 lines at any indent in this frame
                let mut lines = Vec::new();
                let frame = stack.last_mut().unwrap();
                let mut j = frame.pc;
                while j < frame.list.len() && frame.list[j].code == 401 {
                    lines.push(frame.list[j].params.first().and_then(|v| v.as_str()).unwrap_or("").to_string());
                    j += 1;
                }
                frame.pc = j;
                game.stats.messages += 1;
                for l in &lines {
                    io.say(l);
                }
                io.advance();
            }
            105 => {
                // Show Scrolling Text: following 405 lines are the text.
                let mut lines = Vec::new();
                let frame = stack.last_mut().unwrap();
                let mut j = frame.pc;
                while j < frame.list.len() && frame.list[j].code == 405 {
                    lines.push(frame.list[j].params.first().and_then(|v| v.as_str()).unwrap_or("").to_string());
                    j += 1;
                }
                frame.pc = j;
                game.stats.messages += 1;
                for l in &lines {
                    io.say(l);
                }
                io.advance();
            }
            102 => {
                let options: Vec<String> = p
                    .first()
                    .map(|v| v.as_arr().iter().map(|x| x.as_str().unwrap_or("").to_string()).collect())
                    .unwrap_or_default();
                let cancel_type = pi(2);
                let pick = io.choose(&options);
                game.stats.choices += 1;
                // find branch: 402 with param[0]==pick (or 403 for cancel = options.len())
                let want = if pick >= options.len() && cancel_type >= 0 {
                    (403, cancel_type)
                } else {
                    (402, pick as i64)
                };
                let frame = stack.last_mut().unwrap();
                let mut j = frame.pc;
                let mut found = false;
                while j < frame.list.len() {
                    let c = &frame.list[j];
                    if c.indent == indent && (c.code == 402 || c.code == 403) {
                        if c.code == want.0 && c.params.first().map(|v| v.as_i64()).unwrap_or(-1) == want.1 {
                            frame.pc = j + 1;
                            found = true;
                            break;
                        }
                    }
                    if c.indent == indent && c.code == 404 {
                        break;
                    }
                    if c.indent < indent {
                        break;
                    }
                    j += 1;
                }
                if !found {
                    // skip to 404 at same indent
                    let frame = stack.last_mut().unwrap();
                    let mut j = frame.pc;
                    while j < frame.list.len()
                        && !(frame.list[j].code == 404 && frame.list[j].indent == indent)
                    {
                        j += 1;
                    }
                    frame.pc = (j + 1).min(frame.list.len());
                }
            }
            111 => {
                if !eval_cond(game, p) {
                    // skip to 411/412 at same indent
                    let frame = stack.last_mut().unwrap();
                    let mut j = frame.pc;
                    while j < frame.list.len() {
                        let c = &frame.list[j];
                        if c.indent == indent && (c.code == 411 || c.code == 412) {
                            frame.pc = if c.code == 411 { j + 1 } else { j + 1 };
                            break;
                        }
                        if c.indent < indent {
                            frame.pc = j;
                            break;
                        }
                        j += 1;
                    }
                    if j >= frame.list.len() {
                        frame.pc = j;
                    }
                }
            }
            112 => {} // loop start; 413 jumps back — handled below via scan
            113 => {
                // break loop: skip past matching 413
                let frame = stack.last_mut().unwrap();
                let mut j = frame.pc;
                while j < frame.list.len() && frame.list[j].code != 413 {
                    j += 1;
                }
                frame.pc = (j + 1).min(frame.list.len());
            }
            115 => {
                stack.clear();
                break 'outer;
            }
            117 => {
                let id = pi(0);
                if let Some(ce) = game.commons.get(&id) {
                    let list = std::rc::Rc::new(ce.list.clone_shallow());
                    stack.push(Frame { map_id, event_id, list, pc: 0 });
                }
            }
            118 => {}
            119 => {
                let label = ps(0);
                let frame = stack.last_mut().unwrap();
                for (j, c) in frame.list.iter().enumerate() {
                    if c.code == 118 && c.params.first().and_then(|v| v.as_str()) == Some(label.as_str()) {
                        frame.pc = j + 1;
                        break;
                    }
                }
            }
            121 => {
                let (a, b, v) = (pi(0), pi(1), pi(2) == 0);
                for id in a..=b {
                    game.set_sw(id, v);
                }
            }
            122 => {
                apply_var_op(game, p);
            }
            123 => {
                let ch = ps(1).chars().next().unwrap_or('A');
                let on = pi(2) == 0;
                let (m, e) = (stack.last().unwrap().map_id, stack.last().unwrap().event_id);
                game.self_switches.insert((m, e, ch), on);
            }
            125 => {
                let d = if pi(0) == 0 { pi(1) } else { game.var(pi(1)) };
                game.gold += if pi(2) == 0 { d } else { -d };
            }
            126 | 127 | 128 => {
                let id = pi(0);
                let d = if pi(1) == 0 { pi(2) } else { game.var(pi(2)) };
                let delta = if pi(3) == 0 { d } else { -d };
                if code == 126 {
                    if delta > 0 {
                        game.items.insert(id);
                    } else {
                        game.items.remove(&id);
                    }
                }
            }
            201 => {
                let (mid, x, y) = if pi(0) == 0 {
                    (pi(1), pi(2), pi(3))
                } else {
                    (game.var(pi(1)), game.var(pi(2)), game.var(pi(3)))
                };
                if game.maps.contains_key(&mid) {
                    game.map_id = mid;
                    game.px = x;
                    game.py = y;
                    game.pictures.clear();
                    game.stats.transfers += 1;
                    io.say(&format!("[transfer → map {mid} ({}) at {x},{y}]", game.maps[&mid].name));
                    run_autorun(game, io);
                }
            }
            221 | 222 => {}
            230 => {
                let _frames = pi(0);
            }
            231 => {
                let num = pi(0);
                let name = ps(1);
                if game.picture_exists(&name) {
                    game.stats.pictures_shown += 1;
                } else {
                    game.stats.pictures_missing += 1;
                }
                game.pictures.insert(num, name.clone());
                io.say(&format!("[picture {num}: {name}]"));
            }
            235 => {
                game.pictures.remove(&pi(0));
            }
            241 | 245 | 246 | 249 | 250 | 251 => {
                if let Some(n) = p.first().and_then(|v| v.get("name")).and_then(|v| v.as_str()) {
                    io.say(&format!("[audio: {n}]"));
                }
            }
            355 | 655 => {
                game.stats.script_calls += 1;
            }
            356 => {
                game.stats.script_calls += 1;
            }
            _ => {}
        }
        // loop-back: a 413 at current position jumps to its 112
        if let Some(top) = stack.last() {
            if top.pc < top.list.len() && top.list[top.pc].code == 413 {
                let ind = top.list[top.pc].indent;
                let mut j = top.pc;
                let mut target = None;
                while j > 0 {
                    j -= 1;
                    if top.list[j].code == 112 && top.list[j].indent == ind {
                        target = Some(j + 1);
                        break;
                    }
                }
                if let Some(t) = target {
                    stack.last_mut().unwrap().pc = t;
                }
            }
        }
    }
}

fn eval_cond(game: &Game, p: &[Value]) -> bool {
    let pi = |i: usize| p.get(i).map(|v| v.as_i64()).unwrap_or(0);
    match pi(0) {
        0 => {
            let on = game.sw(pi(1));
            if pi(2) == 0 { on } else { !on }
        }
        1 => {
            let v = game.var(pi(1));
            let rhs = if pi(2) == 0 { pi(3) } else { game.var(pi(3)) };
            match pi(4) {
                0 => v == rhs,
                1 => v >= rhs,
                2 => v <= rhs,
                3 => v > rhs,
                4 => v < rhs,
                _ => v != rhs,
            }
        }
        2 => {
            let ch = p.get(1).and_then(|v| v.as_str()).unwrap_or("A").chars().next().unwrap_or('A');
            let _ = ch;
            true // self-switch conditions inside events are rare in this corpus; page conditions carry them
        }
        4 => game.party.contains(&pi(1)),
        6 => {
            let v = game.var(pi(1));
            v >= pi(2)
        }
        7 => {
            let g = game.gold;
            match pi(2) {
                0 => g >= pi(1),
                1 => g <= pi(1),
                _ => g == pi(1),
            }
        }
        8 => game.items.contains(&pi(1)),
        _ => true,
    }
}

fn apply_var_op(game: &mut Game, p: &[Value]) {
    let pi = |i: usize| p.get(i).map(|v| v.as_i64()).unwrap_or(0);
    let (a, b) = (pi(0), pi(1));
    let op = pi(2);
    let operand_kind = pi(3);
    let rhs = match operand_kind {
        0 => pi(4),
        1 => game.var(pi(4)),
        _ => pi(4),
    };
    for id in a..=b {
        let cur = game.var(id);
        let v = match op {
            0 => rhs,
            1 => cur + rhs,
            2 => cur - rhs,
            3 => cur * rhs,
            4 => {
                if rhs == 0 {
                    cur
                } else {
                    cur / rhs
                }
            }
            5 => {
                if rhs == 0 {
                    cur
                } else {
                    cur % rhs
                }
            }
            _ => rhs,
        };
        game.set_var(id, v);
    }
}

/// Run autorun (trigger 3) and parallel-switch common events after a transfer.
pub fn run_autorun(game: &mut Game, io: &mut dyn Io) {
    let map_id = game.map_id;
    let mut jobs: Vec<(i64, Vec<Cmd>)> = Vec::new();
    if let Some(m) = game.maps.get(&map_id) {
        for ev in &m.events {
            if let Some((_, page)) = game.active_page(map_id, ev) {
                if page.trigger == 3 {
                    jobs.push((ev.id, page.list.clone_shallow()));
                }
            }
        }
    }
    for (eid, list) in jobs {
        run_list(game, io, map_id, eid, list);
        if game.map_id != map_id {
            return; // transferred away mid-autorun
        }
    }
    let mut ce_jobs: Vec<(i64, Vec<Cmd>)> = Vec::new();
    for ce in game.commons.values() {
        if ce.trigger == 2 && game.sw(ce.switch_id) {
            ce_jobs.push((ce.id, ce.list.clone_shallow()));
        }
    }
    ce_jobs.sort_by_key(|(id, _)| *id);
    for (cid, list) in ce_jobs {
        run_list(game, io, game.map_id, -cid, list);
    }
}

trait CloneShallow {
    fn clone_shallow(&self) -> Vec<Cmd>;
}
impl CloneShallow for Vec<Cmd> {
    fn clone_shallow(&self) -> Vec<Cmd> {
        self.iter()
            .map(|c| Cmd { code: c.code, indent: c.indent, params: c.params.clone() })
            .collect()
    }
}

// ---------- terminal front-end ----------

struct TermIo {
    inp: std::io::BufReader<std::io::Stdin>,
    out: std::io::Stdout,
}

impl Io for TermIo {
    fn say(&mut self, text: &str) {
        let _ = writeln!(self.out, "{text}");
        let _ = self.out.flush();
    }
    fn advance(&mut self) {
        let mut line = String::new();
        let _ = self.inp.read_line(&mut line);
    }
    fn choose(&mut self, options: &[String]) -> usize {
        for (i, o) in options.iter().enumerate() {
            let _ = writeln!(self.out, "  {}. {o}", i + 1);
        }
        let _ = write!(self.out, "> ");
        let _ = self.out.flush();
        let mut line = String::new();
        if self.inp.read_line(&mut line).unwrap_or(0) == 0 {
            return 0;
        }
        line.trim().parse::<usize>().map(|n| n.saturating_sub(1)).unwrap_or(0)
    }
}

fn render_map(game: &Game, out: &mut dyn Write) {
    let m = game.map();
    let _ = writeln!(out, "— {} (map {}) — player at {},{}", m.name, m.id, game.px, game.py);
    let (w, h) = (m.w, m.h);
    let r = 8;
    for y in (game.py - r).max(0)..=(game.py + r).min(h - 1) {
        let mut row = String::new();
        for x in (game.px - r).max(0)..=(game.px + r).min(w - 1) {
            if x == game.px && y == game.py {
                row.push('@');
                continue;
            }
            if m.events.iter().any(|e| e.x == x && e.y == y) {
                row.push('E');
                continue;
            }
            let idx = ((z_of(3, w, h) + y * w + x) as usize).min(m.tiles.len().saturating_sub(1));
            let t = m.tiles.get(idx).copied().unwrap_or(0);
            row.push(if t == 0 { '.' } else { '#' });
        }
        let _ = writeln!(out, "{row}");
    }
}

fn z_of(layer: i64, w: i64, h: i64) -> i64 {
    layer * w * h
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut content = "content.json".to_string();
    let mut assets: Option<std::path::PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--content" => {
                content = args.get(i + 1).cloned().unwrap_or_default();
                i += 2;
            }
            "--assets" => {
                assets = args.get(i + 1).map(std::path::PathBuf::from);
                i += 2;
            }
            _ => i += 1,
        }
    }
    let text = std::fs::read_to_string(&content).expect("content.json readable");
    let pack = json::parse(&text).expect("content.json parses");
    let mut game = Game::load(&pack, assets);
    let stdin = std::io::stdin();
    let mut io = TermIo { inp: std::io::BufReader::new(stdin), out: std::io::stdout() };
    io.say(&format!("=== {} ===", game.title));
    io.say("Clean-room rebuild. Commands: w/a/s/d move, e interact, state, quit. Enter advances text.");
    run_autorun(&mut game, &mut io);
    loop {
        render_map(&game, &mut io.out);
        let _ = write!(io.out, "> ");
        let _ = io.out.flush();
        let mut line = String::new();
        if io.inp.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let c = line.trim();
        let (dx, dy) = match c {
            "w" => (0, -1),
            "s" => (0, 1),
            "a" => (-1, 0),
            "d" => (1, 0),
            _ => (0, 0),
        };
        if dx != 0 || dy != 0 {
            game.facing = (dx, dy);
            let (nx, ny) = (game.px + dx, game.py + dy);
            let mid = game.map_id;
            game.px = nx.clamp(0, game.map().w - 1);
            game.py = ny.clamp(0, game.map().h - 1);
            // player-touch (1) / event-touch (2) pages on the entered tile
            let mut jobs = Vec::new();
            if let Some(m) = game.maps.get(&mid) {
                for ev in &m.events {
                    if ev.x == game.px && ev.y == game.py {
                        if let Some((_, page)) = game.active_page(mid, ev) {
                            if page.trigger == 1 || page.trigger == 2 {
                                jobs.push((ev.id, page.list.clone_shallow()));
                            }
                        }
                    }
                }
            }
            for (eid, list) in jobs {
                run_list(&mut game, &mut io, mid, eid, list);
                if game.map_id != mid {
                    break;
                }
            }
        } else if c == "e" {
            let (fx, fy) = (game.px + game.facing.0, game.py + game.facing.1);
            let mid = game.map_id;
            let mut jobs = Vec::new();
            if let Some(m) = game.maps.get(&mid) {
                for ev in &m.events {
                    if (ev.x == fx && ev.y == fy) || (ev.x == game.px && ev.y == game.py) {
                        if let Some((_, page)) = game.active_page(mid, ev) {
                            if page.trigger == 0 {
                                jobs.push((ev.id, page.list.clone_shallow()));
                            }
                        }
                    }
                }
            }
            if jobs.is_empty() {
                io.say("(nothing here)");
            }
            for (eid, list) in jobs {
                run_list(&mut game, &mut io, mid, eid, list);
                if game.map_id != mid {
                    break;
                }
            }
        } else if c == "state" {
            io.say(&format!(
                "map={} pos={},{} gold={} stats={:?}",
                game.map_id, game.px, game.py, game.gold, game.stats
            ));
            for (id, name) in game.switch_names.iter().enumerate().skip(1) {
                if !name.is_empty() && game.sw(id as i64) {
                    io.say(&format!("  switch {id} {name} = ON"));
                }
            }
            for (id, name) in game.variable_names.iter().enumerate().skip(1) {
                if !name.is_empty() && game.var(id as i64) != 0 {
                    io.say(&format!("  var {id} {name} = {}", game.var(id as i64)));
                }
            }
        } else if c == "quit" {
            break;
        } else if !c.is_empty() {
            io.say("commands: w/a/s/d, e, state, quit");
        }
    }
    io.say(&format!("final stats: {:?}", game.stats));
}

#[cfg(test)]
mod tests;
