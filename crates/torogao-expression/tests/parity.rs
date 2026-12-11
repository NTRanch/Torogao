//! The parity battery for the DFEC adaptation: hand-derived fixtures
//! for every mechanism, per the commission. Expected values in this
//! file are computed from the spec's constants by hand (closed forms
//! and literal spot values), never from the implementation's output.

use torogao_expression::ExpressionError;
use torogao_expression::locks::{apply_bool_lock, apply_int_lock, has_condition};
use torogao_expression::matrix::{
    GENERATED_TRANSITION_DURATION_SECONDS, GestureMatrix, generate_gesture_layer,
    import_gesture_matrix, mirror_autofix,
};
use torogao_expression::menu::{
    AddOutcome, add_or_update_toggle, add_or_update_toggle_distinct, approximately,
};
use torogao_expression::model::{
    AnimationClip, BlendChild, BlendTree, BlendTreeKind, Condition, ConditionMode, Control,
    ControlKind, Controller, Layer, Menu, Motion, Parameter, ParameterKind, State, StateMachine,
    Transition,
};
use torogao_expression::thumbnail::{
    ProjectedVertex, affected_rect, rasterize_mask, shade_factor, shape_weights,
    thumbnail_cache_key,
};

const EPS: f64 = 1e-12;

fn clip(name: &str, bindings: u32) -> AnimationClip {
    AnimationClip {
        name: name.to_string(),
        blendshape_bindings: bindings,
    }
}

fn motion_clip(name: &str, bindings: u32) -> Motion {
    Motion::Clip(clip(name, bindings))
}

fn state(name: &str, motion: Option<Motion>) -> State {
    State {
        name: name.to_string(),
        position: [0.0, 0.0],
        motion,
    }
}

fn transition(destination: usize, conditions: Vec<Condition>) -> Transition {
    let mut transition = Transition::to_state(destination);
    transition.conditions = conditions;
    transition
}

fn equals(parameter: &str, value: f64) -> Condition {
    Condition::equals(parameter, value)
}

// ---------------------------------------------------------------------
// Mechanism (a): thumbnail masks.
// ---------------------------------------------------------------------

/// The 8x8 rasterizer fixture: one drawn triangle, three skipped
/// triangles (behind-camera corner, out-of-range index, zero area),
/// weights 0.5 / 0 / 0.3 on the drawn corners.
fn raster_fixture() -> (Vec<ProjectedVertex>, Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let projected = vec![
        ProjectedVertex {
            x: 0.5,
            y: 0.5,
            z: 1.0,
        },
        ProjectedVertex {
            x: 7.5,
            y: 0.5,
            z: 1.0,
        },
        ProjectedVertex {
            x: 0.5,
            y: 7.5,
            z: 1.0,
        },
        ProjectedVertex {
            x: 7.5,
            y: 7.5,
            z: -1.0,
        },
        ProjectedVertex {
            x: 9.5,
            y: 0.5,
            z: 1.0,
        },
    ];
    let deltas = vec![
        [0.05, 0.0, 0.0],
        [0.003, 0.004, 0.0], // magnitude 0.005: below the raw cutoff
        [0.0, 0.03, 0.0],
        [0.5, 0.0, 0.0], // the maximum: sets the weight scale
        [0.004, 0.0, 0.0],
    ];
    let triangles = vec![[0, 1, 2], [1, 2, 3], [0, 1, 9], [0, 0, 2]];
    (projected, deltas, triangles)
}

#[test]
fn weights_follow_the_spec_constants() {
    let (_, deltas, _) = raster_fixture();
    let weights = shape_weights(&deltas);
    // scale = 0.2 * 0.5 = 0.1; raw 0.005 and 0.004 fall under the
    // 0.01 raw cutoff and zero out.
    let expected = [0.5, 0.0, 0.3, 1.0, 0.0];
    assert_eq!(weights.len(), expected.len());
    for (actual, want) in weights.iter().zip(expected) {
        assert!((actual - want).abs() < EPS, "weight {actual} != {want}");
    }
    assert!(shape_weights(&[]).is_empty());
    assert_eq!(shape_weights(&[[0.0, 0.0, 0.0]]), vec![0.0]);
}

