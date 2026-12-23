//! The event interpreter.
//!
//! Execution model (DESIGN.md §3.2): an explicit stack of event
//! instances — no host recursion — where each instance is a
//! compiled [`Program`] plus a control stack for its blocks.
//! Commands execute until the instance halts (list end, abort,
//! break, stub, or state error); waits and presentation commands
//! are recorded and passed over, because this leg is the headless
//! conformance driver, not the presentation layer.
//!
//! The tiered contract (DESIGN.md §3.1, adaptation RECORD R6):
//! proven commands execute; everything else is a named stub that
//! logs the code, its arguments, its dictionary entry, and the
//! event context, and halts that event. Sub-forms the corpus
//! could not prove (code 121's two-operand
//! and random forms, code 111's rare operators, …) stub with the
//! specific reason, so coverage reports name exactly what is
//! missing and how much of the corpus it carries.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use lanhua_data::GameData;
use lanhua_data::model::{Command, DbRecord};
use serde::Serialize;

use crate::dict::Dictionary;
use crate::error::RuntimeResult;
use crate::program::{BlockKind, Program, compile};
use crate::state::{PictureState, State};
use crate::text;

/// A raw corpus word as a signed 32-bit value (corpus words are
/// stored unsigned; -1/-2/-3 are the u32 forms 4294967295/4/3).
pub fn s32(v: i64) -> i64 {
    i64::from(v as u32 as i32)
}

/// Whether a raw word is a banked variable address
/// (bank * 100000 + index, banks 10..=99).
pub fn is_address(v: i64) -> bool {
    (1_000_000..=9_999_999).contains(&(v as u32))
}

/// The code-250 operator field (arg3 bits 4..8) applied as
/// `lhs OP rhs` in 32-bit wrapping arithmetic; divide and modulo
/// treat a zero divisor as 1, as the handler does. Operator 0
/// (assign) is handled by the call sites, whose result differs
/// by direction.
fn db_op(lhs: i64, rhs: i64, op: u32) -> i64 {
    let l = lhs as i32;
    let r = rhs as i32;
    let out = match op {
        1 => l.wrapping_add(r),
        2 => l.wrapping_sub(r),
        3 => l.wrapping_mul(r),
        4 => l.wrapping_div(if r == 0 { 1 } else { r }),
        5 => l.wrapping_rem(if r == 0 { 1 } else { r }),
        6 => l.max(r),
        7 => l.min(r),
        _ => r,
    };
    i64::from(out)
}

fn bank_of(addr: i64) -> i64 {
    (addr as u32 / 100_000) as i64
}

fn index_of(addr: i64) -> i64 {
    (addr as u32 % 100_000) as i64
}

/// The view the text resolver reads through: shared state plus
/// the running frame's self variables.
pub trait FrameView {
    /// Read an int by raw `\v[]` number: a banked address reads
    /// its bank (bank 11 reads the frame's self variables);
    /// anything else reads the sparse state key of that number.
    fn read_int(&self, n: i64) -> i64;
    /// Read a `\cself[]` slot as text: the string slot when one
    /// is set, else the int slot in decimal.
    fn read_self(&self, index: i64) -> String;
}

struct View<'a> {
    state: &'a State,
    self_ints: &'a BTreeMap<i64, i64>,
    self_strs: &'a BTreeMap<i64, String>,
}

impl FrameView for View<'_> {
    fn read_int(&self, n: i64) -> i64 {
        if is_address(n) {
            if bank_of(n) == 11 {
                self.self_ints.get(&index_of(n)).copied().unwrap_or(0)
            } else {
                self.state.get_int(n)
            }
        } else {
            self.state.get_int(n)
        }
    }

    fn read_self(&self, index: i64) -> String {
        if let Some(s) = self.self_strs.get(&index) {
            s.clone()
        } else {
            self.self_ints.get(&index).copied().unwrap_or(0).to_string()
        }
    }
}

/// Why an instance stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HaltReason {
    Complete,
    Abort,
    BreakOutsideBlock,
    Stub,
    StateError,
    Structural,
}

impl HaltReason {
    pub fn name(self) -> &'static str {
        match self {
            HaltReason::Complete => "complete",
            HaltReason::Abort => "abort",
            HaltReason::BreakOutsideBlock => "break_outside_block",
            HaltReason::Stub => "stub",
            HaltReason::StateError => "state_error",
            HaltReason::Structural => "structural",
        }
    }
}

/// The outcome of one top-level run (one common event or one map
/// page, including everything it called).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    pub reason: HaltReason,
    pub steps: u64,
}

/// One stub occurrence (samples are capped in [`Coverage`]).
#[derive(Debug, Clone, Serialize)]
pub struct StubEntry {
    pub context: String,
    pub code: i64,
    pub name_en: String,
    pub confidence: String,
    pub corpus_count: u64,
    pub reason: String,
    pub args: Vec<i64>,
    pub strings: Vec<String>,
}

/// One state-error occurrence (samples are capped in [`Coverage`]).
#[derive(Debug, Clone, Serialize)]
pub struct StateErrorEntry {
    pub context: String,
    pub kind: String,
    pub detail: String,
    pub code: Option<i64>,
}

/// Execution coverage: dynamic counts and static instance reach,
/// per code, plus the stub and state-error logs.
#[derive(Debug, Default)]
pub struct Coverage {
    /// Commands stepped, by code (dynamic; loops count per pass).
    pub executed_by_code: BTreeMap<i64, u64>,
    /// Stub hits, by code (dynamic).
    pub stubbed_by_code: BTreeMap<i64, u64>,
    /// Stub hits by (code, reason).
    pub stub_reasons: BTreeMap<(i64, String), u64>,
    /// Distinct command instances executed at least once,
    /// as (list key, command index).
    pub reached_instances: HashSet<(u64, u32)>,
    /// Distinct command instances that stubbed at least once.
    pub stubbed_instances: HashSet<(u64, u32)>,
    /// Route commands applied (id 28 assignments, id 29 waits).
    pub route_applied: BTreeMap<i64, u64>,
    /// Route commands deferred to the presentation leg, by id.
    pub route_deferred: BTreeMap<i64, u64>,
    pub stub_log: Vec<StubEntry>,
    pub state_errors: Vec<StateErrorEntry>,
    pub state_error_total: u64,
    /// State-error counts by kind (the sample log is capped;
    /// this census is not).
    pub state_error_kinds: BTreeMap<String, u64>,
    pub stub_total: u64,
    pub steps_total: u64,
    pub texts_shown: u64,
    pub calls: u64,
    pub choices_taken: u64,
    pub returns_delivered: u64,
}

const LOG_CAP: usize = 100;

#[derive(Debug, Clone)]
struct Ctrl {
    kind: BlockKind,
    opener: usize,
    end: usize,
    seg: Option<usize>,
}

/// One running event instance.
#[derive(Debug)]
pub struct Frame {
    pub list_key: u64,
    pub label: String,
    pub prog: Rc<Program>,
    pub pc: usize,
    ctrl: Vec<Ctrl>,
    pub self_ints: BTreeMap<i64, i64>,
    pub self_strs: BTreeMap<i64, String>,
    ret_index: Option<i64>,
    pub steps: u64,
}

