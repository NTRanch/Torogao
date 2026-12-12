//! Hierarchical state machines (DESIGN.md §3): the LimboAI model
//! — states with enter/update/exit hooks, event handlers that may
//! consume an event, and a transition table keyed by
//! (from-state, event), with ANYSTATE transitions as fallback.
//! Events are offered from the active leaf upward to the root.

use crate::blackboard::{Blackboard, PlanSet};
use crate::bt::{BtInstance, Status, TreeSet};
use crate::error::{Error, LoadError};
use crate::expr::Expr;
use crate::runtime::limits;
use crate::runtime::{Host, Trace};
use crate::value::Value;
use std::collections::VecDeque;

/// The built-in event that exits the root machine when dispatched
/// to it (studied `EVENT_FINISHED`).
pub const EVENT_FINISHED: &str = "finished";

/// A state declaration (nested form, as authored).
#[derive(Clone, Debug, PartialEq)]
pub struct HsmState {
    pub name: String,
    pub plan: Option<String>,
    pub on_enter: Option<String>,
    pub on_update: Option<String>,
    pub on_exit: Option<String>,
    /// (event, handler action name) pairs.
    pub handlers: Vec<(String, String)>,
    pub initial: Option<String>,
    /// Hosted behaviour tree (the BTState bridge).
    pub tree: Option<String>,
    pub success_event: Option<String>,
    pub failure_event: Option<String>,
    pub children: Vec<HsmState>,
}

/// A transition declaration, names unresolved.
#[derive(Clone, Debug, PartialEq)]
pub struct HsmTransitionDef {
    /// `None` = ANYSTATE.
    pub from: Option<String>,
    pub to: String,
    pub event: String,
    pub guard: Option<Expr>,
}

/// An HSM definition: `hsm/1`.
#[derive(Clone, Debug, PartialEq)]
pub struct HsmDef {
    pub name: String,
    pub plan: Option<String>,
    pub root: HsmState,
    pub transitions: Vec<HsmTransitionDef>,
}

#[derive(Clone, Debug)]
pub struct HsmStateDef {
    pub path: String,
    pub plan: Option<String>,
    pub on_enter: Option<String>,
    pub on_update: Option<String>,
    pub on_exit: Option<String>,
    pub handlers: Vec<(String, String)>,
    pub children: Vec<usize>,
    pub parent: Option<usize>,
    pub initial: Option<usize>,
    pub tree: Option<String>,
    pub success_event: String,
    pub failure_event: String,
}

#[derive(Clone, Debug)]
pub struct HsmTransition {
    pub from: Option<usize>,
    pub to: usize,
    pub event: String,
    pub guard: Option<Expr>,
}

/// A compiled (flattened, name-resolved, validated) HSM.
#[derive(Clone, Debug)]
pub struct Hsm {
    pub name: String,
    pub plan: Option<String>,
    pub states: Vec<HsmStateDef>,
    pub transitions: Vec<HsmTransition>,
    pub root: usize,
}

