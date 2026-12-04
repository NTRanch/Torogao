//! Inspection-surface gates (Owner commission 2026-12-04): the
//! frozen fixture set is the verifier. Fixture machines are driven
//! into known states in code; the frozen snapshot files must match
//! the code construction byte for byte, and every query class is
//! asserted against the known state — including the hard invariant
//! that inspection never mutates the inspected machine.

use actor_machine::inspect::{
    current_doc, dry_run_doc, evaluate_doc, history_doc, pending_doc, probe_from_value,
    snapshot_doc, state_hash, strategy_doc, trace_doc, trace_file_doc, trace_final_state, Snapshot,
};
use actor_machine::{builtin_registry, demo_scenario, ActorMachine, ChangeRequest, MachineError};
use combat_data::json::{self, Value};

fn fixture_text(name: &str) -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/");
    std::fs::read_to_string(format!("{path}{name}")).expect("fixture file")
}

fn stuck_machine() -> ActorMachine {
    let mut machine = ActorMachine::new(builtin_registry().expect("registry"), "tpl-leash-idle")
        .expect("machine");
    machine.tick_n(7).expect("ticks");
    machine
        .request(ChangeRequest::pop("resume interrupted engagement"))
        .expect("queue pop");
    machine
}

fn midfight_machine() -> ActorMachine {
    let mut machine = ActorMachine::new(builtin_registry().expect("registry"), "tpl-leash-idle")
        .expect("machine");
    machine.tick_n(2).expect("ticks");
    machine
        .request(ChangeRequest::push("tpl-engage", "target in range"))
        .expect("queue push");
    machine.tick().expect("tick");
    machine
        .request(ChangeRequest::push("tpl-defend", "brace for the counter"))
        .expect("queue push");
    machine.tick().expect("tick");
    machine
        .request(ChangeRequest::replace("tpl-short-stun", "hit connects"))
        .expect("queue replace");
    machine.tick().expect("tick");
    machine.tick_n(11).expect("ticks");
    machine
        .request(ChangeRequest::push(
            "tpl-engage",
            "re-engage after the stun",
        ))
        .expect("queue push");
    machine
}

fn field<'v>(value: &'v Value, key: &str) -> &'v Value {
    value.get(key).expect("field present")
}

fn hash_of(doc: &Value) -> u64 {
    let text = field(doc, "state_hash")
        .as_str()
        .expect("state_hash is a string");
    u64::from_str_radix(text, 16).expect("state_hash is hex")
}

#[test]
fn fixtures_match_code_construction() {
    let stuck = Snapshot::from_machine(&stuck_machine());
    assert_eq!(
        stuck.to_json(),
        fixture_text("stuck.snapshot.json").trim_end()
    );
    let midfight = Snapshot::from_machine(&midfight_machine());
    assert_eq!(
        midfight.to_json(),
        fixture_text("midfight.snapshot.json").trim_end()
    );
    // The boss fixture is document-authored (it carries the strategy
    // assignment); it must round-trip byte-identically.
    let boss = Snapshot::from_json(&fixture_text("boss.snapshot.json")).expect("boss parses");
    assert_eq!(
        boss.to_json(),
        fixture_text("boss.snapshot.json").trim_end()
    );
}

#[test]
fn snapshot_round_trip_restores_identical_state() {
    for name in [
        "stuck.snapshot.json",
        "midfight.snapshot.json",
        "boss.snapshot.json",
    ] {
        let snapshot = Snapshot::from_json(&fixture_text(name)).expect("parses");
        let machine = snapshot
            .to_machine(builtin_registry().expect("registry"))
            .expect("restores");
        assert_eq!(state_hash(&machine), snapshot.state_hash(), "{name}");
        assert_eq!(hash_of(&snapshot_doc(&machine)), snapshot.state_hash());
    }
}

