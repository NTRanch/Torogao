//! The gate battery for torogao-behaviour (brief P4).
//!
//! Half validation: spec-derived assertions — for each behaviour,
//! the exact trace lines and blackboard states the studied
//! semantics (DESIGN.md) predict. Half adversarial: misdeclared
//! scopes, type-mismatched writes, guard cycles, event storms,
//! runaway depth, malformed data — each must be refused with the
//! named error.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use torogao_behaviour::blackboard::Blackboard;
use torogao_behaviour::bt::{BtInstance, Status, TreeSet};
use torogao_behaviour::chart::{ChartDef, ChartRt};
use torogao_behaviour::error::{Error, LoadError};
use torogao_behaviour::format;
use torogao_behaviour::hsm::HsmRt;
use torogao_behaviour::runtime::Host;
use torogao_behaviour::{PlanSet, Trace, Value};

/// A host whose behaviour is entirely scripted data: action name →
/// queue of statuses to return; handler name → consume flag. This
/// is what makes twin-trace determinism checks exact.
#[derive(Default)]
struct ScriptHost {
    scripts: HashMap<String, VecDeque<Status>>,
    succeed: HashSet<String>,
    handlers: HashMap<String, bool>,
    calls: Vec<String>,
    seen_items: Vec<Value>,
}

impl ScriptHost {
    fn script(&mut self, name: &str, statuses: &[Status]) {
        self.scripts
            .insert(name.to_string(), statuses.iter().copied().collect());
    }
    fn call_count(&self, name: &str) -> usize {
        self.calls.iter().filter(|c| *c == name).count()
    }
}

impl Host for ScriptHost {
    fn action(
        &mut self,
        name: &str,
        bb: &mut Blackboard,
        scope: usize,
        _trace: &mut Trace,
    ) -> Result<Status, Error> {
        self.calls.push(name.to_string());
        if let Some(item) = bb.get_var(scope, "item") {
            self.seen_items.push(item);
        }
        if let Some(q) = self.scripts.get_mut(name) {
            if let Some(s) = q.pop_front() {
                return Ok(s);
            }
        }
        if self.succeed.contains(name) {
            return Ok(Status::Success);
        }
        if self.scripts.contains_key(name) {
            return Ok(Status::Success);
        }
        Err(Error::UnknownAction {
            name: name.to_string(),
        })
    }

    fn event_handler(
        &mut self,
        name: &str,
        _event: &str,
        _cargo: &Value,
        _bb: &mut Blackboard,
        _scope: usize,
        _trace: &mut Trace,
    ) -> Result<bool, Error> {
        self.calls.push(format!("handler:{name}"));
        match self.handlers.get(name) {
            Some(b) => Ok(*b),
            None => Err(Error::UnknownAction {
                name: name.to_string(),
            }),
        }
    }
}

fn trace_hash(trace: &Trace) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    trace.joined().hash(&mut h);
    h.finish()
}

// ---------------------------------------------------------------
// Validation: formats and round-trips
// ---------------------------------------------------------------

#[test]
fn plan_format_round_trip_is_byte_stable() {
    let text = "plan guard\nvar alert : bool = false\nvar hp : int = 10 link -> hp_parent\nvar name : str = \"rook\"\nvar path : list = [1, 2.5, \"x\"]\n";
    let plan = format::parse_plan(text).expect("plan parses");
    let serialised = format::plan_to_text(&plan);
    assert_eq!(
        serialised, text,
        "serialise(parse(text)) must be byte-identical"
    );
    let reparsed = format::parse_plan(&serialised).expect("reparse");
    assert_eq!(reparsed, plan);
}

#[test]
fn tree_format_round_trip_is_byte_stable() {
    let text = "tree patrol plan=guard\nsequence\n  condition alert == true\n  probability_selector weights=1,3 abort_on_failure=false\n    action scan\n    action chase\n  repeat times=2 abort_on_failure=true\n    wait ticks=4\n  cooldown var=cd duration=9 trigger_on_failure=false\n    action shout\n";
    let tree = format::parse_tree(text).expect("tree parses");
    let serialised = format::tree_to_text(&tree);
    assert_eq!(serialised, text);
    let reparsed = format::parse_tree(&serialised).expect("reparse");
    assert_eq!(reparsed, tree);
}

#[test]
fn hsm_format_round_trip_is_byte_stable() {
    let text = "hsm ai plan=guard\nstate root initial=idle\n  state idle on_update=idle_tick\n  state chase on_enter=chase_in\non spotted : root/idle -> root/chase\non * : * -> root/idle guard alert == true\n";
    let def = format::parse_hsm(text).expect("hsm parses");
    let serialised = format::hsm_to_text(&def);
    assert_eq!(serialised, text);
    let reparsed = format::parse_hsm(&serialised).expect("reparse");
    assert_eq!(reparsed, def);
}

