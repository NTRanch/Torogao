//! Error type for the lanhua data layer.
//!
//! Every fallible operation in this crate returns [`DataError`]. The
//! variants are deliberately coarse: the bundle reader is a trust
//! boundary (a bundle is untrusted input until its section hashes
//! verify), so failures name *what* failed and *where*, never a
//! partially-built value.

use std::fmt;

/// Result alias for the data layer.
pub type DataResult<T> = Result<T, DataError>;

/// Errors raised by bundle encoding, decoding, and validation.
#[derive(Debug)]
pub enum DataError {
    /// A length or count exceeded the format's hard bound.
    TooLarge {
        what: &'static str,
        value: u64,
        max: u64,
    },
    /// The reader ran out of bytes mid-value.
    UnexpectedEof {
        what: &'static str,
        needed: usize,
        remaining: usize,
    },
    /// Bytes remained after a value or section was fully decoded.
    TrailingBytes {
        what: &'static str,
        remaining: usize,
    },
    /// A string was not valid UTF-8.
    InvalidUtf8 { what: &'static str },
    /// A tag/flag byte held a value outside its defined set.
    InvalidTag { what: &'static str, value: u64 },
    /// The bundle header magic did not match.
    BadMagic,
    /// The bundle format version is not one this build reads.
    UnsupportedVersion { version: u32 },
    /// A section's SHA-256 did not match its directory entry.
    SectionHashMismatch { section: &'static str },
    /// A required section is absent from the bundle.
    MissingSection { section: &'static str },
    /// Two directory entries claim the same section kind.
    DuplicateSection { section: &'static str },
    /// A section's byte range falls outside the bundle or overlaps
    /// the header/directory.
    SectionOutOfBounds { section: &'static str },
    /// A validation check against the dictionary or corpus census
    /// failed; the message names the check and both values.
    Validation { message: String },
    /// JSON (de)serialisation failed (META / dictionary sections and
    /// the converter's ingest path).
    Json { message: String },
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DataError::TooLarge { what, value, max } => {
                write!(f, "{what}: value {value} exceeds format bound {max}")
            }
            DataError::UnexpectedEof {
                what,
                needed,
                remaining,
            } => {
                write!(f, "{what}: needed {needed} bytes, only {remaining} remain")
            }
            DataError::TrailingBytes { what, remaining } => {
                write!(f, "{what}: {remaining} unconsumed bytes after decode")
            }
            DataError::InvalidUtf8 { what } => write!(f, "{what}: invalid UTF-8"),
            DataError::InvalidTag { what, value } => {
                write!(f, "{what}: undefined tag value {value}")
            }
            DataError::BadMagic => write!(f, "bundle: bad magic (not an LHUA bundle)"),
            DataError::UnsupportedVersion { version } => {
                write!(f, "bundle: unsupported format version {version}")
            }
            DataError::SectionHashMismatch { section } => {
                write!(f, "bundle: section {section} failed its SHA-256 check")
            }
            DataError::MissingSection { section } => {
                write!(f, "bundle: required section {section} is absent")
            }
            DataError::DuplicateSection { section } => {
                write!(
                    f,
                    "bundle: section {section} appears twice in the directory"
                )
            }
            DataError::SectionOutOfBounds { section } => {
                write!(f, "bundle: section {section} range is outside the bundle")
            }
            DataError::Validation { message } => write!(f, "validation: {message}"),
            DataError::Json { message } => write!(f, "json: {message}"),
        }
    }
}

impl std::error::Error for DataError {}

impl From<serde_json::Error> for DataError {
    fn from(e: serde_json::Error) -> Self {
        DataError::Json {
            message: e.to_string(),
        }
    }
}

/// Convenience constructor for validation failures.
pub fn validation(message: impl Into<String>) -> DataError {
    DataError::Validation {
        message: message.into(),
    }
}
