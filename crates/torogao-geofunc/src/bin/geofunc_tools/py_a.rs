//! Evaluator A: a from-scratch data-expression evaluator over the
//! tree-sitter parse, mirroring extract_a.py's `Evaluator` (and, under
//! Profile::Cases, build_corpus_manifest.py's `Eval`). Anything outside
//! the understood subset is a Fail (Err), never a guess.

use std::collections::HashMap;

use tree_sitter::Node;
use torogao_geofunc::program::Program;

use crate::pyutil::*;
use crate::value::{py_cmp, py_eq, py_repr, py_str, PResult, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Registry, // extract_a.py
    Cases,    // build_corpus_manifest.py / run_gval.py
}

pub struct Evaluator<'p> {
    pub prog: &'p Program,
    pub env: HashMap<String, Value>,
    pub profile: Profile,
}

pub struct CallArgs {
    pub args: Vec<Value>,
    pub kw: Vec<(Option<String>, Value)>,
}

impl CallArgs {
    pub fn kw_get(&self, name: &str) -> Option<Value> {
        self.kw
            .iter()
            .rev()
            .find(|(k, _)| k.as_deref() == Some(name))
            .map(|(_, v)| v.clone())
    }
    pub fn kw_map(&self) -> Value {
        let mut d = Vec::new();
        for (k, v) in &self.kw {
            if let Some(name) = k {
                d.push((Value::Str(name.clone()), v.clone()));
            }
        }
        Value::Dict(d)
    }
}

impl<'p> Evaluator<'p> {
    pub fn new(prog: &'p Program, profile: Profile) -> Self {
        Evaluator {
            prog,
            env: HashMap::new(),
            profile,
        }
    }

    fn fail<T>(&self, msg: impl Into<String>) -> PResult<T> {
        Err(msg.into())
    }

