//! The text data formats (DESIGN.md §5.3): `blackboard-plan/1`,
//! `behaviour-tree/1`, `hsm/1`, `statechart/1`. Parsers are strict
//! (unknown keys, duplicates, and malformed literals are load
//! errors with line numbers); serialisers are canonical, so
//! parse ∘ serialise is byte-stable.

use crate::blackboard::{Plan, PlanSet, PlanVar};
use crate::bt::{CountPolicy, Node, NodeKind, SetOp, Tree};
use crate::chart::{ChartDef, ChartKind, ChartState, ChartTransitionDef};
use crate::error::LoadError;
use crate::expr::{CmpOp, Expr};
use crate::hsm::{HsmDef, HsmState, HsmTransitionDef};
use crate::runtime::limits;
use crate::value::{LiteralParser, TypeTag, tokenise};

struct Line {
    indent: usize,
    text: String,
    number: usize,
}

fn split_lines(input: &str) -> Result<Vec<Line>, LoadError> {
    if input.len() > limits::MAX_FORMAT_BYTES {
        return Err(LoadError::InputTooLarge { bytes: input.len() });
    }
    let mut out = Vec::new();
    for (i, raw) in input.lines().enumerate() {
        // Strip comments: a `#` outside a quoted string.
        let mut in_str = false;
        let mut escaped = false;
        let mut cut = raw.len();
        for (j, c) in raw.char_indices() {
            if escaped {
                escaped = false;
            } else if c == '\\' && in_str {
                escaped = true;
            } else if c == '"' {
                in_str = !in_str;
            } else if c == '#' && !in_str {
                cut = j;
                break;
            }
        }
        let stripped = &raw[..cut];
        if stripped.trim().is_empty() {
            continue;
        }
        let spaces = stripped.len() - stripped.trim_start_matches(' ').len();
        if stripped.starts_with('\t') {
            return Err(LoadError::Syntax {
                line: i + 1,
                message: "tabs are not valid indentation; use two spaces per level".to_string(),
            });
        }
        if spaces % 2 != 0 {
            return Err(LoadError::Syntax {
                line: i + 1,
                message: "indentation must be a multiple of two spaces".to_string(),
            });
        }
        out.push(Line {
            indent: spaces / 2,
            text: stripped.trim().to_string(),
            number: i + 1,
        });
    }
    Ok(out)
}

fn check_name(name: &str, line: usize) -> Result<(), LoadError> {
    if name.is_empty() || name.len() > limits::MAX_NAME_LEN {
        return Err(LoadError::NameTooLong {
            name: name.to_string(),
        });
    }
    if name.contains(|c: char| c.is_whitespace() || c == '/' || c == '=') {
        return Err(LoadError::Syntax {
            line,
            message: format!("name `{name}` contains a forbidden character"),
        });
    }
    Ok(())
}

/// Parse `key=value` tokens into an ordered map, refusing unknown
/// keys and duplicates.
fn params(
    tokens: &[String],
    allowed: &[&str],
    line: usize,
) -> Result<std::collections::BTreeMap<String, String>, LoadError> {
    let mut out = std::collections::BTreeMap::new();
    for t in tokens {
        let (k, v) = t.split_once('=').ok_or_else(|| LoadError::BadParameter {
            line,
            message: format!("expected key=value, found `{t}`"),
        })?;
        if !allowed.contains(&k) {
            return Err(LoadError::BadParameter {
                line,
                message: format!("unknown parameter `{k}`"),
            });
        }
        if out.insert(k.to_string(), v.to_string()).is_some() {
            return Err(LoadError::BadParameter {
                line,
                message: format!("parameter `{k}` given twice"),
            });
        }
    }
    Ok(out)
}

fn param_u32(
    p: &std::collections::BTreeMap<String, String>,
    key: &str,
    default: u32,
    line: usize,
) -> Result<u32, LoadError> {
    match p.get(key) {
        None => Ok(default),
        Some(v) => v.parse::<u32>().map_err(|_| LoadError::BadParameter {
            line,
            message: format!("parameter `{key}` is not an unsigned integer: `{v}`"),
        }),
    }
}

fn param_bool(
    p: &std::collections::BTreeMap<String, String>,
    key: &str,
    default: bool,
    line: usize,
) -> Result<bool, LoadError> {
    match p.get(key) {
        None => Ok(default),
        Some(v) => match v.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(LoadError::BadParameter {
                line,
                message: format!("parameter `{key}` is not true/false: `{v}`"),
            }),
        },
    }
}

// ----------------------------------------------------------------
// blackboard-plan/1
// ----------------------------------------------------------------

