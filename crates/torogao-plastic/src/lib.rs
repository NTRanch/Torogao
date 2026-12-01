//! torogao-plastic — the paint-side binding of the Plastic
//! route (OpenToonz adaptation walk Item 8, §2.8).
//!
//! The deformer lives in the shared core (`lumen-plastic/1`):
//! a bone-skinned 2D mesh over a paint/raster document, bound
//! to its source *by content hash*. This crate is the torogao
//! half of that contract: given a live `torogao-paint`
//! document, it derives the binding a puppet document carries
//! in its `source` object — asset id, SHA-256, dimensions —
//! field-for-field the shared format's `SourceBinding`.
//!
//! The hash is defined over the document's saved container
//! (`torogao-paint/1`): the files `save_document` writes, in
//! write order (`base.png` when the base is a raster, then
//! `ops.ron`, `layers.ron`, `header.ron`), each framed as
//! name, a zero byte, the length as little-endian u64, and the
//! bytes. The container's serialization is deterministic (no
//! ambient data enters it), so the binding is stable across a
//! save/load round trip — the property the frozen puppet's
//! hash relies on, and the property this crate's tests plant
//! as their control.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use torogao_paint::{Document, PaintResult, load_document, save_document};

/// The `source` object of a `lumen-plastic/1` document,
/// derived from a torogao-paint document. Serializes with
/// exactly the shared format's field names, so it embeds in a
/// puppet document verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlasticSourceBinding {
    /// Asset identifier of the source paint document.
    pub asset_id: String,
    /// Lowercase hex SHA-256 over the framed container files,
    /// as defined in this crate's documentation.
    pub sha256: String,
    /// Source document width in pixels.
    pub width: u32,
    /// Source document height in pixels.
    pub height: u32,
}

/// The container files in save order; a file that the save did
/// not write (an absent `base.png` for a non-raster base) is
/// skipped, so the framing covers exactly what was written.
const CONTAINER_FILES: [&str; 4] = ["base.png", "ops.ron", "layers.ron", "header.ron"];

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> PathBuf {
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "torogao-plastic-binding-{}-{n}",
        std::process::id()
    ))
}

/// Derives the Plastic source binding for a paint document.
///
/// The document is saved to a scratch container to obtain its
/// canonical bytes; the scratch directory is removed before
/// returning. `asset_id` is the caller's name for the document
/// — the binding records it verbatim, as the shared format
/// requires.
pub fn binding_for(doc: &mut Document, asset_id: &str) -> PaintResult<PlasticSourceBinding> {
    let dir = temp_dir();
    let result = binding_via_container(doc, asset_id, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn binding_via_container(
    doc: &mut Document,
    asset_id: &str,
    dir: &std::path::Path,
) -> PaintResult<PlasticSourceBinding> {
    save_document(doc, dir)?;
    let mut hasher = Sha256::new();
    for name in CONTAINER_FILES {
        let path = dir.join(name);
        if !path.exists() {
            continue;
        }
        let bytes = std::fs::read(&path)
            .map_err(|err| torogao_paint::PaintError::io("read", &path, &err))?;
        hasher.update(name.as_bytes());
        hasher.update([0u8]);
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    let digest = hasher.finalize();
    let mut sha256 = String::with_capacity(64);
    for byte in digest {
        sha256.push_str(&format!("{byte:02x}"));
    }
    Ok(PlasticSourceBinding {
        asset_id: asset_id.to_string(),
        sha256,
        width: doc.width(),
        height: doc.height(),
    })
}

/// Convenience for the round-trip property: load a saved
/// container and derive its binding. Two bindings derived from
/// the same document — before save and after load — are equal;
/// that equality is the frozen puppet's guarantee.
pub fn binding_for_saved(
    dir: &std::path::Path,
    asset_id: &str,
) -> PaintResult<PlasticSourceBinding> {
    let mut doc = load_document(dir)?;
    binding_for(&mut doc, asset_id)
}