    pub fn ev(&mut self, node: Node) -> PResult<Value> {
        match node.kind() {
            "integer" => Ok(Value::Int(parse_int_literal(text(self.prog, node))?)),
            "float" => Ok(Value::Float(parse_float_literal(text(self.prog, node))?)),
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "none" => Ok(Value::None),
            "identifier" => {
                let name = text(self.prog, node);
                match self.env.get(name) {
                    Some(v) => Ok(v.clone()),
                    None => self.fail(format!("unbound name {name:?}")),
                }
            }
            "string" => self.ev_string(node),
            "concatenated_string" => {
                let mut out = String::new();
                for child in children(node) {
                    match self.ev_string(child)? {
                        Value::Str(s) => out.push_str(&s),
                        _ => return self.fail("concatenated non-string"),
                    }
                }
                Ok(Value::Str(out))
            }
            "tuple" | "list" | "expression_list" => {
                let mut items = Vec::new();
                for child in children(node) {
                    if child.kind() == "list_splat" {
                        let inner = children(child);
                        let v = self.ev(inner[0])?;
                        items.extend(v.iter_values()?);
                    } else {
                        items.push(self.ev(child)?);
                    }
                }
                if node.kind() == "list" {
                    Ok(Value::List(items))
                } else {
                    Ok(Value::Tuple(items))
                }
            }
            "set" => {
                let mut items: Vec<Value> = Vec::new();
                for child in children(node) {
                    let v = if child.kind() == "list_splat" {
                        let inner = children(child);
                        self.ev(inner[0])?
                    } else {
                        self.ev(child)?
                    };
                    let vals = if child.kind() == "list_splat" {
                        v.iter_values()?
                    } else {
                        vec![v]
                    };
                    for x in vals {
                        if !items.iter().any(|y| py_eq(y, &x)) {
                            items.push(x);
                        }
                    }
                }
                Ok(Value::Set(items))
            }
            "dictionary" => {
                let mut d: Vec<(Value, Value)> = Vec::new();
                for child in children(node) {
                    if child.kind() == "pair" {
                        let k = self.ev(field(child, "key").ok_or("pair without key")?)?;
                        let v = self.ev(field(child, "value").ok_or("pair without value")?)?;
                        dict_set(&mut d, k, v);
                    } else if child.kind() == "dictionary_splat" {
                        let inner = children(child);
                        let v = self.ev(inner[0])?;
                        match v {
                            Value::Dict(src) => {
                                for (k, val) in src {
                                    dict_set(&mut d, k, val);
                                }
                            }
                            _ => return self.fail("dict splat of a non-dict"),
                        }
                    } else {
                        return self.fail(format!("dictionary child {}", child.kind()));
                    }
                }
                Ok(Value::Dict(d))
            }
            "binary_operator" => {
                let op = text(self.prog, field(node, "operator").ok_or("binop without op")?)
                    .to_string();
                match self.profile {
                    Profile::Registry => {
                        if !matches!(op.as_str(), "+" | "-" | "*" | "%") {
                            return self.fail(format!("binop {op} not supported"));
                        }
                    }
                    Profile::Cases => {
                        if op != "+" {
                            return self.fail(format!("binop {op} not supported"));
                        }
                    }
                }
                let l = self.ev(field(node, "left").ok_or("binop without left")?)?;
                let r = self.ev(field(node, "right").ok_or("binop without right")?)?;
                binop(&op, &l, &r)
            }
            "unary_operator" => {
                let op = text(self.prog, field(node, "operator").ok_or("unary without op")?)
                    .to_string();
                let v = self.ev(field(node, "argument").ok_or("unary without arg")?)?;
                match op.as_str() {
                    "-" => neg(&v),
                    "+" => pos(&v),
                    _ => self.fail(format!("unary {op} not supported")),
                }
            }
            "not_operator" => {
                let v = self.ev(field(node, "argument").ok_or("not without arg")?)?;
                Ok(Value::Bool(!v.truthy()))
            }
            "boolean_operator" => {
                // extract_a's Evaluator evaluates every operand, then
                // folds with all()/any() — no short-circuit.
                let op = text(self.prog, field(node, "operator").ok_or("boolop without op")?)
                    .to_string();
                let mut vals = Vec::new();
                self.collect_bool(node, &op, &mut vals)?;
                let mut out = Vec::new();
                for n in vals {
                    out.push(self.ev(n)?);
                }
                match op.as_str() {
                    "and" => Ok(Value::Bool(out.iter().all(|v| v.truthy()))),
                    "or" => Ok(Value::Bool(out.iter().any(|v| v.truthy()))),
                    _ => self.fail(format!("boolop {op}")),
                }
            }
            "comparison_operator" => {
                let operands: Vec<Node> = children(node);
                let ops: Vec<String> = all_children(node)
                    .iter()
                    .filter(|c| !c.is_named())
                    .map(|c| text(self.prog, *c).to_string())
                    .collect();
                if operands.len() != ops.len() + 1 {
                    return self.fail("comparison shape");
                }
                let mut left = self.ev(operands[0])?;
                for (i, op) in ops.iter().enumerate() {
                    let right = self.ev(operands[i + 1])?;
                    let ok = compare(op, &left, &right, self.profile)?;
                    if !ok {
                        return Ok(Value::Bool(false));
                    }
                    left = right;
                }
                Ok(Value::Bool(true))
            }
            "conditional_expression" => {
                let parts = children(node);
                if parts.len() != 3 {
                    return self.fail("conditional shape");
                }
                let (body, test, orelse) = (parts[0], parts[1], parts[2]);
                if self.ev(test)?.truthy() {
                    self.ev(body)
                } else {
                    self.ev(orelse)
                }
            }
            "subscript" => {
                match self.profile {
                    Profile::Cases => self.fail("subscript not supported"),
                    Profile::Registry => {
                        let sub = field(node, "subscript").ok_or("subscript without index")?;
                        if sub.kind() == "slice" {
                            return self.fail("slice not supported");
                        }
                        let base = self.ev(field(node, "value").ok_or("subscript without value")?)?;
                        let key = self.ev(sub)?;
                        apply_index(&base, &key)
                    }
                }
            }
            "attribute" => {
                let obj = field(node, "object").ok_or("attribute without object")?;
                let attr = text(self.prog, field(node, "attribute").ok_or("attribute name")?);
                if obj.kind() == "identifier" && text(self.prog, obj) == "math" && attr == "pi" {
                    Ok(Value::Float(std::f64::consts::PI))
                } else {
                    self.fail(format!("attribute {attr:?} not supported"))
                }
            }
            "call" => self.call(node),
            "parenthesized_expression" => {
                let inner = children(node);
                if inner.len() == 1 {
                    self.ev(inner[0])
                } else {
                    self.fail("parenthesised shape")
                }
            }
            kind => self.fail(format!("expression {kind} not supported")),
        }
    }

    fn collect_bool(&self, node: Node<'p>, op: &str, out: &mut Vec<Node<'p>>) -> PResult<()> {
        if node.kind() == "boolean_operator"
            && text(self.prog, field(node, "operator").ok_or("boolop op")?) == op
        {
            self.collect_bool(field(node, "left").ok_or("boolop left")?, op, out)?;
            self.collect_bool(field(node, "right").ok_or("boolop right")?, op, out)?;
            Ok(())
        } else {
            out.push(node);
            Ok(())
        }
    }