#[test]
fn inspection_never_mutates_the_machine() {
    let probe_value = json::parse(&fixture_text("boss-probe.json")).expect("probe parses");
    let probe = probe_from_value(&probe_value).expect("probe");
    for (snapshot, machine) in [
        (Snapshot::from_machine(&stuck_machine()), stuck_machine()),
        (
            Snapshot::from_machine(&midfight_machine()),
            midfight_machine(),
        ),
    ] {
        let before = state_hash(&machine);
        let _ = snapshot_doc(&machine);
        let _ = current_doc(&machine);
        let _ = history_doc(&machine);
        let _ = pending_doc(&machine);
        let _ = trace_doc(&machine);
        let _ = evaluate_doc(&machine, &ChangeRequest::pop("probe"));
        let _ = evaluate_doc(&machine, &ChangeRequest::push("tpl-engage", "probe"));
        let _ =
            dry_run_doc(&machine, &ChangeRequest::push("tpl-engage", "probe")).expect("dry run");
        let _ = strategy_doc(&snapshot, &machine, None).expect("strategy");
        assert_eq!(state_hash(&machine), before);
    }
    // Boss machine + a probe hit through the strategy query.
    let boss_snapshot =
        Snapshot::from_json(&fixture_text("boss.snapshot.json")).expect("boss parses");
    let boss_machine = boss_snapshot
        .to_machine(builtin_registry().expect("registry"))
        .expect("restores");
    let before = state_hash(&boss_machine);
    let _ = strategy_doc(&boss_snapshot, &boss_machine, Some(&probe)).expect("strategy");
    assert_eq!(state_hash(&boss_machine), before);
}

#[test]
fn stuck_fixture_is_diagnosed_by_name() {
    let machine = stuck_machine();
    let pending = pending_doc(&machine);
    let entries = field(&pending, "pending").as_array().expect("array");
    assert_eq!(entries.len(), 1);
    assert_eq!(field(&entries[0], "verdict").as_str(), Some("blocked"));
    assert_eq!(
        field(&entries[0], "blocked_by").as_str(),
        Some("history-nonempty")
    );

    let evaluation = evaluate_doc(&machine, &ChangeRequest::pop("diagnose"));
    assert_eq!(field(&evaluation, "verdict").as_str(), Some("blocked"));
    assert_eq!(
        field(&evaluation, "blocked_by").as_str(),
        Some("history-nonempty")
    );
    let guards = field(&evaluation, "guards").as_array().expect("array");
    let failing = guards
        .iter()
        .find(|g| field(g, "name").as_str() == Some("history-nonempty"))
        .expect("the guard is present");
    assert_eq!(field(failing, "passed").as_bool(), Some(false));
    assert_eq!(field(failing, "observed").as_int(), Some(0));

    // A second blocked shape on the same machine: leaving a director
    // state the actor is not in.
    let exit = evaluate_doc(&machine, &ChangeRequest::exit_director("diagnose"));
    assert_eq!(
        field(&exit, "blocked_by").as_str(),
        Some("current-is-director")
    );
    let guards = field(&exit, "guards").as_array().expect("array");
    let failing = guards
        .iter()
        .find(|g| field(g, "name").as_str() == Some("current-is-director"))
        .expect("the guard is present");
    assert_eq!(field(failing, "observed").as_str(), Some("tpl-leash-idle"));
}

#[test]
fn dry_run_prediction_matches_the_real_commit() {
    let snapshot = Snapshot::from_machine(&midfight_machine());
    let text = snapshot.to_json();
    let restore = || {
        Snapshot::from_json(&text)
            .expect("parses")
            .to_machine(builtin_registry().expect("registry"))
            .expect("restores")
    };
    let inspected = restore();
    let request = ChangeRequest::push("tpl-engage", "re-engage after the stun");
    let before = state_hash(&inspected);
    let dry = dry_run_doc(&inspected, &request).expect("dry run");
    assert_eq!(state_hash(&inspected), before, "dry run mutated the source");
    let outcome = field(&dry, "outcome");
    assert_eq!(field(outcome, "applied").as_bool(), Some(true));
    let predicted = field(outcome, "state_hash_after")
        .as_str()
        .expect("hash string");
    let predicted = u64::from_str_radix(predicted, 16).expect("hex");
    assert_eq!(
        field(field(outcome, "current_after"), "name").as_str(),
        Some("tpl-engage")
    );

    let mut committed = restore();
    committed.request(request).expect("queue");
    committed.tick().expect("tick");
    assert_eq!(state_hash(&committed), predicted);
}