pub fn parse_plan(input: &str) -> Result<Plan, LoadError> {
    let lines = split_lines(input)?;
    let mut name: Option<String> = None;
    let mut base: Option<String> = None;
    let mut vars: Vec<PlanVar> = Vec::new();
    for line in &lines {
        if line.indent != 0 {
            return Err(LoadError::Syntax {
                line: line.number,
                message: "plan files are flat; indentation is not used".to_string(),
            });
        }
        let tokens = tokenise(&line.text);
        match tokens.first().map(String::as_str) {
            Some("plan") => {
                if name.is_some() {
                    return Err(LoadError::Syntax {
                        line: line.number,
                        message: "duplicate `plan` header".to_string(),
                    });
                }
                if tokens.len() != 2 {
                    return Err(LoadError::Syntax {
                        line: line.number,
                        message: "`plan` takes exactly one name".to_string(),
                    });
                }
                check_name(&tokens[1], line.number)?;
                name = Some(tokens[1].clone());
            }
            Some("base") => {
                if tokens.len() != 2 {
                    return Err(LoadError::Syntax {
                        line: line.number,
                        message: "`base` takes exactly one plan name".to_string(),
                    });
                }
                base = Some(tokens[1].clone());
            }
            Some("var") => {
                // var <name> : <type> = <literal> [link -> <target>]
                if tokens.len() < 6 || tokens[2] != ":" || tokens[4] != "=" {
                    return Err(LoadError::Syntax {
                        line: line.number,
                        message: "expected `var <name> : <type> = <literal> [link -> <target>]`"
                            .to_string(),
                    });
                }
                check_name(&tokens[1], line.number)?;
                let tag = TypeTag::parse(&tokens[3]).ok_or_else(|| LoadError::Syntax {
                    line: line.number,
                    message: format!("unknown type `{}`", tokens[3]),
                })?;
                let mut lp = LiteralParser::new(&tokens[5..], line.number);
                let default = lp.parse_value()?;
                let rest = &tokens[5 + lp.pos..];
                let link = if rest.is_empty() {
                    None
                } else if rest.len() == 3 && rest[0] == "link" && rest[1] == "->" {
                    check_name(&rest[2], line.number)?;
                    Some(rest[2].clone())
                } else {
                    return Err(LoadError::Syntax {
                        line: line.number,
                        message: "expected `link -> <target>` after the default value".to_string(),
                    });
                };
                vars.push(PlanVar {
                    name: tokens[1].clone(),
                    tag,
                    default,
                    link,
                });
            }
            other => {
                return Err(LoadError::UnknownKind {
                    line: line.number,
                    kind: other.unwrap_or("").to_string(),
                });
            }
        }
    }
    let name = name.ok_or_else(|| LoadError::Syntax {
        line: 1,
        message: "plan file has no `plan` header".to_string(),
    })?;
    Ok(Plan { name, base, vars })
}

pub fn plan_to_text(plan: &Plan) -> String {
    let mut out = String::new();
    out.push_str(&format!("plan {}\n", plan.name));
    if let Some(base) = &plan.base {
        out.push_str(&format!("base {base}\n"));
    }
    for v in &plan.vars {
        out.push_str(&format!(
            "var {} : {} = {}",
            v.name,
            v.tag.name(),
            v.default.to_literal()
        ));
        if let Some(link) = &v.link {
            out.push_str(&format!(" link -> {link}"));
        }
        out.push('\n');
    }
    out
}

pub fn parse_plan_set(input: &str) -> Result<PlanSet, LoadError> {
    // A plan-set file is one or more plan files concatenated; plans
    // are split at `plan` headers at indent 0.
    let mut set = PlanSet::new();
    let mut chunk = String::new();
    let mut chunks: Vec<String> = Vec::new();
    for raw in input.lines() {
        if raw.starts_with("plan ") && !chunk.is_empty() {
            chunks.push(std::mem::take(&mut chunk));
        }
        chunk.push_str(raw);
        chunk.push('\n');
    }
    if !chunk.is_empty() {
        chunks.push(chunk);
    }
    for c in &chunks {
        set.add(parse_plan(c)?)?;
    }
    set.validate()?;
    Ok(set)
}

// ----------------------------------------------------------------
// behaviour-tree/1
// ----------------------------------------------------------------

pub fn parse_tree(input: &str) -> Result<Tree, LoadError> {
    let lines = split_lines(input)?;
    if lines.is_empty() || !lines[0].text.starts_with("tree ") {
        return Err(LoadError::Syntax {
            line: 1,
            message: "a tree file starts with `tree <name> [plan=<plan>]`".to_string(),
        });
    }
    let header = tokenise(&lines[0].text);
    if header.len() < 2 {
        return Err(LoadError::Syntax {
            line: 1,
            message: "`tree` takes a name".to_string(),
        });
    }
    check_name(&header[1], 1)?;
    let hp = params(&header[2..], &["plan"], 1)?;
    let plan = hp.get("plan").cloned();
    let mut pos = 1;
    let roots = parse_node_block(&lines, &mut pos, 0)?;
    if roots.len() != 1 {
        return Err(LoadError::Syntax {
            line: 1,
            message: format!("a tree has exactly one root node, found {}", roots.len()),
        });
    }
    if pos != lines.len() {
        return Err(LoadError::Syntax {
            line: lines[pos].number,
            message: "unexpected content after the root node".to_string(),
        });
    }
    let tree = Tree {
        name: header[1].clone(),
        plan,
        root: roots.into_iter().next().unwrap_or(Node {
            kind: NodeKind::Sequence,
            children: Vec::new(),
        }),
    };
    tree.validate()?;
    Ok(tree)
}