enum Flow {
    Advance,
    Halt(HaltReason),
    Call(Box<Frame>),
}

/// The interpreter. Owns the game data, the mutable state, the
/// program cache, and the coverage counters.
/// One choice (code 102) as presented to the player: the resolved
/// option labels and the index that was taken. Recorded by the
/// interpreter so the presentation layer can render the choice UI
/// from the runtime's own record (leg 3).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ChoiceRecord {
    /// The frame label (event name) the choice occurred in.
    pub context: String,
    /// Resolved option labels, in order.
    pub options: Vec<String>,
    /// Index into `options` that was taken.
    pub chosen: usize,
}

/// The presentation layer choice source: given the resolved
/// option labels, returns the index to take.
pub type ChoiceHook = Box<dyn FnMut(&[String]) -> usize>;

pub struct Machine {
    pub data: Rc<GameData>,
    pub dict: Dictionary,
    pub state: State,
    pub coverage: Coverage,
    programs: HashMap<u64, Rc<Program>>,
    compile_failures: HashMap<u64, Vec<String>>,
    ce_by_name: HashMap<String, usize>,
    /// Per-instance step fuel (loop commands burn it like any
    /// other step, so an infinite loop is a named fuel error,
    /// never a hang).
    pub per_event_steps: u64,
    /// Maximum common-event call depth.
    pub max_call_depth: usize,
    /// Resolved texts of every code-101 (show text) executed, in
    /// order, capped at 4,096 entries. Leg 2 counted these and
    /// discarded the text; the presentation layer (leg 3) renders
    /// from this log. Coverage counts are unaffected.
    pub shown_texts: Vec<String>,
    /// Every choice (code 102) taken, with its resolved options.
    pub choice_log: Vec<ChoiceRecord>,
    /// Optional choice source for the presentation layer: given
    /// the resolved option labels, returns the index to take.
    /// `None` preserves the leg-2 headless policy (first option).
    pub choice_hook: Option<ChoiceHook>,
}

impl Machine {
    /// Build a machine over a decoded bundle. State starts fresh
    /// (banks zeroed, databases at their bundle values).
    pub fn new(data: GameData) -> RuntimeResult<Machine> {
        let dict = Dictionary::from_bundle_json(&data.dict.command)?;
        let mut ce_by_name = HashMap::new();
        for (i, ev) in data.common_events.events.iter().enumerate() {
            ce_by_name.entry(ev.name.clone()).or_insert(i);
        }
        let state = State::new(data.databases.clone());
        Ok(Machine {
            data: Rc::new(data),
            dict,
            state,
            coverage: Coverage::default(),
            programs: HashMap::new(),
            compile_failures: HashMap::new(),
            ce_by_name,
            per_event_steps: 250_000,
            max_call_depth: 48,
            shown_texts: Vec::new(),
            choice_log: Vec::new(),
            choice_hook: None,
        })
    }

    /// The state transition a code-140 transfer performs, exposed
    /// for the shell's debug warp: the corpus's own door path writes
    /// the destination triple (system variables 80/81/82) through
    /// code 250, whose direction the code-250 lane resolved (see
    /// `exec_db250`); the warp remains as a debugging convenience.
    /// It performs exactly the assignments 140 performs — nothing
    /// more.
    pub fn transfer(&mut self, map: i64, x: i64, y: i64) {
        self.state.current_map = Some(map);
        self.state.player_x = x;
        self.state.player_y = y;
    }

    /// Whether a list failed structural compilation (the grammar
    /// residual), with the problems named.
    pub fn compile_failure(&self, list_key: u64) -> Option<&Vec<String>> {
        self.compile_failures.get(&list_key)
    }

    fn program_for(&mut self, list_key: u64, commands: Vec<Command>) -> Option<Rc<Program>> {
        if let Some(p) = self.programs.get(&list_key) {
            return Some(p.clone());
        }
        if self.compile_failures.contains_key(&list_key) {
            return None;
        }
        match compile(commands) {
            Ok(p) => {
                let rc = Rc::new(p);
                self.programs.insert(list_key, rc.clone());
                Some(rc)
            }
            Err(problems) => {
                self.compile_failures.insert(
                    list_key,
                    problems
                        .iter()
                        .map(|p| format!("cmd {}: {}", p.index, p.message))
                        .collect(),
                );
                None
            }
        }
    }

    /// Run one common event (by corpus index) as a top-level
    /// instance.
    pub fn run_common_event(&mut self, index: usize) -> RunOutcome {
        let ev = &self.data.common_events.events[index];
        let label = format!("CE#{} {}", ev.id, ev.name);
        let commands = ev.commands.clone();
        let ret = ret_index_of(ev.tail_extra.1);
        match self.program_for(index as u64, commands) {
            Some(prog) => {
                let frame = Frame {
                    list_key: index as u64,
                    label,
                    prog,
                    pc: 0,
                    ctrl: Vec::new(),
                    self_ints: BTreeMap::new(),
                    self_strs: BTreeMap::new(),
                    ret_index: ret,
                    steps: 0,
                };
                self.run_stack(frame)
            }
            None => RunOutcome {
                reason: HaltReason::Structural,
                steps: 0,
            },
        }
    }

    /// Run one map event page as a top-level instance. Page
    /// activation conditions (the 37-byte block) are *not*
    /// evaluated — the walk is a coverage instrument, and the
    /// record says so.
    pub fn run_map_page(&mut self, map: usize, event: usize, page: usize) -> RunOutcome {
        let m = &self.data.maps[map];
        let ev = &m.events[event];
        let pg = &ev.pages[page];
        let label = format!("Map{:03}/{}/page{}", map, ev.name, page);
        let list_key =
            100_000_000u64 + (map as u64) * 1_000_000 + (event as u64) * 1_000 + page as u64;
        let commands = pg.commands.clone();
        match self.program_for(list_key, commands) {
            Some(prog) => {
                let frame = Frame {
                    list_key,
                    label,
                    prog,
                    pc: 0,
                    ctrl: Vec::new(),
                    self_ints: BTreeMap::new(),
                    self_strs: BTreeMap::new(),
                    ret_index: None,
                    steps: 0,
                };
                self.run_stack(frame)
            }
            None => RunOutcome {
                reason: HaltReason::Structural,
                steps: 0,
            },
        }
    }

    fn run_stack(&mut self, root: Frame) -> RunOutcome {
        let mut stack: Vec<Frame> = vec![root];
        let mut total_steps = 0u64;
        loop {
            if stack.is_empty() {
                return RunOutcome {
                    reason: HaltReason::Complete,
                    steps: total_steps,
                };
            }
            match self.step(&mut stack) {
                Flow::Advance => {
                    total_steps = total_steps.saturating_add(1);
                }
                Flow::Call(frame) => {
                    stack.push(*frame);
                }
                Flow::Halt(reason) => {
                    let done = stack.pop().expect("halt implies a frame");
                    total_steps = total_steps.saturating_add(1);
                    if matches!(
                        reason,
                        HaltReason::Complete | HaltReason::Abort | HaltReason::BreakOutsideBlock
                    ) {
                        if let (Some(idx), Some(caller)) = (done.ret_index, stack.last_mut()) {
                            let value = done.self_ints.get(&idx).copied().unwrap_or(0);
                            caller.self_ints.insert(idx, value);
                            self.coverage.returns_delivered += 1;
                        }
                    }
                    if stack.is_empty() {
                        return RunOutcome {
                            reason,
                            steps: total_steps,
                        };
                    }
                }
            }
        }
    }

