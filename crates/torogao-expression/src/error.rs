//! Typed failures for torogao-expression operations.
//!
//! Expected failures (bad caller input, a structural bound, a parameter
//! type conflict) are values of [`ExpressionError`]; facts a correct
//! implementation has already established are enforced with `assert!`
//! at the site, never encoded here.

use std::fmt;

/// One typed failure of a torogao-expression operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpressionError {
    /// A named parameter already exists with a different kind than the
    /// operation requires (generation ensures the gesture parameters
    /// are `Int`; a same-named `Float` is a refusal, not a coercion).
    ParameterTypeMismatch {
        /// The conflicting parameter's name.
        name: String,
        /// The kind the operation requires (`"int"`).
        expected: &'static str,
        /// The kind actually present (`"bool"` / `"int"` / `"float"`).
        found: &'static str,
    },
    /// A structural bound was exceeded; the operation refused rather
    /// than recursing or allocating without limit.
    LimitExceeded {
        /// What was being traversed or built.
        what: &'static str,
        /// The bound that was hit.
        limit: usize,
    },
    /// Caller input failed validation before any mutation.
    InvalidInput {
        /// The input at fault.
        what: &'static str,
        /// Bounded human-readable detail.
        detail: String,
    },
}

impl fmt::Display for ExpressionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExpressionError::ParameterTypeMismatch {
                name,
                expected,
                found,
            } => write!(f, "parameter {name:?} must be {expected}, found {found}"),
            ExpressionError::LimitExceeded { what, limit } => {
                write!(f, "{what} exceeds the bound of {limit}")
            }
            ExpressionError::InvalidInput { what, detail } => {
                write!(f, "invalid {what}: {detail}")
            }
        }
    }
}

impl std::error::Error for ExpressionError {}

/// The crate's result type.
pub type Result<T> = std::result::Result<T, ExpressionError>;