fn parse_node_block(
    lines: &[Line],
    pos: &mut usize,
    indent: usize,
) -> Result<Vec<Node>, LoadError> {
    let mut out = Vec::new();
    while *pos < lines.len() && lines[*pos].indent == indent {
        let line = &lines[*pos];
        *pos += 1;
        let mut node = parse_node_line(line)?;
        if *pos < lines.len() && lines[*pos].indent > indent {
            let child_indent = lines[*pos].indent;
            if child_indent != indent + 1 {
                return Err(LoadError::Syntax {
                    line: lines[*pos].number,
                    message: "node indentation jumps more than one level".to_string(),
                });
            }
            node.children = parse_node_block(lines, pos, child_indent)?;
        }
        out.push(node);
    }
    Ok(out)
}

fn parse_node_line(line: &Line) -> Result<Node, LoadError> {
    let tokens = tokenise(&line.text);
    let kind_tok = tokens.first().map(String::as_str).unwrap_or("");
    let rest = &tokens[1..];
    let no_params = |rest: &[String]| -> Result<(), LoadError> {
        if rest.is_empty() {
            Ok(())
        } else {
            Err(LoadError::BadParameter {
                line: line.number,
                message: format!("`{kind_tok}` takes no parameters"),
            })
        }
    };
    let kind = match kind_tok {
        "sequence" => {
            no_params(rest)?;
            NodeKind::Sequence
        }
        "selector" => {
            no_params(rest)?;
            NodeKind::Selector
        }
        "dynamic_sequence" => {
            no_params(rest)?;
            NodeKind::DynamicSequence
        }
        "dynamic_selector" => {
            no_params(rest)?;
            NodeKind::DynamicSelector
        }
        "random_selector" => {
            no_params(rest)?;
            NodeKind::RandomSelector
        }
        "random_sequence" => {
            no_params(rest)?;
            NodeKind::RandomSequence
        }
        "invert" => {
            no_params(rest)?;
            NodeKind::Invert
        }
        "always_succeed" => {
            no_params(rest)?;
            NodeKind::AlwaysSucceed
        }
        "always_fail" => {
            no_params(rest)?;
            NodeKind::AlwaysFail
        }
        "repeat_until_success" => {
            no_params(rest)?;
            NodeKind::RepeatUntilSuccess
        }
        "repeat_until_failure" => {
            no_params(rest)?;
            NodeKind::RepeatUntilFailure
        }
        "parallel" => {
            let p = params(rest, &["succ", "fail", "repeat"], line.number)?;
            NodeKind::Parallel {
                succ_req: param_u32(&p, "succ", 1, line.number)?,
                fail_req: param_u32(&p, "fail", 1, line.number)?,
                repeat: param_bool(&p, "repeat", false, line.number)?,
            }
        }
        "probability_selector" => {
            // The tokeniser splits on commas, so a weights list
            // arrives as several tokens; rejoin them first.
            let mut merged: Vec<String> = Vec::new();
            for t in rest {
                if t == "," {
                    if let Some(last) = merged.last_mut() {
                        last.push(',');
                    }
                } else if merged.last().map(|l| l.ends_with(',')).unwrap_or(false) {
                    let last = merged.last_mut().expect("checked non-empty");
                    last.push_str(t);
                } else {
                    merged.push(t.clone());
                }
            }
            let p = params(&merged, &["weights", "abort_on_failure"], line.number)?;
            let weights_str = p.get("weights").ok_or_else(|| LoadError::BadParameter {
                line: line.number,
                message: "probability_selector requires weights=<w,w,...>".to_string(),
            })?;
            let mut weights = Vec::new();
            for w in weights_str.split(',') {
                weights.push(w.parse::<u32>().map_err(|_| LoadError::BadParameter {
                    line: line.number,
                    message: format!("bad weight `{w}`"),
                })?);
            }
            NodeKind::ProbabilitySelector {
                weights,
                abort_on_failure: param_bool(&p, "abort_on_failure", false, line.number)?,
            }
        }
        "repeat" => {
            let p = params(rest, &["times", "forever", "abort_on_failure"], line.number)?;
            let forever = param_bool(&p, "forever", false, line.number)?;
            let times = if forever {
                None
            } else {
                Some(param_u32(&p, "times", 1, line.number)?)
            };
            NodeKind::Repeat {
                times,
                abort_on_failure: param_bool(&p, "abort_on_failure", false, line.number)?,
            }
        }
        "cooldown" => {
            let p = params(
                rest,
                &["var", "duration", "trigger_on_failure"],
                line.number,
            )?;
            let var = p.get("var").ok_or_else(|| LoadError::BadParameter {
                line: line.number,
                message: "cooldown requires var=<name>".to_string(),
            })?;
            check_name(var, line.number)?;
            NodeKind::Cooldown {
                var: var.clone(),
                duration_ticks: param_u32(&p, "duration", 0, line.number)?,
                trigger_on_failure: param_bool(&p, "trigger_on_failure", false, line.number)?,
            }
        }
        "delay" => {
            let p = params(rest, &["ticks"], line.number)?;
            NodeKind::Delay {
                ticks: param_u32(&p, "ticks", 0, line.number)?,
            }
        }
        "time_limit" => {
            let p = params(rest, &["ticks"], line.number)?;
            NodeKind::TimeLimit {
                ticks: param_u32(&p, "ticks", 0, line.number)?,
            }
        }
        "wait" => {
            let p = params(rest, &["ticks"], line.number)?;
            NodeKind::Wait {
                ticks: param_u32(&p, "ticks", 0, line.number)?,
            }
        }
        "run_limit" => {
            let p = params(rest, &["limit", "policy"], line.number)?;
            let policy_str = p.get("policy").map(String::as_str).unwrap_or("all");
            let policy = CountPolicy::parse(policy_str).ok_or_else(|| LoadError::BadParameter {
                line: line.number,
                message: format!("unknown run_limit policy `{policy_str}`"),
            })?;
            NodeKind::RunLimit {
                limit: param_u32(&p, "limit", 1, line.number)?,
                policy,
            }
        }
        "for_each" => {
            let p = params(rest, &["array", "save"], line.number)?;
            let array_var = p.get("array").ok_or_else(|| LoadError::BadParameter {
                line: line.number,
                message: "for_each requires array=<name>".to_string(),
            })?;
            let save_var = p.get("save").ok_or_else(|| LoadError::BadParameter {
                line: line.number,
                message: "for_each requires save=<name>".to_string(),
            })?;
            check_name(array_var, line.number)?;
            check_name(save_var, line.number)?;
            NodeKind::ForEach {
                array_var: array_var.clone(),
                save_var: save_var.clone(),
            }
        }
        "new_scope" => {
            let p = params(rest, &["plan"], line.number)?;
            NodeKind::NewScope {
                plan: p.get("plan").cloned(),
            }
        }
        "subtree" => {
            let p = params(rest, &["tree"], line.number)?;
            let tree = p.get("tree").ok_or_else(|| LoadError::BadParameter {
                line: line.number,
                message: "subtree requires tree=<name>".to_string(),
            })?;
            NodeKind::Subtree { tree: tree.clone() }
        }
        "action" => {
            if rest.len() != 1 {
                return Err(LoadError::BadParameter {
                    line: line.number,
                    message: "action takes exactly one name".to_string(),
                });
            }
            check_name(&rest[0], line.number)?;
            NodeKind::Action {
                name: rest[0].clone(),
            }
        }
        "condition" => {
            if rest.is_empty() {
                return Err(LoadError::BadParameter {
                    line: line.number,
                    message: "condition takes an expression".to_string(),
                });
            }
            let src = rest.join(" ");
            NodeKind::Condition {
                expr: Expr::parse(&src, line.number)?,
            }
        }
        "set_var" => {
            // set_var <name> <op> <literal>
            if rest.len() < 3 {
                return Err(LoadError::BadParameter {
                    line: line.number,
                    message: "set_var takes <name> <op> <literal>".to_string(),
                });
            }
            check_name(&rest[0], line.number)?;
            let op = SetOp::parse(&rest[1]).ok_or_else(|| LoadError::BadParameter {
                line: line.number,
                message: format!("unknown set_var operation `{}`", rest[1]),
            })?;
            let mut lp = LiteralParser::new(&rest[2..], line.number);
            let value = lp.parse_value()?;
            if !lp.at_end() {
                return Err(LoadError::Syntax {
                    line: line.number,
                    message: "trailing tokens after set_var value".to_string(),
                });
            }
            NodeKind::SetVar {
                var: rest[0].clone(),
                op,
                value,
            }
        }
        "check_var" => {
            // check_var <name> <cmp-op> <literal>
            if rest.len() < 3 {
                return Err(LoadError::BadParameter {
                    line: line.number,
                    message: "check_var takes <name> <cmp-op> <literal>".to_string(),
                });
            }
            check_name(&rest[0], line.number)?;
            let op = CmpOp::parse(&rest[1]).ok_or_else(|| LoadError::BadParameter {
                line: line.number,
                message: format!("unknown comparison operator `{}`", rest[1]),
            })?;
            let mut lp = LiteralParser::new(&rest[2..], line.number);
            let value = lp.parse_value()?;
            if !lp.at_end() {
                return Err(LoadError::Syntax {
                    line: line.number,
                    message: "trailing tokens after check_var value".to_string(),
                });
            }
            NodeKind::CheckVar {
                var: rest[0].clone(),
                op,
                value,
            }
        }
        "check_trigger" => {
            if rest.len() != 1 {
                return Err(LoadError::BadParameter {
                    line: line.number,
                    message: "check_trigger takes exactly one name".to_string(),
                });
            }
            check_name(&rest[0], line.number)?;
            NodeKind::CheckTrigger {
                var: rest[0].clone(),
            }
        }
        other => {
            return Err(LoadError::UnknownKind {
                line: line.number,
                kind: other.to_string(),
            });
        }
    };
    Ok(Node {
        kind,
        children: Vec::new(),
    })
}