    // -- state access through a frame (bank 11 is the frame) ----

    fn read_int_addr(&self, frame: &Frame, addr: i64) -> i64 {
        if bank_of(addr) == 11 {
            frame.self_ints.get(&index_of(addr)).copied().unwrap_or(0)
        } else {
            self.state.get_int(addr)
        }
    }

    fn write_int_addr(&mut self, frame: &mut Frame, addr: i64, value: i64) {
        if bank_of(addr) == 11 {
            frame.self_ints.insert(index_of(addr), value);
        } else {
            self.state.set_int(addr, value);
        }
    }

    fn read_string_addr(&self, frame: &Frame, addr: i64) -> String {
        if bank_of(addr) == 11 {
            frame
                .self_strs
                .get(&index_of(addr))
                .cloned()
                .unwrap_or_default()
        } else {
            self.state.get_string(addr)
        }
    }

    fn write_string_addr(&mut self, frame: &mut Frame, addr: i64, value: String) {
        if bank_of(addr) == 11 {
            frame.self_strs.insert(index_of(addr), value);
        } else {
            self.state.set_string(addr, value);
        }
    }

    /// Resolve an operand word: a banked address reads its cell;
    /// anything else is a literal (signed 32-bit).
    fn read_operand(&self, frame: &Frame, raw: i64) -> i64 {
        if is_address(raw) {
            self.read_int_addr(frame, raw)
        } else {
            s32(raw)
        }
    }

    fn view<'a>(&'a self, frame: &'a Frame) -> View<'a> {
        View {
            state: &self.state,
            self_ints: &frame.self_ints,
            self_strs: &frame.self_strs,
        }
    }

    // -- logging -------------------------------------------------

    fn stub(&mut self, frame: &Frame, cmd: &Command, reason: &str) -> Flow {
        // The step prelude counted this command as executed; a
        // stub is not an execution, so back it out — the report
        // keeps executed and stubbed disjoint.
        if let Some(n) = self.coverage.executed_by_code.get_mut(&cmd.code) {
            *n = n.saturating_sub(1);
        }
        self.coverage.stub_total += 1;
        *self.coverage.stubbed_by_code.entry(cmd.code).or_insert(0) += 1;
        *self
            .coverage
            .stub_reasons
            .entry((cmd.code, reason.to_string()))
            .or_insert(0) += 1;
        self.coverage
            .stubbed_instances
            .insert((frame.list_key, frame.pc as u32));
        if self.coverage.stub_log.len() < LOG_CAP {
            let (name_en, confidence, corpus_count) = match self.dict.code(cmd.code) {
                Some(e) => (e.name_en.clone(), e.confidence.clone(), e.corpus_count),
                None => ("<not in dictionary>".to_string(), String::new(), 0),
            };
            self.coverage.stub_log.push(StubEntry {
                context: frame.label.clone(),
                code: cmd.code,
                name_en,
                confidence,
                corpus_count,
                reason: reason.to_string(),
                args: cmd.args.clone(),
                strings: cmd.strings.clone(),
            });
        }
        Flow::Halt(HaltReason::Stub)
    }

    fn state_error(
        &mut self,
        frame: &Frame,
        kind: &str,
        detail: String,
        code: Option<i64>,
    ) -> Flow {
        self.coverage.state_error_total += 1;
        *self
            .coverage
            .state_error_kinds
            .entry(kind.to_string())
            .or_insert(0) += 1;
        if self.coverage.state_errors.len() < LOG_CAP {
            self.coverage.state_errors.push(StateErrorEntry {
                context: frame.label.clone(),
                kind: kind.to_string(),
                detail,
                code,
            });
        }
        Flow::Halt(HaltReason::StateError)
    }

    // -- block entry ---------------------------------------------

    fn enter_block(&mut self, frame: &mut Frame, cmd: &Command, take_first: bool) -> Flow {
        let pc = frame.pc;
        let Some(&(kind, end)) = frame.prog.blocks.get(&pc) else {
            return self.state_error(
                frame,
                "structural",
                format!("code {} at {pc} has no compiled block", cmd.code),
                Some(cmd.code),
            );
        };
        let segments = frame.prog.segments.get(&pc).cloned().unwrap_or_default();
        if take_first {
            let seg = segments.first().map(|s| s.marker);
            frame.ctrl.push(Ctrl {
                kind,
                opener: pc,
                end,
                seg,
            });
            frame.pc = seg.map(|m| m + 1).unwrap_or(pc + 1);
        } else if let Some(else_seg) = segments.iter().find(|s| s.case.is_none()) {
            frame.ctrl.push(Ctrl {
                kind,
                opener: pc,
                end,
                seg: Some(else_seg.marker),
            });
            frame.pc = else_seg.marker + 1;
        } else {
            frame.pc = end + 1;
        }
        Flow::Advance
    }

    // -- the step -------------------------------------------------

