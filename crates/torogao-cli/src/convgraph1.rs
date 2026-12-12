//! The conversation-graph/1.0 shared-core spec
//! (Extraction→Adaptation programme, Lane B2 spec of
//! record), bundled by torogao: a self-contained Rust port
//! of the spec's reference validator, deterministic walker,
//! and canonical serialiser (`reference/cg.py`), line-for-line
//! in validator order, trace shape, and refusal codes.
//! Torogao bundles the SPEC (`specs/conversation-graph/1.0/`);
//! it never calls another engine at runtime, and no other
//! engine depends on this module (F-SM-2 boundary;
//! independence ruling, 2026-12-01).
//!
//! Canonical serialisation (SPEC section 10): JSON, UTF-8,
//! object keys sorted by code point, 2-space indent,
//! non-ASCII unescaped, exactly one trailing newline.
//!
//! Registry faces (T7 `scene` namespace, snake_case per the
//! T7 convention — see the Lane A census note):
//! `conversation_graph_validate` and
//! `conversation_graph_walk`.

use serde_json::{Map, Value, json};

use crate::registry::ToolResult;

const LANGUAGES: [&str; 9] = [
    "en", "zh-Hans", "zh-Hant", "ko", "fr", "es", "ru", "pt-BR", "pt-PT",
];
const CHANNELS: [&str; 2] = ["face_to_face", "texting"];
const FIELD_KINDS: [&str; 4] = ["string", "int", "bool", "ref"];
const TOP_KEYS: [&str; 13] = [
    "schema",
    "spec_version",
    "graph_id",
    "channel",
    "entry_node",
    "characters",
    "predicates",
    "payload_types",
    "commands_declared",
    "initial_flags",
    "nodes",
    "scheduled_events",
    "missions",
];
const NODE_KEYS: [&str; 10] = [
    "node_id",
    "character_id",
    "speaker",
    "anim",
    "text",
    "payloads",
    "on_enter",
    "set_flags",
    "choices",
    "is_end",
];
const CHOICE_KEYS: [&str; 7] = [
    "choice_id",
    "text",
    "points",
    "target_node",
    "requirement",
    "on_traverse",
    "set_flags",
];

/// The walker's default step bound (SPEC section 9.1).
pub const DEFAULT_MAX_STEPS: usize = 10_000;

/// A walk refusal raised before the walk starts (validation).
#[derive(Debug, Clone)]
pub struct Refusal {
    /// The CG-* refusal code.
    pub code: String,
    /// Human-readable detail, shaped as the reference's.
    pub detail: String,
}

// ------------------------------------------------------------ canonical form

/// Canonical serialisation per SPEC section 10.
pub fn canonical_dumps(value: &Value) -> String {
    let mut out = String::new();
    write_pretty(value, 0, &mut out);
    out.push('\n');
    out
}

fn write_json_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_scalar(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => write_json_string(s, out),
        _ => unreachable!("containers handled by write_pretty"),
    }
}

/// Python `json.dumps(..., indent=2)`: empty containers are
/// `[]` / `{}`, separators are `,` and `": "`, one entry per
/// line at depth+1 indent.
fn write_pretty(value: &Value, depth: usize, out: &mut String) {
    match value {
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                out.push_str(&"  ".repeat(depth + 1));
                write_pretty(item, depth + 1, out);
                if i + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&"  ".repeat(depth));
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            // Canonical form sorts keys by code point (SPEC
            // section 10), so sort explicitly here: the Map
            // backend's iteration order is a property of the
            // build graph, not of this writer — serde_json's
            // `preserve_order` feature, once unified on by any
            // crate in the build (torogao-canon-gap requests
            // it), makes iteration insertion-ordered. `str`
            // ordering is bytewise, which for UTF-8 is
            // code-point order — the reference's sorted order.
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            let n = entries.len();
            for (i, (k, v)) in entries.iter().enumerate() {
                out.push_str(&"  ".repeat(depth + 1));
                write_json_string(k, out);
                out.push_str(": ");
                write_pretty(v, depth + 1, out);
                if i + 1 < n {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&"  ".repeat(depth));
            out.push('}');
        }
        _ => write_scalar(value, out),
    }
}

// ------------------------------------------------------------ helpers

fn is_int(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::Number(n)) if n.as_i64().is_some() || n.as_u64().is_some())
}

fn get<'a>(obj: &'a Value, key: &str) -> Option<&'a Value> {
    obj.as_object().and_then(|m| m.get(key))
}

fn get_str<'a>(obj: &'a Value, key: &str) -> Option<&'a str> {
    get(obj, key).and_then(Value::as_str)
}

fn as_list<'a>(obj: &'a Value, key: &str) -> Vec<&'a Value> {
    match get(obj, key) {
        Some(Value::Array(a)) => a.iter().collect(),
        _ => vec![],
    }
}

fn kind_ok(kind: &str, v: &Value) -> bool {
    match kind {
        "string" | "ref" => v.is_string(),
        "int" => is_int(Some(v)),
        "bool" => v.is_boolean(),
        _ => false,
    }
}

/// Format a value the way Python's `%r` renders it inside
/// the reference's detail strings (strings single-quoted,
/// None, ints bare).
fn py_repr(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => format!("'{s}'"),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => canonical_dumps(other).trim().to_string(),
    }
}

// ------------------------------------------------------------ validator

