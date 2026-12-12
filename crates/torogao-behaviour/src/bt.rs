//! Behaviour trees (DESIGN.md §1): the LimboAI task lifecycle and
//! node semantics as data plus a deterministic runtime.
//!
//! Lifecycle (studied): `execute` enters a non-RUNNING task (first
//! aborting children left non-FRESH by a previous run), ticks it,
//! and exits it when it reaches a terminal status, resetting its
//! elapsed tick count. `abort` recursively aborts children, exits
//! a RUNNING task, and resets it to FRESH.

use crate::blackboard::{Blackboard, PlanSet};
use crate::error::{Error, LoadError};
use crate::expr::{CmpOp, Expr, compare};
use crate::runtime::limits;
use crate::runtime::{Host, Rng, Trace};
use crate::value::Value;
use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Fresh,
    Running,
    Failure,
    Success,
}

impl Status {
    pub fn name(&self) -> &'static str {
        match self {
            Status::Fresh => "FRESH",
            Status::Running => "RUNNING",
            Status::Failure => "FAILURE",
            Status::Success => "SUCCESS",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
}

impl SetOp {
    pub fn parse(s: &str) -> Option<SetOp> {
        match s {
            "assign" => Some(SetOp::Assign),
            "add" => Some(SetOp::Add),
            "sub" => Some(SetOp::Sub),
            "mul" => Some(SetOp::Mul),
            "div" => Some(SetOp::Div),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            SetOp::Assign => "assign",
            SetOp::Add => "add",
            SetOp::Sub => "sub",
            SetOp::Mul => "mul",
            SetOp::Div => "div",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountPolicy {
    All,
    Success,
    Failure,
}

impl CountPolicy {
    pub fn parse(s: &str) -> Option<CountPolicy> {
        match s {
            "all" => Some(CountPolicy::All),
            "success" => Some(CountPolicy::Success),
            "failure" => Some(CountPolicy::Failure),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            CountPolicy::All => "all",
            CountPolicy::Success => "success",
            CountPolicy::Failure => "failure",
        }
    }
}

/// A behaviour-tree node kind. Children live in `Node::children`;
/// arity is validated at load (DESIGN.md §1.2–§1.5).
#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Sequence,
    Selector,
    DynamicSequence,
    DynamicSelector,
    Parallel {
        succ_req: u32,
        fail_req: u32,
        repeat: bool,
    },
    ProbabilitySelector {
        weights: Vec<u32>,
        abort_on_failure: bool,
    },
    RandomSelector,
    RandomSequence,
    Invert,
    AlwaysSucceed,
    AlwaysFail,
    Repeat {
        times: Option<u32>,
        abort_on_failure: bool,
    },
    RepeatUntilSuccess,
    RepeatUntilFailure,
    Cooldown {
        var: String,
        duration_ticks: u32,
        trigger_on_failure: bool,
    },
    Delay {
        ticks: u32,
    },
    TimeLimit {
        ticks: u32,
    },
    RunLimit {
        limit: u32,
        policy: CountPolicy,
    },
    ForEach {
        array_var: String,
        save_var: String,
    },
    NewScope {
        plan: Option<String>,
    },
    Subtree {
        tree: String,
    },
    Action {
        name: String,
    },
    Condition {
        expr: Expr,
    },
    Wait {
        ticks: u32,
    },
    SetVar {
        var: String,
        op: SetOp,
        value: Value,
    },
    CheckVar {
        var: String,
        op: CmpOp,
        value: Value,
    },
    CheckTrigger {
        var: String,
    },
}

impl NodeKind {
    pub fn keyword(&self) -> &'static str {
        match self {
            NodeKind::Sequence => "sequence",
            NodeKind::Selector => "selector",
            NodeKind::DynamicSequence => "dynamic_sequence",
            NodeKind::DynamicSelector => "dynamic_selector",
            NodeKind::Parallel { .. } => "parallel",
            NodeKind::ProbabilitySelector { .. } => "probability_selector",
            NodeKind::RandomSelector => "random_selector",
            NodeKind::RandomSequence => "random_sequence",
            NodeKind::Invert => "invert",
            NodeKind::AlwaysSucceed => "always_succeed",
            NodeKind::AlwaysFail => "always_fail",
            NodeKind::Repeat { .. } => "repeat",
            NodeKind::RepeatUntilSuccess => "repeat_until_success",
            NodeKind::RepeatUntilFailure => "repeat_until_failure",
            NodeKind::Cooldown { .. } => "cooldown",
            NodeKind::Delay { .. } => "delay",
            NodeKind::TimeLimit { .. } => "time_limit",
            NodeKind::RunLimit { .. } => "run_limit",
            NodeKind::ForEach { .. } => "for_each",
            NodeKind::NewScope { .. } => "new_scope",
            NodeKind::Subtree { .. } => "subtree",
            NodeKind::Action { .. } => "action",
            NodeKind::Condition { .. } => "condition",
            NodeKind::Wait { .. } => "wait",
            NodeKind::SetVar { .. } => "set_var",
            NodeKind::CheckVar { .. } => "check_var",
            NodeKind::CheckTrigger { .. } => "check_trigger",
        }
    }

    /// (min, max) children.
    fn arity(&self) -> (usize, usize) {
        match self {
            NodeKind::Sequence
            | NodeKind::Selector
            | NodeKind::DynamicSequence
            | NodeKind::DynamicSelector
            | NodeKind::Parallel { .. }
            | NodeKind::ProbabilitySelector { .. }
            | NodeKind::RandomSelector
            | NodeKind::RandomSequence => (1, usize::MAX),
            NodeKind::Invert
            | NodeKind::AlwaysSucceed
            | NodeKind::AlwaysFail
            | NodeKind::Repeat { .. }
            | NodeKind::RepeatUntilSuccess
            | NodeKind::RepeatUntilFailure
            | NodeKind::Cooldown { .. }
            | NodeKind::Delay { .. }
            | NodeKind::TimeLimit { .. }
            | NodeKind::RunLimit { .. }
            | NodeKind::ForEach { .. }
            | NodeKind::NewScope { .. } => (1, 1),
            NodeKind::Subtree { .. }
            | NodeKind::Action { .. }
            | NodeKind::Condition { .. }
            | NodeKind::Wait { .. }
            | NodeKind::SetVar { .. }
            | NodeKind::CheckVar { .. }
            | NodeKind::CheckTrigger { .. } => (0, 0),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub children: Vec<Node>,
}

/// A behaviour tree: `behaviour-tree/1`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    pub name: String,
    pub plan: Option<String>,
    pub root: Node,
}

impl Tree {
    pub fn node_count(&self) -> usize {
        fn count(n: &Node) -> usize {
            1 + n.children.iter().map(count).sum::<usize>()
        }
        count(&self.root)
    }

    pub fn validate(&self) -> Result<(), LoadError> {
        let nodes = self.node_count();
        if nodes > limits::MAX_NODES_PER_TREE {
            return Err(LoadError::TreeTooLarge { nodes });
        }
        fn walk(node: &Node, depth: usize) -> Result<(), LoadError> {
            if depth > limits::MAX_TREE_DEPTH {
                return Err(LoadError::TreeTooDeep { depth });
            }
            let (min, max) = node.kind.arity();
            if node.children.len() < min || node.children.len() > max {
                return Err(LoadError::BadParameter {
                    line: 0,
                    message: format!(
                        "node `{}` takes {min}..={max} children, found {}",
                        node.kind.keyword(),
                        node.children.len()
                    ),
                });
            }
            if let NodeKind::ProbabilitySelector { weights, .. } = &node.kind {
                if weights.len() != node.children.len() {
                    return Err(LoadError::BadParameter {
                        line: 0,
                        message: format!(
                            "probability_selector has {} weights for {} children",
                            weights.len(),
                            node.children.len()
                        ),
                    });
                }
                if weights.iter().all(|w| *w == 0) {
                    return Err(LoadError::BadParameter {
                        line: 0,
                        message: "probability_selector weights are all zero".to_string(),
                    });
                }
            }
            if let NodeKind::Parallel {
                succ_req, fail_req, ..
            } = &node.kind
            {
                let n = node.children.len() as u32;
                if *succ_req == 0 || *fail_req == 0 || *succ_req > n || *fail_req > n {
                    return Err(LoadError::BadParameter {
                        line: 0,
                        message: "parallel success/failure requirements must be in 1..=child count"
                            .to_string(),
                    });
                }
            }
            for c in &node.children {
                walk(c, depth + 1)?;
            }
            Ok(())
        }
        walk(&self.root, 1)
    }
}

/// A validated set of trees, keyed by name.
#[derive(Clone, Debug, Default)]
pub struct TreeSet {
    trees: BTreeMap<String, Tree>,
}

impl TreeSet {
    pub fn new() -> TreeSet {
        TreeSet {
            trees: BTreeMap::new(),
        }
    }

    pub fn add(&mut self, tree: Tree) -> Result<(), LoadError> {
        tree.validate()?;
        if self.trees.contains_key(&tree.name) {
            return Err(LoadError::DuplicateTree {
                name: tree.name.clone(),
            });
        }
        self.trees.insert(tree.name.clone(), tree);
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&Tree> {
        self.trees.get(name)
    }

    /// Cross-tree validation: subtree references resolve.
    pub fn validate(&self) -> Result<(), LoadError> {
        fn walk(node: &Node, set: &TreeSet) -> Result<(), LoadError> {
            if let NodeKind::Subtree { tree } = &node.kind {
                if set.get(tree).is_none() {
                    return Err(LoadError::UnknownTree { name: tree.clone() });
                }
            }
            for c in &node.children {
                walk(c, set)?;
            }
            Ok(())
        }
        for t in self.trees.values() {
            walk(&t.root, self)?;
        }
        Ok(())
    }
}

// ----------------------------------------------------------------
// Runtime
// ----------------------------------------------------------------

#[derive(Default)]
struct NodeRt {
    status: Status,
    elapsed: u64,
    /// Memory index for sequence/selector; iteration counter for
    /// repeat (starts at 1 on enter, per the studied semantics);
    /// counted runs for run-limit.
    counter: usize,
    prob_current: Option<usize>,
    prob_failed: Vec<bool>,
    rand_order: Vec<usize>,
    foreach_snapshot: Vec<Value>,
    foreach_idx: usize,
    child_scope: Option<usize>,
    subtree: Option<Box<BtInstance>>,
    children: Vec<NodeRt>,
}

struct Ctx<'a> {
    bb: &'a mut Blackboard,
    host: &'a mut dyn Host,
    trace: &'a mut Trace,
    trees: &'a TreeSet,
    plans: &'a PlanSet,
    visits: usize,
    tick: u64,
    rng: Rng,
}

/// A running behaviour-tree instance. Owns its blackboard scope
/// (created from the tree's plan, parented as given).
pub struct BtInstance {
    tree: Tree,
    scope: usize,
    root: NodeRt,
    tick_count: u64,
    rng: Rng,
}

impl BtInstance {
    pub fn new(
        tree: &Tree,
        trees: &TreeSet,
        plans: &PlanSet,
        bb: &mut Blackboard,
        parent_scope: Option<usize>,
        seed: u64,
    ) -> Result<BtInstance, LoadError> {
        Self::new_depth(tree, trees, plans, bb, parent_scope, seed, 1)
    }

    fn new_depth(
        tree: &Tree,
        trees: &TreeSet,
        plans: &PlanSet,
        bb: &mut Blackboard,
        parent_scope: Option<usize>,
        seed: u64,
        depth: usize,
    ) -> Result<BtInstance, LoadError> {
        if depth > limits::MAX_TREE_DEPTH {
            return Err(LoadError::TreeTooDeep { depth });
        }
        let scope = match &tree.plan {
            Some(plan) => bb.instantiate(plans, plan, parent_scope)?,
            None => bb
                .new_scope(parent_scope)
                .map_err(|_| LoadError::PlanTooLarge { vars: 0 })?,
        };
        let mut rng = Rng::new(seed);
        let root = Self::build_rt(&tree.root, trees, plans, bb, scope, &mut rng, depth)?;
        Ok(BtInstance {
            tree: tree.clone(),
            scope,
            root,
            tick_count: 0,
            rng,
        })
    }

    fn build_rt(
        node: &Node,
        trees: &TreeSet,
        plans: &PlanSet,
        bb: &mut Blackboard,
        scope: usize,
        rng: &mut Rng,
        depth: usize,
    ) -> Result<NodeRt, LoadError> {
        let mut rt = NodeRt::default();
        match &node.kind {
            NodeKind::NewScope { plan } => {
                let child_scope = match plan {
                    Some(p) => bb.instantiate(plans, p, Some(scope))?,
                    None => bb
                        .new_scope(Some(scope))
                        .map_err(|_| LoadError::PlanTooLarge { vars: 0 })?,
                };
                rt.child_scope = Some(child_scope);
                let child = Self::build_rt(
                    &node.children[0],
                    trees,
                    plans,
                    bb,
                    child_scope,
                    rng,
                    depth + 1,
                )?;
                rt.children = vec![child];
            }
            NodeKind::Subtree { tree } => {
                let sub = trees
                    .get(tree)
                    .ok_or_else(|| LoadError::UnknownTree { name: tree.clone() })?;
                let sub_seed = rng.next_u64();
                let inst =
                    BtInstance::new_depth(sub, trees, plans, bb, Some(scope), sub_seed, depth + 1)?;
                rt.subtree = Some(Box::new(inst));
                rt.children = Vec::new();
            }
            _ => {
                for c in &node.children {
                    rt.children
                        .push(Self::build_rt(c, trees, plans, bb, scope, rng, depth + 1)?);
                }
            }
        }
        Ok(rt)
    }

    pub fn scope(&self) -> usize {
        self.scope
    }

    pub fn status(&self) -> Status {
        self.root.status
    }

    pub fn tick_count(&self) -> u64 {
        self.tick_count
    }

    /// Advance the tree by one tick.
    pub fn tick(
        &mut self,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
        trees: &TreeSet,
        plans: &PlanSet,
    ) -> Result<Status, Error> {
        self.tick_count += 1;
        let rng = std::mem::replace(&mut self.rng, Rng::new(0));
        let mut ctx = Ctx {
            bb,
            host,
            trace,
            trees,
            plans,
            visits: 0,
            tick: self.tick_count,
            rng,
        };
        let path = self.tree.name.clone();
        let result = execute(&self.tree.root, &mut self.root, &mut ctx, self.scope, &path);
        self.rng = ctx.rng;
        result
    }

    /// Abort the whole tree (studied `abort` at the root).
    pub fn abort(&mut self, trace: &mut Trace) {
        let path = self.tree.name.clone();
        abort_node(&self.tree.root, &mut self.root, trace, &path);
    }

    /// Serialise the instance state (`bt-state/1`): one line per
    /// node in preorder. Restoring it into a fresh instance built
    /// from the same data reproduces the state byte-for-byte.
    pub fn save_state(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("bt-state {}\n", self.tree.name));
        out.push_str(&format!("tick {}\n", self.tick_count));
        save_node(&self.root, &mut out);
        out
    }

    pub fn restore_state(&mut self, text: &str) -> Result<(), LoadError> {
        let mut lines = text.lines();
        let header = lines.next().unwrap_or("");
        if header != format!("bt-state {}", self.tree.name) {
            return Err(LoadError::Syntax {
                line: 1,
                message: format!("bt-state header `{header}` does not name this tree"),
            });
        }
        let tick_line = lines.next().unwrap_or("");
        self.tick_count = tick_line
            .strip_prefix("tick ")
            .and_then(|n| n.parse::<u64>().ok())
            .ok_or_else(|| LoadError::Syntax {
                line: 2,
                message: "malformed bt-state tick line".to_string(),
            })?;
        let rest: Vec<&str> = lines.collect();
        let mut pos = 0;
        restore_node(&mut self.root, &rest, &mut pos)?;
        if pos != rest.len() {
            return Err(LoadError::Syntax {
                line: pos + 3,
                message: "trailing lines in bt-state".to_string(),
            });
        }
        Ok(())
    }
}

fn save_node(rt: &NodeRt, out: &mut String) {
    let prob = match rt.prob_current {
        Some(i) => i.to_string(),
        None => "-".to_string(),
    };
    let failed: Vec<String> = rt
        .prob_failed
        .iter()
        .map(|b| if *b { "1".into() } else { "0".into() })
        .collect();
    let order: Vec<String> = rt.rand_order.iter().map(usize::to_string).collect();
    out.push_str(&format!(
        "node {} {} {} {} [{}] [{}] {}\n",
        rt.status.name(),
        rt.elapsed,
        rt.counter,
        prob,
        failed.join(","),
        order.join(","),
        rt.foreach_idx,
    ));
    if !rt.foreach_snapshot.is_empty() {
        out.push_str(&format!(
            "snap {}\n",
            Value::List(rt.foreach_snapshot.clone()).to_literal()
        ));
    }
    if let Some(sub) = &rt.subtree {
        out.push_str(&sub.save_state());
    }
    for c in &rt.children {
        save_node(c, out);
    }
}

fn restore_node(rt: &mut NodeRt, lines: &[&str], pos: &mut usize) -> Result<(), LoadError> {
    let line = lines.get(*pos).copied().unwrap_or("");
    *pos += 1;
    let fields: Vec<&str> = line.split(' ').collect();
    if fields.len() != 8 || fields[0] != "node" {
        return Err(LoadError::Syntax {
            line: *pos + 2,
            message: format!("malformed bt-state node line `{line}`"),
        });
    }
    rt.status = match fields[1] {
        "FRESH" => Status::Fresh,
        "RUNNING" => Status::Running,
        "FAILURE" => Status::Failure,
        "SUCCESS" => Status::Success,
        other => {
            return Err(LoadError::Syntax {
                line: *pos + 2,
                message: format!("unknown status `{other}` in bt-state"),
            });
        }
    };
    rt.elapsed = fields[2].parse().map_err(|_| LoadError::Syntax {
        line: *pos + 2,
        message: "bad elapsed in bt-state".to_string(),
    })?;
    rt.counter = fields[3].parse().map_err(|_| LoadError::Syntax {
        line: *pos + 2,
        message: "bad counter in bt-state".to_string(),
    })?;
    rt.prob_current = if fields[4] == "-" {
        None
    } else {
        Some(fields[4].parse().map_err(|_| LoadError::Syntax {
            line: *pos + 2,
            message: "bad probability index in bt-state".to_string(),
        })?)
    };
    let failed_str = fields[5].trim_start_matches('[').trim_end_matches(']');
    rt.prob_failed = if failed_str.is_empty() {
        Vec::new()
    } else {
        failed_str.split(',').map(|s| s == "1").collect()
    };
    let order_str = fields[6].trim_start_matches('[').trim_end_matches(']');
    rt.rand_order = if order_str.is_empty() {
        Vec::new()
    } else {
        order_str
            .split(',')
            .map(|s| {
                s.parse::<usize>().map_err(|_| LoadError::Syntax {
                    line: *pos + 2,
                    message: "bad random order in bt-state".to_string(),
                })
            })
            .collect::<Result<Vec<usize>, LoadError>>()?
    };
    rt.foreach_idx = fields[7].parse().map_err(|_| LoadError::Syntax {
        line: *pos + 2,
        message: "bad for_each index in bt-state".to_string(),
    })?;
    // A `snap` line, when present, carries the for_each snapshot.
    if let Some(next) = lines.get(*pos).copied() {
        if let Some(lit) = next.strip_prefix("snap ") {
            *pos += 1;
            let tokens = crate::value::tokenise(lit);
            let mut lp = crate::value::LiteralParser::new(&tokens, *pos + 2);
            match lp.parse_value()? {
                Value::List(items) => rt.foreach_snapshot = items,
                _ => {
                    return Err(LoadError::Syntax {
                        line: *pos + 2,
                        message: "bt-state snap line is not a list".to_string(),
                    });
                }
            }
        }
    }
    if let Some(sub) = &mut rt.subtree {
        // The subtree instance saved its own block; reassemble it.
        let mut block = String::new();
        // Subtree blocks are self-delimiting: header + tick + node
        // lines for the subtree's own node count.
        let sub_nodes = sub.node_line_count();
        for _ in 0..sub_nodes + 2 {
            let l = lines.get(*pos).copied().unwrap_or("");
            *pos += 1;
            block.push_str(l);
            block.push('\n');
        }
        sub.restore_state(&block)?;
    }
    for c in &mut rt.children {
        restore_node(c, lines, pos)?;
    }
    Ok(())
}

impl BtInstance {
    fn node_line_count(&self) -> usize {
        fn count(rt: &NodeRt) -> usize {
            let mut n = 1;
            if !rt.foreach_snapshot.is_empty() {
                n += 1;
            }
            if let Some(sub) = &rt.subtree {
                n += sub.node_line_count() + 2;
            }
            for c in &rt.children {
                n += count(c);
            }
            n
        }
        count(&self.root)
    }
}

fn node_path(parent: &str, node: &Node, idx: usize) -> String {
    match &node.kind {
        NodeKind::Action { name } => format!("{parent}/action({name})"),
        _ => format!("{parent}/{}#{idx}", node.kind.keyword()),
    }
}

fn abort_node(data: &Node, rt: &mut NodeRt, trace: &mut Trace, path: &str) {
    for (i, c) in data.children.iter().enumerate() {
        let cp = node_path(path, c, i);
        if let Some(crt) = rt.children.get_mut(i) {
            abort_node(c, crt, trace, &cp);
        }
    }
    if let Some(sub) = &mut rt.subtree {
        sub.abort(trace);
    }
    if rt.status == Status::Running {
        trace.push(format!("bt exit {path} {}", Status::Fresh.name()));
    }
    rt.status = Status::Fresh;
    rt.elapsed = 0;
    rt.counter = 0;
    rt.prob_current = None;
    rt.prob_failed.clear();
    rt.rand_order.clear();
    rt.foreach_snapshot.clear();
    rt.foreach_idx = 0;
}

fn shuffle(rng: &mut Rng, order: &mut [usize]) {
    let n = order.len();
    if n < 2 {
        return;
    }
    for i in (1..n).rev() {
        let j = rng.below((i + 1) as u64) as usize;
        order.swap(i, j);
    }
}

fn pick_weighted(rng: &mut Rng, weights: &[u32], failed: &[bool]) -> Option<usize> {
    let total: u64 = weights
        .iter()
        .enumerate()
        .filter(|(i, _)| !failed.get(*i).copied().unwrap_or(false))
        .map(|(_, w)| *w as u64)
        .sum();
    if total == 0 {
        return None;
    }
    let mut r = rng.below(total);
    for (i, w) in weights.iter().enumerate() {
        if failed.get(i).copied().unwrap_or(false) {
            continue;
        }
        let w = *w as u64;
        if r < w {
            return Some(i);
        }
        r -= w;
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn execute(
    data: &Node,
    rt: &mut NodeRt,
    ctx: &mut Ctx<'_>,
    scope: usize,
    path: &str,
) -> Result<Status, Error> {
    ctx.visits += 1;
    if ctx.visits > limits::MAX_TICK_NODE_VISITS {
        return Err(Error::TickBudgetExceeded {
            limit: limits::MAX_TICK_NODE_VISITS,
        });
    }
    if rt.status != Status::Running {
        if rt.status != Status::Fresh {
            // Re-entry after completion: abort children left in a
            // non-FRESH state (studied execute() semantics).
            for (i, c) in data.children.iter().enumerate() {
                let cp = node_path(path, c, i);
                if let Some(crt) = rt.children.get_mut(i) {
                    abort_node(c, crt, ctx.trace, &cp);
                }
            }
        }
        ctx.trace.push(format!("bt enter {path}"));
        rt.elapsed = 0;
        enter(data, rt, ctx, scope)?;
    } else {
        rt.elapsed += 1;
    }
    let status = tick_node(data, rt, ctx, scope, path)?;
    rt.status = status;
    if status != Status::Running {
        ctx.trace.push(format!("bt exit {path} {status}"));
        rt.elapsed = 0;
    }
    Ok(status)
}

fn enter(data: &Node, rt: &mut NodeRt, ctx: &mut Ctx<'_>, scope: usize) -> Result<(), Error> {
    match &data.kind {
        NodeKind::Sequence
        | NodeKind::Selector
        | NodeKind::DynamicSequence
        | NodeKind::DynamicSelector => {
            rt.counter = 0;
        }
        NodeKind::Repeat { .. } => {
            // Studied: cur_iteration starts at 1 on enter.
            rt.counter = 1;
        }
        NodeKind::RunLimit { .. } => {
            rt.counter = 0;
        }
        NodeKind::ProbabilitySelector { weights, .. } => {
            rt.prob_failed = vec![false; data.children.len()];
            rt.prob_current = pick_weighted(&mut ctx.rng, weights, &rt.prob_failed);
        }
        NodeKind::RandomSelector | NodeKind::RandomSequence => {
            rt.rand_order = (0..data.children.len()).collect();
            shuffle(&mut ctx.rng, &mut rt.rand_order);
            rt.counter = 0;
        }
        NodeKind::ForEach { array_var, .. } => {
            rt.foreach_idx = 0;
            rt.foreach_snapshot = match ctx.bb.get_var(scope, array_var) {
                Some(Value::List(items)) => items,
                _ => Vec::new(),
            };
        }
        _ => {}
    }
    Ok(())
}

fn exec_child(
    data: &Node,
    rt: &mut NodeRt,
    ctx: &mut Ctx<'_>,
    scope: usize,
    path: &str,
    idx: usize,
) -> Result<Status, Error> {
    let child = &data.children[idx];
    let cp = node_path(path, child, idx);
    execute(child, &mut rt.children[idx], ctx, scope, &cp)
}

fn tick_node(
    data: &Node,
    rt: &mut NodeRt,
    ctx: &mut Ctx<'_>,
    scope: usize,
    path: &str,
) -> Result<Status, Error> {
    match &data.kind {
        NodeKind::Sequence => {
            let mut i = rt.counter;
            while i < data.children.len() {
                let s = exec_child(data, rt, ctx, scope, path, i)?;
                if s != Status::Success {
                    rt.counter = i;
                    return Ok(s);
                }
                i += 1;
            }
            Ok(Status::Success)
        }
        NodeKind::Selector => {
            let mut i = rt.counter;
            while i < data.children.len() {
                let s = exec_child(data, rt, ctx, scope, path, i)?;
                if s != Status::Failure {
                    rt.counter = i;
                    return Ok(s);
                }
                i += 1;
            }
            Ok(Status::Failure)
        }
        NodeKind::DynamicSequence => {
            let prev = rt.counter;
            for i in 0..data.children.len() {
                let s = exec_child(data, rt, ctx, scope, path, i)?;
                if s != Status::Success {
                    if prev > i && rt.children[prev].status == Status::Running {
                        let cp = node_path(path, &data.children[prev], prev);
                        abort_node(&data.children[prev], &mut rt.children[prev], ctx.trace, &cp);
                    }
                    rt.counter = i;
                    return Ok(s);
                }
            }
            rt.counter = data.children.len().saturating_sub(1);
            Ok(Status::Success)
        }
        NodeKind::DynamicSelector => {
            let prev = rt.counter;
            for i in 0..data.children.len() {
                let s = exec_child(data, rt, ctx, scope, path, i)?;
                if s != Status::Failure {
                    if prev > i && rt.children[prev].status == Status::Running {
                        let cp = node_path(path, &data.children[prev], prev);
                        abort_node(&data.children[prev], &mut rt.children[prev], ctx.trace, &cp);
                    }
                    rt.counter = i;
                    return Ok(s);
                }
            }
            rt.counter = data.children.len().saturating_sub(1);
            Ok(Status::Failure)
        }
        NodeKind::Parallel {
            succ_req,
            fail_req,
            repeat,
        } => {
            for i in 0..data.children.len() {
                let st = rt.children[i].status;
                if st == Status::Running || st == Status::Fresh || *repeat {
                    exec_child(data, rt, ctx, scope, path, i)?;
                }
            }
            let succ = rt
                .children
                .iter()
                .filter(|c| c.status == Status::Success)
                .count() as u32;
            let fail = rt
                .children
                .iter()
                .filter(|c| c.status == Status::Failure)
                .count() as u32;
            if succ >= *succ_req {
                abort_running(data, rt, ctx.trace, path);
                return Ok(Status::Success);
            }
            if fail >= *fail_req {
                abort_running(data, rt, ctx.trace, path);
                return Ok(Status::Failure);
            }
            Ok(Status::Running)
        }
        NodeKind::ProbabilitySelector {
            weights,
            abort_on_failure,
        } => loop {
            let Some(cur) = rt.prob_current else {
                return Ok(Status::Failure);
            };
            let s = exec_child(data, rt, ctx, scope, path, cur)?;
            match s {
                Status::Failure => {
                    if *abort_on_failure {
                        return Ok(Status::Failure);
                    }
                    rt.prob_failed[cur] = true;
                    rt.prob_current = pick_weighted(&mut ctx.rng, weights, &rt.prob_failed);
                    if rt.prob_current.is_none() {
                        return Ok(Status::Failure);
                    }
                }
                other => return Ok(other),
            }
        },
        NodeKind::RandomSelector => {
            let order = rt.rand_order.clone();
            let mut pos = rt.counter;
            while pos < order.len() {
                let i = order[pos];
                let s = exec_child(data, rt, ctx, scope, path, i)?;
                if s != Status::Failure {
                    rt.counter = pos;
                    return Ok(s);
                }
                pos += 1;
            }
            Ok(Status::Failure)
        }
        NodeKind::RandomSequence => {
            let order = rt.rand_order.clone();
            let mut pos = rt.counter;
            while pos < order.len() {
                let i = order[pos];
                let s = exec_child(data, rt, ctx, scope, path, i)?;
                if s != Status::Success {
                    rt.counter = pos;
                    return Ok(s);
                }
                pos += 1;
            }
            Ok(Status::Success)
        }
        NodeKind::Invert => {
            let s = exec_child(data, rt, ctx, scope, path, 0)?;
            Ok(match s {
                Status::Success => Status::Failure,
                Status::Failure => Status::Success,
                other => other,
            })
        }
        NodeKind::AlwaysSucceed => {
            let s = exec_child(data, rt, ctx, scope, path, 0)?;
            Ok(if s == Status::Running {
                s
            } else {
                Status::Success
            })
        }
        NodeKind::AlwaysFail => {
            let s = exec_child(data, rt, ctx, scope, path, 0)?;
            Ok(if s == Status::Running {
                s
            } else {
                Status::Failure
            })
        }
        NodeKind::Repeat {
            times,
            abort_on_failure,
        } => {
            let s = exec_child(data, rt, ctx, scope, path, 0)?;
            if s == Status::Running {
                return Ok(Status::Running);
            }
            if s == Status::Failure && *abort_on_failure {
                return Ok(Status::Failure);
            }
            match times {
                None => Ok(Status::Running),
                Some(limit) => {
                    if rt.counter >= *limit as usize {
                        Ok(Status::Success)
                    } else {
                        rt.counter += 1;
                        Ok(Status::Running)
                    }
                }
            }
        }
        NodeKind::RepeatUntilSuccess => {
            let s = exec_child(data, rt, ctx, scope, path, 0)?;
            Ok(match s {
                Status::Success => Status::Success,
                Status::Running => Status::Running,
                _ => Status::Running,
            })
        }
        NodeKind::RepeatUntilFailure => {
            let s = exec_child(data, rt, ctx, scope, path, 0)?;
            Ok(match s {
                Status::Failure => Status::Failure,
                Status::Running => Status::Running,
                _ => Status::Running,
            })
        }
        NodeKind::Cooldown {
            var,
            duration_ticks,
            trigger_on_failure,
        } => {
            if let Some(v) = ctx.bb.get_var(scope, var) {
                match v {
                    Value::Int(expiry) => {
                        if (ctx.tick as i64) < expiry {
                            return Ok(Status::Failure);
                        }
                    }
                    _ => {
                        return Err(Error::TypeMismatch {
                            var: var.clone(),
                            expected: crate::value::TypeTag::Int,
                            found: v.tag(),
                        });
                    }
                }
            }
            let s = exec_child(data, rt, ctx, scope, path, 0)?;
            if s == Status::Success || (*trigger_on_failure && s == Status::Failure) {
                let expiry = ctx.tick as i64 + *duration_ticks as i64;
                ctx.bb.set_var(scope, var, Value::Int(expiry))?;
                ctx.trace.push(format!(
                    "bb set {scope}/{var} = {}",
                    Value::Int(expiry).to_literal()
                ));
            }
            Ok(s)
        }
        NodeKind::Delay { ticks } => {
            if rt.elapsed < *ticks as u64 {
                return Ok(Status::Running);
            }
            exec_child(data, rt, ctx, scope, path, 0)
        }
        NodeKind::TimeLimit { ticks } => {
            let s = exec_child(data, rt, ctx, scope, path, 0)?;
            if s == Status::Running && rt.elapsed >= *ticks as u64 {
                let cp = node_path(path, &data.children[0], 0);
                abort_node(&data.children[0], &mut rt.children[0], ctx.trace, &cp);
                return Ok(Status::Failure);
            }
            Ok(s)
        }
        NodeKind::RunLimit { limit, policy } => {
            if rt.counter >= *limit as usize {
                return Ok(Status::Failure);
            }
            let s = exec_child(data, rt, ctx, scope, path, 0)?;
            if s == Status::Success || s == Status::Failure {
                let counted = match policy {
                    CountPolicy::All => true,
                    CountPolicy::Success => s == Status::Success,
                    CountPolicy::Failure => s == Status::Failure,
                };
                if counted {
                    rt.counter += 1;
                }
            }
            Ok(s)
        }
        NodeKind::ForEach { save_var, .. } => {
            if rt.foreach_idx >= rt.foreach_snapshot.len() {
                return Ok(Status::Success);
            }
            let item = rt.foreach_snapshot[rt.foreach_idx].clone();
            ctx.bb.set_var(scope, save_var, item)?;
            let s = exec_child(data, rt, ctx, scope, path, 0)?;
            match s {
                Status::Success => {
                    rt.foreach_idx += 1;
                    if rt.foreach_idx >= rt.foreach_snapshot.len() {
                        Ok(Status::Success)
                    } else {
                        Ok(Status::Running)
                    }
                }
                other => Ok(other),
            }
        }
        NodeKind::NewScope { .. } => {
            let child_scope = rt.child_scope.expect("new_scope scope built at init");
            exec_child(data, rt, ctx, child_scope, path, 0)
        }
        NodeKind::Subtree { .. } => {
            let sub = rt.subtree.as_mut().expect("subtree instance built at init");
            sub.tick(ctx.bb, ctx.host, ctx.trace, ctx.trees, ctx.plans)
        }
        NodeKind::Action { name } => {
            ctx.trace.push(format!("bt action {name}"));
            ctx.host.action(name, ctx.bb, scope, ctx.trace)
        }
        NodeKind::Condition { expr } => {
            let bb = &*ctx.bb;
            let ok = expr.eval(&|name| bb.get_var(scope, name));
            Ok(if ok { Status::Success } else { Status::Failure })
        }
        NodeKind::Wait { ticks } => {
            if rt.elapsed >= *ticks as u64 {
                Ok(Status::Success)
            } else {
                Ok(Status::Running)
            }
        }
        NodeKind::SetVar { var, op, value } => {
            let result = match op {
                SetOp::Assign => value.clone(),
                _ => {
                    let Some(cur) = ctx.bb.get_var(scope, var) else {
                        return Ok(Status::Failure);
                    };
                    match arith(&cur, *op, value) {
                        Some(v) => v,
                        None => return Ok(Status::Failure),
                    }
                }
            };
            ctx.bb.set_var(scope, var, result)?;
            Ok(Status::Success)
        }
        NodeKind::CheckVar { var, op, value } => {
            let Some(cur) = ctx.bb.get_var(scope, var) else {
                return Ok(Status::Failure);
            };
            Ok(if compare(*op, &cur, value) {
                Status::Success
            } else {
                Status::Failure
            })
        }
        NodeKind::CheckTrigger { var } => match ctx.bb.get_var(scope, var) {
            Some(Value::Bool(true)) => {
                ctx.bb.set_var(scope, var, Value::Bool(false))?;
                Ok(Status::Success)
            }
            _ => Ok(Status::Failure),
        },
    }
}

fn abort_running(data: &Node, rt: &mut NodeRt, trace: &mut Trace, path: &str) {
    for (i, c) in data.children.iter().enumerate() {
        if rt.children[i].status == Status::Running {
            let cp = node_path(path, c, i);
            abort_node(c, &mut rt.children[i], trace, &cp);
        }
    }
}

fn arith(cur: &Value, op: SetOp, rhs: &Value) -> Option<Value> {
    match (cur, rhs) {
        (Value::Int(a), Value::Int(b)) => {
            let v = match op {
                SetOp::Add => a.checked_add(*b)?,
                SetOp::Sub => a.checked_sub(*b)?,
                SetOp::Mul => a.checked_mul(*b)?,
                SetOp::Div => {
                    if *b == 0 {
                        return None;
                    }
                    a.checked_div(*b)?
                }
                SetOp::Assign => *b,
            };
            Some(Value::Int(v))
        }
        _ => {
            let a = cur.as_f64()?;
            let b = rhs.as_f64()?;
            let v = match op {
                SetOp::Add => a + b,
                SetOp::Sub => a - b,
                SetOp::Mul => a * b,
                SetOp::Div => {
                    if b == 0.0 {
                        return None;
                    }
                    a / b
                }
                SetOp::Assign => b,
            };
            if !v.is_finite() {
                return None;
            }
            Some(Value::Float(v))
        }
    }
}
