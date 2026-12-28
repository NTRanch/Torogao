//! Evaluator B: the independent second evaluator for extract_b.py.
//! Written separately from evaluator A: expressions pass a fail-closed
//! whitelist walk, then evaluate with Python semantics (short-circuit
//! boolean operators returning operands, slices, f-string conversions).

use std::collections::HashMap;

use tree_sitter::Node;
use torogao_geofunc::program::Program;

use crate::pyutil::*;
use crate::value::{py_cmp, py_eq, py_repr, py_str, PResult, Value};

const OK_CALLABLES: [&str; 8] = [
    "_dk", "_D", "frozenset", "tuple", "list", "set", "dict", "sorted",
];
const OK_METHODS: [&str; 2] = ["get", "update"];

fn bad<T>(msg: impl Into<String>) -> PResult<T> {
    Err(msg.into())
}

pub fn check_whitelist(prog: &Program, root: Node) -> PResult<()> {
    for n in walk_dfs(prog, root) {
        // ast.walk sees only named AST nodes; punctuation tokens
        // ("{", "(", ",") are not expressions and are not checked,
        // and comments are not ast nodes at all.
        if !n.is_named() || n.kind() == "comment" {
            continue;
        }
        match n.kind() {
            "call" => {
                let f = field(n, "function").ok_or("call without function")?;
                match f.kind() {
                    "identifier" => {
                        let name = text(prog, f);
                        if !OK_CALLABLES.contains(&name) {
                            return bad(format!("call to {name} refused"));
                        }
                    }
                    "attribute" => {
                        let attr = text(prog, field(f, "attribute").ok_or("method name")?);
                        if !OK_METHODS.contains(&attr) {
                            return bad(format!("method call .{attr} refused"));
                        }
                    }
                    _ => return bad("call shape refused"),
                }
            }
            "attribute" => {
                let attr = text(prog, field(n, "attribute").ok_or("attribute name")?);
                if OK_METHODS.contains(&attr) {
                    continue;
                }
                let obj = field(n, "object").ok_or("attribute object")?;
                if !(obj.kind() == "identifier" && text(prog, obj) == "math" && attr == "pi") {
                    return bad("attribute access refused");
                }
            }
            "binary_operator" => {
                let op = text(prog, field(n, "operator").ok_or("binop op")?);
                if !matches!(op, "+" | "-" | "*" | "%") {
                    return bad(format!("node BinOp refused ({op})"));
                }
            }
            "unary_operator" => {
                let op = text(prog, field(n, "operator").ok_or("unary op")?);
                if !matches!(op, "+" | "-") {
                    return bad(format!("node UnaryOp refused ({op})"));
                }
            }
            "comparison_operator" => {
                for c in all_children(n) {
                    if !c.is_named() {
                        let op = text(prog, c);
                        if !matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=" | "in" | "not in") {
                            return bad(format!("node Compare refused ({op})"));
                        }
                    }
                }
            }
            "integer" | "float" | "string" | "concatenated_string" | "string_start"
            | "string_content" | "string_end" | "escape_sequence" | "escape_interpolation"
            | "interpolation" | "format_specifier" | "format_expression" | "type_conversion"
            | "true" | "false" | "none" | "ellipsis" | "tuple" | "list" | "expression_list" | "dictionary"
            | "pair" | "dictionary_splat" | "set" | "identifier" | "not_operator"
            | "boolean_operator" | "conditional_expression" | "subscript" | "slice"
            | "keyword_argument" | "parenthesized_expression" | "argument_list" => {}
            kind => return bad(format!("node {kind} refused")),
        }
    }
    Ok(())
}

pub struct Scope {
    pub names: HashMap<String, Value>,
}

impl Scope {
    pub fn new() -> Self {
        let mut names = HashMap::new();
        for b in ["_dk", "_D", "frozenset", "tuple", "list", "set", "dict", "sorted"] {
            names.insert(b.to_string(), Value::Builtin(b));
        }
        names.insert("math".to_string(), Value::Module("math"));
        Scope { names }
    }

