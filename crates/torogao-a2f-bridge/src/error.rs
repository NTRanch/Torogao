//! Error type for the bridge. One enum, no strings-as-errors:
//! every failure names the channel or field that caused it so a
//! gate log can point at the defect mechanically.

use std::fmt;

#[derive(Debug)]
pub enum BridgeError {
    /// Input was not the JSON shape the importer expects.
    BadInput(String),
    /// A source channel maps to no registry channel. This is the
    /// positive-control failure mode: it must be loud.
    UnmappedChannels(Vec<String>),
    /// A channel's sample count disagrees with the frame count.
    LengthMismatch {
        channel: String,
        expected: usize,
        found: usize,
    },
    /// A sample was NaN or infinite (either kind forbids these).
    NonFinite { channel: String, frame: usize },
    /// A document failed structural validation.
    InvalidDocument(String),
    /// Serialisation failed.
    Serde(serde_json::Error),
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BridgeError::BadInput(what) => write!(f, "bad importer input: {what}"),
            BridgeError::UnmappedChannels(names) => {
                write!(f, "unmapped source channels: {}", names.join(", "))
            }
            BridgeError::LengthMismatch {
                channel,
                expected,
                found,
            } => write!(f, "channel {channel}: {found} samples, expected {expected}"),
            BridgeError::NonFinite { channel, frame } => {
                write!(f, "channel {channel} frame {frame}: non-finite sample")
            }
            BridgeError::InvalidDocument(what) => write!(f, "invalid document: {what}"),
            BridgeError::Serde(e) => write!(f, "serde: {e}"),
        }
    }
}

impl std::error::Error for BridgeError {}

impl From<serde_json::Error> for BridgeError {
    fn from(e: serde_json::Error) -> Self {
        BridgeError::Serde(e)
    }
}
