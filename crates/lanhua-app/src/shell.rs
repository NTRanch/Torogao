//! The playable shell: title screen, map movement, event
//! triggering, message/choice presentation, and LHSV save/load —
//! all game logic executes through `lanhua_runtime::Machine`;
//! this layer owns only input, page selection (via
//! `lanhua_present::pages`), and the route log.
//!
//! Page selection and passage follow the named approximations in
//! `lanhua_present` (last unconditional page; chip low-bit
//! passage).
//!
//! Doors (leg 4): the corpus's door pages call the common event
//! ■場所移動コモン with the destination as call arguments, and
//! the runtime performs the bound transfer when the callee ends
//! — gated on the invocation (player action / player touch, or
//! the player standing on the calling event's tile), because the
//! corpus's unguarded parallel door pages would otherwise fire
//! on every map entry (see `lanhua_runtime::Invocation`). The
//! leg-3 reading that doors write a transfer triple (system
//! variables 80/81/82) through code 250 was falsified by the
//! leg-4 census (that shape occurs zero times) and is struck.
//! The debug warp remains as a debug tool only: it sets the
//! position directly through `Machine::transfer` and is logged
//! as a warp, never disguised as gameplay.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

use lanhua_data::GameData;
use lanhua_present::pages::{
    TRIGGER_ACTION, TRIGGER_AUTORUN, TRIGGER_PARALLEL, TRIGGER_PLAYER_TOUCH, active_page, trigger,
};
use lanhua_present::tiles::tile_passable;
use lanhua_present::{
    AssetPack, Framebuffer, ImageCache, OverlayInfo, Scene, StringTable, TextDraw, data_path,
    lang_label, render_map, render_title,
};
use lanhua_runtime::{Machine, State};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const VIEW_W: u32 = 800;
pub const VIEW_H: u32 = 600;

/// New-game placement: Map000's 初期設定 ("initial setup") event
/// sits at (21, 12) with a player-touch trigger — the corpus's own
/// start configuration, run by the shell on entry like any touch
/// page.
pub const START_MAP: i64 = 0;
pub const START_X: i64 = 21;
pub const START_Y: i64 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Cancel,
    Save,
    Load,
    Debug,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Title,
    Game,
}

pub struct ShellConfig {
    pub bundle: PathBuf,
    pub assets: PathBuf,
    pub save_path: PathBuf,
    pub debug: bool,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub struct Shell {
    bundle_bytes: Vec<u8>,
    machine: Machine,
    images: ImageCache,
    font: TextDraw,
    strings: StringTable,
    mode: Mode,
    menu_sel: usize,
    messages: VecDeque<String>,
    choice_notes: VecDeque<(Vec<String>, usize)>,
    answers: Rc<RefCell<VecDeque<usize>>>,
    log_lines: Vec<String>,
    seq: u64,
    pub tick: u64,
    debug: bool,
    pub last_run: Option<String>,
    save_path: PathBuf,
    pub quit: bool,
}

impl Shell {
    pub fn new(cfg: ShellConfig) -> Result<Shell, String> {
        let bundle_bytes = std::fs::read(&cfg.bundle).map_err(|e| format!("read bundle: {e}"))?;
        let data =
            GameData::from_bundle(&bundle_bytes).map_err(|e| format!("decode bundle: {e:?}"))?;
        let pack_bytes = std::fs::read(&cfg.assets).map_err(|e| format!("read asset pack: {e}"))?;
        let pack = Rc::new(AssetPack::new(&data, pack_bytes));
        let font = pack
            .bytes("Data/YujiSyuku-Regular.ttf")
            .and_then(TextDraw::from_bytes)
            .or_else(|| {
                pack.bytes("Data/ResourceHanRoundedCN-Normal.ttf")
                    .and_then(TextDraw::from_bytes)
            })
            .ok_or("no usable font in the asset pack")?;
        let strings = StringTable::from_entries(&data.strings);
        let answers: Rc<RefCell<VecDeque<usize>>> = Rc::new(RefCell::new(VecDeque::new()));
        let mut machine = Machine::new(data).map_err(|e| format!("machine: {e:?}"))?;
        install_hook(&mut machine, &answers);
        let mut shell = Shell {
            bundle_bytes,
            machine,
            images: ImageCache::new(pack),
            font,
            strings,
            mode: Mode::Title,
            menu_sel: 0,
            messages: VecDeque::new(),
            choice_notes: VecDeque::new(),
            answers,
            log_lines: Vec::new(),
            seq: 0,
            tick: 0,
            debug: cfg.debug,
            last_run: None,
            save_path: cfg.save_path,
            quit: false,
        };
        shell.log(
            "launch",
            json!({
                "maps": shell.machine.data.maps.len(),
                "strings": shell.strings.len(),
                "assets": shell.images.pack().len(),
            }),
        );
        Ok(shell)
    }

