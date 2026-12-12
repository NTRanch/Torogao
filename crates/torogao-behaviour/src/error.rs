//! Named errors. Every refusal in the crate is one of these: no
//! panics on data, no silent truncation (DESIGN.md §5.6).

use crate::value::TypeTag;
use std::fmt;

/// An error while loading (parsing or validating) a data file.
#[derive(Clone, Debug, PartialEq)]
pub enum LoadError {
    Syntax {
        line: usize,
        message: String,
    },
    InputTooLarge {
        bytes: usize,
    },
    NameTooLong {
        name: String,
    },
    UnknownKind {
        line: usize,
        kind: String,
    },
    DuplicateVar {
        plan: String,
        var: String,
    },
    DuplicateState {
        name: String,
    },
    DuplicateTree {
        name: String,
    },
    DuplicatePlan {
        name: String,
    },
    UnknownPlan {
        name: String,
    },
    UnknownTree {
        name: String,
    },
    UnknownState {
        name: String,
    },
    /// A plan link names a parent variable that does not exist, or
    /// joins two variables with incompatible declared types. This is
    /// the misdeclared-scope refusal (DESIGN.md §6/C1).
    ScopeMismatch {
        plan: String,
        var: String,
        detail: String,
    },
    /// A derived plan declares a variable its base plan does not
    /// have (derived plans may only override values).
    DerivedUnknownVar {
        plan: String,
        var: String,
    },
    /// A declared default value does not match the declared type.
    DefaultTypeMismatch {
        plan: String,
        var: String,
        expected: TypeTag,
        found: TypeTag,
    },
    TreeTooDeep {
        depth: usize,
    },
    TreeTooLarge {
        nodes: usize,
    },
    PlanTooLarge {
        vars: usize,
    },
    TooManyStates {
        states: usize,
    },
    BadParameter {
        line: usize,
        message: String,
    },
}

/// A runtime refusal. The machine that returns one has applied no
/// partial effect for the refused operation (except where the
/// variant documents otherwise).
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    TypeMismatch {
        var: String,
        expected: TypeTag,
        found: TypeTag,
    },
    BlackboardFull {
        limit: usize,
    },
    EventQueueFull {
        limit: usize,
    },
    TickBudgetExceeded {
        limit: usize,
    },
    DepthLimit {
        limit: usize,
    },
    /// More than `limit` transition executions in one
    /// run-to-completion run: the machine is marked invalid and
    /// every later call returns `Error::Invalid`.
    TransitionLoop {
        limit: usize,
    },
    Invalid,
    UnknownAction {
        name: String,
    },
    UnknownState {
        name: String,
    },
    NotActive,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Syntax { line, message } => write!(f, "line {line}: {message}"),
            LoadError::InputTooLarge { bytes } => {
                write!(f, "input of {bytes} bytes exceeds the format size limit")
            }
            LoadError::NameTooLong { name } => {
                write!(f, "name `{name}` exceeds the name length limit")
            }
            LoadError::UnknownKind { line, kind } => {
                write!(f, "line {line}: unknown kind `{kind}`")
            }
            LoadError::DuplicateVar { plan, var } => {
                write!(f, "plan `{plan}` declares variable `{var}` twice")
            }
            LoadError::DuplicateState { name } => write!(f, "state `{name}` declared twice"),
            LoadError::DuplicateTree { name } => write!(f, "tree `{name}` declared twice"),
            LoadError::DuplicatePlan { name } => write!(f, "plan `{name}` declared twice"),
            LoadError::UnknownPlan { name } => write!(f, "unknown blackboard plan `{name}`"),
            LoadError::UnknownTree { name } => write!(f, "unknown behaviour tree `{name}`"),
            LoadError::UnknownState { name } => write!(f, "unknown state `{name}`"),
            LoadError::ScopeMismatch { plan, var, detail } => {
                write!(
                    f,
                    "plan `{plan}` variable `{var}`: scope mismatch: {detail}"
                )
            }
            LoadError::DerivedUnknownVar { plan, var } => {
                write!(
                    f,
                    "derived plan `{plan}` declares `{var}`, which its base plan does not have"
                )
            }
            LoadError::DefaultTypeMismatch {
                plan,
                var,
                expected,
                found,
            } => write!(
                f,
                "plan `{plan}` variable `{var}`: default has type {}, declared {}",
                found.name(),
                expected.name()
            ),
            LoadError::TreeTooDeep { depth } => {
                write!(f, "tree nesting depth {depth} exceeds the limit")
            }
            LoadError::TreeTooLarge { nodes } => {
                write!(f, "tree of {nodes} nodes exceeds the limit")
            }
            LoadError::PlanTooLarge { vars } => {
                write!(f, "plan of {vars} variables exceeds the limit")
            }
            LoadError::TooManyStates { states } => write!(f, "{states} states exceed the limit"),
            LoadError::BadParameter { line, message } => write!(f, "line {line}: {message}"),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TypeMismatch {
                var,
                expected,
                found,
            } => write!(
                f,
                "blackboard variable `{var}`: write of type {} refused, declared {}",
                found.name(),
                expected.name()
            ),
            Error::BlackboardFull { limit } => {
                write!(f, "blackboard variable limit {limit} reached")
            }
            Error::EventQueueFull { limit } => write!(f, "event queue limit {limit} reached"),
            Error::TickBudgetExceeded { limit } => {
                write!(f, "tick node-visit budget {limit} exceeded")
            }
            Error::DepthLimit { limit } => write!(f, "evaluation depth limit {limit} exceeded"),
            Error::TransitionLoop { limit } => {
                write!(
                    f,
                    "transition execution limit {limit} exceeded in one run; machine is invalid"
                )
            }
            Error::Invalid => write!(
                f,
                "machine is invalid (a previous run hit the transition limit)"
            ),
            Error::UnknownAction { name } => write!(f, "host action `{name}` is not registered"),
            Error::UnknownState { name } => write!(f, "unknown state `{name}`"),
            Error::NotActive => write!(f, "machine is not active"),
        }
    }
}

impl std::error::Error for LoadError {}
impl std::error::Error for Error {}
