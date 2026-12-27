//! Plugin seam — state container only.
//!
//! The estate cleanroom's plugin module executes AGTK plugin
//! JavaScript (the `Agtk` API surface) for the per-title build it
//! served. This fleet player does not carry a JS engine: plugin
//! state that the save format persists is held here verbatim, and
//! every plugin hook is a counted no-op — plugin commands
//! (type >= 1000), plugin conditions, and `custom`/script commands
//! are tallied by the interpreter's exec/cond counters and named in
//! the run log, never silently dropped. Porting the JS engine is a
//! named follow-on, commissioned only if a title's checkpoint path
//! executes plugin code that changes state.

use crate::interp::{Flow, World};
use crate::json::Json;
use crate::project::{Cmd, Cond};
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct PluginState {
    /// Per-plugin internal data (serialised into the save's
    /// scriptPluginInternals, as the engine does).
    pub internals: HashMap<i64, Json>,
    /// Dialogue-family "message has ended" flags, per plugin id.
    pub message_ended: HashMap<i64, bool>,
    /// Show Choices results: (object id, instance uid) -> index.
    pub choice_selected: HashMap<(i64, u64), i64>,
    pub minimap_shown: bool,
    pub minimap_visited: Vec<i64>,
    pub hidden_layers: Vec<i64>,
    /// LocalStorage stand-in (populated from save data when present).
    pub local_store: HashMap<String, f64>,
    /// One-shot log guards for unported pairs.
    pub logged_unported: Vec<(i64, i64)>,
}

fn note(w: &mut World, kind: i64, id: i64, what: &str) {
    if !w.plugins.logged_unported.contains(&(kind, id)) {
        w.plugins.logged_unported.push((kind, id));
        w.log_line(format!(
            "{what} {id} counted, not executed (no plugin JS engine)"
        ));
    }
}

/// Plugin commands (type >= 1000): counted by the interpreter's
/// exec counter before dispatch; named once here.
pub fn exec_command(w: &mut World, _idx: usize, cmd: &Cmd) -> Flow {
    note(w, 1, cmd.ty, "plugin command");
    Flow::Next
}

/// Plugin conditions (type >= 1000): counted by the interpreter's
/// cond counter before evaluation; conservatively false.
pub fn eval_condition(w: &mut World, _idx: usize, cond: &Cond) -> bool {
    note(w, 2, cond.ty, "plugin condition");
    false
}

/// Script command (type 50, inline JS): counted, not executed.
pub fn exec_script(w: &mut World, _idx: usize, _script: &str) -> Flow {
    note(w, 3, 50, "script command");
    Flow::Next
}

/// Per-frame plugin hooks: nothing to run without the JS engine.
pub fn update_hooks(_w: &mut World, _dt: f64) {}