    // -- logging ----------------------------------------------------

    fn log(&mut self, kind: &str, fields: Value) {
        let mut obj = json!({"seq": self.seq, "tick": self.tick, "kind": kind});
        if let Value::Object(map) = fields {
            for (k, v) in map {
                obj[k] = v;
            }
        }
        self.log_lines.push(obj.to_string());
        self.seq += 1;
    }

    pub fn log_text(&self) -> String {
        self.log_lines.join("\n")
    }

    pub fn state_hash(&self) -> String {
        self.machine
            .state
            .state_hash()
            .unwrap_or_else(|_| "error".to_string())
    }

    fn stub_total(&self) -> u64 {
        self.machine.coverage.stubbed_by_code.values().sum()
    }

    // -- game flow ----------------------------------------------------

    fn fresh_machine(&self) -> Result<Machine, String> {
        let data = GameData::from_bundle(&self.bundle_bytes)
            .map_err(|e| format!("decode bundle: {e:?}"))?;
        let mut machine = Machine::new(data).map_err(|e| format!("machine: {e:?}"))?;
        install_hook(&mut machine, &self.answers);
        Ok(machine)
    }

    pub fn new_game(&mut self) {
        match self.fresh_machine() {
            Ok(mut machine) => {
                machine.state.current_map = Some(START_MAP);
                machine.state.player_x = START_X;
                machine.state.player_y = START_Y;
                machine.state.facing = 2;
                self.machine = machine;
            }
            Err(e) => {
                self.log("new_game_failed", json!({"error": e}));
                return;
            }
        }
        self.messages.clear();
        self.choice_notes.clear();
        self.mode = Mode::Game;
        self.log(
            "new_game",
            json!({
                "map": START_MAP, "x": START_X, "y": START_Y,
                "basis": "Map000 event 0 (player-touch) sits at (21,12)",
            }),
        );
        self.enter_map("new_game", 0);
        // The start page itself: Map000 event 0's page 0 is the
        // game's setup (243 commands). It is not selected by the
        // page rule — its single condition slot is the corpus's
        // only type-97 slot (self-variable 1 against value 0,
        // satisfied by a fresh state) — so the shell runs it
        // explicitly, once, as part of starting the game.
        if self.machine.state.current_map == Some(START_MAP) {
            self.run_map_page(START_MAP as usize, 0, 0, "start_setup", 0);
        }
    }

