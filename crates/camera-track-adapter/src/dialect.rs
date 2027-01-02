//! The dialect seam. A dialect knows how to recognise and decode
//! one family's track export into the shared IR. The clip emitter
//! depends only on the IR, so a second dialect (a Blender
//! movie-clip export, COLMAP poses, ...) plugs in by implementing
//! this trait and registering in `registry()` — the emitter never
//! changes.
//!
//! Decoders refuse loudly: every failure is a named, typed error.
//! A decoder never guesses a unit, never invents a missing frame,
//! and never silently drops a section it cannot read.

use std::fmt;

use crate::track::CameraTrack;

/// A named decode refusal. `code` is the stable machine-readable
/// refusal code (TG-style: ADAPT-<AREA>-<CAUSE>); `message` is the
/// human explanation with the specifics.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodeError {
    pub code: &'static str,
    pub message: String,
}

impl DecodeError {
    pub fn new(code: &'static str, message: impl Into<String>) -> DecodeError {
        DecodeError {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for DecodeError {}

/// One track-export dialect.
pub trait Dialect {
    /// Stable dialect name, carried into the IR as provenance
    /// (e.g. "voodoo").
    fn name(&self) -> &'static str;

    /// Cheap recognition: does this text belong to this dialect?
    /// Must not panic on arbitrary input.
    fn sniff(&self, text: &str) -> bool;

    /// Full decode. Refuses loudly on anything outside the
    /// dialect's censused grammar.
    fn decode(&self, text: &str, name: &str) -> Result<CameraTrack, DecodeError>;
}

/// The registered dialects, in sniffing order. This list is the
/// whole seam surface: adding a dialect is one line here plus its
/// module.
pub fn registry() -> Vec<Box<dyn Dialect>> {
    vec![Box::new(crate::voodoo::Voodoo)]
}

/// Decode with the first dialect that recognises the text.
/// A text that matches a known-but-unsupported family (the
/// pre-2.5 Voodoo dialect) is refused by name, never misparsed;
/// anything else is refused as an unknown dialect.
pub fn decode_auto(text: &str, name: &str) -> Result<CameraTrack, DecodeError> {
    for dialect in registry() {
        if dialect.sniff(text) {
            return dialect.decode(text, name);
        }
    }
    if crate::voodoo::sniffs_legacy(text) {
        return Err(DecodeError::new(
            "ADAPT-DIALECT-LEGACY-VOODOO",
            "this is a pre-2.5 Voodoo export (Blender 2.4x API: `import Blender`, \
             per-frame cameras, IPO curves). The adapter's voodoo dialect covers \
             the 2.5x export only; the legacy dialect is recognised and refused, \
             never misparsed.",
        ));
    }
    Err(DecodeError::new(
        "ADAPT-DIALECT-UNKNOWN",
        "no registered dialect recognises this track export",
    ))
}
