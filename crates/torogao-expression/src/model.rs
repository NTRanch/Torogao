//! The `torogao-expression/1` data model: animator-style controllers
//! (parameters, layers, state machines, transitions, blend trees),
//! and expression menus.
//!
//! No estate representation of a controller graph or an expression
//! menu existed before this crate; this model is generated as part of
//! the build, shaped by the behavioural spec of record: the mechanisms
//! in `thumbnail`, `matrix`, `menu`, and `locks` read as operations
//! over exactly these types. Serialization is the canonical form —
//! field order is declaration order, sequences keep model order, and
//! no hash maps appear anywhere, so two serializations of equal models
//! are byte-identical (D-1397).

use serde::{Deserialize, Serialize};

/// The data-model format tag.
pub const MODEL_FORMAT: &str = "torogao-expression/1";

/// Deepest state-machine nesting (child machines) any traversal follows.
pub const MACHINE_DEPTH_MAX: usize = 32;
/// Deepest blend-tree nesting any traversal follows.
pub const BLEND_DEPTH_MAX: usize = 32;
/// Deepest menu nesting (overflow chains) any traversal follows.
pub const MENU_DEPTH_MAX: usize = 32;

/// The kind of an animator parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterKind {
    /// A boolean parameter (conditions `If` / `IfNot`).
    Bool,
    /// An integer parameter (the gesture parameters are ensured `Int`).
    Int,
    /// A float parameter (conditions compare against a threshold).
    Float,
}

impl ParameterKind {
    /// The kind's stable lowercase name, for error reporting.
    pub fn name(self) -> &'static str {
        match self {
            ParameterKind::Bool => "bool",
            ParameterKind::Int => "int",
            ParameterKind::Float => "float",
        }
    }
}

/// One named animator parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameter {
    /// The parameter's name (unique within its controller).
    pub name: String,
    /// The parameter's kind.
    pub kind: ParameterKind,
}

/// How a transition condition tests its parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionMode {
    /// Fires when a bool parameter is true.
    If,
    /// Fires when a bool parameter is false.
    IfNot,
    /// Fires when the parameter is greater than the threshold.
    Greater,
    /// Fires when the parameter is less than the threshold.
    Less,
    /// Fires when the parameter equals the threshold.
    Equals,
    /// Fires when the parameter does not equal the threshold.
    NotEqual,
}

/// One condition on a transition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    /// How the parameter is tested.
    pub mode: ConditionMode,
    /// The tested parameter's name.
    pub parameter: String,
    /// The comparison threshold (unused for `If` / `IfNot`).
    pub threshold: f64,
}

impl Condition {
    /// A condition with an explicit mode, parameter, and threshold.
    pub fn new(mode: ConditionMode, parameter: &str, threshold: f64) -> Self {
        Condition {
            mode,
            parameter: parameter.to_string(),
            threshold,
        }
    }

    /// An `Equals` condition (gesture-axis evidence in matrix import).
    pub fn equals(parameter: &str, value: f64) -> Self {
        Condition::new(ConditionMode::Equals, parameter, value)
    }

    /// An `IfNot` condition on a bool parameter (the bool lock's mark).
    pub fn if_not(parameter: &str) -> Self {
        Condition::new(ConditionMode::IfNot, parameter, 0.0)
    }

    /// A `Greater` condition (the int lock's guard condition).
    pub fn greater(parameter: &str, value: f64) -> Self {
        Condition::new(ConditionMode::Greater, parameter, value)
    }
}

/// A named animation clip, with the one fact matrix import gates on:
/// whether the clip carries blendshape bindings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimationClip {
    /// The clip's name (a matrix cell holds exactly this).
    pub name: String,
    /// How many blendshape bindings the clip carries; zero means the
    /// clip can never fill a gesture-matrix cell.
    pub blendshape_bindings: u32,
}

impl AnimationClip {
    /// Whether this clip may fill a gesture-matrix cell.
    pub fn has_blendshape_bindings(&self) -> bool {
        self.blendshape_bindings > 0
    }
}

/// The shape of a blend tree's blending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendTreeKind {
    /// One blend parameter; children partition it by threshold.
    Simple1d,
    /// Two blend parameters; children sit at 2D positions.
    SimpleDirectional2d,
    /// Two blend parameters; children sit at 2D positions.
    FreeformDirectional2d,
    /// Two blend parameters; children sit at 2D positions.
    FreeformCartesian2d,
    /// Children are driven by their own parameters; not gesture-mappable.
    Direct,
}

/// One child of a blend tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlendChild {
    /// The child's motion (a clip, or a nested blend tree).
    pub motion: Motion,
    /// The 1D threshold at which this child takes over (1D trees).
    pub threshold: f64,
    /// The child's 2D blend position (2D trees).
    pub position: [f64; 2],
}

