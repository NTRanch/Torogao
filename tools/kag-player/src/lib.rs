//! kag-player: the KiriKiri build route for the corpus (G-T7).
//!
//! Reads XP3 archives and plays KAG scenario scripts (.ks)
//! deterministically: flow tags execute, presentation tags are
//! recorded as a canonical trace, TJS is recorded as opaque and
//! never executed. See GT7-DESIGN.md in the gap-census workspace.

#![forbid(unsafe_code)]

pub mod inflate;
pub mod kag;
pub mod xp3;