#[test]
fn chart_format_round_trip_is_byte_stable() {
    let text = "chart door\ncompound root initial=closed\n  atomic closed\n  atomic open\non open_cmd : root/closed -> root/open\nauto : root/open -> root/closed guard ticks > 2 delay 3\n";
    let def = format::parse_chart(text).expect("chart parses");
    let serialised = format::chart_to_text(&def);
    assert_eq!(serialised, text);
    let reparsed = format::parse_chart(&serialised).expect("reparse");
    assert_eq!(reparsed, def);
}

// ---------------------------------------------------------------
// Validation: blackboard scope semantics (DESIGN.md §2)
// ---------------------------------------------------------------

fn two_scope_bb() -> (PlanSet, Blackboard, usize, usize) {
    let plans = format::parse_plan_set(
        "plan parent\nvar shared : int = 1\nvar parent_only : str = \"p\"\nplan child\nvar shared : int = 99\nvar own : bool = true\nvar linked : int = 0 link -> shared\n",
    )
    .expect("plans parse");
    let mut bb = Blackboard::new();
    let parent = bb
        .instantiate(&plans, "parent", None)
        .expect("parent scope");
    let child = bb
        .instantiate(&plans, "child", Some(parent))
        .expect("child scope");
    (plans, bb, parent, child)
}

#[test]
fn scope_chain_reads_walk_up_and_plan_vars_shadow() {
    let (_plans, bb, parent, child) = two_scope_bb();
    // The child's plan-populated `shared` shadows the parent's.
    assert_eq!(bb.get_var(child, "shared"), Some(Value::Int(99)));
    // A var only in the parent is readable from the child.
    assert_eq!(
        bb.get_var(child, "parent_only"),
        Some(Value::Str("p".to_string()))
    );
    assert_eq!(bb.get_var(parent, "shared"), Some(Value::Int(1)));
}

#[test]
fn writes_are_local_and_shadowing_never_writes_through() {
    let (_plans, mut bb, parent, child) = two_scope_bb();
    // `parent_only` exists only in the parent: writing it from the
    // child creates a local shadow; the parent keeps its value.
    bb.set_var(child, "parent_only", Value::Str("c".to_string()))
        .expect("write");
    assert_eq!(
        bb.get_var(child, "parent_only"),
        Some(Value::Str("c".to_string()))
    );
    assert_eq!(
        bb.get_var(parent, "parent_only"),
        Some(Value::Str("p".to_string()))
    );
}

#[test]
fn linked_variables_share_one_cell() {
    let (_plans, mut bb, parent, child) = two_scope_bb();
    // child's `linked` is linked to parent's `shared`.
    bb.set_var(child, "linked", Value::Int(7))
        .expect("write through link");
    assert_eq!(bb.get_var(parent, "shared"), Some(Value::Int(7)));
    bb.set_var(parent, "shared", Value::Int(8))
        .expect("write parent");
    assert_eq!(bb.get_var(child, "linked"), Some(Value::Int(8)));
}

// ---------------------------------------------------------------
// Validation: behaviour-tree semantics (DESIGN.md §1)
// ---------------------------------------------------------------

fn simple_instance(
    tree_text: &str,
    plans_text: &str,
    seed: u64,
) -> (PlanSet, TreeSet, Blackboard, BtInstance) {
    let plans = format::parse_plan_set(plans_text).expect("plans");
    let tree = format::parse_tree(tree_text).expect("tree");
    let mut trees = TreeSet::new();
    trees.add(tree.clone()).expect("tree set");
    trees.validate().expect("tree set valid");
    let mut bb = Blackboard::new();
    let inst = BtInstance::new(&tree, &trees, &plans, &mut bb, None, seed).expect("instance");
    (plans, trees, bb, inst)
}

#[test]
fn sequence_is_a_memory_sequence() {
    let (plans, trees, mut bb, mut inst) =
        simple_instance("tree t\nsequence\n  action a\n  action b\n", "plan p\n", 1);
    let mut host = ScriptHost::default();
    host.script("a", &[Status::Success]);
    host.script("b", &[Status::Running, Status::Success]);
    let mut trace = Trace::new();
    let s1 = inst
        .tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .expect("tick 1");
    assert_eq!(s1, Status::Running);
    let s2 = inst
        .tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .expect("tick 2");
    assert_eq!(s2, Status::Success);
    // Memory semantics: `a` ran exactly once across both ticks.
    assert_eq!(host.call_count("a"), 1);
    assert_eq!(host.call_count("b"), 2);
    assert!(trace.lines().iter().any(|l| l == "bt enter t"));
    assert!(trace.lines().iter().any(|l| l == "bt exit t SUCCESS"));
}