/// A blend tree: a motion composed of children over blend parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlendTree {
    /// The tree's name.
    pub name: String,
    /// The tree's blending shape.
    pub kind: BlendTreeKind,
    /// The (x / 1D) blend parameter's name.
    pub blend_parameter: String,
    /// The y blend parameter's name (2D trees only).
    pub blend_parameter_y: Option<String>,
    /// The tree's children, in authored order.
    pub children: Vec<BlendChild>,
}

/// A state's motion: a clip, or a blend tree over clips.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    /// A single clip.
    Clip(AnimationClip),
    /// A blend tree.
    BlendTree(Box<BlendTree>),
}

/// One state in a state machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// The state's name.
    pub name: String,
    /// The state's position on the authoring grid (x, y).
    pub position: [f64; 2],
    /// The state's motion, if any.
    pub motion: Option<Motion>,
}

/// One transition. Destinations are indices into the owning machine's
/// `states`; a transition with no destination and `is_exit` set leaves
/// the machine. `label` is a model-level marker the lock laws use to
/// recognise their own artefacts (`FEC Lock …`, `FEC Int Lock …`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    /// Optional model-level label (see the type documentation).
    pub label: Option<String>,
    /// Destination state index within the owning machine, if any.
    pub destination_state: Option<usize>,
    /// Whether this transition exits the machine.
    pub is_exit: bool,
    /// The conditions that must all hold for the transition to fire.
    pub conditions: Vec<Condition>,
    /// Blend duration, in seconds.
    pub duration_seconds: f64,
    /// Whether the source state must reach its exit time first.
    pub has_exit_time: bool,
    /// Whether an any-state transition may fire from its own destination.
    pub can_transition_to_self: bool,
}

impl Transition {
    /// A plain transition to a state in the same machine: no label, no
    /// conditions, zero duration, no exit time, self-transition allowed.
    pub fn to_state(destination_state: usize) -> Self {
        Transition {
            label: None,
            destination_state: Some(destination_state),
            is_exit: false,
            conditions: Vec::new(),
            duration_seconds: 0.0,
            has_exit_time: false,
            can_transition_to_self: true,
        }
    }
}

/// A state machine: states, their transitions, the machine-level
/// any-state and entry transitions, and nested child machines.
/// `state_transitions[i]` holds the transitions out of `states[i]`;
/// the two vectors stay parallel by construction (`add_state`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateMachine {
    /// The machine's name.
    pub name: String,
    /// The machine's states.
    pub states: Vec<State>,
    /// Index into `states` of the default (entry) state.
    pub default_state: usize,
    /// Per-state transitions, parallel to `states`.
    pub state_transitions: Vec<Vec<Transition>>,
    /// Transitions that may fire from any state.
    pub any_state_transitions: Vec<Transition>,
    /// Transitions from the machine's entry point.
    pub entry_transitions: Vec<Transition>,
    /// Nested child machines, in authored order.
    pub child_machines: Vec<StateMachine>,
}

impl StateMachine {
    /// An empty machine with the given name and no states.
    pub fn new(name: impl Into<String>) -> Self {
        StateMachine {
            name: name.into(),
            states: Vec::new(),
            default_state: 0,
            state_transitions: Vec::new(),
            any_state_transitions: Vec::new(),
            entry_transitions: Vec::new(),
            child_machines: Vec::new(),
        }
    }

    /// Append a state and its (empty) transition list; returns the
    /// new state's index.
    pub fn add_state(&mut self, state: State) -> usize {
        self.states.push(state);
        self.state_transitions.push(Vec::new());
        self.states.len() - 1
    }

    /// The default state, if the machine has states.
    pub fn default(&self) -> Option<&State> {
        self.states.get(self.default_state)
    }
}

/// One controller layer: a name over a state machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    /// The layer's name (unique within its controller).
    pub name: String,
    /// The layer's state machine.
    pub state_machine: StateMachine,
}

/// A controller: parameters plus layers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Controller {
    /// The controller's name.
    pub name: String,
    /// The controller's parameters, in authored order.
    pub parameters: Vec<Parameter>,
    /// The controller's layers, in authored order.
    pub layers: Vec<Layer>,
}

impl Controller {
    /// Look a parameter up by name.
    pub fn parameter(&self, name: &str) -> Option<&Parameter> {
        self.parameters.iter().find(|p| p.name == name)
    }
}

/// The kind of a menu control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    /// A toggle bound to a parameter value.
    Toggle,
    /// A momentary button.
    Button,
    /// A link into a sub-menu (the control carries `sub_menu`).
    SubMenu,
}

/// One control in an expression menu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Control {
    /// The control's displayed name.
    pub name: String,
    /// The control's kind.
    pub kind: ControlKind,
    /// The bound parameter's name, if any.
    pub parameter: Option<String>,
    /// The parameter value the control sets (toggles).
    pub value: f64,
    /// The linked menu (`SubMenu` controls only).
    pub sub_menu: Option<Box<Menu>>,
}

/// An expression menu: a named, capacity-bound list of controls
/// (the capacity law itself lives in `menu`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Menu {
    /// The menu's name.
    pub name: String,
    /// The menu's controls, in display order.
    pub controls: Vec<Control>,
}