    fn ev_string(&mut self, node: Node) -> PResult<Value> {
        if !children(node).iter().any(|c| c.kind() == "interpolation") {
            return match plain_string_value(self.prog, node)? {
                Some(v) => Ok(v),
                None => self.fail("string shape"),
            };
        }
        // f-string: both Python evaluators append str(part) for each
        // FormattedValue, ignoring conversion and format spec.
        let raw = string_is_raw(self.prog, node);
        let mut out = String::new();
        for child in children(node) {
            match child.kind() {
                "string_content" => out.push_str(&fstring_content(self.prog, child, raw)),
                "interpolation" => {
                    let expr = field(child, "expression").ok_or("interpolation value")?;
                    let v = self.ev(expr)?;
                    out.push_str(&py_str(&v));
                }
                _ => {}
            }
        }
        Ok(Value::Str(out))
    }

    pub fn call_args(&mut self, node: Node) -> PResult<CallArgs> {
        let arglist = field(node, "arguments").ok_or("call without arguments")?;
        let mut args = Vec::new();
        let mut kw: Vec<(Option<String>, Value)> = Vec::new();
        for child in children(arglist) {
            match child.kind() {
                "keyword_argument" => {
                    let name = text(
                        self.prog,
                        field(child, "name").ok_or("keyword without name")?,
                    )
                    .to_string();
                    let v = self.ev(field(child, "value").ok_or("keyword without value")?)?;
                    kw.push((Some(name), v));
                }
                "list_splat" => {
                    let inner = children(child);
                    let v = self.ev(inner[0])?;
                    args.extend(v.iter_values()?);
                }
                "dictionary_splat" => {
                    let inner = children(child);
                    let v = self.ev(inner[0])?;
                    match v {
                        Value::Dict(d) => {
                            for (k, val) in d {
                                match k {
                                    Value::Str(s) => kw.push((Some(s), val)),
                                    _ => return self.fail("** keys must be strings"),
                                }
                            }
                        }
                        _ => return self.fail("** of a non-dict"),
                    }
                }
                _ => args.push(self.ev(child)?),
            }
        }
        Ok(CallArgs { args, kw })
    }

    fn call(&mut self, node: Node) -> PResult<Value> {
        let func = field(node, "function").ok_or("call without function")?;
        if func.kind() == "identifier" {
            let name = text(self.prog, func).to_string();
            return self.call_named(&name, node);
        }
        if func.kind() == "attribute" {
            let attr = text(self.prog, field(func, "attribute").ok_or("method name")?)
                .to_string();
            let obj = field(func, "object").ok_or("method object")?;
            return self.call_method(obj, &attr, node);
        }
        self.fail("unsupported call shape")
    }

    fn call_named(&mut self, name: &str, node: Node) -> PResult<Value> {
        match self.profile {
            Profile::Registry => match name {
                "_dk" => {
                    let ca = self.call_args(node)?;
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
                    let ca = self.call_args(node)?;
                    let pf = ca.args.first().cloned().ok_or("D pf")?;
                    let mut form = Value::None;
                    let mut map: Vec<(Value, Value)> = Vec::new();
                    // positional form is the second positional parameter
                    if let Some(f) = ca.args.get(1) {
                        form = f.clone();
                    }
                    for (k, v) in &ca.kw {
                        match k.as_deref() {
                            Some("form") => form = v.clone(),
                            Some(other) => {
                                map.push((Value::Str(other.to_string()), v.clone()))
                            }
                            None => return self.fail("D with ** key"),
                        }
                    }
                    Ok(Value::Dict(vec![
                        (Value::Str("pf".to_string()), pf),
                        (Value::Str("map".to_string()), Value::Dict(map)),
                        (Value::Str("form".to_string()), form),
                    ]))
                }
                "frozenset" | "tuple" | "list" | "set" | "dict" | "sorted" => {
                    let ca = self.call_args(node)?;
                    call_builtin(name, &ca)
                }
                _ => self.fail(format!("call to {name:?} not supported")),
            },
            Profile::Cases => match name {
                "G" => {
                    let ca = self.call_args(node)?;
                    let expr = ca.args.first().ok_or("G arg")?;
                    Ok(Value::Str(format!(
                        "def geometry():\n    return {}\n",
                        py_str(expr)
                    )))
                }
                "P" => {
                    let ca = self.call_args(node)?;
                    let head = ca.kw_get("head").unwrap_or(Value::Str(String::new()));
                    let mut out = py_str(&head);
                    out.push_str("def geometry():\n");
                    for ln in &ca.args {
                        out.push_str(&format!("    {}\n", py_str(ln)));
                    }
                    Ok(Value::Str(out))
                }
                "dict" => {
                    let ca = self.call_args(node)?;
                    if ca.args.is_empty() {
                        Ok(ca.kw_map())
                    } else {
                        call_builtin("dict", &ca)
                    }
                }
                "list" => {
                    let ca = self.call_args(node)?;
                    call_builtin("list", &ca)
                }
                _ => self.fail(format!("call {name}")),
            },
        }
    }