pub fn tree_to_text(tree: &Tree) -> String {
    let mut out = String::new();
    out.push_str(&format!("tree {}", tree.name));
    if let Some(plan) = &tree.plan {
        out.push_str(&format!(" plan={plan}"));
    }
    out.push('\n');
    write_node(&tree.root, 0, &mut out);
    out
}

fn write_node(node: &Node, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    let line = match &node.kind {
        NodeKind::Sequence => "sequence".to_string(),
        NodeKind::Selector => "selector".to_string(),
        NodeKind::DynamicSequence => "dynamic_sequence".to_string(),
        NodeKind::DynamicSelector => "dynamic_selector".to_string(),
        NodeKind::RandomSelector => "random_selector".to_string(),
        NodeKind::RandomSequence => "random_sequence".to_string(),
        NodeKind::Invert => "invert".to_string(),
        NodeKind::AlwaysSucceed => "always_succeed".to_string(),
        NodeKind::AlwaysFail => "always_fail".to_string(),
        NodeKind::RepeatUntilSuccess => "repeat_until_success".to_string(),
        NodeKind::RepeatUntilFailure => "repeat_until_failure".to_string(),
        NodeKind::Parallel {
            succ_req,
            fail_req,
            repeat,
        } => {
            format!("parallel succ={succ_req} fail={fail_req} repeat={repeat}")
        }
        NodeKind::ProbabilitySelector {
            weights,
            abort_on_failure,
        } => {
            let ws: Vec<String> = weights.iter().map(u32::to_string).collect();
            format!(
                "probability_selector weights={} abort_on_failure={abort_on_failure}",
                ws.join(",")
            )
        }
        NodeKind::Repeat {
            times,
            abort_on_failure,
        } => match times {
            Some(t) => format!("repeat times={t} abort_on_failure={abort_on_failure}"),
            None => format!("repeat forever=true abort_on_failure={abort_on_failure}"),
        },
        NodeKind::Cooldown {
            var,
            duration_ticks,
            trigger_on_failure,
        } => {
            format!(
                "cooldown var={var} duration={duration_ticks} trigger_on_failure={trigger_on_failure}"
            )
        }
        NodeKind::Delay { ticks } => format!("delay ticks={ticks}"),
        NodeKind::TimeLimit { ticks } => format!("time_limit ticks={ticks}"),
        NodeKind::Wait { ticks } => format!("wait ticks={ticks}"),
        NodeKind::RunLimit { limit, policy } => {
            format!("run_limit limit={limit} policy={}", policy.name())
        }
        NodeKind::ForEach {
            array_var,
            save_var,
        } => format!("for_each array={array_var} save={save_var}"),
        NodeKind::NewScope { plan } => match plan {
            Some(p) => format!("new_scope plan={p}"),
            None => "new_scope".to_string(),
        },
        NodeKind::Subtree { tree } => format!("subtree tree={tree}"),
        NodeKind::Action { name } => format!("action {name}"),
        NodeKind::Condition { expr } => format!("condition {}", expr.to_source()),
        NodeKind::SetVar { var, op, value } => {
            format!("set_var {var} {} {}", op.name(), value.to_literal())
        }
        NodeKind::CheckVar { var, op, value } => {
            format!("check_var {var} {} {}", op.name(), value.to_literal())
        }
        NodeKind::CheckTrigger { var } => format!("check_trigger {var}"),
    };
    out.push_str(&format!("{pad}{line}\n"));
    for c in &node.children {
        write_node(c, indent + 1, out);
    }
}

