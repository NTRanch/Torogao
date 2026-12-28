//! build_corpus_manifest + the shared conformance-case extraction
//! (run_gval imports the same extraction in the Python layout).

use std::path::Path;

use sha2::{Digest, Sha256};
use tree_sitter::Node;
use torogao_geofunc::program::Program;

use crate::py_a::{Evaluator, Profile};
use crate::pyutil::*;
use crate::value::{parse_json, py_json_dumps, PResult, Value};

#[derive(Clone)]
pub struct Case {
    pub id: Value,
    pub family: Value,
    pub text: Value,
    pub tier: Value,
    pub namespace: Value,
    pub extra: bool,
    pub golden_ok: bool,
    pub golden_kind: Value,
    pub golden_error: Value,
}

/// The case() positionals the Python walker evaluates: 0 (id),
/// 1 (family) and 3 (text). Positional 2 (the word list) is never
/// evaluated by the original, and positional 4 (the expectation
/// dict) must not be: it calls helpers (ngA/ngP) the bounded
/// evaluator refuses, by design.
fn call_positional(ev: &mut Evaluator, call: Node) -> PResult<Vec<Value>> {
    let arglist = field(call, "arguments").ok_or("call arguments")?;
    let mut nodes = Vec::new();
    for child in children(arglist) {
        if child.kind() == "keyword_argument" {
            continue;
        }
        if child.kind() == "list_splat" || child.kind() == "dictionary_splat" {
            return Err("splat in case call".to_string());
        }
        nodes.push(child);
    }
    if nodes.len() < 4 {
        return Err("case call with too few args".to_string());
    }
    Ok(vec![
        ev.ev(nodes[0])?,
        ev.ev(nodes[1])?,
        Value::None,
        ev.ev(nodes[3])?,
    ])
}

fn call_keywords(ev: &mut Evaluator, call: Node) -> Vec<(String, Option<Value>)> {
    let mut out = Vec::new();
    if let Some(arglist) = field(call, "arguments") {
        for child in children(arglist) {
            if child.kind() == "keyword_argument" {
                if let (Some(n), Some(v)) = (field(child, "name"), field(child, "value")) {
                    let name = text(ev.prog, n).to_string();
                    let val = ev.ev(v).ok();
                    out.push((name, val));
                }
            }
        }
    }
    out
}

struct CaseWalker<'p> {
    ev: Evaluator<'p>,
    cases: Vec<Case>,
}

impl<'p> CaseWalker<'p> {
    fn take_case(&mut self, call: Node) -> PResult<()> {
        let args = call_positional(&mut self.ev, call)?;
        if args.len() < 4 {
            return Err("case call with too few args".to_string());
        }
        let kw = call_keywords(&mut self.ev, call);
        let get = |name: &str| -> Option<Value> {
            kw.iter()
                .rev()
                .find(|(k, _)| k == name)
                .and_then(|(_, v)| v.clone())
        };
        let or_default = |v: Option<Value>, d: &str| -> Value {
            match v {
                Some(x) if x.truthy() => x,
                _ => Value::Str(d.to_string()),
            }
        };
        self.cases.push(Case {
            id: args[0].clone(),
            family: args[1].clone(),
            text: args[3].clone(),
            tier: or_default(get("tier"), "core"),
            namespace: or_default(get("namespace"), "strict"),
            extra: get("extra").map(|v| v.truthy()).unwrap_or(false),
            golden_ok: false,
            golden_kind: Value::None,
            golden_error: Value::None,
        });
        Ok(())
    }

