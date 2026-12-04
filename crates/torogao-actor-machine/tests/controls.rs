//! Planted controls: requests that MUST be refused, by name.

use actor_machine::{builtin_registry, ActorMachine, ChangeRequest, MachineError};

fn machine() -> ActorMachine {
    ActorMachine::new(builtin_registry().expect("registry"), "tpl-leash-idle").expect("machine")
}

#[test]
fn planted_change_request_to_unregistered_state_is_refused_by_name() {
    let mut m = machine();
    let err = m
        .request(ChangeRequest::replace(
            "tpl-does-not-exist",
            "planted control",
        ))
        .expect_err("an unregistered target must be refused");
    assert_eq!(
        err,
        MachineError::UnknownState {
            state: "tpl-does-not-exist".to_owned()
        }
    );
    assert!(err.to_string().contains("tpl-does-not-exist"));
    // The refused request never entered the queue.
    assert_eq!(m.pending_requests().len(), 0);
}

#[test]
fn planted_push_to_unregistered_state_is_refused_by_name() {
    let mut m = machine();
    let err = m
        .request(ChangeRequest::push("state/ghost", "planted control"))
        .expect_err("an unregistered push target must be refused");
    assert!(err.to_string().contains("state/ghost"));
    assert_eq!(m.pending_requests().len(), 0);
}

#[test]
fn planted_history_stack_underflow_is_refused() {
    let mut m = machine();
    // Immediate form: exiting the director state with nothing preserved.
    let err = m
        .exit_director_slaved()
        .expect_err("director exit outside the director state must be refused");
    assert_eq!(
        err,
        MachineError::NotSlaved {
            current: "tpl-leash-idle".to_owned()
        }
    );
    // Queued form: a pop with an empty history stack, refused at tick.
    m.request(ChangeRequest::pop("planted control"))
        .expect("pop requests queue without a target to validate");
    let err = m.tick().expect_err("pop on an empty stack must be refused");
    assert_eq!(err, MachineError::HistoryUnderflow);
    assert!(m.trace_text().contains("refused pop: history underflow"));
    // State is unchanged by the refused pop.
    assert_eq!(m.current().name, "tpl-leash-idle");
}

#[test]
fn planted_underflow_after_director_cycle_is_refused() {
    let mut m = machine();
    m.enter_director_slaved().expect("enter director");
    m.exit_director_slaved().expect("first exit restores");
    // The preserved state was consumed; a second exit must underflow /
    // refuse rather than invent a state.
    assert!(m.exit_director_slaved().is_err());
    assert_eq!(m.current().name, "tpl-leash-idle");
}
