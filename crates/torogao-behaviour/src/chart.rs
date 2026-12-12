//! Harel statecharts (DESIGN.md §4): the godot-statecharts model —
//! compound / parallel / history states, data guards, integer-tick
//! delayed transitions, and run-to-completion event processing
//! with transactional transitions and the studied 100-execution
//! loop bound.

use crate::blackboard::Blackboard;
use crate::error::{Error, LoadError};
use crate::expr::Expr;
use crate::runtime::limits;
use crate::runtime::{Host, Trace};
use crate::value::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartKind {
    Atomic,
    Compound,
    Parallel,
    History { deep: bool },
}

/// A state declaration (nested form, as authored).
#[derive(Clone, Debug, PartialEq)]
pub struct ChartState {
    pub name: String,
    pub kind: ChartKind,
    pub initial: Option<String>,
    /// For a history state: the sibling entered when no history
    /// has been recorded.
    pub history_default: Option<String>,
    pub on_enter: Option<String>,
    pub on_exit: Option<String>,
    pub on_step: Option<String>,
    pub children: Vec<ChartState>,
}

/// A transition declaration, names unresolved.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartTransitionDef {
    pub from: String,
    pub to: String,
    /// `None` = automatic transition (fires on state/property
    /// changes during run-to-completion).
    pub event: Option<String>,
    pub guard: Option<Expr>,
    pub delay_ticks: u32,
}

#[derive(Clone, Debug)]
pub struct ChartNodeDef {
    pub path: String,
    pub kind: ChartKind,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub initial: Option<usize>,
    pub history_default: Option<usize>,
    pub on_enter: Option<String>,
    pub on_exit: Option<String>,
    pub on_step: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ChartTransition {
    pub from: usize,
    pub to: usize,
    pub event: Option<String>,
    pub guard: Option<Expr>,
    pub delay_ticks: u32,
}

/// A statechart definition: `statechart/1`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartDef {
    pub name: String,
    pub root: ChartState,
    pub transitions: Vec<ChartTransitionDef>,
}

/// A compiled (flattened, name-resolved, validated) statechart.
#[derive(Clone, Debug)]
pub struct Chart {
    pub name: String,
    pub nodes: Vec<ChartNodeDef>,
    pub transitions: Vec<ChartTransition>,
    pub root: usize,
}