    pub fn value_of(&mut self, prog: &Program, node: Node) -> PResult<Value> {
        check_whitelist(prog, node)?;
        eval_b(prog, self, node)
    }

    pub fn value_of_text(&mut self, prog_src: &str) -> PResult<Value> {
        let prog = Program::parse(prog_src);
        if prog.has_error() {
            return bad("default text parse failed");
        }
        let stmt = prog
            .top_level()
            .into_iter()
            .next()
            .ok_or("empty expression text")?;
        let expr = if stmt.kind() == "expression_statement" {
            children(stmt)[0]
        } else {
            stmt
        };
        self.value_of(&prog, expr)
    }
}

struct Args {
    args: Vec<Value>,
    kw: Vec<(Option<String>, Value)>,
}

impl Args {
    fn kw_get(&self, name: &str) -> Option<Value> {
        self.kw
            .iter()
            .rev()
            .find(|(k, _)| k.as_deref() == Some(name))
            .map(|(_, v)| v.clone())
    }
}

fn eval_args(prog: &Program, scope: &mut Scope, node: Node) -> PResult<Args> {
    let arglist = field(node, "arguments").ok_or("call without arguments")?;
    let mut args = Vec::new();
    let mut kw: Vec<(Option<String>, Value)> = Vec::new();
    for child in children(arglist) {
        match child.kind() {
            "keyword_argument" => {
                let name = text(prog, field(child, "name").ok_or("kw name")?).to_string();
                let v = eval_b(prog, scope, field(child, "value").ok_or("kw value")?)?;
                kw.push((Some(name), v));
            }
            "list_splat" => {
                let inner = children(child);
                let v = eval_b(prog, scope, inner[0])?;
                args.extend(v.iter_values()?);
            }
            "dictionary_splat" => {
                let inner = children(child);
                match eval_b(prog, scope, inner[0])? {
                    Value::Dict(d) => {
                        for (k, v) in d {
                            match k {
                                Value::Str(s) => kw.push((Some(s), v)),
                                _ => return bad("** keys must be strings"),
                            }
                        }
                    }
                    _ => return bad("** of a non-dict"),
                }
            }
            _ => args.push(eval_b(prog, scope, child)?),
        }
    }
    Ok(Args { args, kw })
}