    fn call_method(&mut self, obj: Node, attr: &str, node: Node) -> PResult<Value> {
        match self.profile {
            Profile::Registry => match attr {
                "get" => {
                    let base = self.ev(obj)?;
                    let ca = self.call_args(node)?;
                    let key = ca.args.first().ok_or("get key")?;
                    let default = ca.args.get(1).cloned().unwrap_or(Value::None);
                    Ok(base.dict_get(key).cloned().unwrap_or(default))
                }
                "update" => {
                    let ca = self.call_args(node)?;
                    let mut updates: Vec<Value> = ca.args.clone();
                    if !ca.kw.is_empty() {
                        updates.push(ca.kw_map());
                    }
                    self.with_place(obj, &mut |target| {
                        for u in &updates {
                            target.dict_update(u);
                        }
                        Ok(())
                    })?;
                    Ok(Value::None)
                }
                _ => self.fail(format!("method {attr} not supported")),
            },
            Profile::Cases => match attr {
                "format" => {
                    let base = self.ev(obj)?;
                    let ca = self.call_args(node)?;
                    let template = match &base {
                        Value::Str(s) => s.clone(),
                        _ => return self.fail("format on a non-string"),
                    };
                    let kw: Vec<(String, Value)> = ca
                        .kw
                        .iter()
                        .filter_map(|(k, v)| k.clone().map(|name| (name, v.clone())))
                        .collect();
                    py_str_format(&template, &ca.args, &kw)
                        .map(Value::Str)
                }
                "replace" => {
                    let base = self.ev(obj)?;
                    let ca = self.call_args(node)?;
                    let old = ca.args.first().ok_or("replace old")?;
                    let new = ca.args.get(1).ok_or("replace new")?;
                    match (&base, old, new) {
                        (Value::Str(s), Value::Str(o), Value::Str(n)) => {
                            let count = ca.args.get(2).and_then(|v| v.as_i64());
                            let out = match count {
                                Some(c) if c >= 0 => s.replacen(o.as_str(), n.as_str(), c as usize),
                                _ => s.replace(o.as_str(), n.as_str()),
                            };
                            Ok(Value::Str(out))
                        }
                        _ => self.fail("replace on non-strings"),
                    }
                }
                "join" => {
                    let base = self.ev(obj)?;
                    let ca = self.call_args(node)?;
                    let items = ca.args.first().ok_or("join arg")?;
                    let sep = match &base {
                        Value::Str(s) => s.clone(),
                        _ => return self.fail("join on a non-string"),
                    };
                    let mut parts = Vec::new();
                    for it in items.iter_values()? {
                        match it {
                            Value::Str(s) => parts.push(s),
                            _ => return self.fail("join of a non-string"),
                        }
                    }
                    Ok(Value::Str(parts.join(&sep)))
                }
                _ => self.fail(format!("method {attr} not supported")),
            },
        }
    }

    /// Run `f` against the value a place expression denotes, mutating
    /// the binding in place where the place is a name/subscript chain.
    pub fn with_place(
        &mut self,
        node: Node,
        f: &mut dyn FnMut(&mut Value) -> PResult<()>,
    ) -> PResult<()> {
        match node.kind() {
            "identifier" => {
                let name = text(self.prog, node).to_string();
                match self.env.get_mut(&name) {
                    Some(v) => f(v),
                    None => self.fail(format!("unbound place {name}")),
                }
            }
            "parenthesized_expression" => {
                let inner = children(node);
                self.with_place(inner[0], f)
            }
            "subscript" => {
                let base = field(node, "value").ok_or("place base")?;
                let sub = field(node, "subscript").ok_or("place index")?;
                if sub.kind() == "slice" {
                    return self.fail("slice place");
                }
                let key = self.ev(sub)?;
                self.with_place(base, &mut |target| index_mut(target, &key, f))
            }
            _ => {
                // A computed object: mutate a throwaway copy, as Python
                // would mutate the temporary object itself.
                let mut v = self.ev(node)?;
                f(&mut v)
            }
        }
    }