#[test]
fn dynamic_selector_aborts_the_displaced_runner() {
    let (plans, trees, mut bb, mut inst) = simple_instance(
        "tree t\ndynamic_selector\n  action gate\n  action work\n",
        "plan p\n",
        1,
    );
    let mut host = ScriptHost::default();
    host.script("gate", &[Status::Failure, Status::Success]);
    host.script("work", &[Status::Running, Status::Running]);
    let mut trace = Trace::new();
    let s1 = inst
        .tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .expect("tick 1");
    assert_eq!(s1, Status::Running);
    let s2 = inst
        .tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .expect("tick 2");
    assert_eq!(s2, Status::Success);
    // The displaced running child was aborted (exit to FRESH).
    assert!(
        trace
            .lines()
            .iter()
            .any(|l| l.contains("action(work)") && l.contains("FRESH")),
        "trace must show the abort of the displaced runner: {:?}",
        trace.lines()
    );
}

#[test]
fn parallel_thresholds_decide_the_status() {
    let (plans, trees, mut bb, mut inst) = simple_instance(
        "tree t\nparallel succ=2 fail=2 repeat=false\n  action a\n  action b\n  action c\n",
        "plan p\n",
        1,
    );
    let mut host = ScriptHost::default();
    host.script("a", &[Status::Success]);
    host.script("b", &[Status::Running, Status::Success]);
    host.script("c", &[Status::Failure]);
    let mut trace = Trace::new();
    let s1 = inst
        .tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .expect("tick 1");
    assert_eq!(
        s1,
        Status::Running,
        "only one success and one failure so far"
    );
    let s2 = inst
        .tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .expect("tick 2");
    assert_eq!(s2, Status::Success, "second success reaches succ=2");
}

#[test]
fn repeat_counts_iterations_from_the_studied_rule() {
    let (plans, trees, mut bb, mut inst) = simple_instance(
        "tree t\nrepeat times=3 abort_on_failure=false\n  action a\n",
        "plan p\n",
        1,
    );
    let mut host = ScriptHost::default();
    host.succeed.insert("a".to_string());
    let mut trace = Trace::new();
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Running
    );
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Running
    );
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Success
    );
    assert_eq!(
        host.call_count("a"),
        3,
        "times=3 means exactly three iterations"
    );
}

#[test]
fn time_limit_aborts_a_child_that_overruns() {
    let (plans, trees, mut bb, mut inst) =
        simple_instance("tree t\ntime_limit ticks=2\n  action slow\n", "plan p\n", 1);
    let mut host = ScriptHost::default();
    host.script(
        "slow",
        &[
            Status::Running,
            Status::Running,
            Status::Running,
            Status::Running,
        ],
    );
    let mut trace = Trace::new();
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Running
    );
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Running
    );
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Failure
    );
}

#[test]
fn cooldown_blocks_until_the_expiry_tick() {
    let (plans, trees, mut bb, mut inst) = simple_instance(
        "tree t plan=p\ncooldown var=cd duration=3 trigger_on_failure=false\n  action shout\n",
        "plan p\nvar cd : int = 0\n",
        1,
    );
    let mut host = ScriptHost::default();
    host.succeed.insert("shout".to_string());
    let mut trace = Trace::new();
    // Tick 1: child runs and succeeds; expiry = 1 + 3 = 4.
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Success
    );
    assert_eq!(host.call_count("shout"), 1);
    // Ticks 2 and 3: cooling down — FAILURE without running the child.
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Failure
    );
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Failure
    );
    assert_eq!(host.call_count("shout"), 1);
    // Tick 4: expiry reached; the child runs again.
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Success
    );
    assert_eq!(host.call_count("shout"), 2);
}

#[test]
fn for_each_iterates_a_snapshot_into_the_save_var() {
    let (plans, trees, mut bb, mut inst) = simple_instance(
        "tree t plan=p\nfor_each array=items save=item\n  action visit\n",
        "plan p\nvar items : list = [10, 20, 30]\nvar item : int = 0\n",
        1,
    );
    let mut host = ScriptHost::default();
    host.succeed.insert("visit".to_string());
    let mut trace = Trace::new();
    let mut status = Status::Running;
    for _ in 0..5 {
        status = inst
            .tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap();
        if status != Status::Running {
            break;
        }
    }
    assert_eq!(status, Status::Success);
    assert_eq!(
        host.seen_items,
        vec![Value::Int(10), Value::Int(20), Value::Int(30)]
    );
}

#[test]
fn check_trigger_consumes_the_trigger() {
    let (plans, trees, mut bb, mut inst) = simple_instance(
        "tree t plan=p\ncheck_trigger fired\n",
        "plan p\nvar fired : bool = true\n",
        1,
    );
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Success
    );
    assert_eq!(bb.get_var(inst.scope(), "fired"), Some(Value::Bool(false)));
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Failure
    );
}

#[test]
fn set_var_and_check_var_arithmetic() {
    let (plans, trees, mut bb, mut inst) = simple_instance(
        "tree t plan=p\nsequence\n  set_var hp assign 10\n  set_var hp add 5\n  check_var hp == 15\n",
        "plan p\nvar hp : int = 0\n",
        1,
    );
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Success
    );
    assert_eq!(bb.get_var(inst.scope(), "hp"), Some(Value::Int(15)));
}

