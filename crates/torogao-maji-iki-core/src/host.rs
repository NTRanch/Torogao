//! The hosted-core adapter: maji-iki's deterministic replay
//! core behind torogao-runtime's [`GameCore`] contract (GT23 —
//! the hosted runtime's second in-tree adoption by a title
//! core, after lanhua in G-T1).
//!
//! The replay state ([`crate::replay::GameState`]) is the
//! title-specific core; everything the runtime owns — session
//! discipline, the op log, the hash chain, the save envelope,
//! replay — wraps it through this adapter instead of being
//! re-derived per title. The adapter is deliberately thin:
//!
//! - one `step` is one tick; the tick counter lives here (the
//!   replay state has no tick of its own) and is stamped into
//!   the save blob, so the runtime envelope's tick binding
//!   verifies;
//! - the title's verbs ride the vocabulary's open hatch,
//!   [`Command::Invoke`], one verb per [`crate::replay::Input`]
//!   variant, in the core's own vocabulary: `set_phase [id]`,
//!   `advance_time [slices]`, `end_day [dream 0|1]`,
//!   `consume_dream_event`, `set_chaos_noise_win [0|1]`,
//!   `time_leap [shipped 0|1]`, `generate_floor [seed]`,
//!   `deploy_hand [index]`, `battle_ticks [n]`,
//!   `rng_draws [n]`. A verb the state itself refuses in
//!   effect (a phase transition the machine rejects, a hand
//!   deploy that fails) is still Applied: the replay semantics
//!   record it as an applied input whose effect is a no-op,
//!   exactly as `GameState::apply` defines it. Malformed verbs
//!   (unknown name, wrong arity, out-of-range argument) are
//!   Refused by name and change nothing. [`Command::Advance`]
//!   is an empty tick. Vocabulary the replay core does not
//!   consume (pointer, key, pad, lifecycle, event, choice,
//!   interact, offer) is [`Verdict::Ignored`], per the
//!   contract;
//! - `state_hash` is the title's canonical identity: SHA-256
//!   over the replay checksum's fixed-width hex (the same
//!   string the S2 gate and the title's replay binary
//!   compare), so adopting the runtime does not fork the
//!   title's identity;
//! - the save blob is the adapter's own record
//!   (`maji-host-save/1`): header, tick, edition, seed, then
//!   one line per applied input in the canonical text form
//!   below. The replay state has no serial form of its own —
//!   its determinism IS its serial form: `load` parses and
//!   verifies the whole blob, replays the recorded inputs
//!   into a scratch state, and only then swaps it in, so a
//!   failed load mutates nothing. The blob's final line binds
//!   the replayed checksum, so a blob whose inputs do not
//!   reproduce its claimed state is refused before the swap.
//!
//! Kept bespoke, by name (not session/save/replay code the
//! runtime replaces): the 0551 save stack (`save`,
//! `save0551`) is the studied format's compatibility
//! artefact — the `.detreplay.gz` record/play format and
//! the on-disk save format are data formats, not session
//! discipline — and `replay::canonical_script` /
//! `run_replay` remain the core's canonical script definition
//! that this adapter's contract corpus is built from. The
//! Campaign layer's session driving is adopted separately,
//! through [`crate::campaign_host`]; its on-disk save stack
//! stays in the same compatibility class as the 0551 stack.

use torogao_runtime::{
    Command, GameCore, Hash, MeterView, PresentationState, Refusal, RefusalClass, SaveBlob,
    StepReport, Verdict,
};

use crate::phase::Phase;
use crate::replay::{GameState, Input};
use crate::time_loop::Edition;

/// The blob's header line: the adapter's own save format
/// stamp. A future format is a deliberate, gated act.
const SAVE_HEADER: &str = "maji-host-save/1";

/// The hosted core's stable identity.
const CORE_ID: &str = "maji-iki-replay";

/// Maji_Iki's deterministic replay core, hosted on
/// torogao-runtime.
pub struct MajiCore {
    state: GameState,
    edition: Edition,
    seed: u32,
    tick: u64,
    inputs: Vec<Input>,
    last_event: Option<String>,
}

impl MajiCore {
    /// A fresh core: genesis state for `edition` at `seed`,
    /// tick 0, no inputs applied.
    pub fn new(edition: Edition, seed: u32) -> Self {
        MajiCore {
            state: GameState::new(edition, seed),
            edition,
            seed,
            tick: 0,
            inputs: Vec::new(),
            last_event: None,
        }
    }

    /// The wrapped replay state (read-only: hosts inspect,
    /// they do not mutate outside `step`).
    pub fn state(&self) -> &GameState {
        &self.state
    }