// ----------------------------------------------------------------
// hsm/1
// ----------------------------------------------------------------

pub fn parse_hsm(input: &str) -> Result<HsmDef, LoadError> {
    let lines = split_lines(input)?;
    if lines.is_empty() || !lines[0].text.starts_with("hsm ") {
        return Err(LoadError::Syntax {
            line: 1,
            message: "an hsm file starts with `hsm <name> [plan=<plan>]`".to_string(),
        });
    }
    let header = tokenise(&lines[0].text);
    if header.len() < 2 {
        return Err(LoadError::Syntax {
            line: 1,
            message: "`hsm` takes a name".to_string(),
        });
    }
    check_name(&header[1], 1)?;
    let hp = params(&header[2..], &["plan"], 1)?;
    let plan = hp.get("plan").cloned();
    let mut pos = 1;
    let mut root: Option<HsmState> = None;
    let mut transitions: Vec<HsmTransitionDef> = Vec::new();
    while pos < lines.len() {
        let line = &lines[pos];
        if line.indent != 0 {
            return Err(LoadError::Syntax {
                line: line.number,
                message: "only state children may be indented".to_string(),
            });
        }
        if line.text.starts_with("state ") {
            if root.is_some() {
                return Err(LoadError::Syntax {
                    line: line.number,
                    message: "an hsm has exactly one root state".to_string(),
                });
            }
            let mut p = pos;
            let states = parse_hsm_states(&lines, &mut p, 0)?;
            pos = p;
            root = Some(states.into_iter().next().ok_or_else(|| LoadError::Syntax {
                line: line.number,
                message: "missing root state".to_string(),
            })?);
        } else if line.text.starts_with("on ") {
            transitions.push(parse_hsm_transition(line)?);
            pos += 1;
        } else {
            return Err(LoadError::UnknownKind {
                line: line.number,
                kind: line.text.split(' ').next().unwrap_or("").to_string(),
            });
        }
    }
    let root = root.ok_or_else(|| LoadError::Syntax {
        line: 1,
        message: "an hsm file declares no root state".to_string(),
    })?;
    Ok(HsmDef {
        name: header[1].clone(),
        plan,
        root,
        transitions,
    })
}

