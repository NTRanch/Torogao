//! The capability core (DESIGN §3.1): one pure
//! `decide()` layer over typed commands, and one
//! command stack carrying the shared op-log. The core
//! owns the data model, the validation, the
//! refusals-by-name, and the determinism contract; it
//! knows nothing about any surface. All three faces
//! issue the same named commands against this stack.

use crate::blend::{BlendSpec, parse_request, solve_request};
use crate::register::ProductionSpec;
use crate::{canonical_json, sha256_hex};

/// The Phase 1 capability census: the named commands
/// every face must carry, identically.
pub const CAPABILITIES: [&str; 4] = [
    "spec.validate",
    "blend.compile",
    "ik.solve",
    "register.check",
];

/// One named command against the core. Payloads are
/// the spec documents themselves (text in, frozen
/// artefacts out).
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    SpecValidate(String),
    BlendCompile(String),
    IkSolve(String),
    RegisterCheck(String),
}

impl Command {
    pub fn name(&self) -> &'static str {
        match self {
            Command::SpecValidate(_) => "spec.validate",
            Command::BlendCompile(_) => "blend.compile",
            Command::IkSolve(_) => "ik.solve",
            Command::RegisterCheck(_) => "register.check",
        }
    }
}

/// The outcome of one command: its capability name, a
/// digest of the frozen artefact it produced (or the
/// elected register, for `register.check`), and the
/// canonical one-line rendering every face prints.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub capability: &'static str,
    pub digest: String,
    pub line: String,
}

/// The pure core: one command in, one outcome (or one
/// refusal, as its Display text) out. No state, no I/O.
pub fn decide(cmd: &Command) -> Result<Outcome, String> {
    match cmd {
        Command::SpecValidate(text) => {
            let spec = ProductionSpec::parse(text).map_err(|r| r.to_string())?;
            let record = spec.validate().map_err(|r| r.to_string())?;
            let digest = record.spec_hash.clone();
            Ok(Outcome {
                capability: cmd.name(),
                digest: digest.clone(),
                line: format!("spec.validate {digest}"),
            })
        }
        Command::BlendCompile(text) => {
            let spec = BlendSpec::parse(text).map_err(|r| r.to_string())?;
            let frozen = spec.compile().map_err(|r| r.to_string())?;
            let digest = frozen.hash();
            Ok(Outcome {
                capability: cmd.name(),
                digest: digest.clone(),
                line: format!("blend.compile {digest}"),
            })
        }
        Command::IkSolve(text) => {
            let request = parse_request(text).map_err(|r| r.to_string())?;
            let frozen = solve_request(&request);
            let value = serde_json::to_value(&frozen).unwrap_or(serde_json::Value::Null);
            let digest = sha256_hex(&canonical_json(&value));
            Ok(Outcome {
                capability: cmd.name(),
                digest: digest.clone(),
                line: format!("ik.solve {digest}"),
            })
        }
        Command::RegisterCheck(text) => {
            let spec = ProductionSpec::parse(text).map_err(|r| r.to_string())?;
            let record = spec.validate().map_err(|r| r.to_string())?;
            let digest = record.register.name().to_string();
            Ok(Outcome {
                capability: cmd.name(),
                digest: digest.clone(),
                line: format!("register.check {digest}"),
            })
        }
    }
}

/// The one command stack: executes named commands
/// through `decide()` and appends each to the shared
/// op-log. A task may start on one face and finish on
/// another against the same stack within a process;
/// cross-process session handoff is a recorded Phase 1
/// residual, not a silent gap.
#[derive(Debug, Default)]
pub struct CommandStack {
    op_log: Vec<String>,
}

impl CommandStack {
    pub fn new() -> Self {
        CommandStack { op_log: Vec::new() }
    }

    pub fn capabilities(&self) -> [&'static str; 4] {
        CAPABILITIES
    }

    pub fn execute(&mut self, cmd: &Command) -> Result<Outcome, String> {
        let outcome = decide(cmd)?;
        self.op_log
            .push(format!("{} {}", outcome.capability, outcome.digest));
        Ok(outcome)
    }

    /// The shared op-log, one line: `name digest`
    /// entries joined by `;`, in execution order.
    pub fn op_log(&self) -> String {
        self.op_log.join(";")
    }
}
