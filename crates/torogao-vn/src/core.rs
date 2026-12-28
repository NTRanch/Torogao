//! The VN core: a [`GameCore`] interpreter for `torogao-vn/1`
//! script documents.
//!
//! The interpreter auto-executes non-interactive statements
//! until an interaction point — a [`Stmt::Say`], a
//! [`Stmt::Menu`], an [`Stmt::Input`], a [`Stmt::Pause`], the
//! end of the program, or a fault. Commands map onto the
//! runtime vocabulary unchanged: `Advance` (or a confirm key /
//! a tap on the `vn` target) moves past a line or a pause;
//! `Choice` answers a menu (option = the ordinal of the
//! available choice) or an input (option = the entered text);
//! `Invoke{verb: "rollback", args: [n]}` rewinds n interaction
//! points over a bounded snapshot ring. Everything else is
//! ignored with a reason.
//!
//! All state is Tier 1. The snapshot ring is session-local
//! convenience state: it is deliberately **not** part of the
//! state hash or the save blob, so a restored save hashes
//! exactly as the state it was taken from (the runtime
//! envelope's binding check depends on that). The backlog is
//! the one unbounded component: the state hash covers it as
//! (length, rolling transcript digest) rather than by value,
//! and snapshots store its length and truncate on rollback,
//! so neither hashing nor snapshotting is quadratic in the
//! length of a playthrough.

use crate::expr::{Expr, Stores, Value, interpolate};
use crate::format::{Script, Stmt};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use torogao_runtime::command::Key;
use torogao_runtime::{
    Command, GameCore, GaugeView, Hash, MeterView, PresentationState, Refusal, RefusalClass,
    SaveBlob, StepReport, Verdict,
};

/// The save blob format this core writes inside the runtime
/// envelope.
pub const VN_SAVE_FORMAT: &str = "torogao-vn-save/1";

/// How many interaction-point snapshots the rollback ring
/// holds. Bounded by design (Tiger Style): rollback depth is
/// a contract, not an accident of memory.
pub const ROLLBACK_RING: usize = 256;

/// A named failure of the VN core: a genesis failure, or the
/// terminal fault a run ended in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VnFault(pub String);

impl fmt::Display for VnFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VnFault {}

impl From<crate::expr::ExprError> for VnFault {
    fn from(e: crate::expr::ExprError) -> Self {
        VnFault(e.0)
    }
}

/// One line of the visible transcript (backlog entry).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BacklogLine {
    /// The speaker's display name; `None` is narration.
    pub speaker: Option<String>,
    /// The line's text, interpolated.
    pub text: String,
}

/// What the core is waiting for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pending {
    /// A line is on screen; advance to continue.
    Say,
    /// A pause is on screen; advance to continue.
    Pause,
    /// A menu is open.
    Menu {
        /// The choice-point id (the current label).
        id: String,
        /// The menu statement's flat index — the stable
        /// identity of this choice point (a label can hold
        /// several menus).
        stmt: usize,
        /// The available choices' captions, in order. A
        /// `Choice` command's option is the ordinal into this
        /// list, as a decimal string.
        captions: Vec<String>,
    },
    /// An indefinite pause is on screen while a shown
    /// screen carries action targets: the point-and-click
    /// hub interaction. A `Choice` command's option is the
    /// ordinal into `options`, as a decimal string.
    Screen {
        /// The choice-point id (the current label).
        id: String,
        /// The pause statement's flat index — the stable
        /// identity of this hub point.
        stmt: usize,
        /// The target label names on offer, in offer order.
        options: Vec<String>,
    },
    /// A text input is open.
    Input {
        /// The choice-point id (the current label).
        id: String,
        /// The prompt text.
        prompt: String,
        /// The default value (what an empty answer yields).
        default: Value,
    },
    /// The program ended.
    Ended,
    /// The run faulted; the message names the cause.
    Fault(String),
}

