//! torogao Phase 1 capability core (NTRanch tree).
//!
//! Behaviour spec (shared with the lumen tree's own
//! implementation; no code is shared): DESIGN §2 register
//! law (ratified 2026-12-25), §3 three-surface
//! architecture, §4 determinism contracts, §6 Phase 1.
//!
//! Surfaces: this crate's core plus three faces over one
//! command stack — `torogao-phase1-cli` (headless),
//! `torogao-phase1-tui` (terminal face), `torogao-phase1-gui`
//! (the Phase 2 editor foundation seeded as a MINIMAL
//! command-stack shell — a shell, not the full editor).
//! The MCP face is NOT added in this landing: torogao's
//! MCP servers are separate packages, untouched; the CLI
//! is the headless face and the MCP gap is recorded in
//! the parity ledger as a Phase 1 residual.

#![forbid(unsafe_code)]

pub mod blend;
pub mod core;
pub mod ik;
pub mod register;
pub mod script;

pub use blend::{BlendSpec, FrozenBlend};
pub use core::{CAPABILITIES, Command, CommandStack, Outcome, decide};
pub use register::{ProductionSpec, Register};

/// Canonical JSON bytes for a serde value: object keys
/// sorted at every depth, no insignificant whitespace.
/// The one canonicalisation every frozen hash in this
/// crate is taken over.
pub(crate) fn canonical_json(value: &serde_json::Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &serde_json::Value, out: &mut Vec<u8>) {
    match value {
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push(b'{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                let key_json = serde_json::to_string(key).unwrap_or_default();
                out.extend_from_slice(key_json.as_bytes());
                out.push(b':');
                write_canonical(&map[*key], out);
            }
            out.push(b'}');
        }
        serde_json::Value::Array(items) => {
            out.push(b'[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_canonical(item, out);
            }
            out.push(b']');
        }
        other => {
            let leaf = serde_json::to_string(other).unwrap_or_default();
            out.extend_from_slice(leaf.as_bytes());
        }
    }
}

/// SHA-256 hex over bytes (the frozen-hash primitive).
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}