#[test]
fn rasterizer_matches_the_hand_derived_grid() {
    let (projected, deltas, triangles) = raster_fixture();
    let weights = shape_weights(&deltas);
    let mask = rasterize_mask(8, 8, &projected, &weights, &triangles).expect("rasterize");
    assert_eq!(mask.len(), 64);
    // Closed form for the drawn triangle: at pixel (x, y) the
    // barycentric coordinates are (1 - x/7 - y/7, x/7, y/7) inside
    // x + y <= 7, and the corner weights are (0.5, 0, 0.3).
    for py in 0..8usize {
        for px in 0..8usize {
            let expected = if px + py <= 7 {
                0.5 * (1.0 - px as f64 / 7.0 - py as f64 / 7.0) + 0.3 * (py as f64 / 7.0)
            } else {
                0.0
            };
            let actual = mask[py * 8 + px];
            assert!(
                (actual - expected).abs() < EPS,
                "pixel ({px}, {py}): {actual} != {expected}"
            );
        }
    }
    // Literal spot values.
    assert!((mask[0] - 0.5).abs() < EPS); // (0, 0)
    assert!((mask[56] - 0.3).abs() < EPS); // (0, 7)
    assert!((mask[27] - 0.2).abs() < EPS); // (3, 3)
    assert!((mask[14] - 0.3 / 7.0).abs() < EPS); // (6, 1)
}

#[test]
fn rasterizer_rejects_mismatched_inputs() {
    let (projected, _, triangles) = raster_fixture();
    let short = vec![0.0; projected.len() - 1];
    assert!(rasterize_mask(8, 8, &projected, &short, &triangles).is_err());
}

#[test]
fn shade_factor_matches_hand_values() {
    assert!((shade_factor(0.0) - 0.25).abs() < EPS);
    assert!((shade_factor(1.0) - 1.0).abs() < EPS);
    assert!((shade_factor(0.5) - 0.625).abs() < EPS);
    assert!((shade_factor(-1.0) - 0.25).abs() < EPS); // clamped
}

#[test]
fn affected_rect_uses_the_one_percent_threshold() {
    let (projected, deltas, _) = raster_fixture();
    // Threshold = 0.01 * 0.5 = 0.005. Vertex 4 (magnitude 0.004, the
    // unique x extreme at 9.5) is excluded; the rect spans the rest.
    let rect = affected_rect(&projected, &deltas).expect("rect");
    assert_eq!(rect, ([0.5, 0.5], [7.5, 7.5]));
    // Boundary: a magnitude exactly at the threshold is included.
    let projected = vec![
        ProjectedVertex {
            x: 2.0,
            y: 3.0,
            z: 1.0,
        },
        ProjectedVertex {
            x: 5.0,
            y: 6.0,
            z: 1.0,
        },
    ];
    let deltas = vec![[0.005, 0.0, 0.0], [0.5, 0.0, 0.0]];
    assert_eq!(
        affected_rect(&projected, &deltas),
        Some(([2.0, 3.0], [5.0, 6.0]))
    );
    // A zero-delta shape has no affected rect.
    assert_eq!(affected_rect(&projected, &[[0.0; 3], [0.0; 3]]), None);
}

#[test]
fn cache_key_is_stable_and_sensitive() {
    let key = thumbnail_cache_key("mask", 256, 256, "mesh-1", 3, "Smile");
    assert_eq!(
        key,
        thumbnail_cache_key("mask", 256, 256, "mesh-1", 3, "Smile")
    );
    assert_eq!(key.len(), 64);
    assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(
        key,
        thumbnail_cache_key("mask", 256, 256, "mesh-1", 3, "Frown")
    );
    assert_ne!(
        key,
        thumbnail_cache_key("rect", 256, 256, "mesh-1", 3, "Smile")
    );
}

// ---------------------------------------------------------------------
// Mechanism (b): the gesture matrix.
// ---------------------------------------------------------------------