/// An owned snapshot of the stage, for the rasterizer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageSnapshot {
    /// The background image name, if a scene is set.
    pub background: Option<String>,
    /// Shown sprites in stage order: (image, anchor).
    pub sprites: Vec<(String, Option<String>)>,
    /// Whether the dialogue window is shown.
    pub window_shown: bool,
    /// Whether a line is current.
    pub has_line: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum PendingKind {
    None,
    Say,
    Pause,
    Screen,
    Menu,
    Input,
    Ended,
    Fault,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ChannelState {
    current: Option<String>,
    queue: Vec<String>,
    stopped: bool,
    paused: bool,
    /// Channel volume in milli-units (1000 = full), set by
    /// `renpy.music.set_volume` (whose float argument the
    /// importer desugars to milli-units — Tier 1).
    volume_milli: i64,
}

impl Default for ChannelState {
    fn default() -> Self {
        ChannelState {
            current: None,
            queue: Vec::new(),
            stopped: true,
            paused: false,
            volume_milli: 1000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SpriteState {
    tag: String,
    image: String,
    at: Option<String>,
}

/// The full Tier-1 sim state. This exact shape is what the
/// state hash covers and what the save blob carries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    tick: u64,
    pc: usize,
    call_stack: Vec<usize>,
    vars: BTreeMap<String, Value>,
    persistent: BTreeMap<String, Value>,
    background: Option<String>,
    sprites: Vec<SpriteState>,
    screens: Vec<String>,
    window: String,
    audio: BTreeMap<String, ChannelState>,
    voice: Option<String>,
    phone: BTreeMap<String, Vec<BacklogLine>>,
    phone_saved: BTreeMap<String, Vec<BacklogLine>>,
    /// The phone conversation currently shown, if any
    /// (`nvl_swap` selects it). The `nvl_list` store
    /// variable mirrors this conversation's list.
    current_contact: Option<String>,
    gallery: Vec<String>,
    clock: BTreeMap<String, Value>,
    backlog: Vec<BacklogLine>,
    /// Character id → display-name template, copied from
    /// the script at construction and after a load. Static
    /// script data: skipped in saves (the script hash binds
    /// it) and in the state hash.
    #[serde(skip)]
    char_displays: BTreeMap<String, String>,
    /// Rolling digest of every backlog event (line appends
    /// and extends), in order. The state hash covers the
    /// backlog through this digest plus its length.
    transcript_digest: String,
    current_line: Option<BacklogLine>,
    current_label: String,
    pending: PendingKind,
    menu_stmt: usize,
    menu_available: Vec<usize>,
    /// At a screen interaction point: the offered targets
    /// as (label name, is-call) pairs, in offer order.
    screen_targets: Vec<(String, bool)>,
    /// The pause statement that opened the screen point.
    screen_stmt: usize,
    input_var: String,
    input_prompt: String,
    input_default: Value,
    executed: u64,
    fault: Option<String>,
}

impl State {
    fn genesis() -> State {
        State {
            tick: 0,
            pc: 0,
            call_stack: Vec::new(),
            vars: BTreeMap::new(),
            persistent: BTreeMap::new(),
            background: None,
            sprites: Vec::new(),
            screens: Vec::new(),
            window: "show".to_string(),
            audio: BTreeMap::new(),
            voice: None,
            phone: BTreeMap::new(),
            phone_saved: BTreeMap::new(),
            current_contact: None,
            gallery: Vec::new(),
            clock: BTreeMap::new(),
            char_displays: BTreeMap::new(),
            backlog: Vec::new(),
            transcript_digest: Hash::sha256(b"torogao-vn transcript").0,
            current_line: None,
            current_label: String::new(),
            pending: PendingKind::None,
            menu_stmt: 0,
            menu_available: Vec::new(),
            screen_targets: Vec::new(),
            screen_stmt: 0,
            input_var: String::new(),
            input_prompt: String::new(),
            input_default: Value::Null,
            executed: 0,
            fault: None,
        }
    }

    fn stores(&self) -> Stores<'_> {
        Stores {
            vars: &self.vars,
            persistent: &self.persistent,
            characters: &self.char_displays,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct SaveDoc {
    format: String,
    script_hash: String,
    state: State,
}

fn canonical<T: Serialize>(value: &T) -> String {
    let value = serde_json::to_value(value).unwrap_or(serde_json::Value::Null);
    torogao_format::jsonfmt::to_d_json(&value)
}

fn refusal(class: RefusalClass, msg: impl Into<String>) -> Refusal {
    Refusal::new(class, msg.into())
}

/// The VN game core. Construct from a script document; the
/// core runs to the first interaction point at construction.
pub struct VnCore {
    script: Script,
    core_id: String,
    state: State,
    /// Interaction-point snapshots for rollback: the state
    /// with its backlog emptied, plus the backlog length at
    /// the stop (rollback truncates the live backlog to it).
    ring: Vec<(State, usize)>,
    /// Genesis assignments that failed to evaluate, by name
    /// (their source names a value outside the bounded world —
    /// a transform object, a skipped define). Recorded, never
    /// hidden: a later read of one faults by name.
    pub genesis_skips: Vec<String>,
}

/// The character display map for a script: its defined
/// characters plus the engine built-ins Ren'Py predefines
/// (`narrator`, `nvl_narrator` — used by scripts without a
/// definition; both show no name).
fn seed_char_displays(script: &Script) -> BTreeMap<String, String> {
    let mut displays: BTreeMap<String, String> = script
        .characters
        .iter()
        .map(|(id, def)| (id.clone(), def.display.clone()))
        .collect();
    for builtin in ["narrator", "nvl_narrator"] {
        displays.entry(builtin.to_string()).or_default();
    }
    displays
}

impl VnCore {
    /// Builds a core over `script` and runs genesis: defines,
    /// then defaults, then auto-execution to the first
    /// interaction point.
    ///
    /// # Errors
    ///
    /// Returns a [`VnFault`] when the script has no `start`
    /// label. Genesis assignment failures do not fail
    /// construction; they are recorded in
    /// [`VnCore::genesis_skips`].
    pub fn new(script: Script) -> Result<Self, VnFault> {
        let Some(&start) = script.labels.get("start") else {
            return Err(VnFault("script has no 'start' label".to_string()));
        };
        let core_id = format!("torogao-vn:{}", script.title);
        let mut state = State::genesis();
        state.pc = start;
        let mut core = VnCore {
            script,
            core_id,
            state,
            ring: Vec::new(),
            genesis_skips: Vec::new(),
        };
        core.state.char_displays = seed_char_displays(&core.script);
        let genesis: Vec<(String, Expr)> = core
            .script
            .defines
            .iter()
            .chain(core.script.defaults.iter())
            .cloned()
            .collect();
        core.state
            .vars
            .insert("nvl_list".to_string(), Value::List(Vec::new()));
        // Engine-provided store names with fixed semantics
        // in this runtime, seeded before genesis (a script
        // assignment of the same name would land later and
        // win, as in Ren'Py). `_in_replay` is the replay
        // name inside a gallery scene replay and None
        // outside one; this runtime has no replay mode, so
        // it is None. (Census: read once in the proof title,
        // a bare condition at Chapter_3.rpy:7976.)
        core.state
            .vars
            .insert("_in_replay".to_string(), Value::Null);
        for (name, expr) in genesis {
            match expr.eval(&core.state.stores()) {
                Ok(value) => core.set_store(&name, value),
                Err(_) => core.genesis_skips.push(name),
            }
        }
        core.run_until_stop(&mut Vec::new());
        Ok(core)
    }

    /// The script document this core interprets.
    #[must_use]
    pub fn script(&self) -> &Script {
        &self.script
    }

    /// What the core is waiting for.
    #[must_use]
    pub fn pending(&self) -> Pending {
        match self.state.pending {
            PendingKind::Say => Pending::Say,
            PendingKind::Pause => Pending::Pause,
            PendingKind::Ended => Pending::Ended,
            PendingKind::Fault => Pending::Fault(
                self.state
                    .fault
                    .clone()
                    .unwrap_or_else(|| "unknown fault".to_string()),
            ),
            PendingKind::Screen => Pending::Screen {
                id: self.state.current_label.clone(),
                stmt: self.state.screen_stmt,
                options: self
                    .state
                    .screen_targets
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect(),
            },
            PendingKind::Input => Pending::Input {
                id: self.state.current_label.clone(),
                prompt: self.state.input_prompt.clone(),
                default: self.state.input_default.clone(),
            },
            PendingKind::Menu => {
                let captions = match self.script.program.get(self.state.menu_stmt) {
                    Some(Stmt::Menu { choices, .. }) => self
                        .state
                        .menu_available
                        .iter()
                        .filter_map(|&i| choices.get(i))
                        .map(|c| {
                            interpolate(&c.caption, &self.state.stores())
                                .unwrap_or_else(|_| c.caption.clone())
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                Pending::Menu {
                    id: self.state.current_label.clone(),
                    stmt: self.state.menu_stmt,
                    captions,
                }
            }
            PendingKind::None => Pending::Say,
        }
    }

    /// The current label name.
    #[must_use]
    pub fn current_label(&self) -> &str {
        &self.state.current_label
    }

    /// The visible transcript so far.
    #[must_use]
    pub fn backlog(&self) -> &[BacklogLine] {
        &self.state.backlog
    }

    /// Statements executed so far.
    #[must_use]
    pub fn executed(&self) -> u64 {
        self.state.executed
    }

    /// The stage, as an owned snapshot for the rasterizer.
    #[must_use]
    pub fn stage(&self) -> StageSnapshot {
        StageSnapshot {
            background: self.state.background.clone(),
            sprites: self
                .state
                .sprites
                .iter()
                .map(|s| (s.image.clone(), s.at.clone()))
                .collect(),
            window_shown: self.state.window != "hide",
            has_line: self.state.current_line.is_some(),
        }
    }

    fn set_store(&mut self, path: &str, value: Value) {
        if let Some(rest) = path.strip_prefix("persistent.") {
            self.state.persistent.insert(rest.to_string(), value);
        } else {
            self.state.vars.insert(path.to_string(), value);
        }
    }

    fn get_store(&self, path: &str) -> Option<&Value> {
        if let Some(rest) = path.strip_prefix("persistent.") {
            self.state.persistent.get(rest)
        } else {
            self.state.vars.get(path)
        }
    }

    fn fault(&mut self, msg: String) {
        self.state.fault = Some(msg);
        self.state.pending = PendingKind::Fault;
    }

    fn push_snapshot(&mut self) {
        if self.ring.len() >= ROLLBACK_RING {
            self.ring.remove(0);
        }
        let mut snap = self.state.clone();
        let backlog_len = snap.backlog.len();
        snap.backlog = Vec::new();
        self.ring.push((snap, backlog_len));
    }

    /// Folds one backlog event into the transcript digest.
    fn digest_event(&mut self, speaker: &Option<String>, text: &str, extend: bool) {
        let mut buf = Vec::with_capacity(self.state.transcript_digest.len() + text.len() + 8);
        buf.extend_from_slice(self.state.transcript_digest.as_bytes());
        buf.push(if extend { b'E' } else { b'L' });
        buf.extend_from_slice(speaker.as_deref().unwrap_or("").as_bytes());
        buf.push(0);
        buf.extend_from_slice(text.as_bytes());
        self.state.transcript_digest = Hash::sha256(&buf).0;
    }

    fn eval(&self, expr: &Expr) -> Result<Value, VnFault> {
        // A character id in an expression position (a host
        // call argument is the evidenced shape: the phone
        // system passes `nvl_narrator` to `nvl_add`) reads
        // as the character's display name, interpolated —
        // the value Ren'Py's own phone code consumes. A
        // store variable of the same name wins, as in
        // Ren'Py, where the character IS a store variable.
        if let Expr::Name(path) = expr {
            if !path.contains('.') && self.get_store(path).is_none() {
                if let Some(template) = self.state.char_displays.get(path) {
                    let template = template.clone();
                    return Ok(Value::Str(self.interpolate(&template)?));
                }
            }
        }
        Ok(expr.eval(&self.state.stores())?)
    }

    fn interpolate(&self, text: &str) -> Result<String, VnFault> {
        Ok(interpolate(text, &self.state.stores())?)
    }

    /// Auto-executes until an interaction point, the end of
    /// the program, or a fault. Events accumulate in `events`.
    fn run_until_stop(&mut self, events: &mut Vec<String>) {
        loop {
            match self.state.pending {
                PendingKind::Say
                | PendingKind::Pause
                | PendingKind::Screen
                | PendingKind::Menu
                | PendingKind::Input
                | PendingKind::Ended
                | PendingKind::Fault => return,
                PendingKind::None => {}
            }
            if self.state.pc >= self.script.program.len() {
                if let Some(ret) = self.state.call_stack.pop() {
                    self.state.pc = ret;
                    continue;
                }
                self.state.pending = PendingKind::Ended;
                events.push("ended".to_string());
                self.push_snapshot();
                return;
            }
            let stmt = self.script.program[self.state.pc].clone();
            self.state.executed += 1;
            if let Err(fault) = self.exec(&stmt, events) {
                self.fault(fault.0);
                return;
            }
        }
    }

    fn exec(&mut self, stmt: &Stmt, events: &mut Vec<String>) -> Result<(), VnFault> {
        match stmt {
            Stmt::Label { name } => {
                self.state.current_label = name.clone();
                self.state.pc += 1;
                events.push(format!("label:{name}"));
            }
            Stmt::Say {
                speaker,
                text,
                extend,
            } => {
                let text = self.interpolate(text)?;
                let display = match speaker {
                    Some(id) => {
                        let raw = self
                            .state
                            .char_displays
                            .get(id)
                            .cloned()
                            .unwrap_or_else(|| id.clone());
                        Some(self.interpolate(&raw)?)
                    }
                    None => None,
                };
                self.digest_event(&display, &text, *extend);
                // An NVL-kind line spoken while a phone
                // conversation is current joins that
                // conversation (and its nvl_list mirror).
                if let (Some(id), Some(contact)) = (speaker, self.state.current_contact.clone()) {
                    if self.is_nvl_speaker(id) {
                        if *extend {
                            if let Some(last) = self
                                .state
                                .phone
                                .entry(contact.clone())
                                .or_default()
                                .last_mut()
                            {
                                last.text.push_str(&text);
                            }
                        } else {
                            self.state
                                .phone
                                .entry(contact)
                                .or_default()
                                .push(BacklogLine {
                                    speaker: display.clone(),
                                    text: text.clone(),
                                });
                        }
                        self.sync_nvl_list();
                    }
                }
                if *extend {
                    if let Some(last) = self.state.backlog.last_mut() {
                        last.text.push_str(&text);
                    }
                    if let Some(current) = &mut self.state.current_line {
                        current.text.push_str(&text);
                    } else {
                        let line = BacklogLine {
                            speaker: display.clone(),
                            text: text.clone(),
                        };
                        self.state.backlog.push(line.clone());
                        self.state.current_line = Some(line);
                    }
                } else {
                    let line = BacklogLine {
                        speaker: display,
                        text,
                    };
                    self.state.backlog.push(line.clone());
                    self.state.current_line = Some(line);
                }
                self.state.pc += 1;
                self.state.pending = PendingKind::Say;
                self.push_snapshot();
            }
            Stmt::Scene { image, .. } => {
                self.state.background = if image.is_empty() {
                    None
                } else {
                    Some(image.clone())
                };
                self.state.sprites.clear();
                self.state.pc += 1;
            }
            Stmt::Show { image, at, .. } => {
                let tag = image.split_whitespace().next().unwrap_or("").to_string();
                self.state.sprites.retain(|s| s.tag != tag);
                self.state.sprites.push(SpriteState {
                    tag,
                    image: image.clone(),
                    at: at.clone(),
                });
                self.state.pc += 1;
            }
            Stmt::Hide { tag, .. } => {
                self.state.sprites.retain(|s| &s.tag != tag);
                self.state.pc += 1;
            }
            Stmt::ShowScreen { name } => {
                if !self.state.screens.contains(name) {
                    self.state.screens.push(name.clone());
                }
                self.state.pc += 1;
            }
            Stmt::HideScreen { name } => {
                self.state.screens.retain(|s| s != name);
                self.state.pc += 1;
            }
            Stmt::With { .. } => {
                self.state.pc += 1;
            }
            Stmt::Play { channel, file } => {
                let entry = self.state.audio.entry(channel.clone()).or_default();
                entry.current = Some(file.clone());
                entry.queue.clear();
                entry.stopped = false;
                self.state.pc += 1;
            }
            Stmt::Queue { channel, file } => {
                let entry = self.state.audio.entry(channel.clone()).or_default();
                entry.queue.push(file.clone());
                self.state.pc += 1;
            }
            Stmt::Stop { channel } => {
                let entry = self.state.audio.entry(channel.clone()).or_default();
                entry.current = None;
                entry.queue.clear();
                entry.stopped = true;
                self.state.pc += 1;
            }
            Stmt::Voice { file } => {
                self.state.voice = Some(file.clone());
                self.state.pc += 1;
            }
            Stmt::Pause { milli } => {
                self.state.screen_stmt = self.state.pc;
                self.state.pc += 1;
                // An indefinite pause (bare `pause` /
                // `renpy.pause()`) is the hub wait: when a
                // shown screen carries action targets, they
                // are the interaction. A timed pause is a
                // plain pause, targets or not.
                let mut offered: Vec<(String, bool)> = Vec::new();
                if milli.is_none() {
                    for screen in &self.state.screens {
                        if let Some(targets) = self.script.screens.get(screen) {
                            for target in targets {
                                if self.script.labels.contains_key(&target.label)
                                    && !offered.iter().any(|(n, _)| n == &target.label)
                                {
                                    offered.push((target.label.clone(), target.call));
                                }
                            }
                        }
                    }
                }
                if offered.is_empty() {
                    self.state.pending = PendingKind::Pause;
                } else {
                    self.state.screen_targets = offered;
                    self.state.pending = PendingKind::Screen;
                }
                self.push_snapshot();
            }
            Stmt::Window { mode } => {
                self.state.window = mode.clone();
                self.state.pc += 1;
            }
            Stmt::SetVar { name, expr } => {
                let value = self.eval(expr)?;
                self.set_store(name, value);
                self.state.pc += 1;
            }
            Stmt::IndexSet { name, index, expr } => {
                let index = self.eval(index)?;
                let value = self.eval(expr)?;
                self.index_set(name, &index, value)?;
                self.state.pc += 1;
            }
            Stmt::ListOp { name, append, expr } => {
                let item = self.eval(expr)?;
                self.list_op(name, *append, item)?;
                self.state.pc += 1;
            }
            Stmt::HostCall { name, args } => {
                let mut values = Vec::with_capacity(args.len());
                for arg in args {
                    // A bare name as a host argument is
                    // data for the host — a character
                    // reference is the evidenced shape (the
                    // phone system passes message characters
                    // like `orim`, whose definitions live in
                    // a base-game file this copy lacks). An
                    // unknown bare name is passed as its own
                    // id string and traced, never faulted;
                    // a compound expression with an unknown
                    // name inside still faults as a bug.
                    let value = match arg {
                        Expr::Name(path)
                            if !path.contains('.')
                                && self.get_store(path).is_none()
                                && !self.state.char_displays.contains_key(path) =>
                        {
                            events.push(format!("host-arg-name:{path}"));
                            Value::Str(path.clone())
                        }
                        _ => self.eval(arg)?,
                    };
                    values.push(value);
                }
                self.host_call(name, &values, events);
                self.state.pc += 1;
            }
            Stmt::Input {
                var,
                prompt,
                default,
            } => {
                let default = self.eval(default)?;
                self.state.input_var = var.clone();
                self.state.input_prompt = prompt.clone();
                self.state.input_default = default;
                self.state.pc += 1;
                self.state.pending = PendingKind::Input;
                self.push_snapshot();
            }
            Stmt::Menu { choices, after } => {
                let mut available = Vec::new();
                for (i, choice) in choices.iter().enumerate() {
                    let open = match &choice.condition {
                        Some(cond) => self.eval(cond)?.truthy(),
                        None => true,
                    };
                    if open {
                        available.push(i);
                    }
                }
                if available.is_empty() {
                    // Ren'Py semantics: a menu whose choices
                    // are all conditioned out is not shown —
                    // execution continues past the whole
                    // construct (the choice bodies are laid
                    // out between the menu and `after`, so
                    // this is a jump, not a step). The
                    // message-reading loop is the shape: each
                    // choice appends its key and jumps back;
                    // when all are read, the menu falls
                    // through.
                    self.state.pc = *after;
                    return Ok(());
                }
                self.state.menu_stmt = self.state.pc;
                self.state.menu_available = available;
                self.state.pc += 1;
                self.state.pending = PendingKind::Menu;
                self.push_snapshot();
            }
            Stmt::JumpIfFalse { expr, target } => {
                if self.eval(expr)?.truthy() {
                    self.state.pc += 1;
                } else {
                    self.state.pc = *target;
                }
            }
            Stmt::Jump { target } => {
                self.state.pc = *target;
            }
            Stmt::Call { target } => {
                self.state.call_stack.push(self.state.pc + 1);
                self.state.pc = *target;
            }
            Stmt::Return => match self.state.call_stack.pop() {
                Some(ret) => self.state.pc = ret,
                None => {
                    self.state.pending = PendingKind::Ended;
                    events.push("ended".to_string());
                    self.push_snapshot();
                }
            },
        }
        Ok(())
    }

    fn index_set(&mut self, name: &str, index: &Value, value: Value) -> Result<(), VnFault> {
        let mut container = self
            .get_store(name)
            .cloned()
            .ok_or_else(|| VnFault(format!("index assignment to unknown name '{name}'")))?;
        match (&mut container, index) {
            (Value::List(list), Value::Int(i)) => {
                let idx = if *i < 0 { list.len() as i64 + i } else { *i };
                if idx < 0 || idx as usize >= list.len() {
                    return Err(VnFault(format!(
                        "list index {i} out of range for '{name}' (len {})",
                        list.len()
                    )));
                }
                list[idx as usize] = value;
            }
            (Value::Dict(dict), Value::Str(key)) => {
                dict.insert(key.clone(), value);
            }
            _ => {
                return Err(VnFault(format!(
                    "cannot index-assign '{name}' with this index/value shape"
                )));
            }
        }
        self.set_store(name, container);
        Ok(())
    }

    fn list_op(&mut self, name: &str, append: bool, item: Value) -> Result<(), VnFault> {
        let mut container = self
            .get_store(name)
            .cloned()
            .ok_or_else(|| VnFault(format!("list operation on unknown name '{name}'")))?;
        match &mut container {
            Value::List(list) => {
                if append {
                    list.push(item);
                } else if let Some(pos) = list.iter().position(|x| *x == item) {
                    list.remove(pos);
                } else {
                    return Err(VnFault(format!("remove of an absent item from '{name}'")));
                }
            }
            _ => return Err(VnFault(format!("list operation on non-list '{name}'"))),
        }
        self.set_store(name, container);
        Ok(())
    }

    /// Rebuilds the `nvl_list` store variable from the
    /// current conversation: Ren'Py's NVL window list is,
    /// in this phone model, exactly the current contact's
    /// message list as (speaker, text) pairs — the shape
    /// scripts index into (`store.nvl_list[40][1]`).
    fn sync_nvl_list(&mut self) {
        let pairs: Vec<Value> = match &self.state.current_contact {
            Some(contact) => self
                .state
                .phone
                .get(contact)
                .map(|list| {
                    list.iter()
                        .map(|line| {
                            Value::List(vec![
                                Value::Str(line.speaker.clone().unwrap_or_default()),
                                Value::Str(line.text.clone()),
                            ])
                        })
                        .collect()
                })
                .unwrap_or_default(),
            None => Vec::new(),
        };
        self.state
            .vars
            .insert("nvl_list".to_string(), Value::List(pairs));
    }

    /// Whether a speaker id is NVL-kind (its lines join the
    /// current phone conversation): defined NVL characters,
    /// characters the title's phone calls name as message
    /// speakers (marked at import), and the NVL narrator.
    fn is_nvl_speaker(&self, id: &str) -> bool {
        id == "nvl_narrator" || self.script.characters.get(id).is_some_and(|c| c.nvl)
    }

    /// The host-call table's estate semantics. Host calls are
    /// deliberately tolerant of argument shapes (the importer
    /// bounded the *names*; the shapes are the title's own
    /// convention) but never silent: every call lands in the
    /// step's event trace.
    fn host_call(&mut self, name: &str, args: &[Value], events: &mut Vec<String>) {
        events.push(format!("host:{name}"));
        let text = |i: usize| -> String { self.arg_text(args, i) };
        let int = |i: usize| -> i64 { Self::arg_int(args, i) };
        match name {
            "nvl_add" => {
                let contact = text(0);
                let (speaker, body) = if args.len() >= 3 {
                    (Some(text(1)), text(2))
                } else {
                    (None, text(1))
                };
                let line = BacklogLine {
                    speaker: speaker.clone(),
                    text: body.clone(),
                };
                self.state
                    .phone
                    .entry(contact.clone())
                    .or_default()
                    .push(line);
                self.sync_nvl_list();
                let presented = match &speaker {
                    Some(who) => format!("{who}: {body}"),
                    None => body,
                };
                self.digest_event(&Some(contact.clone()), &presented, false);
                self.state.backlog.push(BacklogLine {
                    speaker: Some(contact),
                    text: presented,
                });
            }
            "nvl_swap" => {
                // Selects the current conversation: the
                // window (nvl_list) now mirrors this
                // contact's message list.
                let contact = text(0);
                self.state.phone.entry(contact.clone()).or_default();
                self.state.current_contact = Some(contact);
                self.sync_nvl_list();
            }
            "nvl_clear" => {
                if args.is_empty() {
                    if let Some(contact) = self.state.current_contact.clone() {
                        self.state.phone.insert(contact, Vec::new());
                    }
                } else {
                    self.state.phone.insert(text(0), Vec::new());
                }
                self.sync_nvl_list();
            }
            "nvl_remove_last" => {
                if let Some(list) = self.state.phone.get_mut(&text(0)) {
                    list.pop();
                }
                self.sync_nvl_list();
            }
            "nvl_replace" => {
                // (index, speaker, text): rewrite one entry
                // of the current conversation in place (the
                // "Message deleted." fixup is the shape).
                let index = int(0);
                let speaker = text(1);
                let body = text(2);
                if index >= 0 {
                    if let Some(contact) = self.state.current_contact.clone() {
                        if let Some(entry) = self
                            .state
                            .phone
                            .entry(contact)
                            .or_default()
                            .get_mut(index as usize)
                        {
                            entry.speaker = if speaker.is_empty() {
                                None
                            } else {
                                Some(speaker)
                            };
                            entry.text = body;
                        }
                    }
                }
                self.sync_nvl_list();
            }
            "nvl_load_convo" => {
                // Loads a saved conversation into the
                // current one.
                let name = text(0);
                if let Some(contact) = self.state.current_contact.clone() {
                    let saved = self
                        .state
                        .phone_saved
                        .get(&name)
                        .cloned()
                        .unwrap_or_default();
                    self.state.phone.insert(contact, saved);
                    self.sync_nvl_list();
                }
            }
            "nvl_save_convo" => {
                // Saves the current conversation under a
                // name: the named contact's list becomes
                // the current list (a later swap to it shows
                // these messages — the utm/Takako scene is
                // the evidence) and the slot keeps a copy
                // for `nvl_load_convo`.
                let name = text(0);
                if let Some(contact) = self.state.current_contact.clone() {
                    let current = self.state.phone.get(&contact).cloned().unwrap_or_default();
                    self.state.phone_saved.insert(name.clone(), current.clone());
                    self.state.phone.insert(name, current);
                }
            }
            "add_cg_to_gallery" => {
                let cg = text(0);
                if !self.state.gallery.contains(&cg) {
                    self.state.gallery.push(cg);
                }
            }
            "setDate" => {
                self.state
                    .clock
                    .insert("date".to_string(), Value::List(args.to_vec()));
            }
            "advance_days" => {
                let cur = match self.state.clock.get("day") {
                    Some(Value::Int(n)) => *n,
                    _ => 0,
                };
                self.state
                    .clock
                    .insert("day".to_string(), Value::Int(cur + int(0)));
            }
            "set_message_time" => {
                let minutes = if args.len() >= 2 {
                    int(0) * 60 + int(1)
                } else {
                    int(0)
                };
                self.state
                    .clock
                    .insert("message_minutes".to_string(), Value::Int(minutes));
            }
            "set_relative_message_time" => {
                let base = match self.state.clock.get("message_minutes") {
                    Some(Value::Int(n)) => *n,
                    _ => 0,
                };
                self.state.clock.insert(
                    "message_minutes".to_string(),
                    Value::Int(base + int(0) * 60 + int(1)),
                );
            }
            "advance_message_time" => {
                let cur = match self.state.clock.get("message_minutes") {
                    Some(Value::Int(n)) => *n,
                    _ => 0,
                };
                self.state.clock.insert(
                    "message_minutes".to_string(),
                    Value::Int(cur + int(0) * 60 + int(1)),
                );
            }
            "renpy.music.set_pause" => {
                let channel = if args.len() >= 2 && matches!(args[1], Value::Str(_)) {
                    text(1)
                } else {
                    "music".to_string()
                };
                self.state.audio.entry(channel).or_default().paused =
                    args.first().map(|v| v.truthy()).unwrap_or(false);
            }
            "renpy.music.set_volume" => {
                let channel = if args.len() >= 2 && matches!(args[1], Value::Str(_)) {
                    text(1)
                } else {
                    "music".to_string()
                };
                self.state.audio.entry(channel).or_default().volume_milli = int(0);
            }
            "renpy.show_screen" => {
                let name = text(0);
                if !name.is_empty() && !self.state.screens.contains(&name) {
                    self.state.screens.push(name);
                }
            }
            "music_pause" => {
                self.state
                    .audio
                    .entry("music".to_string())
                    .or_default()
                    .paused = true;
            }
            "music_resume" => {
                self.state
                    .audio
                    .entry("music".to_string())
                    .or_default()
                    .paused = false;
            }
            // renpy.force_autosave and the recorded no-state
            // presentation ops: the event trace above is the
            // record.
            _ => {}
        }
    }

    /// A host-call argument as interpolated text (the
    /// title's convention: string arguments are display
    /// strings, interpolated like say text).
    fn arg_text(&self, args: &[Value], i: usize) -> String {
        match args.get(i) {
            Some(Value::Str(s)) => self.interpolate(s).unwrap_or_else(|_| s.clone()),
            Some(v) => v.display(),
            None => String::new(),
        }
    }

    /// A host-call argument as an integer (0 when absent or
    /// not an integer — the clock family's convention).
    fn arg_int(args: &[Value], i: usize) -> i64 {
        match args.get(i) {
            Some(Value::Int(n)) => *n,
            _ => 0,
        }
    }

    fn do_rollback(&mut self, n: i64) -> Verdict {
        if n < 1 {
            return Verdict::Refused {
                reason: "rollback count must be at least 1".to_string(),
            };
        }
        let n = n as usize;
        if self.ring.len() <= n {
            return Verdict::Refused {
                reason: format!(
                    "rollback {n} exceeds the {} recorded interaction points",
                    self.ring.len().saturating_sub(1)
                ),
            };
        }
        let target = self.ring.len() - 1 - n;
        let (snap, backlog_len) = self.ring[target].clone();
        let mut backlog = std::mem::take(&mut self.state.backlog);
        backlog.truncate(backlog_len);
        self.state = snap;
        self.state.backlog = backlog;
        self.ring.truncate(target + 1);
        Verdict::Applied
    }

    fn do_choice(&mut self, id: &str, option: Option<&str>, events: &mut Vec<String>) -> Verdict {
        if id != self.state.current_label {
            return Verdict::Refused {
                reason: format!(
                    "choice id '{id}' does not name the pending point '{}'",
                    self.state.current_label
                ),
            };
        }
        match self.state.pending {
            PendingKind::Menu => {
                let Some(option) = option else {
                    return Verdict::Refused {
                        reason: "a menu choice needs an option ordinal".to_string(),
                    };
                };
                let Ok(ordinal) = option.parse::<usize>() else {
                    return Verdict::Refused {
                        reason: format!("menu option '{option}' is not an ordinal"),
                    };
                };
                let Some(&choice_idx) = self.state.menu_available.get(ordinal) else {
                    return Verdict::Refused {
                        reason: format!(
                            "menu option {ordinal} out of range ({} available)",
                            self.state.menu_available.len()
                        ),
                    };
                };
                let body = match self.script.program.get(self.state.menu_stmt) {
                    Some(Stmt::Menu { choices, .. }) => choices[choice_idx].body,
                    _ => {
                        return Verdict::Refused {
                            reason: "the pending menu is gone".to_string(),
                        };
                    }
                };
                self.state.pending = PendingKind::None;
                self.state.pc = body;
                self.run_until_stop(events);
                Verdict::Applied
            }
            PendingKind::Screen => {
                let Some(option) = option else {
                    return Verdict::Refused {
                        reason: "a screen choice needs an option ordinal".to_string(),
                    };
                };
                let Ok(ordinal) = option.parse::<usize>() else {
                    return Verdict::Refused {
                        reason: format!("screen option '{option}' is not an ordinal"),
                    };
                };
                let Some((name, call)) = self.state.screen_targets.get(ordinal).cloned() else {
                    return Verdict::Refused {
                        reason: format!(
                            "screen option {ordinal} out of range ({} available)",
                            self.state.screen_targets.len()
                        ),
                    };
                };
                let Some(&target) = self.script.labels.get(&name) else {
                    return Verdict::Refused {
                        reason: format!("screen target '{name}' is not a label"),
                    };
                };
                self.state.pending = PendingKind::None;
                if call {
                    // The return address is the statement
                    // after the pause (pc already points
                    // past it).
                    self.state.call_stack.push(self.state.pc);
                }
                self.state.pc = target;
                self.run_until_stop(events);
                Verdict::Applied
            }
            PendingKind::Input => {
                let entered = option
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| self.state.input_default.display());
                let var = self.state.input_var.clone();
                self.set_store(&var, Value::Str(entered));
                self.state.pending = PendingKind::None;
                self.run_until_stop(events);
                Verdict::Applied
            }
            _ => Verdict::Refused {
                reason: "no choice is pending".to_string(),
            },
        }
    }

    fn do_advance(&mut self, events: &mut Vec<String>) -> Verdict {
        match self.state.pending {
            PendingKind::Say | PendingKind::Pause => {
                self.state.pending = PendingKind::None;
                self.run_until_stop(events);
                Verdict::Applied
            }
            PendingKind::Menu | PendingKind::Input | PendingKind::Screen => Verdict::Refused {
                reason: "a choice is pending; Advance does not answer it".to_string(),
            },
            PendingKind::Ended => Verdict::Ignored {
                reason: "the game has ended".to_string(),
            },
            PendingKind::Fault => Verdict::Ignored {
                reason: "the run has faulted".to_string(),
            },
            PendingKind::None => Verdict::Ignored {
                reason: "nothing is pending".to_string(),
            },
        }
    }
}

/// The hash view of the state: every field by reference,
/// with the backlog represented as (length, rolling digest)
/// so a hash never serializes the whole transcript.
#[derive(Serialize)]
struct HashView<'a> {
    tick: u64,
    pc: usize,
    call_stack: &'a [usize],
    vars: &'a BTreeMap<String, Value>,
    persistent: &'a BTreeMap<String, Value>,
    background: &'a Option<String>,
    sprites: &'a [SpriteState],
    screens: &'a [String],
    window: &'a str,
    audio: &'a BTreeMap<String, ChannelState>,
    voice: &'a Option<String>,
    phone: &'a BTreeMap<String, Vec<BacklogLine>>,
    phone_saved: &'a BTreeMap<String, Vec<BacklogLine>>,
    current_contact: &'a Option<String>,
    gallery: &'a [String],
    clock: &'a BTreeMap<String, Value>,
    backlog_len: usize,
    transcript_digest: &'a str,
    current_line: &'a Option<BacklogLine>,
    current_label: &'a str,
    pending: PendingKind,
    menu_stmt: usize,
    menu_available: &'a [usize],
    screen_targets: &'a [(String, bool)],
    screen_stmt: usize,
    input_var: &'a str,
    input_prompt: &'a str,
    input_default: &'a Value,
    executed: u64,
    fault: &'a Option<String>,
}

impl<'a> HashView<'a> {
    fn of(state: &'a State) -> Self {
        HashView {
            tick: state.tick,
            pc: state.pc,
            call_stack: &state.call_stack,
            vars: &state.vars,
            persistent: &state.persistent,
            background: &state.background,
            sprites: &state.sprites,
            screens: &state.screens,
            window: &state.window,
            audio: &state.audio,
            voice: &state.voice,
            phone: &state.phone,
            phone_saved: &state.phone_saved,
            current_contact: &state.current_contact,
            gallery: &state.gallery,
            clock: &state.clock,
            backlog_len: state.backlog.len(),
            transcript_digest: &state.transcript_digest,
            current_line: &state.current_line,
            current_label: &state.current_label,
            pending: state.pending,
            menu_stmt: state.menu_stmt,
            menu_available: &state.menu_available,
            screen_targets: &state.screen_targets,
            screen_stmt: state.screen_stmt,
            input_var: &state.input_var,
            input_prompt: &state.input_prompt,
            input_default: &state.input_default,
            executed: state.executed,
            fault: &state.fault,
        }
    }
}

impl GameCore for VnCore {
    fn core_id(&self) -> &str {
        &self.core_id
    }

    fn tick(&self) -> u64 {
        self.state.tick
    }

    fn step(&mut self, commands: &[Command]) -> StepReport {
        self.state.tick += 1;
        let mut verdicts = Vec::with_capacity(commands.len());
        let mut events = Vec::new();
        for command in commands {
            let verdict = match command {
                Command::Advance => self.do_advance(&mut events),
                Command::KeyPress { key: Key::Confirm } => self.do_advance(&mut events),
                Command::PointerTap { target } if target == "vn" => self.do_advance(&mut events),
                Command::Choice { id, option } => {
                    self.do_choice(id, option.as_deref(), &mut events)
                }
                Command::Invoke { verb, args } if verb == "rollback" => {
                    self.do_rollback(args.first().copied().unwrap_or(0))
                }
                Command::Invoke { verb, .. } => Verdict::Ignored {
                    reason: format!("verb '{verb}' is not a VN verb"),
                },
                other => Verdict::Ignored {
                    reason: format!("{other:?} is not VN input"),
                },
            };
            verdicts.push(verdict);
        }
        StepReport {
            tick: self.state.tick,
            verdicts,
            events,
        }
    }

    fn state_hash(&self) -> Hash {
        Hash::sha256(canonical(&HashView::of(&self.state)).as_bytes())
    }

    fn save(&self) -> Result<SaveBlob, Refusal> {
        let doc = SaveDoc {
            format: VN_SAVE_FORMAT.to_string(),
            script_hash: self.script.content_hash.clone(),
            state: self.state.clone(),
        };
        Ok(SaveBlob(canonical(&doc)))
    }

    fn load(&mut self, blob: &SaveBlob) -> Result<(), Refusal> {
        let doc: SaveDoc = serde_json::from_str(blob.as_str()).map_err(|e| {
            refusal(
                RefusalClass::Malformed,
                format!("VN save does not parse: {e}"),
            )
        })?;
        if doc.format != VN_SAVE_FORMAT {
            return Err(refusal(
                RefusalClass::Malformed,
                format!(
                    "VN save format is '{}', this build reads '{VN_SAVE_FORMAT}'",
                    doc.format
                ),
            ));
        }
        if doc.script_hash != self.script.content_hash {
            return Err(refusal(
                RefusalClass::Conflict,
                format!(
                    "save binds script {}, this core runs {} (D-467)",
                    doc.script_hash, self.script.content_hash
                ),
            ));
        }
        self.state = doc.state;
        self.state.char_displays = seed_char_displays(&self.script);
        let mut snap = self.state.clone();
        let backlog_len = snap.backlog.len();
        snap.backlog = Vec::new();
        self.ring = vec![(snap, backlog_len)];
        Ok(())
    }

    fn present(&self) -> PresentationState {
        let detail = match self.state.pending {
            PendingKind::Menu => Some(format!("menu: {} choices", self.state.menu_available.len())),
            PendingKind::Input => Some(format!("input: {}", self.state.input_prompt)),
            PendingKind::Fault => self.state.fault.clone(),
            PendingKind::Ended => Some("ended".to_string()),
            _ => self.state.current_line.as_ref().map(|l| match &l.speaker {
                Some(s) => format!("{s}: {}", l.text),
                None => l.text.clone(),
            }),
        };
        PresentationState {
            tick: self.state.tick,
            headline: self.state.current_label.clone(),
            detail,
            meters: vec![
                MeterView {
                    id: "backlog".to_string(),
                    value: self.state.backlog.len() as i64,
                },
                MeterView {
                    id: "sprites".to_string(),
                    value: self.state.sprites.len() as i64,
                },
                MeterView {
                    id: "executed".to_string(),
                    value: self.state.executed as i64,
                },
            ],
            gauges: vec![GaugeView::ratio(
                "progress",
                self.state.executed as i64,
                self.script.program.len() as i64,
            )],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{CharacterDef, ImageDef, MenuChoice};
    use std::collections::BTreeMap as Map;

    fn tiny_script() -> Script {
        let mut labels = Map::new();
        labels.insert("start".to_string(), 0);
        let program = vec![
            Stmt::Label {
                name: "start".to_string(),
            },
            Stmt::SetVar {
                name: "met".to_string(),
                expr: Expr::Lit(Value::Bool(false)),
            },
            Stmt::Say {
                speaker: None,
                text: "Hello.".to_string(),
                extend: false,
            },
            Stmt::Menu {
                choices: vec![
                    MenuChoice {
                        caption: "Wave".to_string(),
                        condition: None,
                        body: 4,
                    },
                    MenuChoice {
                        caption: "Leave".to_string(),
                        condition: None,
                        body: 6,
                    },
                ],
                after: 7,
            },
            Stmt::Say {
                speaker: Some("aki".to_string()),
                text: "Hi there.".to_string(),
                extend: false,
            },
            Stmt::Jump { target: 7 },
            Stmt::Say {
                speaker: None,
                text: "You leave.".to_string(),
                extend: false,
            },
            Stmt::Label {
                name: "updateend".to_string(),
            },
            Stmt::Return,
        ];
        labels.insert("updateend".to_string(), 7);
        let mut script = Script {
            format: crate::format::SCRIPT_FORMAT.to_string(),
            title: "tiny".to_string(),
            characters: Map::from([(
                "aki".to_string(),
                CharacterDef {
                    display: "Aki".to_string(),
                    nvl: false,
                },
            )]),
            images: Map::<String, ImageDef>::new(),
            defines: Vec::new(),
            defaults: vec![("gold".to_string(), Expr::Lit(Value::Int(3)))],
            program,
            labels,
            screens: Map::new(),
            content_hash: String::new(),
        };
        script.content_hash = script.compute_hash();
        script
    }

    #[test]
    fn tiny_playthrough_save_load_rollback() {
        let script = tiny_script();
        let mut core = VnCore::new(script.clone()).unwrap();
        assert!(matches!(core.pending(), Pending::Say));
        // Advance past the narration.
        let report = core.step(&[Command::Advance]);
        assert_eq!(report.verdicts, vec![Verdict::Applied]);
        match core.pending() {
            Pending::Menu { captions, .. } => assert_eq!(captions.len(), 2),
            other => panic!("expected a menu, got {other:?}"),
        }
        // Save at the menu; load into a fresh core; states agree.
        let blob = core.save().unwrap();
        let mut restored = VnCore::new(script).unwrap();
        restored.load(&blob).unwrap();
        assert_eq!(restored.state_hash(), core.state_hash());
        // Choose "Wave" in the restored core.
        let id = core.current_label().to_string();
        let report = restored.step(&[Command::Choice {
            id,
            option: Some("0".to_string()),
        }]);
        assert_eq!(report.verdicts, vec![Verdict::Applied]);
        assert!(matches!(restored.pending(), Pending::Say));
        assert_eq!(restored.backlog().last().unwrap().text, "Hi there.");
        // Advance to the end.
        restored.step(&[Command::Advance]);
        assert!(matches!(restored.pending(), Pending::Ended));
        // Rollback from the end rewinds one interaction point.
        let report = restored.step(&[Command::Invoke {
            verb: "rollback".to_string(),
            args: vec![1],
        }]);
        assert_eq!(report.verdicts, vec![Verdict::Applied]);
        assert!(matches!(restored.pending(), Pending::Say));
    }

    /// The message-reading loop pattern (proof title,
    /// Chapter_3.rpy:11021): a named menu whose choices are
    /// conditioned on `not "<key>" in <list>`, each body
    /// appends its key and jumps back; when every key is
    /// read, no choice is available and the menu must fall
    /// through to its continuation — NOT step into the first
    /// body (the bodies are laid out between the menu and
    /// the continuation). Regression test for the loop that
    /// spun the first full playthrough.
    #[test]
    fn conditioned_out_menu_falls_through_to_continuation() {
        use crate::expr::BinOp;
        let cond = |key: &str| {
            Some(Expr::Un {
                op: crate::expr::UnOp::Not,
                arg: Box::new(Expr::Bin {
                    op: BinOp::In,
                    lhs: Box::new(Expr::Lit(Value::Str(key.to_string()))),
                    rhs: Box::new(Expr::Name("msgs".to_string())),
                }),
            })
        };
        // Layout: 0 Label(start) · 1 Label(read) · 2 Menu ·
        // 3 append "a" · 4 Say · 5 Jump→1 · 6 append "b" ·
        // 7 Say · 8 Jump→1 · 9 Say "done" · 10 Return.
        let program = vec![
            Stmt::Label {
                name: "start".to_string(),
            },
            Stmt::Label {
                name: "read".to_string(),
            },
            Stmt::Menu {
                choices: vec![
                    MenuChoice {
                        caption: "A".to_string(),
                        condition: cond("a"),
                        body: 3,
                    },
                    MenuChoice {
                        caption: "B".to_string(),
                        condition: cond("b"),
                        body: 6,
                    },
                ],
                after: 9,
            },
            Stmt::ListOp {
                name: "msgs".to_string(),
                append: true,
                expr: Expr::Lit(Value::Str("a".to_string())),
            },
            Stmt::Say {
                speaker: None,
                text: "read a".to_string(),
                extend: false,
            },
            Stmt::Jump { target: 1 },
            Stmt::ListOp {
                name: "msgs".to_string(),
                append: true,
                expr: Expr::Lit(Value::Str("b".to_string())),
            },
            Stmt::Say {
                speaker: None,
                text: "read b".to_string(),
                extend: false,
            },
            Stmt::Jump { target: 1 },
            Stmt::Say {
                speaker: None,
                text: "done".to_string(),
                extend: false,
            },
            Stmt::Return,
        ];
        let mut labels = Map::new();
        labels.insert("start".to_string(), 0);
        labels.insert("read".to_string(), 1);
        let mut script = tiny_script();
        script.program = program;
        script.labels = labels;
        script.defaults = vec![("msgs".to_string(), Expr::Lit(Value::List(Vec::new())))];
        script.content_hash = script.compute_hash();
        let mut core = VnCore::new(script).unwrap();
        // Round-robin the menu; each body once, then the
        // menu empties and falls through to "done".
        let mut guard = 0;
        loop {
            guard += 1;
            assert!(guard < 40, "the read loop did not terminate");
            match core.pending() {
                Pending::Menu { captions, .. } => {
                    let id = core.current_label().to_string();
                    let ordinal = if captions.iter().any(|c| c == "A") && guard % 2 == 1 {
                        captions.iter().position(|c| c == "A").unwrap()
                    } else {
                        0
                    };
                    core.step(&[Command::Choice {
                        id,
                        option: Some(ordinal.to_string()),
                    }]);
                }
                Pending::Say => {
                    core.step(&[Command::Advance]);
                }
                Pending::Ended => break,
                other => panic!("unexpected pending {other:?}"),
            }
        }
        let texts: Vec<&str> = core.backlog().iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, vec!["read a", "read b", "done"]);
    }

    #[test]
    fn foreign_save_refused_without_mutation() {
        let mut script = tiny_script();
        let core = VnCore::new(script.clone()).unwrap();
        let blob = core.save().unwrap();
        script.title = "other".to_string();
        script.content_hash = script.compute_hash();
        let mut other = VnCore::new(script).unwrap();
        let before = other.state_hash();
        assert!(other.load(&blob).is_err());
        assert_eq!(other.state_hash(), before);
    }
}
