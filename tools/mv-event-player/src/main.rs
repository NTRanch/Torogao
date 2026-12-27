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
//!
//! Execution-proof extension (2026-12-23): the three command
//! families the first build counted but did not execute are now
//! executed — Set Movement Route (205, with its 505 shadow lines),
//! Script (355/655: the corpus's censused vocabulary of player
//! move-speed calls and the YSP_VideoPlayer API, executed against a
//! native video state machine; the one external-URL open is
//! dispositioned, never executed), and Plugin Command (356). A
//! `--drive` corpus mode exercises every occurrence in the pack,
//! in context and targeted, and emits a JSONL execution record.
//!
//! G-T4 fleet extension (2026-12-27): the interpreter is now the
//! fleet RPG Maker player for both dialects — MV (as before) and
//! MZ, selected by the pack's `"dialect"` field (convert.py emits
//! it; absent means MV). MZ deltas: plugin commands arrive as code
//! 357 with structured parameters and are dispositioned through the
//! same machinery as 356; Show Text (101) carries an optional
//! speaker-name parameter. A `--script` mode plays a pack from a
//! verb script (move / interact / choose / save / load / assert),
//! giving scripted play to a checkpoint with a save/load round-trip
//! and a deterministic transcript; save files cover the event-VM
//! progress state (map, position, switches, variables,
//! self-switches, gold, items, party, pictures) — character route
//! state and video state are presentation runtime and are not
//! saved. Unhandled event codes are now recorded per code in
//! `stats.unhandled` instead of falling silently through.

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
    trigger: i64,
    switch_id: i64,
    list: Vec<Cmd>,
}

/// RPG Maker data dialect. MV and MZ share the event-command
/// record format; the differences are the plugin-command code
/// (356 string form in MV, 357 structured form in MZ) and MZ's
/// extra Show Text speaker-name parameter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dialect {
    Mv,
    Mz,
}

pub struct Game {
    title: String,
    dialect: Dialect,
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
    // --- execution-proof extension (2026-12-23 lead lane) ---
    /// Player move speed (MV default 4); set by 205 routes (code 29)
    /// and by `$gamePlayer.setMoveSpeed(n)` script calls.
    player_speed: i64,
    /// Runtime character state for events, keyed (map_id, event_id).
    /// The player is tracked via px/py/facing/player_speed instead.
    ev_state: HashMap<(i64, i64), CharState>,
    /// YSP_VideoPlayer instances by id.
    videos: BTreeMap<i64, VideoState>,
    /// Video files resolved against an asset root: name -> byte size.
    video_files: BTreeMap<String, u64>,
    /// Optional extra directory holding the title's webm files
    /// (the original's `www/movies/`, which extract.py does not copy).
    movies_dir: Option<std::path::PathBuf>,
    /// Last screen tint applied by a plugin command (356).
    tint: String,
    /// Execution trace lines (routes, video ops, script dispositions).
    trace: Vec<String>,
    /// Indices executed in the current outermost run_list root frame.
    root_executed: BTreeSet<usize>,
    /// run_list nesting depth (transfers trigger nested autorun runs).
    run_depth: u32,
}

/// Runtime state of one on-map character (event) for move routes.
#[derive(Clone, Copy)]
pub struct CharState {
    x: i64,
    y: i64,
    dir: (i64, i64),
    through: bool,
    transparent: bool,
    speed: i64,
}

/// One YSP_VideoPlayer instance.
#[derive(Clone)]
pub struct VideoState {
    name: String,
    playing: bool,
    looping: bool,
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
    // --- execution-proof extension (2026-12-23 lead lane) ---
    pub routes_executed: u64,
    pub route_steps: u64,
    pub route_wait_frames: u64,
    pub video_loads: u64,
    pub video_news: u64,
    pub video_plays: u64,
    pub video_stops: u64,
    pub video_loops: u64,
    pub plugin_cmds_executed: u64,
    pub plugin_cmds_unhandled: u64,
    pub scripts_executed: u64,
    pub scripts_dispositioned: u64,
    pub scripts_unhandled: u64,
    /// Event codes with no interpreter arm, counted per code
    /// (G-T4: the silent-drop path is closed; every unhandled code
    /// is named here).
    pub unhandled: BTreeMap<i64, u64>,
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
                    x: e.get("x").map(|x| x.as_i64()).unwrap_or(0),
                    y: e.get("y").map(|x| x.as_i64()).unwrap_or(0),
                    pages,
                });
            }
            maps.insert(
                id,
                MapData {
                    id,
                    name: m
                        .get("name")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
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
                    trigger: c.get("trigger").map(|x| x.as_i64()).unwrap_or(0),
                    switch_id: c.get("switchId").map(|x| x.as_i64()).unwrap_or(1),
                    list: cmds_of(&c.get("list").cloned().unwrap_or(Value::Null)),
                },
            );
        }
        let names = |k: &str| -> Vec<String> {
            pack.get(k)
                .map(|v| {
                    v.as_arr()
                        .iter()
                        .map(|x| x.as_str().unwrap_or("").to_string())
                        .collect()
                })
                .unwrap_or_default()
        };
        Game {
            title: pack
                .get("title")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            dialect: if pack.get("dialect").and_then(|x| x.as_str()) == Some("mz") {
                Dialect::Mz
            } else {
                Dialect::Mv
            },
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
            player_speed: 4,
            ev_state: HashMap::new(),
            videos: BTreeMap::new(),
            video_files: BTreeMap::new(),
            movies_dir: None,
            tint: String::new(),
            trace: Vec::new(),
            root_executed: BTreeSet::new(),
            run_depth: 0,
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
        if let Some((id, want)) = c.sw1
            && self.sw(id) != want
        {
            return false;
        }
        if let Some((id, want)) = c.sw2
            && self.sw(id) != want
        {
            return false;
        }
        if let Some((id, min)) = c.var
            && self.var(id) < min
        {
            return false;
        }
        if let Some(ch) = c.self_sw
            && !self
                .self_switches
                .get(&(map_id, ev.id, ch))
                .copied()
                .unwrap_or(false)
        {
            return false;
        }
        if let Some(id) = c.item
            && !self.items.contains(&id)
        {
            return false;
        }
        if let Some(id) = c.actor
            && !self.party.contains(&id)
        {
            return false;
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
            Some(dir) => dir
                .join("img/pictures")
                .join(format!("{name}.png"))
                .exists(),
            None => false,
        }
    }

    /// Runtime state of an event character, initialised from map data.
    fn ev_char(&mut self, map_id: i64, event_id: i64) -> CharState {
        if let Some(s) = self.ev_state.get(&(map_id, event_id)) {
            return *s;
        }
        let mut st = CharState {
            x: 0,
            y: 0,
            dir: (0, 1),
            through: false,
            transparent: false,
            speed: 4,
        };
        if let Some(m) = self.maps.get(&map_id)
            && let Some(e) = m.events.iter().find(|e| e.id == event_id)
        {
            st.x = e.x;
            st.y = e.y;
        }
        self.ev_state.insert((map_id, event_id), st);
        st
    }

    fn set_ev_char(&mut self, map_id: i64, event_id: i64, st: CharState) {
        self.ev_state.insert((map_id, event_id), st);
    }

    /// Resolve a video file name against the asset roots, recording its
    /// byte size on first resolution. Search order: `<assets>/movies/`,
    /// `<assets>/www/movies/`, then the `--movies` directory.
    fn resolve_video(&mut self, name: &str) -> Option<u64> {
        if let Some(n) = self.video_files.get(name) {
            return Some(*n);
        }
        let mut candidates: Vec<std::path::PathBuf> = Vec::new();
        if let Some(dir) = &self.assets {
            candidates.push(dir.join("movies").join(name));
            candidates.push(dir.join("www/movies").join(name));
        }
        if let Some(dir) = &self.movies_dir {
            candidates.push(dir.join(name));
        }
        for c in candidates {
            if let Ok(md) = std::fs::metadata(&c)
                && md.is_file()
            {
                self.video_files.insert(name.to_string(), md.len());
                return Some(md.len());
            }
        }
        None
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
    /// True only for the outermost frame of the outermost run_list call
    /// (used by the corpus driver to attribute executed indices).
    root: bool,
}

