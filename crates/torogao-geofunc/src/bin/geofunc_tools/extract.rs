//! extract_a / extract_b: the two independent registry extractions.
//! A walks the registry module with evaluator A; B walks it with the
//! whitelisted evaluator B and string-surgery signatures. The record
//! shaping is written once here (the two Python scripts carry near-
//! identical copies); the evaluation paths stay separate.

use std::path::{Path, PathBuf};

use tree_sitter::Node;
use torogao_geofunc::program::Program;

use crate::py_a::{self, Evaluator, Profile};
use crate::py_b::{self, Scope};
use crate::pyutil::*;
use crate::value::{jsonable, py_eq, py_json_dumps, py_repr, PResult, Value};

/// The evaluated shape of one call: positional values, then keyword
/// values in source order.
type CallParts = (Vec<Value>, Vec<(String, Value)>);

fn kw_get(kw: &[(String, Value)], name: &str) -> Option<Value> {
    kw.iter()
        .rev()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.clone())
}

fn kw_or(kw: &[(String, Value)], name: &str, default: Value) -> Value {
    kw_get(kw, name).unwrap_or(default)
}

/// Split an assignment node into (targets, final value expression),
/// unfolding tree-sitter's right-nested chained assignments.
fn assign_parts(stmt: Node) -> (Vec<Node>, Node) {
    let mut targets = Vec::new();
    let mut cur = stmt;
    loop {
        if let Some(left) = field(cur, "left") {
            targets.push(left);
        }
        let right = field(cur, "right").expect("assignment right");
        if right.kind() == "assignment" {
            cur = right;
        } else {
            return (targets, right);
        }
    }
}

fn call_has_splat(_prog: &Program, call: Node) -> bool {
    match field(call, "arguments") {
        Some(args) => children(args)
            .iter()
            .any(|c| c.kind() == "list_splat" || c.kind() == "dictionary_splat"),
        None => false,
    }
}

/// The positional/keyword values of a W/Selector call, strictly: any
/// splat is an error, as in both Python extractors' record paths.
fn strict_call_parts_a(ev: &mut Evaluator, call: Node) -> PResult<CallParts> {
    if call_has_splat(ev.prog, call) {
        return Err("call with splat unpacking".to_string());
    }
    let ca = ev.call_args(call)?;
    let mut kw = Vec::new();
    for (k, v) in ca.kw {
        match k {
            Some(name) => {
                // Python dict assignment: later wins, first position kept.
                if let Some(slot) = kw.iter_mut().find(|(n, _)| *n == name) {
                    slot.1 = v;
                } else {
                    kw.push((name, v));
                }
            }
            None => return Err("call with ** unpacking".to_string()),
        }
    }
    Ok((ca.args, kw))
}