fn eval_b(prog: &Program, scope: &mut Scope, node: Node) -> PResult<Value> {
    match node.kind() {
        "integer" => Ok(Value::Int(parse_int_literal(text(prog, node))?)),
        "float" => Ok(Value::Float(parse_float_literal(text(prog, node))?)),
        "true" => Ok(Value::Bool(true)),
        "false" => Ok(Value::Bool(false)),
        "none" => Ok(Value::None),
        "identifier" => scope
            .names
            .get(text(prog, node))
            .cloned()
            .ok_or_else(|| format!("name {:?} is not defined", text(prog, node))),
        "string" => eval_fstring(prog, scope, node),
        "concatenated_string" => {
            let mut out = String::new();
            for child in children(node) {
                match eval_fstring(prog, scope, child)? {
                    Value::Str(s) => out.push_str(&s),
                    _ => return bad("concatenated non-string"),
                }
            }
            Ok(Value::Str(out))
        }
        "tuple" | "list" | "expression_list" => {
            let mut items = Vec::new();
            for child in children(node) {
                if child.kind() == "list_splat" {
                    let inner = children(child);
                    items.extend(eval_b(prog, scope, inner[0])?.iter_values()?);
                } else {
                    items.push(eval_b(prog, scope, child)?);
                }
            }
            Ok(if node.kind() == "list" {
                Value::List(items)
            } else {
                Value::Tuple(items)
            })
        }
        "set" => {
            let mut items: Vec<Value> = Vec::new();
            for child in children(node) {
                let vals = if child.kind() == "list_splat" {
                    let inner = children(child);
                    eval_b(prog, scope, inner[0])?.iter_values()?
                } else {
                    vec![eval_b(prog, scope, child)?]
                };
                for v in vals {
                    if !items.iter().any(|x| py_eq(x, &v)) {
                        items.push(v);
                    }
                }
            }
            Ok(Value::Set(items))
        }
        "dictionary" => {
            let mut d: Vec<(Value, Value)> = Vec::new();
            for child in children(node) {
                match child.kind() {
                    "pair" => {
                        let k = eval_b(prog, scope, field(child, "key").ok_or("pair key")?)?;
                        let v = eval_b(prog, scope, field(child, "value").ok_or("pair value")?)?;
                        set_entry(&mut d, k, v);
                    }
                    "dictionary_splat" => {
                        let inner = children(child);
                        match eval_b(prog, scope, inner[0])? {
                            Value::Dict(src) => {
                                for (k, v) in src {
                                    set_entry(&mut d, k, v);
                                }
                            }
                            _ => return bad("dict splat of a non-dict"),
                        }
                    }
                    _ => return bad("dictionary child"),
                }
            }
            Ok(Value::Dict(d))
        }
        "binary_operator" => {
            let op = text(prog, field(node, "operator").ok_or("binop op")?).to_string();
            let l = eval_b(prog, scope, field(node, "left").ok_or("binop left")?)?;
            let r = eval_b(prog, scope, field(node, "right").ok_or("binop right")?)?;
            b_binop(&op, &l, &r)
        }
        "unary_operator" => {
            let op = text(prog, field(node, "operator").ok_or("unary op")?);
            let v = eval_b(prog, scope, field(node, "argument").ok_or("unary arg")?)?;
            match op {
                "-" => match v {
                    Value::Int(i) => Ok(Value::Int(-i)),
                    Value::Float(f) => Ok(Value::Float(-f)),
                    Value::Bool(b) => Ok(Value::Int(-(b as i64))),
                    _ => bad("bad operand for unary -"),
                },
                "+" => match v {
                    Value::Bool(b) => Ok(Value::Int(b as i64)),
                    Value::Int(_) | Value::Float(_) => Ok(v),
                    _ => bad("bad operand for unary +"),
                },
                _ => bad("unary op"),
            }
        }
        "not_operator" => {
            let v = eval_b(prog, scope, field(node, "argument").ok_or("not arg")?)?;
            Ok(Value::Bool(!v.truthy()))
        }
        "boolean_operator" => {
            let op = text(prog, field(node, "operator").ok_or("boolop op")?).to_string();
            let left = eval_b(prog, scope, field(node, "left").ok_or("boolop left")?)?;
            match op.as_str() {
                "and" => {
                    if !left.truthy() {
                        Ok(left)
                    } else {
                        eval_b(prog, scope, field(node, "right").ok_or("boolop right")?)
                    }
                }
                "or" => {
                    if left.truthy() {
                        Ok(left)
                    } else {
                        eval_b(prog, scope, field(node, "right").ok_or("boolop right")?)
                    }
                }
                _ => bad("boolop"),
            }
        }
        "comparison_operator" => {
            let operands = children(node);
            let ops: Vec<String> = all_children(node)
                .iter()
                .filter(|c| !c.is_named())
                .map(|c| text(prog, *c).to_string())
                .collect();
            let mut left = eval_b(prog, scope, operands[0])?;
            for (i, op) in ops.iter().enumerate() {
                let right = eval_b(prog, scope, operands[i + 1])?;
                let ok = match op.as_str() {
                    "==" => py_eq(&left, &right),
                    "!=" => !py_eq(&left, &right),
                    "in" => right.contains(&left)?,
                    "not in" => !right.contains(&left)?,
                    "<" => py_cmp(&left, &right)? == std::cmp::Ordering::Less,
                    "<=" => py_cmp(&left, &right)? != std::cmp::Ordering::Greater,
                    ">" => py_cmp(&left, &right)? == std::cmp::Ordering::Greater,
                    ">=" => py_cmp(&left, &right)? != std::cmp::Ordering::Less,
                    _ => return bad(format!("compare {op}")),
                };
                if !ok {
                    return Ok(Value::Bool(false));
                }
                left = right;
            }
            Ok(Value::Bool(true))
        }
        "conditional_expression" => {
            let parts = children(node);
            if eval_b(prog, scope, parts[1])?.truthy() {
                eval_b(prog, scope, parts[0])
            } else {
                eval_b(prog, scope, parts[2])
            }
        }
        "subscript" => {
            let base = eval_b(prog, scope, field(node, "value").ok_or("subscript value")?)?;
            let sub = field(node, "subscript").ok_or("subscript index")?;
            if sub.kind() == "slice" {
                let parts = slice_parts(prog, sub);
                let mut get = |i: usize| -> PResult<Option<Value>> {
                    match parts.get(i) {
                        Some(Some(n)) => Ok(Some(eval_b(prog, scope, *n)?)),
                        _ => Ok(None),
                    }
                };
                let start = get(0)?;
                let stop = get(1)?;
                let step = get(2)?;
                apply_slice(&base, start.as_ref(), stop.as_ref(), step.as_ref())
            } else {
                let key = eval_b(prog, scope, sub)?;
                apply_index(&base, &key)
            }
        }
        "attribute" => {
            let obj = field(node, "object").ok_or("attribute object")?;
            let attr = text(prog, field(node, "attribute").ok_or("attribute name")?);
            if obj.kind() == "identifier" && text(prog, obj) == "math" && attr == "pi" {
                Ok(Value::Float(std::f64::consts::PI))
            } else {
                bad(format!("attribute {attr} refused"))
            }
        }
        "call" => eval_call(prog, scope, node),
        "parenthesized_expression" => {
            let inner = children(node);
            eval_b(prog, scope, inner[0])
        }
        kind => bad(format!("node {kind} refused")),
    }
}