    fn step(&mut self, stack: &mut [Frame]) -> Flow {
        let depth = stack.len();
        let frame = stack.last_mut().expect("step implies a frame");
        if frame.pc >= frame.prog.commands.len() {
            return Flow::Halt(HaltReason::Complete);
        }
        if frame.steps >= self.per_event_steps {
            return self.state_error(
                frame,
                "fuel_exhausted",
                format!(
                    "instance exceeded its step fuel of {}",
                    self.per_event_steps
                ),
                None,
            );
        }
        let cmd = frame.prog.commands[frame.pc].clone();
        frame.steps += 1;
        self.coverage.steps_total += 1;
        self.coverage
            .reached_instances
            .insert((frame.list_key, frame.pc as u32));
        *self.coverage.executed_by_code.entry(cmd.code).or_insert(0) += 1;

        match cmd.code {
            // Blank, annotations, label definitions, choice header:
            // structural no-ops.
            0 | 103 | 106 | 213 | 402 => {
                frame.pc += 1;
                Flow::Advance
            }
            // Jump to label: the label name is a text template
            // (usually a literal); the target is the 213 with the
            // same name, compiled into the label table.
            212 => {
                let view = self.view(frame);
                let template = cmd.strings.first().cloned().unwrap_or_default();
                let name = text::resolve(&template, &self.data, &view);
                match frame.prog.labels.get(&name) {
                    Some(&idx) => {
                        frame.pc = idx;
                        Flow::Advance
                    }
                    None => self.state_error(
                        frame,
                        "label_not_found",
                        format!("no label {name:?} in this list"),
                        Some(212),
                    ),
                }
            }
            // Show text: presentation in the large, but the text
            // is resolved and counted here so the walk exercises
            // the text-code engine over the real corpus.
            101 => {
                let view = self.view(frame);
                let template = cmd.strings.first().cloned().unwrap_or_default();
                let resolved = text::resolve(&template, &self.data, &view);
                self.coverage.texts_shown += 1;
                if self.shown_texts.len() < 4096 {
                    self.shown_texts.push(resolved);
                }
                frame.pc += 1;
                Flow::Advance
            }
            111 => self.exec_branch_int(frame, &cmd),
            112 => self.exec_branch_string(frame, &cmd),
            102 => self.exec_choice(frame, &cmd),
            // Segment markers: a no-op when we entered this segment
            // deliberately; a fall-through exit otherwise.
            401 | 420 | 180 => {
                // A marker only acts on the block it belongs to:
                // 401/420 on a branch/choice (420 also on a
                // switch), 180 on a switch. Any other 180 is the
                // inert numeric label form — a plain no-op.
                let top_matches = match frame.ctrl.last() {
                    Some(ctrl) => match cmd.code {
                        401 => matches!(ctrl.kind, BlockKind::Branch | BlockKind::Choice),
                        420 => matches!(
                            ctrl.kind,
                            BlockKind::Branch | BlockKind::Choice | BlockKind::Switch
                        ),
                        _ => ctrl.kind == BlockKind::Switch,
                    },
                    None => false,
                };
                if !top_matches {
                    if cmd.code == 180 {
                        frame.pc += 1;
                        return Flow::Advance;
                    }
                    return self.state_error(
                        frame,
                        "structural",
                        format!("segment marker {} outside any block", cmd.code),
                        Some(cmd.code),
                    );
                }
                match frame.ctrl.last() {
                    Some(ctrl) if ctrl.seg == Some(frame.pc) => {
                        frame.pc += 1;
                        Flow::Advance
                    }
                    Some(ctrl) => {
                        let end = ctrl.end;
                        frame.ctrl.pop();
                        frame.pc = end + 1;
                        Flow::Advance
                    }
                    None => self.state_error(
                        frame,
                        "structural",
                        "segment marker lost its control entry".to_string(),
                        Some(cmd.code),
                    ),
                }
            }
            499 => match frame.ctrl.last() {
                Some(ctrl) if matches!(ctrl.kind, BlockKind::Branch | BlockKind::Choice) => {
                    frame.ctrl.pop();
                    frame.pc += 1;
                    Flow::Advance
                }
                _ => self.state_error(
                    frame,
                    "structural",
                    "code 499 without an open branch".to_string(),
                    Some(499),
                ),
            },
            498 => match frame.ctrl.last() {
                Some(ctrl) if ctrl.kind == BlockKind::Loop => {
                    let opener = ctrl.opener;
                    frame.pc = opener + 1;
                    Flow::Advance
                }
                Some(ctrl) if ctrl.kind == BlockKind::Switch => {
                    frame.ctrl.pop();
                    frame.pc += 1;
                    Flow::Advance
                }
                _ => self.state_error(
                    frame,
                    "structural",
                    "code 498 without an open loop/switch".to_string(),
                    Some(498),
                ),
            },
            170 => {
                let pc = frame.pc;
                match frame.prog.blocks.get(&pc) {
                    Some(&(_, end)) => {
                        frame.ctrl.push(Ctrl {
                            kind: BlockKind::Loop,
                            opener: pc,
                            end,
                            seg: None,
                        });
                        frame.pc += 1;
                        Flow::Advance
                    }
                    None => self.state_error(
                        frame,
                        "structural",
                        "code 170 has no compiled block".to_string(),
                        Some(170),
                    ),
                }
            }
            179 => self.exec_switch(frame, &cmd),
            // Break lines. The containment census (adaptation
            // RECORD) separates them: 171 has an enclosing loop
            // in 1,034 of 1,446 cases and sits in branch-only
            // stacks in the rest — it breaks the innermost
            // *loop*, falling back to the innermost block when
            // no loop encloses it. 176's innermost construct is
            // a branch in 671/671 cases — it breaks the innermost
            // branch/switch, falling back to the innermost block.
            171 => self.exec_break(frame, true),
            176 => self.exec_break(frame, false),
            172 => Flow::Halt(HaltReason::Abort),
            121 => self.exec_set_var(frame, &cmd),
            122 => self.exec_set_string(frame, &cmd),
            250 | 252 | 255 | 257 => self.exec_db(frame, &cmd),
            300 => self.exec_call(frame, &cmd, depth),
            201 => self.exec_route(frame, &cmd),
            // Waits are frame counts for the presentation layer;
            // headless, they pass.
            202 | 210 | 211 => {
                frame.pc += 1;
                Flow::Advance
            }
            // Input-state read: headless, no input is pressed.
            123 => {
                if cmd.args.len() == 2 && is_address(cmd.args[0]) {
                    let target = cmd.args[0];
                    self.write_int_addr(frame, target, 0);
                    frame.pc += 1;
                    Flow::Advance
                } else {
                    self.stub(
                        frame,
                        &cmd,
                        "123 form unmodelled (argc != 2 or target not an address)",
                    )
                }
            }
            140 => {
                // Two evidenced readings (leg 3 amendment, census in
                // the leg-3 record):
                // * Explicit form: args[4]/args[5] carry x/y
                //   operands (leg 2's reading) — unchanged.
                // * Single-operand form: only args[2] carries an
                //   operand and args[4..] are absent or all zero —
                //   the dominant corpus form (6,065 instances, and
                //   CE#1's argc-4 form, which has no other slot the
                //   coordinates could come from). Map, x and y are
                //   the three consecutive cells starting at
                //   args[2]'s address (the system-variable
                //   80/81/82 triple the door events write).
                let single_operand = is_address(cmd.args[2])
                    && cmd.args[2] + 2 <= 9_999_999
                    && (cmd.args.len() < 6 || (cmd.args[4] == 0 && cmd.args[5] == 0))
                    && (cmd.args.len() < 4 || cmd.args[3] == 0 || cmd.args.len() >= 7);
                if cmd.args.len() >= 7 || (cmd.args.len() >= 3 && single_operand) {
                    let (map_op, x_op, y_op) = if single_operand {
                        (cmd.args[2], cmd.args[2] + 1, cmd.args[2] + 2)
                    } else {
                        (cmd.args[2], cmd.args[4], cmd.args[5])
                    };
                    let map = self.read_operand(frame, map_op);
                    let x = self.read_operand(frame, x_op);
                    let y = self.read_operand(frame, y_op);
                    self.state.current_map = Some(map);
                    self.state.player_x = x;
                    self.state.player_y = y;
                    if cmd.args.len() >= 7 {
                        self.state.facing = s32(cmd.args[6]);
                    }
                    frame.pc += 1;
                    Flow::Advance
                } else {
                    self.stub(frame, &cmd, "140 short form (argc < 7): layout unresolved")
                }
            }
            150 => {
                if cmd.args.len() >= 2 {
                    let num = self.read_operand(frame, cmd.args[1]);
                    self.state.pictures.insert(
                        num,
                        PictureState {
                            last_code: 150,
                            args: cmd.args.clone(),
                            strings: cmd.strings.clone(),
                        },
                    );
                    frame.pc += 1;
                    Flow::Advance
                } else {
                    self.stub(frame, &cmd, "150 without a picture-number operand")
                }
            }
            290 => {
                if !cmd.args.is_empty() {
                    let num = self.read_operand(frame, cmd.args[0]);
                    self.state.pictures.insert(
                        num,
                        PictureState {
                            last_code: 290,
                            args: cmd.args.clone(),
                            strings: cmd.strings.clone(),
                        },
                    );
                    frame.pc += 1;
                    Flow::Advance
                } else {
                    self.stub(frame, &cmd, "290 without operands")
                }
            }
            _ => self.stub(
                frame,
                &cmd,
                "code not implemented in the proven tiers (DESIGN.md tier 3 / family-only)",
            ),
        }
    }

