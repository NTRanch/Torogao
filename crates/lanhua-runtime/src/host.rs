//! The hosted-core adapter: lanhua's interpreter behind
//! torogao-runtime's [`GameCore`] contract (G-T1 — the hosted
//! runtime's first in-tree adoption by a title core).
//!
//! The interpreter ([`crate::interp`]) is the title-specific
//! core; everything the runtime owns — session discipline, the
//! op log, the hash chain, the save envelope, replay — wraps it
//! through this adapter instead of being re-derived per title.
//! The adapter is deliberately thin:
//!
//! - one `step` is one tick; the tick counter lives here (the
//!   interpreter has no tick of its own) and is stamped into the
//!   save blob, so the runtime envelope's tick binding verifies;
//! - the title's verbs ride the vocabulary's open hatch,
//!   [`Command::Invoke`]: `run_common_event [index]`,
//!   `run_map_page [map, event, page]`, `transfer [map, x, y]`.
//!   [`Command::Event`] with a numeric id is the same run as
//!   `run_common_event`. [`Command::Choice`] queues the option
//!   index the interpreter's choice hook takes at the next
//!   code-102 choice (clamped to the offered options; with no
//!   queued choice the hook keeps the interpreter's headless
//!   policy, first option). A queued choice stays queued until
//!   a choice consumes it — the shell answers the next choice
//!   the game asks, whenever it asks;
//! - `run_map_page` takes an optional fourth argument, the
//!   ambient flag: absent or 0 the run is a player invocation
//!   (the door-transfer convention arms, as above); nonzero the
//!   run is ambient — the flavour the shell's map-entry runs
//!   (autorun / parallel pages, the start setup) carry, whose
//!   door calls stay inert unless the player stands on the
//!   calling event's tile. The interpreter's gate distinguishes
//!   exactly these two cases (player vs ambient), so two
//!   flavours suffice;
//! - two further verbs belong to the shell, not the game:
//!   `place [map, x, y, facing]` applies a player placement the
//!   shell computed (movement and new-game placement are
//!   presentation-layer acts — passability and page selection
//!   live in `lanhua_present` — so the shell owns them and the
//!   core records them as steps), and `warp [map, x, y]` is the
//!   shell's debug warp: the door-variable triple written as a
//!   door page would write it, then the transfer itself;
//! - vocabulary the interpreter does not consume (pointer, pad,
//!   lifecycle) is [`Verdict::Ignored`], per the contract: a
//!   hosted shell may send it, it has no sim effect;
//! - the save blob is the title's own LHSV bytes, hex-encoded
//!   under a header (`lanhua-host-save/1`, `tick=<n>`): the blob
//!   is opaque text to the runtime, and the LHSV checksum
//!   remains the blob's own integrity binding. `load` parses and
//!   verifies everything before mutating, so a failed load
//!   leaves the core untouched;
//! - `state_hash` is the title's canonical hash (SHA-256 over
//!   [`State`]'s canonical payload — the same string lanhua's
//!   own gates compare), so adopting the runtime does not fork
//!   the title's identity.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use lanhua_data::GameData;
use torogao_runtime::{
    Command, GameCore, Hash, MeterView, PresentationState, Refusal, RefusalClass, SaveBlob,
    StepReport, Verdict,
};

use crate::error::RuntimeResult;
use crate::interp::{Invocation, Machine};
use crate::state::State;

/// The blob's header line: the adapter's own save format stamp.
/// A future format is a deliberate, gated act, like the LHSV
/// version it wraps.
const SAVE_HEADER: &str = "lanhua-host-save/1";

/// Wraps LHSV save bytes in the adapter's blob form (header,
/// tick line, hex payload). The shell unwraps blobs back to the
/// title's on-disk LHSV form through [`decode_save_blob`]; the
/// blob format itself is owned here, on both sides.
#[must_use]
pub fn encode_save_blob(tick: u64, lhs_bytes: &[u8]) -> String {
    format!("{SAVE_HEADER}\ntick={tick}\n{}", hex_encode(lhs_bytes))
}

