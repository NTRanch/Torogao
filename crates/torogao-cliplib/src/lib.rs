//! Shared kit for the class-3 Rust tool ports: `glbkit` (the former
//! `tools/glbkit.py`), `pyjson` (Python-`json`-compatible writers the
//! originals' output bytes are defined by), and `canon` (the estate
//! canonical JSON writer + freeze hash `tools/contact_census.py`
//! mirrored from `torogao-format`'s jsonfmt).

pub mod canon;
pub mod glbkit;
pub mod pyjson;