    // -- individual commands --------------------------------------

    /// 171 (loop-first) / 176 (branch-first) break: pop the
    /// control stack down to and including the targeted construct
    /// and resume after its end.
    fn exec_break(&mut self, frame: &mut Frame, loop_first: bool) -> Flow {
        let target = if loop_first {
            frame.ctrl.iter().rposition(|c| c.kind == BlockKind::Loop)
        } else {
            frame.ctrl.iter().rposition(|c| {
                matches!(
                    c.kind,
                    BlockKind::Branch | BlockKind::Choice | BlockKind::Switch
                )
            })
        };
        let pos = match target {
            Some(p) => p,
            None => {
                if frame.ctrl.is_empty() {
                    return Flow::Halt(HaltReason::BreakOutsideBlock);
                }
                frame.ctrl.len() - 1
            }
        };
        let end = frame.ctrl[pos].end;
        frame.ctrl.truncate(pos);
        frame.pc = end + 1;
        Flow::Advance
    }

    fn exec_branch_int(&mut self, frame: &mut Frame, cmd: &Command) -> Flow {
        let head = cmd.args.first().copied().unwrap_or(0) as u32;
        let n = (head % 16) as usize;
        let or_comb = head >= 16;
        if n == 0 || cmd.args.len() != 1 + 3 * n {
            return self.stub(frame, cmd, "111 head/argc mismatch (form unmodelled)");
        }
        let mut acc = !or_comb;
        for t in 0..n {
            let left = self.read_operand(frame, cmd.args[1 + 3 * t]);
            let right = self.read_operand(frame, cmd.args[2 + 3 * t]);
            let op = cmd.args[3 + 3 * t];
            let r = match op {
                0 => left > right,
                1 => left >= right,
                2 => left == right,
                3 => left <= right,
                4 => left < right,
                5 => left != right,
                _ => {
                    return self.stub(
                        frame,
                        cmd,
                        "111 comparison operator outside the proven set {0..5}",
                    );
                }
            };
            if or_comb {
                acc = acc || r;
            } else {
                acc = acc && r;
            }
        }
        self.enter_block(frame, cmd, acc)
    }

    fn exec_branch_string(&mut self, frame: &mut Frame, cmd: &Command) -> Flow {
        // 112 is a multi-way string switch (corpus census: heads
        // 1-4 and 17-20, one 401 segment per case, optional 420
        // else). args[0] = head (low nibble = case count n, the
        // 16 bit is the chain flag 111 also carries); args[1..=n]
        // are the compared addresses (flag bits 28/29 masked
        // off, address unaffected); strings[k] is case k+1's
        // comparison template.
        let head = cmd.args.first().copied().unwrap_or(0) as u32;
        let n = (head & 0xF) as usize;
        if n == 0 || cmd.args.len() != 1 + n {
            return self.stub(frame, cmd, "112 head/argc mismatch (case count unmodelled)");
        }
        let mut matched: Option<i64> = None;
        for k in 0..n {
            let raw = cmd.args[1 + k] as u32;
            let addr = i64::from(raw & 0x00FF_FFFF);
            if !is_address(addr) {
                return self.stub(frame, cmd, "112 operand is not a banked address");
            }
            let left = self.read_string_addr(frame, addr);
            let view = self.view(frame);
            let template = cmd.strings.get(k).cloned().unwrap_or_default();
            let right = text::resolve(&template, &self.data, &view);
            if left == right {
                matched = Some((k + 1) as i64);
                break;
            }
        }
        // Enter the matched case segment, else the 420 segment,
        // else skip the block.
        let pc = frame.pc;
        let Some(&(kind, end)) = frame.prog.blocks.get(&pc) else {
            return self.state_error(
                frame,
                "structural",
                "code 112 has no compiled block".to_string(),
                Some(112),
            );
        };
        let segments = frame.prog.segments.get(&pc).cloned().unwrap_or_default();
        let seg = match matched {
            Some(k) => segments.iter().find(|s| s.case == Some(k)),
            None => segments.iter().find(|s| s.case.is_none()),
        };
        match seg {
            Some(seg) => {
                frame.ctrl.push(Ctrl {
                    kind,
                    opener: pc,
                    end,
                    seg: Some(seg.marker),
                });
                frame.pc = seg.marker + 1;
                Flow::Advance
            }
            None => {
                frame.pc = end + 1;
                Flow::Advance
            }
        }
    }

    fn exec_choice(&mut self, frame: &mut Frame, cmd: &Command) -> Flow {
        let pc = frame.pc;
        let Some(&(_, end)) = frame.prog.blocks.get(&pc) else {
            return self.state_error(
                frame,
                "structural",
                "code 102 has no compiled block".to_string(),
                Some(102),
            );
        };
        let segments = frame.prog.segments.get(&pc).cloned().unwrap_or_default();
        // The option labels are the command's strings, resolved
        // through the text-code engine. The presentation layer's
        // hook, when installed, picks the index; without one the
        // leg-2 headless policy stands (first option, case 1 when
        // present). Either way the choice is recorded in
        // `choice_log` for the UI to render.
        let options: Vec<String> = {
            let view = self.view(frame);
            cmd.strings
                .iter()
                .map(|s| text::resolve(s, &self.data, &view))
                .collect()
        };
        let chosen_idx = match &mut self.choice_hook {
            Some(hook) => hook(&options),
            None => 0,
        };
        let chosen = segments
            .iter()
            .find(|s| s.case == Some(chosen_idx as i64 + 1))
            .or_else(|| segments.first());
        self.coverage.choices_taken += 1;
        self.choice_log.push(ChoiceRecord {
            context: frame.label.clone(),
            options,
            chosen: chosen_idx,
        });
        match chosen {
            Some(seg) => {
                frame.ctrl.push(Ctrl {
                    kind: BlockKind::Choice,
                    opener: pc,
                    end,
                    seg: Some(seg.marker),
                });
                frame.pc = seg.marker + 1;
                Flow::Advance
            }
            None => {
                frame.pc = end + 1;
                Flow::Advance
            }
        }
    }

