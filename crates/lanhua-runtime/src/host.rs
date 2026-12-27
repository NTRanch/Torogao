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
        let mut machine = Machine::new(data)?;
        let queued_choice: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let queue = Rc::clone(&queued_choice);
        machine.choice_hook = Some(Box::new(move |options: &[String]| {
            match queue.borrow_mut().take() {
                Some(index) => index.min(options.len().saturating_sub(1)),
                None => 0,
            }
        }));
        Ok(Self {
            machine,
            tick: 0,
            queued_choice,
        })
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
                // A hosted page run is a player invocation: the
                // door-transfer convention arms for it, as it
                // does for the shell's action/touch runs.
                self.machine.invocation = Invocation::PlayerAction;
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
                if let Some(refusal) = arity(verb, args, 3) {
                    return refusal;
                }
                let converted = (
                    index(args[0], "map index"),
                    index(args[1], "event index"),
                    index(args[2], "page index"),
                );
                match converted {
                    (Ok(map), Ok(event), Ok(page)) => self.run_map_page(map, event, page, events),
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
        Ok(SaveBlob(format!(
            "{SAVE_HEADER}\ntick={}\n{}",
            self.tick,
            hex_encode(&bytes)
        )))
    }

    fn load(&mut self, blob: &SaveBlob) -> Result<(), Refusal> {
        let malformed = |message: String| Refusal::new(RefusalClass::Malformed, message);
        let mut lines = blob.as_str().lines();
        if lines.next() != Some(SAVE_HEADER) {
            return Err(malformed(format!(
                "blob does not open with '{SAVE_HEADER}'"
            )));
        }
        let tick = lines
            .next()
            .and_then(|line| line.strip_prefix("tick="))
            .and_then(|text| text.parse::<u64>().ok())
            .ok_or_else(|| malformed("blob has no readable tick line".to_string()))?;
        let hex_text: String = lines.collect();
        let bytes = hex_decode(&hex_text)
            .ok_or_else(|| malformed("blob payload is not hex".to_string()))?;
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