fn shape_word(
    args: &[Value],
    kw: &[(String, Value)],
    params: Vec<Value>,
) -> PResult<Value> {
    if args.len() < 5 {
        return Err(format!("W call with {} positional args", args.len()));
    }
    let (name, section, status, stage, signature) = (
        args[0].clone(),
        args[1].clone(),
        args[2].clone(),
        args[3].clone(),
        args[4].clone(),
    );
    let mut versions: Vec<(Value, Value)> = Vec::new();
    for key in ["v0", "v1"] {
        if let Some(v) = kw_get(kw, key) {
            if !matches!(v, Value::None) {
                let rec = match &v {
                    Value::Dict(_) => v,
                    other => Value::Dict(vec![(
                        Value::Str("semantics".to_string()),
                        other.clone(),
                    )]),
                };
                py_a::dict_set(&mut versions, Value::Str(key.to_string()), rec);
            }
        }
    }
    if let Some(Value::Dict(d)) = kw_get(kw, "node_inputs") {
        for (k, _) in d {
            if !versions.iter().any(|(ek, _)| py_eq(ek, &k)) {
                versions.push((k, Value::Dict(Vec::new())));
            }
        }
    }
    let version_keys: Vec<Value> = {
        let mut keys: Vec<String> = versions
            .iter()
            .filter_map(|(k, _)| k.as_str().map(|s| s.to_string()))
            .collect();
        keys.sort();
        keys.into_iter().map(Value::Str).collect()
    };
    let features = match kw_get(kw, "features") {
        Some(Value::Dict(d)) => Value::Dict(
            d.iter()
                .map(|(k, v)| (k.clone(), Value::List(v.iter_values().unwrap_or_default())))
                .collect(),
        ),
        _ => Value::Dict(Vec::new()),
    };
    let list_of = |key: &str| -> Value {
        match kw_get(kw, key) {
            Some(v) => Value::List(v.iter_values().unwrap_or_default()),
            None => Value::List(Vec::new()),
        }
    };
    let dict_of = |key: &str| -> Value {
        match kw_get(kw, key) {
            Some(Value::Dict(d)) => Value::Dict(d),
            _ => Value::Dict(Vec::new()),
        }
    };
    Ok(Value::Dict(vec![
        (sv("name"), name),
        (sv("section"), section),
        (sv("status"), status),
        (sv("stage"), stage),
        (sv("kind"), kw_or(kw, "kind", sv("word"))),
        (sv("layer"), kw_or(kw, "layer", Value::Str("L0".into()))),
        (sv("signature"), signature),
        (sv("params"), Value::List(params)),
        (sv("dims"), dict_of("dims")),
        (sv("angle_params"), list_of("angles")),
        (sv("returns"), kw_or(kw, "returns", Value::Str("Mesh".into()))),
        (sv("version_keys"), Value::List(version_keys)),
        (sv("sources"), list_of("sources")),
        (sv("verify_route"), kw_or(kw, "verify", Value::Str("VB".into()))),
        (sv("replaces"), list_of("replaces")),
        (sv("deprecated_kw"), dict_of("deprecated_kw")),
        (sv("pf_alias"), kw_or(kw, "pf_alias", sv("none"))),
        (sv("modes"), dict_of("modes")),
        (sv("exception"), kw_or(kw, "exception", Value::None)),
        (sv("features"), features),
        (sv("delegate"), kw_or(kw, "delegate", Value::None)),
        (sv("milestone"), kw_or(kw, "milestone", Value::None)),
        (sv("doc"), kw_or(kw, "doc", Value::Str(String::new()))),
        (sv("hold"), kw_or(kw, "hold", Value::None)),
        (sv("formal_from"), kw_or(kw, "formal_from", Value::None)),
    ]))
}

fn shape_selector(args: &[Value], kw: &[(String, Value)], params: Vec<Value>) -> Value {
    Value::Dict(vec![
        (sv("name"), args[0].clone()),
        (sv("signature"), args[1].clone()),
        (sv("params"), Value::List(params)),
        (sv("form"), args[2].clone()),
        (sv("lowering"), args[3].clone()),
        (sv("stage"), sv("gf2")),
        (sv("status"), Value::Str("N".into())),
        (sv("since"), kw_or(kw, "since", Value::Str("0.1".into()))),
        (sv("decision"), kw_or(kw, "decision", Value::None)),
        (sv("layer"), kw_or(kw, "layer", Value::Str("L0".into()))),
        (sv("layer_rule"), kw_or(kw, "layer_rule", Value::None)),
    ])
}

fn sv(x: &str) -> Value {
    Value::Str(x.to_string())
}

fn read_inputs(site_packages: &Path) -> PResult<(Program, Value, PathBuf)> {
    let reg_path = site_packages
        .join("geofunc")
        .join("_runtime")
        .join("geofunc_rt")
        .join("registry.py");
    let lit_path = reg_path
        .parent()
        .ok_or("registry path")?
        .join("registry_data")
        .join("words_v1.literal");
    let src = std::fs::read_to_string(&reg_path)
        .map_err(|e| format!("read {}: {e}", reg_path.display()))?;
    let prog = Program::parse(&src);
    if prog.has_error() {
        return Err("registry.py does not parse".to_string());
    }
    let lit_src = std::fs::read_to_string(&lit_path)
        .map_err(|e| format!("read {}: {e}", lit_path.display()))?;
    let lit_prog = Program::parse(&lit_src);
    if lit_prog.has_error() {
        return Err("words_v1.literal does not parse".to_string());
    }
    let first = lit_prog
        .top_level()
        .into_iter()
        .next()
        .ok_or("empty literal file")?;
    let expr = if first.kind() == "expression_statement" {
        children(first)[0]
    } else {
        first
    };
    let modules = py_a::literal_eval_node(&lit_prog, expr)
        .ok_or("words_v1.literal is not a literal")?;
    Ok((prog, modules, reg_path))
}

