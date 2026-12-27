//! bakin-player: a deterministic headless reader/stepper for
//! published RPG Bakin games (the `.rbpack` pack + `.rbr` ROM data).
//!
//! G-T15. The format of record is in the lane design
//! (GT15-DESIGN.md, "Format of record"): proven against the one
//! confirmed specimen, RJ01129784 v1.3 (RPG Bakin 1.7.0.2).
//! Named non-goals: the .NET engine itself, `.csrbr` C# plugin
//! execution, 3D rendering, audio. Presentation is a trace.

#![forbid(unsafe_code)]

pub mod inflate;
pub mod md5;
pub mod play;
pub mod rbpack;
pub mod rbr;
pub mod zip;
