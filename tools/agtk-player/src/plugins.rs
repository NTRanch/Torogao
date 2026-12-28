//! Plugin seam — state container plus, since G-T21 (2026-12-28),
//! real plugin JavaScript execution through `crate::js` (Boa)
//! whenever a host is attached to the world.
//!
//! Worlds without a host (unit fixtures; a title directory whose
//! plugin files are absent) keep the counted seam: plugin
//! commands (type >= 1000), plugin conditions, and script
//! commands are tallied by the interpreter's exec/cond counters
//! and named in the run log, never silently dropped.
//!
//! With a host, the entry points below decode the command /
//! condition (plugin id and custom id from the type, payload
//! `customId` authoritative when present) and dispatch into the
//! realm; plugin internals live in `PluginState.internals`,
//! synced from the realm after every entry, exactly where the
//! save format persists them (scriptPluginInternals).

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
    /// Named JS refusals already logged (once per world).
    pub js_refusals: Vec<String>,
    /// Agtk.reset() requested during a JS entry; applied at the
    /// next frame boundary (resetting mid-dispatch would replace
    /// the instance table under the running program).
    pub js_reset_pending: bool,
}

fn note(w: &mut World, kind: i64, id: i64, what: &str) {
    if !w.plugins.logged_unported.contains(&(kind, id)) {
        w.plugins.logged_unported.push((kind, id));
        w.log_line(format!(
            "{what} {id} counted, not executed (no plugin JS engine)"
        ));
    }
}

/// Decode a plugin command/condition: (plugin id, custom id,
/// valueJson as a parsed array). Type encoding is
/// 1000 + 100*pluginId + (customId-1); the payload's customId
/// wins when present.
fn decode(ty: i64, payload: Option<&Json>) -> (i64, i64, Json) {
    let plugin_id = (ty - 1000) / 100;
    let mut custom_id = (ty - 1000) % 100 + 1;
    let mut value_json = Json::Arr(vec![]);
    if let Some(p) = payload {
        if let Some(c) = p.get("customId").and_then(|v| v.as_i64()) {
            custom_id = c;
        }
        if let Some(s) = p.get("valueJson").and_then(|v| v.as_str()) {
            value_json = crate::json::parse(s.as_bytes()).unwrap_or(Json::Arr(vec![]));
        }
    }
    (plugin_id, custom_id, value_json)
}

/// Plugin commands (type >= 1000): counted by the interpreter's
/// exec counter before dispatch.
pub fn exec_command(w: &mut World, idx: usize, cmd: &Cmd) -> Flow {
    if w.js.is_none() {
        note(w, 1, cmd.ty, "plugin command");
        return Flow::Next;
    }
    let (pid, cid, vj) = decode(cmd.ty, cmd.payload());
    let (object_id, instance_id, action_id) = {
        let i = &w.instances[idx];
        (i.object_id, i.uid as i64, i.action_id)
    };
    match crate::js::host_exec_command(w, pid, cid, &vj, object_id, instance_id, action_id, cmd.id)
    {
        1 => Flow::LoopR,
        3 => Flow::Break,
        // 0 Next; 2 Block — a block waits on a presentation effect
        // (a message window), which is instantaneous in the
        // transcript model; -1 is a logged refusal. All continue.
        _ => Flow::Next,
    }
}

/// Plugin conditions (type >= 1000): counted by the interpreter's
/// cond counter before evaluation; conservatively false without
/// a host.
pub fn eval_condition(w: &mut World, idx: usize, cond: &Cond) -> bool {
    if w.js.is_none() {
        note(w, 2, cond.ty, "plugin condition");
        return false;
    }
    let (pid, cid, vj) = decode(cond.ty, cond.payload());
    let (object_id, instance_id) = {
        let i = &w.instances[idx];
        (i.object_id, i.uid as i64)
    };
    crate::js::host_eval_condition(w, pid, cid, &vj, object_id, instance_id, cond.id)
}

/// Script command (type 50, inline JS): executed in the realm
/// with a host; counted without one.
pub fn exec_script(w: &mut World, _idx: usize, script: &str) -> Flow {
    if w.js.is_none() {
        note(w, 3, 50, "script command");
        return Flow::Next;
    }
    crate::js::host_exec_script(w, script);
    Flow::Next
}

/// Per-frame plugin hooks: apply a deferred Agtk.reset() first
/// (frame boundary), then run the plugins' update pass.
pub fn update_hooks(w: &mut World, dt: f64) {
    if w.plugins.js_reset_pending {
        w.plugins.js_reset_pending = false;
        w.reset_game();
        crate::js::reinit(w);
    }
    if w.js.is_some() {
        crate::js::host_update(w, dt);
    }
}
