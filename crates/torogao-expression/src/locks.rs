//! Mechanism (c), lock half: the bool and int expression locks.
//!
//! A lock makes a parameter gate every expression in a machine:
//!
//! - The **bool lock** first removes stale lock transitions from a
//!   previous application, then ensures every transition in the
//!   machine tree carries `IfNot {param}`.
//! - The **int lock** installs a priority guard — an any-state
//!   transition labelled `FEC Int Lock {param}`, ahead of all others,
//!   that returns to the default state whenever the parameter is
//!   greater than zero — and ensures `Equals {param} 0` on the
//!   default state's transitions and on every any-state transition
//!   that is not itself an `FEC `-labelled artefact.
//!
//! Both laws are idempotent: applying one twice yields the same
//! graph as applying it once. Both recurse into child machines.

use crate::model::{Condition, ConditionMode, MACHINE_DEPTH_MAX, StateMachine, Transition};

/// Labels of bool-lock artefacts start with this prefix.
pub const BOOL_LOCK_LABEL_PREFIX: &str = "FEC Lock ";
/// Labels of int-lock guards start with this prefix.
pub const INT_LOCK_LABEL_PREFIX: &str = "FEC Int Lock ";
/// Any label with this prefix marks an FEC artefact; the int lock's
/// `Equals 0` ensuring step skips transitions carrying one.
pub const FEC_LABEL_PREFIX: &str = "FEC ";

/// Apply the bool lock for `parameter` to a machine tree.
pub fn apply_bool_lock(machine: &mut StateMachine, parameter: &str) {
    let stale_label = format!("{BOOL_LOCK_LABEL_PREFIX}{parameter}");
    apply_bool_lock_at(machine, parameter, &stale_label, 0);
}

fn apply_bool_lock_at(
    machine: &mut StateMachine,
    parameter: &str,
    stale_label: &str,
    depth: usize,
) {
    if depth > MACHINE_DEPTH_MAX {
        return;
    }
    machine
        .any_state_transitions
        .retain(|t| t.label.as_deref() != Some(stale_label));
    for transition in &mut machine.any_state_transitions {
        ensure_condition(transition, Condition::if_not(parameter));
    }
    for transition in &mut machine.entry_transitions {
        ensure_condition(transition, Condition::if_not(parameter));
    }
    for transitions in &mut machine.state_transitions {
        for transition in transitions {
            ensure_condition(transition, Condition::if_not(parameter));
        }
    }
    for child in &mut machine.child_machines {
        apply_bool_lock_at(child, parameter, stale_label, depth + 1);
    }
}

/// Apply the int lock for `parameter` to a machine tree.
pub fn apply_int_lock(machine: &mut StateMachine, parameter: &str) {
    apply_int_lock_at(machine, parameter, 0);
}

fn apply_int_lock_at(machine: &mut StateMachine, parameter: &str, depth: usize) {
    if depth > MACHINE_DEPTH_MAX {
        return;
    }
    let label = format!("{INT_LOCK_LABEL_PREFIX}{parameter}");
    // Normalize the guard: drop any previous one, then insert the
    // canonical guard first — it outranks every other any-state
    // transition.
    machine
        .any_state_transitions
        .retain(|t| t.label.as_deref() != Some(label.as_str()));
    let guard = Transition {
        label: Some(label),
        destination_state: Some(machine.default_state),
        is_exit: false,
        conditions: vec![Condition::greater(parameter, 0.0)],
        duration_seconds: 0.0,
        has_exit_time: false,
        can_transition_to_self: false,
    };
    machine.any_state_transitions.insert(0, guard);
    // The default state's own transitions require the parameter at 0.
    if let Some(transitions) = machine.state_transitions.get_mut(machine.default_state) {
        for transition in transitions {
            ensure_condition(transition, Condition::equals(parameter, 0.0));
        }
    }
    // So does every any-state transition that is not an FEC artefact
    // (the guard itself is one, and keeps only its Greater condition).
    for transition in &mut machine.any_state_transitions {
        let is_fec_artefact = transition
            .label
            .as_deref()
            .is_some_and(|label| label.starts_with(FEC_LABEL_PREFIX));
        if !is_fec_artefact {
            ensure_condition(transition, Condition::equals(parameter, 0.0));
        }
    }
    for child in &mut machine.child_machines {
        apply_int_lock_at(child, parameter, depth + 1);
    }
}

/// Add a condition to a transition unless an equivalent one — same
/// mode, same parameter — is already present. This is what makes
/// both lock laws idempotent.
fn ensure_condition(transition: &mut Transition, condition: Condition) {
    let present = transition
        .conditions
        .iter()
        .any(|c| c.mode == condition.mode && c.parameter == condition.parameter);
    if !present {
        transition.conditions.push(condition);
    }
}

/// Whether a transition carries a condition with this mode on this
/// parameter (the lock laws' own postcondition, exposed for callers
/// and tests).
pub fn has_condition(transition: &Transition, mode: ConditionMode, parameter: &str) -> bool {
    transition
        .conditions
        .iter()
        .any(|c| c.mode == mode && c.parameter == parameter)
}