fn eval_fstring(prog: &Program, scope: &mut Scope, node: Node) -> PResult<Value> {
    if !children(node).iter().any(|c| c.kind() == "interpolation") {
        return match plain_string_value(prog, node)? {
            Some(v) => Ok(v),
            None => bad("string shape"),
        };
    }
    let raw = string_is_raw(prog, node);
    let mut out = String::new();
    for child in children(node) {
        match child.kind() {
            "string_content" => out.push_str(&fstring_content(prog, child, raw)),
            "interpolation" => {
                let expr = field(child, "expression").ok_or("interpolation value")?;
                let v = eval_b(prog, scope, expr)?;
                let conv = children(child)
                    .into_iter()
                    .find(|c| c.kind() == "type_conversion")
                    .map(|c| text(prog, c).to_string());
                let spec_node = children(child)
                    .into_iter()
                    .find(|c| c.kind() == "format_specifier");
                let mut rendered = match conv.as_deref() {
                    Some("!r") => py_repr(&v),
                    Some("!s") => py_str(&v),
                    Some("!a") => ascii_of(&v),
                    _ => py_str(&v),
                };
                if let Some(sn) = spec_node {
                    let spec = build_spec(prog, scope, sn)?;
                    let target = if conv.is_some() {
                        Value::Str(rendered.clone())
                    } else {
                        v.clone()
                    };
                    rendered = py_format(&target, &spec)?;
                }
                out.push_str(&rendered);
            }
            _ => {}
        }
    }
    Ok(Value::Str(out))
}