fn parse_hsm_states(
    lines: &[Line],
    pos: &mut usize,
    indent: usize,
) -> Result<Vec<HsmState>, LoadError> {
    let mut out = Vec::new();
    while *pos < lines.len()
        && lines[*pos].indent == indent
        && lines[*pos].text.starts_with("state ")
    {
        let line = &lines[*pos];
        *pos += 1;
        let mut state = parse_hsm_state_line(line)?;
        if *pos < lines.len() && lines[*pos].indent > indent {
            let child_indent = lines[*pos].indent;
            if child_indent != indent + 1 {
                return Err(LoadError::Syntax {
                    line: lines[*pos].number,
                    message: "state indentation jumps more than one level".to_string(),
                });
            }
            state.children = parse_hsm_states(lines, pos, child_indent)?;
        }
        out.push(state);
    }
    Ok(out)
}

fn parse_hsm_state_line(line: &Line) -> Result<HsmState, LoadError> {
    let tokens = tokenise(&line.text);
    // tokens[0] == "state", tokens[1] == name, rest are params or
    // `on <event>=<handler>` handler pairs.
    if tokens.len() < 2 {
        return Err(LoadError::Syntax {
            line: line.number,
            message: "`state` takes a name".to_string(),
        });
    }
    check_name(&tokens[1], line.number)?;
    let mut handlers: Vec<(String, String)> = Vec::new();
    let mut param_tokens: Vec<String> = Vec::new();
    let mut i = 2;
    while i < tokens.len() {
        if tokens[i] == "on" {
            let pair = tokens.get(i + 1).ok_or_else(|| LoadError::BadParameter {
                line: line.number,
                message: "`on` in a state line takes <event>=<handler>".to_string(),
            })?;
            let (ev, handler) = pair
                .split_once('=')
                .ok_or_else(|| LoadError::BadParameter {
                    line: line.number,
                    message: format!("handler must be <event>=<handler>, found `{pair}`"),
                })?;
            handlers.push((ev.to_string(), handler.to_string()));
            i += 2;
        } else {
            param_tokens.push(tokens[i].clone());
            i += 1;
        }
    }
    let p = params(
        &param_tokens,
        &[
            "plan",
            "initial",
            "on_enter",
            "on_update",
            "on_exit",
            "tree",
            "success_event",
            "failure_event",
        ],
        line.number,
    )?;
    Ok(HsmState {
        name: tokens[1].clone(),
        plan: p.get("plan").cloned(),
        on_enter: p.get("on_enter").cloned(),
        on_update: p.get("on_update").cloned(),
        on_exit: p.get("on_exit").cloned(),
        handlers,
        initial: p.get("initial").cloned(),
        tree: p.get("tree").cloned(),
        success_event: p.get("success_event").cloned(),
        failure_event: p.get("failure_event").cloned(),
        children: Vec::new(),
    })
}

fn parse_hsm_transition(line: &Line) -> Result<HsmTransitionDef, LoadError> {
    // on <event> : <from> -> <to> [guard <expr>]
    let tokens = tokenise(&line.text);
    if tokens.len() < 6 || tokens[2] != ":" || tokens[4] != "->" {
        return Err(LoadError::Syntax {
            line: line.number,
            message: "expected `on <event> : <from> -> <to> [guard <expr>]`".to_string(),
        });
    }
    let from = if tokens[3] == "*" {
        None
    } else {
        Some(tokens[3].clone())
    };
    let mut guard = None;
    if tokens.len() > 6 {
        if tokens[6] != "guard" {
            return Err(LoadError::Syntax {
                line: line.number,
                message: "expected `guard <expr>` after the transition target".to_string(),
            });
        }
        let src = tokens[7..].join(" ");
        guard = Some(Expr::parse(&src, line.number)?);
    }
    Ok(HsmTransitionDef {
        from,
        to: tokens[5].clone(),
        event: tokens[1].clone(),
        guard,
    })
}

pub fn hsm_to_text(def: &HsmDef) -> String {
    let mut out = String::new();
    out.push_str(&format!("hsm {}", def.name));
    if let Some(plan) = &def.plan {
        out.push_str(&format!(" plan={plan}"));
    }
    out.push('\n');
    write_hsm_state(&def.root, 0, &mut out);
    for t in &def.transitions {
        out.push_str(&format!(
            "on {} : {} -> {}",
            t.event,
            t.from.as_deref().unwrap_or("*"),
            t.to
        ));
        if let Some(g) = &t.guard {
            out.push_str(&format!(" guard {}", g.to_source()));
        }
        out.push('\n');
    }
    out
}

