//! Candidate filing: where generative output is allowed to land.
//!
//! Generator discipline, made structural. The keeper anchor is a
//! hash-pinned file on disk; a candidate is filed BESIDE it, under
//! `<anchor dir>/candidates/<route>/<seq>/`, with a manifest that
//! records the anchor's hash, the candidate's hash, the route, the
//! seed, and the licence fence. The store:
//!
//! - hashes the anchor before and after filing and refuses if it
//!   changed (the anchor is never written by this code — the second
//!   hash proves it);
//! - refuses any target path that resolves to the anchor itself;
//! - labels every candidate `"construction"` class and
//!   `"candidate-pending-owner-verdict"` status, in the manifest,
//!   on disk, where any later tool must read it before use.
//!
//! Canon changes only when the Owner gives a keeper verdict and a
//! human (or a later, separately-gated step) promotes a candidate.
//! Nothing in this crate promotes.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::checklist::ChecklistReport;
use crate::generate::write_atomic;

/// Candidate manifest format tag.
pub const CANDIDATE_FORMAT: &str = "torogao-l2d-candidate/1";
/// Frame class of every filed candidate (estate frame classes:
/// fixture / construction / finished — candidates are never
/// finished-class).
pub const CANDIDATE_CLASS: &str = "construction";
/// Status of every filed candidate until the Owner rules.
pub const CANDIDATE_STATUS: &str = "candidate-pending-owner-verdict";
/// Per-route candidate sequence cap.
pub const SEQUENCE_MAX: u32 = 999;

/// Which generative leg produced a candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CandidateRoute {
    /// M1: generative A-pose redraw of an intake illustration.
    APoseRedraw,
    /// M4b: generative completion of a hidden wide surface.
    WideSurfaceCompletion,
}

impl CandidateRoute {
    /// Directory slug under `candidates/`.
    pub fn slug(&self) -> &'static str {
        match self {
            CandidateRoute::APoseRedraw => "a-pose-redraw",
            CandidateRoute::WideSurfaceCompletion => "wide-surface-completion",
        }
    }

    /// Mechanism tag recorded on the manifest.
    pub fn mechanism(&self) -> &'static str {
        match self {
            CandidateRoute::APoseRedraw => "M1",
            CandidateRoute::WideSurfaceCompletion => "M4b",
        }
    }
}

/// The manifest written beside every candidate PNG.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateManifest {
    /// Format tag; always [`CANDIDATE_FORMAT`].
    pub format: String,
    /// Frame class; always [`CANDIDATE_CLASS`].
    pub class: String,
    /// Verdict status; always [`CANDIDATE_STATUS`] at filing.
    pub status: String,
    /// The mechanism that produced the candidate (M1 / M4b).
    pub mechanism: String,
    /// The producing route's slug.
    pub route: String,
    /// The producing route's human label.
    pub route_label: String,
    /// The anchor's file name.
    pub anchor_file_name: String,
    /// SHA-256 of the anchor, taken at filing and re-verified
    /// after the candidate was written.
    pub anchor_sha256: String,
    /// The candidate's file name.
    pub candidate_file_name: String,
    /// SHA-256 of the candidate PNG.
    pub candidate_sha256: String,
    /// The seed the strike ran with (the route is deterministic).
    pub seed: u32,
    /// The licence fence the candidate carries.
    pub licence_fence: String,
    /// The checklist report on the anchor, when the leg ran one
    /// (the redraw leg files the report that routed it).
    pub checklist: Option<ChecklistReport>,
}

/// What filing produced: paths and hashes for the caller's record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateRecord {
    /// The candidate PNG's path.
    pub candidate_path: PathBuf,
    /// The candidate manifest's path.
    pub manifest_path: PathBuf,
    /// SHA-256 of the anchor (verified unchanged by the filing).
    pub anchor_sha256: String,
    /// SHA-256 of the candidate PNG.
    pub candidate_sha256: String,
}

