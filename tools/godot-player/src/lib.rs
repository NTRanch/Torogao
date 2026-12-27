//! godot-player — the estate Godot build route (G-T16).
//!
//! Reads Godot PCK packs (formats 1–4, standalone or embedded in an
//! executable), censuses the project and its resources, and plays a
//! title's main scene headlessly: node lifecycle, autostart timers
//! and autoplay animation tracks — the semantics the scene data
//! itself proves. GDScript bytecode is inventoried, never executed
//! (a bytecode VM is a named non-goal; see the G-T16 account).
#![forbid(unsafe_code)]

pub mod ecfg;
pub mod md5;
pub mod pck;
pub mod play;
pub mod rsrc;
pub mod scene;
pub mod tscn;
pub mod variant;
