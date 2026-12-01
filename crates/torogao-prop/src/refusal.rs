//! Typed refusals. Every failure this crate reports carries a
//! stable code: `PRP-*` on the prop surface (validator,
//! resolve(), catalogue, scene) and `LR-*` on the level-record
//! surface (the landed level-record/1 founding-rule outcomes,
//! DESIGN reconciliation R-2). A refusal is ordinary control
//! flow for invalid input, never a panic.

use std::fmt;

/// One refusal: a stable machine code plus a bounded,
/// human-readable message naming the offending field, id, or
/// placement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// Stable refusal code, e.g. `PRP-GRIP-ANCHOR`.
    pub code: String,
    /// What was refused and why, naming the offender.
    pub message: String,
}

impl Refusal {
    /// Builds a refusal from a code and a message.
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Refusal {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Refusal {}

/// The crate's result type: a value or a typed refusal.
pub type R<T> = Result<T, Refusal>;