fn stage_ok(stage: &Value) -> bool {
    match stage {
        Value::Str(s) => {
            let b = s.as_bytes();
            b.len() == 3 && b[0] == b'g' && b[1] == b'f' && (b'1'..=b'4').contains(&b[2])
        }
        _ => false,
    }
}

/// The registry-level values both extractors read out of the module
/// environment and finish_document assembles into the document.
struct RegistryTail<'a> {
    gf4: &'a Value,
    profile: &'a Value,
    segments_min: &'a Value,
    language: &'a Value,
    default_profile: &'a Value,
    program_names: &'a Value,
}

fn finish_document(
    mut words: Vec<Value>,
    selectors: Vec<Value>,
    modules: &Value,
    tail: &RegistryTail<'_>,
    tex_replace: bool,
) -> PResult<(Value, usize)> {
    let gf4 = tail.gf4;
    let profile = tail.profile;
    let segments_min = tail.segments_min;
    let language = tail.language;
    let default_profile = tail.default_profile;
    let program_names = tail.program_names;
    // wired v1 records from words_v1.literal
    if crate::value::str_set(&words.iter().map(|w| w.dict_get_str("name").cloned().unwrap_or(Value::None)).collect::<Vec<_>>()).len() != words.len() {
        return Err("duplicate word names in extraction".to_string());
    }
    let by_name: Vec<usize> = (0..words.len()).collect();
    let find_word = |words: &[Value], name: &str| -> Option<usize> {
        words.iter().position(|w| {
            w.dict_get_str("name").and_then(|v| v.as_str()) == Some(name)
        })
    };
    let _ = by_name;
    let mut tex_kinds: Vec<(Value, Value)> = Vec::new();
    if let Value::Dict(mods) = modules {
        for (_mod, d) in mods {
            let d = match d {
                Value::Dict(_) => d,
                _ => continue,
            };
            let table = d
                .dict_get_str("words")
                .cloned()
                .unwrap_or(Value::Dict(Vec::new()));
            let table_keys: Vec<String> = match &table {
                Value::Dict(td) => td
                    .iter()
                    .filter_map(|(k, _)| k.as_str().map(|s| s.to_string()))
                    .collect(),
                _ => Vec::new(),
            };
            for name in &table_keys {
                if let Some(i) = find_word(&words, name) {
                    let mut keys: Vec<String> = match words[i].dict_get_str("version_keys") {
                        Some(Value::List(items)) => items
                            .iter()
                            .filter_map(|v| v.as_str().map(|s| s.to_string()))
                            .collect(),
                        _ => Vec::new(),
                    };
                    if !keys.contains(&"v1".to_string()) {
                        keys.push("v1".to_string());
                    }
                    keys.sort();
                    set_field(
                        &mut words[i],
                        "version_keys",
                        Value::List(keys.into_iter().map(Value::Str).collect()),
                    );
                }
            }
            let has_tex = table_keys.iter().any(|k| k == "tex");
            let kinds = d.dict_get_str("tex_kinds").cloned().unwrap_or(Value::None);
            if has_tex && kinds.truthy() {
                if let Value::Dict(kd) = &kinds {
                    if tex_replace {
                        tex_kinds = Vec::new();
                    }
                    for (kind, rec) in kd {
                        let sig = rec
                            .dict_get_str("signature")
                            .cloned()
                            .unwrap_or(Value::Str(String::new()));
                        let typ = rec
                            .dict_get_str("type")
                            .cloned()
                            .unwrap_or(kind.clone());
                        let entry = Value::Dict(vec![
                            (Value::Str("signature".to_string()), sig),
                            (Value::Str("type".to_string()), typ),
                        ]);
                        if tex_replace {
                            tex_kinds.push((kind.clone(), entry));
                        } else if let Some(slot) =
                            tex_kinds.iter_mut().find(|(k, _)| py_eq(k, kind))
                        {
                            slot.1 = entry;
                        } else {
                            tex_kinds.push((kind.clone(), entry));
                        }
                    }
                }
            }
        }
    }

    let not_admitted = gf4
        .dict_get_str("not_admitted")
        .cloned()
        .unwrap_or(Value::Dict(Vec::new()));
    let forbidden: Vec<(Value, Value)> = match gf4.dict_get_str("forbidden_kw") {
        Some(Value::Dict(d)) => d
            .iter()
            .map(|(k, v)| (k.clone(), Value::List(v.iter_values().unwrap_or_default())))
            .collect(),
        _ => Vec::new(),
    };
    let profile_default = profile
        .dict_get_str("default")
        .cloned()
        .unwrap_or(Value::None);

    let mut admitted = 0usize;
    for w in words.iter_mut() {
        let name = w.dict_get_str("name").cloned().unwrap_or(Value::None);
        let pv = if profile.dict_get(&name).is_some() {
            profile.dict_get(&name).cloned().unwrap()
        } else {
            let keys = w.dict_get_str("version_keys").cloned().unwrap_or(Value::List(Vec::new()));
            let key_strs: Vec<String> = match &keys {
                Value::List(items) => items
                    .iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect(),
                _ => Vec::new(),
            };
            if key_strs.is_empty()
                || profile_default
                    .as_str()
                    .map(|d| key_strs.iter().any(|k| k == d))
                    .unwrap_or(false)
            {
                profile_default.clone()
            } else {
                Value::Str(key_strs[0].clone())
            }
        };
        set_field(w, "profile_version", pv);
        let stage = w.dict_get_str("stage").cloned().unwrap_or(Value::None);
        let status = w.dict_get_str("status").cloned().unwrap_or(Value::None);
        let hold = w.dict_get_str("hold").cloned().unwrap_or(Value::None);
        let kind = w.dict_get_str("kind").cloned().unwrap_or(Value::None);
        let ok = stage_ok(&stage)
            && !matches!(&status, Value::Str(s) if s == "D")
            && !hold.truthy()
            && matches!(&kind, Value::Str(s) if ["word", "transitional", "l1", "escape", "namespace"].contains(&s.as_str()))
            && not_admitted.dict_get(&name).is_none();
        if ok {
            admitted += 1;
        }
        set_field(w, "admitted", Value::Bool(ok));
        set_field(
            w,
            "not_admitted_reason",
            not_admitted.dict_get(&name).cloned().unwrap_or(Value::None),
        );
        set_field(
            w,
            "forbidden_kw",
            forbidden
                .iter()
                .find(|(k, _)| py_eq(k, &name))
                .map(|(_, v)| v.clone())
                .unwrap_or(Value::List(Vec::new())),
        );
        set_field(
            w,
            "segment_min",
            segments_min.dict_get(&name).cloned().unwrap_or(Value::None),
        );
    }

    let doc = Value::Dict(vec![
        (
            Value::Str("profile".to_string()),
            Value::Dict(vec![
                (Value::Str("language".to_string()), language.clone()),
                (Value::Str("profile".to_string()), default_profile.clone()),
                (Value::Str("registry_format".to_string()), Value::Int(1)),
                (Value::Str("program_names".to_string()), program_names.clone()),
                (
                    Value::Str("segments_min".to_string()),
                    segments_min.clone(),
                ),
                (
                    Value::Str("profile_versions".to_string()),
                    profile.clone(),
                ),
            ]),
        ),
        (
            Value::Str("words".to_string()),
            Value::List(words.iter().map(jsonable).collect()),
        ),
        (
            Value::Str("selectors".to_string()),
            Value::List(selectors.iter().map(jsonable).collect()),
        ),
        (
            Value::Str("tex_kinds".to_string()),
            Value::Dict(
                tex_kinds
                    .iter()
                    .map(|(k, v)| (k.clone(), jsonable(v)))
                    .collect(),
            ),
        ),
        (Value::Str("not_admitted".to_string()), not_admitted),
        (
            Value::Str("forbidden_kw".to_string()),
            Value::Dict(forbidden),
        ),
        (
            Value::Str("forbidden_kw_why".to_string()),
            gf4.dict_get_str("forbidden_kw_why")
                .cloned()
                .unwrap_or(Value::Dict(Vec::new())),
        ),
    ]);
    Ok((doc, admitted))
}