/// The import fixture machine, exercising every import branch:
/// default seeding, any-state first-wins, the bindings gate, a
/// single-axis transition, 1D descent on both axes, a nested 2D tree,
/// entry transitions, round-half-to-even, and a child machine.
fn import_fixture_machine() -> StateMachine {
    let mut machine = StateMachine::new("FX");
    machine.add_state(state("Default", Some(motion_clip("DefaultPose", 2))));
    machine.add_state(state("FistOpenState", Some(motion_clip("FistOpen", 1))));
    machine.add_state(state("SecondState", Some(motion_clip("Second", 1))));
    machine.add_state(state("NoBindState", Some(motion_clip("NoBind", 0))));
    machine.add_state(state("EntryState", Some(motion_clip("EntryClip", 3))));
    let column_tree = BlendTree {
        name: "ByLeft".to_string(),
        kind: BlendTreeKind::Simple1d,
        blend_parameter: "GestureLeft".to_string(),
        blend_parameter_y: None,
        children: vec![
            BlendChild {
                motion: motion_clip("L0Clip", 1),
                threshold: 0.0,
                position: [0.0, 0.0],
            },
            BlendChild {
                motion: motion_clip("L2Clip", 1),
                threshold: 2.0,
                position: [0.0, 0.0],
            },
            BlendChild {
                motion: motion_clip("L5Clip", 0),
                threshold: 5.0,
                position: [0.0, 0.0],
            },
        ],
    };
    machine.add_state(state(
        "ColumnTreeState",
        Some(Motion::BlendTree(Box::new(column_tree))),
    ));
    let nested_2d = BlendTree {
        name: "Nested".to_string(),
        kind: BlendTreeKind::FreeformCartesian2d,
        blend_parameter: "GestureRight".to_string(),
        blend_parameter_y: Some("GestureLeft".to_string()),
        children: vec![
            BlendChild {
                motion: motion_clip("NestedDeep", 1),
                threshold: 0.0,
                position: [5.0, 6.0],
            },
            BlendChild {
                motion: motion_clip("NestedShadowed", 1),
                threshold: 0.0,
                position: [2.0, 6.0],
            },
        ],
    };
    let row_tree = BlendTree {
        name: "ByRight".to_string(),
        kind: BlendTreeKind::Simple1d,
        blend_parameter: "GestureRight".to_string(),
        blend_parameter_y: None,
        children: vec![
            BlendChild {
                motion: motion_clip("RowA", 1),
                threshold: 0.0,
                position: [0.0, 0.0],
            },
            BlendChild {
                motion: Motion::BlendTree(Box::new(nested_2d)),
                threshold: 4.0,
                position: [0.0, 0.0],
            },
        ],
    };
    machine.add_state(state(
        "RowTreeState",
        Some(Motion::BlendTree(Box::new(row_tree))),
    ));
    machine.add_state(state("RoundedState", Some(motion_clip("RoundedClip", 1))));
    machine.default_state = 0;

    machine.any_state_transitions = vec![
        transition(
            1,
            vec![equals("GestureLeft", 1.0), equals("GestureRight", 2.0)],
        ),
        // Same cell, later: first wins, this one must not land.
        transition(
            2,
            vec![equals("GestureLeft", 1.0), equals("GestureRight", 2.0)],
        ),
    ];
    machine.state_transitions[0] = vec![transition(
        3,
        vec![equals("GestureLeft", 3.0), equals("GestureRight", 3.0)],
    )];
    machine.state_transitions[1] = vec![transition(2, vec![equals("GestureLeft", 2.0)])];
    machine.state_transitions[2] = vec![transition(5, vec![equals("GestureRight", 5.0)])];
    machine.state_transitions[3] = vec![transition(6, vec![equals("GestureLeft", 6.0)])];
    machine.entry_transitions = vec![
        transition(
            4,
            vec![equals("GestureLeft", 4.0), equals("GestureRight", 4.0)],
        ),
        // Round-half-to-even: 2.5 -> 2, 0.5 -> 0.
        transition(
            7,
            vec![equals("GestureLeft", 2.5), equals("GestureRight", 0.5)],
        ),
    ];

    let mut child = StateMachine::new("Child");
    child.add_state(state("ChildDefault", Some(motion_clip("ChildDefault", 1))));
    child.add_state(state("ChildClipState", Some(motion_clip("ChildClip", 1))));
    child.any_state_transitions = vec![transition(
        1,
        vec![equals("GestureLeft", 7.0), equals("GestureRight", 7.0)],
    )];
    machine.child_machines.push(child);
    machine
}