fn build_spec(prog: &Program, scope: &mut Scope, spec_node: Node) -> PResult<String> {
    // The specifier's source text, with nested format expressions
    // evaluated and substituted.
    let full = text(prog, spec_node).to_string();
    let base = spec_node.start_byte();
    let mut pieces: Vec<(usize, usize, String)> = Vec::new();
    for n in walk_dfs(prog, spec_node) {
        if n.kind() == "format_expression" {
            let inner = children(n);
            let v = eval_b(prog, scope, inner[0])?;
            pieces.push((n.start_byte() - base, n.end_byte() - base, py_str(&v)));
        }
    }
    if pieces.is_empty() {
        return Ok(full);
    }
    pieces.sort();
    let mut out = String::new();
    let bytes = full.as_bytes();
    let mut pos = 0usize;
    for (s, e, val) in pieces {
        out.push_str(std::str::from_utf8(&bytes[pos..s]).map_err(|_| "spec utf8")?);
        out.push_str(&val);
        pos = e;
    }
    out.push_str(std::str::from_utf8(&bytes[pos..]).map_err(|_| "spec utf8")?);
    Ok(out)
}

fn ascii_of(v: &Value) -> String {
    let r = py_repr(v);
    let mut out = String::new();
    for c in r.chars() {
        let n = c as u32;
        if n < 0x7f {
            out.push(c);
        } else if n <= 0xff {
            out.push_str(&format!("\\x{:02x}", n));
        } else if n <= 0xffff {
            out.push_str(&format!("\\u{:04x}", n));
        } else {
            out.push_str(&format!("\\U{:08x}", n));
        }
    }
    out
}

fn eval_call(prog: &Program, scope: &mut Scope, node: Node) -> PResult<Value> {
    let func = field(node, "function").ok_or("call function")?;
    if func.kind() == "attribute" {
        let attr = text(prog, field(func, "attribute").ok_or("method name")?).to_string();
        let obj = field(func, "object").ok_or("method object")?;
        let ca = eval_args(prog, scope, node)?;
        return match attr.as_str() {
            "get" => {
                let base = eval_b(prog, scope, obj)?;
                let key = ca.args.first().ok_or("get key")?;
                let default = ca.args.get(1).cloned().unwrap_or(Value::None);
                Ok(base.dict_get(key).cloned().unwrap_or(default))
            }
            "update" => {
                let mut updates = ca.args.clone();
                if !ca.kw.is_empty() {
                    let mut d = Vec::new();
                    for (k, v) in &ca.kw {
                        if let Some(name) = k {
                            d.push((Value::Str(name.clone()), v.clone()));
                        }
                    }
                    updates.push(Value::Dict(d));
                }
                mutate_place(prog, scope, obj, &mut |target| {
                    for u in &updates {
                        target.dict_update(u);
                    }
                    Ok(())
                })?;
                Ok(Value::None)
            }
            _ => bad(format!("method .{attr} refused")),
        };
    }
    if func.kind() != "identifier" {
        return bad("call shape refused");
    }
    let callee = eval_b(prog, scope, func)?;
    let name = match &callee {
        Value::Builtin(b) => *b,
        _ => return bad("callable is not a whitelisted builtin"),
    };
    let ca = eval_args(prog, scope, node)?;
    call_builtin_b(name, &ca)
}

fn mutate_place(
    prog: &Program,
    scope: &mut Scope,
    node: Node,
    f: &mut dyn FnMut(&mut Value) -> PResult<()>,
) -> PResult<()> {
    match node.kind() {
        "identifier" => {
            let name = text(prog, node).to_string();
            match scope.names.get_mut(&name) {
                Some(v) => f(v),
                None => bad(format!("name {name} is not defined")),
            }
        }
        "parenthesized_expression" => mutate_place(prog, scope, children(node)[0], f),
        "subscript" => {
            let base = field(node, "value").ok_or("place base")?;
            let sub = field(node, "subscript").ok_or("place index")?;
            let key = eval_b(prog, scope, sub)?;
            mutate_place(prog, scope, base, &mut |holder| match holder {
                Value::Dict(_) => {
                    let pos = match &*holder {
                        Value::Dict(d) => d.iter().position(|(k, _)| py_eq(k, &key)),
                        _ => unreachable!(),
                    };
                    match pos {
                        Some(i) => match holder {
                            Value::Dict(d) => f(&mut d[i].1),
                            _ => unreachable!(),
                        },
                        None => bad(format!("KeyError: {}", py_repr(&key))),
                    }
                }
                Value::List(v) => {
                    let i = key.as_i64().ok_or("list index")?;
                    let n = v.len() as i64;
                    let j = if i < 0 { i + n } else { i };
                    if j < 0 || j >= n {
                        return bad("list index out of range");
                    }
                    f(&mut v[j as usize])
                }
                _ => bad("place is not a container"),
            })
        }
        _ => {
            let mut v = eval_b(prog, scope, node)?;
            f(&mut v)
        }
    }
}

