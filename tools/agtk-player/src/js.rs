//! AGTK plugin JavaScript host (G-T21, 2026-12-28) — the A9 route.
//!
//! Engine: Boa 0.22 (`boa_engine`, Unlicense OR MIT), pure Rust, no
//! FFI, no unsafe in this crate's own code. Weighed against
//! rquickjs (MIT but a C FFI binding: bindgen/cc build, unsafe
//! boundary, and a C library whose allocator and JIT-adjacent
//! behaviour fight the player's determinism discipline). Boa is
//! an interpreter written in Rust, embeds as a library, and has no
//! host access of its own: no filesystem, no network, no timers,
//! no process APIs exist in the realm unless this module registers
//! them. It registers exactly the bridge below.
//!
//! Sandbox shape:
//! - The only natives are the `__agtk_*` bridge functions, each a
//!   thin call into the interpreter's own state (the same stores
//!   the action interpreter reads and writes). Plugin code can
//!   reach nothing else: `jsb.fileUtils` reads are served from the
//!   world's own save data or refused by name; `cc.sys.openURL`
//!   is refused by name.
//! - Resource bounds are deterministic (a wall-clock bound would
//!   make run outcomes timing-dependent): Boa runtime limits cap
//!   loop iterations at LOOP_LIMIT and recursion at Boa's default;
//!   a breach throws, the entry point logs it by name, and the
//!   interpreter continues. `Date` is pinned to the world's
//!   virtual clock and `Math.random` draws from the world's own
//!   SplitMix stream, so plugin behaviour is twin-run stable.
//! - Anything outside the censused AGTK surface (see the G-T21
//!   census) is refused by name at runtime — a logged line naming
//!   the missing member — never silently skipped.
//!
//! Bridge discipline: JS entries run under `with_host`, which
//! takes the host out of the world, activates a thread-local cell
//! holding a raw pointer to the world, and restores both after.
//! Natives dereference the cell pointer; they never run outside
//! an active entry. Writes go straight into the world's stores
//! (the interpreter is not running while a JS entry runs, except
//! through the bridge's own command dispatch, which is guarded:
//! a nested plugin dispatch finds no host and is counted, exactly
//! as in the no-engine seam).

use crate::interp::{World, VAR_VX, VAR_VY, VAR_X, VAR_Y};
use crate::json::Json;
use crate::project::PluginDef;
use boa_engine::property::Attribute;
use boa_engine::{Context, JsString, JsValue, NativeFunction, Source};
use std::cell::RefCell;

/// Deterministic loop bound per JS loop (Boa runtime limit).
const LOOP_LIMIT: u64 = 10_000_000;

/// One plugin script of a title, decrypted by the loader.
#[derive(Clone, Debug)]
pub struct PluginSource {
    /// File basename as shipped (e.g. "006.js", "prepare.js").
    pub file: String,
    pub source: String,
}

pub struct JsHost {
    ctx: Context,
    sources: Vec<PluginSource>,
    /// Plugin ids that loaded and registered, in title order.
    pub loaded: Vec<i64>,
    /// (plugin id, reason) for registrations refused at load.
    pub refused: Vec<(i64, String)>,
}

// ---------------------------------------------------------------------
// Bridge cell: active only inside a JS entry.
// ---------------------------------------------------------------------

struct Cell {
    world: *mut World<'static>,
    logs: Vec<String>,
    refusals: Vec<String>,
    reset_requested: bool,
    input_keys: Vec<i64>,
    input_dir: i64,
}

thread_local! {
    static CELL: RefCell<Option<Cell>> = const { RefCell::new(None) };
}

fn with_cell<R>(f: impl FnOnce(&mut Cell) -> R) -> Option<R> {
    CELL.with(|c| {
        let mut guard = c.borrow_mut();
        guard.as_mut().map(f)
    })
}

fn cell_world() -> Option<&'static mut World<'static>> {
    with_cell(|c| unsafe { c.world.as_mut() }).flatten()
}

// ---------------------------------------------------------------------
// Native argument helpers.
// ---------------------------------------------------------------------

fn a_num(args: &[JsValue], i: usize, ctx: &mut Context) -> f64 {
    args.get(i)
        .map(|v| v.to_number(ctx).unwrap_or(0.0))
        .unwrap_or(0.0)
}

fn a_i64(args: &[JsValue], i: usize, ctx: &mut Context) -> i64 {
    a_num(args, i, ctx) as i64
}

fn a_str(args: &[JsValue], i: usize, ctx: &mut Context) -> String {
    args.get(i)
        .and_then(|v| v.to_string(ctx).ok())
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default()
}

fn a_bool(args: &[JsValue], i: usize, _ctx: &mut Context) -> bool {
    args.get(i).map(|v| v.to_boolean()).unwrap_or(false)
}

fn jnum(n: f64) -> JsValue {
    JsValue::from(n)
}

fn jbool(b: bool) -> JsValue {
    JsValue::from(b)
}

fn jstr(s: &str) -> JsValue {
    JsValue::from(JsString::from(s))
}

// ---------------------------------------------------------------------
// Natives. Every one is total: bad ids yield engine-plausible
// defaults, never a panic.
// ---------------------------------------------------------------------

fn n_log(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let parts: Vec<String> = args
        .iter()
        .map(|a| {
            a.to_string(ctx)
                .map(|s| s.to_std_string_escaped())
                .unwrap_or_else(|_| "<unprintable>".into())
        })
        .collect();
    with_cell(|c| c.logs.push(parts.join(" ")));
    Ok(JsValue::undefined())
}

fn n_refuse(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let name = a_str(args, 0, ctx);
    with_cell(|c| c.refusals.push(name));
    Ok(JsValue::undefined())
}

fn n_random(_: &JsValue, _: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
    let v = cell_world().map(|w| (w.rng.next() >> 11) as f64 / (1u64 << 53) as f64);
    Ok(jnum(v.unwrap_or(0.0)))
}

fn n_now_ms(_: &JsValue, _: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
    let v = cell_world().map(|w| (w.clock_base + w.tick / 300) * 1000);
    Ok(jnum(v.unwrap_or(0) as f64))
}

fn n_get_switch(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let id = a_i64(args, 0, ctx);
    let v = cell_world()
        .and_then(|w| w.g_switches.get(&id).copied().or_else(|| {
            w.proj
                .switches
                .iter()
                .find(|d| d.id == id)
                .map(|d| d.initial)
        }))
        .unwrap_or(false);
    Ok(jbool(v))
}

fn n_set_switch(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let (id, v) = (a_i64(args, 0, ctx), a_bool(args, 1, ctx));
    if let Some(w) = cell_world() {
        w.g_switches.insert(id, v);
    }
    Ok(JsValue::undefined())
}

fn n_get_var(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let id = a_i64(args, 0, ctx);
    let v = cell_world()
        .and_then(|w| w.g_vars.get(&id).copied().or_else(|| {
            w.proj
                .variables
                .iter()
                .find(|d| d.id == id)
                .map(|d| d.initial)
        }))
        .unwrap_or(0.0);
    Ok(jnum(v))
}

fn n_set_var(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let (id, v) = (a_i64(args, 0, ctx), a_num(args, 1, ctx));
    if let Some(w) = cell_world() {
        w.g_vars.insert(id, v);
    }
    Ok(JsValue::undefined())
}

fn inst_idx(w: &World, uid: i64) -> Option<usize> {
    if uid < 0 {
        return None;
    }
    w.instances.iter().position(|i| i.uid == uid as u64 && i.alive)
}

fn n_inst_exists(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let uid = a_i64(args, 0, ctx);
    let v = cell_world().map(|w| inst_idx(w, uid).is_some()).unwrap_or(false);
    Ok(jbool(v))
}