    fn exec_switch(&mut self, frame: &mut Frame, cmd: &Command) -> Flow {
        if cmd.args.len() != 1 {
            return self.stub(frame, cmd, "179 argc != 1 (form unmodelled)");
        }
        let pc = frame.pc;
        let Some(&(_, end)) = frame.prog.blocks.get(&pc) else {
            return self.state_error(
                frame,
                "structural",
                "code 179 has no compiled block".to_string(),
                Some(179),
            );
        };
        let disc = self.read_operand(frame, cmd.args[0]);
        let segments = frame.prog.segments.get(&pc).cloned().unwrap_or_default();
        let hit = segments
            .iter()
            .find(|s| match s.case {
                Some(raw) => self.read_operand(frame, raw) == disc,
                None => false,
            })
            .or_else(|| segments.iter().find(|s| s.case.is_none()));
        match hit {
            Some(seg) => {
                frame.ctrl.push(Ctrl {
                    kind: BlockKind::Switch,
                    opener: pc,
                    end,
                    seg: Some(seg.marker),
                });
                // Consecutive case markers share the segment
                // (fallthrough grouping): step past the group.
                let mut next = seg.marker + 1;
                while next < frame.prog.commands.len()
                    && matches!(frame.prog.commands[next].code, 180 | 420)
                    && frame
                        .prog
                        .segments
                        .get(&pc)
                        .is_some_and(|segs| segs.iter().any(|s| s.marker == next))
                {
                    next += 1;
                }
                frame.pc = next;
                Flow::Advance
            }
            None => {
                frame.pc = end + 1;
                Flow::Advance
            }
        }
    }

    fn exec_set_var(&mut self, frame: &mut Frame, cmd: &Command) -> Flow {
        if cmd.args.len() < 4 {
            return self.stub(frame, cmd, "121 argc < 4 (form unmodelled)");
        }
        let op_word = cmd.args[3] as u32;
        let a_field = (op_word >> 8) & 0xF;
        let b_field = (op_word >> 12) & 0xF;
        let low = op_word & 0xFF;
        let random_form = op_word & 0x1_0000 != 0;
        let unmodelled_bits = op_word & !0x1_FFFF != 0;
        if random_form {
            return self.stub(
                frame,
                cmd,
                "121 random form (op bit 16, 5-arg): semantics unresolved",
            );
        }
        if unmodelled_bits || low != 0 {
            return self.stub(
                frame,
                cmd,
                "121 op word carries unmodelled modifier bits (low byte / high bits)",
            );
        }
        if b_field != 0 {
            return self.stub(
                frame,
                cmd,
                "121 two-operand form (op bits 12-15): operator unresolved",
            );
        }
        if a_field > 5 {
            return self.stub(
                frame,
                cmd,
                "121 operator field outside the proven set {assign,add,sub,mul,div,mod}",
            );
        }
        if cmd.args.len() != 4 {
            return self.stub(frame, cmd, "121 argc != 4 without the random flag");
        }
        let target = cmd.args[0];
        if !is_address(target) {
            return self.state_error(
                frame,
                "bad_target",
                format!("121 target {} is not a banked address", target),
                Some(121),
            );
        }
        let operand = self.read_operand(frame, cmd.args[1]);
        let cur = self.read_int_addr(frame, target);
        let (cur32, op32) = (cur as i32, operand as i32);
        let result = match a_field {
            0 => op32,
            1 => cur32.wrapping_add(op32),
            2 => cur32.wrapping_sub(op32),
            3 => cur32.wrapping_mul(op32),
            4 => {
                if op32 == 0 {
                    return self.state_error(
                        frame,
                        "division_by_zero",
                        "121 division with a zero operand".to_string(),
                        Some(121),
                    );
                }
                cur32.wrapping_div(op32)
            }
            _ => {
                if op32 == 0 {
                    return self.state_error(
                        frame,
                        "division_by_zero",
                        "121 remainder with a zero operand".to_string(),
                        Some(121),
                    );
                }
                cur32.wrapping_rem(op32)
            }
        };
        self.write_int_addr(frame, target, i64::from(result));
        frame.pc += 1;
        Flow::Advance
    }

    fn exec_set_string(&mut self, frame: &mut Frame, cmd: &Command) -> Flow {
        if cmd.args.len() < 2 || cmd.args.len() > 3 {
            return self.stub(frame, cmd, "122 argc outside {2, 3} (form unmodelled)");
        }
        let mode = cmd.args[1] as u32;
        let copy_form = mode & 0x1 != 0;
        let append = mode & 0x100 != 0;
        if mode & !0x101 != 0 {
            return self.stub(frame, cmd, "122 mode carries unmodelled bits");
        }
        let target = cmd.args[0];
        if !is_address(target) {
            return self.stub(frame, cmd, "122 target is not a banked address");
        }
        let literal = cmd.strings.first().cloned();
        if let Some(s) = &literal {
            if is_engine_token(s) {
                return self.stub(
                    frame,
                    cmd,
                    "122 engine function token (<<...>>): host function unresolved",
                );
            }
        }
        let src = if cmd.args.len() == 3 { cmd.args[2] } else { 0 };
        let value = if copy_form
            || (src != 0 && is_address(src) && literal.as_deref().unwrap_or("").is_empty())
        {
            if !is_address(src) {
                return self.stub(frame, cmd, "122 copy form without an address source");
            }
            self.read_string_addr(frame, src)
        } else if let Some(s) = literal {
            s
        } else {
            return self.stub(frame, cmd, "122 has neither a literal nor a source");
        };
        let value = if append {
            let mut existing = self.read_string_addr(frame, target);
            existing.push_str(&value);
            existing
        } else {
            value
        };
        self.write_string_addr(frame, target, value);
        frame.pc += 1;
        Flow::Advance
    }

    fn exec_db(&mut self, frame: &mut Frame, cmd: &Command) -> Flow {
        match cmd.code {
            250 => self.exec_db250(frame, cmd),
            252 => self.exec_db252(frame, cmd),
            _ => self.stub(
                frame,
                cmd,
                "250-family variant (255/257): family layout only, semantics unresolved",
            ),
        }
    }