    pub fn assign(&mut self, target: Node, value: Value) -> PResult<()> {
        match target.kind() {
            "identifier" => {
                let name = text(self.prog, target).to_string();
                self.env.insert(name, value);
                Ok(())
            }
            "pattern_list" | "tuple_pattern" | "list_pattern" => {
                let pats: Vec<Node> = children(target)
                    .into_iter()
                    .filter(|n| n.is_named())
                    .collect();
                let vals = value.iter_values()?;
                if pats.len() != vals.len() {
                    return self.fail("unpack length mismatch");
                }
                for (p, v) in pats.into_iter().zip(vals) {
                    self.assign(p, v)?;
                }
                Ok(())
            }
            "subscript" => {
                let base = field(target, "value").ok_or("assign base")?;
                let sub = field(target, "subscript").ok_or("assign index")?;
                if sub.kind() == "slice" {
                    return self.fail("slice assign");
                }
                let key = self.ev(sub)?;
                self.with_place(base, &mut |holder| {
                    index_set(holder, &key, value.clone())
                })
            }
            kind => self.fail(format!("assign target {kind} not supported")),
        }
    }

    pub fn exec_stmt(
        &mut self,
        stmt: Node,
        on_word: &mut dyn FnMut(&mut Evaluator, Node) -> PResult<()>,
    ) -> PResult<()> {
        match stmt.kind() {
            "assignment" => {
                // Chained targets: a = b = value nests to the right.
                let mut targets = Vec::new();
                let mut cur = stmt;
                loop {
                    targets.push(field(cur, "left").ok_or("assign left")?);
                    let right = field(cur, "right").ok_or("assign right")?;
                    if right.kind() == "assignment" {
                        cur = right;
                    } else {
                        let value = self.ev(right)?;
                        for t in targets {
                            self.assign(t, value.clone())?;
                        }
                        return Ok(());
                    }
                }
            }
            "if_statement" | "elif_clause" => self.exec_if(stmt, on_word),
            "call" => {
                if is_call_to(self.prog, stmt, "W") {
                    on_word(self, stmt)
                } else {
                    self.ev(stmt)?;
                    Ok(())
                }
            }
            kind => self.fail(format!("statement {kind} not supported in a table loop")),
        }
    }

    fn exec_if(
        &mut self,
        stmt: Node,
        on_word: &mut dyn FnMut(&mut Evaluator, Node) -> PResult<()>,
    ) -> PResult<()> {
        let mut cur = stmt;
        loop {
            let cond = field(cur, "condition").ok_or("if condition")?;
            if self.ev(cond)?.truthy() {
                let body = field(cur, "consequence").ok_or("if consequence")?;
                for s in self.prog.statements(body) {
                    self.exec_stmt(s, on_word)?;
                }
                return Ok(());
            }
            match field(cur, "alternative") {
                None => return Ok(()),
                Some(alt) => match alt.kind() {
                    "elif_clause" => cur = alt,
                    "else_clause" => {
                        let body = field(alt, "body").ok_or("else body")?;
                        for s in self.prog.statements(body) {
                            self.exec_stmt(s, on_word)?;
                        }
                        return Ok(());
                    }
                    _ => return self.fail("if alternative shape"),
                },
            }
        }
    }
}

pub fn dict_set(d: &mut Vec<(Value, Value)>, key: Value, val: Value) {
    if let Some(slot) = d.iter_mut().find(|(k, _)| py_eq(k, &key)) {
        slot.1 = val;
    } else {
        d.push((key, val));
    }
}

pub fn index_mut(
    target: &mut Value,
    key: &Value,
    f: &mut dyn FnMut(&mut Value) -> PResult<()>,
) -> PResult<()> {
    match target {
        Value::Dict(_) => {
            let pos = match target {
                Value::Dict(d) => d.iter().position(|(k, _)| py_eq(k, key)),
                _ => unreachable!(),
            };
            match pos {
                Some(i) => match target {
                    Value::Dict(d) => f(&mut d[i].1),
                    _ => unreachable!(),
                },
                None => Err(format!("KeyError: {}", py_repr(key))),
            }
        }
        Value::List(v) => {
            let i = key.as_i64().ok_or("list index must be int")?;
            let n = v.len() as i64;
            let j = if i < 0 { i + n } else { i };
            if j < 0 || j >= n {
                return Err("list index out of range".to_string());
            }
            f(&mut v[j as usize])
        }
        _ => Err("place is not a container".to_string()),
    }
}

