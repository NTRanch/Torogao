//! Mechanism (b): the 8x8 gesture matrix.
//!
//! A matrix maps each (GestureLeft, GestureRight) value pair to the
//! clip that plays for it. Three operations, per the behavioural
//! spec of record (RUN2-DAYZUKE-DECOMPILE-CENSUS-20261210.md):
//!
//! - **Import** walks an existing state machine — default state
//!   first, then any-state, per-state, and entry transitions, child
//!   machines recursing — and fills cells from the clips it finds,
//!   descending blend trees for the axis a transition does not pin.
//!   Only empty cells are filled (first wins), and only clips with
//!   blendshape bindings land.
//! - **Mirror autofix** repairs a one-sided pair by copying the
//!   filled side across, unless the filled side merely holds the
//!   default cell's content (the non-default test).
//! - **Generation** builds a fresh layer from a matrix: 64 states on
//!   the spec's grid, one any-state transition per cell, the gesture
//!   parameters ensured `Int`, and a unique layer name.

use crate::error::{ExpressionError, Result};
use crate::model::{
    AnimationClip, BLEND_DEPTH_MAX, Condition, ConditionMode, Controller, Layer, MACHINE_DEPTH_MAX,
    Motion, Parameter, ParameterKind, State, StateMachine, Transition,
};

/// The left-gesture parameter's canonical name.
pub const GESTURE_LEFT_PARAMETER: &str = "GestureLeft";
/// The right-gesture parameter's canonical name.
pub const GESTURE_RIGHT_PARAMETER: &str = "GestureRight";
/// Gesture values run 0..=7 on each hand: the matrix is 8 by 8.
pub const GESTURE_COUNT: usize = 8;
/// Canonical gesture names by value, used in generated state names.
pub const GESTURE_NAMES: [&str; GESTURE_COUNT] = [
    "Neutral",
    "Fist",
    "HandOpen",
    "Fingerpoint",
    "Victory",
    "RockNRoll",
    "HandGun",
    "ThumbsUp",
];
/// The generated layer's base name; collisions take ` 2`, ` 3`, ...
pub const GENERATED_LAYER_NAME: &str = "Facial Gesture Matrix";
/// Generated states sit at x = right * this many grid units.
pub const STATE_X_PER_RIGHT: f64 = 250.0;
/// Generated states sit at y = left * this many grid units.
pub const STATE_Y_PER_LEFT: f64 = 85.0;
/// The fixed duration, in seconds, of generated transitions. The
/// banked spec fixes that the duration is a single constant without
/// banking its value; 0.1 s is this model's choice, named here.
pub const GENERATED_TRANSITION_DURATION_SECONDS: f64 = 0.1;

/// An 8x8 gesture matrix: `cells[left][right]` holds the name of the
/// clip that plays for that gesture pair, or `None`. A cell only ever
/// holds a clip that carries blendshape bindings — the import gate is
/// what puts names here — so generation may safely re-emit them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GestureMatrix {
    /// The cells, indexed `[left][right]`.
    pub cells: [[Option<String>; GESTURE_COUNT]; GESTURE_COUNT],
}

impl GestureMatrix {
    /// An empty matrix.
    pub fn new() -> Self {
        GestureMatrix::default()
    }

    /// The clip at one cell, if any.
    pub fn get(&self, left: usize, right: usize) -> Option<&str> {
        self.cells
            .get(left)
            .and_then(|row| row.get(right))
            .and_then(|cell| cell.as_deref())
    }

    /// Fill a cell only if it is empty; returns whether it filled.
    fn fill(&mut self, left: usize, right: usize, clip_name: &str) -> bool {
        let cell = &mut self.cells[left][right];
        if cell.is_none() {
            *cell = Some(clip_name.to_string());
            true
        } else {
            false
        }
    }
}

/// A gesture value from a condition threshold: round-half-to-even,
/// accepted only inside 0..=7.
fn gesture_index(value: f64) -> Option<usize> {
    if !value.is_finite() {
        return None;
    }
    let rounded = value.round_ties_even();
    if (0.0..=(GESTURE_COUNT - 1) as f64).contains(&rounded) {
        Some(rounded as usize)
    } else {
        None
    }
}

