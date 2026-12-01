//! torogao-comfy — the C1 driver for a local ComfyUI backend.
//!
//! This crate implements the estate contract for driving a
//! local ComfyUI as a governed tool (`comfyui-contract-c1-
//! 20261126/CONTRACT.md`, "C1") as the third engine of the
//! gen-seat broker: the broker stays the only door, and this
//! crate is its comfy route's engine — declaration
//! validation, registry lookup by hash, artefact verification
//! at the execution boundary, instance custody, submission,
//! polling, and output freeze into C1 job records.
//!
//! The lifecycle is C1 §2 with no skipped states:
//!
//! ```text
//! declared ──► submitted ──► approved ──► executing ──► recorded
//! ```
//!
//! Nothing executes from submission alone: an execution
//! requires an approval bound to the exact job hash (a per-job
//! approval, or a scoped standing approval naming workflow
//! hashes + requester + expiry — DESIGN §2.3). Every artefact
//! is named by SHA-256, never by filename (C1 §5); every
//! fetch is declared before approval (C1 §4); the registered
//! copy of a workflow is what runs (C1 §6).
//!
//! Bounds (named, per the Tiger Style contract): a
//! declaration is at most [`DECLARATION_BYTES_MAX`] bytes on
//! the wire; a job's round budget is at most
//! [`ROUND_BUDGET_MAX`]; one fetch is at most
//! [`FETCH_BYTES_MAX`]; a single frozen output is at most
//! [`OUTPUT_BYTES_MAX`]; polling one round is bounded by the
//! driver's configured deadline.
//!
//! The crate is backend-shaped, not vendor-shaped (C1 §9.3):
//! execution goes through the [`backend::Backend`] trait. The
//! gated surface is the stub backend (the T2 stub-driver
//! pattern); [`backend::HttpBackend`] is the loopback
//! ComfyUI client the broker drives in production.

#![forbid(unsafe_code)]

pub mod backend;
pub mod custody;
pub mod declaration;
pub mod driver;
pub mod registry;

use std::io::Read;
use std::path::Path;

pub use declaration::{Declaration, Lane, parse_declaration};
pub use driver::{Driver, DriverConfig};

/// The largest declaration document, in bytes, the parser
/// will accept (the broker enforces the same order of bound
/// on its request bodies; a declaration is a page of JSON,
/// not a payload).
pub const DECLARATION_BYTES_MAX: usize = 1 << 20;

/// The largest round budget a declaration may name. A round
/// is a full backend generation; sixteen is far beyond any
/// strike's needs and keeps a bad declaration from queueing
/// an afternoon of GPU time.
pub const ROUND_BUDGET_MAX: u32 = 16;

/// The largest single declared fetch, in bytes (a big
/// checkpoint is ~15 GiB; the ceiling leaves room and still
/// bounds a typo'd declaration).
pub const FETCH_BYTES_MAX: u64 = 64 << 30;

/// The largest single output the driver will freeze, in
/// bytes (TRELLIS GLBs have been observed at ~250 MB; the
/// ceiling is 4 GiB).
pub const OUTPUT_BYTES_MAX: u64 = 4 << 30;

/// The most files one discovery pass fingerprints.
pub const DISCOVERY_FILES_MAX: usize = 4096;

/// A refusal in the C1 §8 vocabulary. The `kind` name is the
/// contract surface — callers and tests read it verbatim —
/// and `detail` carries the bounded human context (expected
/// vs. actual hashes, the named field, the state at refusal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The refusal's name (C1 §8, or a documented driver
    /// extension).
    pub kind: RefusalKind,
    /// Bounded detail: what was expected, what was found.
    pub detail: String,
}

impl Refusal {
    /// Build a refusal of `kind` with `detail`.
    pub fn new(kind: RefusalKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.kind.name(), self.detail)
    }
}

impl std::error::Error for Refusal {}

/// The refusal vocabulary (C1 §8). `Validation` and
/// `FinaliseMismatch` are driver extensions for failures the
/// contract describes but does not name (declaration-shape
/// errors, and a finalisation confirmation that does not
/// bind to the nominated output); every other variant is a
/// C1 §8 name, verbatim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalKind {
    /// C1 §8: a fetch not present in the approved fetch list.
    UndeclaredDownload,
    /// C1 §8: bytes do not match the declared SHA-256.
    HashMismatch,
    /// C1 §8: execution attempted without a live approval.
    UnapprovedExecution,
    /// C1 §8: workflow bytes differ from the approved hash.
    WorkflowDrift,
    /// C1 §8: an approval presented for another job, or
    /// re-presented after consumption (an integrity event).
    ApprovalReplay,
    /// C1 §8: a declared fetch's bytes fail its hash.
    FetchIntegrityFailure,
    /// C1 §8: a workflow hash with no registered copy.
    UnregisteredWorkflow,
    /// C1 §8: a node type outside the allowlist.
    NodeNotAllowlisted,
    /// C1 §8: a required workflow input is unbound.
    UnboundParameter,
    /// C1 §8: a round would exceed the round budget.
    BudgetExceeded,
    /// C1 §8: an idempotency key reused with a different
    /// declaration.
    IdempotencyConflict,
    /// C1 §8: the backend is not reachable (a failure, not a
    /// refusal — the job is recoverable).
    BackendUnreachable,
    /// Driver extension: the declaration is malformed or
    /// fails a validation the contract does not name.
    Validation,
    /// Driver extension: a finalisation confirmation does
    /// not name an output of the job it claims to finalise.
    FinaliseMismatch,
}