    /// Code 250 — database cell transfer. Direction and the arg3
    /// packing are resolved by the code-250 lane from the
    /// GamePro.exe handler FUN_00a2b9d0 (record:
    /// hatch `~/workspace/lanhua-code250-20261222/RECORD.md`):
    /// arg3 bits 4..8 are the operator (0 assign, 1 add,
    /// 2 subtract, 3 multiply, 4 divide, 5 modulo, 6 max, 7 min;
    /// a zero divisor acts as 1), bits 8..12 the database kind
    /// (0 CDataBase, 1 SysDatabase, 2 DataBase), bits 12..16 the
    /// direction phase — 0 writes the value operand into the cell
    /// (`cell = cell OP value`), 1 reads the cell into the value
    /// operand's address (`variable = variable OP cell`) — and
    /// bits 16..19 flag the by-name selector forms behind the -3
    /// sentinels in arg1/arg2. Int cells move through the int
    /// variable banks, string cells through the string-variable
    /// space; operator 1 on a string read appends the cell text.
    fn exec_db250(&mut self, frame: &mut Frame, cmd: &Command) -> Flow {
        if cmd.args.len() != 5 {
            return self.stub(frame, cmd, "250 argc != 5 (form unmodelled)");
        }
        if cmd.strings.len() < 4 {
            return self.stub(frame, cmd, "250 without its editor name strings");
        }
        let arg3 = cmd.args[3] as u32;
        let op = (arg3 >> 4) & 0xF;
        if op > 7 {
            return self.stub(frame, cmd, "250 operator nibble out of proven range");
        }
        let phase = (arg3 >> 12) & 0xF;
        if phase > 1 {
            return self.stub(frame, cmd, "250 direction phase out of proven range");
        }
        let kind_db = match (arg3 >> 8) & 0xF {
            0 => 1, // CDataBase
            1 => 2, // SysDatabase
            2 => 0, // DataBase
            _ => return self.stub(frame, cmd, "250 DB kind out of proven range"),
        };
        let Some((db_i, type_i, record_i, ordinal, is_string, record_exists)) =
            self.resolve_cell(frame, cmd, kind_db)
        else {
            return self.stub(
                frame,
                cmd,
                "250 cell does not resolve against the project tables",
            );
        };
        if phase == 0 {
            // Write: cell = cell OP value(arg4).
            if is_string {
                if op != 0 {
                    return self.stub(frame, cmd, "250 string-cell operator form unresolved");
                }
                if !is_address(cmd.args[4]) {
                    return self.stub(
                        frame,
                        cmd,
                        "250 string-cell write has no literal string source",
                    );
                }
                let value = self.read_string_addr(frame, cmd.args[4]);
                self.grow_db_records(db_i, type_i, record_i);
                self.state.databases[db_i].types[type_i].records[record_i].strings[ordinal] = value;
            } else {
                let value = self.read_operand(frame, cmd.args[4]);
                self.grow_db_records(db_i, type_i, record_i);
                let record = &mut self.state.databases[db_i].types[type_i].records[record_i];
                let cur = record.ints[ordinal];
                record.ints[ordinal] = if op == 0 {
                    value
                } else {
                    db_op(cur, value, op)
                };
            }
        } else {
            // Read: variable(arg4) = variable(arg4) OP cell.
            if !record_exists {
                return self.stub(frame, cmd, "250 read of a record that does not exist");
            }
            if !is_address(cmd.args[4]) {
                return self.stub(frame, cmd, "250 read into a non-address operand");
            }
            let target = cmd.args[4];
            if is_string {
                let cell = self.state.databases[db_i].types[type_i].records[record_i].strings
                    [ordinal]
                    .clone();
                match op {
                    0 => self.write_string_addr(frame, target, cell),
                    1 => {
                        let mut existing = self.read_string_addr(frame, target);
                        existing.push_str(&cell);
                        self.write_string_addr(frame, target, existing);
                    }
                    _ => {
                        return self.stub(frame, cmd, "250 string-cell operator form unresolved");
                    }
                }
            } else {
                let cell = self.state.databases[db_i].types[type_i].records[record_i].ints[ordinal];
                let new = if op == 0 {
                    cell
                } else {
                    db_op(self.read_int_addr(frame, target), cell, op)
                };
                self.write_int_addr(frame, target, new);
            }
        }
        frame.pc += 1;
        Flow::Advance
    }

    /// Code 252 — variable-database record operation (handler
    /// FUN_00a31bf0). Bits 12..16 of arg3 select the operation and
    /// the kind nibble must be 0. Only the phase-2 form is both
    /// corpus-attested (16 instances) and handler-proven: set one
    /// int cell of the CDataBase, growing the record vector with
    /// type-default records when the record index is past the end
    /// (FUN_00947e40). Phase 3's reading stays split between a
    /// record-range operation and a named-field set, and phases
    /// 0/1 (append/insert records) have no corpus instances and an
    /// unverified count operand — all three stay named stubs.
    fn exec_db252(&mut self, frame: &mut Frame, cmd: &Command) -> Flow {
        if cmd.args.len() != 5 {
            return self.stub(frame, cmd, "252 argc != 5 (form unmodelled)");
        }
        if cmd.strings.len() < 4 {
            return self.stub(frame, cmd, "252 without its editor name strings");
        }
        let arg3 = cmd.args[3] as u32;
        if (arg3 >> 8) & 0xF != 0 {
            return self.stub(
                frame,
                cmd,
                "252 DB kind nonzero (handler admits kind 0 only)",
            );
        }
        match (arg3 >> 12) & 0xF {
            2 => {}
            3 => {
                return self.stub(
                    frame,
                    cmd,
                    "252 phase-3 form unresolved (record-range op vs named-field set)",
                );
            }
            0 | 1 => {
                return self.stub(
                    frame,
                    cmd,
                    "252 record append/insert form unverified (no corpus instances)",
                );
            }
            _ => return self.stub(frame, cmd, "252 phase nibble out of proven range"),
        }
        let Some((db_i, type_i, record_i, ordinal, is_string, _)) =
            self.resolve_cell(frame, cmd, 1)
        else {
            return self.stub(
                frame,
                cmd,
                "252 cell does not resolve against the project tables",
            );
        };
        if is_string {
            return self.stub(frame, cmd, "252 string-cell form unresolved");
        }
        let value = self.read_operand(frame, cmd.args[4]);
        self.grow_db_records(db_i, type_i, record_i);
        self.state.databases[db_i].types[type_i].records[record_i].ints[ordinal] = value;
        frame.pc += 1;
        Flow::Advance
    }

    /// Grow a database type's record vector to include
    /// `record_i`, filling appended records with the project
    /// type's per-field defaults — the engine's record-ensure
    /// behaviour (FUN_00947e40 appends default-valued records).
    fn grow_db_records(&mut self, db_i: usize, type_i: usize, record_i: usize) {
        if self.state.databases[db_i].types[type_i].records.len() > record_i {
            return;
        }
        let mut ints: Vec<i64> = Vec::new();
        let mut n_strings = 0usize;
        for (f, info) in self.state.databases[db_i].types[type_i]
            .field_info
            .iter()
            .enumerate()
        {
            if (1000..2000).contains(info) {
                let ord = (info - 1000) as usize;
                if ints.len() <= ord {
                    ints.resize(ord + 1, 0);
                }
                ints[ord] = self
                    .data
                    .projects
                    .get(db_i)
                    .and_then(|p| p.types.get(type_i))
                    .and_then(|t| t.defaults.get(f))
                    .map(|d| s32(*d))
                    .unwrap_or(0);
            } else if (2000..3000).contains(info) {
                n_strings = n_strings.max((info - 2000) as usize + 1);
            }
        }
        let dtype = &mut self.state.databases[db_i].types[type_i];
        while dtype.records.len() <= record_i {
            dtype.records.push(DbRecord {
                ints: ints.clone(),
                strings: vec![String::new(); n_strings],
            });
        }
    }