fn write_hsm_state(state: &HsmState, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    let mut line = format!("{pad}state {}", state.name);
    if let Some(p) = &state.plan {
        line.push_str(&format!(" plan={p}"));
    }
    if let Some(i) = &state.initial {
        line.push_str(&format!(" initial={i}"));
    }
    if let Some(a) = &state.on_enter {
        line.push_str(&format!(" on_enter={a}"));
    }
    if let Some(a) = &state.on_update {
        line.push_str(&format!(" on_update={a}"));
    }
    if let Some(a) = &state.on_exit {
        line.push_str(&format!(" on_exit={a}"));
    }
    if let Some(t) = &state.tree {
        line.push_str(&format!(" tree={t}"));
    }
    if let Some(e) = &state.success_event {
        line.push_str(&format!(" success_event={e}"));
    }
    if let Some(e) = &state.failure_event {
        line.push_str(&format!(" failure_event={e}"));
    }
    for (ev, h) in &state.handlers {
        line.push_str(&format!(" on {ev}={h}"));
    }
    out.push_str(&line);
    out.push('\n');
    for c in &state.children {
        write_hsm_state(c, indent + 1, out);
    }
}

// ----------------------------------------------------------------
// statechart/1
// ----------------------------------------------------------------

pub fn parse_chart(input: &str) -> Result<ChartDef, LoadError> {
    let lines = split_lines(input)?;
    if lines.is_empty() || !lines[0].text.starts_with("chart ") {
        return Err(LoadError::Syntax {
            line: 1,
            message: "a chart file starts with `chart <name>`".to_string(),
        });
    }
    let header = tokenise(&lines[0].text);
    if header.len() != 2 {
        return Err(LoadError::Syntax {
            line: 1,
            message: "`chart` takes exactly one name".to_string(),
        });
    }
    check_name(&header[1], 1)?;
    let mut pos = 1;
    let mut root: Option<ChartState> = None;
    let mut transitions: Vec<ChartTransitionDef> = Vec::new();
    while pos < lines.len() {
        let line = &lines[pos];
        if line.indent != 0 {
            return Err(LoadError::Syntax {
                line: line.number,
                message: "only state children may be indented".to_string(),
            });
        }
        if is_chart_state_line(&line.text) {
            if root.is_some() {
                return Err(LoadError::Syntax {
                    line: line.number,
                    message: "a chart has exactly one root state".to_string(),
                });
            }
            let mut p = pos;
            let states = parse_chart_states(&lines, &mut p, 0)?;
            pos = p;
            root = Some(states.into_iter().next().ok_or_else(|| LoadError::Syntax {
                line: line.number,
                message: "missing root state".to_string(),
            })?);
        } else if line.text.starts_with("on ")
            || line.text.starts_with("auto ")
            || line.text == "auto"
        {
            transitions.push(parse_chart_transition(line)?);
            pos += 1;
        } else {
            return Err(LoadError::UnknownKind {
                line: line.number,
                kind: line.text.split(' ').next().unwrap_or("").to_string(),
            });
        }
    }
    let root = root.ok_or_else(|| LoadError::Syntax {
        line: 1,
        message: "a chart file declares no root state".to_string(),
    })?;
    Ok(ChartDef {
        name: header[1].clone(),
        root,
        transitions,
    })
}

fn is_chart_state_line(text: &str) -> bool {
    text.starts_with("atomic ")
        || text.starts_with("compound ")
        || text.starts_with("parallel ")
        || text.starts_with("history ")
}

fn parse_chart_states(
    lines: &[Line],
    pos: &mut usize,
    indent: usize,
) -> Result<Vec<ChartState>, LoadError> {
    let mut out = Vec::new();
    while *pos < lines.len()
        && lines[*pos].indent == indent
        && is_chart_state_line(&lines[*pos].text)
    {
        let line = &lines[*pos];
        *pos += 1;
        let mut state = parse_chart_state_line(line)?;
        if *pos < lines.len() && lines[*pos].indent > indent {
            let child_indent = lines[*pos].indent;
            if child_indent != indent + 1 {
                return Err(LoadError::Syntax {
                    line: lines[*pos].number,
                    message: "state indentation jumps more than one level".to_string(),
                });
            }
            state.children = parse_chart_states(lines, pos, child_indent)?;
        }
        out.push(state);
    }
    Ok(out)
}