impl RefusalKind {
    /// The wire name, verbatim from C1 §8 where the kind is
    /// a contract name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::UndeclaredDownload => "undeclared_download",
            Self::HashMismatch => "hash_mismatch",
            Self::UnapprovedExecution => "unapproved_execution",
            Self::WorkflowDrift => "workflow_drift",
            Self::ApprovalReplay => "approval_replay",
            Self::FetchIntegrityFailure => "fetch_integrity_failure",
            Self::UnregisteredWorkflow => "unregistered_workflow",
            Self::NodeNotAllowlisted => "node_not_allowlisted",
            Self::UnboundParameter => "unbound_parameter",
            Self::BudgetExceeded => "budget_exceeded",
            Self::IdempotencyConflict => "idempotency_conflict",
            Self::BackendUnreachable => "backend_unreachable",
            Self::Validation => "validation",
            Self::FinaliseMismatch => "finalise_mismatch",
        }
    }
}

/// Convenience constructor for a [`Refusal`].
pub fn refuse(kind: RefusalKind, detail: impl Into<String>) -> Refusal {
    Refusal::new(kind, detail)
}

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// SHA-256 of a file's bytes, streamed in bounded chunks —
/// the fingerprint the verification point compares against
/// a declaration. Returns the hex digest and the byte count.
pub fn sha256_file(path: &Path) -> std::io::Result<(String, u64)> {
    use sha2::Digest;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = [0u8; 1 << 16];
    let mut total: u64 = 0;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        total += read as u64;
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    Ok((out, total))
}

/// The canonical bytes of a JSON value under the registry
/// form `json-sort-keys-compact-utf8-v1` (C1 §6.1): sorted
/// keys, compact separators, UTF-8, no trailing newline.
/// The key sort is explicit (see `sort_keys`): serde_json's
/// map order is a feature-dependent default - sorted for the
/// BTreeMap-backed map, insertion order under
/// `preserve_order`, which workspace feature unification
/// can switch on from another crate - and the canonical
/// form must not depend on which features happen to be
/// enabled. The registry load gate proves the result
/// against the M1 hashes.
pub fn canonical_bytes(value: &serde_json::Value) -> Vec<u8> {
    let sorted = sort_keys(value);
    serde_json::to_vec(&sorted).expect("a JSON value always serialises")
}

/// `value` rebuilt with every object's keys in sorted
/// order, recursively: keys are collected into a BTreeMap
/// and reinserted in that order, so serialisation emits
/// sorted keys whether the map is BTreeMap-backed or
/// insertion-ordered.
fn sort_keys(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let sorted: serde_json::Map<String, serde_json::Value> = map
                .iter()
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_iter()
                .map(|(key, val)| (key.clone(), sort_keys(val)))
                .collect();
            serde_json::Value::Object(sorted)
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(sort_keys).collect())
        }
        other => other.clone(),
    }
}

/// Whether `text` is exactly 64 lowercase-or-uppercase hex
/// characters (a SHA-256 in text form).
pub fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The pixel dimensions of a PNG byte string, from its IHDR
/// — the only part of the format the records cite. `None`
/// for anything that is not a PNG with an IHDR.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 24 || bytes[..8] != PNG_SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
}

/// Read-only model discovery (C1 §4.4): fingerprint the
/// model files under `dir` and return `(path, sha256)`
/// candidates. Discovery loads no weights, creates no
/// files, and authorises nothing — a discovered hash
/// becomes usable only by being named in a later approved
/// declaration. Bounded by [`DISCOVERY_FILES_MAX`].
pub fn discover(dir: &Path) -> std::io::Result<Vec<(std::path::PathBuf, String)>> {
    const MODEL_EXTS: [&str; 5] = ["safetensors", "pth", "ckpt", "gguf", "sft"];
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let is_model = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| MODEL_EXTS.contains(&e.to_ascii_lowercase().as_str()));
            if is_model && found.len() < DISCOVERY_FILES_MAX {
                let (hash, _) = sha256_file(&path)?;
                found.push((path, hash));
            }
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_bytes_sorts_keys_and_compacts() {
        let value = serde_json::json!({"b": 1, "a": [1.0, "x"]});
        assert_eq!(canonical_bytes(&value), br#"{"a":[1.0,"x"],"b":1}"#);
    }

    #[test]
    fn refusal_names_are_the_contracts() {
        assert_eq!(RefusalKind::HashMismatch.name(), "hash_mismatch");
        assert_eq!(RefusalKind::ApprovalReplay.name(), "approval_replay");
        assert_eq!(
            RefusalKind::UnregisteredWorkflow.name(),
            "unregistered_workflow"
        );
    }
}