/// Validate a graph document. Returns the refusal list in
/// the reference validator's pinned order; empty = valid.
pub fn validate(g: &Value) -> Vec<(String, String)> {
    let mut errs: Vec<(String, String)> = Vec::new();
    macro_rules! bad {
        ($code:expr, $detail:expr) => {
            errs.push(($code.to_string(), $detail.to_string()))
        };
        ($code:expr, $detail:expr,) => {
            errs.push(($code.to_string(), $detail.to_string()))
        };
    }

    if !g.is_object() {
        return vec![(
            "CG-SCHEMA".to_string(),
            "graph is not an object".to_string(),
        )];
    }
    for k in g.as_object().unwrap().keys() {
        if !TOP_KEYS.contains(&k.as_str()) {
            bad!("CG-SCHEMA", format!("unknown top-level key '{k}'"));
        }
    }
    if get_str(g, "schema") != Some("conversation-graph/1") {
        bad!("CG-SCHEMA", "schema must be 'conversation-graph/1'");
    }
    if get_str(g, "spec_version") != Some("1.0") {
        bad!("CG-SCHEMA", "spec_version must be '1.0'");
    }
    if get_str(g, "graph_id").is_none_or(|s| s.is_empty()) {
        bad!("CG-SCHEMA", "graph_id must be a non-empty string");
    }
    if !CHANNELS.contains(&get_str(g, "channel").unwrap_or("")) {
        bad!(
            "CG-CHANNEL-UNKNOWN",
            format!("channel {}", py_repr(get(g, "channel"))),
        );
    }

    // characters
    let characters = as_list(g, "characters");
    if !matches!(get(g, "characters"), Some(Value::Array(_))) {
        bad!("CG-SCHEMA", "characters must be a list");
    }
    let mut char_ids: Vec<String> = Vec::new();
    for c in &characters {
        let Some(cid) = get_str(c, "character_id") else {
            bad!("CG-SCHEMA", "character entry malformed");
            continue;
        };
        if char_ids.iter().any(|x| x == cid) {
            bad!("CG-DUPLICATE-ID", format!("character {cid}"));
        }
        char_ids.push(cid.to_string());
    }

    // predicates
    let predicates = as_list(g, "predicates");
    if !matches!(get(g, "predicates"), Some(Value::Array(_))) {
        bad!("CG-SCHEMA", "predicates must be a list");
    }
    let mut pred_ids: Vec<String> = Vec::new();
    for p in &predicates {
        let Some(pid) = get_str(p, "predicate_id") else {
            bad!("CG-SCHEMA", "predicate entry malformed");
            continue;
        };
        if pred_ids.iter().any(|x| x == pid) {
            bad!("CG-DUPLICATE-ID", format!("predicate {pid}"));
        }
        pred_ids.push(pid.to_string());
        check_expr(
            get(p, "expr"),
            &char_ids,
            &mut errs,
            &format!("predicate {pid}"),
        );
    }

    // payload types
    let payload_types = as_list(g, "payload_types");
    if !matches!(get(g, "payload_types"), Some(Value::Array(_))) {
        bad!("CG-SCHEMA", "payload_types must be a list");
    }
    let mut ptypes: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for t in &payload_types {
        let Some(tid) = get_str(t, "type_id") else {
            bad!("CG-SCHEMA", "payload type entry malformed");
            continue;
        };
        if ptypes.iter().any(|(x, _)| x == tid) {
            bad!("CG-DUPLICATE-ID", format!("payload type {tid}"));
        }
        let mut fields: Vec<(String, String)> = Vec::new();
        match get(t, "fields") {
            Some(Value::Array(fl)) => {
                for f in fl {
                    let fname = get_str(f, "name");
                    let fkind = get_str(f, "kind");
                    if fname.is_none() || !FIELD_KINDS.contains(&fkind.unwrap_or("")) {
                        bad!("CG-SCHEMA", format!("payload field malformed in {tid}"));
                        continue;
                    }
                    let fname = fname.unwrap();
                    if fields.iter().any(|(n, _)| n == fname) {
                        bad!("CG-DUPLICATE-ID", format!("payload field {tid}.{fname}"));
                    }
                    fields.push((fname.to_string(), fkind.unwrap().to_string()));
                }
            }
            _ => bad!(
                "CG-SCHEMA",
                format!("payload type {tid} fields must be a list"),
            ),
        }
        ptypes.push((tid.to_string(), fields));
    }

    // commands declared
    let commands_raw = get(g, "commands_declared");
    let commands: Vec<String> = match commands_raw {
        Some(Value::Array(a)) if a.iter().all(Value::is_string) => a
            .iter()
            .filter_map(|c| c.as_str().map(str::to_string))
            .collect(),
        _ => {
            bad!("CG-SCHEMA", "commands_declared must be a list of strings",);
            vec![]
        }
    };
    {
        let mut seen: Vec<&String> = Vec::new();
        let mut dup = false;
        for c in &commands {
            if seen.contains(&c) {
                dup = true;
            }
            seen.push(c);
        }
        if dup {
            bad!("CG-DUPLICATE-ID", "commands_declared");
        }
    }

    // nodes (first pass)
    let nodes_raw = get(g, "nodes");
    let nodes: Vec<&Value> = match nodes_raw {
        Some(Value::Array(a)) if !a.is_empty() => a.iter().collect(),
        _ => {
            bad!("CG-SCHEMA", "nodes must be a non-empty list");
            vec![]
        }
    };
    let mut node_ids: Vec<String> = Vec::new();
    let mut node_list: Vec<&Value> = Vec::new();
    for n in &nodes {
        let Some(nid) = get_str(n, "node_id") else {
            bad!("CG-SCHEMA", "node entry malformed");
            continue;
        };
        if node_ids.iter().any(|x| x == nid) {
            bad!("CG-DUPLICATE-ID", format!("node {nid}"));
        }
        node_ids.push(nid.to_string());
        node_list.push(n);
        for k in n.as_object().unwrap().keys() {
            if !NODE_KEYS.contains(&k.as_str()) {
                bad!("CG-SCHEMA", format!("node {nid}: unknown key '{k}'"));
            }
        }
        if !char_ids
            .iter()
            .any(|x| Some(x.as_str()) == get_str(n, "character_id"))
        {
            bad!(
                "CG-CHARACTER-UNDECLARED",
                format!("node {} character {}", nid, py_repr(get(n, "character_id"))),
            );
        }
        if get(n, "speaker").is_some()
            && !char_ids
                .iter()
                .any(|x| Some(x.as_str()) == get_str(n, "speaker"))
        {
            bad!(
                "CG-CHARACTER-UNDECLARED",
                format!("node {} speaker {}", nid, py_repr(get(n, "speaker"))),
            );
        }
        if let Some(anim) = get(n, "anim") {
            let pose_ok = matches!(get(anim, "pose_index"), None | Some(Value::Null))
                || is_int(get(anim, "pose_index"));
            let subs_ok = matches!(get(anim, "sub_states"), None | Some(Value::Array(_)))
                && as_list(anim, "sub_states").iter().all(|s| s.is_string());
            if !(anim.is_object() && get_str(anim, "state").is_some() && subs_ok && pose_ok) {
                bad!("CG-SCHEMA", format!("node {nid}: anim malformed"));
            }
        }
        check_text(get(n, "text"), &format!("node {nid}"), &mut errs);
        check_invocations(
            get(n, "on_enter"),
            &commands,
            &format!("node {nid} on_enter"),
            &mut errs,
        );
        let payloads = as_list(n, "payloads");
        if get(n, "payloads").is_some() && !matches!(get(n, "payloads"), Some(Value::Array(_))) {
            bad!("CG-SCHEMA", format!("node {nid}: payloads must be a list"));
        }
        let mut slot_ids: Vec<String> = Vec::new();
        for p in &payloads {
            let Some(slot_id) = get_str(p, "slot_id") else {
                bad!("CG-SCHEMA", format!("node {nid}: payload slot malformed"));
                continue;
            };
            if slot_ids.iter().any(|x| x == slot_id) {
                bad!("CG-DUPLICATE-ID", format!("node {nid} slot {slot_id}"));
            }
            slot_ids.push(slot_id.to_string());
            let tid = get_str(p, "type_id");
            let Some((_, declared)) = ptypes.iter().find(|(x, _)| Some(x.as_str()) == tid) else {
                bad!(
                    "CG-PAYLOAD-TYPE-UNDECLARED",
                    format!(
                        "node {} slot {} type {}",
                        nid,
                        slot_id,
                        py_repr(get(p, "type_id"))
                    ),
                );
                continue;
            };
            let declared = declared.clone();
            let Some(data) = get(p, "data").filter(|d| d.is_object()) else {
                bad!(
                    "CG-SCHEMA",
                    format!("node {nid} slot {slot_id}: data must be an object"),
                );
                continue;
            };
            for fname in data.as_object().unwrap().keys() {
                if !declared.iter().any(|(n, _)| n == fname) {
                    bad!(
                        "CG-PAYLOAD-FIELD-UNDECLARED",
                        format!("node {nid} slot {slot_id} field {fname}"),
                    );
                }
            }
            for (fname, fkind) in &declared {
                match data.as_object().unwrap().get(fname) {
                    None => bad!(
                        "CG-PAYLOAD-FIELD-MISSING",
                        format!("node {nid} slot {slot_id} field {fname}"),
                    ),
                    Some(v) if !kind_ok(fkind, v) => bad!(
                        "CG-PAYLOAD-KIND-MISMATCH",
                        format!("node {nid} slot {slot_id} field {fname}"),
                    ),
                    _ => {}
                }
            }
        }
        let choices = as_list(n, "choices");
        if get(n, "choices").is_some() && !matches!(get(n, "choices"), Some(Value::Array(_))) {
            bad!("CG-SCHEMA", format!("node {nid}: choices must be a list"));
        }
        let mut choice_ids: Vec<String> = Vec::new();
        for ch in &choices {
            let Some(cid) = get_str(ch, "choice_id") else {
                bad!("CG-SCHEMA", format!("node {nid}: choice malformed"));
                continue;
            };
            if choice_ids.iter().any(|x| x == cid) {
                bad!("CG-DUPLICATE-ID", format!("node {nid} choice {cid}"));
            }
            choice_ids.push(cid.to_string());
            for k in ch.as_object().unwrap().keys() {
                if !CHOICE_KEYS.contains(&k.as_str()) {
                    bad!("CG-SCHEMA", format!("choice {cid}: unknown key '{k}'"));
                }
            }
            check_text(get(ch, "text"), &format!("choice {cid}"), &mut errs);
            if !is_int(get(ch, "points")) {
                bad!(
                    "CG-SCHEMA",
                    format!("choice {cid}: points must be an integer"),
                );
            }
            if let Some(req) = get(ch, "requirement") {
                if !req.is_null() && !pred_ids.iter().any(|x| Some(x.as_str()) == req.as_str()) {
                    bad!(
                        "CG-PREDICATE-UNDECLARED",
                        format!("choice {} requirement {}", cid, py_repr(Some(req))),
                    );
                }
            }
            check_invocations(
                get(ch, "on_traverse"),
                &commands,
                &format!("choice {cid} on_traverse"),
                &mut errs,
            );
        }
    }

    // second pass: choice targets
    for n in &node_list {
        for ch in as_list(n, "choices") {
            if get(ch, "target_node").is_some()
                && !node_ids
                    .iter()
                    .any(|x| Some(x.as_str()) == get_str(ch, "target_node"))
            {
                bad!(
                    "CG-DANGLING-TARGET",
                    format!(
                        "choice {} -> {}",
                        get_str(ch, "choice_id").unwrap_or(""),
                        py_repr(get(ch, "target_node"))
                    ),
                );
            }
        }
    }

    if !node_ids
        .iter()
        .any(|x| Some(x.as_str()) == get_str(g, "entry_node"))
    {
        bad!(
            "CG-ENTRY-MISSING",
            format!("entry_node {}", py_repr(get(g, "entry_node"))),
        );
    }

    // scheduled events
    let events = as_list(g, "scheduled_events");
    if get(g, "scheduled_events").is_some()
        && !matches!(get(g, "scheduled_events"), Some(Value::Array(_)))
    {
        bad!("CG-SCHEMA", "scheduled_events must be a list");
    }
    let mut event_ids: Vec<String> = Vec::new();
    for e in &events {
        let Some(eid) = get_str(e, "event_id") else {
            bad!("CG-SCHEMA", "scheduled event malformed");
            continue;
        };
        if event_ids.iter().any(|x| x == eid) {
            bad!("CG-DUPLICATE-ID", format!("event {eid}"));
        }
        event_ids.push(eid.to_string());
        if get_str(e, "schedule_key").is_none_or(|s| s.is_empty()) {
            bad!("CG-SCHEMA", format!("event {eid}: schedule_key required"));
        }
        if !node_ids
            .iter()
            .any(|x| Some(x.as_str()) == get_str(e, "target_node"))
        {
            bad!(
                "CG-DANGLING-TARGET",
                format!("event {} -> {}", eid, py_repr(get(e, "target_node"))),
            );
        }
        if get(e, "one_shot") != Some(&Value::Bool(true)) {
            bad!(
                "CG-SCHEMA",
                format!("event {eid}: one_shot must be true in 1.0"),
            );
        }
        if let Some(req) = get(e, "requirement") {
            if !req.is_null() && !pred_ids.iter().any(|x| Some(x.as_str()) == req.as_str()) {
                bad!(
                    "CG-PREDICATE-UNDECLARED",
                    format!("event {} requirement {}", eid, py_repr(Some(req))),
                );
            }
        }
    }

    // missions
    let missions = as_list(g, "missions");
    if get(g, "missions").is_some() && !matches!(get(g, "missions"), Some(Value::Array(_))) {
        bad!("CG-SCHEMA", "missions must be a list");
    }
    let mut mission_ids: Vec<String> = Vec::new();
    for m in &missions {
        let Some(mid) = get_str(m, "mission_id") else {
            bad!("CG-SCHEMA", "mission malformed");
            continue;
        };
        if mission_ids.iter().any(|x| x == mid) {
            bad!("CG-DUPLICATE-ID", format!("mission {mid}"));
        }
        mission_ids.push(mid.to_string());
        if !pred_ids
            .iter()
            .any(|x| Some(x.as_str()) == get_str(m, "predicate_id"))
        {
            bad!(
                "CG-PREDICATE-UNDECLARED",
                format!(
                    "mission {} predicate {}",
                    mid,
                    py_repr(get(m, "predicate_id"))
                ),
            );
        }
        check_invocations(
            get(m, "on_complete"),
            &commands,
            &format!("mission {mid} on_complete"),
            &mut errs,
        );
    }

    // initial flags
    match get(g, "initial_flags") {
        None => {}
        Some(Value::Array(a)) if a.iter().all(Value::is_string) => {}
        _ => bad!("CG-SCHEMA", "initial_flags must be a list of strings",),
    }
    errs
}

