//! torogao Phase 2 editor core (NTRanch tree).
//!
//! Behaviour spec: DESIGN §3 (three-surface law — here
//! four faces plus MCP over ONE command stack), §6
//! Phase 2 (by-hand authoring: the editors). The editor
//! exists as a command-stack application over the Phase 1
//! capability core (`torogao-phase1`): every mutation is
//! a named command with execute/undo/redo; there is no
//! direct-mutation path.
//!
//! Faces over the one stack: the library itself (code),
//! `torogao-phase2-cli` (headless), `torogao-phase2-tui`
//! (terminal), `torogao-phase2-gui` (the editor surface
//! at viewport-MODEL level — the rasterised viewport is
//! NOT claimed by this landing and returns to the parity
//! ledger by name), and `torogao-phase2-mcp` (MCP tools
//! on the same stack; the tool census equals the command
//! census).
//!
//! Determinism: all document math is integer milli-units;
//! the exported artefact is canonical JSON and its
//! SHA-256 is the artefact identity on every face.

#![forbid(unsafe_code)]

pub mod bench;
pub mod core;
pub mod corpus;
pub mod doc;
pub mod register_bind;
pub mod script;

pub use core::{CAPABILITIES, Command, EditorStack, Outcome};
pub use doc::EditorDoc;

/// Canonical JSON bytes for a serde value: object keys
/// sorted at every depth, no insignificant whitespace.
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