    /// The inputs applied so far, in order (the adapter's
    /// record; the save blob is this list, encoded).
    pub fn inputs(&self) -> &[Input] {
        &self.inputs
    }

    fn apply_input(&mut self, input: Input, events: &mut Vec<String>) -> Verdict {
        self.state.apply(input);
        self.inputs.push(input);
        let line = format!(
            "{} -> checksum {}",
            input_line(input),
            self.state.checksum_hex()
        );
        events.push(line.clone());
        self.last_event = Some(line);
        Verdict::Applied
    }

    fn invoke(&mut self, verb: &str, args: &[i64], events: &mut Vec<String>) -> Verdict {
        fn arity(verb: &str, args: &[i64], want: usize) -> Option<Verdict> {
            (args.len() != want).then(|| Verdict::Refused {
                reason: format!("verb '{verb}' takes {want} arguments, got {}", args.len()),
            })
        }
        fn u32_arg(value: i64, what: &str) -> Result<u32, Verdict> {
            u32::try_from(value).map_err(|_| Verdict::Refused {
                reason: format!("{what} {value} does not fit u32"),
            })
        }
        fn u8_arg(value: i64, what: &str) -> Result<u8, Verdict> {
            u8::try_from(value).map_err(|_| Verdict::Refused {
                reason: format!("{what} {value} does not fit u8"),
            })
        }
        fn bool_arg(value: i64, what: &str) -> Result<bool, Verdict> {
            match value {
                0 => Ok(false),
                1 => Ok(true),
                _ => Err(Verdict::Refused {
                    reason: format!("{what} {value} is not 0 or 1"),
                }),
            }
        }
        if let Some(refusal) = arity(verb, args, arity_of(verb)) {
            return refusal;
        }
        let parsed: Result<Input, Verdict> = match verb {
            "set_phase" => u8_arg(args[0], "phase id")
                .and_then(|id| {
                    Phase::from_id(id).ok_or_else(|| Verdict::Refused {
                        reason: format!("phase id {id} does not exist"),
                    })
                })
                .map(Input::SetPhase),
            "advance_time" => u8_arg(args[0], "slices").map(Input::AdvanceTime),
            "end_day" => {
                bool_arg(args[0], "dream flag").map(|dream_scene_available| Input::EndDay {
                    dream_scene_available,
                })
            }
            "consume_dream_event" => Ok(Input::ConsumeDreamEvent),
            "set_chaos_noise_win" => bool_arg(args[0], "win flag").map(Input::SetChaosNoiseWin),
            "time_leap" => {
                bool_arg(args[0], "shipped flag").map(|chaos_stage_shipped| Input::TimeLeap {
                    chaos_stage_shipped,
                })
            }
            "generate_floor" => {
                u32_arg(args[0], "floor seed").map(|seed| Input::GenerateFloor { seed })
            }
            "deploy_hand" => {
                u32_arg(args[0], "hand index").map(|index| Input::DeployHand(index as usize))
            }
            "battle_ticks" => u32_arg(args[0], "battle ticks").map(Input::BattleTicks),
            "rng_draws" => u32_arg(args[0], "rng draws").map(Input::RngDraws),
            _ => {
                return Verdict::Refused {
                    reason: format!("unknown verb '{verb}'"),
                };
            }
        };
        match parsed {
            Ok(input) => self.apply_input(input, events),
            Err(verdict) => verdict,
        }
    }

    fn apply(&mut self, command: &Command, events: &mut Vec<String>) -> Verdict {
        match command {
            Command::Advance => Verdict::Applied,
            Command::Invoke { verb, args } => self.invoke(verb, args, events),
            Command::PointerTap { .. }
            | Command::PointerHold { .. }
            | Command::PointerDrag { .. }
            | Command::KeyPress { .. }
            | Command::PadPress { .. }
            | Command::PadAxis { .. }
            | Command::Pause
            | Command::Resume
            | Command::Suspend
            | Command::Event { .. }
            | Command::Choice { .. }
            | Command::Interact { .. }
            | Command::Offer { .. } => Verdict::Ignored {
                reason: "the maji replay core consumes Invoke and Advance only".to_string(),
            },
        }
    }
}

/// The argument count of a verb, or `usize::MAX` for an
/// unknown verb (its arity check passes and the verb match
/// refuses it by name).
fn arity_of(verb: &str) -> usize {
    match verb {
        "consume_dream_event" => 0,
        "set_phase"
        | "advance_time"
        | "end_day"
        | "set_chaos_noise_win"
        | "time_leap"
        | "generate_floor"
        | "deploy_hand"
        | "battle_ticks"
        | "rng_draws" => 1,
        _ => usize::MAX,
    }
}

