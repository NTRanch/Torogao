//! Adversarial tests: bounds, duplicates, and misuse the machine must
//! refuse rather than absorb.

use actor_machine::{
    builtin_registry, ActorMachine, ChangeRequest, DirectorUnit, MachineError, Registry,
    MAX_HISTORY, MAX_QUEUE,
};

fn machine() -> ActorMachine {
    ActorMachine::new(builtin_registry().expect("registry"), "tpl-leash-idle").expect("machine")
}

#[test]
fn empty_registry_is_refused() {
    let Err(err) = ActorMachine::new(Registry::new(), "tpl-leash-idle") else {
        panic!("an empty registry must be refused")
    };
    assert_eq!(err, MachineError::EmptyRegistry);
}

#[test]
fn unregistered_initial_state_is_refused_by_name() {
    let Err(err) = ActorMachine::new(builtin_registry().expect("registry"), "tpl-nowhere") else {
        panic!("an unregistered initial state must be refused")
    };
    assert_eq!(
        err,
        MachineError::UnknownState {
            state: "tpl-nowhere".to_owned()
        }
    );
}

#[test]
fn duplicate_registration_is_refused_by_name() {
    let mut registry = builtin_registry().expect("registry");
    let err = registry
        .register(Box::new(DirectorUnit))
        .expect_err("registering the director state twice must be refused");
    assert_eq!(
        err,
        MachineError::DuplicateState {
            state: actor_machine::DIRECTOR_STATE.to_owned()
        }
    );
}

#[test]
fn queue_overflow_is_refused() {
    let mut m = machine();
    for _ in 0..MAX_QUEUE {
        m.request(ChangeRequest::replace("tpl-engage", "fill"))
            .expect("queue accepts up to the bound");
    }
    let err = m
        .request(ChangeRequest::replace("tpl-engage", "one too many"))
        .expect_err("the queue bound must be enforced");
    assert_eq!(err, MachineError::QueueOverflow { max: MAX_QUEUE });
}

#[test]
fn history_overflow_is_refused() {
    let mut m = machine();
    for _ in 0..MAX_HISTORY {
        m.request(ChangeRequest::push("tpl-engage", "nest"))
            .expect("queue push");
        m.tick().expect("push applies");
    }
    assert_eq!(m.history().len(), MAX_HISTORY);
    m.request(ChangeRequest::push("tpl-engage", "one too many"))
        .expect("queue push");
    let err = m.tick().expect_err("the history bound must be enforced");
    assert_eq!(err, MachineError::HistoryOverflow { max: MAX_HISTORY });
}

#[test]
fn nested_director_entries_restore_in_lifo_order() {
    let mut m = machine();
    m.request(ChangeRequest::replace("tpl-engage", "close in"))
        .expect("queue");
    m.tick().expect("tick");
    m.enter_director_slaved().expect("outer scene");
    m.enter_director_slaved().expect("nested scene");
    assert_eq!(m.history().len(), 2);
    m.exit_director_slaved().expect("exit nested");
    // The inner entry preserved the director state itself.
    assert_eq!(m.current().name, actor_machine::DIRECTOR_STATE);
    m.exit_director_slaved().expect("exit outer");
    assert_eq!(m.current().name, "tpl-engage");
}

#[test]
fn expiry_with_no_registered_target_stays_put_and_says_so() {
    // A registry holding only short_stun: its expiry target (leash_idle)
    // is not registered, so the state must stay and the trace must say why.
    let library = combat_data::templates::parse_library(
        r#"{"format":"state-templates/1","templates":[{"id":"only-stun","kind":"short_stun","params":[{"name":"duration_frames","value":5}]}]}"#,
    )
    .expect("library parses");
    let registry = Registry::from_library(&library).expect("registry");
    let mut m = ActorMachine::new(registry, "only-stun").expect("machine");
    m.tick_n(5).expect("ticks");
    assert_eq!(m.current().name, "only-stun");
    assert!(m
        .trace_text()
        .contains("expire only-stun (no leash_idle state registered; stays)"));
}