    /// Run a map's entry pages: autorun (3) and parallel (4) pages
    /// that are active, then the player-touch page under the
    /// player. Depth-bounded against transfer chains.
    fn enter_map(&mut self, via: &str, depth: usize) {
        let Some(map_id) = self.machine.state.current_map else {
            return;
        };
        let map_idx = map_id as usize;
        let name = self
            .machine
            .data
            .maps
            .get(map_idx)
            .map(|m| m.name.clone())
            .unwrap_or_default();
        self.log(
            "map_enter",
            json!({"map": map_id, "name": name, "via": via, "depth": depth}),
        );
        if depth > 4 {
            self.log("map_enter_chain_capped", json!({"map": map_id}));
            return;
        }
        let mut runs: Vec<(usize, usize, &'static str)> = Vec::new();
        if let Some(map) = self.machine.data.maps.get(map_idx) {
            for (ev_idx, ev) in map.events.iter().enumerate() {
                if let Some(page_idx) = active_page(ev) {
                    let t = trigger(&ev.pages[page_idx]);
                    if t == TRIGGER_AUTORUN || t == TRIGGER_PARALLEL {
                        runs.push((ev_idx, page_idx, "entry"));
                    }
                }
            }
        }
        for (ev_idx, page_idx, why) in runs {
            self.run_map_page(map_idx, ev_idx, page_idx, why, depth);
            if self.machine.state.current_map != Some(map_id) {
                return; // transferred away mid-entry; follow logged there
            }
        }
        let (px, py) = (self.machine.state.player_x, self.machine.state.player_y);
        if let Some((ev_idx, page_idx)) = self.page_at(px, py, TRIGGER_PLAYER_TOUCH) {
            self.run_map_page(map_idx, ev_idx, page_idx, "player_touch", depth);
        }
    }

    fn page_at(&self, x: i64, y: i64, want_trigger: i64) -> Option<(usize, usize)> {
        let map_idx = self.machine.state.current_map? as usize;
        let map = self.machine.data.maps.get(map_idx)?;
        for (ev_idx, ev) in map.events.iter().enumerate() {
            if ev.x == x && ev.y == y {
                if let Some(page_idx) = active_page(ev) {
                    if trigger(&ev.pages[page_idx]) == want_trigger {
                        return Some((ev_idx, page_idx));
                    }
                }
            }
        }
        None
    }

    fn run_map_page(
        &mut self,
        map_idx: usize,
        ev_idx: usize,
        page_idx: usize,
        why: &str,
        depth: usize,
    ) {
        let texts_before = self.machine.shown_texts.len();
        let choices_before = self.machine.choice_log.len();
        let stubs_before = self.stub_total();
        self.machine.invocation = match why {
            "action" => lanhua_runtime::Invocation::PlayerAction,
            "player_touch" => lanhua_runtime::Invocation::PlayerTouch,
            _ => lanhua_runtime::Invocation::Ambient,
        };
        let outcome = self.machine.run_map_page(map_idx, ev_idx, page_idx);
        self.machine.invocation = lanhua_runtime::Invocation::Ambient;
        let stubs_delta = self.stub_total() - stubs_before;
        let (ev_id, ev_name) = self
            .machine
            .data
            .maps
            .get(map_idx)
            .and_then(|m| m.events.get(ev_idx))
            .map(|e| (e.id, e.name.clone()))
            .unwrap_or((-1, String::new()));
        self.last_run = Some(format!(
            "Map{map_idx:03}/{ev_name} p{page_idx} -> {} ({} steps, {stubs_delta} stubs)",
            outcome.reason.name(),
            outcome.steps
        ));
        self.log(
            "event_run",
            json!({
                "map": map_idx, "event_id": ev_id, "event": ev_name, "page": page_idx,
                "why": why, "outcome": outcome.reason.name(), "steps": outcome.steps,
                "stubs_delta": stubs_delta, "state_hash": self.state_hash(),
            }),
        );
        self.drain(texts_before, choices_before);
        if self.machine.state.current_map != Some(map_idx as i64) {
            self.enter_map("transfer", depth + 1);
        }
    }

    fn drain(&mut self, texts_before: usize, choices_before: usize) {
        let texts: Vec<String> = self.machine.shown_texts[texts_before..].to_vec();
        for t in texts {
            self.messages.push_back(t);
        }
        let choices: Vec<(Vec<String>, usize)> = self.machine.choice_log[choices_before..]
            .iter()
            .map(|c| (c.options.clone(), c.chosen))
            .collect();
        for c in choices {
            self.choice_notes.push_back(c);
        }
    }

    // -- movement / interaction ---------------------------------------

    fn passable(&self, x: i64, y: i64) -> bool {
        let Some(map_id) = self.machine.state.current_map else {
            return false;
        };
        let Some(map) = self.machine.data.maps.get(map_id as usize) else {
            return false;
        };
        if x < 0 || y < 0 || x >= map.width || y >= map.height {
            return false;
        }
        if let Some(tiles) = &map.tiles {
            let ts = self
                .machine
                .data
                .tilesets
                .tilesets
                .get(map.tileset_id as usize);
            let layer_len = (map.width * map.height) as usize;
            for layer in 0..map.layer_count as usize {
                let idx = layer * layer_len + (y * map.width + x) as usize;
                if let Some(&id) = tiles.get(idx) {
                    let settings: &[i64] = ts.map(|t| t.tile_settings.as_slice()).unwrap_or(&[]);
                    if !tile_passable(settings, id) {
                        return false;
                    }
                }
            }
        }
        // A visible event blocks its tile, except touch-triggered
        // pages, which exist to be stepped on.
        for ev in &map.events {
            if ev.x == x && ev.y == y {
                if let Some(page_idx) = active_page(ev) {
                    let page = &ev.pages[page_idx];
                    if !page.graphic.is_empty()
                        && trigger(page) != TRIGGER_PLAYER_TOUCH
                        && trigger(page) != lanhua_present::pages::TRIGGER_EVENT_TOUCH
                    {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn try_move(&mut self, dx: i64, dy: i64) {
        self.machine.state.facing = match (dx, dy) {
            (0, 1) => 2,
            (-1, 0) => 4,
            (1, 0) => 6,
            (0, -1) => 8,
            _ => self.machine.state.facing,
        };
        let (fx, fy) = (self.machine.state.player_x, self.machine.state.player_y);
        let (tx, ty) = (fx + dx, fy + dy);
        if !self.passable(tx, ty) {
            self.log("move_blocked", json!({"from": [fx, fy], "to": [tx, ty]}));
            return;
        }
        self.machine.state.player_x = tx;
        self.machine.state.player_y = ty;
        self.log("move", json!({"from": [fx, fy], "to": [tx, ty]}));
        let map_before = self.machine.state.current_map;
        if let Some((ev_idx, page_idx)) = self.page_at(tx, ty, TRIGGER_PLAYER_TOUCH) {
            let map_idx = self.machine.state.current_map.unwrap_or(0) as usize;
            self.run_map_page(map_idx, ev_idx, page_idx, "player_touch", 0);
        }
        if self.machine.state.current_map == map_before {
            // Stepping onto a parallel page (the corpus's door
            // idiom: unguarded trigger-4 pages whose only job is
            // a ■場所移動コモン call) fires it as a touch.
            if let Some((ev_idx, page_idx)) = self.page_at(tx, ty, TRIGGER_PARALLEL) {
                let map_idx = self.machine.state.current_map.unwrap_or(0) as usize;
                self.run_map_page(map_idx, ev_idx, page_idx, "player_touch", 0);
            }
        }
    }

    fn action(&mut self) {
        let facing = self.machine.state.facing;
        let (fx, fy) = match facing {
            4 => (-1, 0),
            6 => (1, 0),
            8 => (0, -1),
            _ => (0, 1),
        };
        let (px, py) = (self.machine.state.player_x, self.machine.state.player_y);
        for (tx, ty) in [(px + fx, py + fy), (px, py)] {
            if let Some((ev_idx, page_idx)) = self.page_at(tx, ty, TRIGGER_ACTION) {
                let map_idx = self.machine.state.current_map.unwrap_or(0) as usize;
                self.run_map_page(map_idx, ev_idx, page_idx, "action", 0);
                return;
            }
        }
        self.log("action_none", json!({"at": [px, py], "facing": facing}));
    }

    // -- save / load / warp ---------------------------------------------

    pub fn save_game(&mut self) {
        match self.machine.state.save_bytes() {
            Ok(bytes) => {
                let tmp = self.save_path.with_extension("tmp");
                let written = std::fs::write(&tmp, &bytes)
                    .and_then(|()| std::fs::rename(&tmp, &self.save_path));
                match written {
                    Ok(()) => self.log(
                        "save",
                        json!({
                            "path": self.save_path.display().to_string(),
                            "bytes": bytes.len(),
                            "sha256": sha256_hex(&bytes),
                            "state_hash": self.state_hash(),
                        }),
                    ),
                    Err(e) => self.log("save_failed", json!({"error": e.to_string()})),
                }
            }
            Err(e) => self.log("save_failed", json!({"error": format!("{e:?}")})),
        }
    }

    pub fn load_game(&mut self) {
        let bytes = match std::fs::read(&self.save_path) {
            Ok(b) => b,
            Err(e) => {
                self.log("load_failed", json!({"error": e.to_string()}));
                return;
            }
        };
        match State::from_save_bytes(&bytes) {
            Ok(state) => {
                self.machine.state = state;
                self.messages.clear();
                self.choice_notes.clear();
                self.mode = Mode::Game;
                self.log(
                    "load",
                    json!({
                        "path": self.save_path.display().to_string(),
                        "bytes": bytes.len(),
                        "sha256": sha256_hex(&bytes),
                        "state_hash": self.state_hash(),
                    }),
                );
            }
            Err(e) => self.log("load_failed", json!({"error": format!("{e:?}")})),
        }
    }

    /// Debug warp (see module docs): set the transfer triple as a
    /// door page would, then perform code 140's state transition.
    pub fn warp(&mut self, map: i64, x: i64, y: i64) {
        self.machine.state.set_int(1_600_080, map);
        self.machine.state.set_int(1_600_081, x);
        self.machine.state.set_int(1_600_082, y);
        self.machine.transfer(map, x, y);
        self.log(
            "warp",
            json!({
                "map": map, "x": x, "y": y, "via": "debug_warp",
                "reason": "code 250 direction unresolved; door path cannot reach 140 yet",
            }),
        );
        self.enter_map("debug_warp", 0);
    }

    /// Pre-answer the next code-102 choice (scripted sessions).
    pub fn queue_answer(&mut self, idx: usize) {
        self.answers.borrow_mut().push_back(idx);
        self.log("choose_queued", json!({"index": idx}));
    }

    // -- input ----------------------------------------------------------

    pub fn press(&mut self, key: Key) {
        match self.mode {
            Mode::Title => match key {
                Key::Up => self.menu_sel = self.menu_sel.saturating_sub(1),
                Key::Down => self.menu_sel = (self.menu_sel + 1).min(2),
                Key::Confirm => match self.menu_sel {
                    0 => self.new_game(),
                    1 => self.load_game(),
                    _ => {
                        self.quit = true;
                        self.log("quit", json!({"from": "title"}));
                    }
                },
                _ => {}
            },
            Mode::Game => {
                if !self.messages.is_empty() {
                    if key == Key::Confirm {
                        self.messages.pop_front();
                    }
                    return;
                }
                if !self.choice_notes.is_empty() {
                    if key == Key::Confirm {
                        self.choice_notes.pop_front();
                    }
                    return;
                }
                match key {
                    Key::Up => self.try_move(0, -1),
                    Key::Down => self.try_move(0, 1),
                    Key::Left => self.try_move(-1, 0),
                    Key::Right => self.try_move(1, 0),
                    Key::Confirm => self.action(),
                    Key::Save => self.save_game(),
                    Key::Load => self.load_game(),
                    Key::Debug => self.debug = !self.debug,
                    Key::Cancel => {
                        self.mode = Mode::Title;
                        self.log("to_title", json!({}));
                    }
                }
            }
        }
    }

    // -- rendering --------------------------------------------------------

    pub fn render(&mut self, fb: &mut Framebuffer) {
        match self.mode {
            Mode::Title => {
                let cfg = &self.machine.data.game.config;
                let title = self.strings.display_text(&cfg.title).to_owned();
                let title_msg = self.strings.display_text(&cfg.title_msg).to_owned();
                render_title(
                    fb,
                    &self.font,
                    &title,
                    &title_msg,
                    &["New Game", "Continue", "Quit"],
                    self.menu_sel,
                );
            }
            Mode::Game => {
                // Display prefers the B4 English translation
                // where the bundle carries one (source text
                // otherwise); the debug tag names the language
                // actually on screen.
                let raw_message = self.messages.front().cloned();
                let message = raw_message
                    .as_deref()
                    .map(|t| self.strings.display_text(t).to_owned());
                let message_tag = raw_message.as_deref().map(|t| {
                    if self.strings.is_translated(t) {
                        "en".to_string()
                    } else {
                        self.strings
                            .lang_of_text(t)
                            .map(|l| lang_label(l).to_string())
                            .unwrap_or_else(|| "??".to_string())
                    }
                });
                let choice_display = self.choice_notes.front().map(|(opts, chosen)| {
                    (
                        opts.iter()
                            .map(|o| self.strings.display_text(o).to_owned())
                            .collect::<Vec<_>>(),
                        *chosen,
                    )
                });
                let choice = choice_display
                    .as_ref()
                    .map(|(opts, chosen)| (opts.as_slice(), *chosen));
                let lines = if self.debug {
                    vec![
                        format!(
                            "state {}",
                            &self.state_hash()[..16.min(self.state_hash().len())]
                        ),
                        format!("last: {}", self.last_run.as_deref().unwrap_or("-")),
                        format!(
                            "texts shown {}  choices {}  tick {}",
                            self.machine.coverage.texts_shown,
                            self.machine.coverage.choices_taken,
                            self.tick
                        ),
                        format!("font: {}", "Data/YujiSyuku-Regular.ttf"),
                    ]
                } else {
                    Vec::new()
                };
                let mut scene = Scene {
                    data: &self.machine.data,
                    state: &self.machine.state,
                    images: &mut self.images,
                    font: &self.font,
                    strings: &self.strings,
                    debug: self.debug,
                    message: message.as_deref(),
                    choice_note: choice,
                    overlay: OverlayInfo {
                        lines: &lines,
                        message_tag,
                    },
                };
                render_map(fb, &mut scene);
            }
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn title_text(&self) -> &str {
        &self.machine.data.game.config.title
    }

    /// Asset-pack path of the game's title graphic if it ships one
    /// (unused by the current title screen; kept for the shell's
    /// diagnostics).
    pub fn font_asset_present(&self) -> bool {
        self.images
            .pack()
            .contains(&data_path("YujiSyuku-Regular.ttf"))
    }
}

fn install_hook(machine: &mut Machine, answers: &Rc<RefCell<VecDeque<usize>>>) {
    let answers = Rc::clone(answers);
    machine.choice_hook = Some(Box::new(move |_options: &[String]| {
        answers.borrow_mut().pop_front().unwrap_or(0)
    }));
}