/// What a transition's conditions say about one gesture axis:
/// `(mentioned, value)` — unmentioned, mentioned with a usable
/// value, or mentioned with an unusable one (which voids the
/// transition's contribution entirely).
fn axis_evidence(conditions: &[Condition], parameter: &str) -> (bool, Option<usize>) {
    let mut evidence = (false, None);
    for condition in conditions {
        if condition.mode == ConditionMode::Equals && condition.parameter == parameter {
            evidence = (true, gesture_index(condition.threshold));
        }
    }
    evidence
}

/// Import a gesture matrix from a state machine (see the module
/// documentation for the walk order and the fill rules).
///
/// # Errors
/// [`ExpressionError::LimitExceeded`] when machine or blend-tree
/// nesting exceeds the model's traversal bounds.
pub fn import_gesture_matrix(machine: &StateMachine) -> Result<GestureMatrix> {
    let mut matrix = GestureMatrix::new();
    walk_machine(machine, &mut matrix, 0)?;
    Ok(matrix)
}

fn walk_machine(machine: &StateMachine, matrix: &mut GestureMatrix, depth: usize) -> Result<()> {
    if depth > MACHINE_DEPTH_MAX {
        return Err(ExpressionError::LimitExceeded {
            what: "state-machine nesting",
            limit: MACHINE_DEPTH_MAX,
        });
    }
    // 1. The default state seeds cell (0, 0).
    if let Some(state) = machine.default() {
        if let Some(motion) = &state.motion {
            fill_from_motion(motion, Some(0), Some(0), matrix, 0)?;
        }
    }
    // 2-4. Any-state, then per-state, then entry transitions.
    for transition in &machine.any_state_transitions {
        visit_transition(machine, transition, matrix)?;
    }
    for transitions in &machine.state_transitions {
        for transition in transitions {
            visit_transition(machine, transition, matrix)?;
        }
    }
    for transition in &machine.entry_transitions {
        visit_transition(machine, transition, matrix)?;
    }
    // 5. Child machines recurse into the same matrix.
    for child in &machine.child_machines {
        walk_machine(child, matrix, depth + 1)?;
    }
    Ok(())
}

fn visit_transition(
    machine: &StateMachine,
    transition: &Transition,
    matrix: &mut GestureMatrix,
) -> Result<()> {
    if transition.is_exit {
        return Ok(());
    }
    let Some(destination) = transition.destination_state else {
        return Ok(());
    };
    let Some(state) = machine.states.get(destination) else {
        return Ok(());
    };
    let (left_mentioned, left) = axis_evidence(&transition.conditions, GESTURE_LEFT_PARAMETER);
    let (right_mentioned, right) = axis_evidence(&transition.conditions, GESTURE_RIGHT_PARAMETER);
    if (left_mentioned && left.is_none()) || (right_mentioned && right.is_none()) {
        return Ok(()); // a gesture Equals outside 0..=7 names no cell
    }
    if let Some(motion) = &state.motion {
        fill_from_motion(motion, left, right, matrix, 0)?;
    }
    Ok(())
}

/// Fill cells from one motion, given the axes the transition pinned
/// (`None` = unpinned). A clip needs both axes; a blend tree supplies
/// the unpinned axis by descent.
fn fill_from_motion(
    motion: &Motion,
    left: Option<usize>,
    right: Option<usize>,
    matrix: &mut GestureMatrix,
    depth: usize,
) -> Result<()> {
    if depth > BLEND_DEPTH_MAX {
        return Err(ExpressionError::LimitExceeded {
            what: "blend-tree nesting",
            limit: BLEND_DEPTH_MAX,
        });
    }
    match motion {
        Motion::Clip(clip) => {
            if clip.has_blendshape_bindings() {
                if let (Some(left), Some(right)) = (left, right) {
                    matrix.fill(left, right, &clip.name);
                }
            }
            Ok(())
        }
        Motion::BlendTree(tree) => match tree.kind {
            crate::model::BlendTreeKind::Simple1d => descend_1d(tree, left, right, matrix, depth),
            crate::model::BlendTreeKind::SimpleDirectional2d
            | crate::model::BlendTreeKind::FreeformDirectional2d
            | crate::model::BlendTreeKind::FreeformCartesian2d => {
                descend_2d(tree, left, right, matrix, depth)
            }
            // Direct trees blend on per-child parameters, not on the
            // gesture axes: they contribute no cells.
            crate::model::BlendTreeKind::Direct => Ok(()),
        },
    }
}

