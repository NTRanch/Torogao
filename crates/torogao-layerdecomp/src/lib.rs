//! torogao-layerdecomp: the authored decomposition compiler.
//!
//! One finished character still (PNG) + one authored
//! `decomp-spec/1` compiles into a `layerset/1` package:
//! per-layer cropped RGBA whose pixels carry per-pixel
//! provenance, a regular-grid mesh + UVs per layer, a packed
//! atlas, a rest recomposite, and a measured verification
//! report. The compile is deterministic: same spec + same
//! source gives a byte-identical package.
//!
//! The honesty backbone (design gate, hatch
//! `layer-decomposition-tool-20261228/DESIGN-GATE.md`): a
//! layer's *observed region* is computed, never assumed — its
//! authored footprint minus the opaque footprints of every
//! layer above it in draw order. Only observed pixels are
//! source pixels. Everything else in the footprint is a
//! completion region, and any pixel placed there is invented
//! and recorded as such, per pixel, forever.
//!
//! Identity layers and identity zones receive no route or
//! extension pixels — their unobserved pixels stay transparent
//! and are counted as `incomplete`. Completion is a separate
//! stage (`plan-completion` / `ingest-completion`), never part
//! of `compile`, and is confined by construction to
//! rest-hidden, non-identity regions, proven by diff gates on
//! every ingestion.
//!
//! Every refusal is named: an error's message starts with a
//! stable NAME token followed by `: ` and the detail.

pub mod completion;
pub mod export;
pub mod import;
pub mod package;
pub mod raster;
pub mod spec;

use sha2::{Digest, Sha256};

/// A named refusal. The message always starts with a stable
/// NAME token (e.g. `SOURCE_HASH_MISMATCH: ...`).
#[derive(Debug)]
pub struct Refusal(pub String);

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

pub type Result<T> = std::result::Result<T, Refusal>;

/// Build a named refusal.
pub fn refuse<T>(name: &str, detail: impl std::fmt::Display) -> Result<T> {
    Err(Refusal(format!("{name}: {detail}")))
}

/// SHA-256 of a byte slice, lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Read a file, or refuse by name.
pub fn read_file(path: &std::path::Path, what: &str) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| {
        Refusal(format!(
            "READ_FAILED: cannot read {what} {}: {e}",
            path.display()
        ))
    })
}

/// Write a file, creating parent directories, or refuse by name.
pub fn write_file(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            Refusal(format!(
                "WRITE_FAILED: cannot create {}: {e}",
                parent.display()
            ))
        })?;
    }
    std::fs::write(path, bytes).map_err(|e| {
        Refusal(format!(
            "WRITE_FAILED: cannot write {}: {e}",
            path.display()
        ))
    })
}