/// One input's canonical text form (the save blob's line
/// grammar; `parse_input_line` is its exact inverse).
fn input_line(input: Input) -> String {
    match input {
        Input::SetPhase(phase) => format!("set_phase {}", phase.id()),
        Input::AdvanceTime(slices) => format!("advance_time {slices}"),
        Input::EndDay {
            dream_scene_available,
        } => format!("end_day {}", dream_scene_available as u8),
        Input::ConsumeDreamEvent => "consume_dream_event".to_string(),
        Input::SetChaosNoiseWin(won) => format!("set_chaos_noise_win {}", won as u8),
        Input::TimeLeap {
            chaos_stage_shipped,
        } => format!("time_leap {}", chaos_stage_shipped as u8),
        Input::GenerateFloor { seed } => format!("generate_floor {seed}"),
        Input::DeployHand(index) => format!("deploy_hand {index}"),
        Input::BattleTicks(n) => format!("battle_ticks {n}"),
        Input::RngDraws(n) => format!("rng_draws {n}"),
    }
}

/// Parses one canonical input line. `None` on any deviation:
/// the grammar is exact, so a blob that deviates is not a
/// blob this adapter wrote.
fn parse_input_line(line: &str) -> Option<Input> {
    let mut parts = line.split(' ');
    let verb = parts.next()?;
    let arg = |parts: &mut std::str::Split<'_, char>| -> Option<i64> {
        let value: i64 = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(value)
    };
    let no_arg = |parts: &mut std::str::Split<'_, char>| parts.next().is_none();
    let bool_arg = |parts: &mut std::str::Split<'_, char>| -> Option<bool> {
        match arg(parts)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    };
    match verb {
        "set_phase" => Phase::from_id(u8::try_from(arg(&mut parts)?).ok()?).map(Input::SetPhase),
        "advance_time" => Some(Input::AdvanceTime(u8::try_from(arg(&mut parts)?).ok()?)),
        "end_day" => Some(Input::EndDay {
            dream_scene_available: bool_arg(&mut parts)?,
        }),
        "consume_dream_event" if no_arg(&mut parts) => Some(Input::ConsumeDreamEvent),
        "set_chaos_noise_win" => Some(Input::SetChaosNoiseWin(bool_arg(&mut parts)?)),
        "time_leap" => Some(Input::TimeLeap {
            chaos_stage_shipped: bool_arg(&mut parts)?,
        }),
        "generate_floor" => Some(Input::GenerateFloor {
            seed: u32::try_from(arg(&mut parts)?).ok()?,
        }),
        "deploy_hand" => Some(Input::DeployHand(usize::try_from(arg(&mut parts)?).ok()?)),
        "battle_ticks" => Some(Input::BattleTicks(u32::try_from(arg(&mut parts)?).ok()?)),
        "rng_draws" => Some(Input::RngDraws(u32::try_from(arg(&mut parts)?).ok()?)),
        _ => None,
    }
}

/// The Invoke command carrying one replay input (the
/// adapter's verb grammar, shared by the title's replay
/// binary and the contract gate so the grammar lives in
/// exactly one place).
pub fn input_to_command(input: Input) -> Command {
    let (verb, args): (&str, Vec<i64>) = match input {
        Input::SetPhase(phase) => ("set_phase", vec![i64::from(phase.id())]),
        Input::AdvanceTime(slices) => ("advance_time", vec![i64::from(slices)]),
        Input::EndDay {
            dream_scene_available,
        } => ("end_day", vec![i64::from(dream_scene_available)]),
        Input::ConsumeDreamEvent => ("consume_dream_event", vec![]),
        Input::SetChaosNoiseWin(won) => ("set_chaos_noise_win", vec![i64::from(won)]),
        Input::TimeLeap {
            chaos_stage_shipped,
        } => ("time_leap", vec![i64::from(chaos_stage_shipped)]),
        Input::GenerateFloor { seed } => ("generate_floor", vec![i64::from(seed)]),
        Input::DeployHand(index) => (
            "deploy_hand",
            vec![i64::try_from(index).unwrap_or(i64::MAX)],
        ),
        Input::BattleTicks(n) => ("battle_ticks", vec![i64::from(n)]),
        Input::RngDraws(n) => ("rng_draws", vec![i64::from(n)]),
    };
    Command::Invoke {
        verb: verb.to_string(),
        args,
    }
}

impl GameCore for MajiCore {
    fn core_id(&self) -> &str {
        CORE_ID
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
        Hash::sha256(self.state.checksum_hex().as_bytes())
    }

