//! gm-player: the GameMaker build route for the corpus (G-T7).
//!
//! Loads a GameMaker `data.win` (FORM container), censuses its
//! chunks, and steps every room as a deterministic scene trace:
//! room name/size, instance placements, layer names. GML bytecode
//! (the CODE chunk) is measured and reported, never executed —
//! the GML VM is the named follow-on in GT7-DESIGN.md.

#![forbid(unsafe_code)]

pub mod form;
pub mod scene;