fn check_invocations(
    invs: Option<&Value>,
    cmd_ids: &[String],
    where_: &str,
    errs: &mut Vec<(String, String)>,
) {
    let Some(invs) = invs else { return };
    let Some(list) = invs.as_array() else {
        errs.push((
            "CG-SCHEMA".to_string(),
            format!("{where_}: invocations must be a list"),
        ));
        return;
    };
    for inv in list {
        let Some(cid) = get_str(inv, "command_id") else {
            errs.push((
                "CG-SCHEMA".to_string(),
                format!("{where_}: invocation malformed"),
            ));
            continue;
        };
        if !cmd_ids.iter().any(|x| x == cid) {
            errs.push((
                "CG-COMMAND-UNDECLARED".to_string(),
                format!("{where_} invokes {cid}"),
            ));
        }
        let args = get(inv, "args");
        if args.is_some() && !args.unwrap().is_object() {
            errs.push((
                "CG-SCHEMA".to_string(),
                format!("{where_}: args must be an object"),
            ));
            continue;
        }
        let Some(args_obj) = args.and_then(Value::as_object) else {
            continue;
        };
        for (k, v) in args_obj {
            if !(v.is_string() || is_int(Some(v)) || v.is_boolean()) {
                errs.push((
                    "CG-SCHEMA".to_string(),
                    format!("{where_}: arg {k} not a scalar"),
                ));
            }
        }
    }
}