impl HsmDef {
    pub fn compile(&self) -> Result<Hsm, LoadError> {
        let mut states: Vec<HsmStateDef> = Vec::new();
        let mut index: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        fn flatten(
            state: &HsmState,
            parent_path: &str,
            parent: Option<usize>,
            states: &mut Vec<HsmStateDef>,
            index: &mut std::collections::BTreeMap<String, usize>,
        ) -> Result<usize, LoadError> {
            let path = if parent_path.is_empty() {
                state.name.clone()
            } else {
                format!("{parent_path}/{}", state.name)
            };
            if path.len() > limits::MAX_NAME_LEN * 4 {
                return Err(LoadError::NameTooLong { name: path });
            }
            if index.contains_key(&path) {
                return Err(LoadError::DuplicateState { name: path });
            }
            let id = states.len();
            index.insert(path.clone(), id);
            states.push(HsmStateDef {
                path,
                plan: state.plan.clone(),
                on_enter: state.on_enter.clone(),
                on_update: state.on_update.clone(),
                on_exit: state.on_exit.clone(),
                handlers: state.handlers.clone(),
                children: Vec::new(),
                parent,
                initial: None,
                tree: state.tree.clone(),
                success_event: state
                    .success_event
                    .clone()
                    .unwrap_or_else(|| "bt_success".to_string()),
                failure_event: state
                    .failure_event
                    .clone()
                    .unwrap_or_else(|| "bt_failure".to_string()),
            });
            let mut child_ids = Vec::new();
            for c in &state.children {
                child_ids.push(flatten(
                    c,
                    &states[id].path.clone(),
                    Some(id),
                    states,
                    index,
                )?);
            }
            states[id].children = child_ids;
            if let Some(initial_name) = &state.initial {
                let want = format!("{}/{}", states[id].path, initial_name);
                let initial_id = index
                    .get(&want)
                    .copied()
                    .ok_or_else(|| LoadError::UnknownState { name: want.clone() })?;
                if !states[id].children.contains(&initial_id) {
                    return Err(LoadError::UnknownState { name: want });
                }
                states[id].initial = Some(initial_id);
            } else if !state.children.is_empty() {
                // Default: first child is initial.
                states[id].initial = states[id].children.first().copied();
            }
            Ok(id)
        }
        let root = flatten(&self.root, "", None, &mut states, &mut index)?;
        if states.len() > limits::MAX_STATES {
            return Err(LoadError::TooManyStates {
                states: states.len(),
            });
        }
        let mut transitions = Vec::new();
        let mut seen: std::collections::BTreeSet<(Option<usize>, String)> =
            std::collections::BTreeSet::new();
        for t in &self.transitions {
            let from = match &t.from {
                None => None,
                Some(name) => Some(
                    *index
                        .get(name)
                        .ok_or_else(|| LoadError::UnknownState { name: name.clone() })?,
                ),
            };
            let to = *index
                .get(&t.to)
                .ok_or_else(|| LoadError::UnknownState { name: t.to.clone() })?;
            // The studied table is keyed by (from, event): at most
            // one transition per pair.
            if !seen.insert((from, t.event.clone())) {
                return Err(LoadError::BadParameter {
                    line: 0,
                    message: format!(
                        "duplicate transition for ({}, {})",
                        t.from.as_deref().unwrap_or("*"),
                        t.event
                    ),
                });
            }
            transitions.push(HsmTransition {
                from,
                to,
                event: t.event.clone(),
                guard: t.guard.clone(),
            });
        }
        Ok(Hsm {
            name: self.name.clone(),
            plan: self.plan.clone(),
            states,
            transitions,
            root,
        })
    }
}

/// A running HSM instance.
pub struct HsmRt {
    def: Hsm,
    scopes: Vec<usize>,
    bt: Vec<Option<BtInstance>>,
    bt_seeds: Vec<u64>,
    active: Vec<bool>,
    is_active: bool,
    queue: VecDeque<(String, Value)>,
    root_scope: usize,
}

impl HsmRt {
    pub fn new(
        def: Hsm,
        plans: &PlanSet,
        bb: &mut Blackboard,
        parent_scope: Option<usize>,
        seed: u64,
    ) -> Result<HsmRt, LoadError> {
        let root_scope = match &def.plan {
            Some(p) => bb.instantiate(plans, p, parent_scope)?,
            None => bb
                .new_scope(parent_scope)
                .map_err(|_| LoadError::PlanTooLarge { vars: 0 })?,
        };
        let mut scopes = Vec::with_capacity(def.states.len());
        // States are flattened in preorder: parents precede children.
        for st in &def.states {
            let parent = match st.parent {
                Some(p) => scopes[p],
                None => root_scope,
            };
            let scope = match &st.plan {
                Some(p) => bb.instantiate(plans, p, Some(parent))?,
                None => bb
                    .new_scope(Some(parent))
                    .map_err(|_| LoadError::PlanTooLarge { vars: 0 })?,
            };
            scopes.push(scope);
        }
        let n = def.states.len();
        let mut bt_seeds = Vec::with_capacity(n);
        let mut rng = crate::runtime::Rng::new(seed);
        for _ in 0..n {
            bt_seeds.push(rng.next_u64());
        }
        Ok(HsmRt {
            def,
            scopes,
            bt: (0..n).map(|_| None).collect(),
            bt_seeds,
            active: vec![false; n],
            is_active: false,
            queue: VecDeque::new(),
            root_scope,
        })
    }

    pub fn is_active(&self) -> bool {
        self.is_active
    }