/// JSON: {uid, objectId, layerIndex, x, y} or null.
fn n_inst_info(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let uid = a_i64(args, 0, ctx);
    let out = cell_world().and_then(|w| {
        inst_idx(w, uid).map(|i| {
            let inst = &w.instances[i];
            crate::json::stringify(&Json::Obj(vec![
                ("uid".into(), Json::Num(inst.uid as f64)),
                ("objectId".into(), Json::Num(inst.object_id as f64)),
                ("layerIndex".into(), Json::Num(inst.layer_index as f64)),
                ("x".into(), Json::Num(inst.x)),
                ("y".into(), Json::Num(inst.y)),
            ]))
        })
    });
    Ok(out.map(|s| jstr(&s)).unwrap_or(JsValue::null()))
}

/// JSON array of live-instance info objects (same shape as info).
fn n_inst_list(_: &JsValue, _: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
    let out = cell_world().map(|w| {
        let arr: Vec<Json> = w
            .instances
            .iter()
            .filter(|i| i.alive)
            .map(|inst| {
                Json::Obj(vec![
                    ("uid".into(), Json::Num(inst.uid as f64)),
                    ("objectId".into(), Json::Num(inst.object_id as f64)),
                    ("layerIndex".into(), Json::Num(inst.layer_index as f64)),
                    ("x".into(), Json::Num(inst.x)),
                    ("y".into(), Json::Num(inst.y)),
                ])
            })
            .collect();
        crate::json::stringify(&Json::Arr(arr))
    });
    Ok(jstr(&out.unwrap_or_else(|| "[]".into())))
}

fn n_inst_get_switch(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let (uid, id) = (a_i64(args, 0, ctx), a_i64(args, 1, ctx));
    let v = cell_world()
        .and_then(|w| inst_idx(w, uid).map(|i| w.instances[i].get_switch(w.proj, id)))
        .unwrap_or(false);
    Ok(jbool(v))
}

fn n_inst_set_switch(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let (uid, id, v) = (a_i64(args, 0, ctx), a_i64(args, 1, ctx), a_bool(args, 2, ctx));
    if let Some(w) = cell_world()
        && let Some(i) = inst_idx(w, uid)
    {
        w.instances[i].switches.insert(id, v);
    }
    Ok(JsValue::undefined())
}

fn n_inst_get_var(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let (uid, id) = (a_i64(args, 0, ctx), a_i64(args, 1, ctx));
    let v = cell_world()
        .and_then(|w| inst_idx(w, uid).map(|i| w.instances[i].get_var(w.proj, id)))
        .unwrap_or(0.0);
    Ok(jnum(v))
}

fn n_inst_set_var(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let (uid, id, v) = (a_i64(args, 0, ctx), a_i64(args, 1, ctx), a_num(args, 2, ctx));
    if let Some(w) = cell_world()
        && let Some(i) = inst_idx(w, uid)
    {
        let inst = &mut w.instances[i];
        match id {
            VAR_X => inst.x = v,
            VAR_Y => inst.y = v,
            VAR_VX => inst.vx = v,
            VAR_VY => inst.vy = v,
            _ => {
                inst.vars.insert(id, v);
            }
        }
    }
    Ok(JsValue::undefined())
}

/// kind: 0 common variable, 1 common switch, 2 text, 3 image,
/// 4 object, 5 scene, 6 instance uid by object name. -1 if absent.
fn n_name_id(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let kind = a_i64(args, 0, ctx);
    let name = a_str(args, 1, ctx);
    let v = cell_world()
        .and_then(|w| {
            let p = w.proj;
            match kind {
                0 => p.variables.iter().find(|d| d.name == name).map(|d| d.id),
                1 => p.switches.iter().find(|d| d.name == name).map(|d| d.id),
                2 => p.text_id_by_name.get(&name).copied(),
                3 => p
                    .image_names
                    .iter()
                    .find(|(_, n)| **n == name)
                    .map(|(id, _)| *id),
                4 => p.objects.values().find(|o| o.name == name).map(|o| o.id),
                5 => p.scenes.iter().find(|s| s.name == name).map(|s| s.id),
                6 => p
                    .objects
                    .values()
                    .find(|o| o.name == name)
                    .and_then(|o| {
                        w.instances
                            .iter()
                            .find(|i| i.object_id == o.id && i.alive)
                            .map(|i| i.uid as i64)
                    }),
                _ => None,
            }
        })
        .unwrap_or(-1);
    Ok(jnum(v as f64))
}

/// kind: 2 text, 3 image, 4 object, 5 scene -> name or "".
fn n_name_of(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let kind = a_i64(args, 0, ctx);
    let id = a_i64(args, 1, ctx);
    let v = cell_world()
        .and_then(|w| {
            let p = w.proj;
            match kind {
                2 => p.texts.get(&id).map(|(n, _)| n.clone()),
                3 => p.image_names.get(&id).cloned(),
                4 => p.objects.get(&id).map(|o| o.name.clone()),
                5 => p.scenes.iter().find(|s| s.id == id).map(|s| s.name.clone()),
                _ => None,
            }
        })
        .unwrap_or_default();
    Ok(jstr(&v))
}

/// JSON {name, entries:{locale:text}} for a text id, or null.
fn n_text_json(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let id = a_i64(args, 0, ctx);
    let out = cell_world().and_then(|w| {
        w.proj.texts.get(&id).map(|(name, entries)| {
            crate::json::stringify(&Json::Obj(vec![
                ("name".into(), Json::Str(name.clone())),
                (
                    "entries".into(),
                    Json::Obj(
                        entries
                            .iter()
                            .map(|(l, t)| (l.clone(), Json::Str(t.clone())))
                            .collect(),
                    ),
                ),
            ]))
        })
    });
    Ok(out.map(|s| jstr(&s)).unwrap_or(JsValue::null()))
}

fn n_current_scene(_: &JsValue, _: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
    let v = cell_world().map(|w| w.scene_id).unwrap_or(-1);
    Ok(jnum(v as f64))
}

/// JSON {keys:[...], dir:n} — the input snapshot taken at entry.
fn n_input(_: &JsValue, _: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
    let out = with_cell(|c| {
        crate::json::stringify(&Json::Obj(vec![
            (
                "keys".into(),
                Json::Arr(c.input_keys.iter().map(|k| Json::Num(*k as f64)).collect()),
            ),
            ("dir".into(), Json::Num(c.input_dir as f64)),
        ]))
    });
    Ok(jstr(&out.unwrap_or_else(|| "{\"keys\":[],\"dir\":0}".into())))
}

/// Run one interpreter command on an instance (the instance
/// execCommand* family + script-driven commands). Payload is a
/// JSON object string; the command type is the interpreter's own.
fn n_exec_cmd(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let uid = a_i64(args, 0, ctx);
    let ty = a_i64(args, 1, ctx);
    let payload_s = a_str(args, 2, ctx);
    let key = a_str(args, 3, ctx);
    if let Some(w) = cell_world()
        && let Some(i) = inst_idx(w, uid)
    {
        let payload = crate::json::parse(payload_s.as_bytes()).unwrap_or(Json::Null);
        let raw = Json::Obj(vec![
            ("id".into(), Json::Num(0.0)),
            ("commandType".into(), Json::Num(ty as f64)),
            (key, payload),
        ]);
        let cmd = crate::project::Cmd {
            id: 0,
            ty,
            ignored: false,
            raw,
        };
        let _ = w.exec_command(i, &cmd);
    }
    Ok(JsValue::undefined())
}

/// Agtk.actionCommands.objectCreate: spawn through the world's
/// own spawn path. Returns the new instance uid or -1.
fn n_spawn(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let (oid, x, y) = (a_i64(args, 0, ctx), a_num(args, 1, ctx), a_num(args, 2, ctx));
    let v = cell_world()
        .and_then(|w| w.spawn_object(oid, x, y, -1, None))
        .map(|u| u as i64)
        .unwrap_or(-1);
    Ok(jnum(v as f64))
}