#[test]
fn import_fills_exactly_the_expected_cells() {
    let matrix = import_gesture_matrix(&import_fixture_machine()).expect("import");
    let mut expected = GestureMatrix::new();
    let fills: [(usize, usize, &str); 15] = [
        (0, 0, "DefaultPose"),
        (1, 2, "FistOpen"),
        (4, 4, "EntryClip"),
        (2, 0, "RoundedClip"),
        (0, 5, "L0Clip"),
        (1, 5, "L0Clip"),
        (2, 5, "L2Clip"),
        (3, 5, "L2Clip"),
        (4, 5, "L2Clip"),
        (6, 0, "RowA"),
        (6, 1, "RowA"),
        (6, 2, "RowA"),
        (6, 3, "RowA"),
        (6, 5, "NestedDeep"),
        (7, 7, "ChildClip"),
    ];
    for (left, right, name) in fills {
        expected.cells[left][right] = Some(name.to_string());
    }
    // Cell-by-cell over the whole grid: every expected fill, and
    // every other cell empty (the bindings gate held at (3, 3) and
    // down the L5 column; first-wins held at (1, 2) and (0, 0)).
    for left in 0..8 {
        for right in 0..8 {
            assert_eq!(
                matrix.get(left, right),
                expected.get(left, right),
                "cell ({left}, {right})"
            );
        }
    }
}

#[test]
fn mirror_autofix_applies_the_non_default_test() {
    let mut matrix = GestureMatrix::new();
    matrix.cells[0][0] = Some("DefaultPose".to_string());
    matrix.cells[1][2] = Some("FistOpen".to_string());
    matrix.cells[5][0] = Some("DefaultPose".to_string()); // default content
    matrix.cells[3][4] = Some("Wave".to_string());
    matrix.cells[4][3] = Some("WaveBack".to_string()); // both sides filled
    matrix.cells[6][6] = Some("Diag".to_string());
    mirror_autofix(&mut matrix);
    assert_eq!(matrix.get(2, 1), Some("FistOpen")); // copied across
    assert_eq!(matrix.get(0, 5), None); // default content: no copy
    assert_eq!(matrix.get(3, 4), Some("Wave")); // untouched pair
    assert_eq!(matrix.get(4, 3), Some("WaveBack"));
    assert_eq!(matrix.get(6, 6), Some("Diag")); // diagonal untouched
}

fn generation_matrix() -> GestureMatrix {
    let mut matrix = GestureMatrix::new();
    matrix.cells[0][0] = Some("DefaultPose".to_string());
    matrix.cells[1][2] = Some("FistOpen".to_string());
    matrix
}