/// The inverse of [`encode_save_blob`]: the stamped tick and
/// the LHSV bytes, or `None` when the blob is not a well-formed
/// adapter blob.
#[must_use]
pub fn decode_save_blob(blob: &SaveBlob) -> Option<(u64, Vec<u8>)> {
    let mut lines = blob.as_str().lines();
    if lines.next() != Some(SAVE_HEADER) {
        return None;
    }
    let tick = lines
        .next()
        .and_then(|line| line.strip_prefix("tick="))
        .and_then(|text| text.parse::<u64>().ok())?;
    let hex_text: String = lines.collect();
    let bytes = hex_decode(&hex_text)?;
    Some((tick, bytes))
}

/// Lanhua's game core, hosted on torogao-runtime.
pub struct LanhuaCore {
    machine: Machine,
    tick: u64,
    queued_choice: Rc<RefCell<Option<usize>>>,
}

impl LanhuaCore {
    /// Builds the core over a decoded bundle: a fresh
    /// interpreter with its choice hook wired to the queued
    /// choice.
    ///
    /// # Errors
    ///
    /// Returns the interpreter's error when the bundle's
    /// command dictionary does not decode.
    pub fn new(data: GameData) -> RuntimeResult<Self> {
        let machine = Machine::new(data)?;
        let queued_choice: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let queue = Rc::clone(&queued_choice);
        Ok(Self::assemble(
            machine,
            queued_choice,
            move |options| match queue.borrow_mut().take() {
                Some(index) => index.min(options.len().saturating_sub(1)),
                None => 0,
            },
        ))
    }

    /// Builds the core with the presentation layer's own answer
    /// queue as the choice source: the interpreter's choice hook
    /// pops the queue's front (the headless policy, first
    /// option, when it is empty) — the exact hook the playable
    /// shell installed on its hand-driven machine, shared by
    /// handle so the shell's `choose` answers keep their
    /// semantics verbatim. A [`Command::Choice`] queued choice
    /// is taken only when the shared queue is empty.
    ///
    /// # Errors
    ///
    /// Returns the interpreter's error when the bundle's
    /// command dictionary does not decode.
    pub fn with_answer_queue(
        data: GameData,
        answers: Rc<RefCell<VecDeque<usize>>>,
    ) -> RuntimeResult<Self> {
        let machine = Machine::new(data)?;
        let queued_choice: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let cell = Rc::clone(&queued_choice);
        Ok(Self::assemble(machine, queued_choice, move |options| {
            if let Some(index) = answers.borrow_mut().pop_front() {
                return index;
            }
            match cell.borrow_mut().take() {
                Some(index) => index.min(options.len().saturating_sub(1)),
                None => 0,
            }
        }))
    }

    fn assemble(
        mut machine: Machine,
        queued_choice: Rc<RefCell<Option<usize>>>,
        hook: impl FnMut(&[String]) -> usize + 'static,
    ) -> Self {
        machine.choice_hook = Some(Box::new(hook));
        Self {
            machine,
            tick: 0,
            queued_choice,
        }
    }

    /// The wrapped interpreter, read-only: hosts inspect state
    /// through the core; they do not run events outside `step`.
    #[must_use]
    pub fn machine(&self) -> &Machine {
        &self.machine
    }

    fn run_common_event(&mut self, index: usize, events: &mut Vec<String>) -> Verdict {
        let count = self.machine.data.common_events.events.len();
        if index >= count {
            return Verdict::Refused {
                reason: format!("common event {index} does not exist ({count} events)"),
            };
        }
        let outcome = self.machine.run_common_event(index);
        events.push(format!(
            "run_common_event {index} -> {} ({} steps)",
            outcome.reason.name(),
            outcome.steps
        ));
        Verdict::Applied
    }