    fn take_stmt(&mut self, stmt: Node) -> PResult<()> {
        let stmt = if stmt.kind() == "expression_statement" {
            children(stmt)[0]
        } else {
            stmt
        };
        match stmt.kind() {
            "assignment" => {
                let left = field(stmt, "left").ok_or("assign left")?;
                let right = field(stmt, "right").ok_or("assign right")?;
                if left.kind() == "identifier" && right.kind() != "assignment" {
                    if let Ok(v) = self.ev.ev(right) {
                        self.ev
                            .env
                            .insert(text(self.ev.prog, left).to_string(), v);
                    }
                }
                Ok(())
            }
            "call" => {
                if is_call_to(self.ev.prog, stmt, "case") {
                    self.take_case(stmt)?;
                }
                Ok(())
            }
            "for_statement" => {
                let iter = field(stmt, "right").ok_or("for iter")?;
                let rows = self.ev.ev(iter)?.iter_values()?;
                let target = field(stmt, "left").ok_or("for target")?;
                if target.kind() != "identifier" {
                    return Err("for target is not a name".to_string());
                }
                let name = text(self.ev.prog, target).to_string();
                let body = field(stmt, "body").ok_or("for body")?;
                for row in rows {
                    self.ev.env.insert(name.clone(), row);
                    for s in self.ev.prog.statements(body) {
                        self.take_stmt(s)?;
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum GoldenMode {
    Manifest,
    Gval,
}

pub fn extract_cases(gh: &Path, mode: GoldenMode) -> PResult<Vec<Case>> {
    let conf = gh.join("geofunc").join("tests").join("conformance");
    let src = std::fs::read_to_string(conf.join("cases.py"))
        .map_err(|e| format!("read cases.py: {e}"))?;
    let prog = Program::parse(&src);
    if prog.has_error() {
        return Err("cases.py does not parse".to_string());
    }
    let mut walker = CaseWalker {
        ev: Evaluator::new(&prog, Profile::Cases),
        cases: Vec::new(),
    };
    for stmt in prog.top_level() {
        walker.take_stmt(stmt)?;
    }
    let golden_src = std::fs::read_to_string(conf.join("golden").join("blender-5.0.1.json"))
        .map_err(|e| format!("read golden: {e}"))?;
    let golden = parse_json(&golden_src)?;
    let golden_cases = golden
        .dict_get_str("cases")
        .cloned()
        .ok_or("golden cases")?;
    let mut out = Vec::new();
    for mut c in walker.cases {
        let g = golden_cases
            .dict_get(&c.id)
            .ok_or_else(|| format!("case {} has no golden record", crate::value::py_repr(&c.id)))?;
        c.golden_ok = g
            .dict_get_str("ok")
            .map(|v| v.truthy())
            .unwrap_or(false);
        match mode {
            GoldenMode::Manifest => {
                c.golden_kind = g.dict_get_str("kind").cloned().unwrap_or(Value::None);
                c.golden_error = if !c.golden_ok {
                    match g.dict_get_str("kind") {
                        Some(k) if k.truthy() => k.clone(),
                        _ => Value::None,
                    }
                } else {
                    Value::None
                };
            }
            GoldenMode::Gval => {
                c.golden_kind = g.dict_get_str("kind").cloned().unwrap_or(Value::None);
                c.golden_error = g.dict_get_str("error").cloned().unwrap_or(Value::None);
            }
        }
        out.push(c);
    }
    if mode == GoldenMode::Manifest {
        if let Value::Dict(d) = &golden_cases {
            if out.len() != d.len() {
                return Err(format!(
                    "extracted {} cases, golden carries {}",
                    out.len(),
                    d.len()
                ));
            }
        }
    }
    Ok(out)
}

pub fn sha256_text(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    format!("{:x}", h.finalize())
}

pub fn sha256_file(path: &Path) -> PResult<String> {
    let data = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut h = Sha256::new();
    h.update(&data);
    Ok(format!("{:x}", h.finalize()))
}

pub fn build_manifest_main(gh: &Path, space: &Path, out_path: &Path) -> i32 {
    match build_manifest_run(gh, space, out_path) {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(e) => {
            eprintln!("build_corpus_manifest: {e}");
            1
        }
    }
}

fn build_manifest_run(gh: &Path, space: &Path, out_path: &Path) -> PResult<String> {
    let cases = extract_cases(gh, GoldenMode::Manifest)?;
    let mut programmes = Vec::new();
    for c in &cases {
        let text = match &c.text {
            Value::Str(s) => s.clone(),
            _ => return Err("case text is not a string".to_string()),
        };
        programmes.push(Value::Dict(vec![
            (Value::Str("id".to_string()), c.id.clone()),
            (Value::Str("family".to_string()), c.family.clone()),
            (Value::Str("sha256".to_string()), Value::Str(sha256_text(&text))),
            (Value::Str("golden_ok".to_string()), Value::Bool(c.golden_ok)),
            (Value::Str("golden_error".to_string()), c.golden_error.clone()),
            (Value::Str("tier".to_string()), c.tier.clone()),
            (Value::Str("namespace".to_string()), c.namespace.clone()),
            (Value::Str("extra".to_string()), Value::Bool(c.extra)),
        ]));
    }
    let index_src = std::fs::read_to_string(space.join("examples").join("index.json"))
        .map_err(|e| format!("read index.json: {e}"))?;
    let index = parse_json(&index_src)?;
    let items: Vec<Value> = match &index {
        Value::List(l) => l.clone(),
        Value::Dict(d) => match index.dict_get_str("examples") {
            Some(Value::List(l)) => l.clone(),
            _ => d.iter().map(|(k, _)| k.clone()).collect(),
        },
        _ => Vec::new(),
    };
    let mut examples = Vec::new();
    for item in &items {
        let (slug, licence) = match item {
            Value::Dict(_) => (
                item.dict_get_str("slug").cloned().unwrap_or(Value::None),
                item.dict_get_str("license")
                    .cloned()
                    .unwrap_or(Value::Str(String::new())),
            ),
            other => (other.clone(), Value::Str(String::new())),
        };
        let slug_s = match &slug {
            Value::Str(s) => s.clone(),
            _ => return Err("example slug is not a string".to_string()),
        };
        let dir = space.join("examples").join(&slug_s);
        examples.push(Value::Dict(vec![
            (Value::Str("slug".to_string()), slug),
            (Value::Str("licence".to_string()), licence),
            (
                Value::Str("pred_py_sha256".to_string()),
                Value::Str(sha256_file(&dir.join("pred.py"))?),
            ),
            (
                Value::Str("pred_glb_sha256".to_string()),
                Value::Str(sha256_file(&dir.join("pred.glb"))?),
            ),
        ]));
    }
    let n_examples = examples.len();
    let doc = Value::Dict(vec![
        (
            Value::Str("registry_sha256".to_string()),
            Value::Str(
                "87cf26981cb19d7ae35c75ca52d760054c337f4803428445ce1f699c92724483".to_string(),
            ),
        ),
        (
            Value::Str("source".to_string()),
            Value::Str(
                "geofunc 1.0.1 conformance suite (cases.py + golden/blender-5.0.1.json) and the Code-Any-Shape Space examples (index.json), extracted parse-only"
                    .to_string(),
            ),
        ),
        (Value::Str("programmes".to_string()), Value::List(programmes)),
        (Value::Str("examples".to_string()), Value::List(examples)),
    ]);
    std::fs::write(out_path, py_json_dumps(&doc, true) + "\n")
        .map_err(|e| format!("write {}: {e}", out_path.display()))?;
    let ok = cases.iter().filter(|c| c.golden_ok).count();
    Ok(format!(
        "corpus manifest: {} programmes ({ok} ok / {} not-ok), {} examples",
        cases.len(),
        cases.len() - ok,
        n_examples
    ))
}
