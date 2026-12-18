# torogao-behaviour

Behaviour trees, hierarchical state machines (HSM), and Harel
statecharts over a typed scoped blackboard — one shared-core Rust
crate for torogao, lumen, ardor, and meister. Clean-room adaptation
of the LimboAI and godot-statecharts designs (both MIT; see
`NOTICE`). The mechanism spec and the named divergences live in the
adaptation record's `DESIGN.md`.

## The shape

- **Blackboard plans** declare typed variables with defaults.
  Runtime scopes form a chain: reads walk up, writes are local,
  and declared `link`s share one storage cell between scopes.
  Declared types are enforced at write time — a mismatched write
  is refused with a named error and changes nothing.
- **Behaviour trees** follow the studied task lifecycle
  (FRESH/RUNNING/FAILURE/SUCCESS, enter/tick/exit, abort) with
  memory and dynamic composites, the full decorator set, seeded
  probability/random composites, subtree and new-scope scoping,
  and blackboard leaf tasks (check/set var, check trigger).
- **HSMs** offer events leaf→root: per-state handlers may consume
  an event; otherwise the (from-state, event) transition table —
  then ANYSTATE transitions — decides. A state may host a
  behaviour tree (the BTState bridge) and reports its completion
  as an event.
- **Statecharts** add parallel regions, shallow/deep history,
  automatic transitions, data guards (all/any/not over blackboard
  comparisons), integer-tick delayed transitions, and
  run-to-completion processing with transactional transitions and
  a 100-execution loop bound after which the chart is invalid.

Everything is data: four text formats (`blackboard-plan/1`,
`behaviour-tree/1`, `hsm/1`, `statechart/1`) with canonical
serialisation. Time is integer ticks; the host drives
`tick`/`step`/`dispatch`; leaf behaviour is host code registered
by name via the `Host` trait. No dependencies beyond std.

## Quick start

```rust
use torogao_behaviour::format;
use torogao_behaviour::{Blackboard, BtInstance, PlanSet, Trace, TreeSet};

let plans: PlanSet = format::parse_plan_set(
    "plan guard\nvar alert : bool = false\n",
)?;
let tree = format::parse_tree(
    "tree patrol plan=guard\nselector\n  condition alert == true\n  action idle\n",
)?;
let mut trees = TreeSet::new();
trees.add(tree.clone())?;
trees.validate()?;

let mut bb = Blackboard::new();
let mut inst = BtInstance::new(&tree, &trees, &plans, &mut bb, None, 1)?;
let mut trace = Trace::new();
// Drive with your Host implementation:
// let status = inst.tick(&mut bb, &mut host, &mut trace, &trees, &plans)?;
```

## Gates

`cargo test -p torogao-behaviour` runs the battery: spec-derived
trace assertions for every studied semantic, byte-stable
format/state round-trips, determinism twin-traces, and the
adversarial half (misdeclared scopes refused at load, guard
cycles bounded by the transition limit, event storms bounded by
the queue limit, runaway depth refused, malformed data refused
with named errors, type-mismatched writes refused).