fn set_field(w: &mut Value, key: &str, val: Value) {
    if let Value::Dict(d) = w {
        py_a::dict_set(d, Value::Str(key.to_string()), val);
    }
}

// ---------------------------------------------------------------------
// extractor A
// ---------------------------------------------------------------------

pub fn extract_a_main(site_packages: &Path, out_path: &Path) -> i32 {
    match extract_a_run(site_packages, out_path) {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(e) => {
            eprintln!("extract_a: {e}");
            1
        }
    }
}

fn extract_a_run(site_packages: &Path, out_path: &Path) -> PResult<String> {
    let (prog, modules, _reg) = read_inputs(site_packages)?;
    let mut ev = Evaluator::new(&prog, Profile::Registry);
    let mut raw_words: Vec<CallParts> = Vec::new();
    let mut selectors: Vec<Value> = Vec::new();

    let mut record_word = |ev: &mut Evaluator, call: Node| -> PResult<()> {
        let (args, kw) = strict_call_parts_a(ev, call)?;
        raw_words.push((args, kw));
        Ok(())
    };

    for stmt in prog.top_level() {
        let stmt = if stmt.kind() == "expression_statement" {
            children(stmt)[0]
        } else {
            stmt
        };
        if stmt.kind() == "assignment" {
            let (targets, value) = assign_parts(stmt);
            if targets.len() == 1
                && targets[0].kind() == "identifier"
                && text(&prog, targets[0]) == "SELECTORS"
            {
                for node in walk_bfs(&prog, value) {
                    if node.kind() == "call" && is_call_to(&prog, node, "Selector") {
                        let (args, kw) = strict_call_parts_a(&mut ev, node)?;
                        let params = match args.get(1) {
                            Some(Value::Str(sig)) => py_a::parse_signature_a(sig)?,
                            _ => Vec::new(),
                        };
                        selectors.push(shape_selector(&args, &kw, params));
                    }
                }
                continue;
            }
            let bound: Vec<Node> = walk_bfs(&prog, stmt)
                .into_iter()
                .filter(|n| n.kind() == "call" && is_call_to(&prog, *n, "W"))
                .collect();
            if !bound.is_empty() {
                for call in bound {
                    record_word(&mut ev, call)?;
                }
                continue;
            }
            let value_v = match ev.ev(value) {
                Ok(v) => v,
                Err(_) => continue,
            };
            for t in targets {
                let _ = ev.assign(t, value_v.clone());
            }
            continue;
        }
        if stmt.kind() == "call" && is_call_to(&prog, stmt, "W") {
            record_word(&mut ev, stmt)?;
            continue;
        }
        if stmt.kind() == "for_statement" {
            let has_w = walk_bfs(&prog, stmt)
                .iter()
                .any(|n| n.kind() == "call" && is_call_to(&prog, *n, "W"));
            if !has_w {
                continue;
            }
            let iter = field(stmt, "right").ok_or("for iter")?;
            let rows = ev.ev(iter)?.iter_values()?;
            let target = field(stmt, "left").ok_or("for target")?;
            let body = field(stmt, "body").ok_or("for body")?;
            for row in rows {
                ev.assign(target, row)?;
                for s in prog.statements(body) {
                    ev.exec_stmt(s, &mut record_word)?;
                }
            }
            continue;
        }
        // defs, classes, imports, deletes: not registry data
    }

    let mut words = Vec::new();
    for (args, kw) in &raw_words {
        let params = match args.get(4) {
            Some(Value::Str(sig)) => py_a::parse_signature_a(sig)?,
            _ => Vec::new(),
        };
        words.push(shape_word(args, kw, params)?);
    }
    let gf4 = ev
        .env
        .get("GF4")
        .cloned()
        .ok_or("GF4 not bound")?;
    let profiles = ev.env.get("PROFILES").cloned().ok_or("PROFILES")?;
    let profile = profiles
        .dict_get_str("gf-1")
        .cloned()
        .ok_or("gf-1 profile")?;
    let segments_min = ev
        .env
        .get("SEGMENTS_MIN")
        .cloned()
        .ok_or("SEGMENTS_MIN")?;
    let (doc, admitted) = finish_document(
        words,
        selectors,
        &modules,
        &RegistryTail {
            gf4: &gf4,
            profile: &profile,
            segments_min: &segments_min,
            language: &ev.env.get("GF4_SPELL").cloned().unwrap_or(Value::None),
            default_profile: &ev
                .env
                .get("DEFAULT_PROFILE")
                .cloned()
                .unwrap_or(Value::None),
            program_names: &ev
                .env
                .get("PROGRAM_NAMES")
                .cloned()
                .unwrap_or(Value::None),
        },
        false,
    )?;
    let n_words = match doc.dict_get_str("words") {
        Some(Value::List(w)) => w.len(),
        _ => 0,
    };
    let n_tex = match doc.dict_get_str("tex_kinds") {
        Some(Value::Dict(d)) => d.len(),
        _ => 0,
    };
    let n_sel = match doc.dict_get_str("selectors") {
        Some(Value::List(s)) => s.len(),
        _ => 0,
    };
    std::fs::write(out_path, py_json_dumps(&doc, false) + "\n")
        .map_err(|e| format!("write {}: {e}", out_path.display()))?;
    Ok(format!(
        "extractor A: {n_words} records, {admitted} admitted, {n_tex} tex kinds, {n_sel} selectors"
    ))
}