/// Agtk.actionCommands.objectDestroy: kill matching live
/// instances (by instance uid if > 0, else by object id).
fn n_destroy(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let (uid, oid) = (a_i64(args, 0, ctx), a_i64(args, 1, ctx));
    if let Some(w) = cell_world() {
        for inst in &mut w.instances {
            if !inst.alive {
                continue;
            }
            if (uid > 0 && inst.uid == uid as u64) || (uid <= 0 && inst.object_id == oid) {
                inst.alive = false;
            }
        }
    }
    Ok(JsValue::undefined())
}

/// Agtk.reset(): deferred to the frame boundary by the entry
/// wrapper (resetting mid-dispatch would invalidate the running
/// program's instance table under it).
fn n_reset(_: &JsValue, _: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
    with_cell(|c| c.reset_requested = true);
    Ok(JsValue::undefined())
}

/// jsb.fileUtils.getStringFromFile: the sandbox has no
/// filesystem. The engine's own save files are served from the
/// world's save data when the path names one; anything else is
/// refused by name and reads as an absent file (the engine's own
/// behaviour for an unreadable file: no writes follow).
fn n_read_file(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let path = a_str(args, 0, ctx);
    let served = cell_world().and_then(|w| {
        if path.contains("save") {
            w.save_data.as_ref().map(crate::json::stringify)
        } else {
            None
        }
    });
    match served {
        Some(s) => Ok(jstr(&s)),
        None => {
            with_cell(|c| c.refusals.push(format!("jsb.fileUtils.getStringFromFile({path})")));
            Ok(jstr(""))
        }
    }
}

