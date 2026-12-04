//! Template conformance: every one of the 13 built-in
//! `state-templates/1` templates instantiates as a machine state and
//! ticks. Counts are mechanical — the template list comes from the
//! tranche-1 crate's own parser, not from this crate's tally.

use actor_machine::{builtin_registry, ActorMachine};
use combat_data::templates::StateKind;

#[test]
fn builtin_library_has_13_templates() {
    let library = combat_data::builtin_library().expect("built-in library parses");
    assert_eq!(library.templates.len(), 13);
    assert_eq!(StateKind::ALL.len(), 13);
    for kind in StateKind::ALL {
        assert!(
            library.templates.iter().any(|t| t.kind == kind),
            "built-in library is missing kind {}",
            kind.as_str()
        );
    }
}

#[test]
fn every_template_instantiates_and_ticks() {
    let library = combat_data::builtin_library().expect("built-in library parses");
    let mut ticked = 0usize;
    for template in &library.templates {
        let mut machine = ActorMachine::new(builtin_registry().expect("registry"), &template.id)
            .unwrap_or_else(|e| panic!("template {} must instantiate: {e}", template.id));
        assert_eq!(machine.current().name, template.id);
        assert_eq!(machine.current().kind, Some(template.kind));
        machine
            .tick_n(120)
            .unwrap_or_else(|e| panic!("template {} must tick: {e}", template.id));
        assert_eq!(machine.frame(), 120);
        ticked += 1;
    }
    assert_eq!(ticked, 13);
}

#[test]
fn registry_carries_all_templates_plus_director_state() {
    let registry = builtin_registry().expect("registry");
    let names = registry.names();
    // 13 templates + the machine-native director-slaved state.
    assert_eq!(names.len(), 14);
    assert!(names.contains(&actor_machine::DIRECTOR_STATE));
}
