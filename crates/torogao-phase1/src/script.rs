//! The scripted-task language shared by all three
//! faces: one line, one named command. This is what
//! makes surface parity testable — the same script
//! drives the headless face, the TUI, and the GUI
//! shell, and the outputs must agree byte for byte
//! (DESIGN §3.2).
//!
//! Lines:
//!   capabilities            -> the capability census line
//!   oplog                   -> the stack's op-log line
//!   spec.validate <json>    -> execute on the stack
//!   blend.compile <json>
//!   ik.solve <json>
//!   register.check <json>
//! Blank lines and `#` comments are skipped.

use crate::core::{CAPABILITIES, Command, CommandStack};

fn command_for(head: &str, payload: &str) -> Option<Command> {
    match head {
        "spec.validate" => Some(Command::SpecValidate(payload.to_string())),
        "blend.compile" => Some(Command::BlendCompile(payload.to_string())),
        "ik.solve" => Some(Command::IkSolve(payload.to_string())),
        "register.check" => Some(Command::RegisterCheck(payload.to_string())),
        _ => None,
    }
}

/// Run one script line against the stack. `None` for
/// skipped lines; otherwise the line's output (or its
/// refusal/error text as an `Err`).
pub fn run_line(stack: &mut CommandStack, line: &str) -> Option<Result<String, String>> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    if line == "capabilities" {
        return Some(Ok(CAPABILITIES.join(",")));
    }
    if line == "oplog" {
        return Some(Ok(stack.op_log()));
    }
    let (head, payload) = match line.split_once(char::is_whitespace) {
        Some((h, p)) => (h, p.trim()),
        None => (line, ""),
    };
    match command_for(head, payload) {
        Some(cmd) => Some(stack.execute(&cmd).map(|o| o.line)),
        None => Some(Err(format!("unknown command: {head}"))),
    }
}

/// Run a whole script, collecting every line's result
/// in order.
pub fn run_script(stack: &mut CommandStack, script: &str) -> Vec<Result<String, String>> {
    script
        .lines()
        .filter_map(|line| run_line(stack, line))
        .collect()
}
