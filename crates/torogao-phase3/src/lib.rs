//! torogao Phase 3 Steps 1–3 — the mesh command core,
//! the multiresolution stack, retopo, UV and the
//! bounded repair set (NTRanch tree).
//! Behaviour spec: SPEC §2 (mesh command core), §3
//! (stroke data model and the seven brushes), §4
//! (multiresolution), §5 (retopo), §6 (UV + bounded
//! repair), §9 steps 1–3 (this landing's scope; the
//! rasterised viewport is Step 4 and is not claimed
//! here).
//!
//! Step 2: the document carries a base mesh (level 0)
//! and subdivision levels above it, built by the named
//! command `mesh.sculpt.set_level` through the
//! deterministic 1-to-4 quad split stated in
//! `doc::MeshDoc::subdivided` (linear split; positions,
//! UV, mask and skin weights propagated to every new
//! vertex by the stated averaging rule — zero attribute
//! orphans by construction). Displacements are stored
//! per level: a stroke applies at its recorded level
//! to that level's buffer only, and undoing it touches
//! no other level. Per-level delta records and
//! per-section incremental digests extend the Step 1
//! discipline: the combined stack hash is the single
//! level's hash when only one level is built (the
//! Step 1 definition, unchanged) and a recomposition
//! over every level's digest above that, with
//! incremental == cold pinned after every command.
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

pub mod audit;
pub mod bench;
pub mod brush;
pub mod core;
pub mod doc;
pub mod repair;
pub mod retopo;
pub mod script;
pub mod stroke;
pub mod uv;

pub use audit::{AuditConfig, CoplanarPair, FloatingIsland, MeshAudit, audit_mesh};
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