    pub fn root_scope(&self) -> usize {
        self.root_scope
    }

    pub fn state_scope(&self, path: &str) -> Option<usize> {
        self.def
            .states
            .iter()
            .position(|s| s.path == path)
            .map(|i| self.scopes[i])
    }

    fn active_child(&self, idx: usize) -> Option<usize> {
        self.def.states[idx]
            .children
            .iter()
            .copied()
            .find(|c| self.active[*c])
    }

    /// The active path, root first, leaf last.
    pub fn active_path(&self) -> Vec<usize> {
        let mut out = Vec::new();
        if !self.is_active {
            return out;
        }
        let mut cur = self.def.root;
        out.push(cur);
        while let Some(next) = self.active_child(cur) {
            out.push(next);
            cur = next;
        }
        out
    }

    pub fn active_leaf_path(&self) -> Option<String> {
        self.active_path()
            .last()
            .map(|i| self.def.states[*i].path.clone())
    }

    /// Enter the machine: root state and its initial chain.
    pub fn activate(
        &mut self,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
        trees: &TreeSet,
        plans: &PlanSet,
    ) -> Result<(), Error> {
        if self.is_active {
            return Ok(());
        }
        self.is_active = true;
        let root = self.def.root;
        self.enter_chain(root, bb, host, trace, trees, plans)
    }

    fn enter_chain(
        &mut self,
        idx: usize,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
        trees: &TreeSet,
        plans: &PlanSet,
    ) -> Result<(), Error> {
        self.enter_single(idx, bb, host, trace, trees, plans)?;
        let mut cur = idx;
        while let Some(initial) = self.def.states[cur].initial {
            self.enter_single(initial, bb, host, trace, trees, plans)?;
            cur = initial;
        }
        Ok(())
    }

    fn enter_single(
        &mut self,
        idx: usize,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
        trees: &TreeSet,
        plans: &PlanSet,
    ) -> Result<(), Error> {
        self.active[idx] = true;
        let st = &self.def.states[idx];
        trace.push(format!("hsm enter {}", st.path));
        if let Some(action) = &st.on_enter {
            host.action(action, bb, self.scopes[idx], trace)?;
        }
        if let Some(tree_name) = &self.def.states[idx].tree {
            let tree = trees.get(tree_name).ok_or_else(|| Error::UnknownState {
                name: tree_name.clone(),
            })?;
            match &mut self.bt[idx] {
                Some(inst) => inst.abort(trace),
                None => {
                    let inst = BtInstance::new(
                        tree,
                        trees,
                        plans,
                        bb,
                        Some(self.scopes[idx]),
                        self.bt_seeds[idx],
                    )
                    .map_err(|_| Error::UnknownState {
                        name: tree_name.clone(),
                    })?;
                    self.bt[idx] = Some(inst);
                }
            }
        }
        Ok(())
    }

    fn exit_single(
        &mut self,
        idx: usize,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        if let Some(inst) = &mut self.bt[idx] {
            inst.abort(trace);
        }
        let st = &self.def.states[idx];
        if let Some(action) = &st.on_exit {
            host.action(action, bb, self.scopes[idx], trace)?;
        }
        trace.push(format!("hsm exit {}", st.path));
        self.active[idx] = false;
        Ok(())
    }

    /// Exit every active state, leaf first, and deactivate.
    pub fn deactivate(
        &mut self,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
    ) -> Result<(), Error> {
        let path = self.active_path();
        for idx in path.iter().rev() {
            self.exit_single(*idx, bb, host, trace)?;
        }
        self.is_active = false;
        Ok(())
    }

    /// One update tick: per-state update hooks along the active
    /// path (root to leaf), hosted trees ticked, then queued
    /// events processed.
    pub fn tick(
        &mut self,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
        trees: &TreeSet,
        plans: &PlanSet,
    ) -> Result<(), Error> {
        if !self.is_active {
            return Err(Error::NotActive);
        }
        let path = self.active_path();
        for idx in path {
            if let Some(action) = &self.def.states[idx].on_update {
                let action = action.clone();
                host.action(&action, bb, self.scopes[idx], trace)?;
            }
            if self.def.states[idx].tree.is_some() {
                if let Some(inst) = &mut self.bt[idx] {
                    let status = inst.tick(bb, host, trace, trees, plans)?;
                    if status == Status::Success || status == Status::Failure {
                        let ev = if status == Status::Success {
                            self.def.states[idx].success_event.clone()
                        } else {
                            self.def.states[idx].failure_event.clone()
                        };
                        self.enqueue(ev, Value::Nil)?;
                    }
                }
            }
        }
        self.process_queue(bb, host, trace, trees, plans)
    }