fn parse_chart_state_line(line: &Line) -> Result<ChartState, LoadError> {
    let tokens = tokenise(&line.text);
    if tokens.len() < 2 {
        return Err(LoadError::Syntax {
            line: line.number,
            message: "a state line takes a kind and a name".to_string(),
        });
    }
    check_name(&tokens[1], line.number)?;
    // `history <name> deep` is a bare flag, not key=value.
    let deep = tokens.iter().any(|t| t == "deep");
    let param_tokens: Vec<String> = tokens[2..]
        .iter()
        .filter(|t| *t != "deep")
        .cloned()
        .collect();
    let p = params(
        &param_tokens,
        &["initial", "default", "on_enter", "on_exit", "on_step"],
        line.number,
    )?;
    let kind = match tokens[0].as_str() {
        "atomic" => ChartKind::Atomic,
        "compound" => ChartKind::Compound,
        "parallel" => ChartKind::Parallel,
        "history" => ChartKind::History { deep },
        other => {
            return Err(LoadError::UnknownKind {
                line: line.number,
                kind: other.to_string(),
            });
        }
    };
    Ok(ChartState {
        name: tokens[1].clone(),
        kind,
        initial: p.get("initial").cloned(),
        history_default: p.get("default").cloned(),
        on_enter: p.get("on_enter").cloned(),
        on_exit: p.get("on_exit").cloned(),
        on_step: p.get("on_step").cloned(),
        children: Vec::new(),
    })
}

fn parse_chart_transition(line: &Line) -> Result<ChartTransitionDef, LoadError> {
    // on <event> : <from> -> <to> [guard <expr>] [delay <ticks>]
    // auto : <from> -> <to> [guard <expr>] [delay <ticks>]
    let tokens = tokenise(&line.text);
    let (event, rest): (Option<String>, &[String]) = if tokens[0] == "auto" {
        (None, &tokens[1..])
    } else if tokens[0] == "on" && tokens.len() >= 2 {
        (Some(tokens[1].clone()), &tokens[2..])
    } else {
        return Err(LoadError::Syntax {
            line: line.number,
            message: "expected `on <event> : ...` or `auto : ...`".to_string(),
        });
    };
    if rest.len() < 4 || rest[0] != ":" || rest[2] != "->" {
        return Err(LoadError::Syntax {
            line: line.number,
            message: "expected `: <from> -> <to> [guard <expr>] [delay <ticks>]`".to_string(),
        });
    }
    let from = rest[1].clone();
    let to = rest[3].clone();
    let mut guard = None;
    let mut delay_ticks = 0u32;
    let mut i = 4;
    while i < rest.len() {
        match rest[i].as_str() {
            "guard" => {
                // The guard runs to the next top-level `delay`
                // keyword or end of line.
                let mut j = i + 1;
                let mut depth = 0i32;
                while j < rest.len() {
                    if rest[j] == "(" {
                        depth += 1;
                    } else if rest[j] == ")" {
                        depth -= 1;
                    }
                    if depth == 0 && rest[j] == "delay" {
                        break;
                    }
                    j += 1;
                }
                let src = rest[i + 1..j].join(" ");
                guard = Some(Expr::parse(&src, line.number)?);
                i = j;
            }
            "delay" => {
                let v = rest.get(i + 1).ok_or_else(|| LoadError::BadParameter {
                    line: line.number,
                    message: "`delay` takes a tick count".to_string(),
                })?;
                delay_ticks = v.parse::<u32>().map_err(|_| LoadError::BadParameter {
                    line: line.number,
                    message: format!("bad delay `{v}`"),
                })?;
                i += 2;
            }
            other => {
                return Err(LoadError::Syntax {
                    line: line.number,
                    message: format!("unexpected token `{other}` in transition"),
                });
            }
        }
    }
    Ok(ChartTransitionDef {
        from,
        to,
        event,
        guard,
        delay_ticks,
    })
}

pub fn chart_to_text(def: &ChartDef) -> String {
    let mut out = String::new();
    out.push_str(&format!("chart {}\n", def.name));
    write_chart_state(&def.root, 0, &mut out);
    for t in &def.transitions {
        match &t.event {
            Some(ev) => out.push_str(&format!("on {ev} : {} -> {}", t.from, t.to)),
            None => out.push_str(&format!("auto : {} -> {}", t.from, t.to)),
        }
        if let Some(g) = &t.guard {
            out.push_str(&format!(" guard {}", g.to_source()));
        }
        if t.delay_ticks > 0 {
            out.push_str(&format!(" delay {}", t.delay_ticks));
        }
        out.push('\n');
    }
    out
}

fn write_chart_state(state: &ChartState, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    let mut line = match state.kind {
        ChartKind::Atomic => format!("{pad}atomic {}", state.name),
        ChartKind::Compound => format!("{pad}compound {}", state.name),
        ChartKind::Parallel => format!("{pad}parallel {}", state.name),
        ChartKind::History { deep } => {
            if deep {
                format!("{pad}history {} deep", state.name)
            } else {
                format!("{pad}history {}", state.name)
            }
        }
    };
    if let Some(i) = &state.initial {
        line.push_str(&format!(" initial={i}"));
    }
    if let Some(d) = &state.history_default {
        line.push_str(&format!(" default={d}"));
    }
    if let Some(a) = &state.on_enter {
        line.push_str(&format!(" on_enter={a}"));
    }
    if let Some(a) = &state.on_exit {
        line.push_str(&format!(" on_exit={a}"));
    }
    if let Some(a) = &state.on_step {
        line.push_str(&format!(" on_step={a}"));
    }
    out.push_str(&line);
    out.push('\n');
    for c in &state.children {
        write_chart_state(c, indent + 1, out);
    }
}