    fn run_map_page(
        &mut self,
        map: usize,
        event: usize,
        page: usize,
        invocation: Invocation,
        events: &mut Vec<String>,
    ) -> Verdict {
        let pages = self
            .machine
            .data
            .maps
            .get(map)
            .and_then(|m| m.events.get(event))
            .map(|ev| ev.pages.len());
        match pages {
            None => Verdict::Refused {
                reason: format!("map {map} event {event} does not exist"),
            },
            Some(count) if page >= count => Verdict::Refused {
                reason: format!(
                    "map {map} event {event} page {page} does not exist ({count} pages)"
                ),
            },
            Some(_) => {
                // A hosted page run carries the invocation its
                // host names: player by default (the door-transfer
                // convention arms, as it does for the shell's
                // action/touch runs), ambient for the shell's
                // map-entry runs when the verb's fourth argument
                // says so.
                self.machine.invocation = invocation;
                let outcome = self.machine.run_map_page(map, event, page);
                events.push(format!(
                    "run_map_page {map}/{event}/{page} -> {} ({} steps)",
                    outcome.reason.name(),
                    outcome.steps
                ));
                Verdict::Applied
            }
        }
    }

    fn invoke(&mut self, verb: &str, args: &[i64], events: &mut Vec<String>) -> Verdict {
        fn arity(verb: &str, args: &[i64], want: usize) -> Option<Verdict> {
            (args.len() != want).then(|| Verdict::Refused {
                reason: format!("verb '{verb}' takes {want} arguments, got {}", args.len()),
            })
        }
        fn index(value: i64, what: &str) -> Result<usize, Verdict> {
            usize::try_from(value).map_err(|_| Verdict::Refused {
                reason: format!("{what} {value} is negative"),
            })
        }
        match verb {
            "run_common_event" => {
                if let Some(refusal) = arity(verb, args, 1) {
                    return refusal;
                }
                match index(args[0], "common event index") {
                    Ok(i) => self.run_common_event(i, events),
                    Err(verdict) => verdict,
                }
            }
            "run_map_page" => {
                if args.len() != 3 && args.len() != 4 {
                    return Verdict::Refused {
                        reason: format!("verb '{verb}' takes 3 or 4 arguments, got {}", args.len()),
                    };
                }
                let ambient = args.get(3).copied().unwrap_or(0) != 0;
                let converted = (
                    index(args[0], "map index"),
                    index(args[1], "event index"),
                    index(args[2], "page index"),
                );
                match converted {
                    (Ok(map), Ok(event), Ok(page)) => self.run_map_page(
                        map,
                        event,
                        page,
                        if ambient {
                            Invocation::Ambient
                        } else {
                            Invocation::PlayerAction
                        },
                        events,
                    ),
                    (Err(verdict), _, _) | (_, Err(verdict), _) | (_, _, Err(verdict)) => verdict,
                }
            }
            "transfer" => {
                if let Some(refusal) = arity(verb, args, 3) {
                    return refusal;
                }
                self.machine.transfer(args[0], args[1], args[2]);
                events.push(format!(
                    "transfer -> map {} ({}, {})",
                    args[0], args[1], args[2]
                ));
                Verdict::Applied
            }
            "place" => {
                if let Some(refusal) = arity(verb, args, 4) {
                    return refusal;
                }
                let (map, x, y, facing) = (args[0], args[1], args[2], args[3]);
                self.machine.state.current_map = Some(map);
                self.machine.state.player_x = x;
                self.machine.state.player_y = y;
                self.machine.state.facing = facing;
                events.push(format!("place -> map {map} ({x}, {y}) facing {facing}"));
                Verdict::Applied
            }
            "warp" => {
                if let Some(refusal) = arity(verb, args, 3) {
                    return refusal;
                }
                let (map, x, y) = (args[0], args[1], args[2]);
                self.machine.state.set_int(1_600_080, map);
                self.machine.state.set_int(1_600_081, x);
                self.machine.state.set_int(1_600_082, y);
                self.machine.transfer(map, x, y);
                events.push(format!("warp -> map {map} ({x}, {y})"));
                Verdict::Applied
            }
            _ => Verdict::Refused {
                reason: format!("unknown verb '{verb}'"),
            },
        }
    }