#[test]
fn subtree_runs_in_its_own_scope() {
    let plans =
        format::parse_plan_set("plan pp\nvar x : int = 1\nplan sp\nvar x : int = 2\n").unwrap();
    let parent = format::parse_tree(
        "tree parent plan=pp\nsequence\n  subtree tree=child\n  check_var x == 1\n",
    )
    .unwrap();
    let child = format::parse_tree(
        "tree child plan=sp\nsequence\n  check_var x == 2\n  set_var x assign 5\n",
    )
    .unwrap();
    let mut trees = TreeSet::new();
    trees.add(parent.clone()).unwrap();
    trees.add(child).unwrap();
    trees.validate().unwrap();
    let mut bb = Blackboard::new();
    let mut inst = BtInstance::new(&parent, &trees, &plans, &mut bb, None, 1).unwrap();
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    // The child sees its own plan's x=2, sets it to 5 in its scope;
    // the parent's check x == 1 still passes afterwards.
    assert_eq!(
        inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
            .unwrap(),
        Status::Success
    );
    assert_eq!(bb.get_var(inst.scope(), "x"), Some(Value::Int(1)));
}

#[test]
fn bt_state_save_restore_is_byte_stable() {
    let (plans, trees, mut bb, mut inst) =
        simple_instance("tree t\nsequence\n  action a\n  action b\n", "plan p\n", 1);
    let mut host = ScriptHost::default();
    host.script("a", &[Status::Success]);
    host.script("b", &[Status::Running, Status::Running, Status::Success]);
    let mut trace = Trace::new();
    inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap();
    let saved = inst.save_state();
    inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap();
    inst.restore_state(&saved).expect("restore");
    assert_eq!(
        inst.save_state(),
        saved,
        "save after restore must equal the original save"
    );
}

// ---------------------------------------------------------------
// Validation: HSM semantics (DESIGN.md §3)
// ---------------------------------------------------------------

const HSM_TEXT: &str = "hsm ai plan=p\nstate root initial=idle\n  state idle\n  state chase\non spotted : root/idle -> root/chase\non reset : * -> root/idle\n";
const HSM_PLANS: &str = "plan p\nvar alert : bool = false\n";

fn hsm_instance() -> (PlanSet, TreeSet, Blackboard, HsmRt) {
    let plans = format::parse_plan_set(HSM_PLANS).unwrap();
    let def = format::parse_hsm(HSM_TEXT).unwrap();
    let compiled = def.compile().unwrap();
    let trees = TreeSet::new();
    let mut bb = Blackboard::new();
    let rt = HsmRt::new(compiled, &plans, &mut bb, None, 7).unwrap();
    (plans, trees, bb, rt)
}