fn check_text(text: Option<&Value>, where_: &str, errs: &mut Vec<(String, String)>) {
    let Some(text) = text else { return };
    let Some(obj) = text.as_object() else {
        errs.push((
            "CG-SCHEMA".to_string(),
            format!("{where_}: text must be an object"),
        ));
        return;
    };
    for (lang, val) in obj {
        if !LANGUAGES.contains(&lang.as_str()) {
            errs.push((
                "CG-LANGUAGE-UNKNOWN".to_string(),
                format!("{where_}: {lang}"),
            ));
        }
        if !val.is_string() {
            errs.push((
                "CG-SCHEMA".to_string(),
                format!("{where_}: text[{lang}] not a string"),
            ));
        }
    }
}

fn check_expr(
    expr: Option<&Value>,
    char_ids: &[String],
    errs: &mut Vec<(String, String)>,
    where_: &str,
) {
    macro_rules! bad {
        ($code:expr, $detail:expr) => {
            errs.push(($code.to_string(), $detail.to_string()))
        };
        ($code:expr, $detail:expr,) => {
            errs.push(($code.to_string(), $detail.to_string()))
        };
    }
    let Some(expr) = expr.filter(|e| e.is_object()) else {
        bad!("CG-SCHEMA", format!("{where_}: expr malformed"));
        return;
    };
    let Some(op) = get_str(expr, "op") else {
        bad!("CG-SCHEMA", format!("{where_}: expr malformed"));
        return;
    };
    match op {
        "ge" | "gt" | "le" | "lt" | "eq" | "ne" => {
            let lhs = get(expr, "lhs");
            let lhs_keys_ok =
                matches!(lhs, Some(Value::Object(m)) if m.len() == 1 && m.contains_key("points"));
            if !lhs_keys_ok {
                bad!(
                    "CG-SCHEMA",
                    format!("{where_}: comparison lhs must be {{points: character}}"),
                );
            } else {
                let pts = get_str(lhs.unwrap(), "points");
                if !char_ids.iter().any(|x| Some(x.as_str()) == pts) {
                    bad!(
                        "CG-CHARACTER-UNDECLARED",
                        format!(
                            "{}: points of {}",
                            where_,
                            py_repr(get(lhs.unwrap(), "points"))
                        ),
                    );
                }
            }
            if !is_int(get(expr, "rhs")) {
                bad!(
                    "CG-SCHEMA",
                    format!("{where_}: comparison rhs must be an integer"),
                );
            }
        }
        "flag" => {
            if get_str(expr, "name").is_none() {
                bad!("CG-SCHEMA", format!("{where_}: flag expr needs a name"));
            }
        }
        "consumed" => {
            if get_str(expr, "event").is_none() {
                bad!(
                    "CG-SCHEMA",
                    format!("{where_}: consumed expr needs an event id"),
                );
            }
        }
        "completed" => {
            if get_str(expr, "mission").is_none() {
                bad!(
                    "CG-SCHEMA",
                    format!("{where_}: completed expr needs a mission id"),
                );
            }
        }
        "and" | "or" => match get(expr, "args") {
            Some(Value::Array(a)) if !a.is_empty() => {
                for sub in a {
                    check_expr(Some(sub), char_ids, errs, where_);
                }
            }
            _ => bad!(
                "CG-SCHEMA",
                format!("{where_}: {op} needs a non-empty args list"),
            ),
        },
        "not" => check_expr(get(expr, "arg"), char_ids, errs, where_),
        "true" | "false" => {}
        other => bad!("CG-SCHEMA", format!("{where_}: unknown expr op '{other}'"),),
    }
}

