//! `environment/1` factory (commission C5) — levels as pieces,
//! assembled and traversable.
//!
//! A level is an inventory before it is a scene: a catalogue of kit
//! pieces (named connectors, authored traversal surface and
//! collision, palette/material anchors), a lock (scale references
//! declared before layout), and a level spec that places pieces and
//! authors the traversal half (playable bounds, spawns, exits,
//! interactives, camera bounds) as data. Assembly is deterministic;
//! the checker runs the factory's connector-parity gate (A-G2) and
//! the traversal gates T-G1 (walk), T-G2 (containment), T-G4
//! (collision census), T-G5 (camera) — the gates the
//! level-construction skill specifies. The assembled level freezes
//! as a canonical `level-factory/1` text record under a SHA-256
//! freeze hash; a tampered record is refused by name.
//!
//! Dual usability (estate doctrine): the library API is the
//! code surface, drivable to surgical precision; the `env-factory`
//! binary plus hand-edited JSON specs are the by-hand surface, and
//! both run the identical gates.

pub mod assemble;
pub mod check;
pub mod model;
pub mod record;
pub mod sha256;

pub use assemble::{Assembled, assemble};
pub use check::{GateResult, all_pass, check_all};
pub use model::{Catalogue, LevelSpec, Refusal};
pub use record::{emit_record, verify_record};

/// Full pipeline from JSON texts: parse, assemble, check, freeze.
/// Returns the canonical record and the gate results.
pub fn build(catalogue_json: &str, spec_json: &str) -> Result<(String, Vec<GateResult>), Refusal> {
    let catalogue = Catalogue::load(catalogue_json)?;
    let spec = LevelSpec::load(spec_json)?;
    let asm = assemble(&spec, &catalogue)?;
    let gates = check_all(&spec, &asm);
    let rec = emit_record(&spec, &catalogue, &asm, &gates);
    Ok((rec, gates))
}
