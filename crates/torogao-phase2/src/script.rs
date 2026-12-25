//! The scripted-task language shared by all faces of
//! the Phase 2 editor: one line, one named command.
//! The same script drives the code face, the CLI, the
//! TUI, the GUI, and (as tool calls) the MCP face, and
//! the outputs must agree byte for byte (DESIGN §3.2).
//!
//! Lines:
//!   capabilities            -> the capability census line
//!   oplog                   -> the stack's op-log line
//!   doc.new <json>          -> execute on the stack
//!   rig.variant <json>
//!   gizmo.move <json>
//!   weights.paint <json>
//!   corrective.author <json>
//!   ik.author <json>
//!   blend.retime <json>
//!   register.bind <json>
//!   doc.undo | doc.redo | doc.export | viewport.describe
//! Blank lines and `#` comments are skipped.

use crate::core::{CAPABILITIES, Command, EditorStack};

/// Run one script line against the stack. `None` for
/// skipped lines; otherwise the line's output (or its
/// refusal/error text as an `Err`).
pub fn run_line(stack: &mut EditorStack, line: &str) -> Option<Result<String, String>> {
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
    match Command::from_name_payload(head, payload) {
        Ok(cmd) => Some(
            stack
                .execute(&cmd)
                .map(|o| o.line)
                .map_err(|r| r.to_string()),
        ),
        Err(e) => Some(Err(e)),
    }
}

/// Run a whole script, collecting every line's result
/// in order.
pub fn run_script(stack: &mut EditorStack, script: &str) -> Vec<Result<String, String>> {
    script
        .lines()
        .filter_map(|line| run_line(stack, line))
        .collect()
}
