//! FMOD Studio event-graph audio for Torogao.
//!
//! The estate could decode FSB5 sample banks and play cues by
//! name, but the layer an FMOD title actually runs — bank
//! events resolving to sounds through timelines, instruments,
//! playlists, bus strips, parameters and snapshots — was not
//! reproduced. This crate is that layer, built from the
//! estate's recovered format map of the FMOD `.bank` object
//! store (proven against Succubus Successor: Delilah's Juicy
//! Journey, whose banks exercise every structure here).
//!
//! Pipeline: [`strings`] decodes a `.strings.bank` directory
//! (GUID → path, three cross-checked statements, fail-closed),
//! [`bank`] parses a content bank's `PROJ` object store and
//! its embedded FSB5, [`graph`] resolves events to instruments
//! to WAV chunks to FSB5 subsounds and censuses the whole
//! bank, and [`runtime`] plans playback: given an event, a
//! parameter set and a seed it emits the exact play commands
//! the graph implies — weighted playlist picks, strip gain
//! staging, pitch, looping, snapshot engagement —
//! deterministically, so a plan can be rendered offline and
//! compared byte-for-byte across runs.
//!
//! Format notes (the recovered map, as implemented):
//!
//! - A `.bank` is RIFF/`FEV `; its root `LIST`/`PROJ` is a
//!   GUID-keyed object store. Every object is a `LIST` whose
//!   first child chunk is its bean; a bean's payload starts
//!   with the object's 16-byte GUID in strings-bank byte
//!   order.
//! - `EVTB` (event/snapshot) references its timeline (`TLNB`)
//!   and its mixer strips (`IBSB` input, `MBSB` master, and
//!   — in the 147-byte bean variant — a `GBSB` group strip).
//!   An instrument's `INST` chunk names its owning timeline
//!   (zero GUID = playlist member), a semitone pitch at
//!   byte 16, a volume at byte 72, and an output strip GUID
//!   at byte 86.
//! - `WAIB` (single instrument) references one `WAV ` chunk;
//!   the chunk carries its FSB5 subsound ordinal at byte 22
//!   and a flags word at byte 24 (bit `0x20000` observed on
//!   voice-family and streamed subsounds; semantics not
//!   established, carried verbatim). A zero WAV GUID is an
//!   empty instrument: authored, resolvable, silent.
//! - `MUIB` (multi instrument) carries a `PLST` playlist:
//!   per entry a `WAIB` GUID and an `f32` weight.
//! - Mixer strips (`IBSB`/`MBSB`/`GBSB`) name their parent
//!   strip at bean byte 18; the strip's `BUS ` chunk carries
//!   its gain in dB as an `f32` at byte 14 (44-byte chunks;
//!   the 68-byte master variant's fields are not interpreted).
//! - Uninterpreted structures are censused and named, never
//!   approximated: `PMEF`/`BEFB` effect blocks, `TRNB`/`TRTL`
//!   transition beans, `CTRL`/`CURV` automation.

pub mod bank;
pub mod fsb5;
pub mod graph;
pub mod guid;
pub mod runtime;
pub mod strings;
pub mod wav;

use std::fmt;

/// One error type for the crate: every failure is a named,
/// bounded refusal — truncated input, wrong magic, a broken
/// cross-check, or an unresolvable reference. Parsers never
/// panic on untrusted bytes and never serve a partial table.
#[derive(Debug)]
pub enum Error {
    /// Input ended before a required field.
    Truncated {
        section: &'static str,
        want: usize,
        have: usize,
    },
    /// A magic or form-type check failed.
    BadMagic { section: &'static str },
    /// A structural rule or cross-check failed; the message
    /// names the rule (`rule:detail`).
    Malformed(String),
    /// The filesystem refused a read.
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Truncated {
                section,
                want,
                have,
            } => write!(f, "truncated:{section} want {want} bytes, have {have}"),
            Error::BadMagic { section } => write!(f, "bad_magic:{section}"),
            Error::Malformed(msg) => write!(f, "{msg}"),
            Error::Io(e) => write!(f, "io:{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

/// The crate's result type.
pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn malformed(msg: impl Into<String>) -> Error {
    Error::Malformed(msg.into())
}

/// A bounds-checked little-endian cursor over one byte
/// section. Every read names its section so a truncation
/// error says where the input ended.
pub(crate) struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Cursor { bytes, pos: 0 }
    }

    pub(crate) fn take(&mut self, count: usize, section: &'static str) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(count)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| Error::Truncated {
                section,
                want: count,
                have: self.bytes.len() - self.pos,
            })?;
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub(crate) fn u16(&mut self, section: &'static str) -> Result<u16> {
        let b = self.take(2, section)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub(crate) fn u24(&mut self, section: &'static str) -> Result<u32> {
        let b = self.take(3, section)?;
        Ok(u32::from(b[0]) | (u32::from(b[1]) << 8) | (u32::from(b[2]) << 16))
    }

    pub(crate) fn u32(&mut self, section: &'static str) -> Result<u32> {
        let b = self.take(4, section)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }
}

/// Read a `u32` at a byte offset, or refuse by section.
pub(crate) fn u32_at(bytes: &[u8], off: usize, section: &'static str) -> Result<u32> {
    let b = bytes.get(off..off + 4).ok_or_else(|| Error::Truncated {
        section,
        want: off + 4,
        have: bytes.len(),
    })?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Read an `f32` at a byte offset, or refuse by section.
pub(crate) fn f32_at(bytes: &[u8], off: usize, section: &'static str) -> Result<f32> {
    Ok(f32::from_bits(u32_at(bytes, off, section)?))
}