// ------------------------------------------------------------ walker

struct State {
    points: Vec<(String, i64)>,
    flags: Vec<String>,
    consumed_events: Vec<String>,
    completed_missions: Vec<String>,
}

fn eval_expr(expr: &Value, state: &State) -> bool {
    let op = get_str(expr, "op").unwrap_or("");
    match op {
        "true" => true,
        "false" => false,
        "ge" | "gt" | "le" | "lt" | "eq" | "ne" => {
            let who = get(get(expr, "lhs").unwrap_or(&Value::Null), "points")
                .and_then(Value::as_str)
                .unwrap_or("");
            let v = state
                .points
                .iter()
                .find(|(k, _)| k == who)
                .map(|(_, n)| *n)
                .unwrap_or(0);
            let r = get(expr, "rhs").and_then(Value::as_i64).unwrap_or(0);
            match op {
                "ge" => v >= r,
                "gt" => v > r,
                "le" => v <= r,
                "lt" => v < r,
                "eq" => v == r,
                _ => v != r,
            }
        }
        "flag" => state
            .flags
            .iter()
            .any(|f| Some(f.as_str()) == get_str(expr, "name")),
        "consumed" => state
            .consumed_events
            .iter()
            .any(|f| Some(f.as_str()) == get_str(expr, "event")),
        "completed" => state
            .completed_missions
            .iter()
            .any(|f| Some(f.as_str()) == get_str(expr, "mission")),
        "and" => as_list(expr, "args").iter().all(|a| eval_expr(a, state)),
        "or" => as_list(expr, "args").iter().any(|a| eval_expr(a, state)),
        "not" => !eval_expr(get(expr, "arg").unwrap_or(&Value::Null), state),
        _ => false,
    }
}

fn pick_text(text: Option<&Value>, language: &str) -> String {
    let Some(obj) = text.and_then(Value::as_object) else {
        return String::new();
    };
    if let Some(v) = obj.get(language).and_then(Value::as_str) {
        return v.to_string();
    }
    for lang in LANGUAGES {
        if let Some(v) = obj.get(lang).and_then(Value::as_str) {
            return v.to_string();
        }
    }
    String::new()
}

fn obj_map(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}

fn pred_lookup<'a>(preds: &[(&'a str, &'a Value)], pid: &str) -> Option<&'a Value> {
    preds.iter().find(|(id, _)| *id == pid).map(|(_, e)| *e)
}