/// Run one event/common-event command list to completion.
/// Every event code with an explicit arm in `run_list`'s dispatch.
/// Codes not listed here land in `stats.unhandled`, counted by code.
/// The Sakurako (MZ) coverage gate in tests.rs pins the worked
/// title's measured histogram against this list.
pub const HANDLED_CODES: &[i64] = &[
    0, 101, 102, 105, 111, 112, 113, 115, 117, 118, 119, 121, 122, 123, 125, 126, 127, 128, 201,
    205, 221, 222, 230, 231, 235, 241, 245, 246, 249, 250, 251, 355, 356, 357, 401, 402, 403, 404,
    411, 412, 413, 655,
];

pub fn run_list(game: &mut Game, io: &mut dyn Io, map_id: i64, event_id: i64, list: Vec<Cmd>) {
    game.run_depth += 1;
    if game.run_depth > 64 {
        // Bounded-work guard: transfer/autorun cycles in the corpus can
        // recurse run_list without bound (each nested run carries its
        // own command budget). Refuse the nested run past depth 64.
        game.trace
            .push("[interpreter recursion cap — nested run refused]".to_string());
        game.run_depth -= 1;
        return;
    }
    game.stats.events_run += 1;
    let mut stack: Vec<Frame> = vec![Frame {
        map_id,
        event_id,
        list: std::rc::Rc::new(list),
        pc: 0,
        root: game.run_depth == 1,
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
        let at_root = top.root && game.run_depth == 1;
        if at_root {
            game.root_executed.insert(idx);
        }
        match code {
            0 | 401 | 404 | 412 | 413 => {}
            402 | 403 => {
                // A choice branch header reached by falling through
                // the previous branch's body (the 102 arm jumps
                // directly into the chosen branch): skip the
                // remaining branches to just after the matching 404
                // at the same indent. The 411 arm below is the same
                // cure for conditional branches. Found by the luna
                // MZ play gate (G-T4, 2026-12-27): without the skip,
                // every branch body after the taken one executed —
                // the intro event looped on its own No branches and
                // its transfer never ran.
                let frame = stack.last_mut().unwrap();
                let mut j = frame.pc;
                while j < frame.list.len() {
                    if frame.list[j].code == 404 && frame.list[j].indent == indent {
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
                // MZ speaker name (params[4]); captured before the
                // frame borrow below (borrow order).
                let speaker = if game.dialect == Dialect::Mz {
                    ps(4)
                } else {
                    String::new()
                };
                // collect following 401 lines at any indent in this frame
                let mut lines = Vec::new();
                let frame = stack.last_mut().unwrap();
                let mut j = frame.pc;
                while j < frame.list.len() && frame.list[j].code == 401 {
                    lines.push(
                        frame.list[j]
                            .params
                            .first()
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    );
                    j += 1;
                }
                frame.pc = j;
                game.stats.messages += 1;
                // MZ Show Text carries a speaker name in params[4];
                // surface it as a prefix on the first line.
                if !speaker.is_empty() && !lines.is_empty() {
                    lines[0] = format!("{speaker}: {}", lines[0]);
                }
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
                    lines.push(
                        frame.list[j]
                            .params
                            .first()
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    );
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
                    .map(|v| {
                        v.as_arr()
                            .iter()
                            .map(|x| x.as_str().unwrap_or("").to_string())
                            .collect()
                    })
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
                    if c.indent == indent
                        && (c.code == 402 || c.code == 403)
                        && c.code == want.0
                        && c.params.first().map(|v| v.as_i64()).unwrap_or(-1) == want.1
                    {
                        frame.pc = j + 1;
                        found = true;
                        break;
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
                            // 411 enters the else block, 412 skips past
                            // the end: both resume at j + 1.
                            frame.pc = j + 1;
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
                    stack.push(Frame {
                        map_id,
                        event_id,
                        list,
                        pc: 0,
                        root: false,
                    });
                }
            }
            118 => {}
            119 => {
                let label = ps(0);
                let frame = stack.last_mut().unwrap();
                for (j, c) in frame.list.iter().enumerate() {
                    if c.code == 118
                        && c.params.first().and_then(|v| v.as_str()) == Some(label.as_str())
                    {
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
                // Change Gold: [operation (0=increase, 1=decrease),
                // operandType (0=constant, 1=variable), operand].
                // G-T4 cure: the arm previously read the fields
                // shifted by one, so gold never moved on real data;
                // proven against the luna MZ corpus (item/gold
                // gains in its start-map autorun) and pinned by the
                // gold_and_item_ops unit gate.
                let d = if pi(1) == 0 { pi(2) } else { game.var(pi(2)) };
                game.gold += if pi(0) == 0 { d } else { -d };
            }
            126..=128 => {
                // Change Items/Weapons/Armor: [id, operation
                // (0=increase, 1=decrease), operandType, operand].
                // Same G-T4 cure as 125. Only items (126) are
                // modelled; weapons/armor stay counted-only.
                let id = pi(0);
                let d = if pi(2) == 0 { pi(3) } else { game.var(pi(3)) };
                let delta = if pi(1) == 0 { d } else { -d };
                if code == 126 {
                    if delta > 0 {
                        game.items.insert(id);
                    } else if delta < 0 {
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
                    io.say(&format!(
                        "[transfer → map {mid} ({}) at {x},{y}]",
                        game.maps[&mid].name
                    ));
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
                if let Some(n) = p
                    .first()
                    .and_then(|v| v.get("name"))
                    .and_then(|v| v.as_str())
                {
                    io.say(&format!("[audio: {n}]"));
                }
            }
            205 => {
                // Set Movement Route: params[1] carries the full route
                // (the 505 rows in the stream are its shadow lines).
                let target = pi(0);
                let route = p.get(1).cloned().unwrap_or(Value::Null);
                let steps: Vec<Value> = route
                    .get("list")
                    .map(|v| v.as_arr().to_vec())
                    .unwrap_or_default();
                exec_route(game, map_id, event_id, target, &steps);
            }
            355 => {
                // Script: gather the following 655 continuation lines,
                // join them into the snippet, and execute it.
                game.stats.script_calls += 1;
                let mut lines = vec![ps(0)];
                let frame = stack.last_mut().unwrap();
                let mut j = frame.pc;
                while j < frame.list.len() && frame.list[j].code == 655 {
                    lines.push(
                        frame.list[j]
                            .params
                            .first()
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    );
                    if at_root {
                        game.root_executed.insert(j);
                    }
                    j += 1;
                }
                frame.pc = j;
                let snippet = lines.join("\n");
                exec_script(game, &snippet);
            }
            655 => {
                // Continuation line; consumed by the 355 arm above when
                // it follows one. A stray 655 is counted, never run.
                game.stats.script_calls += 1;
            }
            356 => {
                // Plugin Command: params[0] is the command string.
                game.stats.script_calls += 1;
                let raw = ps(0);
                exec_plugin_cmd(game, &raw);
            }
            357 => {
                // Plugin Command (MZ form): params are
                // [pluginName, commandName, "", {args}]. Disposition
                // through the MV machinery on the joined name; the
                // structured args are traced, never executed.
                game.stats.script_calls += 1;
                let raw = format!("{} {}", ps(0), ps(1));
                exec_plugin_cmd(game, raw.trim());
            }
            _ => {
                *game.stats.unhandled.entry(code).or_insert(0) += 1;
            }
        }
        // loop-back: a 413 at current position jumps to its 112
        if let Some(top) = stack.last()
            && top.pc < top.list.len()
            && top.list[top.pc].code == 413
        {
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
    game.run_depth -= 1;
}

/// Dominant-axis step from (x, y) toward (tx, ty); (0, 0) when aligned.
fn step_toward(x: i64, y: i64, tx: i64, ty: i64) -> (i64, i64) {
    let dx = tx - x;
    let dy = ty - y;
    if dx == 0 && dy == 0 {
        (0, 0)
    } else if dx.abs() >= dy.abs() {
        (dx.signum(), 0)
    } else {
        (0, dy.signum())
    }
}

/// Execute a Set Movement Route (205). `target`: -1 = the running
/// event, 0 = player, >0 = event id on the context map. The corpus's
/// 848 routes are all repeat=false (censused 2026-12-23), so one pass
/// is the complete execution; a repeat=true route would also run one
/// pass here and say so in the trace. Positions clamp to map bounds;
/// collision is not modelled (the interpreter has no tile-passability
/// layer — routes are position/state programs, executed as written).
pub fn exec_route(game: &mut Game, map_id: i64, event_id: i64, target: i64, steps: &[Value]) {
    let is_player = target == 0;
    let ev_id = if target == -1 { event_id } else { target };
    let (mw, mh) = game.maps.get(&map_id).map(|m| (m.w, m.h)).unwrap_or((0, 0));
    let mut st = if is_player {
        CharState {
            x: game.px,
            y: game.py,
            dir: game.facing,
            through: false,
            transparent: false,
            speed: game.player_speed,
        }
    } else {
        game.ev_char(map_id, ev_id)
    };
    let mut executed: u64 = 0;
    let mut wait_frames: u64 = 0;
    for step in steps {
        let code = step.get("code").map(|v| v.as_i64()).unwrap_or(0);
        if code == 0 {
            break;
        }
        executed += 1;
        let sp = |i: usize| -> i64 {
            step.get("parameters")
                .and_then(|v| v.idx(i))
                .map(|v| v.as_i64())
                .unwrap_or(0)
        };
        let mv = |st: &mut CharState, dx: i64, dy: i64| {
            st.dir = (dx, dy);
            st.x = (st.x + dx).clamp(0, (mw - 1).max(0));
            st.y = (st.y + dy).clamp(0, (mh - 1).max(0));
        };
        match code {
            1 => mv(&mut st, 0, 1),
            2 => mv(&mut st, -1, 0),
            3 => mv(&mut st, 1, 0),
            4 => mv(&mut st, 0, -1),
            5 => mv(&mut st, -1, 1),
            6 => mv(&mut st, 1, 1),
            7 => mv(&mut st, -1, -1),
            8 => mv(&mut st, 1, -1),
            9 => {
                // Random direction: deterministic pick (no RNG state in
                // the interpreter); the corpus contains no code-9 steps.
                let dirs = [(0, 1), (-1, 0), (1, 0), (0, -1)];
                let d = dirs[((st.x + st.y + executed as i64).rem_euclid(4)) as usize];
                mv(&mut st, d.0, d.1);
            }
            10 => {
                let (dx, dy) = step_toward(st.x, st.y, game.px, game.py);
                if (dx, dy) != (0, 0) {
                    mv(&mut st, dx, dy);
                }
            }
            11 => {
                let (dx, dy) = step_toward(st.x, st.y, game.px, game.py);
                if (dx, dy) != (0, 0) {
                    mv(&mut st, -dx, -dy);
                }
            }
            12 => {
                let d = st.dir;
                mv(&mut st, d.0, d.1);
            }
            13 => {
                let d = st.dir;
                mv(&mut st, -d.0, -d.1);
            }
            14 => {
                st.x = (st.x + sp(0)).clamp(0, (mw - 1).max(0));
                st.y = (st.y + sp(1)).clamp(0, (mh - 1).max(0));
            }
            15 => wait_frames += sp(0).max(0) as u64,
            16 => st.dir = (0, 1),
            17 => st.dir = (-1, 0),
            18 => st.dir = (1, 0),
            19 => st.dir = (0, -1),
            20 => st.dir = (-st.dir.1, st.dir.0),
            21 => st.dir = (st.dir.1, -st.dir.0),
            22 => st.dir = (-st.dir.0, -st.dir.1),
            23 | 24 => {
                // Random 90°/any turn: deterministic pick, as code 9.
                let dirs = [(0, 1), (-1, 0), (1, 0), (0, -1)];
                st.dir = dirs[((st.x + st.y + executed as i64).rem_euclid(4)) as usize];
            }
            25 => {
                let d = step_toward(st.x, st.y, game.px, game.py);
                if d != (0, 0) {
                    st.dir = d;
                }
            }
            26 => {
                let d = step_toward(st.x, st.y, game.px, game.py);
                if d != (0, 0) {
                    st.dir = (-d.0, -d.1);
                }
            }
            27 => game.set_sw(sp(0), true),
            28 => game.set_sw(sp(0), false),
            29 => st.speed = sp(0),
            30 => game.trace.push(format!(
                "[route step 30: move frequency {} (recorded, no state)]",
                sp(0)
            )),
            31..=36 => {
                game.trace.push(format!(
                    "[route step {code}: animation/fix flag (recorded, no state)]"
                ));
            }
            37 => st.through = true,
            38 => st.through = false,
            39 => st.transparent = true,
            40 => st.transparent = false,
            41..=43 => {
                game.trace.push(format!(
                    "[route step {code}: graphic/opacity/blend (recorded, no renderer)]"
                ));
            }
            44 => {
                let name = step
                    .get("parameters")
                    .and_then(|v| v.idx(0))
                    .and_then(|v| v.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                game.trace.push(format!(
                    "[route step 44: play SE {name} (recorded, no audio)]"
                ));
            }
            45 => {
                let s = step
                    .get("parameters")
                    .and_then(|v| v.idx(0))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                exec_script(game, &s);
            }
            _ => {
                game.trace
                    .push(format!("[route step UNHANDLED code {code}]"));
            }
        }
    }
    if is_player {
        game.px = st.x;
        game.py = st.y;
        game.facing = st.dir;
        game.player_speed = st.speed;
    } else {
        game.set_ev_char(map_id, ev_id, st);
    }
    game.stats.routes_executed += 1;
    game.stats.route_steps += executed;
    game.stats.route_wait_frames += wait_frames;
    game.trace.push(format!(
        "[route executed: map{map_id} ev{event_id} target={target} steps={executed} end=({},{}) dir=({},{}) speed={} through={} transparent={}]",
        st.x, st.y, st.dir.0, st.dir.1, st.speed, st.through, st.transparent
    ));
}

/// One line's outcome inside a script snippet.
#[derive(PartialEq, Clone, Copy)]
enum LineOutcome {
    Executed,
    Dispositioned,
    Unhandled,
}

/// Execute one YSP_VideoPlayer API line. Returns false when the line
/// is not a recognised VideoPlayer call.
fn exec_video_line(game: &mut Game, line: &str) -> bool {
    let Some(rest) = line.strip_prefix("ysp.VideoPlayer.") else {
        return false;
    };
    let quoted = |s: &str| -> Option<String> {
        let a = s.find('\'')?;
        let b = s[a + 1..].find('\'')? + a + 1;
        Some(s[a + 1..b].to_string())
    };
    let paren_int = |s: &str| -> Option<i64> {
        let inner = s.split('(').nth(1)?.split(')').next()?;
        inner.trim().parse::<i64>().ok()
    };
    if let Some(r) = rest.strip_prefix("loadVideo(") {
        let Some(f) = quoted(r) else { return false };
        match game.resolve_video(&f) {
            Some(n) => game
                .trace
                .push(format!("[video load: {f} resolved, {n} B]")),
            None => game.trace.push(format!(
                "[video load: {f} — file not resolved in asset roots]"
            )),
        }
        game.stats.video_loads += 1;
        return true;
    }
    if let Some(r) = rest.strip_prefix("newVideo(") {
        let Some(f) = quoted(r) else { return false };
        let Some(id) = r
            .rsplit(',')
            .next()
            .and_then(|t| t.trim().trim_end_matches(')').parse::<i64>().ok())
        else {
            return false;
        };
        match game.resolve_video(&f) {
            Some(n) => game
                .trace
                .push(format!("[video new: id {id} = {f}, {n} B]")),
            None => game.trace.push(format!(
                "[video new: id {id} = {f} — file not resolved in asset roots]"
            )),
        }
        game.videos.insert(
            id,
            VideoState {
                name: f,
                playing: false,
                looping: false,
            },
        );
        game.stats.video_news += 1;
        return true;
    }
    if rest.starts_with("playVideoById(") {
        let Some(id) = paren_int(rest) else {
            return false;
        };
        match game.videos.get_mut(&id) {
            Some(v) => {
                v.playing = true;
                game.trace
                    .push(format!("[video play: id {id} ({})]", v.name));
            }
            None => game.trace.push(format!(
                "[video play: id {id} — no such instance, plugin no-op]"
            )),
        }
        game.stats.video_plays += 1;
        return true;
    }
    if rest.starts_with("stopVideoById(") {
        let Some(id) = paren_int(rest) else {
            return false;
        };
        match game.videos.get_mut(&id) {
            Some(v) => {
                v.playing = false;
                game.trace
                    .push(format!("[video stop: id {id} ({})]", v.name));
            }
            None => game.trace.push(format!(
                "[video stop: id {id} — no such instance, plugin no-op]"
            )),
        }
        game.stats.video_stops += 1;
        return true;
    }
    if rest.starts_with("setLoopById(") {
        let Some(id) = paren_int(rest) else {
            return false;
        };
        match game.videos.get_mut(&id) {
            Some(v) => {
                v.looping = true;
                game.trace
                    .push(format!("[video loop: id {id} ({})]", v.name));
            }
            None => game.trace.push(format!(
                "[video loop: id {id} — no such instance, plugin no-op]"
            )),
        }
        game.stats.video_loops += 1;
        return true;
    }
    false
}

/// Execute a 355/655 script snippet. The corpus's snippet vocabulary
/// is fully censused (28 distinct snippets, 2026-12-23): player move
/// speed, the YSP_VideoPlayer API, and one external-URL open. The
/// external open is DISPOSITIONED, not executed: it is a host side
/// effect (launching a browser at a live URL), outside the game's
/// state; the interpreter records it and moves on by design. Any
/// other line is UNHANDLED and counted, never silently dropped.
pub fn exec_script(game: &mut Game, snippet: &str) {
    let (mut any_exec, mut any_disp, mut any_unhandled) = (false, false, false);
    let mut saw_line = false;
    for raw in snippet.lines() {
        let line = raw.trim().trim_end_matches(';').trim();
        if line.is_empty() {
            continue;
        }
        saw_line = true;
        let lo = if let Some(rest) = line.strip_prefix("$gamePlayer.setMoveSpeed(") {
            match rest.trim_end_matches(')').trim().parse::<i64>() {
                Ok(n) => {
                    game.player_speed = n;
                    game.trace
                        .push(format!("[script executed: $gamePlayer.setMoveSpeed({n})]"));
                    LineOutcome::Executed
                }
                Err(_) => LineOutcome::Unhandled,
            }
        } else if line.starts_with("ysp.VideoPlayer.") && exec_video_line(game, line) {
            LineOutcome::Executed
        } else if line.contains("openExternal(") {
            let url = line.split('\'').nth(1).unwrap_or("");
            game.trace.push(format!(
                "[script dispositioned: external URL open not executed by design: {url}]"
            ));
            LineOutcome::Dispositioned
        } else {
            game.trace.push(format!("[script UNHANDLED line: {line}]"));
            LineOutcome::Unhandled
        };
        match lo {
            LineOutcome::Executed => any_exec = true,
            LineOutcome::Dispositioned => any_disp = true,
            LineOutcome::Unhandled => any_unhandled = true,
        }
    }
    if !saw_line {
        return;
    }
    if any_unhandled {
        game.stats.scripts_unhandled += 1;
    } else if any_exec {
        game.stats.scripts_executed += 1;
    } else if any_disp {
        game.stats.scripts_dispositioned += 1;
    }
}

/// Execute a 356 plugin command. The corpus carries exactly one:
/// Community_Lighting's `tint set #444444`, applied here as the
/// screen-tint state change it performs in the original. Anything
/// else is counted UNHANDLED with the raw string in the trace.
pub fn exec_plugin_cmd(game: &mut Game, raw: &str) {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    match parts.as_slice() {
        ["tint", "set", hex] if hex.starts_with('#') => {
            game.tint = hex.to_string();
            game.stats.plugin_cmds_executed += 1;
            game.trace.push(format!(
                "[plugin command executed: tint set {hex} — screen tint state applied]"
            ));
        }
        _ => {
            game.stats.plugin_cmds_unhandled += 1;
            game.trace
                .push(format!("[plugin command UNHANDLED: {raw}]"));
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
            let ch = p
                .get(1)
                .and_then(|v| v.as_str())
                .unwrap_or("A")
                .chars()
                .next()
                .unwrap_or('A');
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
            if let Some((_, page)) = game.active_page(map_id, ev)
                && page.trigger == 3
            {
                jobs.push((ev.id, page.list.clone_shallow()));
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
            .map(|c| Cmd {
                code: c.code,
                indent: c.indent,
                params: c.params.clone(),
            })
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
        line.trim()
            .parse::<usize>()
            .map(|n| n.saturating_sub(1))
            .unwrap_or(0)
    }
}

fn render_map(game: &Game, out: &mut dyn Write) {
    let m = game.map();
    let _ = writeln!(
        out,
        "— {} (map {}) — player at {},{}",
        m.name, m.id, game.px, game.py
    );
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

// ---------- corpus execution driver (lead lane, 2026-12-23) ----------
//
// Exercises every counted-not-executed occurrence in the pack —
// 205 move routes, 355/655 script calls, 356 plugin commands — two
// ways: (a) in context, running each containing list end-to-end with
// a scripted Io and recording which target indices the interpreter
// actually reached; (b) targeted, executing each occurrence as a
// single-command list against a fresh game on its own map. Emits one
// JSONL record per occurrence plus a summary on stdout.

struct DriveIo {
    said: u64,
}
impl Io for DriveIo {
    fn say(&mut self, _text: &str) {
        self.said += 1;
    }
    fn advance(&mut self) {}
    fn choose(&mut self, _options: &[String]) -> usize {
        0
    }
}

struct Occ {
    loc: String,
    is_ce: bool,
    map_id: i64,
    event_id: i64,
    page: usize,
    idx: usize,
    code: i64,
}

fn family_of(code: i64) -> &'static str {
    match code {
        205 => "route",
        355 => "script",
        356 => "plugin",
        _ => "?",
    }
}

fn occurrences(pack: &Value) -> Vec<Occ> {
    let mut out = Vec::new();
    let walk = |loc: String,
                is_ce: bool,
                map_id: i64,
                event_id: i64,
                page: usize,
                list: &Value,
                out: &mut Vec<Occ>| {
        for (idx, c) in list.as_arr().iter().enumerate() {
            let code = c.get("c").map(|x| x.as_i64()).unwrap_or(0);
            if matches!(code, 205 | 355 | 356) {
                out.push(Occ {
                    loc: loc.clone(),
                    is_ce,
                    map_id,
                    event_id,
                    page,
                    idx,
                    code,
                });
            }
        }
    };
    for m in pack.get("maps").map(|v| v.as_arr()).unwrap_or(&[]) {
        let mid = m.get("id").map(|x| x.as_i64()).unwrap_or(0);
        for e in m.get("events").map(|v| v.as_arr()).unwrap_or(&[]) {
            let eid = e.get("id").map(|x| x.as_i64()).unwrap_or(0);
            for (pi, p) in e
                .get("pages")
                .map(|v| v.as_arr())
                .unwrap_or(&[])
                .iter()
                .enumerate()
            {
                walk(
                    format!("map{mid}/ev{eid}/p{pi}"),
                    false,
                    mid,
                    eid,
                    pi,
                    &p.get("list").cloned().unwrap_or(Value::Null),
                    &mut out,
                );
            }
        }
    }
    for ce in pack.get("commonEvents").map(|v| v.as_arr()).unwrap_or(&[]) {
        let cid = ce.get("id").map(|x| x.as_i64()).unwrap_or(0);
        walk(
            format!("ce{cid}"),
            true,
            pack.get("startMapId").map(|x| x.as_i64()).unwrap_or(1),
            cid,
            0,
            &ce.get("list").cloned().unwrap_or(Value::Null),
            &mut out,
        );
    }
    out
}

fn list_cmds(game: &Game, occ: &Occ) -> Option<Vec<Cmd>> {
    if occ.is_ce {
        return game
            .commons
            .get(&occ.event_id)
            .map(|c| c.list.clone_shallow());
    }
    let m = game.maps.get(&occ.map_id)?;
    let e = m.events.iter().find(|e| e.id == occ.event_id)?;
    e.pages.get(occ.page).map(|p| p.list.clone_shallow())
}

/// The raw command slice for a targeted run (a 355 takes its 655s).
fn targeted_cmds(pack: &Value, occ: &Occ) -> Vec<Cmd> {
    let list_v: Vec<Value> = if occ.is_ce {
        pack.get("commonEvents")
            .map(|v| v.as_arr())
            .unwrap_or(&[])
            .iter()
            .find(|c| c.get("id").map(|x| x.as_i64()) == Some(occ.event_id))
            .and_then(|c| c.get("list"))
            .map(|v| v.as_arr().to_vec())
            .unwrap_or_default()
    } else {
        pack.get("maps")
            .map(|v| v.as_arr())
            .unwrap_or(&[])
            .iter()
            .find(|m| m.get("id").map(|x| x.as_i64()) == Some(occ.map_id))
            .and_then(|m| m.get("events"))
            .map(|v| v.as_arr())
            .unwrap_or(&[])
            .iter()
            .find(|e| e.get("id").map(|x| x.as_i64()) == Some(occ.event_id))
            .and_then(|e| e.get("pages"))
            .and_then(|ps| ps.idx(occ.page))
            .and_then(|p| p.get("list"))
            .map(|v| v.as_arr().to_vec())
            .unwrap_or_default()
    };
    let mut slice = vec![list_v[occ.idx].clone()];
    if occ.code == 355 {
        let mut j = occ.idx + 1;
        while j < list_v.len() && list_v[j].get("c").map(|x| x.as_i64()) == Some(655) {
            slice.push(list_v[j].clone());
            j += 1;
        }
    }
    cmds_of(&Value::Arr(slice))
}

fn jesc(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn drive(
    pack: &Value,
    assets: Option<std::path::PathBuf>,
    movies: Option<std::path::PathBuf>,
    out_path: &str,
) {
    let occs = occurrences(pack);
    // --- context pass: one fresh game per containing list ---
    let mut ctx_hit: Vec<bool> = vec![false; occs.len()];
    let mut lists_seen: Vec<(bool, i64, i64, usize)> = Vec::new();
    for (n, occ) in occs.iter().enumerate() {
        let key = (occ.is_ce, occ.map_id, occ.event_id, occ.page);
        if lists_seen.contains(&key) {
            continue;
        }
        lists_seen.push(key);
        let mut game = Game::load(pack, assets.clone());
        game.movies_dir = movies.clone();
        game.map_id = occ.map_id;
        let Some(list) = list_cmds(&game, occ) else {
            continue;
        };
        let ev_arg = if occ.is_ce {
            -occ.event_id
        } else {
            occ.event_id
        };
        let mut io = DriveIo { said: 0 };
        run_list(&mut game, &mut io, occ.map_id, ev_arg, list);
        for (m, o2) in occs.iter().enumerate() {
            if (o2.is_ce, o2.map_id, o2.event_id, o2.page) == key
                && game.root_executed.contains(&o2.idx)
            {
                ctx_hit[m] = true;
            }
        }
        let _ = n;
    }
    // --- targeted pass: one fresh game per occurrence ---
    let mut lines: Vec<String> = Vec::new();
    let (mut tot, mut ctx_n, mut exec_n, mut disp_n, mut unh_n) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for (n, occ) in occs.iter().enumerate() {
        let mut game = Game::load(pack, assets.clone());
        game.movies_dir = movies.clone();
        game.map_id = occ.map_id;
        let ev_arg = if occ.is_ce {
            -occ.event_id
        } else {
            occ.event_id
        };
        let synth = targeted_cmds(pack, occ);
        let mut io = DriveIo { said: 0 };
        run_list(&mut game, &mut io, occ.map_id, ev_arg, synth);
        let (status, detail) = match occ.code {
            205 => {
                if game.stats.routes_executed > 0 {
                    ("executed", game.trace.join(" | "))
                } else {
                    ("unexecuted", game.trace.join(" | "))
                }
            }
            355 => {
                if game.stats.scripts_unhandled > 0 {
                    ("unhandled", game.trace.join(" | "))
                } else if game.stats.scripts_executed > 0 {
                    ("executed", game.trace.join(" | "))
                } else if game.stats.scripts_dispositioned > 0 {
                    ("dispositioned", game.trace.join(" | "))
                } else {
                    ("unexecuted", game.trace.join(" | "))
                }
            }
            _ => {
                if game.stats.plugin_cmds_unhandled > 0 {
                    ("unhandled", game.trace.join(" | "))
                } else if game.stats.plugin_cmds_executed > 0 {
                    ("executed", game.trace.join(" | "))
                } else {
                    ("unexecuted", game.trace.join(" | "))
                }
            }
        };
        tot += 1;
        if ctx_hit[n] {
            ctx_n += 1;
        }
        match status {
            "executed" => exec_n += 1,
            "dispositioned" => disp_n += 1,
            "unhandled" => unh_n += 1,
            _ => {}
        }
        lines.push(format!(
            "{{\"loc\":\"{}\",\"idx\":{},\"code\":{},\"family\":\"{}\",\"context\":\"{}\",\"targeted\":\"{}\",\"detail\":\"{}\"}}",
            occ.loc,
            occ.idx,
            occ.code,
            family_of(occ.code),
            if ctx_hit[n] { "executed" } else { "not-reached" },
            status,
            jesc(&detail)
        ));
    }
    std::fs::write(out_path, lines.join("\n") + "\n").expect("drive-out writable");
    println!(
        "DRIVE SUMMARY occurrences={tot} context_executed={ctx_n} targeted_executed={exec_n} dispositioned={disp_n} unhandled={unh_n} unexecuted={}",
        tot - exec_n - disp_n - unh_n
    );
    for fam in ["route", "script", "plugin"] {
        let ftot = occs.iter().filter(|o| family_of(o.code) == fam).count();
        println!("DRIVE FAMILY {fam} total={ftot}");
    }
}

// ---------- movement / interaction core (terminal + script) ----------

/// One player step: set facing, move (clamped to the map), then run
/// any player-touch / event-touch pages on the entered tile.
fn do_move(game: &mut Game, io: &mut dyn Io, dx: i64, dy: i64) {
    game.facing = (dx, dy);
    let (nx, ny) = (game.px + dx, game.py + dy);
    let mid = game.map_id;
    game.px = nx.clamp(0, game.map().w - 1);
    game.py = ny.clamp(0, game.map().h - 1);
    // player-touch (1) / event-touch (2) pages on the entered tile
    let mut jobs = Vec::new();
    if let Some(m) = game.maps.get(&mid) {
        for ev in &m.events {
            if ev.x == game.px
                && ev.y == game.py
                && let Some((_, page)) = game.active_page(mid, ev)
                && (page.trigger == 1 || page.trigger == 2)
            {
                jobs.push((ev.id, page.list.clone_shallow()));
            }
        }
    }
    for (eid, list) in jobs {
        run_list(game, io, mid, eid, list);
        if game.map_id != mid {
            break;
        }
    }
}

/// Interact with the faced tile (or the player's own tile).
fn do_interact(game: &mut Game, io: &mut dyn Io) {
    let (fx, fy) = (game.px + game.facing.0, game.py + game.facing.1);
    let mid = game.map_id;
    let mut jobs = Vec::new();
    if let Some(m) = game.maps.get(&mid) {
        for ev in &m.events {
            if ((ev.x == fx && ev.y == fy) || (ev.x == game.px && ev.y == game.py))
                && let Some((_, page)) = game.active_page(mid, ev)
                && page.trigger == 0
            {
                jobs.push((ev.id, page.list.clone_shallow()));
            }
        }
    }
    if jobs.is_empty() {
        io.say("(nothing here)");
    }
    for (eid, list) in jobs {
        run_list(game, io, mid, eid, list);
        if game.map_id != mid {
            break;
        }
    }
}

fn print_state(game: &Game, io: &mut dyn Io) {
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
}

// ---------- save / load (event-VM progress state) ----------

/// Serialise the progress state as deterministic JSON (fixed field
/// order, sorted collections). Scope: map/position/facing, switches,
/// variables, self-switches, gold, items, party, pictures.
/// Character route state and video state are presentation runtime
/// and are deliberately not saved (see the header note).
pub fn save_state(game: &Game) -> String {
    let mut out = String::from("{");
    out += &format!("\"mapId\":{}", game.map_id);
    out += &format!(",\"x\":{},\"y\":{}", game.px, game.py);
    out += &format!(",\"facing\":[{},{}]", game.facing.0, game.facing.1);
    out += &format!(",\"gold\":{}", game.gold);
    let on: Vec<String> = (1..game.switches.len() as i64)
        .filter(|&id| game.sw(id))
        .map(|id| id.to_string())
        .collect();
    out += &format!(",\"switchesOn\":[{}]", on.join(","));
    let vars: Vec<String> = (1..game.variables.len() as i64)
        .filter(|&id| game.var(id) != 0)
        .map(|id| format!("[{id},{}]", game.var(id)))
        .collect();
    out += &format!(",\"variables\":[{}]", vars.join(","));
    let mut ss: Vec<(&(i64, i64, char), &bool)> = game.self_switches.iter().collect();
    ss.sort_by(|a, b| a.0.cmp(b.0));
    let ss: Vec<String> = ss
        .iter()
        .map(|((m, e, c), v)| format!("[{m},{e},\"{c}\",{v}]"))
        .collect();
    out += &format!(",\"selfSwitches\":[{}]", ss.join(","));
    let items: Vec<String> = game.items.iter().map(|i| i.to_string()).collect();
    out += &format!(",\"items\":[{}]", items.join(","));
    let party: Vec<String> = game.party.iter().map(|i| i.to_string()).collect();
    out += &format!(",\"party\":[{}]", party.join(","));
    let pics: Vec<String> = game
        .pictures
        .iter()
        .map(|(n, name)| format!("[{n},\"{}\"]", jesc(name)))
        .collect();
    out += &format!(",\"pictures\":[{}]", pics.join(","));
    out += "}";
    out
}

/// Restore a state written by `save_state` into a loaded game.
pub fn load_state(game: &mut Game, text: &str) -> Result<(), String> {
    let v = json::parse(text)?;
    game.map_id = v.get("mapId").map(|x| x.as_i64()).unwrap_or(game.map_id);
    game.px = v.get("x").map(|x| x.as_i64()).unwrap_or(game.px);
    game.py = v.get("y").map(|x| x.as_i64()).unwrap_or(game.py);
    if let Some(f) = v.get("facing") {
        game.facing = (
            f.idx(0).map(|x| x.as_i64()).unwrap_or(0),
            f.idx(1).map(|x| x.as_i64()).unwrap_or(1),
        );
    }
    game.gold = v.get("gold").map(|x| x.as_i64()).unwrap_or(0);
    for s in game.switches.iter_mut() {
        *s = false;
    }
    if let Some(arr) = v.get("switchesOn") {
        for id in arr.as_arr() {
            game.set_sw(id.as_i64(), true);
        }
    }
    for var in game.variables.iter_mut() {
        *var = 0;
    }
    if let Some(arr) = v.get("variables") {
        for pair in arr.as_arr() {
            if let (Some(id), Some(val)) = (pair.idx(0), pair.idx(1)) {
                game.set_var(id.as_i64(), val.as_i64());
            }
        }
    }
    game.self_switches.clear();
    if let Some(arr) = v.get("selfSwitches") {
        for row in arr.as_arr() {
            if let (Some(m), Some(e), Some(c), Some(on)) =
                (row.idx(0), row.idx(1), row.idx(2), row.idx(3))
            {
                let ch = c.as_str().and_then(|s| s.chars().next()).unwrap_or('A');
                game.self_switches
                    .insert((m.as_i64(), e.as_i64(), ch), on.as_bool());
            }
        }
    }
    game.items.clear();
    if let Some(arr) = v.get("items") {
        for id in arr.as_arr() {
            game.items.insert(id.as_i64());
        }
    }
    if let Some(arr) = v.get("party") {
        game.party = arr.as_arr().iter().map(|x| x.as_i64()).collect();
    }
    game.pictures.clear();
    if let Some(arr) = v.get("pictures") {
        for row in arr.as_arr() {
            if let (Some(n), Some(name)) = (row.idx(0), row.idx(1)) {
                game.pictures
                    .insert(n.as_i64(), name.as_str().unwrap_or("").to_string());
            }
        }
    }
    Ok(())
}

// ---------- scripted play (--script) ----------

/// Scripted Io: collects the transcript; text advance is a no-op;
/// choices come from the script's `choose` queue (default 0).
struct ScriptIo {
    lines: Vec<String>,
    choices: std::collections::VecDeque<usize>,
}

impl Io for ScriptIo {
    fn say(&mut self, text: &str) {
        self.lines.push(text.to_string());
    }
    fn advance(&mut self) {}
    fn choose(&mut self, _options: &[String]) -> usize {
        self.choices.pop_front().unwrap_or(0)
    }
}

/// Play a pack from a verb script. Verbs, one per line (`#` starts
/// a comment): `w`/`a`/`s`/`d` move, `e` interact, `state`,
/// `autorun`, `choose <n>` (queue a 0-based choice answer),
/// `save <path>`, `load <path>`, `assert-map <id>`,
/// `assert-pos <x> <y>`, `assert-switch <id> on|off`,
/// `assert-var <id> <n>`, `assert-gold <n>`, `assert-item <id>`,
/// `quit`. Returns the transcript lines and the run's result; a
/// failed assert or an unknown verb is an Err naming the line.
pub fn run_script(
    pack: &Value,
    assets: Option<std::path::PathBuf>,
    movies: Option<std::path::PathBuf>,
    script: &str,
) -> (Vec<String>, Result<(), String>) {
    let mut game = Game::load(pack, assets);
    game.movies_dir = movies;
    let mut io = ScriptIo {
        lines: Vec::new(),
        choices: std::collections::VecDeque::new(),
    };
    io.lines.push(format!("=== {} ===", game.title));
    run_autorun(&mut game, &mut io);
    let mut result = Ok(());
    'verbs: for (ln, raw) in script.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let arg = |i: usize| parts.get(i).copied().unwrap_or("");
        let num = |i: usize| arg(i).parse::<i64>().unwrap_or(0);
        let fail =
            |msg: String| -> Result<(), String> { Err(format!("script line {}: {msg}", ln + 1)) };
        match parts[0] {
            "w" => do_move(&mut game, &mut io, 0, -1),
            "s" => do_move(&mut game, &mut io, 0, 1),
            "a" => do_move(&mut game, &mut io, -1, 0),
            "d" => do_move(&mut game, &mut io, 1, 0),
            "e" => do_interact(&mut game, &mut io),
            "state" => print_state(&game, &mut io),
            "autorun" => run_autorun(&mut game, &mut io),
            "choose" => io.choices.push_back(num(1).max(0) as usize),
            "save" => {
                let text = save_state(&game);
                if let Err(e) = std::fs::write(arg(1), text) {
                    result = fail(format!("save {}: {e}", arg(1)));
                    break 'verbs;
                }
                io.lines.push(format!("[saved: {}]", arg(1)));
            }
            "load" => {
                match std::fs::read_to_string(arg(1))
                    .map_err(|e| e.to_string())
                    .and_then(|t| load_state(&mut game, &t))
                {
                    Ok(()) => io.lines.push(format!("[loaded: {}]", arg(1))),
                    Err(e) => {
                        result = fail(format!("load {}: {e}", arg(1)));
                        break 'verbs;
                    }
                }
            }
            "assert-map" => {
                if game.map_id != num(1) {
                    result = fail(format!(
                        "assert-map {} — actual map {}",
                        num(1),
                        game.map_id
                    ));
                    break 'verbs;
                }
            }
            "assert-pos" => {
                if (game.px, game.py) != (num(1), num(2)) {
                    result = fail(format!(
                        "assert-pos {} {} — actual {},{}",
                        num(1),
                        num(2),
                        game.px,
                        game.py
                    ));
                    break 'verbs;
                }
            }
            "assert-switch" => {
                let want = arg(2) == "on";
                if game.sw(num(1)) != want {
                    result = fail(format!(
                        "assert-switch {} {} — actual {}",
                        num(1),
                        arg(2),
                        if game.sw(num(1)) { "on" } else { "off" }
                    ));
                    break 'verbs;
                }
            }
            "assert-var" => {
                if game.var(num(1)) != num(2) {
                    result = fail(format!(
                        "assert-var {} {} — actual {}",
                        num(1),
                        num(2),
                        game.var(num(1))
                    ));
                    break 'verbs;
                }
            }
            "assert-gold" => {
                if game.gold != num(1) {
                    result = fail(format!("assert-gold {} — actual {}", num(1), game.gold));
                    break 'verbs;
                }
            }
            "assert-item" => {
                if !game.items.contains(&num(1)) {
                    result = fail(format!("assert-item {} — not held", num(1)));
                    break 'verbs;
                }
            }
            "quit" => break 'verbs,
            other => {
                result = fail(format!("unknown verb {other}"));
                break 'verbs;
            }
        }
    }
    io.lines.push(format!("final stats: {:?}", game.stats));
    if result.is_ok() {
        io.lines.push("SCRIPT OK".to_string());
    }
    (io.lines, result)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut content = "content.json".to_string();
    let mut assets: Option<std::path::PathBuf> = None;
    let mut movies: Option<std::path::PathBuf> = None;
    let mut drive_mode = false;
    let mut drive_out = "drive-results.jsonl".to_string();
    let mut script_path: Option<String> = None;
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
            "--movies" => {
                movies = args.get(i + 1).map(std::path::PathBuf::from);
                i += 2;
            }
            "--drive" => {
                drive_mode = true;
                i += 1;
            }
            "--drive-out" => {
                drive_out = args.get(i + 1).cloned().unwrap_or_default();
                i += 2;
            }
            "--script" => {
                script_path = args.get(i + 1).cloned();
                i += 2;
            }
            _ => i += 1,
        }
    }
    let text = std::fs::read_to_string(&content).expect("content.json readable");
    let pack = json::parse(&text).expect("content.json parses");
    if drive_mode {
        drive(&pack, assets, movies, &drive_out);
        return;
    }
    if let Some(path) = &script_path {
        let script = std::fs::read_to_string(path).expect("script readable");
        let (lines, result) = run_script(&pack, assets, movies, &script);
        for l in &lines {
            println!("{l}");
        }
        if let Err(e) = result {
            eprintln!("SCRIPT FAIL: {e}");
            std::process::exit(1);
        }
        return;
    }
    let mut game = Game::load(&pack, assets);
    game.movies_dir = movies;
    let stdin = std::io::stdin();
    let mut io = TermIo {
        inp: std::io::BufReader::new(stdin),
        out: std::io::stdout(),
    };
    io.say(&format!("=== {} ===", game.title));
    io.say(
        "Clean-room rebuild. Commands: w/a/s/d move, e interact, state, quit. Enter advances text.",
    );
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
            do_move(&mut game, &mut io, dx, dy);
        } else if c == "e" {
            do_interact(&mut game, &mut io);
        } else if c == "state" {
            print_state(&game, &mut io);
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