pub fn bind_target(
    prog: &Program,
    scope: &mut Scope,
    target: Node,
    value: Value,
) -> PResult<()> {
    match target.kind() {
        "identifier" => {
            scope
                .names
                .insert(text(prog, target).to_string(), value);
            Ok(())
        }
        "pattern_list" | "tuple_pattern" | "list_pattern" => {
            let pats = children(target);
            let vals = value.iter_values()?;
            if pats.len() != vals.len() {
                return bad("unpack length mismatch");
            }
            for (p, v) in pats.into_iter().zip(vals) {
                bind_target(prog, scope, p, v)?;
            }
            Ok(())
        }
        "subscript" => {
            let base = field(target, "value").ok_or("bind base")?;
            let sub = field(target, "subscript").ok_or("bind index")?;
            if sub.kind() == "slice" {
                return bad("slice bind");
            }
            let key = scope.value_of(prog, sub)?;
            let mut holder = scope.value_of(prog, base)?;
            match &mut holder {
                Value::Dict(_) => holder.dict_insert(key, value.clone()),
                Value::List(v) => {
                    let i = key.as_i64().ok_or("list index")?;
                    let n = v.len() as i64;
                    let j = if i < 0 { i + n } else { i };
                    if j < 0 || j >= n {
                        return bad("list assignment index out of range");
                    }
                    v[j as usize] = value.clone();
                }
                _ => return bad("bind target is not a container"),
            }
            // Write the mutated holder back through the base place.
            assign_place(prog, scope, base, holder)
        }
        kind => bad(format!("bind target {kind}")),
    }
}

fn assign_place(
    prog: &Program,
    scope: &mut Scope,
    target: Node,
    value: Value,
) -> PResult<()> {
    match target.kind() {
        "identifier" => {
            scope
                .names
                .insert(text(prog, target).to_string(), value);
            Ok(())
        }
        "parenthesized_expression" => assign_place(prog, scope, children(target)[0], value),
        _ => bad("place writeback"),
    }
}

fn set_entry(d: &mut Vec<(Value, Value)>, key: Value, val: Value) {
    if let Some(slot) = d.iter_mut().find(|(k, _)| py_eq(k, &key)) {
        slot.1 = val;
    } else {
        d.push((key, val));
    }
}