/// Run the deterministic walker. A refusal during the walk
/// is the final trace record, never raised; a validation
/// refusal is raised before the walk starts (SPEC 9.4.1).
pub fn walk(
    g: &Value,
    script: &[Value],
    language: &str,
    max_steps: usize,
) -> Result<Vec<Value>, Refusal> {
    let errs = validate(g);
    if let Some((code, detail)) = errs.into_iter().next() {
        return Err(Refusal { code, detail });
    }
    let nodes: Vec<&Value> = as_list(g, "nodes");
    let node_by_id = |nid: &str| {
        nodes
            .iter()
            .find(|n| get_str(n, "node_id") == Some(nid))
            .copied()
    };
    let preds: Vec<(&str, &Value)> = as_list(g, "predicates")
        .iter()
        .filter_map(|p| Some((get_str(p, "predicate_id")?, get(p, "expr")?)))
        .collect();
    let events: Vec<&Value> = as_list(g, "scheduled_events");
    let missions: Vec<&Value> = as_list(g, "missions");
    let mut state = State {
        points: as_list(g, "characters")
            .iter()
            .filter_map(|c| get_str(c, "character_id").map(|s| (s.to_string(), 0)))
            .collect(),
        flags: as_list(g, "initial_flags")
            .iter()
            .filter_map(|f| f.as_str().map(str::to_string))
            .collect(),
        consumed_events: vec![],
        completed_missions: vec![],
    };
    let mut trace: Vec<Value> = Vec::new();

    fn enter_node(
        nid: &str,
        node: &Value,
        language: &str,
        state: &mut State,
        trace: &mut Vec<Value>,
    ) {
        for inv in as_list(node, "on_enter") {
            trace.push(obj_map(vec![
                ("type", json!("command")),
                (
                    "command_id",
                    json!(get_str(inv, "command_id").unwrap_or("")),
                ),
                (
                    "args",
                    get(inv, "args").cloned().unwrap_or_else(|| json!({})),
                ),
                ("via", json!(format!("node:{nid}"))),
            ]));
        }
        for f in as_list(node, "set_flags") {
            if let Some(s) = f.as_str() {
                if !state.flags.iter().any(|x| x == s) {
                    state.flags.push(s.to_string());
                }
            }
        }
        for p in as_list(node, "payloads") {
            trace.push(obj_map(vec![
                ("type", json!("payload")),
                ("node_id", json!(nid)),
                ("slot_id", json!(get_str(p, "slot_id").unwrap_or(""))),
                ("type_id", json!(get_str(p, "type_id").unwrap_or(""))),
                ("data", get(p, "data").cloned().unwrap_or(Value::Null)),
            ]));
        }
        let anim = get(node, "anim");
        let (a_state, a_subs, a_pose) = match anim {
            Some(a) => (
                get_str(a, "state").unwrap_or("idle").to_string(),
                get(a, "sub_states").cloned().unwrap_or_else(|| json!([])),
                get(a, "pose_index").cloned().unwrap_or(Value::Null),
            ),
            None => ("idle".to_string(), json!([]), Value::Null),
        };
        trace.push(obj_map(vec![
            ("type", json!("node")),
            ("node_id", json!(nid)),
            (
                "speaker",
                json!(
                    get_str(node, "speaker")
                        .unwrap_or_else(|| get_str(node, "character_id").unwrap_or(""))
                ),
            ),
            (
                "character_id",
                json!(get_str(node, "character_id").unwrap_or("")),
            ),
            (
                "anim",
                obj_map(vec![
                    ("state", json!(a_state)),
                    ("sub_states", a_subs),
                    ("pose_index", a_pose),
                ]),
            ),
            ("text", json!(pick_text(get(node, "text"), language))),
        ]));
    }

    fn run_mission_check(
        missions: &[&Value],
        preds: &[(&str, &Value)],
        state: &mut State,
        trace: &mut Vec<Value>,
    ) {
        for m in missions {
            let mid = get_str(m, "mission_id").unwrap_or("");
            if state.completed_missions.iter().any(|x| x == mid) {
                continue;
            }
            let pid = get_str(m, "predicate_id").unwrap_or("");
            if let Some(expr) = pred_lookup(preds, pid) {
                if eval_expr(expr, state) {
                    state.completed_missions.push(mid.to_string());
                    trace.push(obj_map(vec![
                        ("type", json!("mission_complete")),
                        ("mission_id", json!(mid)),
                    ]));
                    for inv in as_list(m, "on_complete") {
                        trace.push(obj_map(vec![
                            ("type", json!("command")),
                            (
                                "command_id",
                                json!(get_str(inv, "command_id").unwrap_or("")),
                            ),
                            (
                                "args",
                                get(inv, "args").cloned().unwrap_or_else(|| json!({})),
                            ),
                            ("via", json!(format!("mission:{mid}"))),
                        ]));
                    }
                }
            }
        }
    }

    let entry = get_str(g, "entry_node").unwrap_or("");
    let mut current = node_by_id(entry).cloned().unwrap_or(Value::Null);
    enter_node(entry, &current, language, &mut state, &mut trace);
    run_mission_check(&missions, &preds, &mut state, &mut trace);
    let mut steps = 0usize;
    let mut pos = 0usize;
    loop {
        let choices = as_list(&current, "choices");
        let is_end = get(&current, "is_end") == Some(&Value::Bool(true));
        if is_end || choices.is_empty() {
            let reason = if is_end { "end_node" } else { "no_choices" };
            let mut pts = Map::new();
            let mut sorted = state.points.clone();
            sorted.sort();
            for (k, v) in sorted {
                pts.insert(k, json!(v));
            }
            trace.push(obj_map(vec![
                ("type", json!("end")),
                ("reason", json!(reason)),
                ("node_id", json!(get_str(&current, "node_id").unwrap_or(""))),
                ("points", Value::Object(pts)),
            ]));
            return Ok(trace);
        }
        if pos >= script.len() {
            let mut pts = Map::new();
            let mut sorted = state.points.clone();
            sorted.sort();
            for (k, v) in sorted {
                pts.insert(k, json!(v));
            }
            trace.push(obj_map(vec![
                ("type", json!("end")),
                ("reason", json!("input_exhausted")),
                ("node_id", json!(get_str(&current, "node_id").unwrap_or(""))),
                ("points", Value::Object(pts)),
            ]));
            return Ok(trace);
        }
        let step = &script[pos];
        pos += 1;
        steps += 1;
        if steps > max_steps {
            trace.push(obj_map(vec![
                ("type", json!("refusal")),
                ("code", json!("CG-STEP-LIMIT")),
                ("detail", json!(format!("max_steps {max_steps} exceeded"))),
            ]));
            return Ok(trace);
        }
        if !step.is_object() {
            trace.push(obj_map(vec![
                ("type", json!("refusal")),
                ("code", json!("CG-SCHEMA")),
                ("detail", json!("script step is not an object")),
            ]));
            return Ok(trace);
        }
        if let Some(eid_v) = get(step, "fire_event") {
            let eid = eid_v.as_str().unwrap_or("");
            let Some(ev) = events.iter().find(|e| get_str(e, "event_id") == Some(eid)) else {
                trace.push(obj_map(vec![
                    ("type", json!("refusal")),
                    ("code", json!("CG-EVENT-UNKNOWN")),
                    ("detail", json!(format!("event {}", py_repr(Some(eid_v))))),
                ]));
                return Ok(trace);
            };
            let ev = *ev;
            if state.consumed_events.iter().any(|x| x == eid) {
                trace.push(obj_map(vec![
                    ("type", json!("refusal")),
                    ("code", json!("CG-EVENT-CONSUMED")),
                    ("detail", json!(format!("event {eid} already consumed"))),
                ]));
                return Ok(trace);
            }
            if let Some(req) = get(ev, "requirement") {
                if !req.is_null() {
                    let pid = req.as_str().unwrap_or("");
                    if let Some(expr) = pred_lookup(&preds, pid) {
                        if !eval_expr(expr, &state) {
                            trace.push(obj_map(vec![
                                ("type", json!("refusal")),
                                ("code", json!("CG-EVENT-LOCKED")),
                                ("detail", json!(format!("event {eid} requirement unmet"))),
                            ]));
                            return Ok(trace);
                        }
                    }
                }
            }
            state.consumed_events.push(eid.to_string());
            trace.push(obj_map(vec![
                ("type", json!("event_fired")),
                ("event_id", json!(eid)),
            ]));
            let target = get_str(ev, "target_node").unwrap_or("");
            current = node_by_id(target).cloned().unwrap_or(Value::Null);
            enter_node(target, &current, language, &mut state, &mut trace);
            run_mission_check(&missions, &preds, &mut state, &mut trace);
            continue;
        }
        if let Some(idx_v) = get(step, "choose") {
            let auto = get(step, "auto") == Some(&Value::Bool(true));
            let chosen: &Value = if auto {
                let avail: Vec<&Value> = choices
                    .iter()
                    .filter(|c| match get(c, "requirement") {
                        None => true,
                        Some(r) if r.is_null() => true,
                        Some(r) => pred_lookup(&preds, r.as_str().unwrap_or(""))
                            .map(|e| eval_expr(e, &state))
                            .unwrap_or(false),
                    })
                    .copied()
                    .collect();
                if avail.is_empty() {
                    trace.push(obj_map(vec![
                        ("type", json!("refusal")),
                        ("code", json!("CG-NO-AVAILABLE-CHOICE")),
                        (
                            "detail",
                            json!(format!(
                                "node {}",
                                get_str(&current, "node_id").unwrap_or("")
                            )),
                        ),
                    ]));
                    return Ok(trace);
                }
                avail[0]
            } else {
                let idx_ok = is_int(Some(idx_v));
                let idx = idx_v.as_i64().unwrap_or(-1);
                if !idx_ok || idx < 0 || idx as usize >= choices.len() {
                    trace.push(obj_map(vec![
                        ("type", json!("refusal")),
                        ("code", json!("CG-CHOICE-INDEX")),
                        (
                            "detail",
                            json!(format!(
                                "index {} at node {}",
                                py_repr(Some(idx_v)),
                                get_str(&current, "node_id").unwrap_or("")
                            )),
                        ),
                    ]));
                    return Ok(trace);
                }
                let c = choices[idx as usize];
                if let Some(req) = get(c, "requirement") {
                    if !req.is_null() {
                        let pid = req.as_str().unwrap_or("");
                        if let Some(expr) = pred_lookup(&preds, pid) {
                            if !eval_expr(expr, &state) {
                                trace.push(obj_map(vec![
                                    ("type", json!("refusal")),
                                    ("code", json!("CG-CHOICE-LOCKED")),
                                    (
                                        "detail",
                                        json!(format!(
                                            "choice {} requirement unmet",
                                            get_str(c, "choice_id").unwrap_or("")
                                        )),
                                    ),
                                ]));
                                return Ok(trace);
                            }
                        }
                    }
                }
                c
            };
            let chosen = chosen.clone();
            let src_char = get_str(&current, "character_id").unwrap_or("").to_string();
            let pts = get(&chosen, "points").and_then(Value::as_i64).unwrap_or(0);
            let total = {
                let entry = state.points.iter_mut().find(|(k, _)| *k == src_char);
                match entry {
                    Some((_, v)) => {
                        *v += pts;
                        *v
                    }
                    None => pts,
                }
            };
            trace.push(obj_map(vec![
                ("type", json!("choice")),
                ("node_id", json!(get_str(&current, "node_id").unwrap_or(""))),
                (
                    "choice_id",
                    json!(get_str(&chosen, "choice_id").unwrap_or("")),
                ),
                ("text", json!(pick_text(get(&chosen, "text"), language))),
                ("points", json!(pts)),
                ("points_character", json!(src_char)),
                ("points_total", json!(total)),
                (
                    "target_node",
                    json!(get_str(&chosen, "target_node").unwrap_or("")),
                ),
            ]));
            for inv in as_list(&chosen, "on_traverse") {
                trace.push(obj_map(vec![
                    ("type", json!("command")),
                    (
                        "command_id",
                        json!(get_str(inv, "command_id").unwrap_or("")),
                    ),
                    (
                        "args",
                        get(inv, "args").cloned().unwrap_or_else(|| json!({})),
                    ),
                    (
                        "via",
                        json!(format!(
                            "choice:{}",
                            get_str(&chosen, "choice_id").unwrap_or("")
                        )),
                    ),
                ]));
            }
            for f in as_list(&chosen, "set_flags") {
                if let Some(s) = f.as_str() {
                    if !state.flags.iter().any(|x| x == s) {
                        state.flags.push(s.to_string());
                    }
                }
            }
            let target = get_str(&chosen, "target_node").unwrap_or("");
            current = node_by_id(target).cloned().unwrap_or(Value::Null);
            enter_node(target, &current, language, &mut state, &mut trace);
            run_mission_check(&missions, &preds, &mut state, &mut trace);
            continue;
        }
        trace.push(obj_map(vec![
            ("type", json!("refusal")),
            ("code", json!("CG-SCHEMA")),
            (
                "detail",
                json!("script step has neither choose nor fire_event"),
            ),
        ]));
        return Ok(trace);
    }
}