#[test]
fn generation_builds_the_spec_layer() {
    let mut controller = Controller {
        name: "FX".to_string(),
        parameters: vec![Parameter {
            name: "GestureRight".to_string(),
            kind: ParameterKind::Int,
        }],
        layers: vec![Layer {
            name: "Facial Gesture Matrix".to_string(),
            state_machine: StateMachine::new("Taken"),
        }],
    };
    let matrix = generation_matrix();
    let layer_name = generate_gesture_layer(&mut controller, &matrix).expect("generate");
    assert_eq!(layer_name, "Facial Gesture Matrix 2");
    // GestureLeft was ensured as Int; GestureRight already was.
    assert_eq!(controller.parameters.len(), 2);
    assert_eq!(
        controller.parameter("GestureLeft").map(|p| p.kind),
        Some(ParameterKind::Int)
    );
    let machine = &controller.layers[1].state_machine;
    assert_eq!(machine.states.len(), 64);
    assert_eq!(machine.default_state, 0);
    assert_eq!(machine.states[0].name, "L0 R0 - Neutral x Neutral");
    assert_eq!(machine.states[0].position, [0.0, 0.0]);
    assert_eq!(machine.states[10].name, "L1 R2 - Fist x HandOpen");
    assert_eq!(machine.states[10].position, [500.0, 85.0]);
    assert_eq!(machine.states[63].name, "L7 R7 - ThumbsUp x ThumbsUp");
    assert_eq!(machine.states[63].position, [1750.0, 595.0]);
    assert_eq!(machine.states[63].motion, None);
    assert_eq!(machine.any_state_transitions.len(), 64);
    let t = &machine.any_state_transitions[10];
    assert_eq!(t.destination_state, Some(10));
    assert_eq!(
        t.conditions,
        vec![equals("GestureLeft", 1.0), equals("GestureRight", 2.0)]
    );
    assert_eq!(t.duration_seconds, GENERATED_TRANSITION_DURATION_SECONDS);
    assert!(!t.has_exit_time);
    assert!(!t.can_transition_to_self);
    // Round-trip: importing the generated layer reproduces the matrix.
    let round_tripped = import_gesture_matrix(machine).expect("re-import");
    assert_eq!(round_tripped, matrix);
}

#[test]
fn generation_is_deterministic_and_refuses_type_mismatch() {
    let build = || {
        let mut controller = Controller {
            name: "FX".to_string(),
            parameters: Vec::new(),
            layers: Vec::new(),
        };
        generate_gesture_layer(&mut controller, &generation_matrix()).expect("generate");
        serde_json::to_string(&controller).expect("serialize")
    };
    assert_eq!(build(), build()); // twin-run byte-identity (D-1397)

    let mut controller = Controller {
        name: "FX".to_string(),
        parameters: vec![Parameter {
            name: "GestureLeft".to_string(),
            kind: ParameterKind::Float,
        }],
        layers: Vec::new(),
    };
    let result = generate_gesture_layer(&mut controller, &generation_matrix());
    assert!(matches!(
        result,
        Err(ExpressionError::ParameterTypeMismatch { .. })
    ));
    // The refusal left the controller unchanged.
    assert_eq!(controller.parameters.len(), 1);
    assert!(controller.layers.is_empty());
}

// ---------------------------------------------------------------------
// Mechanism (c): menus and locks.
// ---------------------------------------------------------------------

fn toggle(name: &str, value: f64) -> Control {
    Control {
        name: name.to_string(),
        kind: ControlKind::Toggle,
        parameter: Some("P".to_string()),
        value,
        sub_menu: None,
    }
}

fn full_root_menu() -> Menu {
    Menu {
        name: "Root".to_string(),
        controls: (0..8).map(|i| toggle(&format!("c{i}"), i as f64)).collect(),
    }
}

fn overflow_of(menu: &Menu) -> &Menu {
    menu.controls
        .iter()
        .find_map(|c| c.sub_menu.as_deref())
        .expect("an overflow menu exists")
}

#[test]
fn menu_update_then_overflow_law() {
    let mut menu = full_root_menu();
    // Update in place: no overflow is created for an existing name.
    let outcome = add_or_update_toggle(&mut menu, "c3", "NewParam", 9.0).expect("update");
    assert_eq!(outcome, AddOutcome::Updated);
    assert_eq!(menu.controls.len(), 8);
    assert_eq!(menu.controls[3].parameter.as_deref(), Some("NewParam"));
    assert_eq!(menu.controls[3].value, 9.0);
    assert!(menu.controls.iter().all(|c| c.sub_menu.is_none()));

    // A new toggle on a full menu: the last control is evicted into
    // a fresh overflow menu, a link takes its slot, the toggle lands
    // in the overflow.
    let outcome = add_or_update_toggle(&mut menu, "NewToggle", "P", 1.0).expect("overflow");
    assert_eq!(outcome, AddOutcome::AddedViaOverflow);
    assert_eq!(menu.controls.len(), 8);
    assert_eq!(menu.controls[7].name, "More expressions");
    assert_eq!(menu.controls[7].kind, ControlKind::SubMenu);
    let overflow = overflow_of(&menu);
    assert_eq!(overflow.name, "Root - FEC Overflow");
    let names: Vec<&str> = overflow.controls.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["c7", "NewToggle"]);

    // The next new toggle reuses the existing overflow menu.
    let outcome = add_or_update_toggle(&mut menu, "Another", "P", 2.0).expect("overflow 2");
    assert_eq!(outcome, AddOutcome::AddedViaOverflow);
    let names: Vec<&str> = overflow_of(&menu)
        .controls
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, ["c7", "NewToggle", "Another"]);

    // Tree-wide find reaches inside the overflow menu.
    let outcome = add_or_update_toggle(&mut menu, "NewToggle", "P2", 5.0).expect("nested update");
    assert_eq!(outcome, AddOutcome::Updated);
    assert_eq!(
        overflow_of(&menu).controls[1].parameter.as_deref(),
        Some("P2")
    );
    assert_eq!(overflow_of(&menu).controls[1].value, 5.0);
}

