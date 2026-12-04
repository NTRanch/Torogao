//! The gauge's typed refusal: a stable code plus a human
//! message, in the estate face layer's shape (the
//! `TG-FACE-*` vocabulary's form, a `GAUGE-*` vocabulary of
//! this crate's own). Expected failures return this; nothing
//! in the crate panics on external data.

use std::fmt;

/// One gauge failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GaugeError {
    code: &'static str,
    message: String,
}

impl GaugeError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> GaugeError {
        GaugeError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `GAUGE-UNKNOWN-KEY`).
    #[must_use]
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for GaugeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for GaugeError {}

/// The result type every gauge operation returns.
pub type GaugeResult<T> = Result<T, GaugeError>;