/// The child a 1D tree selects for one axis value: the child with the
/// greatest threshold at or below the value, or the lowest-threshold
/// child when the value sits below every threshold.
fn select_1d_child(
    tree: &crate::model::BlendTree,
    value: usize,
) -> Option<&crate::model::BlendChild> {
    let mut ordered: Vec<&crate::model::BlendChild> = tree.children.iter().collect();
    ordered.sort_by(|a, b| a.threshold.total_cmp(&b.threshold));
    let value = value as f64;
    let mut selected = ordered.first().copied();
    for child in ordered {
        if child.threshold <= value {
            selected = Some(child);
        }
    }
    selected
}

fn descend_1d(
    tree: &crate::model::BlendTree,
    left: Option<usize>,
    right: Option<usize>,
    matrix: &mut GestureMatrix,
    depth: usize,
) -> Result<()> {
    let on_left = tree.blend_parameter == GESTURE_LEFT_PARAMETER;
    let on_right = tree.blend_parameter == GESTURE_RIGHT_PARAMETER;
    if !on_left && !on_right {
        return Ok(()); // a tree over some other parameter: no cells
    }
    let pinned = if on_left { left } else { right };
    match pinned {
        Some(value) => {
            if let Some(child) = select_1d_child(tree, value) {
                fill_from_motion(&child.motion, left, right, matrix, depth + 1)?;
            }
        }
        None => {
            for value in 0..GESTURE_COUNT {
                if let Some(child) = select_1d_child(tree, value) {
                    let (left, right) = if on_left {
                        (Some(value), right)
                    } else {
                        (left, Some(value))
                    };
                    fill_from_motion(&child.motion, left, right, matrix, depth + 1)?;
                }
            }
        }
    }
    Ok(())
}