pub fn index_set(target: &mut Value, key: &Value, value: Value) -> PResult<()> {
    match target {
        Value::Dict(_) => {
            target.dict_insert(key.clone(), value);
            Ok(())
        }
        Value::List(v) => {
            let i = key.as_i64().ok_or("list index must be int")?;
            let n = v.len() as i64;
            let j = if i < 0 { i + n } else { i };
            if j < 0 || j >= n {
                return Err("list assignment index out of range".to_string());
            }
            v[j as usize] = value;
            Ok(())
        }
        _ => Err("place is not a container".to_string()),
    }
}

pub fn neg(v: &Value) -> PResult<Value> {
    match v {
        Value::Int(i) => Ok(Value::Int(-i)),
        Value::Float(f) => Ok(Value::Float(-f)),
        Value::Bool(b) => Ok(Value::Int(-(*b as i64))),
        _ => Err(format!("bad operand for unary -: {}", v.py_type())),
    }
}

pub fn pos(v: &Value) -> PResult<Value> {
    match v {
        Value::Int(i) => Ok(Value::Int(*i)),
        Value::Float(f) => Ok(Value::Float(*f)),
        Value::Bool(b) => Ok(Value::Int(*b as i64)),
        _ => Err(format!("bad operand for unary +: {}", v.py_type())),
    }
}

pub fn binop(op: &str, l: &Value, r: &Value) -> PResult<Value> {
    use Value::*;
    match op {
        "+" => match (l, r) {
            (Int(a), Int(b)) => Ok(Int(a.checked_add(*b).ok_or("int overflow")?)),
            (Bool(a), Int(b)) => Ok(Int(*a as i64 + b)),
            (Int(a), Bool(b)) => Ok(Int(a + *b as i64)),
            (Bool(a), Bool(b)) => Ok(Int(*a as i64 + *b as i64)),
            _ if l.as_f64().is_some() && r.as_f64().is_some() => {
                Ok(Float(l.as_f64().unwrap() + r.as_f64().unwrap()))
            }
            (Str(a), Str(b)) => Ok(Str(format!("{a}{b}"))),
            (List(a), List(b)) => {
                let mut v = a.clone();
                v.extend(b.iter().cloned());
                Ok(List(v))
            }
            (Tuple(a), Tuple(b)) => {
                let mut v = a.clone();
                v.extend(b.iter().cloned());
                Ok(Tuple(v))
            }
            _ => Err(format!(
                "unsupported operand +: {} and {}",
                l.py_type(),
                r.py_type()
            )),
        },
        "-" => match (l.as_f64(), r.as_f64()) {
            (Some(a), Some(b)) => {
                if matches!(l, Int(_) | Bool(_)) && matches!(r, Int(_) | Bool(_)) {
                    Ok(Int(l.as_i64().unwrap() - r.as_i64().unwrap()))
                } else {
                    Ok(Float(a - b))
                }
            }
            _ => Err("unsupported operand -".to_string()),
        },
        "*" => match (l, r) {
            (Str(s), Int(n)) | (Int(n), Str(s)) => {
                if *n <= 0 {
                    Ok(Str(String::new()))
                } else {
                    Ok(Str(s.repeat(*n as usize)))
                }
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
            _ => Err("unsupported operand *".to_string()),
        },
        "%" => match (l, r) {
            (Int(a), Int(b)) => {
                if *b == 0 {
                    return Err("integer modulo by zero".to_string());
                }
                Ok(Int(((a % b) + b) % b))
            }
            _ if l.as_f64().is_some() && r.as_f64().is_some() => {
                let (a, b) = (l.as_f64().unwrap(), r.as_f64().unwrap());
                if b == 0.0 {
                    return Err("float modulo by zero".to_string());
                }
                Ok(Float(a - b * (a / b).floor()))
            }
            _ => Err("unsupported operand %".to_string()),
        },
        _ => Err(format!("binop {op} not supported")),
    }
}

pub fn compare(op: &str, l: &Value, r: &Value, profile: Profile) -> PResult<bool> {
    match profile {
        Profile::Cases => {
            if !matches!(op, "==" | "!=" | "in") {
                return Err("compare op".to_string());
            }
        }
        Profile::Registry => {
            if !matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=" | "in" | "not in") {
                return Err(format!("compare {op} not supported"));
            }
        }
    }
    Ok(match op {
        "==" => py_eq(l, r),
        "!=" => !py_eq(l, r),
        "in" => r.contains(l)?,
        "not in" => !r.contains(l)?,
        "<" => py_cmp(l, r)? == std::cmp::Ordering::Less,
        "<=" => py_cmp(l, r)? != std::cmp::Ordering::Greater,
        ">" => py_cmp(l, r)? == std::cmp::Ordering::Greater,
        ">=" => py_cmp(l, r)? != std::cmp::Ordering::Less,
        _ => return Err(format!("compare {op}")),
    })
}