impl ChartDef {
    pub fn compile(&self) -> Result<Chart, LoadError> {
        let mut nodes: Vec<ChartNodeDef> = Vec::new();
        let mut index: BTreeMap<String, usize> = BTreeMap::new();
        fn flatten(
            state: &ChartState,
            parent_path: &str,
            parent: Option<usize>,
            nodes: &mut Vec<ChartNodeDef>,
            index: &mut BTreeMap<String, usize>,
        ) -> Result<usize, LoadError> {
            let path = if parent_path.is_empty() {
                state.name.clone()
            } else {
                format!("{parent_path}/{}", state.name)
            };
            if index.contains_key(&path) {
                return Err(LoadError::DuplicateState { name: path });
            }
            let id = nodes.len();
            index.insert(path.clone(), id);
            nodes.push(ChartNodeDef {
                path,
                kind: state.kind,
                parent,
                children: Vec::new(),
                initial: None,
                history_default: None,
                on_enter: state.on_enter.clone(),
                on_exit: state.on_exit.clone(),
                on_step: state.on_step.clone(),
            });
            let mut child_ids = Vec::new();
            for c in &state.children {
                child_ids.push(flatten(c, &nodes[id].path.clone(), Some(id), nodes, index)?);
            }
            nodes[id].children = child_ids;
            // Validate shape.
            match state.kind {
                ChartKind::Atomic | ChartKind::History { .. } => {
                    if !state.children.is_empty() {
                        return Err(LoadError::BadParameter {
                            line: 0,
                            message: format!(
                                "state `{}` is a leaf kind but has children",
                                nodes[id].path
                            ),
                        });
                    }
                }
                ChartKind::Compound => {
                    if state.children.is_empty() {
                        return Err(LoadError::BadParameter {
                            line: 0,
                            message: format!("compound state `{}` has no children", nodes[id].path),
                        });
                    }
                    let initial_name =
                        state
                            .initial
                            .clone()
                            .ok_or_else(|| LoadError::BadParameter {
                                line: 0,
                                message: format!(
                                    "compound state `{}` declares no initial state",
                                    nodes[id].path
                                ),
                            })?;
                    let want = format!("{}/{}", nodes[id].path, initial_name);
                    let initial_id = index
                        .get(&want)
                        .copied()
                        .ok_or_else(|| LoadError::UnknownState { name: want.clone() })?;
                    if !nodes[id].children.contains(&initial_id) {
                        return Err(LoadError::UnknownState { name: want });
                    }
                    nodes[id].initial = Some(initial_id);
                }
                ChartKind::Parallel => {
                    if state.children.is_empty() {
                        return Err(LoadError::BadParameter {
                            line: 0,
                            message: format!("parallel state `{}` has no regions", nodes[id].path),
                        });
                    }
                }
            }
            if let ChartKind::History { .. } = state.kind {
                let default_name =
                    state
                        .history_default
                        .clone()
                        .ok_or_else(|| LoadError::BadParameter {
                            line: 0,
                            message: format!(
                                "history state `{}` declares no default",
                                nodes[id].path
                            ),
                        })?;
                let parent_path_str = parent_path.to_string();
                let want = if parent_path_str.is_empty() {
                    default_name.clone()
                } else {
                    format!("{parent_path_str}/{default_name}")
                };
                let default_id = index
                    .get(&want)
                    .copied()
                    .ok_or_else(|| LoadError::UnknownState { name: want.clone() })?;
                if nodes[default_id].parent != parent {
                    return Err(LoadError::UnknownState { name: want });
                }
                if matches!(nodes[default_id].kind, ChartKind::History { .. }) {
                    return Err(LoadError::BadParameter {
                        line: 0,
                        message: format!("history default `{want}` is itself a history state"),
                    });
                }
                nodes[id].history_default = Some(default_id);
            }
            Ok(id)
        }
        let root = flatten(&self.root, "", None, &mut nodes, &mut index)?;
        if !matches!(self.root.kind, ChartKind::Compound | ChartKind::Parallel) {
            return Err(LoadError::BadParameter {
                line: 0,
                message: "a statechart root must be compound or parallel".to_string(),
            });
        }
        if nodes.len() > limits::MAX_STATES {
            return Err(LoadError::TooManyStates {
                states: nodes.len(),
            });
        }
        // At most one history child per compound.
        for n in &nodes {
            let histories = n
                .children
                .iter()
                .filter(|c| matches!(nodes[**c].kind, ChartKind::History { .. }))
                .count();
            if histories > 1 {
                return Err(LoadError::BadParameter {
                    line: 0,
                    message: format!("state `{}` has more than one history child", n.path),
                });
            }
        }
        let mut transitions = Vec::new();
        for t in &self.transitions {
            let from = *index.get(&t.from).ok_or_else(|| LoadError::UnknownState {
                name: t.from.clone(),
            })?;
            let to = *index
                .get(&t.to)
                .ok_or_else(|| LoadError::UnknownState { name: t.to.clone() })?;
            transitions.push(ChartTransition {
                from,
                to,
                event: t.event.clone(),
                guard: t.guard.clone(),
                delay_ticks: t.delay_ticks,
            });
        }
        Ok(Chart {
            name: self.name.clone(),
            nodes,
            transitions,
            root,
        })
    }
}

struct PendingDelay {
    transition: usize,
    source: usize,
    matures: u64,
}

enum Trigger {
    Event(String),
    Auto,
}

/// A running statechart instance.
pub struct ChartRt {
    def: Chart,
    active: BTreeSet<usize>,
    /// Per compound: the active descendants recorded on exit
    /// (one entry for shallow history, the whole sub-configuration
    /// for deep history).
    history: BTreeMap<usize, Vec<usize>>,
    queue: VecDeque<String>,
    pending: Vec<PendingDelay>,
    tick: u64,
    scope: usize,
    invalid: bool,
    started: bool,
    state_change_pending: bool,
    property_change_pending: bool,
}

