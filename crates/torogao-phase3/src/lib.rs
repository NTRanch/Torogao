//! torogao Phase 3 Step 1 — the mesh command core
//! (NTRanch tree). Behaviour spec: SPEC §2 (mesh command
//! core), §3 (stroke data model and the seven brushes),
//! §9 step 1 (this landing's scope — the core at ONE
//! level; multiresolution, retopo, UV and the rasterised
//! viewport are Steps 2–4 and are not claimed here).
//!
//! Every mesh mutation is a named command on a command
//! stack in the Phase 2 discipline: delta undo records
//! (SPEC §2.2.1), the per-command cost law (§2.2.2), and
//! a per-section incremental digest (§2.2.3) maintained
//! under torogao's definition-preserving identity rule
//! as landed in Phase 2 cure C-1 — the incremental
//! digest's recomposition is byte-identical to the cold
//! definition (SHA-256 over the document's canonical
//! bytes), pinned by test after every command.
//!
//! Faces over the one stack: the library itself (code),
//! `torogao-phase3-cli` (headless), `torogao-phase3-tui`,
//! `torogao-phase3-gui` (editor surface at viewport-MODEL
//! level — the rasterised viewport + pointer stroke path
//! is Step 4 and is NOT claimed), and
//! `torogao-phase3-mcp` (tool census == command census).
//!
//! Determinism (SPEC §3.3): brushes are pure functions
//! of (mesh state, stroke data); vertices are visited in
//! index order, samples in recorded order, all arithmetic
//! is f32 in the stated order, and no hash-map iteration
//! influences geometry, ordering, or accumulation (the
//! spatial grid's candidates are sorted into index order
//! before any use).

#![forbid(unsafe_code)]

pub mod bench;
pub mod brush;
pub mod core;
pub mod doc;
pub mod script;
pub mod stroke;

pub use core::{CAPABILITIES, Command, MeshStack, Outcome};
pub use doc::MeshDoc;
pub use stroke::Stroke;

/// Canonical JSON bytes for a serde value: object keys
/// sorted at every depth, no insignificant whitespace.
/// (The Phase 2 document discipline, applied to meshes.)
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
