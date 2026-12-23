//! Error type for the lanhua runtime.
//!
//! Two failure families are kept apart, here and in the coverage
//! report:
//!
//! - [`RuntimeError`] — a hard failure of the machine itself
//!   (bundle/save IO and decode). These abort the operation that
//!   raised them.
//! - *State errors* (recorded in the coverage report, not here) —
//!   a corpus event doing something the proven semantics cannot
//!   carry out: division by zero, a jump to a missing label, a
//!   call to an unknown common event, exhausted fuel. A state
//!   error halts the offending event instance; the walk continues
//!   with the next event and the error is counted, never hidden.

use std::fmt;

/// Result alias for the runtime.
pub type RuntimeResult<T> = Result<T, RuntimeError>;

/// Errors raised by the machine outside event execution.
#[derive(Debug)]
pub enum RuntimeError {
    /// The data layer rejected a bundle or save payload.
    Data(lanhua_data::DataError),
    /// A save file's magic or version did not match.
    BadSaveMagic,
    /// A save file's SHA-256 checksum did not match its payload.
    SaveChecksumMismatch,
    /// A save file was truncated or had trailing bytes.
    SaveMalformed { message: String },
    /// Filesystem IO failed (bundle/save paths in the driver).
    Io { message: String },
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RuntimeError::Data(e) => write!(f, "data: {e}"),
            RuntimeError::BadSaveMagic => write!(f, "save: bad magic (not an LHSV save)"),
            RuntimeError::SaveChecksumMismatch => {
                write!(f, "save: payload failed its SHA-256 check")
            }
            RuntimeError::SaveMalformed { message } => write!(f, "save: {message}"),
            RuntimeError::Io { message } => write!(f, "io: {message}"),
        }
    }
}

impl std::error::Error for RuntimeError {}

impl From<serde_json::Error> for RuntimeError {
    fn from(e: serde_json::Error) -> Self {
        RuntimeError::Io {
            message: format!("dictionary JSON: {e}"),
        }
    }
}

impl From<lanhua_data::DataError> for RuntimeError {
    fn from(e: lanhua_data::DataError) -> Self {
        RuntimeError::Data(e)
    }
}

impl From<std::io::Error> for RuntimeError {
    fn from(e: std::io::Error) -> Self {
        RuntimeError::Io {
            message: e.to_string(),
        }
    }
}