// ---------------------------------------------------------------------
// extractor B
// ---------------------------------------------------------------------

pub fn extract_b_main(site_packages: &Path, out_path: &Path) -> i32 {
    match extract_b_run(site_packages, out_path) {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(e) => {
            eprintln!("extract_b: {e}");
            1
        }
    }
}

struct BExtractor<'p> {
    prog: &'p Program,
    scope: Scope,
    words: Vec<Value>,
    selectors: Vec<Value>,
}

impl<'p> BExtractor<'p> {
    fn record(&mut self, call: Node) -> PResult<()> {
        if call_has_splat(self.prog, call) {
            return Err("** unpacking in a W call".to_string());
        }
        let arglist = field(call, "arguments").ok_or("call arguments")?;
        let mut args = Vec::new();
        let mut kw: Vec<(String, Value)> = Vec::new();
        for child in children(arglist) {
            if child.kind() == "keyword_argument" {
                let name = text(self.prog, field(child, "name").ok_or("kw name")?).to_string();
                let v = self
                    .scope
                    .value_of(self.prog, field(child, "value").ok_or("kw value")?)?;
                if let Some(slot) = kw.iter_mut().find(|(n, _)| *n == name) {
                    slot.1 = v;
                } else {
                    kw.push((name, v));
                }
            } else {
                args.push(self.scope.value_of(self.prog, child)?);
            }
        }
        let params = match args.get(4) {
            Some(Value::Str(sig)) => py_b::parse_params_b(&mut self.scope, sig)?,
            _ => Vec::new(),
        };
        self.words.push(shape_word(&args, &kw, params)?);
        Ok(())
    }