fn descend_2d(
    tree: &crate::model::BlendTree,
    left: Option<usize>,
    right: Option<usize>,
    matrix: &mut GestureMatrix,
    depth: usize,
) -> Result<()> {
    // Which gesture axis each blend parameter drives.
    let (x_axis, y_axis) = (
        axis_of(&tree.blend_parameter),
        tree.blend_parameter_y.as_deref().and_then(axis_of),
    );
    let (Some(x_axis), Some(y_axis)) = (x_axis, y_axis) else {
        return Ok(()); // not a tree over the two gesture parameters
    };
    for child in &tree.children {
        let Some(x) = gesture_index(child.position[0]) else {
            continue;
        };
        let Some(y) = gesture_index(child.position[1]) else {
            continue;
        };
        let (child_left, child_right) = match (x_axis, y_axis) {
            (Axis::Right, Axis::Left) => (y, x),
            (Axis::Left, Axis::Right) => (x, y),
            _ => return Ok(()), // both axes on one hand: not a gesture grid
        };
        if left.is_some_and(|pinned| pinned != child_left)
            || right.is_some_and(|pinned| pinned != child_right)
        {
            continue;
        }
        fill_from_motion(
            &child.motion,
            Some(child_left),
            Some(child_right),
            matrix,
            depth + 1,
        )?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    Left,
    Right,
}

fn axis_of(parameter: &str) -> Option<Axis> {
    match parameter {
        GESTURE_LEFT_PARAMETER => Some(Axis::Left),
        GESTURE_RIGHT_PARAMETER => Some(Axis::Right),
        _ => None,
    }
}

/// Mirror autofix: for every off-diagonal pair, when exactly one side
/// is filled and its content is not the default cell's content, copy
/// it to the empty side. Pairs both filled, both empty, or filled
/// only with the default content are left alone — a default-filled
/// cell is not evidence of a gesture.
pub fn mirror_autofix(matrix: &mut GestureMatrix) {
    let default_content = matrix.cells[0][0].clone();
    let is_default = |content: &str| default_content.as_deref() == Some(content);
    for left in 0..GESTURE_COUNT {
        for right in (left + 1)..GESTURE_COUNT {
            let forward = matrix.cells[left][right].clone();
            let mirrored = matrix.cells[right][left].clone();
            match (forward, mirrored) {
                (Some(content), None) if !is_default(&content) => {
                    matrix.cells[right][left] = Some(content);
                }
                (None, Some(content)) if !is_default(&content) => {
                    matrix.cells[left][right] = Some(content);
                }
                _ => {}
            }
        }
    }
}

/// Generate a fresh gesture-matrix layer on a controller from a
/// matrix, and return the layer's (unique) name. The gesture
/// parameters are ensured `Int` — added when missing, refused when
/// present with another kind, with the controller left unchanged.
/// States are laid out left-major: state `left * 8 + right` is named
/// `L{left} R{right} - {left name} x {right name}` at grid position
/// `(right * 250, left * 85)`; cell (0, 0) is the default state.
/// Every cell gets one any-state transition carrying its `Equals`
/// pair, the fixed generated duration, no exit time, and no
/// self-transition.
///
/// # Errors
/// [`ExpressionError::ParameterTypeMismatch`] when a gesture
/// parameter already exists with a kind other than `Int`.
pub fn generate_gesture_layer(
    controller: &mut Controller,
    matrix: &GestureMatrix,
) -> Result<String> {
    // Validate before mutating: a type conflict refuses cleanly.
    for name in [GESTURE_LEFT_PARAMETER, GESTURE_RIGHT_PARAMETER] {
        if let Some(parameter) = controller.parameter(name) {
            if parameter.kind != ParameterKind::Int {
                return Err(ExpressionError::ParameterTypeMismatch {
                    name: name.to_string(),
                    expected: ParameterKind::Int.name(),
                    found: parameter.kind.name(),
                });
            }
        }
    }
    for name in [GESTURE_LEFT_PARAMETER, GESTURE_RIGHT_PARAMETER] {
        if controller.parameter(name).is_none() {
            controller.parameters.push(Parameter {
                name: name.to_string(),
                kind: ParameterKind::Int,
            });
        }
    }
    let layer_name = unique_layer_name(controller);
    let mut machine = StateMachine::new(layer_name.clone());
    for left in 0..GESTURE_COUNT {
        for right in 0..GESTURE_COUNT {
            let motion = matrix.cells[left][right].as_ref().map(|clip_name| {
                // Matrix cells only ever hold binding-bearing clips
                // (the import gate), so the marker count is 1.
                Motion::Clip(AnimationClip {
                    name: clip_name.clone(),
                    blendshape_bindings: 1,
                })
            });
            machine.add_state(State {
                name: format!(
                    "L{left} R{right} - {} x {}",
                    GESTURE_NAMES[left], GESTURE_NAMES[right]
                ),
                position: [
                    right as f64 * STATE_X_PER_RIGHT,
                    left as f64 * STATE_Y_PER_LEFT,
                ],
                motion,
            });
        }
    }
    machine.default_state = 0;
    for left in 0..GESTURE_COUNT {
        for right in 0..GESTURE_COUNT {
            machine.any_state_transitions.push(Transition {
                label: None,
                destination_state: Some(left * GESTURE_COUNT + right),
                is_exit: false,
                conditions: vec![
                    Condition::equals(GESTURE_LEFT_PARAMETER, left as f64),
                    Condition::equals(GESTURE_RIGHT_PARAMETER, right as f64),
                ],
                duration_seconds: GENERATED_TRANSITION_DURATION_SECONDS,
                has_exit_time: false,
                can_transition_to_self: false,
            });
        }
    }
    controller.layers.push(Layer {
        name: layer_name.clone(),
        state_machine: machine,
    });
    Ok(layer_name)
}

/// The generated layer's name, made unique against the controller's
/// existing layers: the base name, then ` 2`, ` 3`, ...
fn unique_layer_name(controller: &Controller) -> String {
    if controller
        .layers
        .iter()
        .all(|l| l.name != GENERATED_LAYER_NAME)
    {
        return GENERATED_LAYER_NAME.to_string();
    }
    let mut suffix = 2;
    loop {
        let candidate = format!("{GENERATED_LAYER_NAME} {suffix}");
        if controller.layers.iter().all(|l| l.name != candidate) {
            return candidate;
        }
        suffix += 1;
    }
}