    fn save(&self) -> Result<SaveBlob, Refusal> {
        let mut out = format!(
            "{SAVE_HEADER}\ntick={}\nedition={}\nseed={}\n",
            self.tick,
            match self.edition {
                Edition::Paid => "paid",
                Edition::Free => "free",
            },
            self.seed
        );
        for input in &self.inputs {
            out.push_str(&input_line(*input));
            out.push('\n');
        }
        out.push_str(&format!("checksum={}", self.state.checksum_hex()));
        Ok(SaveBlob(out))
    }

    fn load(&mut self, blob: &SaveBlob) -> Result<(), Refusal> {
        let malformed = |message: String| Refusal::new(RefusalClass::Malformed, message);
        let mut lines = blob.as_str().lines();
        if lines.next() != Some(SAVE_HEADER) {
            return Err(malformed(format!(
                "blob does not open with '{SAVE_HEADER}'"
            )));
        }
        let field = |lines: &mut std::str::Lines<'_>, name: &str| -> Result<String, Refusal> {
            lines
                .next()
                .and_then(|line| line.strip_prefix(name))
                .map(str::to_string)
                .ok_or_else(|| malformed(format!("blob has no readable '{name}' line")))
        };
        let tick: u64 = field(&mut lines, "tick=")?
            .parse()
            .map_err(|_| malformed("blob tick is not a number".to_string()))?;
        let edition = match field(&mut lines, "edition=")?.as_str() {
            "paid" => Edition::Paid,
            "free" => Edition::Free,
            other => {
                return Err(malformed(format!(
                    "blob edition '{other}' is not paid or free"
                )));
            }
        };
        if edition != self.edition {
            return Err(Refusal::new(
                RefusalClass::Conflict,
                format!(
                    "blob belongs to edition {edition:?}, this core hosts {:?}",
                    self.edition
                ),
            ));
        }
        let seed: u32 = field(&mut lines, "seed=")?
            .parse()
            .map_err(|_| malformed("blob seed is not a number".to_string()))?;
        if seed != self.seed {
            return Err(Refusal::new(
                RefusalClass::Conflict,
                format!(
                    "blob belongs to seed {seed:#x}, this core hosts {:#x}",
                    self.seed
                ),
            ));
        }
        let rest: Vec<&str> = lines.collect();
        let (checksum_line, input_lines) = rest
            .split_last()
            .ok_or_else(|| malformed("blob has no checksum line".to_string()))?;
        let claimed = checksum_line
            .strip_prefix("checksum=")
            .ok_or_else(|| malformed("blob's last line is not its checksum".to_string()))?;
        let mut inputs = Vec::with_capacity(input_lines.len());
        for line in input_lines {
            inputs
                .push(parse_input_line(line).ok_or_else(|| {
                    malformed(format!("blob input line '{line}' does not parse"))
                })?);
        }
        // Replay into a scratch state and verify the claimed
        // checksum before anything mutates.
        let mut scratch = GameState::new(self.edition, self.seed);
        scratch.apply_all(&inputs);
        if scratch.checksum_hex() != claimed {
            return Err(Refusal::new(
                RefusalClass::ReplayDivergence,
                format!(
                    "blob inputs replay to checksum {}, blob claims {claimed}",
                    scratch.checksum_hex()
                ),
            ));
        }
        // Every check has passed; only now does the core change.
        self.state = scratch;
        self.inputs = inputs;
        self.tick = tick;
        self.last_event = None;
        Ok(())
    }

    fn present(&self) -> PresentationState {
        let state = &self.state;
        let tl = state.time_loop();
        let count = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
        PresentationState {
            tick: self.tick,
            headline: format!("phase {:?}", state.phase().current()),
            detail: self.last_event.clone(),
            meters: vec![
                MeterView {
                    id: "loop".to_string(),
                    value: i64::from(tl.loop_counter),
                },
                MeterView {
                    id: "day".to_string(),
                    value: i64::from(tl.loop_day),
                },
                MeterView {
                    id: "slice".to_string(),
                    value: i64::from(tl.loop_time),
                },
                MeterView {
                    id: "player_hp".to_string(),
                    value: state.battle().player_hp(),
                },
                MeterView {
                    id: "battle_ticks".to_string(),
                    value: count(state.battle().tick_count()),
                },
                MeterView {
                    id: "hands_fired".to_string(),
                    value: count(state.battle().hands_fired()),
                },
                MeterView {
                    id: "rng_state".to_string(),
                    value: i64::from(state.rng_state_raw()),
                },
            ],
            gauges: Vec::new(),
        }
    }
}