impl ChartRt {
    pub fn new(def: Chart, scope: usize) -> ChartRt {
        ChartRt {
            def,
            active: BTreeSet::new(),
            history: BTreeMap::new(),
            queue: VecDeque::new(),
            pending: Vec::new(),
            tick: 0,
            scope,
            invalid: false,
            started: false,
            state_change_pending: false,
            property_change_pending: false,
        }
    }

    pub fn is_invalid(&self) -> bool {
        self.invalid
    }

    pub fn active_paths(&self) -> Vec<String> {
        self.active
            .iter()
            .map(|i| self.def.nodes[*i].path.clone())
            .collect()
    }

    pub fn is_active(&self, path: &str) -> bool {
        self.def
            .nodes
            .iter()
            .position(|n| n.path == path)
            .map(|i| self.active.contains(&i))
            .unwrap_or(false)
    }

    fn ancestors(&self, mut idx: usize) -> Vec<usize> {
        let mut out = vec![idx];
        while let Some(p) = self.def.nodes[idx].parent {
            out.push(p);
            idx = p;
        }
        out
    }

    fn guard_ok(&self, guard: &Option<Expr>, bb: &Blackboard) -> bool {
        match guard {
            None => true,
            Some(expr) => expr.eval(&|name| bb.get_var(self.scope, name)),
        }
    }

    /// Enter the chart (root state and its initial configuration).
    pub fn start(
        &mut self,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        if self.invalid {
            return Err(Error::Invalid);
        }
        if self.started {
            return Ok(());
        }
        self.started = true;
        let root = self.def.root;
        self.enter_node(root, bb, host, trace)
    }

    /// Enter a state and complete its configuration (initial /
    /// history / all regions). History states are never active
    /// themselves: entering one restores or defaults.
    fn enter_node(
        &mut self,
        idx: usize,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        match self.def.nodes[idx].kind {
            ChartKind::History { .. } => {
                let parent = self.def.nodes[idx]
                    .parent
                    .expect("history state has a parent");
                match self.history.get(&parent).cloned() {
                    Some(saved) => {
                        for node in saved {
                            self.enter_single(node, bb, host, trace)?;
                        }
                        // Complete configurations for compound
                        // entries whose descendants were not part
                        // of a shallow save.
                        let saved_set: BTreeSet<usize> = self
                            .history
                            .get(&parent)
                            .cloned()
                            .unwrap_or_default()
                            .into_iter()
                            .collect();
                        for node in saved_set.iter().copied().collect::<Vec<_>>() {
                            self.complete_entry(node, &saved_set, bb, host, trace)?;
                        }
                        Ok(())
                    }
                    None => {
                        let default = self.def.nodes[idx]
                            .history_default
                            .expect("validated history default");
                        self.enter_node(default, bb, host, trace)
                    }
                }
            }
            _ => {
                self.enter_single(idx, bb, host, trace)?;
                self.complete_entry(idx, &BTreeSet::new(), bb, host, trace)
            }
        }
    }

    fn enter_single(
        &mut self,
        idx: usize,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        if self.active.contains(&idx) {
            return Ok(());
        }
        self.active.insert(idx);
        self.state_change_pending = true;
        let node = &self.def.nodes[idx];
        trace.push(format!("chart enter {}", node.path));
        if let Some(action) = &node.on_enter {
            let action = action.clone();
            host.action(&action, bb, self.scope, trace)?;
        }
        Ok(())
    }