#[test]
fn menu_distinct_variant_distinguishes_by_value() {
    assert!(approximately(1.0, 1.0 + 5e-7));
    assert!(!approximately(1.0, 1.1));
    assert!(approximately(0.0, 0.0));
    let mut menu = Menu {
        name: "M".to_string(),
        controls: vec![toggle("Dup", 1.0), toggle("Dup", 2.0)],
    };
    let outcome =
        add_or_update_toggle_distinct(&mut menu, "Dup", "PX", 2.0).expect("distinct update");
    assert_eq!(outcome, AddOutcome::Updated);
    assert_eq!(menu.controls[0].value, 1.0); // the value-1 twin is untouched
    assert_eq!(menu.controls[1].parameter.as_deref(), Some("PX"));
    // The plain variant takes the first name match.
    let outcome = add_or_update_toggle(&mut menu, "Dup", "PY", 7.0).expect("plain update");
    assert_eq!(outcome, AddOutcome::Updated);
    assert_eq!(menu.controls[0].value, 7.0);
}

#[test]
fn menu_capacity_law_holds_under_deep_fill() {
    let mut menu = Menu {
        name: "Deep".to_string(),
        controls: Vec::new(),
    };
    for i in 0..20 {
        add_or_update_toggle(&mut menu, &format!("T{i}"), "P", i as f64).expect("fill");
    }
    fn audit(menu: &Menu, toggles: &mut Vec<String>) {
        assert!(menu.controls.len() <= 8, "menu {} over capacity", menu.name);
        for control in &menu.controls {
            if control.kind == ControlKind::Toggle {
                toggles.push(control.name.clone());
            }
            if let Some(sub) = &control.sub_menu {
                audit(sub, toggles);
            }
        }
    }
    let mut toggles = Vec::new();
    audit(&menu, &mut toggles);
    toggles.sort();
    let mut expected: Vec<String> = (0..20).map(|i| format!("T{i}")).collect();
    expected.sort();
    assert_eq!(toggles, expected);
}

/// A machine with every transition class represented, a stale bool
/// lock artefact, and a child machine.
fn lock_fixture_machine() -> StateMachine {
    let mut machine = StateMachine::new("FX");
    machine.add_state(state("S0", None));
    machine.add_state(state("S1", None));
    machine.default_state = 0;
    let mut from_default = Transition::to_state(1);
    from_default.conditions = vec![Condition::greater("X", 0.5)];
    machine.state_transitions[0] = vec![from_default];
    machine.state_transitions[1] = vec![Transition::to_state(0)];
    let mut stale = Transition::to_state(1);
    stale.label = Some("FEC Lock Param".to_string());
    machine.any_state_transitions = vec![stale, Transition::to_state(1)];
    machine.entry_transitions = vec![Transition::to_state(0)];
    let mut child = StateMachine::new("Child");
    child.add_state(state("C0", None));
    child.state_transitions[0] = vec![Transition::to_state(0)];
    child.any_state_transitions = vec![Transition::to_state(0)];
    machine.child_machines.push(child);
    machine
}