#[test]
fn boss_strategy_branch_point_is_diagnosed() {
    let snapshot = Snapshot::from_json(&fixture_text("boss.snapshot.json")).expect("boss parses");
    let machine = snapshot
        .to_machine(builtin_registry().expect("registry"))
        .expect("restores");
    let probe_value = json::parse(&fixture_text("boss-probe.json")).expect("probe parses");
    let probe = probe_from_value(&probe_value).expect("probe");
    let doc = strategy_doc(&snapshot, &machine, Some(&probe)).expect("strategy doc");

    let assignment = field(&doc, "assignment");
    assert_eq!(
        field(field(assignment, "hit"), "name").as_str(),
        Some("boss-hit")
    );
    assert_eq!(
        field(assignment, "selected_by").as_str(),
        Some("actor type: boss (MEC-5 boss-as-type selection)")
    );
    let probe_doc = field(&doc, "probe");
    let connection = field(probe_doc, "connection");
    assert_eq!(field(connection, "outcome").as_str(), Some("connected"));
    let resolution = field(probe_doc, "resolution");
    assert_eq!(field(resolution, "guarded").as_bool(), Some(true));
    assert_eq!(field(resolution, "hp_damage").as_int(), Some(0));
    // The branch point: through a guard, the boss strategy passes
    // 1/4 of the packet's poise; the default strategy passes 1/2.
    assert_eq!(field(resolution, "poise_damage").as_int(), Some(10));
    let counterfactual = field(probe_doc, "counterfactual");
    assert_eq!(
        field(counterfactual, "hit_strategy").as_str(),
        Some("default-hit")
    );
    assert_eq!(
        field(field(counterfactual, "resolution"), "poise_damage").as_int(),
        Some(20)
    );
}

#[test]
fn expiry_diagnosis_names_the_remaining_frames() {
    let doc = current_doc(&midfight_machine());
    let expiry = field(&doc, "expiry");
    assert_eq!(field(expiry, "duration_frames").as_int(), Some(30));
    assert_eq!(field(expiry, "frames_in_state").as_int(), Some(12));
    assert_eq!(field(expiry, "frames_remaining").as_int(), Some(18));
    assert_eq!(
        field(expiry, "expiry_target").as_str(),
        Some("tpl-leash-idle")
    );
    let guard = field(expiry, "guard");
    assert_eq!(field(guard, "name").as_str(), Some("duration-elapsed"));
    assert_eq!(field(guard, "passed").as_bool(), Some(false));
    assert_eq!(field(guard, "observed").as_int(), Some(12));
}

fn restore_err(snapshot: &Snapshot) -> actor_machine::InspectError {
    match snapshot.to_machine(builtin_registry().expect("registry")) {
        Ok(_) => panic!("restore must refuse"),
        Err(e) => e,
    }
}

#[test]
fn restore_refusals_name_the_defect() {
    // Unknown state, named verbatim.
    let mut snapshot = Snapshot::from_machine(&stuck_machine());
    snapshot.current.name = "tpl-nope".to_owned();
    let err = restore_err(&snapshot);
    assert_eq!(
        err.to_string(),
        "unknown state: 'tpl-nope' is not registered"
    );

    // Recorded kind disagrees with the registered unit.
    let mut snapshot = Snapshot::from_machine(&midfight_machine());
    snapshot.current.kind = Some(combat_data::templates::StateKind::Death);
    let err = restore_err(&snapshot);
    match err {
        actor_machine::InspectError::Machine(MachineError::KindMismatch { state }) => {
            assert_eq!(state, "tpl-short-stun");
        }
        other => panic!("expected KindMismatch, got {other}"),
    }

    // Wrong format id.
    let err = Snapshot::from_json("{\"format\":\"actor-snapshot/2\"}").expect_err("must refuse");
    assert!(err.to_string().contains("actor-snapshot/1"));
}

#[test]
fn trace_replay_and_hash_agree_with_the_machine() {
    let machine = demo_scenario().expect("scenario");
    let lines: Vec<String> = machine.trace().to_vec();
    let (name, _frame) = trace_final_state(&lines).expect("a final state");
    assert_eq!(name, machine.current().name);
    let doc = trace_file_doc(&lines, Some(machine.trace_hash()));
    assert_eq!(field(&doc, "hash_matches").as_bool(), Some(true));
    assert_eq!(
        field(&doc, "trace_hash").as_str(),
        Some(format!("{:016x}", machine.trace_hash()).as_str())
    );
}

#[test]
fn fork_isolation_holds() {
    let machine = midfight_machine();
    let before = state_hash(&machine);
    let mut fork = machine.fork();
    fork.request(ChangeRequest::replace("tpl-death", "fork only"))
        .expect("queue");
    fork.tick().expect("tick");
    assert_eq!(fork.current().name, "tpl-death");
    assert_eq!(state_hash(&machine), before);
    assert_eq!(machine.current().name, "tpl-short-stun");
}