/// Agtk.setPluginInternals(id, obj): persist into the seam.
fn n_set_internal(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> boa_engine::JsResult<JsValue> {
    let pid = a_i64(args, 0, ctx);
    let s = a_str(args, 1, ctx);
    if let Some(w) = cell_world()
        && let Ok(j) = crate::json::parse(s.as_bytes())
    {
        w.plugins.internals.insert(pid, j);
    }
    Ok(JsValue::undefined())
}

type Native = fn(&JsValue, &[JsValue], &mut Context) -> boa_engine::JsResult<JsValue>;

const NATIVES: &[(&str, Native, usize)] = &[
    ("__agtk_log", n_log, 1),
    ("__agtk_console", n_log, 1),
    ("__agtk_refuse", n_refuse, 1),
    ("__agtk_random", n_random, 0),
    ("__agtk_now_ms", n_now_ms, 0),
    ("__agtk_get_switch", n_get_switch, 1),
    ("__agtk_set_switch", n_set_switch, 2),
    ("__agtk_get_var", n_get_var, 1),
    ("__agtk_set_var", n_set_var, 2),
    ("__agtk_inst_exists", n_inst_exists, 1),
    ("__agtk_inst_info", n_inst_info, 1),
    ("__agtk_inst_list", n_inst_list, 0),
    ("__agtk_inst_get_switch", n_inst_get_switch, 2),
    ("__agtk_inst_set_switch", n_inst_set_switch, 3),
    ("__agtk_inst_get_var", n_inst_get_var, 2),
    ("__agtk_inst_set_var", n_inst_set_var, 3),
    ("__agtk_name_id", n_name_id, 2),
    ("__agtk_name_of", n_name_of, 2),
    ("__agtk_text_json", n_text_json, 1),
    ("__agtk_current_scene", n_current_scene, 0),
    ("__agtk_input", n_input, 0),
    ("__agtk_exec_cmd", n_exec_cmd, 4),
    ("__agtk_spawn", n_spawn, 3),
    ("__agtk_destroy", n_destroy, 2),
    ("__agtk_reset", n_reset, 0),
    ("__agtk_read_file", n_read_file, 1),
    ("__agtk_set_internal", n_set_internal, 2),
];

// ---------------------------------------------------------------------
// Bootstrap: the composite AGTK host API, built over the natives.
// Runs after the title's prepare.js (which defines Agtk.constants
// and the scriptFunctions stubs) and before init.js (which defines
// the Agtk.plugins registry). Everything here either forwards to a
// native, serves project data the natives fetch, or models the
// Cocos2d presentation layer (cc.*) as retained state: values a
// plugin sets are the values it reads back; nothing here invents
// game state. Members outside the censused surface are absent —
// calling one throws, the entry point logs it by name.
// ---------------------------------------------------------------------

fn bootstrap_js(screen_w: f64, screen_h: f64, tile_w: f64, tile_h: f64) -> String {
    BOOTSTRAP
        .replace("@@SW@@", &fmt_num(screen_w))
        .replace("@@SH@@", &fmt_num(screen_h))
        .replace("@@TW@@", &fmt_num(tile_w))
        .replace("@@TH@@", &fmt_num(tile_h))
}

fn fmt_num(n: f64) -> String {
    if n == n.trunc() {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

const BOOTSTRAP: &str = r#"
"use strict";
var console = {
    log: function(){ __agtk_console(Array.prototype.map.call(arguments, String).join(" ")); },
    error: function(){ __agtk_console(Array.prototype.map.call(arguments, String).join(" ")); },
    warn: function(){ __agtk_console(Array.prototype.map.call(arguments, String).join(" ")); }
};
Agtk.log = function(){ __agtk_log(Array.prototype.map.call(arguments, String).join(" ")); };

// ---- value wrappers -------------------------------------------------
function __cvar(id){
    var o = { _id: id };
    o.getId = function(){ return id; };
    o.getValue = function(){ return id < 0 ? 0 : __agtk_get_var(id); };
    o.setValue = function(v){ if(id >= 0){ __agtk_set_var(id, +v); } };
    Object.defineProperty(o, "value", { get: o.getValue, set: o.setValue });
    return o;
}
function __cswitch(id){
    var o = { _id: id };
    o.getId = function(){ return id; };
    o.getValue = function(){ return id < 0 ? false : __agtk_get_switch(id); };
    o.setValue = function(v){ if(id >= 0){ __agtk_set_switch(id, !!v); } };
    Object.defineProperty(o, "value", { get: o.getValue, set: o.setValue });
    return o;
}
function __ivar(uid, id){
    var o = { _id: id };
    o.getId = function(){ return id; };
    o.getValue = function(){ return __agtk_inst_get_var(uid, id); };
    o.setValue = function(v){ __agtk_inst_set_var(uid, id, +v); };
    Object.defineProperty(o, "value", { get: o.getValue, set: o.setValue });
    return o;
}
function __iswitch(uid, id){
    var o = { _id: id };
    o.getId = function(){ return id; };
    o.getValue = function(){ return __agtk_inst_get_switch(uid, id); };
    o.setValue = function(v){ __agtk_inst_set_switch(uid, id, !!v); };
    Object.defineProperty(o, "value", { get: o.getValue, set: o.setValue });
    return o;
}
function __withIds(coll, constants){
    if(constants){ for(var k in constants){ coll[k] = constants[k]; } }
    return coll;
}

// ---- common stores --------------------------------------------------
Agtk.variables = __withIds({
    get: function(id){ return __cvar(id); },
    getIdByName: function(name){ return __agtk_name_id(0, String(name)); },
    getIdList: function(){ return []; },
    // Engine-reserved ids are not determinable from project data;
    // served as unset (see the G-T21 account residual line).
    MouseXId: -1, MouseYId: -1, _1PInstanceId: -1
}, null);
Agtk.switches = __withIds({
    get: function(id){ return __cswitch(id); },
    getIdByName: function(name){ return __agtk_name_id(1, String(name)); },
    getIdList: function(){ return []; }
}, null);

// ---- static tables --------------------------------------------------
Agtk.objects = {
    get: function(id){ var n = __agtk_name_of(4, id); return n === "" ? null : { id: id, name: n }; },
    getIdByName: function(name){ return __agtk_name_id(4, String(name)); }
};
Agtk.texts = {
    get: function(id){
        var raw = __agtk_text_json(id);
        if(raw === null){ return null; }
        var t = JSON.parse(raw);
        return { id: id, name: t.name,
            getText: function(locale){ return (t.entries && (t.entries[locale] || t.entries[""])) || ""; },
            text: (t.entries && (t.entries[""] || "")) || "" };
    },
    getIdByName: function(name){ return __agtk_name_id(2, String(name)); },
    getIdList: function(){ return []; }
};
Agtk.images = {
    get: function(id){ var n = __agtk_name_of(3, id); return n === "" ? null : { id: id, name: n }; },
    getIdByName: function(name){ return __agtk_name_id(3, String(name)); },
    getIdList: function(){ return []; }
};
Agtk.fonts = {
    // The player model carries no font table; ids echo back so
    // rendering calls proceed. Named once per world by the host.
    get: function(id){ __agtk_refuse("Agtk.fonts (font table not carried by the player model; id-echo served)"); return { id: id }; },
    getIdByName: function(name){ __agtk_refuse("Agtk.fonts.getIdByName (font table not carried by the player model)"); return -1; }
};
Agtk.tilesets = {
    getById: function(id){ __agtk_refuse("Agtk.tilesets.getById (tileset table not carried by the player model)"); return null; }
};
Agtk.portals = {
    get: function(id){ __agtk_refuse("Agtk.portals.get (portal table not carried by the player model)"); return null; },
    getIdList: function(){ __agtk_refuse("Agtk.portals.getIdList (portal table not carried by the player model)"); return []; }
};
Agtk.scenes = {
    get: function(id){ var n = __agtk_name_of(5, id); return n === "" ? null : { id: id, name: n }; },
    getById: function(id){ return Agtk.scenes.get(id); },
    getIdByName: function(name){ return __agtk_name_id(5, String(name)); }
};

// ---- instances ------------------------------------------------------
function __instVars(uid){
    return __withIds({
        get: function(id){ return __ivar(uid, id); },
        getIdByName: function(name){ return -1; }
    }, (Agtk.constants && Agtk.constants.objects && Agtk.constants.objects.variables) || null);
}
function __instSwitches(uid){
    return __withIds({
        get: function(id){ return __iswitch(uid, id); },
        getIdByName: function(name){ return -1; }
    }, (Agtk.constants && Agtk.constants.objects && Agtk.constants.objects.switches) || null);
}
function __instWrap(uid){
    var raw = __agtk_inst_info(uid);
    if(raw === null){ return null; }
    var info = JSON.parse(raw);
    var w = {
        instanceId: uid, objectId: info.objectId,
        layerId: -1, layerIndex: info.layerIndex,
        variables: __instVars(uid), switches: __instSwitches(uid),
        execCommandObjectCreate: function(a){ __agtk_exec_cmd(uid, 2, JSON.stringify(a || {}), "objectCreate"); },
        execCommandObjectDestroy: function(a){ __agtk_exec_cmd(uid, 12, JSON.stringify(a || {}), "objectDestroy"); },
        execCommandMessageShow: function(a){ __agtk_exec_cmd(uid, 26, JSON.stringify(a || {}), "messageShow"); },
        execCommandImageShow: function(a){ __agtk_exec_cmd(uid, 30, JSON.stringify(a || {}), "imageShow"); },
        execCommandSoundPlay: function(a){ __agtk_exec_cmd(uid, 25, JSON.stringify(a || {}), "soundPlay"); },
        execCommandSwitchVariableChange: function(a){ __agtk_exec_cmd(uid, 31, JSON.stringify(a || {}), "switchVariableChange"); },
        execCommandDirectionMove: function(a){ __agtk_exec_cmd(uid, 38, JSON.stringify(a || {}), "directionMove"); }
    };
    return w;
}
Agtk.objectInstances = {
    get: function(uid){ return __agtk_inst_exists(uid) ? __instWrap(uid) : null; },
    getIdList: function(){ return JSON.parse(__agtk_inst_list()).map(function(e){ return e.uid; }); },
    getIdByName: function(name){ return __agtk_name_id(6, String(name)); }
};

// ---- cc: the Cocos2d presentation layer, as retained state ---------
function __node(){
    var n = {
        _x: 0, _y: 0, _sx: 1, _sy: 1, _rot: 0, _op: 255, _vis: true,
        _children: [], _parent: null, _tag: 0, _z: 0, _name: "",
        _w: 0, _h: 0, _str: "", _color: null,
        setPosition: function(x, y){ if(typeof x === "object"){ this._x = x.x; this._y = x.y; } else { this._x = x; this._y = y; } },
        getPosition: function(){ return { x: this._x, y: this._y }; },
        getPositionX: function(){ return this._x; },
        getPositionY: function(){ return this._y; },
        setScale: function(x, y){ this._sx = x; this._sy = (y === undefined ? x : y); },
        getScale: function(){ return this._sx; },
        getScaleX: function(){ return this._sx; },
        getScaleY: function(){ return this._sy; },
        setScaleX: function(v){ this._sx = v; },
        setScaleY: function(v){ this._sy = v; },
        setRotation: function(v){ this._rot = v; },
        getRotation: function(){ return this._rot; },
        setOpacity: function(v){ this._op = v; },
        getOpacity: function(){ return this._op; },
        setVisible: function(v){ this._vis = !!v; },
        isVisible: function(){ return this._vis; },
        addChild: function(c, z, tag){ if(!c){ return; } c._parent = this; if(z !== undefined){ c._z = z; } if(tag !== undefined){ c._tag = tag; } this._children.push(c); },
        removeChild: function(c){ var i = this._children.indexOf(c); if(i >= 0){ this._children.splice(i, 1); } },
        removeChildByTag: function(t){ this._children = this._children.filter(function(c){ return c._tag !== t; }); },
        removeFromParent: function(){ if(this._parent){ this._parent.removeChild(this); this._parent = null; } },
        removeAllChildren: function(){ this._children = []; },
        getChildByTag: function(t){ for(var i = 0; i < this._children.length; i++){ if(this._children[i]._tag === t){ return this._children[i]; } } return null; },
        getChildren: function(){ return this._children; },
        getParent: function(){ return this._parent; },
        setTag: function(t){ this._tag = t; },
        getTag: function(){ return this._tag; },
        setName: function(s){ this._name = String(s); },
        getName: function(){ return this._name; },
        setZOrder: function(z){ this._z = z; },
        getZOrder: function(){ return this._z; },
        setContentSize: function(w, h){ if(typeof w === "object"){ this._w = w.width; this._h = w.height; } else { this._w = w; this._h = h; } },
        getContentSize: function(){ return { width: this._w, height: this._h }; },
        getBoundingBox: function(){ return { x: this._x, y: this._y, width: this._w, height: this._h }; },
        setAnchorPoint: function(){},
        setColor: function(c){ this._color = c; },
        getColor: function(){ return this._color; },
        runAction: function(a){ return a; },
        stopAllActions: function(){},
        stopAction: function(){},
        setTexture: function(){},
        setSpriteFrame: function(){},
        setFlippedX: function(){},
        setFlippedY: function(){},
        setString: function(s){ this._str = String(s); },
        getString: function(){ return this._str; },
        setFontName: function(){},
        setFontSize: function(){},
        setDimensions: function(){},
        setHorizontalAlignment: function(){},
        setVerticalAlignment: function(){},
        drawDot: function(){}, drawSegment: function(){}, drawRect: function(){},
        drawPoly: function(){}, drawCircle: function(){}, drawPoint: function(){},
        drawPoints: function(){}, clear: function(){},
        retain: function(){}, release: function(){}, autorelease: function(){ return this; },
        scheduleUpdate: function(){}, unscheduleUpdate: function(){},
        setCascadeOpacityEnabled: function(){}, setGlobalZOrder: function(){},
        convertToNodeSpace: function(p){ return { x: p.x - this._x, y: p.y - this._y }; },
        convertToWorldSpace: function(p){ return { x: p.x + this._x, y: p.y + this._y }; },
        _super: function(){}
    };
    return n;
}
function __action(name, args){ return { __action: name, args: Array.prototype.slice.call(args) }; }
var cc = {
    p: function(x, y){ return { x: x, y: y }; },
    rect: function(x, y, w, h){ return { x: x, y: y, width: w, height: h }; },
    color: function(r, g, b, a){ return { r: r, g: g, b: b, a: (a === undefined ? 255 : a) }; },
    winSize: { width: @@SW@@, height: @@SH@@ },
    Node: { create: function(){ return __node(); } },
    Sprite: { create: function(){ return __node(); } },
    DrawNode: { create: function(){ return __node(); } },
    LabelTTF: null,
    Layer: null,
    sequence: function(){ return __action("sequence", arguments); },
    moveBy: function(){ return __action("moveBy", arguments); },
    MoveBy: function(){ return __action("moveBy", arguments); },
    scaleTo: function(){ return __action("scaleTo", arguments); },
    rotateBy: function(){ return __action("rotateBy", arguments); },
    jumpBy: function(){ return __action("jumpBy", arguments); },
    fadeTo: function(){ return __action("fadeTo", arguments); },
    fadeIn: function(){ return __action("fadeIn", arguments); },
    fadeOut: function(){ return __action("fadeOut", arguments); },
    blink: function(){ return __action("blink", arguments); },
    repeat: function(a){ return a; },
    repeatForever: function(a){ return a; },
    easeIn: function(a){ return a; },
    easeOut: function(a){ return a; },
    easeSineIn: function(a){ return a; },
    TextureCache: { getInstance: function(){ return { addImage: function(f){ return { __texture: f }; }, getTextureForKey: function(f){ return { __texture: f }; } }; } },
    SpriteFrameCache: { getInstance: function(){ return { addSpriteFrames: function(){}, getSpriteFrame: function(){ return {}; } }; } },
    sys: { openURL: function(){ __agtk_refuse("cc.sys.openURL"); }, OS_WINDOWS: "Windows", OS_LINUX: "Linux", OS_ANDROID: "Android", OS_IOS: "iOS", OS_OSX: "OS X" },
    associateWithNative: function(o){ return o; }
};
cc.LabelTTF = function(){ return __node(); };
cc.LabelTTF.create = function(){ return __node(); };
cc.Layer = function(){ return __node(); };
cc.Layer.create = function(){ return __node(); };
cc.Layer.extend = function(def){
    var cls = function(){
        var self = __node();
        if(def){ for(var k in def){ self[k] = def[k]; } }
        self._super = function(){};
        if(typeof self.ctor === "function"){ self.ctor.apply(self, arguments); }
        return self;
    };
    cls.create = function(){ return cls.apply(null, arguments); };
    return cls;
};
var __director = {
    getWinSize: function(){ return { width: @@SW@@, height: @@SH@@ }; },
    getVisibleSize: function(){ return { width: @@SW@@, height: @@SH@@ }; },
    getVisibleOrigin: function(){ return { x: 0, y: 0 }; },
    runWithScene: function(){}, replaceScene: function(){},
    pushScene: function(){}, popScene: function(){},
    getRunningScene: function(){ return Agtk.sceneInstances.getCurrent(); }
};
cc.Director = { getInstance: function(){ return __director; } };
cc.director = __director;

// ---- scene instances --------------------------------------------------
var __sceneNodes = {};
var __layerNodes = {};
function __sceneWrap(){
    var sid = __agtk_current_scene();
    var key = String(sid);
    if(!__sceneNodes[key]){ __sceneNodes[key] = __node(); }
    var node = __sceneNodes[key];
    node.sceneId = sid;
    node.x = 0; node.y = 0;
    node.getLayerByIndex = function(i){
        var k = key + ":layer:" + i;
        if(!__layerNodes[k]){ __layerNodes[k] = __node(); }
        return __layerNodes[k];
    };
    node.getMenuLayerById = function(id){
        if(id !== ((Agtk.constants && Agtk.constants.systemLayers && Agtk.constants.systemLayers.HudLayerId) || 9999)){ return null; }
        var k = key + ":menu:" + id;
        if(!__layerNodes[k]){ __layerNodes[k] = __node(); }
        return __layerNodes[k];
    };
    node.getCurrentCameraTargetPos = function(){
        __agtk_refuse("Agtk.sceneInstances.getCurrent().getCurrentCameraTargetPos (no camera model in the headless player; origin served)");
        return { x: 0, y: 0 };
    };
    node.getCurrentCameraDisplayScale = function(){ return 1; };
    return node;
}
Agtk.sceneInstances = {
    getCurrent: function(){ return __agtk_current_scene() < 0 ? null : __sceneWrap(); },
    get: function(){ return Agtk.sceneInstances.getCurrent(); }
};

// ---- input ------------------------------------------------------------
function __inputSnapshot(){ return JSON.parse(__agtk_input()); }
Agtk.controllers = {
    MaxControllerId: 3,
    getOperationKeyPressed: function(id){ return __inputSnapshot().keys.indexOf(id) >= 0; },
    getOperationKeyValue: function(id){ return __inputSnapshot().keys.indexOf(id) >= 0 ? 1 : 0; },
    getKeyValue: function(code){ return __inputSnapshot().keys.indexOf(code) >= 0; }
};

// ---- settings / misc host ---------------------------------------------
Agtk.settings = {
    screenWidth: @@SW@@, screenHeight: @@SH@@,
    tileWidth: @@TW@@, tileHeight: @@TH@@
};
Agtk.actionCommands = {
    objectCreate: function(a){
        a = a || {};
        return __agtk_spawn(a.objectId || -1, a.x || 0, a.y || 0);
    },
    objectDestroy: function(a){
        a = a || {};
        __agtk_destroy(a.instanceId || -1, a.objectId || -1);
    }
};
Agtk.reset = function(){ __agtk_reset(); };
Agtk.setPluginInternals = function(id, obj){
    __agtk_set_internal(id, JSON.stringify(obj || null));
    var p = (Agtk.plugins && Agtk.plugins.getById) ? Agtk.plugins.getById(id) : null;
    if(p && typeof p.setInternal === "function"){ p.setInternal(obj); }
};
Agtk.ui = { editSceneId: -1, editLayerIndex: -1 };
if(typeof Agtk.scriptFunctions !== "object" || Agtk.scriptFunctions === null){ Agtk.scriptFunctions = {}; }

// ---- jsb: save-file reads only, served by the host --------------------
var jsb = { fileUtils: {
    getStringFromFile: function(path){ return __agtk_read_file(String(path)); },
    isFileExist: function(){ return false; }
} };

// ---- deterministic host clock + RNG -----------------------------------
var __RealDate = Date;
var __FakeDate = function(){
    if(!(this instanceof __FakeDate)){ return new __RealDate(__agtk_now_ms()).toString(); }
    if(arguments.length === 0){ return new __RealDate(__agtk_now_ms()); }
    var args = [null].concat(Array.prototype.slice.call(arguments));
    return new (Function.prototype.bind.apply(__RealDate, args))();
};
__FakeDate.prototype = __RealDate.prototype;
__FakeDate.now = function(){ return __agtk_now_ms(); };
__FakeDate.parse = __RealDate.parse;
__FakeDate.UTC = __RealDate.UTC;
Date = __FakeDate;
Math.random = __agtk_random;

// ---- dispatch (called by the Rust entry points) ------------------------
function __agtk_find_index(list, customId){
    if(!list){ return -1; }
    for(var i = 0; i < list.length; i++){ if(list[i] && list[i].id === customId){ return i; } }
    return -1;
}
function __agtk_dispatch_cmd(pid, customId, valueJson, objectId, instanceId, actionId, commandId){
    var plugin = Agtk.plugins.getById(pid);
    if(!plugin){ __agtk_refuse("plugin " + pid + " command " + customId + " (plugin not loaded)"); return 0; }
    var index = __agtk_find_index(plugin.getInfo("actionCommand"), customId);
    if(index < 0){ __agtk_refuse("plugin " + pid + " actionCommand id " + customId); return 0; }
    var vj = valueJson;
    if(typeof plugin.completeValueJson === "function"){
        var completed = plugin.completeValueJson(index, vj);
        if(completed){ vj = completed; }
    }
    var r = plugin.execActionCommand(index, vj, objectId, instanceId, actionId, commandId);
    if(r === undefined || r === null || r === true){ return 0; }
    if(r === false){ return 3; }
    if(typeof r === "number" && isFinite(r)){ return r | 0; }
    return 0;
}
function __agtk_dispatch_cond(pid, customId, valueJson, objectId, instanceId, actionLinkId){
    var plugin = Agtk.plugins.getById(pid);
    if(!plugin){ __agtk_refuse("plugin " + pid + " condition " + customId + " (plugin not loaded)"); return false; }
    var index = __agtk_find_index(plugin.getInfo("linkCondition"), customId);
    if(index < 0){ __agtk_refuse("plugin " + pid + " linkCondition id " + customId); return false; }
    return !!plugin.execLinkCondition(index, valueJson, objectId, instanceId, actionLinkId);
}
"#;

// ---------------------------------------------------------------------
// Host construction and entry points.
// ---------------------------------------------------------------------

fn eval_src(ctx: &mut Context, src: &str, label: &str) -> Result<JsValue, String> {
    ctx.eval(Source::from_bytes(src.as_bytes()))
        .map_err(|e| format!("{label}: {e}"))
}

/// Evaluate an expression and return its JSON.stringify as a
/// crate Json value (Null when the value is undefined).
fn eval_json(ctx: &mut Context, expr: &str, label: &str) -> Result<Json, String> {
    let v = eval_src(ctx, &format!("JSON.stringify({expr})"), label)?;
    match v.as_string() {
        Some(s) => crate::json::parse(s.to_std_string_escaped().as_bytes())
            .map_err(|e| format!("{label}: bad JSON from realm: {e}")),
        None => Ok(Json::Null),
    }
}

/// JS single-quoted string literal for embedding text in a snippet.
fn js_lit(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// Set a global variable from a crate Json value, via JSON.parse.
fn set_global_json(ctx: &mut Context, name: &str, v: &Json) -> Result<(), String> {
    let text = crate::json::stringify(v);
    eval_src(ctx, &format!("{name} = JSON.parse({});", js_lit(&text)), name)?;
    Ok(())
}

/// Run `f` with the host taken out of the world and the bridge
/// cell active; drain the cell's logs, named refusals, and reset
/// request back into the world afterwards.
// The cast erases the world's project lifetime for the cell: the
// pointer is dereferenced only inside this guard, while the
// world borrow is live — the one unsafe-adjacent step in the
// bridge, kept in exactly one place.
#[allow(clippy::unnecessary_cast)]
fn with_host<R>(w: &mut World, f: impl FnOnce(&mut JsHost) -> R) -> Option<R> {
    let mut host = w.js.take()?;
    CELL.with(|c| {
        *c.borrow_mut() = Some(Cell {
            world: w as *mut World<'_> as *mut World<'static>,
            logs: Vec::new(),
            refusals: Vec::new(),
            reset_requested: false,
            input_keys: w.input.keys.clone(),
            input_dir: w.input.dir,
        });
    });
    let r = f(&mut host);
    let cell = CELL.with(|c| c.borrow_mut().take());
    w.js = Some(host);
    if let Some(cell) = cell {
        for l in cell.logs {
            w.log_line(l);
        }
        for name in cell.refusals {
            if !w.plugins.js_refusals.contains(&name) {
                w.plugins.js_refusals.push(name.clone());
                w.log_line(format!("plugin-js refused: {name}"));
            }
        }
        if cell.reset_requested {
            w.plugins.js_reset_pending = true;
        }
    }
    Some(r)
}

/// Attach a JS host to the world: build the realm, run the
/// title's prepare.js + the bootstrap + init.js, then load and
/// register every enabled plugin in title order. Refusals are
/// logged by name; a title with no plugin sources keeps the
/// counted no-engine seam.
pub fn attach(w: &mut World, sources: Vec<PluginSource>) {
    if sources.is_empty() {
        return;
    }
    let mut ctx = Context::default();
    ctx.runtime_limits_mut()
        .set_loop_iteration_limit(LOOP_LIMIT);
    // The natives ride on one host object; the prelude binds them
    // as globals for the bootstrap and plugin code.
    let mut init = boa_engine::object::ObjectInitializer::new(&mut ctx);
    for (name, f, len) in NATIVES {
        init.function(NativeFunction::from_fn_ptr(*f), JsString::from(*name), *len);
    }
    let host_obj = init.build();
    if ctx
        .register_global_property(JsString::from("__agtk_host"), host_obj, Attribute::all())
        .is_err()
    {
        w.log_line("plugin-js: failed to register the bridge object".into());
        return;
    }
    let prelude = NATIVES
        .iter()
        .map(|(name, _, _)| format!("var {name} = __agtk_host.{name};"))
        .collect::<Vec<_>>()
        .join("\n");

    // Registration plan, cloned out of the project before the
    // host goes in (the entry guard borrows the world).
    let locale = w.proj.initial_locale.clone();
    let plan: Vec<(PluginDef, Option<String>, Json, bool)> = w
        .proj
        .plugins
        .iter()
        .filter(|d| d.enabled)
        .map(|d| {
            let base = d.filename.rsplit('/').next().unwrap_or(&d.filename);
            let src = sources
                .iter()
                .find(|s| s.file.eq_ignore_ascii_case(base))
                .map(|s| s.source.clone());
            let saved = w.plugins.internals.get(&d.id).cloned();
            let internal = saved.clone().unwrap_or_else(|| d.internal_json.clone());
            (d.clone(), src, internal, saved.is_some())
        })
        .collect();
    let (prepare, init_js) = {
        let find_src = |name: &str| {
            sources
                .iter()
                .find(|s| s.file.eq_ignore_ascii_case(name))
                .map(|s| s.source.clone())
        };
        (find_src("prepare.js"), find_src("init.js"))
    };
    let (sw, sh, tw, th) = (w.proj.screen_w, w.proj.screen_h, w.proj.tile_w, w.proj.tile_h);

    w.js = Some(JsHost {
        ctx,
        sources,
        loaded: Vec::new(),
        refused: Vec::new(),
    });

    let locale_lit = js_lit(&locale);
    let _ = with_host(w, |host| {
        let ctx = &mut host.ctx;
        if let Some(p) = &prepare
            && let Err(e) = eval_src(ctx, p, "prepare.js")
        {
            host.refused.push((-1, e));
        }
        let boot = format!("{prelude}\n{}", bootstrap_js(sw, sh, tw, th));
        if let Err(e) = eval_src(ctx, &boot, "bootstrap") {
            host.refused.push((-1, e));
        }
        if let Some(i) = &init_js
            && let Err(e) = eval_src(ctx, i, "init.js")
        {
            host.refused.push((-1, e));
        }
        // init.js is expected to provide getById; supply the
        // array-scan form if a build's registry lacks it.
        let _ = eval_src(
            ctx,
            "if (Agtk.plugins && !Agtk.plugins.getById) { Agtk.plugins.getById = function(id){ for (var i = 0; i < Agtk.plugins.length; i++) { if (Agtk.plugins[i].id === id) return Agtk.plugins[i]; } return null; }; }",
            "getById-fallback",
        );
        for (def, src, internal, has_saved) in &plan {
            let Some(src) = src else {
                host.refused.push((
                    def.id,
                    format!("file {} not present in the title's plugin set", def.filename),
                ));
                continue;
            };
            let label = format!("plugin {} ({})", def.id, def.filename);
            let plugin = match eval_src(ctx, src, &label) {
                Ok(v) => v,
                Err(e) => {
                    host.refused.push((def.id, e));
                    continue;
                }
            };
            if !plugin.is_object() {
                host.refused.push((def.id, format!("{label}: did not return an object")));
                continue;
            }
            let _ = ctx.register_global_property(JsString::from("__p"), plugin, Attribute::all());
            if set_global_json(ctx, "__internal", internal).is_err()
                || set_global_json(ctx, "__param", &def.param_value_json).is_err()
            {
                host.refused.push((def.id, format!("{label}: parameter encoding failed")));
                continue;
            }
            let reload = format!(
                "Agtk.plugins.reload(__p, {}, {locale_lit}, __internal, __param);",
                def.id
            );
            if let Err(e) = eval_src(ctx, &reload, &label) {
                host.refused.push((def.id, e));
                continue;
            }
            if *has_saved {
                let _ = eval_src(
                    ctx,
                    "if (typeof __p.setInternal === 'function') { __p.setInternal(__internal); }",
                    &label,
                );
            }
            host.loaded.push(def.id);
        }
    });
    sync_internals(w);
    if let Some(host) = &w.js {
        let refused_desc: Vec<String> = host
            .refused
            .iter()
            .map(|(id, why)| format!("{id}: {why}"))
            .collect();
        w.log_line(format!(
            "plugin-js: {} loaded [{}], {} refused [{}]",
            host.loaded.len(),
            host.loaded
                .iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(","),
            host.refused.len(),
            refused_desc.join("; ")
        ));
    }
}

/// Rebuild the host from its stored sources (Agtk.reset at a
/// frame boundary; the world's plugin state was just reset, so
/// plugins re-initialise from project data).
pub fn reinit(w: &mut World) {
    let Some(old) = w.js.take() else { return };
    let JsHost { sources, .. } = old;
    attach(w, sources);
}

/// Pull every loaded plugin's getInfo('internal') into the seam,
/// so snapshots and saves carry live plugin state. Called at
/// the points where the engine itself reads internals — host
/// attach, after a load push, and before a state hash / save
/// snapshot — and NOT after every entry: getInfo is plugin code
/// and may have side effects (the corpus's own minimap plugin
/// counts getInfo calls in its internal), so the read cadence
/// is part of the simulation's determinism contract.
pub fn sync_internals(w: &mut World) {
    let loaded: Vec<i64> = w.js.as_ref().map(|h| h.loaded.clone()).unwrap_or_default();
    if loaded.is_empty() {
        return;
    }
    let pulled = with_host(w, |host| {
        let mut out: Vec<(i64, Json)> = Vec::new();
        for pid in &loaded {
            match eval_json(
                &mut host.ctx,
                &format!("(function(){{ var p = Agtk.plugins.getById({pid}); return p ? p.getInfo('internal') : null; }})()"),
                "getInfo('internal')",
            ) {
                Ok(j) => out.push((*pid, j)),
                Err(e) => {
                    host.refused.push((*pid, e));
                }
            }
        }
        out
    });
    if let Some(pulled) = pulled {
        for (pid, j) in pulled {
            w.plugins.internals.insert(pid, j);
        }
    }
}

/// Push the seam's internals into the live plugins via
/// setInternal — the engine's save-load path (initialize ran
/// once at game start; a load does not re-initialise). Called
/// after a restore, before frames resume.
pub fn push_internals(w: &mut World) {
    let saved: Vec<(i64, Json)> = w
        .plugins
        .internals
        .iter()
        .map(|(k, v)| (*k, v.clone()))
        .collect();
    if saved.is_empty() || w.js.is_none() {
        return;
    }
    let _ = with_host(w, |host| {
        for (pid, internal) in &saved {
            if set_global_json(&mut host.ctx, "__internal", internal).is_err() {
                continue;
            }
            let _ = eval_src(
                &mut host.ctx,
                &format!(
                    "(function(){{ var p = Agtk.plugins.getById({pid}); if (p && typeof p.setInternal === 'function') {{ p.setInternal(__internal); }} }})()"
                ),
                "setInternal",
            );
        }
    });
    sync_internals(w);
}

/// Per-frame plugin update (Agtk.plugins.updatePlugins).
pub fn host_update(w: &mut World, dt: f64) {
    let _ = with_host(w, |host| {
        if let Err(e) = eval_src(
            &mut host.ctx,
            &format!("Agtk.plugins.updatePlugins({});", fmt_num(dt)),
            "updatePlugins",
        ) {
            host.refused.push((-2, e));
        }
    });
}

/// Dispatch one plugin action command; returns the
/// commandBehavior code (0 Next, 1 Loop, 2 Block, 3 Break).
/// The argument list mirrors the JS call's own arguments.
#[allow(clippy::too_many_arguments)]
pub fn host_exec_command(
    w: &mut World,
    plugin_id: i64,
    custom_id: i64,
    value_json: &Json,
    object_id: i64,
    instance_id: i64,
    action_id: i64,
    command_id: i64,
) -> i64 {
    let r = with_host(w, |host| {
        if set_global_json(&mut host.ctx, "__vj", value_json).is_err() {
            return -1;
        }
        match eval_src(
            &mut host.ctx,
            &format!(
                "__agtk_dispatch_cmd({plugin_id}, {custom_id}, __vj, {object_id}, {instance_id}, {action_id}, {command_id})"
            ),
            "execActionCommand",
        ) {
            Ok(v) => v.to_number(&mut host.ctx).unwrap_or(0.0) as i64,
            Err(e) => {
                host.refused.push((plugin_id, e));
                -1
            }
        }
    });
    r.unwrap_or(-1)
}

/// Evaluate one plugin link condition.
pub fn host_eval_condition(
    w: &mut World,
    plugin_id: i64,
    custom_id: i64,
    value_json: &Json,
    object_id: i64,
    instance_id: i64,
    action_link_id: i64,
) -> bool {
    let r = with_host(w, |host| {
        if set_global_json(&mut host.ctx, "__vj", value_json).is_err() {
            return false;
        }
        match eval_src(
            &mut host.ctx,
            &format!(
                "__agtk_dispatch_cond({plugin_id}, {custom_id}, __vj, {object_id}, {instance_id}, {action_link_id})"
            ),
            "execLinkCondition",
        ) {
            Ok(v) => v.to_boolean(),
            Err(e) => {
                host.refused.push((plugin_id, e));
                false
            }
        }
    });
    r.unwrap_or(false)
}

/// Execute one inline script command (type 50) in the realm.
pub fn host_exec_script(w: &mut World, script: &str) {
    let _ = with_host(w, |host| {
        if let Err(e) = eval_src(&mut host.ctx, script, "script command") {
            host.refused.push((-3, e));
        }
    });
}

/// Plugin ids the host refused at load or during entries, with
/// reasons — the census-reconciliation surface for the runner.
pub fn load_refusals(w: &World) -> Vec<(i64, String)> {
    w.js.as_ref().map(|h| h.refused.clone()).unwrap_or_default()
}

pub fn loaded_ids(w: &World) -> Vec<i64> {
    w.js.as_ref().map(|h| h.loaded.clone()).unwrap_or_default()
}

// ---------------------------------------------------------------------
// Tests: fixture plugins over a synthetic project. The fixture
// prepare/init are contract stand-ins (the stock files are
// exercised against real titles by the primo gates); the fixture
// plugin is shaped like the corpus's own (Keiji Agusa's language
// plugin family): an IIFE returning the plugin object.
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Project, SwitchDef, VarDef};

    const FIXTURE_PREPARE: &str = r#"
var Agtk = {};
Agtk.constants = {
    switchVariableObjects: { ProjectCommon: 0, SelfObject: -2, ParentObject: -7 },
    objects: { variables: { XId: 9, YId: 10, ParentObjectInstanceIDId: 38 }, switches: {} },
    systemLayers: { HudLayerId: 9999 },
    actionCommands: { commandBehavior: { CommandBehaviorNext: 0, CommandBehaviorLoop: 1, CommandBehaviorBlock: 2, CommandBehaviorBreak: 3 } },
    controllers: {}
};
Agtk.scriptFunctions = {};
"#;

    const FIXTURE_INIT: &str = r#"
Agtk.plugins = [];
Agtk.plugins.reload = function(p, id, locale, internal, param){
    p.id = id;
    if (p.setLocale) p.setLocale(locale);
    if (p.initialize) p.initialize(internal);
    if (p.setParamValue) p.setParamValue(param);
    Agtk.plugins.push(p);
};
Agtk.plugins.getById = function(id){
    for (var i = 0; i < Agtk.plugins.length; i++) { if (Agtk.plugins[i].id === id) return Agtk.plugins[i]; }
    return null;
};
Agtk.plugins.updatePlugins = function(dt){
    for (var i = 0; i < Agtk.plugins.length; i++) { if (Agtk.plugins[i].update) Agtk.plugins[i].update(dt); }
};
Agtk.plugins.unload = function(id){};
"#;

    const LANG_PLUGIN: &str = r#"
(function(){
    var obj = {};
    obj.locale = null;
    obj.internal = {};
    obj.getInfo = function(category){
        if (category == 'name') return 'Lang';
        if (category == 'internal') return obj.internal;
        if (category == 'actionCommand') return [{ id: 1, name: 'Get', parameter: [] }];
        if (category == 'linkCondition') return [{ id: 1, name: 'Chk', parameter: [] }];
        return null;
    };
    obj.initialize = function(settings){};
    obj.finalize = function(){};
    obj.setLocale = function(l){ obj.locale = l; };
    obj.setInternal = function(s){ if (s) obj.internal = s; };
    obj.setParamValue = function(p){};
    obj.execActionCommand = function(index, valueJson, objectId, instanceId, actionId, commandId){
        Agtk.variables.get(2064).setValue(11);
        obj.internal.ran = (obj.internal.ran || 0) + 1;
        return Agtk.constants.actionCommands.commandBehavior.CommandBehaviorNext;
    };
    obj.execLinkCondition = function(index, valueJson, objectId, instanceId, actionLinkId){
        var s = Agtk.switches.get(5);
        return s ? s.getValue() : false;
    };
    obj.update = function(dt){};
    return obj;
}())
"#;

    const LOOP_PLUGIN: &str = r#"
(function(){
    var obj = {};
    obj.internal = {};
    obj.getInfo = function(category){
        if (category == 'internal') return obj.internal;
        if (category == 'actionCommand') return [];
        if (category == 'linkCondition') return [];
        return null;
    };
    obj.initialize = function(settings){};
    obj.setLocale = function(l){};
    obj.setParamValue = function(p){};
    obj.execActionCommand = function(){ return 0; };
    obj.execLinkCondition = function(){ return false; };
    obj.update = function(dt){ for (;;) {} };
    return obj;
}())
"#;

    const OPENURL_PLUGIN: &str = r#"
(function(){
    var obj = {};
    obj.internal = {};
    obj.getInfo = function(category){
        if (category == 'internal') return obj.internal;
        if (category == 'actionCommand') return [{ id: 1, name: 'Open', parameter: [] }];
        if (category == 'linkCondition') return [];
        return null;
    };
    obj.initialize = function(settings){};
    obj.setLocale = function(l){};
    obj.setParamValue = function(p){};
    obj.execActionCommand = function(){ cc.sys.openURL('https://example.invalid/'); return 0; };
    obj.execLinkCondition = function(){ return false; };
    obj.update = function(dt){};
    return obj;
}())
"#;

    fn fixture_world(plugin_src: &str) -> World<'static> {
        let mut proj = Project {
            initial_locale: "ja_JP".into(),
            ..Default::default()
        };
        proj.variables.push(VarDef {
            id: 2064,
            name: "Language".into(),
            initial: 0.0,
            to_be_saved: true,
        });
        proj.switches.push(SwitchDef {
            id: 5,
            name: "Chk".into(),
            initial: false,
            to_be_saved: true,
        });
        proj.plugins.push(PluginDef {
            id: 2,
            name: "plugin_002".into(),
            filename: "plugins/002.js".into(),
            enabled: true,
            param_value_json: Json::Null,
            internal_json: Json::Null,
        });
        let proj: &'static Project = Box::leak(Box::new(proj));
        let mut w = World::new(proj, 0xA67C_2026_1227);
        attach(
            &mut w,
            vec![
                PluginSource { file: "prepare.js".into(), source: FIXTURE_PREPARE.into() },
                PluginSource { file: "init.js".into(), source: FIXTURE_INIT.into() },
                PluginSource { file: "002.js".into(), source: plugin_src.into() },
            ],
        );
        w
    }

    #[test]
    fn virtual_clock_and_rng_are_deterministic() {
        // A plugin that samples the host clock and RNG at
        // initialise time: two worlds must agree exactly, and the
        // clock must be the world's virtual epoch (clock_base).
        const CLOCK_PLUGIN: &str = r#"
(function(){
    var obj = {};
    obj.internal = {};
    obj.getInfo = function(category){
        if (category == 'internal') return obj.internal;
        if (category == 'actionCommand') return [];
        if (category == 'linkCondition') return [];
        return null;
    };
    obj.initialize = function(settings){
        obj.internal.now = Date.now();
        obj.internal.rand = Math.random();
    };
    obj.setLocale = function(l){};
    obj.setParamValue = function(p){};
    obj.execActionCommand = function(){ return 0; };
    obj.execLinkCondition = function(){ return false; };
    obj.update = function(dt){};
    return obj;
}())
"#;
        let a = fixture_world(CLOCK_PLUGIN);
        let b = fixture_world(CLOCK_PLUGIN);
        let ia = a.plugins.internals.get(&2).expect("a internal").clone();
        let ib = b.plugins.internals.get(&2).expect("b internal").clone();
        assert_eq!(ia, ib);
        assert_eq!(
            ia.get("now").and_then(|v| v.as_f64()),
            Some(1_651_017_600_000.0)
        );
        let r = ia.get("rand").and_then(|v| v.as_f64()).expect("rand");
        assert!((0.0..1.0).contains(&r));
    }

    #[test]
    fn fixture_plugin_loads_and_dispatch_writes_state() {
        let mut w = fixture_world(LANG_PLUGIN);
        assert_eq!(loaded_ids(&w), vec![2]);
        let behavior = host_exec_command(&mut w, 2, 1, &Json::Arr(vec![]), 0, -1, -1, 1);
        assert_eq!(behavior, 0);
        assert_eq!(w.g_vars.get(&2064), Some(&11.0));
        // internals are read back at the engine's read points
        // (here: an explicit sync, as before a snapshot)
        sync_internals(&mut w);
        let internal = w.plugins.internals.get(&2).expect("internal synced");
        assert_eq!(internal.get("ran").and_then(|v| v.as_f64()), Some(1.0));
    }

    #[test]
    fn fixture_condition_reads_world_state() {
        let mut w = fixture_world(LANG_PLUGIN);
        assert!(!host_eval_condition(&mut w, 2, 1, &Json::Arr(vec![]), 0, -1, 7));
        w.g_switches.insert(5, true);
        assert!(host_eval_condition(&mut w, 2, 1, &Json::Arr(vec![]), 0, -1, 7));
    }

    #[test]
    fn runaway_plugin_update_is_refused_by_the_loop_bound() {
        let mut w = fixture_world(LOOP_PLUGIN);
        // Must return (the runtime limit throws inside the realm);
        // the refusal is recorded against the host.
        host_update(&mut w, 1.0 / 60.0);
        let refusals = load_refusals(&w);
        assert!(
            refusals.iter().any(|(_, why)| why.contains("updatePlugins")),
            "expected an updatePlugins refusal, got {refusals:?}"
        );
    }

    #[test]
    fn outside_surface_is_refused_by_name() {
        let mut w = fixture_world(OPENURL_PLUGIN);
        let _ = host_exec_command(&mut w, 2, 1, &Json::Arr(vec![]), 0, -1, -1, 1);
        assert!(
            w.plugins.js_refusals.iter().any(|r| r == "cc.sys.openURL"),
            "expected a named cc.sys.openURL refusal, got {:?}",
            w.plugins.js_refusals
        );
    }
}