// ------------------------------------------------------------ registry faces

/// Bounded inputs (the T7 seat bound, as in `waves`).
const MAX_DOCUMENT_BYTES: usize = 262_144;

fn parse_document(document: &str) -> Result<Value, ToolResult> {
    if document.len() > MAX_DOCUMENT_BYTES {
        return Err(ToolResult::fail(
            "CG-TOO-LARGE",
            &format!(
                "document too large: {} bytes (bound is {} bytes)",
                document.len(),
                MAX_DOCUMENT_BYTES
            ),
        ));
    }
    serde_json::from_str(document)
        .map_err(|e| ToolResult::fail("CG-SCHEMA", &format!("CG-SCHEMA: cannot parse: {e}")))
}

/// `conversation_graph_validate`: run the spec validator
/// over one graph document; returns every refusal in the
/// spec's pinned validator order.
pub fn tool_conversation_graph_validate(args: &Value) -> ToolResult {
    let document = match crate::registry::string_arg(args, "document") {
        Ok(d) => d,
        Err(e) => return e,
    };
    let graph = match parse_document(&document) {
        Ok(g) => g,
        Err(e) => return e,
    };
    let errs = validate(&graph);
    let refusals: Vec<Value> = errs
        .iter()
        .map(|(code, detail)| json!({"code": code, "detail": detail}))
        .collect();
    ToolResult::ok(json!({
        "valid": errs.is_empty(),
        "refusals": refusals,
    }))
}