fn b_binop(op: &str, l: &Value, r: &Value) -> PResult<Value> {
    use Value::*;
    match op {
        "+" => match (l, r) {
            (Int(a), Int(b)) => Ok(Int(a + b)),
            (Str(a), Str(b)) => Ok(Str(format!("{a}{b}"))),
            (List(a), List(b)) => Ok(List([a.clone(), b.clone()].concat())),
            (Tuple(a), Tuple(b)) => Ok(Tuple([a.clone(), b.clone()].concat())),
            _ if l.as_f64().is_some() && r.as_f64().is_some() => {
                Ok(Float(l.as_f64().unwrap() + r.as_f64().unwrap()))
            }
            _ => bad("unsupported operand +"),
        },
        "-" => {
            if matches!(l, Int(_) | Bool(_)) && matches!(r, Int(_) | Bool(_)) {
                Ok(Int(l.as_i64().unwrap() - r.as_i64().unwrap()))
            } else if l.as_f64().is_some() && r.as_f64().is_some() {
                Ok(Float(l.as_f64().unwrap() - r.as_f64().unwrap()))
            } else {
                bad("unsupported operand -")
            }
        }
        "*" => match (l, r) {
            (Str(s), Int(n)) | (Int(n), Str(s)) => {
                Ok(Str(if *n <= 0 { String::new() } else { s.repeat(*n as usize) }))
            }
            (List(items), Int(n)) | (Int(n), List(items)) => {
                let mut out = Vec::new();
                for _ in 0..(*n).max(0) {
                    out.extend(items.iter().cloned());
                }
                Ok(List(out))
            }
            (Tuple(items), Int(n)) | (Int(n), Tuple(items)) => {
                let mut out = Vec::new();
                for _ in 0..(*n).max(0) {
                    out.extend(items.iter().cloned());
                }
                Ok(Tuple(out))
            }
            _ if l.as_f64().is_some() && r.as_f64().is_some() => {
                if matches!(l, Int(_) | Bool(_)) && matches!(r, Int(_) | Bool(_)) {
                    Ok(Int(l.as_i64().unwrap() * r.as_i64().unwrap()))
                } else {
                    Ok(Float(l.as_f64().unwrap() * r.as_f64().unwrap()))
                }
            }
            _ => bad("unsupported operand *"),
        },
        "%" => match (l, r) {
            (Int(a), Int(b)) => {
                if *b == 0 {
                    return bad("integer modulo by zero");
                }
                Ok(Int(((a % b) + b) % b))
            }
            _ if l.as_f64().is_some() && r.as_f64().is_some() => {
                let (a, b) = (l.as_f64().unwrap(), r.as_f64().unwrap());
                if b == 0.0 {
                    return bad("float modulo by zero");
                }
                Ok(Float(a - b * (a / b).floor()))
            }
            _ => bad("unsupported operand %"),
        },
        _ => bad(format!("binop {op} refused")),
    }
}

fn call_builtin_b(name: &str, ca: &Args) -> PResult<Value> {
    match name {
        "_dk" => {
            let sunset = ca
                .args
                .first()
                .cloned()
                .or_else(|| ca.kw_get("sunset"))
                .ok_or("dk sunset")?;
            let note = ca
                .args
                .get(1)
                .cloned()
                .or_else(|| ca.kw_get("note"))
                .ok_or("dk note")?;
            let current_in = ca
                .args
                .get(2)
                .cloned()
                .or_else(|| ca.kw_get("current_in"))
                .unwrap_or(Value::None);
            let mut d = vec![
                (Value::Str("sunset".to_string()), sunset),
                (Value::Str("note".to_string()), note),
            ];
            if !matches!(current_in, Value::None) {
                d.push((Value::Str("current_in".to_string()), current_in));
            }
            Ok(Value::Dict(d))
        }
        "_D" => {
            let pf = ca.args.first().cloned().ok_or("D pf")?;
            let mut form = ca.args.get(1).cloned().unwrap_or(Value::None);
            let mut map: Vec<(Value, Value)> = Vec::new();
            for (k, v) in &ca.kw {
                match k.as_deref() {
                    Some("form") => form = v.clone(),
                    Some(other) => map.push((Value::Str(other.to_string()), v.clone())),
                    None => return bad("D with ** key"),
                }
            }
            Ok(Value::Dict(vec![
                (Value::Str("pf".to_string()), pf),
                (Value::Str("map".to_string()), Value::Dict(map)),
                (Value::Str("form".to_string()), form),
            ]))
        }
        "list" => Ok(Value::List(
            ca.args.first().map(|v| v.iter_values()).transpose()?.unwrap_or_default(),
        )),
        "tuple" => Ok(Value::Tuple(
            ca.args.first().map(|v| v.iter_values()).transpose()?.unwrap_or_default(),
        )),
        "set" | "frozenset" => {
            let mut out: Vec<Value> = Vec::new();
            if let Some(src) = ca.args.first() {
                for v in src.iter_values()? {
                    if !out.iter().any(|x| py_eq(x, &v)) {
                        out.push(v);
                    }
                }
            }
            Ok(Value::Set(out))
        }
        "dict" => {
            let mut d: Vec<(Value, Value)> = Vec::new();
            if let Some(src) = ca.args.first() {
                match src {
                    Value::Dict(m) => {
                        for (k, v) in m {
                            set_entry(&mut d, k.clone(), v.clone());
                        }
                    }
                    other => {
                        for pair in other.iter_values()? {
                            let kv = pair.iter_values()?;
                            if kv.len() != 2 {
                                return bad("dict pair length");
                            }
                            set_entry(&mut d, kv[0].clone(), kv[1].clone());
                        }
                    }
                }
            }
            for (k, v) in &ca.kw {
                match k {
                    Some(n) => set_entry(&mut d, Value::Str(n.clone()), v.clone()),
                    None => return bad("dict with ** key"),
                }
            }
            Ok(Value::Dict(d))
        }
        "sorted" => {
            let src = ca.args.first().ok_or("sorted arg")?;
            let mut items = src.iter_values()?;
            let reverse = ca.kw_get("reverse").map(|v| v.truthy()).unwrap_or(false);
            if ca.kw_get("key").map(|v| !matches!(v, Value::None)).unwrap_or(false) {
                return bad("sorted with a key function refused");
            }
            let mut err: Option<String> = None;
            items.sort_by(|a, b| match py_cmp(a, b) {
                Ok(o) => o,
                Err(e) => {
                    if err.is_none() {
                        err = Some(e);
                    }
                    std::cmp::Ordering::Equal
                }
            });
            if let Some(e) = err {
                return Err(e);
            }
            if reverse {
                items.reverse();
            }
            Ok(Value::List(items))
        }
        _ => bad(format!("call to {name} refused")),
    }
}

