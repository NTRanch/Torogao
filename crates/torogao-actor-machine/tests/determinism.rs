//! Determinism gate: the demo scenario run twice in-process produces
//! byte-identical traces (the binary twin-run is gated in the record).

use actor_machine::demo_scenario;

#[test]
fn twin_run_traces_are_byte_identical() {
    let a = demo_scenario().expect("scenario A");
    let b = demo_scenario().expect("scenario B");
    assert_eq!(a.trace_text(), b.trace_text());
    assert_eq!(a.trace_hash(), b.trace_hash());
    assert_eq!(a.current().name, b.current().name);
    assert_eq!(a.frame(), b.frame());
}

#[test]
fn scenario_expiry_chain_and_director_restore_happened() {
    // Positive control for the twin-run above: the shared scenario must
    // actually contain the events the gate claims to compare — a trace
    // of nothing would twin-run identically too.
    let machine = demo_scenario().expect("scenario");
    let trace = machine.trace_text();
    for needle in [
        "push tpl-leash-idle -> tpl-engage",
        "pop tpl-engage -> tpl-leash-idle",
        "replace tpl-leash-idle -> tpl-short-stun",
        "expire tpl-short-stun -> tpl-leash-idle",
        "director enter (preserved tpl-leash-idle",
        "pop slaved_to_director -> tpl-leash-idle",
        "expire tpl-launched -> tpl-knocked-down",
        "expire tpl-knocked-down -> tpl-getting-up",
        "expire tpl-getting-up -> tpl-leash-idle",
    ] {
        assert!(
            trace.contains(needle),
            "trace is missing '{needle}':\n{trace}"
        );
    }
    assert_eq!(machine.current().name, "tpl-leash-idle");
    assert_eq!(machine.history().len(), 0);
}