    fn apply(&mut self, command: &Command, events: &mut Vec<String>) -> Verdict {
        match command {
            Command::Advance => Verdict::Applied,
            Command::Invoke { verb, args } => self.invoke(verb, args, events),
            Command::Event { id } => match id.parse::<usize>() {
                Ok(index) => self.run_common_event(index, events),
                Err(_) => Verdict::Refused {
                    reason: format!("event id '{id}' is not a common-event index"),
                },
            },
            Command::Choice { option, .. } => match option.as_deref().map(str::parse::<usize>) {
                Some(Ok(index)) => {
                    *self.queued_choice.borrow_mut() = Some(index);
                    Verdict::Applied
                }
                _ => Verdict::Refused {
                    reason: "choice option must name an option index".to_string(),
                },
            },
            Command::PointerTap { .. }
            | Command::PointerHold { .. }
            | Command::PointerDrag { .. }
            | Command::KeyPress { .. }
            | Command::PadPress { .. }
            | Command::PadAxis { .. }
            | Command::Pause
            | Command::Resume
            | Command::Suspend
            | Command::Interact { .. }
            | Command::Offer { .. } => Verdict::Ignored {
                reason: "the lanhua core consumes Invoke, Event, Choice, and Advance only"
                    .to_string(),
            },
        }
    }
}

impl GameCore for LanhuaCore {
    fn core_id(&self) -> &str {
        "lanhua-xuanlan"
    }

    fn tick(&self) -> u64 {
        self.tick
    }

    fn step(&mut self, commands: &[Command]) -> StepReport {
        let mut verdicts = Vec::with_capacity(commands.len());
        let mut events = Vec::new();
        for command in commands {
            let verdict = self.apply(command, &mut events);
            verdicts.push(verdict);
        }
        self.tick += 1;
        StepReport {
            tick: self.tick,
            verdicts,
            events,
        }
    }

    fn state_hash(&self) -> Hash {
        // The payload writer refuses only counts no in-memory
        // state can reach; the fallback keeps this function
        // total, as the contract requires, and cannot occur for
        // a state the machine itself produced.
        match self.machine.state.payload_bytes() {
            Ok(payload) => Hash::sha256(&payload),
            Err(_) => Hash::sha256(&[]),
        }
    }

    fn save(&self) -> Result<SaveBlob, Refusal> {
        let bytes = self.machine.state.save_bytes().map_err(|error| {
            Refusal::new(RefusalClass::Io, format!("lanhua save failed: {error}"))
        })?;
        Ok(SaveBlob(encode_save_blob(self.tick, &bytes)))
    }

    fn load(&mut self, blob: &SaveBlob) -> Result<(), Refusal> {
        let malformed = |message: String| Refusal::new(RefusalClass::Malformed, message);
        let (tick, bytes) = decode_save_blob(blob).ok_or_else(|| {
            malformed("blob is not a well-formed lanhua-host-save/1 document".to_string())
        })?;
        let state = State::from_save_bytes(&bytes).map_err(|error| {
            Refusal::new(
                RefusalClass::Malformed,
                format!("lanhua save rejected: {error}"),
            )
        })?;
        // Every check has passed; only now does the core change.
        self.machine.state = state;
        self.tick = tick;
        *self.queued_choice.borrow_mut() = None;
        Ok(())
    }

    fn present(&self) -> PresentationState {
        let state = &self.machine.state;
        let count = |len: usize| i64::try_from(len).unwrap_or(i64::MAX);
        PresentationState {
            tick: self.tick,
            headline: match state.current_map {
                Some(map) => format!("map {map}"),
                None => "no map".to_string(),
            },
            detail: self.machine.shown_texts.last().cloned(),
            meters: vec![
                MeterView {
                    id: "player_x".to_string(),
                    value: state.player_x,
                },
                MeterView {
                    id: "player_y".to_string(),
                    value: state.player_y,
                },
                MeterView {
                    id: "facing".to_string(),
                    value: state.facing,
                },
                MeterView {
                    id: "ints".to_string(),
                    value: count(state.ints.len()),
                },
                MeterView {
                    id: "strings".to_string(),
                    value: count(state.strings.len()),
                },
                MeterView {
                    id: "pictures".to_string(),
                    value: count(state.pictures.len()),
                },
            ],
            gauges: Vec::new(),
        }
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }
    if text.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    for pair in text.as_bytes().chunks_exact(2) {
        out.push((value(pair[0])? << 4) | value(pair[1])?);
    }
    Some(out)
}
