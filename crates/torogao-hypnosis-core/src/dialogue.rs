//! Dialogue-graph system (S1).
//!
//! The estate dialogue surface — frozen document format, closed
//! effect/gate vocabulary, deterministic interpreter — lives in
//! the torogao-general `torogao-dialogue` crate (G1) and is
//! re-exported here so the title core addresses it under one name.
//! Title-specific state (the gate oracle over CM/economy state)
//! lands with S2.

pub use torogao_dialogue as surface;
pub use torogao_dialogue::{DialogueDocument, Effect, GateCondition, NodeKind};