/// A filing failure. The refusal variants are the discipline
/// working as designed, not errors to retry past.
#[derive(Debug)]
pub enum StoreError {
    /// Local I/O failed.
    Io(std::io::Error),
    /// The anchor file does not exist.
    AnchorMissing {
        /// The anchor path that was expected.
        path: PathBuf,
    },
    /// The anchor's hash changed during filing. Nothing about the
    /// candidate is trusted; the caller stops.
    AnchorChanged {
        /// Hash before filing.
        before: String,
        /// Hash after filing.
        after: String,
    },
    /// The resolved candidate path is the anchor itself. Refused
    /// by construction; reaching this means a caller bug.
    WouldOverwriteAnchor,
    /// The route's sequence space is exhausted.
    SequenceExhausted,
    /// The manifest could not be serialized.
    Json(serde_json::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Io(error) => write!(f, "candidate store i/o: {error}"),
            StoreError::AnchorMissing { path } => {
                write!(f, "keeper anchor not found at {}", path.display())
            }
            StoreError::AnchorChanged { before, after } => {
                write!(
                    f,
                    "keeper anchor changed during filing ({before} -> {after})"
                )
            }
            StoreError::WouldOverwriteAnchor => {
                write!(f, "candidate path resolves to the keeper anchor; refused")
            }
            StoreError::SequenceExhausted => {
                write!(f, "candidate sequence space exhausted for this route")
            }
            StoreError::Json(error) => write!(f, "candidate manifest json: {error}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        StoreError::Io(error)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> Self {
        StoreError::Json(error)
    }
}

/// SHA-256 of a byte string, lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// File one candidate beside its keeper anchor.
///
/// `anchor` is read (never written) for hashing. The candidate
/// lands at `<anchor dir>/candidates/<route slug>/<seq:03>/`
/// as `candidate.png` with `candidate.json` beside it. `route` in
/// the manifest is the generator's route identity; `checklist`
/// carries the gate report that routed the leg, when there is one.
#[allow(clippy::too_many_arguments)]
pub fn file_candidate(
    anchor: &Path,
    png_bytes: &[u8],
    route_kind: CandidateRoute,
    route_slug: &str,
    route_label: &str,
    seed: u32,
    licence_fence: &str,
    checklist: Option<ChecklistReport>,
) -> Result<CandidateRecord, StoreError> {
    if !anchor.is_file() {
        return Err(StoreError::AnchorMissing {
            path: anchor.to_path_buf(),
        });
    }
    let anchor_bytes = std::fs::read(anchor)?;
    let anchor_sha256 = sha256_hex(&anchor_bytes);
    let anchor_dir = anchor.parent().unwrap_or_else(|| Path::new("."));
    let route_dir = anchor_dir.join("candidates").join(route_kind.slug());
    std::fs::create_dir_all(&route_dir)?;
    let sequence = next_sequence(&route_dir)?;
    let slot_dir = route_dir.join(format!("{sequence:03}"));
    std::fs::create_dir_all(&slot_dir)?;
    let candidate_path = slot_dir.join("candidate.png");
    if same_file(&candidate_path, anchor) {
        return Err(StoreError::WouldOverwriteAnchor);
    }
    write_atomic(&candidate_path, png_bytes)?;
    let candidate_sha256 = sha256_hex(png_bytes);
    let manifest = CandidateManifest {
        format: CANDIDATE_FORMAT.to_string(),
        class: CANDIDATE_CLASS.to_string(),
        status: CANDIDATE_STATUS.to_string(),
        mechanism: route_kind.mechanism().to_string(),
        route: route_slug.to_string(),
        route_label: route_label.to_string(),
        anchor_file_name: anchor
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        anchor_sha256: anchor_sha256.clone(),
        candidate_file_name: "candidate.png".to_string(),
        candidate_sha256: candidate_sha256.clone(),
        seed,
        licence_fence: licence_fence.to_string(),
        checklist,
    };
    let manifest_path = slot_dir.join("candidate.json");
    write_atomic(
        &manifest_path,
        serde_json::to_string_pretty(&manifest)?.as_bytes(),
    )?;
    let after = sha256_hex(&std::fs::read(anchor)?);
    if after != anchor_sha256 {
        return Err(StoreError::AnchorChanged {
            before: anchor_sha256,
            after,
        });
    }
    Ok(CandidateRecord {
        candidate_path,
        manifest_path,
        anchor_sha256,
        candidate_sha256,
    })
}

/// The next free sequence number in a route directory: one past
/// the highest existing numeric slot, capped at [`SEQUENCE_MAX`].
fn next_sequence(route_dir: &Path) -> Result<u32, StoreError> {
    let mut highest: u32 = 0;
    for entry in std::fs::read_dir(route_dir)? {
        let entry = entry?;
        if let Ok(number) = entry.file_name().to_string_lossy().parse::<u32>() {
            highest = highest.max(number);
        }
    }
    let next = highest + 1;
    if next > SEQUENCE_MAX {
        return Err(StoreError::SequenceExhausted);
    }
    Ok(next)
}

/// True when both paths name the same file (canonical equality,
/// falling back to literal equality for a not-yet-existing path).
fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::GeneratedImage;

    fn generated() -> GeneratedImage {
        GeneratedImage {
            png_bytes: vec![0x89, 0x50, 0x4e, 0x47],
            route: "test-route",
            route_label: "test route",
            seed: 7,
            licence_fence: "test fence",
        }
    }

    #[test]
    fn candidate_files_beside_the_anchor_and_the_anchor_is_untouched() {
        let dir =
            std::env::temp_dir().join(format!("torogao-l2d-intake-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let anchor = dir.join("keeper.png");
        std::fs::write(&anchor, b"anchor-bytes").expect("anchor");
        let image = generated();
        let record = file_candidate(
            &anchor,
            &image.png_bytes,
            CandidateRoute::APoseRedraw,
            image.route,
            image.route_label,
            image.seed,
            image.licence_fence,
            None,
        )
        .expect("filed");
        assert_eq!(
            std::fs::read(&anchor).expect("anchor read"),
            b"anchor-bytes"
        );
        assert_eq!(record.anchor_sha256, sha256_hex(b"anchor-bytes"));
        assert!(
            record
                .candidate_path
                .ends_with("candidates/a-pose-redraw/001/candidate.png")
        );
        let manifest: CandidateManifest =
            serde_json::from_slice(&std::fs::read(&record.manifest_path).expect("manifest read"))
                .expect("manifest parse");
        assert_eq!(manifest.class, "construction");
        assert_eq!(manifest.status, "candidate-pending-owner-verdict");
        assert_eq!(manifest.mechanism, "M1");
        // A second filing takes the next sequence slot.
        let second = file_candidate(
            &anchor,
            &image.png_bytes,
            CandidateRoute::APoseRedraw,
            image.route,
            image.route_label,
            image.seed,
            image.licence_fence,
            None,
        )
        .expect("filed second");
        assert!(second.candidate_path.to_string_lossy().contains("002"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_anchor_refuses() {
        let missing = PathBuf::from("/nonexistent/keeper.png");
        let image = generated();
        let result = file_candidate(
            &missing,
            &image.png_bytes,
            CandidateRoute::WideSurfaceCompletion,
            image.route,
            image.route_label,
            image.seed,
            image.licence_fence,
            None,
        );
        assert!(matches!(result, Err(StoreError::AnchorMissing { .. })));
    }
}
