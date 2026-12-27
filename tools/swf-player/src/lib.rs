//! swf-player: the Flash build route for the corpus (G-T7).
//!
//! Loads SWF files (FWS raw, CWS zlib; ZWS refused by name),
//! censuses their tags, and steps the main timeline — plus every
//! DefineSprite timeline — deterministically as a depth-map
//! trace. ActionScript bytecode (DoAction/DoABC) is counted as
//! unsupported events, never executed: the AVM is a named
//! non-goal in GT7-DESIGN.md (Ruffle-scale effort).

#![forbid(unsafe_code)]

pub mod inflate;
pub mod swf;
