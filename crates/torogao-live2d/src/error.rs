//! The crate's error type: every failure is a named refusal
//! with the reason in the message (the estate's fail-closed
//! idiom). No error is ever a bare boolean or a panic.

use std::fmt;

/// A Live2D failure. `kind` names the failure class so callers
/// (and gates) can match refusals by name.
#[derive(Debug, Clone, PartialEq)]
pub struct Live2dError {
    /// Failure class, e.g. "invalid_spec", "unsupported",
    /// "truncated", "io".
    pub kind: &'static str,
    /// The full reason, naming the offending item.
    pub message: String,
}

impl Live2dError {
    pub fn new(kind: &'static str, message: impl Into<String>) -> Live2dError {
        Live2dError {
            kind,
            message: message.into(),
        }
    }

    pub fn invalid_spec(message: impl Into<String>) -> Live2dError {
        Live2dError::new("invalid_spec", message)
    }

    pub fn unsupported(message: impl Into<String>) -> Live2dError {
        Live2dError::new("unsupported", message)
    }

    pub fn truncated(message: impl Into<String>) -> Live2dError {
        Live2dError::new("truncated", message)
    }

    pub fn invalid_model(message: impl Into<String>) -> Live2dError {
        Live2dError::new("invalid_model", message)
    }
}

impl fmt::Display for Live2dError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind, self.message)
    }
}

impl std::error::Error for Live2dError {}

impl From<std::io::Error> for Live2dError {
    fn from(error: std::io::Error) -> Live2dError {
        Live2dError::new("io", error.to_string())
    }
}

impl From<serde_json::Error> for Live2dError {
    fn from(error: serde_json::Error) -> Live2dError {
        Live2dError::new("json", error.to_string())
    }
}

/// The crate's result type.
pub type Result<T> = std::result::Result<T, Live2dError>;