#[test]
fn hsm_transitions_and_anystate_fallback() {
    let (plans, trees, mut bb, mut rt) = hsm_instance();
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.activate(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap();
    assert_eq!(rt.active_leaf_path().as_deref(), Some("root/idle"));
    rt.dispatch(
        "spotted",
        Value::Nil,
        &mut bb,
        &mut host,
        &mut trace,
        &trees,
        &plans,
    )
    .unwrap();
    assert_eq!(rt.active_leaf_path().as_deref(), Some("root/chase"));
    assert!(
        trace
            .lines()
            .iter()
            .any(|l| l == "hsm transition root/idle -> root/chase on spotted")
    );
    // ANYSTATE: `reset` is not keyed by root/chase, so the
    // ANYSTATE transition takes it.
    rt.dispatch(
        "reset",
        Value::Nil,
        &mut bb,
        &mut host,
        &mut trace,
        &trees,
        &plans,
    )
    .unwrap();
    assert_eq!(rt.active_leaf_path().as_deref(), Some("root/idle"));
    // EVENT_FINISHED exits the root machine.
    rt.dispatch(
        "finished",
        Value::Nil,
        &mut bb,
        &mut host,
        &mut trace,
        &trees,
        &plans,
    )
    .unwrap();
    assert!(!rt.is_active());
}

#[test]
fn hsm_handler_consumption_prevents_the_transition() {
    let plans = format::parse_plan_set(HSM_PLANS).unwrap();
    let def = format::parse_hsm(
        "hsm ai plan=p\nstate root initial=idle\n  state idle on spotted=swallow\n  state chase\non spotted : root/idle -> root/chase\n",
    )
    .unwrap();
    let compiled = def.compile().unwrap();
    let trees = TreeSet::new();
    let mut bb = Blackboard::new();
    let mut rt = HsmRt::new(compiled, &plans, &mut bb, None, 7).unwrap();
    let mut host = ScriptHost::default();
    host.handlers.insert("swallow".to_string(), true);
    let mut trace = Trace::new();
    rt.activate(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap();
    rt.dispatch(
        "spotted",
        Value::Nil,
        &mut bb,
        &mut host,
        &mut trace,
        &trees,
        &plans,
    )
    .unwrap();
    assert_eq!(
        rt.active_leaf_path().as_deref(),
        Some("root/idle"),
        "consumed event must not transition"
    );
    assert!(
        trace
            .lines()
            .iter()
            .any(|l| l == "hsm event spotted consumed-by root/idle")
    );
}

#[test]
fn hsm_guards_gate_transitions() {
    let plans = format::parse_plan_set(HSM_PLANS).unwrap();
    let def = format::parse_hsm(
        "hsm ai plan=p\nstate root initial=idle\n  state idle\n  state chase\non spotted : root/idle -> root/chase guard alert == true\n",
    )
    .unwrap();
    let compiled = def.compile().unwrap();
    let trees = TreeSet::new();
    let mut bb = Blackboard::new();
    let mut rt = HsmRt::new(compiled, &plans, &mut bb, None, 7).unwrap();
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.activate(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap();
    rt.dispatch(
        "spotted",
        Value::Nil,
        &mut bb,
        &mut host,
        &mut trace,
        &trees,
        &plans,
    )
    .unwrap();
    assert_eq!(
        rt.active_leaf_path().as_deref(),
        Some("root/idle"),
        "guard false: no transition"
    );
    let scope = rt.root_scope();
    bb.set_var(scope, "alert", Value::Bool(true)).unwrap();
    rt.dispatch(
        "spotted",
        Value::Nil,
        &mut bb,
        &mut host,
        &mut trace,
        &trees,
        &plans,
    )
    .unwrap();
    assert_eq!(
        rt.active_leaf_path().as_deref(),
        Some("root/chase"),
        "guard true: transition taken"
    );
}

#[test]
fn hsm_btstate_bridge_reports_tree_completion_as_an_event() {
    let plans = format::parse_plan_set("plan p\n").unwrap();
    let tree = format::parse_tree("tree patrol\nwait ticks=2\n").unwrap();
    let mut trees = TreeSet::new();
    trees.add(tree).unwrap();
    trees.validate().unwrap();
    let def = format::parse_hsm(
        "hsm ai\nstate root initial=work\n  state work tree=patrol success_event=done failure_event=failed\n  state rest\non done : root/work -> root/rest\n",
    )
    .unwrap();
    let compiled = def.compile().unwrap();
    let mut bb = Blackboard::new();
    let mut rt = HsmRt::new(compiled, &plans, &mut bb, None, 3).unwrap();
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.activate(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap();
    rt.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap();
    rt.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap();
    assert_eq!(
        rt.active_leaf_path().as_deref(),
        Some("root/work"),
        "tree still running after two ticks"
    );
    rt.tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap();
    assert_eq!(
        rt.active_leaf_path().as_deref(),
        Some("root/rest"),
        "tree success dispatched `done`"
    );
}

#[test]
fn hsm_state_save_restore_is_byte_stable() {
    let (plans, trees, mut bb, mut rt) = hsm_instance();
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.activate(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap();
    rt.dispatch(
        "spotted",
        Value::Nil,
        &mut bb,
        &mut host,
        &mut trace,
        &trees,
        &plans,
    )
    .unwrap();
    let saved = rt.save_state();
    rt.dispatch(
        "reset",
        Value::Nil,
        &mut bb,
        &mut host,
        &mut trace,
        &trees,
        &plans,
    )
    .unwrap();
    rt.restore_state(&saved).expect("restore");
    assert_eq!(rt.save_state(), saved);
    assert_eq!(rt.active_leaf_path().as_deref(), Some("root/chase"));
}

// ---------------------------------------------------------------
// Validation: statechart semantics (DESIGN.md §4)
// ---------------------------------------------------------------

fn chart_instance(text: &str) -> (Blackboard, usize, ChartRt) {
    let def: ChartDef = format::parse_chart(text).unwrap();
    let compiled = def.compile().unwrap();
    let mut bb = Blackboard::new();
    let scope = bb.new_scope(None).unwrap();
    let rt = ChartRt::new(compiled, scope);
    (bb, scope, rt)
}

#[test]
fn chart_events_and_automatic_transitions() {
    let (mut bb, _scope, mut rt) = chart_instance(
        "chart door\ncompound root initial=closed\n  atomic closed\n  atomic open\non open_cmd : root/closed -> root/open\nauto : root/open -> root/closed guard ticks > 2\n",
    );
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.start(&mut bb, &mut host, &mut trace).unwrap();
    assert!(rt.is_active("root/closed"));
    rt.send_event("open_cmd", &mut bb, &mut host, &mut trace)
        .unwrap();
    assert!(rt.is_active("root/open"));
    // Property change enables the automatic transition.
    rt.set_property("ticks", Value::Int(3), &mut bb, &mut host, &mut trace)
        .unwrap();
    assert!(
        rt.is_active("root/closed"),
        "automatic transition fired on property change"
    );
}

#[test]
fn chart_parallel_regions_are_all_active() {
    let (mut bb, _scope, mut rt) = chart_instance(
        "chart rig\nparallel root\n  compound left initial=l1\n    atomic l1\n    atomic l2\n  compound right initial=r1\n    atomic r1\n    atomic r2\non swap : root/left/l1 -> root/left/l2\n",
    );
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.start(&mut bb, &mut host, &mut trace).unwrap();
    assert!(rt.is_active("root/left/l1"));
    assert!(rt.is_active("root/right/r1"));
    rt.send_event("swap", &mut bb, &mut host, &mut trace)
        .unwrap();
    assert!(rt.is_active("root/left/l2"));
    assert!(
        rt.is_active("root/right/r1"),
        "the other region is untouched"
    );
}

#[test]
fn chart_shallow_history_restores_the_last_child() {
    let (mut bb, _scope, mut rt) = chart_instance(
        "chart machine\ncompound root initial=outer\n  atomic outer\n  compound inner initial=a\n    atomic a\n    atomic b\n    history hist default=a\non go_in : root/outer -> root/inner\non to_b : root/inner/a -> root/inner/b\non leave : root/inner -> root/outer\non back : root/outer -> root/inner/hist\n",
    );
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.start(&mut bb, &mut host, &mut trace).unwrap();
    rt.send_event("go_in", &mut bb, &mut host, &mut trace)
        .unwrap();
    assert!(rt.is_active("root/inner/a"));
    rt.send_event("to_b", &mut bb, &mut host, &mut trace)
        .unwrap();
    assert!(rt.is_active("root/inner/b"));
    rt.send_event("leave", &mut bb, &mut host, &mut trace)
        .unwrap();
    assert!(rt.is_active("root/outer"));
    rt.send_event("back", &mut bb, &mut host, &mut trace)
        .unwrap();
    assert!(
        rt.is_active("root/inner/b"),
        "history restores b, not the initial a"
    );
}

#[test]
fn chart_deep_history_restores_the_whole_subconfiguration() {
    let (mut bb, _scope, mut rt) = chart_instance(
        "chart machine\ncompound root initial=outer\n  atomic outer\n  compound inner initial=sub\n    compound sub initial=s1\n      atomic s1\n      atomic s2\n    history hist deep default=sub\non go_in : root/outer -> root/inner\non to_s2 : root/inner/sub/s1 -> root/inner/sub/s2\non leave : root/inner -> root/outer\non back : root/outer -> root/inner/hist\n",
    );
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.start(&mut bb, &mut host, &mut trace).unwrap();
    rt.send_event("go_in", &mut bb, &mut host, &mut trace)
        .unwrap();
    assert!(rt.is_active("root/inner/sub/s1"));
    rt.send_event("to_s2", &mut bb, &mut host, &mut trace)
        .unwrap();
    assert!(rt.is_active("root/inner/sub/s2"));
    rt.send_event("leave", &mut bb, &mut host, &mut trace)
        .unwrap();
    rt.send_event("back", &mut bb, &mut host, &mut trace)
        .unwrap();
    assert!(
        rt.is_active("root/inner/sub/s2"),
        "deep history restores the nested configuration"
    );
}

#[test]
fn chart_delayed_transition_fires_on_its_tick_and_drops_when_stale() {
    let text = "chart door\ncompound root initial=closed\n  atomic closed\n  atomic open\n  atomic locked\non open_cmd : root/closed -> root/open delay 3\non lock : root/closed -> root/locked\n";
    // Fires on schedule.
    let (mut bb, _s, mut rt) = chart_instance(text);
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.start(&mut bb, &mut host, &mut trace).unwrap();
    rt.send_event("open_cmd", &mut bb, &mut host, &mut trace)
        .unwrap();
    rt.step(&mut bb, &mut host, &mut trace).unwrap();
    rt.step(&mut bb, &mut host, &mut trace).unwrap();
    assert!(
        rt.is_active("root/closed"),
        "delay of 3 ticks has not matured after 2 steps"
    );
    rt.step(&mut bb, &mut host, &mut trace).unwrap();
    assert!(
        rt.is_active("root/open"),
        "delayed transition fired on tick 3"
    );
    // Dropped when the source is no longer active.
    let (mut bb, _s, mut rt) = chart_instance(text);
    let mut trace = Trace::new();
    rt.start(&mut bb, &mut host, &mut trace).unwrap();
    rt.send_event("open_cmd", &mut bb, &mut host, &mut trace)
        .unwrap();
    rt.send_event("lock", &mut bb, &mut host, &mut trace)
        .unwrap();
    assert!(rt.is_active("root/locked"));
    for _ in 0..4 {
        rt.step(&mut bb, &mut host, &mut trace).unwrap();
    }
    assert!(
        rt.is_active("root/locked"),
        "the matured delay was dropped: source inactive"
    );
}

#[test]
fn chart_state_save_restore_is_byte_stable() {
    let (mut bb, _s, mut rt) = chart_instance(
        "chart machine\ncompound root initial=outer\n  atomic outer\n  compound inner initial=a\n    atomic a\n    atomic b\n    history hist default=a\non go_in : root/outer -> root/inner\non to_b : root/inner/a -> root/inner/b\non leave : root/inner -> root/outer\n",
    );
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.start(&mut bb, &mut host, &mut trace).unwrap();
    rt.send_event("go_in", &mut bb, &mut host, &mut trace)
        .unwrap();
    rt.send_event("to_b", &mut bb, &mut host, &mut trace)
        .unwrap();
    rt.send_event("leave", &mut bb, &mut host, &mut trace)
        .unwrap();
    let saved = rt.save_state();
    rt.restore_state(&saved).expect("restore");
    assert_eq!(rt.save_state(), saved);
}

// ---------------------------------------------------------------
// Validation: determinism twin-traces
// ---------------------------------------------------------------

fn run_scenario(seed: u64) -> Trace {
    let (plans, trees, mut bb, mut inst) = simple_instance(
        "tree t plan=p\nsequence\n  probability_selector weights=1,2,3 abort_on_failure=false\n    action a\n    action b\n    action c\n  random_selector\n    action d\n    action e\n  cooldown var=cd duration=5 trigger_on_failure=false\n    action f\n",
        "plan p\nvar cd : int = 0\n",
        seed,
    );
    let mut host = ScriptHost::default();
    for name in ["a", "b", "c", "d", "e", "f"] {
        host.succeed.insert(name.to_string());
    }
    let mut trace = Trace::new();
    for _ in 0..6 {
        let _ = inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans);
    }
    trace
}

#[test]
fn twin_traces_are_byte_identical_for_the_same_seed() {
    let t1 = run_scenario(42);
    let t2 = run_scenario(42);
    assert_eq!(t1.joined(), t2.joined());
    assert_eq!(trace_hash(&t1), trace_hash(&t2));
    assert!(!t1.lines().is_empty());
}

// ---------------------------------------------------------------
// Adversarial
// ---------------------------------------------------------------

#[test]
fn misdeclared_scope_link_is_refused_at_load() {
    // The must-fail sentinel: a link naming a parent variable that
    // does not exist.
    let plans = format::parse_plan_set(
        "plan parent\nvar a : int = 1\nplan child\nvar x : int = 0 link -> missing\n",
    )
    .expect("plans parse (the refusal is at instantiation)");
    let mut bb = Blackboard::new();
    let parent = bb.instantiate(&plans, "parent", None).unwrap();
    let err = bb.instantiate(&plans, "child", Some(parent)).unwrap_err();
    assert!(
        matches!(err, LoadError::ScopeMismatch { .. }),
        "expected ScopeMismatch, got {err:?}"
    );
    // And a link joining incompatible declared types.
    let plans = format::parse_plan_set(
        "plan parent\nvar s : str = \"x\"\nplan child\nvar n : int = 0 link -> s\n",
    )
    .expect("plans parse");
    let mut bb = Blackboard::new();
    let parent = bb.instantiate(&plans, "parent", None).unwrap();
    let err = bb.instantiate(&plans, "child", Some(parent)).unwrap_err();
    assert!(
        matches!(err, LoadError::ScopeMismatch { .. }),
        "got {err:?}"
    );
}

#[test]
fn type_mismatched_write_is_refused_and_changes_nothing() {
    let (_plans, mut bb, _parent, child) = two_scope_bb();
    let err = bb.set_var(child, "own", Value::Int(3)).unwrap_err();
    assert!(
        matches!(err, Error::TypeMismatch { .. }),
        "expected TypeMismatch, got {err:?}"
    );
    assert_eq!(
        bb.get_var(child, "own"),
        Some(Value::Bool(true)),
        "the refused write changed nothing"
    );
    // A non-finite float is refused as well.
    assert!(bb.set_var(child, "fresh", Value::Float(f64::NAN)).is_err());
    assert_eq!(bb.get_var(child, "fresh"), None);
}

#[test]
fn guard_cycle_is_bounded_by_the_transition_limit() {
    let (mut bb, _s, mut rt) = chart_instance(
        "chart loop\ncompound root initial=a\n  atomic a\n  atomic b\nauto : root/a -> root/b\nauto : root/b -> root/a\n",
    );
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.start(&mut bb, &mut host, &mut trace).unwrap();
    let err = rt
        .send_event("poke", &mut bb, &mut host, &mut trace)
        .unwrap_err();
    assert!(
        matches!(err, Error::TransitionLoop { limit: 100 }),
        "expected TransitionLoop(100), got {err:?}"
    );
    assert!(rt.is_invalid());
    let err = rt
        .send_event("poke", &mut bb, &mut host, &mut trace)
        .unwrap_err();
    assert!(
        matches!(err, Error::Invalid),
        "an invalid chart refuses further work, got {err:?}"
    );
}

#[test]
fn event_storm_is_processed_in_order_without_loss() {
    let (plans, trees, mut bb, mut rt) = hsm_instance();
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    rt.activate(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap();
    // 300 alternating events: every one must be handled; the
    // machine must end in the state the last event dictates.
    for i in 0..300 {
        let ev = if i % 2 == 0 { "spotted" } else { "reset" };
        rt.dispatch(
            ev,
            Value::Nil,
            &mut bb,
            &mut host,
            &mut trace,
            &trees,
            &plans,
        )
        .unwrap();
    }
    let handled = trace
        .lines()
        .iter()
        .filter(|l| l.starts_with("hsm transition"))
        .count();
    assert_eq!(handled, 300);
    assert_eq!(rt.active_leaf_path().as_deref(), Some("root/idle"));
}

#[test]
fn runaway_tree_depth_is_refused_at_load() {
    let mut text = String::from("tree deep\n");
    for i in 0..100 {
        text.push_str(&format!("{}sequence\n", "  ".repeat(i)));
    }
    let err = format::parse_tree(&text).unwrap_err();
    assert!(
        matches!(err, LoadError::TreeTooDeep { .. }),
        "expected TreeTooDeep, got {err:?}"
    );
}

#[test]
fn subtree_cycle_is_refused_at_instantiation() {
    let plans = format::parse_plan_set("plan p\n").unwrap();
    let a = format::parse_tree("tree a\nsubtree tree=b\n").unwrap();
    let b = format::parse_tree("tree b\nsubtree tree=a\n").unwrap();
    let mut trees = TreeSet::new();
    trees.add(a.clone()).unwrap();
    trees.add(b).unwrap();
    trees.validate().unwrap();
    let mut bb = Blackboard::new();
    let err = match BtInstance::new(&a, &trees, &plans, &mut bb, None, 1) {
        Ok(_) => panic!("a subtree cycle must be refused at instantiation"),
        Err(e) => e,
    };
    assert!(matches!(err, LoadError::TreeTooDeep { .. }), "got {err:?}");
}

#[test]
fn malformed_data_is_refused_with_named_errors() {
    // Unknown node kind.
    assert!(matches!(
        format::parse_tree("tree t\nfrobnicate\n").unwrap_err(),
        LoadError::UnknownKind { .. }
    ));
    // Duplicate variable in a plan.
    let mut set = PlanSet::new();
    let plan = format::parse_plan("plan p\nvar x : int = 1\nvar x : int = 2\n").unwrap();
    assert!(matches!(
        set.add(plan).unwrap_err(),
        LoadError::DuplicateVar { .. }
    ));
    // Default value mismatches the declared type.
    let mut set = PlanSet::new();
    let plan = format::parse_plan("plan p\nvar x : int = \"s\"\n").unwrap();
    assert!(matches!(
        set.add(plan).unwrap_err(),
        LoadError::DefaultTypeMismatch { .. }
    ));
    // A derived plan may not declare new variables.
    let plans_err = format::parse_plan_set(
        "plan base\nvar a : int = 1\nplan derived\nbase base\nvar b : int = 2\n",
    );
    assert!(matches!(
        plans_err.unwrap_err(),
        LoadError::DerivedUnknownVar { .. }
    ));
    // Non-finite float literal.
    assert!(format::parse_plan("plan p\nvar x : float = inf\n").is_err());
    // Probability weights must match the child count and not be all zero.
    assert!(matches!(
        format::parse_tree("tree t\nprobability_selector weights=1,2\n  action a\n").unwrap_err(),
        LoadError::BadParameter { .. }
    ));
    assert!(matches!(
        format::parse_tree("tree t\nprobability_selector weights=0\n  action a\n").unwrap_err(),
        LoadError::BadParameter { .. }
    ));
    // Duplicate (from, event) transition in an HSM.
    let def = format::parse_hsm(
        "hsm ai\nstate root initial=a\n  state a\n  state b\non go : root/a -> root/b\non go : root/a -> root/b\n",
    )
    .unwrap();
    assert!(matches!(
        def.compile().unwrap_err(),
        LoadError::BadParameter { .. }
    ));
    // A chart transition naming an unknown state.
    let def = format::parse_chart(
        "chart c\ncompound root initial=a\n  atomic a\non go : root/a -> root/zzz\n",
    )
    .unwrap();
    assert!(matches!(
        def.compile().unwrap_err(),
        LoadError::UnknownState { .. }
    ));
    // An unregistered action is a named runtime refusal.
    let (plans, trees, mut bb, mut inst) = simple_instance("tree t\naction ghost\n", "plan p\n", 1);
    let mut host = ScriptHost::default();
    let mut trace = Trace::new();
    let err = inst
        .tick(&mut bb, &mut host, &mut trace, &trees, &plans)
        .unwrap_err();
    assert!(matches!(err, Error::UnknownAction { .. }), "got {err:?}");
}