/// The shared container builtins (extract_a's call table).
pub fn call_builtin(name: &str, ca: &CallArgs) -> PResult<Value> {
    match name {
        "list" => {
            if ca.args.is_empty() {
                return Ok(Value::List(Vec::new()));
            }
            Ok(Value::List(ca.args[0].iter_values()?))
        }
        "tuple" => {
            if ca.args.is_empty() {
                return Ok(Value::Tuple(Vec::new()));
            }
            Ok(Value::Tuple(ca.args[0].iter_values()?))
        }
        "set" | "frozenset" => {
            let mut out: Vec<Value> = Vec::new();
            if !ca.args.is_empty() {
                for v in ca.args[0].iter_values()? {
                    if !out.iter().any(|x| py_eq(x, &v)) {
                        out.push(v);
                    }
                }
            }
            Ok(Value::Set(out))
        }
        "dict" => {
            let mut d: Vec<(Value, Value)> = Vec::new();
            if !ca.args.is_empty() {
                match &ca.args[0] {
                    Value::Dict(src) => {
                        for (k, v) in src {
                            dict_set(&mut d, k.clone(), v.clone());
                        }
                    }
                    other => {
                        for pair in other.iter_values()? {
                            let kv = pair.iter_values()?;
                            if kv.len() != 2 {
                                return Err("dict pair length".to_string());
                            }
                            dict_set(&mut d, kv[0].clone(), kv[1].clone());
                        }
                    }
                }
            }
            for (k, v) in &ca.kw {
                match k {
                    Some(name) => dict_set(&mut d, Value::Str(name.clone()), v.clone()),
                    None => return Err("dict with ** key".to_string()),
                }
            }
            Ok(Value::Dict(d))
        }
        "sorted" => {
            let src = ca.args.first().ok_or("sorted arg")?;
            let mut items = src.iter_values()?;
            let reverse = ca
                .kw_get("reverse")
                .map(|v| v.truthy())
                .unwrap_or(false);
            if ca.kw_get("key").map(|v| !matches!(v, Value::None)).unwrap_or(false) {
                return Err("sorted with a key function not supported".to_string());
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
        _ => Err(format!("builtin {name}")),
    }
}

/// ast.literal_eval for the bounded literal subset, or None.
pub fn literal_eval_node(prog: &Program, node: Node) -> Option<Value> {
    match node.kind() {
        "integer" => parse_int_literal(text(prog, node)).ok().map(Value::Int),
        "float" => parse_float_literal(text(prog, node)).ok().map(Value::Float),
        "true" => Some(Value::Bool(true)),
        "false" => Some(Value::Bool(false)),
        "none" => Some(Value::None),
        "string" => match plain_string_value(prog, node) {
            Ok(Some(v)) => Some(v),
            _ => None,
        },
        "concatenated_string" => {
            let mut out = String::new();
            for child in children(node) {
                match literal_eval_node(prog, child)? {
                    Value::Str(s) => out.push_str(&s),
                    _ => return None,
                }
            }
            Some(Value::Str(out))
        }
        "tuple" | "list" | "expression_list" => {
            let mut items = Vec::new();
            for child in children(node) {
                items.push(literal_eval_node(prog, child)?);
            }
            if node.kind() == "list" {
                Some(Value::List(items))
            } else {
                Some(Value::Tuple(items))
            }
        }
        "set" => {
            let mut items: Vec<Value> = Vec::new();
            for child in children(node) {
                let v = literal_eval_node(prog, child)?;
                if !items.iter().any(|x| py_eq(x, &v)) {
                    items.push(v);
                }
            }
            Some(Value::Set(items))
        }
        "dictionary" => {
            let mut d = Vec::new();
            for child in children(node) {
                if child.kind() != "pair" {
                    return None;
                }
                let k = literal_eval_node(prog, field(child, "key")?)?;
                let v = literal_eval_node(prog, field(child, "value")?)?;
                dict_set(&mut d, k, v);
            }
            Some(Value::Dict(d))
        }
        "unary_operator" => {
            let op = text(prog, field(node, "operator")?);
            let v = literal_eval_node(prog, field(node, "argument")?)?;
            match (op, &v) {
                ("-", Value::Int(i)) => Some(Value::Int(-i)),
                ("-", Value::Float(f)) => Some(Value::Float(-f)),
                ("+", Value::Int(i)) => Some(Value::Int(*i)),
                ("+", Value::Float(f)) => Some(Value::Float(*f)),
                _ => None,
            }
        }
        "parenthesized_expression" => {
            let inner = children(node);
            if inner.len() == 1 {
                literal_eval_node(prog, inner[0])
            } else {
                None
            }
        }
        _ => None,
    }
}

/// extract_a's literal_of: literal_eval, else the math.pi escape,
/// else a $expr record of the unparsed source.
pub fn literal_of(prog: &Program, node: Node) -> Value {
    if let Some(v) = literal_eval_node(prog, node) {
        return v;
    }
    let src = text(prog, node).trim().to_string();
    if src.contains("math.pi") {
        let mut ev = Evaluator::new(prog, Profile::Registry);
        if let Ok(v) = ev.ev(node) {
            return v;
        }
    }
    Value::Dict(vec![(Value::Str("$expr".to_string()), Value::Str(src))])
}

/// extract_a's parse_signature: parse `def _f(<sig>): pass` and read
/// the parameter list back.
pub fn parse_signature_a(sig: &str) -> PResult<Vec<Value>> {
    let src = format!("def _f({sig}): pass");
    let prog = Program::parse(&src);
    if prog.has_error() {
        return Err(format!("signature parse failed: {sig}"));
    }
    let def = prog
        .top_level()
        .into_iter()
        .find(|n| n.kind() == "function_definition")
        .ok_or("no def in signature parse")?;
    let params = field(def, "parameters").ok_or("no parameters")?;
    let mut out: Vec<Value> = Vec::new();
    let mut kind = "pos";
    for child in children(params) {
        match child.kind() {
            "positional_separator" => {}
            "keyword_separator" => kind = "kw",
            "identifier" => {
                out.push(param_record(
                    text(&prog, child),
                    kind,
                    None,
                ));
            }
            "default_parameter" => {
                let name = field(child, "name").ok_or("default param name")?;
                let value = field(child, "value").ok_or("default param value")?;
                out.push(param_record(
                    text(&prog, name),
                    kind,
                    Some(literal_of(&prog, value)),
                ));
            }
            "typed_parameter" => {
                let inner = children(child);
                if let Some(id) = inner.iter().find(|c| c.kind() == "identifier") {
                    out.push(param_record(text(&prog, *id), kind, None));
                } else if let Some(sp) = inner
                    .iter()
                    .find(|c| c.kind() == "list_splat_pattern" || c.kind() == "dictionary_splat_pattern")
                {
                    let is_kw = sp.kind() == "dictionary_splat_pattern";
                    let id = children(*sp)[0];
                    out.push(param_record(
                        text(&prog, id),
                        if is_kw { "varkw" } else { "varpos" },
                        None,
                    ));
                    if !is_kw {
                        kind = "kw";
                    }
                }
            }
            "typed_default_parameter" => {
                let name = field(child, "name").ok_or("typed default name")?;
                let value = field(child, "value").ok_or("typed default value")?;
                out.push(param_record(
                    text(&prog, name),
                    kind,
                    Some(literal_of(&prog, value)),
                ));
            }
            "list_splat_pattern" => {
                let id = children(child)[0];
                out.push(param_record(text(&prog, id), "varpos", None));
                kind = "kw";
            }
            "dictionary_splat_pattern" => {
                let id = children(child)[0];
                out.push(param_record(text(&prog, id), "varkw", None));
            }
            _ => {}
        }
    }
    Ok(out)
}

fn param_record(name: &str, kind: &str, default: Option<Value>) -> Value {
    let (has, dflt) = match default {
        Some(v) => (true, crate::value::jsonable(&v)),
        None => (false, Value::None),
    };
    Value::Dict(vec![
        (Value::Str("name".to_string()), Value::Str(name.to_string())),
        (Value::Str("kind".to_string()), Value::Str(kind.to_string())),
        (Value::Str("has_default".to_string()), Value::Bool(has)),
        (Value::Str("default".to_string()), dflt),
    ])
}