    fn enqueue(&mut self, event: String, cargo: Value) -> Result<(), Error> {
        if self.queue.len() >= limits::MAX_EVENT_QUEUE {
            return Err(Error::EventQueueFull {
                limit: limits::MAX_EVENT_QUEUE,
            });
        }
        self.queue.push_back((event, cargo));
        Ok(())
    }

    /// Queue an event and process the queue to quiescence.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch(
        &mut self,
        event: &str,
        cargo: Value,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
        trees: &TreeSet,
        plans: &PlanSet,
    ) -> Result<(), Error> {
        self.enqueue(event.to_string(), cargo)?;
        self.process_queue(bb, host, trace, trees, plans)
    }

    fn process_queue(
        &mut self,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
        trees: &TreeSet,
        plans: &PlanSet,
    ) -> Result<(), Error> {
        while let Some((event, cargo)) = self.queue.pop_front() {
            self.handle_event(&event, &cargo, bb, host, trace, trees, plans)?;
        }
        Ok(())
    }

    fn guard_ok(&self, guard: &Option<Expr>, bb: &Blackboard) -> bool {
        match guard {
            None => true,
            Some(expr) => expr.eval(&|name| bb.get_var(self.root_scope, name)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_event(
        &mut self,
        event: &str,
        cargo: &Value,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
        trees: &TreeSet,
        plans: &PlanSet,
    ) -> Result<(), Error> {
        if !self.is_active {
            trace.push(format!("hsm event {event} consumed-by none"));
            return Ok(());
        }
        if event == EVENT_FINISHED {
            self.deactivate(bb, host, trace)?;
            trace.push(format!("hsm event {event} consumed-by root"));
            return Ok(());
        }
        let path = self.active_path();
        // Leaf to root: handlers first at each level, then the
        // transitions keyed by that state.
        for idx in path.iter().rev() {
            let handlers: Vec<(String, String)> = self.def.states[*idx]
                .handlers
                .iter()
                .filter(|(ev, _)| ev == event)
                .cloned()
                .collect();
            for (_, action) in handlers {
                let consumed =
                    host.event_handler(&action, event, cargo, bb, self.scopes[*idx], trace)?;
                if consumed {
                    trace.push(format!(
                        "hsm event {event} consumed-by {}",
                        self.def.states[*idx].path
                    ));
                    return Ok(());
                }
            }
            let candidates: Vec<usize> = self
                .def
                .transitions
                .iter()
                .enumerate()
                .filter(|(_, t)| t.from == Some(*idx) && t.event == event)
                .map(|(i, _)| i)
                .collect();
            for ti in candidates {
                let t = &self.def.transitions[ti];
                if self.guard_ok(&t.guard, bb) {
                    let to = t.to;
                    let from_path = self.def.states[*idx].path.clone();
                    let to_path = self.def.states[to].path.clone();
                    trace.push(format!(
                        "hsm transition {from_path} -> {to_path} on {event}"
                    ));
                    self.do_transition(to, bb, host, trace, trees, plans)?;
                    trace.push(format!("hsm event {event} consumed-by transition"));
                    return Ok(());
                }
            }
        }
        // ANYSTATE transitions, in declaration order.
        let candidates: Vec<usize> = self
            .def
            .transitions
            .iter()
            .enumerate()
            .filter(|(_, t)| t.from.is_none() && t.event == event)
            .map(|(i, _)| i)
            .collect();
        for ti in candidates {
            let t = &self.def.transitions[ti];
            if self.guard_ok(&t.guard, bb) {
                let to = t.to;
                let to_path = self.def.states[to].path.clone();
                trace.push(format!("hsm transition * -> {to_path} on {event}"));
                self.do_transition(to, bb, host, trace, trees, plans)?;
                trace.push(format!("hsm event {event} consumed-by transition"));
                return Ok(());
            }
        }
        trace.push(format!("hsm event {event} consumed-by none"));
        Ok(())
    }

    fn do_transition(
        &mut self,
        to: usize,
        bb: &mut Blackboard,
        host: &mut dyn Host,
        trace: &mut Trace,
        trees: &TreeSet,
        plans: &PlanSet,
    ) -> Result<(), Error> {
        let current = self.active_path();
        // Target path, root first.
        let mut target: Vec<usize> = Vec::new();
        let mut cur = Some(to);
        while let Some(i) = cur {
            target.push(i);
            cur = self.def.states[i].parent;
        }
        target.reverse();
        // Longest common prefix.
        let mut lca = 0;
        while lca < current.len() && lca < target.len() && current[lca] == target[lca] {
            lca += 1;
        }
        // Exit below the LCA, leaf first.
        for idx in current[lca..].iter().rev() {
            self.exit_single(*idx, bb, host, trace)?;
        }
        // Enter the target path below the LCA.
        for idx in target[lca..].iter() {
            self.enter_single(*idx, bb, host, trace, trees, plans)?;
        }
        // Descend the target's initial chain.
        let mut cur_state = to;
        while let Some(initial) = self.def.states[cur_state].initial {
            if self.active[initial] {
                break;
            }
            self.enter_single(initial, bb, host, trace, trees, plans)?;
            cur_state = initial;
        }
        Ok(())
    }

    /// Serialise the machine state (`hsm-state/1`).
    pub fn save_state(&self) -> String {
        match self.active_leaf_path() {
            Some(p) => format!("hsm-state {}\nactive {p}\n", self.def.name),
            None => format!("hsm-state {}\nactive -\n", self.def.name),
        }
    }

    /// Restore a saved state without running hooks (configuration
    /// only). Byte-stable: save ∘ restore ∘ save = save.
    pub fn restore_state(&mut self, text: &str) -> Result<(), LoadError> {
        let mut lines = text.lines();
        let header = lines.next().unwrap_or("");
        if header != format!("hsm-state {}", self.def.name) {
            return Err(LoadError::Syntax {
                line: 1,
                message: format!("hsm-state header `{header}` does not name this machine"),
            });
        }
        let active_line = lines.next().unwrap_or("");
        for a in self.active.iter_mut() {
            *a = false;
        }
        self.is_active = false;
        let Some(path) = active_line.strip_prefix("active ") else {
            return Err(LoadError::Syntax {
                line: 2,
                message: "malformed hsm-state active line".to_string(),
            });
        };
        if path == "-" {
            return Ok(());
        }
        // Mark the whole ancestor chain of the named leaf active,
        // then complete with initial chains below it if the named
        // state is not a leaf.
        let leaf = self
            .def
            .states
            .iter()
            .position(|s| s.path == path)
            .ok_or_else(|| LoadError::UnknownState {
                name: path.to_string(),
            })?;
        let mut chain = Vec::new();
        let mut cur = Some(leaf);
        while let Some(i) = cur {
            chain.push(i);
            cur = self.def.states[i].parent;
        }
        for i in chain {
            self.active[i] = true;
        }
        let mut cur_state = leaf;
        while let Some(initial) = self.def.states[cur_state].initial {
            if self.active[initial] {
                break;
            }
            self.active[initial] = true;
            cur_state = initial;
        }
        self.is_active = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blackboard::PlanSet;
    use crate::format;

    #[test]
    fn event_queue_bound_is_a_named_refusal() {
        // The queue drains synchronously on dispatch, so the bound
        // is defence-in-depth; this test exercises the refusal
        // directly at the enqueue point.
        let def = format::parse_hsm("hsm ai\nstate root\n").unwrap();
        let compiled = def.compile().unwrap();
        let plans = PlanSet::new();
        let mut bb = Blackboard::new();
        let mut rt = HsmRt::new(compiled, &plans, &mut bb, None, 1).unwrap();
        for _ in 0..limits::MAX_EVENT_QUEUE {
            rt.enqueue("e".to_string(), Value::Nil)
                .expect("within the bound");
        }
        let err = rt.enqueue("e".to_string(), Value::Nil).unwrap_err();
        assert!(
            matches!(err, Error::EventQueueFull { limit: 256 }),
            "got {err:?}"
        );
    }
}