    /// Resolve a 250-family command's cell against the project
    /// tables: (database, type, record, storage ordinal,
    /// is-string, record-exists). The database is the kind
    /// nibble's (`preferred_db`, a `DB_ORDER` index); when the
    /// type at arg0 in that database does not carry the editor's
    /// stored type name, fall back to a name search across all
    /// databases, preferring the candidate whose type id equals
    /// arg0. Selectors resolve as the handler resolves them:
    /// literal, banked address, or the -3 sentinel — the record
    /// by its stored data name, the field by its stored field
    /// name when one is stored, else the field index packed in
    /// arg3's low byte.
    fn resolve_cell(
        &self,
        frame: &Frame,
        cmd: &Command,
        preferred_db: usize,
    ) -> Option<(usize, usize, usize, usize, bool, bool)> {
        let type_name = cmd.strings.get(1).map(String::as_str).unwrap_or("");
        let type_raw = cmd.args[0];
        let type_id = if is_address(type_raw) {
            self.read_int_addr(frame, type_raw)
        } else {
            s32(type_raw)
        };
        let in_kind = if type_id >= 0 {
            match self.data.projects.get(preferred_db) {
                Some(project) => match project.types.get(type_id as usize) {
                    Some(t) if type_name.is_empty() || t.name == type_name => {
                        Some((preferred_db, type_id as usize))
                    }
                    _ => None,
                },
                None => None,
            }
        } else {
            None
        };
        let (db_i, type_i) = match in_kind {
            Some(pair) => pair,
            None => {
                if type_name.is_empty() {
                    return None;
                }
                let mut candidates: Vec<(usize, usize)> = Vec::new();
                for (db_i, project) in self.data.projects.iter().enumerate() {
                    for (type_i, t) in project.types.iter().enumerate() {
                        if t.name == type_name {
                            candidates.push((db_i, type_i));
                        }
                    }
                }
                match candidates.len() {
                    0 => return None,
                    1 => candidates[0],
                    _ => candidates
                        .iter()
                        .copied()
                        .find(|&(_, t)| t as i64 == type_id)?,
                }
            }
        };
        let dtype = self.state.databases.get(db_i)?.types.get(type_i)?;
        let project_type = self.data.projects.get(db_i)?.types.get(type_i)?;
        // Record selector: literal, address, or -3 = by stored name.
        let rec_raw = cmd.args[1];
        let record_i = if s32(rec_raw) == -3 {
            let name = cmd.strings.get(2)?;
            project_type
                .data_names
                .iter()
                .position(|n| n.as_str() == name.as_str())? as i64
        } else if is_address(rec_raw) {
            self.read_int_addr(frame, rec_raw)
        } else {
            s32(rec_raw)
        };
        if record_i < 0 {
            return None;
        }
        let record_i = record_i as usize;
        let record_exists = record_i < dtype.records.len();
        // Field selector: literal, address, or -3 = by stored name
        // when one is stored, else arg3's low byte.
        let fld_raw = cmd.args[2];
        let field_i = if s32(fld_raw) == -3 {
            let name = cmd.strings.get(3).map(String::as_str).unwrap_or("");
            if !name.is_empty() {
                project_type
                    .field_names
                    .iter()
                    .position(|n| n.as_str() == name)? as i64
            } else {
                cmd.args[3] & 0xFF
            }
        } else if is_address(fld_raw) {
            self.read_int_addr(frame, fld_raw)
        } else {
            s32(fld_raw)
        };
        if field_i < 0 || field_i as usize >= dtype.field_info.len() {
            return None;
        }
        let info = dtype.field_info[field_i as usize];
        if (1000..2000).contains(&info) {
            let ordinal = (info - 1000) as usize;
            if record_exists && ordinal >= dtype.records[record_i].ints.len() {
                return None;
            }
            Some((db_i, type_i, record_i, ordinal, false, record_exists))
        } else if (2000..3000).contains(&info) {
            let ordinal = (info - 2000) as usize;
            if record_exists && ordinal >= dtype.records[record_i].strings.len() {
                return None;
            }
            Some((db_i, type_i, record_i, ordinal, true, record_exists))
        } else {
            None
        }
    }

    fn exec_call(&mut self, frame: &mut Frame, cmd: &Command, depth: usize) -> Flow {
        let Some(name) = cmd.strings.first().cloned() else {
            return self.stub(frame, cmd, "300 without a callee name");
        };
        let Some(&ce_index) = self.ce_by_name.get(&name) else {
            return self.state_error(
                frame,
                "unknown_common_event",
                format!("call to unknown common event {name:?}"),
                Some(300),
            );
        };
        if depth >= self.max_call_depth {
            return self.state_error(
                frame,
                "call_depth",
                format!("call depth cap {} reached", self.max_call_depth),
                Some(300),
            );
        }
        let ev = &self.data.common_events.events[ce_index];
        let label = format!("CE#{} {}", ev.id, ev.name);
        let commands = ev.commands.clone();
        let ret = ret_index_of(ev.tail_extra.1);
        let Some(prog) = self.program_for(ce_index as u64, commands) else {
            return self.state_error(
                frame,
                "structural",
                format!("callee {name:?} failed structural compilation"),
                Some(300),
            );
        };
        // Bind call arguments into the callee's self variables
        // (bank 11, indices 0..): literals pass as values, banked
        // addresses dereference, and a 0x1000000-flagged word
        // dereferences the address it wraps.
        let mut callee = Frame {
            list_key: ce_index as u64,
            label,
            prog,
            pc: 0,
            ctrl: Vec::new(),
            self_ints: BTreeMap::new(),
            self_strs: BTreeMap::new(),
            ret_index: ret,
            steps: 0,
        };
        for (i, raw) in cmd.args.iter().skip(1).enumerate() {
            let value = self.read_call_arg(frame, *raw);
            callee.self_ints.insert(i as i64, value);
        }
        self.coverage.calls += 1;
        frame.pc += 1;
        Flow::Call(Box::new(callee))
    }

    fn read_call_arg(&self, frame: &Frame, raw: i64) -> i64 {
        let u = raw as u32;
        if u & 0x100_0000 != 0 && u < 0x1000_0000 {
            let inner = (u & !0x100_0000) as i64;
            if is_address(inner) {
                self.read_int_addr(frame, inner)
            } else {
                inner as i32 as i64
            }
        } else {
            self.read_operand(frame, raw)
        }
    }

    fn exec_route(&mut self, frame: &mut Frame, cmd: &Command) -> Flow {
        if let Some(route) = &cmd.route {
            for rc in &route.commands {
                match rc.id {
                    // In-route variable assignment [address, value].
                    28 if rc.args.len() == 2 => {
                        if is_address(rc.args[0]) {
                            let value = self.read_operand(frame, rc.args[1]);
                            let target = rc.args[0];
                            self.write_int_addr(frame, target, value);
                        }
                        *self.coverage.route_applied.entry(28).or_insert(0) += 1;
                    }
                    // In-route wait: a frame count for the
                    // presentation layer; headless, it passes.
                    29 => {
                        *self.coverage.route_applied.entry(29).or_insert(0) += 1;
                    }
                    id => {
                        *self.coverage.route_deferred.entry(id).or_insert(0) += 1;
                    }
                }
            }
        }
        frame.pc += 1;
        Flow::Advance
    }
}

/// The tail_extra return declaration: the raw corpus form stores
/// "no return" as u32 -1 (4294967295); a plausible self index is
/// anything below 100000.
fn ret_index_of(raw: i64) -> Option<i64> {
    if (0..100_000).contains(&raw) {
        Some(raw)
    } else {
        None
    }
}

/// Whether a string is exactly an engine-function token
/// (`<<NAME>>`) — code 122's host-function form.
fn is_engine_token(s: &str) -> bool {
    let inner = s.strip_prefix("<<").and_then(|t| t.strip_suffix(">>"));
    match inner {
        Some(t) => {
            !t.is_empty()
                && t.chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        }
        None => false,
    }
}