/// extract_b's split_top: split on commas at bracket depth 0 outside
/// quotes.
pub fn split_top(text_in: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let chars: Vec<char> = text_in.chars().collect();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                if c == '\\' {
                    i += 1;
                } else if c == q {
                    quote = None;
                }
            }
            None => match c {
                '\'' | '"' => quote = Some(c),
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    parts.push(chars[start..i].iter().collect::<String>());
                    start = i + 1;
                }
                _ => {}
            },
        }
        i += 1;
    }
    parts.push(chars[start..].iter().collect::<String>());
    parts
        .iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

/// extract_b's parse_params (string surgery).
pub fn parse_params_b(scope: &mut Scope, sig: &str) -> PResult<Vec<Value>> {
    let mut params = Vec::new();
    let mut kind = "pos";
    for piece in split_top(sig) {
        if piece == "*" {
            kind = "kw";
            continue;
        }
        if let Some(rest) = piece.strip_prefix("**") {
            params.push(param_b(rest.trim(), "varkw", None));
            continue;
        }
        if let Some(rest) = piece.strip_prefix('*') {
            params.push(param_b(rest.trim(), "varpos", None));
            kind = "kw";
            continue;
        }
        if let Some(eq) = piece.find('=') {
            let (name, dflt) = piece.split_at(eq);
            let value = scope.value_of_text(dflt[1..].trim())?;
            params.push(param_b(
                name.trim(),
                kind,
                Some(crate::value::jsonable(&value)),
            ));
        } else {
            params.push(param_b(piece.trim(), kind, None));
        }
    }
    Ok(params)
}

fn param_b(name: &str, kind: &str, default: Option<Value>) -> Value {
    let (has, dflt) = match default {
        Some(v) => (true, v),
        None => (false, Value::None),
    };
    Value::Dict(vec![
        (Value::Str("name".to_string()), Value::Str(name.to_string())),
        (Value::Str("kind".to_string()), Value::Str(kind.to_string())),
        (Value::Str("has_default".to_string()), Value::Bool(has)),
        (Value::Str("default".to_string()), dflt),
    ])
}