/// `conversation_graph_walk`: run the deterministic walker
/// over one graph document under a walk script
/// (`{steps: [...], language?: "en"}`), returning the
/// canonical trace text with its sha256. A validation
/// refusal is the typed failure; a walk refusal is the
/// trace's final record, as the spec pins.
pub fn tool_conversation_graph_walk(args: &Value) -> ToolResult {
    let document = match crate::registry::string_arg(args, "document") {
        Ok(d) => d,
        Err(e) => return e,
    };
    let graph = match parse_document(&document) {
        Ok(g) => g,
        Err(e) => return e,
    };
    let script_text = match crate::registry::string_arg(args, "script") {
        Ok(s) => s,
        Err(e) => return e,
    };
    let script_doc: Value = match serde_json::from_str(&script_text) {
        Ok(v) => v,
        Err(e) => {
            return ToolResult::fail("CG-SCHEMA", &format!("CG-SCHEMA: cannot parse script: {e}"));
        }
    };
    let (steps, language) = if let Some(arr) = script_doc.as_array() {
        (arr.clone(), "en".to_string())
    } else {
        (
            as_list(&script_doc, "steps")
                .iter()
                .map(|s| (*s).clone())
                .collect(),
            get_str(&script_doc, "language").unwrap_or("en").to_string(),
        )
    };
    match walk(&graph, &steps, &language, DEFAULT_MAX_STEPS) {
        Ok(trace) => {
            let text = canonical_dumps(&Value::Array(trace));
            let digest = {
                use sha2::{Digest, Sha256};
                Sha256::digest(text.as_bytes())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            };
            ToolResult::ok(json!({
                "trace": text,
                "sha256": digest,
            }))
        }
        Err(r) => ToolResult::fail(&r.code, &format!("{}: {}", r.code, r.detail)),
    }
}