    /// After entering a compound/parallel node, enter its initial
    /// configuration — skipping descendants already in `already`
    /// (used by history restores).
    fn complete_entry(
        &mut self,
        idx: usize,
        already: &BTreeSet<usize>,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        match self.def.nodes[idx].kind {
            ChartKind::Compound => {
                // A compound with an already-active child is
                // complete (this is what makes deep-history
                // restores exact: the restored child stands, the
                // initial is not entered alongside it).
                if self.def.nodes[idx]
                    .children
                    .iter()
                    .any(|c| self.active.contains(c))
                {
                    return Ok(());
                }
                let initial = self.def.nodes[idx].initial.expect("validated initial");
                if already.contains(&initial) {
                    return Ok(());
                }
                self.enter_node(initial, bb, host, trace)
            }
            ChartKind::Parallel => {
                let children = self.def.nodes[idx].children.clone();
                for c in children {
                    if !self.active.contains(&c) {
                        self.enter_node(c, bb, host, trace)?;
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Exit a state and its active descendants, deepest first,
    /// recording history for compounds with a history child.
    fn exit_node(
        &mut self,
        idx: usize,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        if !self.active.contains(&idx) {
            return Ok(());
        }
        // Record history before tearing down.
        let history_child = self.def.nodes[idx]
            .children
            .iter()
            .copied()
            .find(|c| matches!(self.def.nodes[*c].kind, ChartKind::History { .. }));
        if let Some(h) = history_child {
            let deep = matches!(self.def.nodes[h].kind, ChartKind::History { deep: true });
            let mut saved: Vec<usize> = self
                .active
                .iter()
                .copied()
                .filter(|a| *a != idx && self.ancestors(*a).contains(&idx))
                .collect();
            if !deep {
                // Shallow: only the direct active child.
                saved.retain(|a| self.def.nodes[*a].parent == Some(idx));
            }
            saved.sort_by(|a, b| self.def.nodes[*a].path.cmp(&self.def.nodes[*b].path));
            if !saved.is_empty() {
                self.history.insert(idx, saved);
            }
        }
        let children = self.def.nodes[idx].children.clone();
        for c in children {
            if self.active.contains(&c) {
                self.exit_node(c, bb, host, trace)?;
            }
        }
        let node = &self.def.nodes[idx];
        if let Some(action) = &node.on_exit {
            let action = action.clone();
            host.action(&action, bb, self.scope, trace)?;
        }
        trace.push(format!("chart exit {}", node.path));
        self.active.remove(&idx);
        self.state_change_pending = true;
        Ok(())
    }

    /// Execute one transition: exit the affected region, enter the
    /// target path, complete the target configuration.
    fn execute_transition(
        &mut self,
        t: usize,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        let trans = &self.def.transitions[t];
        let (from, to) = (trans.from, trans.to);
        trace.push(format!(
            "chart transition {} -> {}",
            self.def.nodes[from].path, self.def.nodes[to].path
        ));
        // Domain: lowest compound/parallel ancestor-or-self of
        // both source and target.
        let from_anc: BTreeSet<usize> = self.ancestors(from).into_iter().collect();
        let mut domain = self.def.root;
        for a in self.ancestors(to) {
            if from_anc.contains(&a)
                && matches!(
                    self.def.nodes[a].kind,
                    ChartKind::Compound | ChartKind::Parallel
                )
            {
                domain = a;
                break;
            }
        }
        // Region root: the node under the domain on the source side
        // (or the domain itself when the source is the domain).
        let region = if from == domain {
            domain
        } else {
            let mut cur = from;
            while self.def.nodes[cur].parent != Some(domain) {
                cur = self.def.nodes[cur].parent.expect("domain is an ancestor");
            }
            cur
        };
        // Exit set: active nodes in the region's subtree that are
        // not the target or its ancestors.
        let to_anc: BTreeSet<usize> = self.ancestors(to).into_iter().collect();
        let exit_set: Vec<usize> = self
            .active
            .iter()
            .copied()
            .filter(|a| {
                *a != domain
                    && (self.ancestors(*a).contains(&region) || *a == region)
                    && !to_anc.contains(a)
                    && *a != to
            })
            .collect();
        // Exit only the topmost members; exit_node recurses.
        let exit_set_ref: BTreeSet<usize> = exit_set.iter().copied().collect();
        let mut topmost: Vec<usize> = exit_set
            .iter()
            .copied()
            .filter(|a| match self.def.nodes[*a].parent {
                Some(p) => !exit_set_ref.contains(&p),
                None => true,
            })
            .collect();
        topmost.sort_by(|a, b| self.def.nodes[*b].path.cmp(&self.def.nodes[*a].path));
        for node in topmost {
            self.exit_node(node, bb, host, trace)?;
        }
        // Enter the target path below the domain.
        let mut path: Vec<usize> = self.ancestors(to);
        path.reverse();
        let domain_pos = path
            .iter()
            .position(|a| *a == domain)
            .expect("domain on target path");
        let enter_path: Vec<usize> = path[domain_pos + 1..].to_vec();
        for node in &enter_path {
            if matches!(self.def.nodes[*node].kind, ChartKind::History { .. }) {
                self.enter_node(*node, bb, host, trace)?;
                return Ok(());
            }
            self.enter_single(*node, bb, host, trace)?;
        }
        // Complete the target's own configuration (initial chain
        // or parallel regions) — also when the target is the
        // domain itself and the enter path was empty.
        if !matches!(self.def.nodes[to].kind, ChartKind::History { .. }) {
            self.complete_entry(to, &BTreeSet::new(), bb, host, trace)?;
        }
        Ok(())
    }

    /// Offer a trigger to the configuration, innermost first.
    /// Returns true when a transition executed (or a delayed one
    /// was scheduled).
    fn process_trigger(
        &mut self,
        trigger: &Trigger,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
        exec_count: &mut usize,
    ) -> Result<bool, Error> {
        let mut atomics: Vec<usize> = self
            .active
            .iter()
            .copied()
            .filter(|a| matches!(self.def.nodes[*a].kind, ChartKind::Atomic))
            .collect();
        atomics.sort_by(|a, b| self.def.nodes[*a].path.cmp(&self.def.nodes[*b].path));
        for atomic in atomics {
            // The atomic may have been exited by an earlier
            // transition in this same scan.
            if !self.active.contains(&atomic) {
                continue;
            }
            for source in self.ancestors(atomic) {
                for (ti, trans) in self.def.transitions.iter().enumerate() {
                    if trans.from != source {
                        continue;
                    }
                    let matches_trigger = match trigger {
                        Trigger::Event(name) => trans.event.as_deref() == Some(name.as_str()),
                        Trigger::Auto => trans.event.is_none(),
                    };
                    if !matches_trigger {
                        continue;
                    }
                    if !self.guard_ok(&trans.guard, bb) {
                        continue;
                    }
                    if trans.delay_ticks > 0 {
                        self.pending.push(PendingDelay {
                            transition: ti,
                            source,
                            matures: self.tick + trans.delay_ticks as u64,
                        });
                        return Ok(true);
                    }
                    *exec_count += 1;
                    if *exec_count > limits::MAX_TRANSITION_EXECUTIONS {
                        self.invalid = true;
                        return Err(Error::TransitionLoop {
                            limit: limits::MAX_TRANSITION_EXECUTIONS,
                        });
                    }
                    self.execute_transition(ti, bb, host, trace)?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// The run-to-completion loop (studied order: state-change
    /// automatic transitions, property-change automatic
    /// transitions, then queued events, until quiescent).
    fn run_rtc(
        &mut self,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        if self.invalid {
            return Err(Error::Invalid);
        }
        let mut exec_count = 0usize;
        loop {
            if self.state_change_pending {
                self.state_change_pending = false;
                if self.process_trigger(&Trigger::Auto, bb, host, trace, &mut exec_count)? {
                    continue;
                }
            }
            if self.property_change_pending {
                self.property_change_pending = false;
                if self.process_trigger(&Trigger::Auto, bb, host, trace, &mut exec_count)? {
                    continue;
                }
            }
            if let Some(event) = self.queue.pop_front() {
                trace.push(format!("chart event {event}"));
                self.process_trigger(&Trigger::Event(event), bb, host, trace, &mut exec_count)?;
                continue;
            }
            if !self.state_change_pending && !self.property_change_pending {
                break;
            }
        }
        Ok(())
    }

    /// Queue an event and run to completion.
    pub fn send_event(
        &mut self,
        event: &str,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        if self.invalid {
            return Err(Error::Invalid);
        }
        if self.queue.len() >= limits::MAX_EVENT_QUEUE {
            return Err(Error::EventQueueFull {
                limit: limits::MAX_EVENT_QUEUE,
            });
        }
        self.queue.push_back(event.to_string());
        self.run_rtc(bb, host, trace)
    }

    /// Set a guard-visible property (a blackboard variable in the
    /// chart's scope) and run any automatic transitions it enables.
    pub fn set_property(
        &mut self,
        name: &str,
        value: Value,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        if self.invalid {
            return Err(Error::Invalid);
        }
        bb.set_var(self.scope, name, value)?;
        self.property_change_pending = true;
        self.run_rtc(bb, host, trace)
    }

    /// One fixed step: fire matured delayed transitions, run to
    /// completion, then call step hooks on active atomic states in
    /// path order.
    pub fn step(
        &mut self,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        if self.invalid {
            return Err(Error::Invalid);
        }
        self.tick += 1;
        let mut exec_count = 0usize;
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i].matures <= self.tick {
                let p = self.pending.remove(i);
                if self.active.contains(&p.source) {
                    exec_count += 1;
                    if exec_count > limits::MAX_TRANSITION_EXECUTIONS {
                        self.invalid = true;
                        return Err(Error::TransitionLoop {
                            limit: limits::MAX_TRANSITION_EXECUTIONS,
                        });
                    }
                    self.execute_transition(p.transition, bb, host, trace)?;
                }
                // A matured delay whose source is no longer active
                // is dropped (studied behaviour).
            } else {
                i += 1;
            }
        }
        self.run_rtc(bb, host, trace)?;
        let mut atomics: Vec<usize> = self
            .active
            .iter()
            .copied()
            .filter(|a| matches!(self.def.nodes[*a].kind, ChartKind::Atomic))
            .collect();
        atomics.sort_by(|a, b| self.def.nodes[*a].path.cmp(&self.def.nodes[*b].path));
        for a in atomics {
            if let Some(action) = &self.def.nodes[a].on_step {
                let action = action.clone();
                host.action(&action, bb, self.scope, trace)?;
            }
        }
        Ok(())
    }

    /// Serialise the chart state (`chart-state/1`): the active
    /// configuration plus recorded history. Pending delayed
    /// transitions are runtime transients and are not persisted.
    pub fn save_state(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("chart-state {}\n", self.def.name));
        let mut actives: Vec<&str> = self
            .active
            .iter()
            .map(|i| self.def.nodes[*i].path.as_str())
            .collect();
        actives.sort();
        for p in actives {
            out.push_str(&format!("active {p}\n"));
        }
        let mut compounds: Vec<usize> = self.history.keys().copied().collect();
        compounds.sort_by(|a, b| self.def.nodes[*a].path.cmp(&self.def.nodes[*b].path));
        for c in compounds {
            let saved: Vec<&str> = self.history[&c]
                .iter()
                .map(|i| self.def.nodes[*i].path.as_str())
                .collect();
            out.push_str(&format!(
                "history {} : {}\n",
                self.def.nodes[c].path,
                saved.join(",")
            ));
        }
        out
    }

    /// Restore a saved state without running hooks (configuration
    /// only). Byte-stable: save ∘ restore ∘ save = save.
    pub fn restore_state(&mut self, text: &str) -> Result<(), LoadError> {
        let mut lines = text.lines();
        let header = lines.next().unwrap_or("");
        if header != format!("chart-state {}", self.def.name) {
            return Err(LoadError::Syntax {
                line: 1,
                message: format!("chart-state header `{header}` does not name this chart"),
            });
        }
        let index: BTreeMap<&str, usize> = self
            .def
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.path.as_str(), i))
            .collect();
        self.active.clear();
        self.history.clear();
        self.pending.clear();
        for (n, line) in lines.enumerate() {
            if let Some(p) = line.strip_prefix("active ") {
                let id = index
                    .get(p)
                    .copied()
                    .ok_or_else(|| LoadError::UnknownState {
                        name: p.to_string(),
                    })?;
                self.active.insert(id);
            } else if let Some(rest) = line.strip_prefix("history ") {
                let (compound, saved) =
                    rest.split_once(" : ").ok_or_else(|| LoadError::Syntax {
                        line: n + 2,
                        message: format!("malformed history line `{line}`"),
                    })?;
                let cid = index
                    .get(compound)
                    .copied()
                    .ok_or_else(|| LoadError::UnknownState {
                        name: compound.to_string(),
                    })?;
                let mut ids = Vec::new();
                for p in saved.split(',') {
                    ids.push(
                        index
                            .get(p)
                            .copied()
                            .ok_or_else(|| LoadError::UnknownState {
                                name: p.to_string(),
                            })?,
                    );
                }
                self.history.insert(cid, ids);
            } else {
                return Err(LoadError::Syntax {
                    line: n + 2,
                    message: format!("malformed chart-state line `{line}`"),
                });
            }
        }
        self.started = !self.active.is_empty();
        Ok(())
    }
}