    fn run_stmt(&mut self, stmt: Node) -> PResult<()> {
        match stmt.kind() {
            "assignment" => {
                let (targets, value) = assign_parts(stmt);
                let w_calls: Vec<Node> = walk_bfs(self.prog, stmt)
                    .into_iter()
                    .filter(|n| n.kind() == "call" && is_call_to(self.prog, *n, "W"))
                    .collect();
                if !w_calls.is_empty() {
                    for c in w_calls {
                        self.record(c)?;
                    }
                    return Ok(());
                }
                let value_v = match self.scope.value_of(self.prog, value) {
                    Ok(v) => v,
                    Err(_) => return Ok(()),
                };
                for t in targets {
                    let _ = py_b::bind_target(self.prog, &mut self.scope, t, value_v.clone());
                }
                Ok(())
            }
            "call" => {
                if is_call_to(self.prog, stmt, "W") {
                    self.record(stmt)
                } else {
                    let _ = self.scope.value_of(self.prog, stmt);
                    Ok(())
                }
            }
            "if_statement" | "elif_clause" => {
                let mut cur = stmt;
                loop {
                    let cond = field(cur, "condition").ok_or("if condition")?;
                    if self.scope.value_of(self.prog, cond)?.truthy() {
                        let body = field(cur, "consequence").ok_or("if consequence")?;
                        for s in self.prog.statements(body) {
                            self.run_stmt(s)?;
                        }
                        return Ok(());
                    }
                    match field(cur, "alternative") {
                        None => return Ok(()),
                        Some(alt) if alt.kind() == "elif_clause" => cur = alt,
                        Some(alt) => {
                            let body = field(alt, "body").ok_or("else body")?;
                            for s in self.prog.statements(body) {
                                self.run_stmt(s)?;
                            }
                            return Ok(());
                        }
                    }
                }
            }
            "for_statement" => {
                let has_w = walk_bfs(self.prog, stmt)
                    .iter()
                    .any(|n| n.kind() == "call" && is_call_to(self.prog, *n, "W"));
                if !has_w {
                    return Ok(());
                }
                let iter = field(stmt, "right").ok_or("for iter")?;
                let rows = self.scope.value_of(self.prog, iter)?.iter_values()?;
                let target = field(stmt, "left").ok_or("for target")?;
                let body = field(stmt, "body").ok_or("for body")?;
                for row in rows {
                    py_b::bind_target(self.prog, &mut self.scope, target, row)?;
                    for s in self.prog.statements(body) {
                        self.run_stmt(s)?;
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

fn extract_b_run(site_packages: &Path, out_path: &Path) -> PResult<String> {
    let (prog, modules, _reg) = read_inputs(site_packages)?;
    let mut ex = BExtractor {
        prog: &prog,
        scope: Scope::new(),
        words: Vec::new(),
        selectors: Vec::new(),
    };
    for stmt in prog.top_level() {
        let stmt = if stmt.kind() == "expression_statement" {
            children(stmt)[0]
        } else {
            stmt
        };
        if stmt.kind() == "assignment" {
            let (targets, value) = assign_parts(stmt);
            if targets.len() == 1
                && targets[0].kind() == "identifier"
                && text(&prog, targets[0]) == "SELECTORS"
            {
                for node in walk_bfs(&prog, value) {
                    if node.kind() == "call" && is_call_to(&prog, node, "Selector") {
                        let arglist = field(node, "arguments").ok_or("selector args")?;
                        let mut args = Vec::new();
                        let mut kw: Vec<(String, Value)> = Vec::new();
                        for child in children(arglist) {
                            if child.kind() == "keyword_argument" {
                                let name = text(
                                    &prog,
                                    field(child, "name").ok_or("kw name")?,
                                )
                                .to_string();
                                let v = ex.scope.value_of(
                                    &prog,
                                    field(child, "value").ok_or("kw value")?,
                                )?;
                                kw.push((name, v));
                            } else {
                                args.push(ex.scope.value_of(&prog, child)?);
                            }
                        }
                        let params = match args.get(1) {
                            Some(Value::Str(sig)) if !sig.is_empty() => {
                                py_b::parse_params_b(&mut ex.scope, sig)?
                            }
                            _ => Vec::new(),
                        };
                        ex.selectors.push(shape_selector(&args, &kw, params));
                    }
                }
                continue;
            }
        }
        ex.run_stmt(stmt)?;
    }

    let names: Vec<String> = ex
        .words
        .iter()
        .filter_map(|w| {
            w.dict_get_str("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .collect();
    let mut seen = std::collections::HashSet::new();
    for n in &names {
        if !seen.insert(n.clone()) {
            return Err("duplicate word names".to_string());
        }
    }
    let gf4 = ex
        .scope
        .names
        .get("GF4")
        .cloned()
        .ok_or("GF4 not bound")?;
    let profiles = ex
        .scope
        .names
        .get("PROFILES")
        .cloned()
        .ok_or("PROFILES")?;
    let profile = profiles
        .dict_get_str("gf-1")
        .cloned()
        .ok_or("gf-1 profile")?;
    let segments_min = ex
        .scope
        .names
        .get("SEGMENTS_MIN")
        .cloned()
        .ok_or("SEGMENTS_MIN")?;
    let (doc, admitted) = finish_document(
        ex.words,
        ex.selectors,
        &modules,
        &RegistryTail {
            gf4: &gf4,
            profile: &profile,
            segments_min: &segments_min,
            language: &ex
                .scope
                .names
                .get("GF4_SPELL")
                .cloned()
                .unwrap_or(Value::None),
            default_profile: &ex
                .scope
                .names
                .get("DEFAULT_PROFILE")
                .cloned()
                .unwrap_or(Value::None),
            program_names: &ex
                .scope
                .names
                .get("PROGRAM_NAMES")
                .cloned()
                .unwrap_or(Value::None),
        },
        true,
    )?;
    let n_words = match doc.dict_get_str("words") {
        Some(Value::List(w)) => w.len(),
        _ => 0,
    };
    let n_tex = match doc.dict_get_str("tex_kinds") {
        Some(Value::Dict(d)) => d.len(),
        _ => 0,
    };
    let n_sel = match doc.dict_get_str("selectors") {
        Some(Value::List(s)) => s.len(),
        _ => 0,
    };
    std::fs::write(out_path, py_json_dumps(&doc, false) + "\n")
        .map_err(|e| format!("write {}: {e}", out_path.display()))?;
    Ok(format!(
        "extractor B: {n_words} records, {admitted} admitted, {n_tex} tex kinds, {n_sel} selectors"
    ))
}

#[allow(dead_code)]
fn unused(_: &Value) {
    let _ = py_repr;
}