fn all_transitions(machine: &StateMachine) -> Vec<&Transition> {
    let mut out: Vec<&Transition> = Vec::new();
    out.extend(&machine.any_state_transitions);
    out.extend(&machine.entry_transitions);
    for transitions in &machine.state_transitions {
        out.extend(transitions);
    }
    for child in &machine.child_machines {
        out.extend(all_transitions(child));
    }
    out
}

#[test]
fn bool_lock_marks_everything_and_is_idempotent() {
    let mut machine = lock_fixture_machine();
    apply_bool_lock(&mut machine, "Param");
    // The stale artefact is gone from the parent machine.
    assert_eq!(machine.any_state_transitions.len(), 1);
    for transition in all_transitions(&machine) {
        assert!(
            has_condition(transition, ConditionMode::IfNot, "Param"),
            "a transition lacks the bool-lock mark"
        );
    }
    let once = serde_json::to_string(&machine).expect("serialize");
    apply_bool_lock(&mut machine, "Param");
    assert_eq!(serde_json::to_string(&machine).expect("serialize"), once);
}

#[test]
fn int_lock_installs_the_guard_and_marks_the_right_transitions() {
    let mut machine = lock_fixture_machine();
    apply_int_lock(&mut machine, "Level");
    let guard = &machine.any_state_transitions[0];
    assert_eq!(guard.label.as_deref(), Some("FEC Int Lock Level"));
    assert_eq!(guard.destination_state, Some(0)); // the default state
    assert_eq!(guard.conditions, vec![Condition::greater("Level", 0.0)]);
    assert_eq!(guard.duration_seconds, 0.0);
    assert!(
        !has_condition(guard, ConditionMode::Equals, "Level"),
        "the guard keeps only its Greater condition"
    );
    // The FEC-labelled stale transition is not marked; the plain
    // any-state transition is.
    let stale = machine
        .any_state_transitions
        .iter()
        .find(|t| t.label.as_deref() == Some("FEC Lock Param"))
        .expect("stale transition still present");
    assert!(!has_condition(stale, ConditionMode::Equals, "Level"));
    let plain = machine
        .any_state_transitions
        .iter()
        .find(|t| t.label.is_none())
        .expect("plain transition still present");
    assert!(has_condition(plain, ConditionMode::Equals, "Level"));
    // Default state's transitions are marked; other states' are not.
    assert!(has_condition(
        &machine.state_transitions[0][0],
        ConditionMode::Equals,
        "Level"
    ));
    assert!(!has_condition(
        &machine.state_transitions[1][0],
        ConditionMode::Equals,
        "Level"
    ));
    // The child machine got its own guard and marks.
    let child = &machine.child_machines[0];
    assert_eq!(
        child.any_state_transitions[0].label.as_deref(),
        Some("FEC Int Lock Level")
    );
    assert!(has_condition(
        &child.state_transitions[0][0],
        ConditionMode::Equals,
        "Level"
    ));
    // Idempotent, with exactly one guard.
    let once = serde_json::to_string(&machine).expect("serialize");
    apply_int_lock(&mut machine, "Level");
    assert_eq!(serde_json::to_string(&machine).expect("serialize"), once);
    let guards = machine
        .any_state_transitions
        .iter()
        .filter(|t| t.label.as_deref() == Some("FEC Int Lock Level"))
        .count();
    assert_eq!(guards, 1);
}

// ---------------------------------------------------------------------
// Determinism of the composed model (D-1397).
// ---------------------------------------------------------------------

#[test]
fn composed_controller_serializes_byte_identically() {
    let mut controller = Controller {
        name: "FX".to_string(),
        parameters: Vec::new(),
        layers: Vec::new(),
    };
    generate_gesture_layer(&mut controller, &generation_matrix()).expect("generate");
    apply_bool_lock(&mut controller.layers[0].state_machine, "Locked");
    apply_int_lock(&mut controller.layers[0].state_machine, "Level");
    let first = serde_json::to_string(&controller).expect("serialize");
    let second = serde_json::to_string(&controller).expect("serialize again");
    assert_eq!(first, second);
    let parsed: Controller = serde_json::from_str(&first).expect("parse");
    assert_eq!(serde_json::to_string(&parsed).expect("re-serialize"), first);
}
