//! The smallest player: resolve the game's opening event chain
//! and step it deterministically to the first checkpoint.
//!
//! Model: a published Bakin game starts on GameSettings' start
//! map. The opening chain is the common event (held in
//! GameSettings.rbr) whose selected sheet has **no conditions**
//! and whose script trigger is AUTO or AUTO_PARALLEL — it runs
//! unconditionally when the game starts. The stepper executes the
//! chain's commands in order, emitting one canonical trace line
//! per executed command, and stops *before* the first command
//! that would wait for the player (MESSAGE / CHOICES) or transfer
//! the player to another map (PLMOVE carrying a SPOT on a
//! different map). Control flow and indirect execution are outside
//! the smallest player's model: reaching one before the checkpoint
//! is a named error, never a silent mis-step.

use crate::rbr::{self, Attr, Command, Event, Script};
use std::collections::HashMap;

/// Hard bound on executed commands.
pub const STEP_CAP: usize = 10_000;

#[derive(Debug, PartialEq, Eq)]
pub enum PlayError {
    NoOpeningChain,
    AmbiguousOpeningChain(usize),
    ControlFlowInOpening { index: usize, func: i32 },
    StepCap,
}

impl std::fmt::Display for PlayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlayError::NoOpeningChain => {
                write!(f, "no unconditional AUTO common event (the opening chain)")
            }
            PlayError::AmbiguousOpeningChain(n) => {
                write!(f, "{n} candidate opening chains, expected exactly one")
            }
            PlayError::ControlFlowInOpening { index, func } => write!(
                f,
                "command {index} is {}: control flow is outside the smallest player",
                rbr::func_name(*func)
            ),
            PlayError::StepCap => write!(f, "step cap of {STEP_CAP} reached"),
        }
    }
}

impl std::error::Error for PlayError {}

/// The resolved opening chain.
pub struct Opening<'a> {
    pub event_name: &'a str,
    pub sheet_name: &'a str,
    pub script: &'a Script,
}

/// Find the opening chain among the common events: a sheet with
/// zero conditions whose script trigger is AUTO or AUTO_PARALLEL.
pub fn find_opening<'a>(
    events: &'a [Event],
    scripts: &'a HashMap<String, Script>,
) -> Result<Opening<'a>, PlayError> {
    let mut found: Vec<Opening<'a>> = Vec::new();
    for event in events {
        for sheet in &event.sheets {
            if sheet.conditions.is_empty()
                && let Some(script) = scripts.get(&sheet.script)
                && (script.trigger == rbr::trigger::AUTO
                    || script.trigger == rbr::trigger::AUTO_PARALLEL)
            {
                found.push(Opening {
                    event_name: &event.base.name,
                    sheet_name: &sheet.name,
                    script,
                });
            }
        }
    }
    match found.len() {
        0 => Err(PlayError::NoOpeningChain),
        1 => Ok(found.pop().expect("one candidate")),
        n => Err(PlayError::AmbiguousOpeningChain(n)),
    }
}

/// Why the stepper stopped.
#[derive(Debug, PartialEq)]
pub enum Checkpoint {
    /// Stopped before a MESSAGE / CHOICES at this command index.
    InputWait { index: usize, func: i32 },
    /// Stopped before a PLMOVE to another map at this index.
    Transfer {
        index: usize,
        dest_map: String,
        pos: [f32; 3],
    },
    /// The chain ran to its END (or simply ran out of commands).
    ChainEnd,
}

/// Function codes that leave the linear model (branches, loops,
/// indirect execution). LABEL is inert and traced.
fn is_control_flow(func: i32) -> bool {
    matches!(
        func,
        0 | 1
            | 3
            | 4
            | 5
            | 46
            | 47
            | 48
            | 49
            | 50
            | 71
            | 72
            | 73
            | 74
            | 81
            | 84
            | 124
            | 127
            | 161
            | 165
    )
}

/// Canonical rendering of one attribute.
pub fn render_attr(attr: &Attr) -> String {
    match attr {
        Attr::Int(v) => format!("int:{v}"),
        Attr::Guid(g) => format!("guid:{g}"),
        Attr::Str(s) => format!("str:{s:?}"),
        Attr::Var(s) => format!("var:{s}"),
        Attr::LocalVar(s) => format!("lvar:{s}"),
        Attr::Spot { map, id, pos } => {
            format!("spot:{map}#{id}@({},{},{})", pos[0], pos[1], pos[2])
        }
        Attr::Array(name, inner) => format!("array:{name}={}", render_attr(inner)),
        Attr::Float(v) => format!("float:{v}"),
    }
}

/// Canonical trace line for one executed command.
pub fn render_command(index: usize, cmd: &Command) -> String {
    let attrs: Vec<String> = cmd.attrs.iter().map(render_attr).collect();
    format!(
        "cmd {index:02} {} [{}]",
        rbr::func_name(cmd.func),
        attrs.join(", ")
    )
}

/// Step the opening chain on `current_map` to its checkpoint.
/// Returns the trace lines (executed commands only) and the
/// checkpoint.
pub fn run(
    opening: &Opening<'_>,
    current_map: &str,
) -> Result<(Vec<String>, Checkpoint), PlayError> {
    let mut trace = Vec::new();
    for (index, cmd) in opening.script.commands.iter().enumerate() {
        if index >= STEP_CAP {
            return Err(PlayError::StepCap);
        }
        if cmd.func == rbr::func::MESSAGE || cmd.func == rbr::func::CHOICES {
            return Ok((
                trace,
                Checkpoint::InputWait {
                    index,
                    func: cmd.func,
                },
            ));
        }
        if cmd.func == rbr::func::PLMOVE
            && let Some(Attr::Spot { map, pos, .. }) =
                cmd.attrs.iter().find(|a| matches!(a, Attr::Spot { .. }))
            && map.as_str() != current_map
        {
            return Ok((
                trace,
                Checkpoint::Transfer {
                    index,
                    dest_map: map.clone(),
                    pos: *pos,
                },
            ));
        }
        if is_control_flow(cmd.func) {
            return Err(PlayError::ControlFlowInOpening {
                index,
                func: cmd.func,
            });
        }
        trace.push(render_command(index, cmd));
        if cmd.func == rbr::func::END {
            return Ok((trace, Checkpoint::ChainEnd));
        }
    }
    Ok((trace, Checkpoint::ChainEnd))
}

/// FNV-1a 64 over the trace lines (each terminated with `\n`).
pub fn trace_hash(trace: &[String]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for line in trace {
        for byte in line.bytes().chain(std::iter::once(b'\n')) {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    format!("{hash:016x}")
}

/// Render a checkpoint as its canonical line.
pub fn render_checkpoint(cp: &Checkpoint) -> String {
    match cp {
        Checkpoint::InputWait { index, func } => {
            format!(
                "checkpoint input_wait func={} index={index}",
                rbr::func_name(*func)
            )
        }
        Checkpoint::Transfer {
            index,
            dest_map,
            pos,
        } => format!(
            "checkpoint map_transfer dest={dest_map} pos=({},{},{}) index={index}",
            pos[0], pos[1], pos[2]
        ),
        Checkpoint::ChainEnd => "checkpoint chain_end".to_string(),
    }
}
