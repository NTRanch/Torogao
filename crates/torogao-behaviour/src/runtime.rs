//! The runtime foundation shared by all three machines: named
//! limits, the trace, the seeded PRNG, and the host interface.

use crate::blackboard::Blackboard;
use crate::bt::Status;
use crate::error::Error;
use crate::value::Value;

/// Named bounds (DESIGN.md §5.6). Exceeding any of them is a named
/// refusal, never a panic or silent truncation.
pub mod limits {
    /// Maximum nesting depth of a behaviour tree.
    pub const MAX_TREE_DEPTH: usize = 64;
    /// Maximum nodes in one behaviour tree.
    pub const MAX_NODES_PER_TREE: usize = 4096;
    /// Maximum node executions in one BT tick.
    pub const MAX_TICK_NODE_VISITS: usize = 10_000;
    /// Maximum queued events per HSM / statechart.
    pub const MAX_EVENT_QUEUE: usize = 256;
    /// Maximum transition executions in one run-to-completion run.
    /// (The studied statecharts source uses the same bound, 100.)
    pub const MAX_TRANSITION_EXECUTIONS: usize = 100;
    /// Maximum variables in one blackboard scope.
    pub const MAX_BLACKBOARD_VARS_PER_SCOPE: usize = 1024;
    /// Maximum variable cells in one blackboard (whole scope chain).
    pub const MAX_BLACKBOARD_CELLS: usize = 4096;
    /// Maximum states in one HSM or statechart.
    pub const MAX_STATES: usize = 1024;
    /// Maximum variables declared in one blackboard plan.
    pub const MAX_PLAN_VARS: usize = 1024;
    /// Maximum bytes in a name.
    pub const MAX_NAME_LEN: usize = 128;
    /// Maximum bytes in one data file.
    pub const MAX_FORMAT_BYTES: usize = 1_048_576;
}

/// An append-only record of everything a machine did, in canonical
/// line forms (DESIGN.md §5.5). The twin-trace gate hashes the
/// joined lines.
#[derive(Clone, Debug, Default)]
pub struct Trace {
    lines: Vec<String>,
}

impl Trace {
    pub fn new() -> Trace {
        Trace { lines: Vec::new() }
    }

    pub fn push(&mut self, line: String) {
        self.lines.push(line);
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn joined(&self) -> String {
        let mut out = String::new();
        for l in &self.lines {
            out.push_str(l);
            out.push('\n');
        }
        out
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }
}

/// splitmix64: the runtime-owned deterministic PRNG (DESIGN.md
/// §6/C4). Draws happen only inside tick evaluation, in evaluation
/// order.
#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A draw in `0..n`. Requires `n > 0`.
    pub fn below(&mut self, n: u64) -> u64 {
        debug_assert!(n > 0);
        self.next_u64() % n
    }
}

/// The host interface: leaf behaviour is host code registered by
/// name (DESIGN.md §5.4). Every invocation is recorded in the trace
/// by the crate, so a scenario's determinism is a property of
/// (data, host script).
pub trait Host {
    /// Run a named leaf action (BT action, HSM/state enter/exit/
    /// update hook, chart enter/exit/step hook). Returning
    /// `Err(Error::UnknownAction)` for an unregistered name is the
    /// host's refusal path; the crate propagates it.
    fn action(
        &mut self,
        name: &str,
        bb: &mut Blackboard,
        scope: usize,
        trace: &mut Trace,
    ) -> Result<Status, Error>;

    /// Run a named HSM event handler. Returns `true` if the event
    /// is consumed (no propagation, no transition).
    fn event_handler(
        &mut self,
        name: &str,
        event: &str,
        cargo: &Value,
        bb: &mut Blackboard,
        scope: usize,
        trace: &mut Trace,
    ) -> Result<bool, Error>;
}

/// A host that refuses everything: useful as a null object in
/// tests and tools.
pub struct NullHost;

impl Host for NullHost {
    fn action(
        &mut self,
        name: &str,
        _bb: &mut Blackboard,
        _scope: usize,
        _trace: &mut Trace,
    ) -> Result<Status, Error> {
        Err(Error::UnknownAction {
            name: name.to_string(),
        })
    }

    fn event_handler(
        &mut self,
        name: &str,
        _event: &str,
        _cargo: &Value,
        _bb: &mut Blackboard,
        _scope: usize,
        _trace: &mut Trace,
    ) -> Result<bool, Error> {
        Err(Error::UnknownAction {
            name: name.to_string(),
        })
    }
}
