//! torogao-softbody-t2a — the tranche-2 production softbody
//! carrier builder and its proof driver.
//!
//! Rust port of the former `tools/softbody_t2a` Python tools
//! (build_carrier.py, proof_driver.py). `build-carrier` reads
//! Lana's admitted six-dial rig (verified by sha256), appends the
//! full PLAN SS8 template auxiliary bone set, authors production
//! PSD morphs for the press + seat families with SURFACE falloff
//! (signed distance to the region's contact-patch surface at
//! rest — never distance-to-bone), plus one deliberately
//! bone-falloff control morph the proof gate must FAIL, and
//! writes the carrier GLB with the full softbody declaration in
//! its extensions, plus the regions sidecar JSON. `proof-driver`
//! measures the authored morphs on the carrier under the PSD
//! weight law (weight = clamp(depth / max_depth), excess reported
//! in mm) and writes the scenario report JSON.
//!
//! Behaviour is gated by differentials against the Python ground
//! truth of record: the Python tools reproduce carrier sha256
//! ad9dc625… byte-identically across runs, and this port must
//! reproduce the carrier GLB, the regions sidecar and the proof
//! report byte for byte (see `pyjson` / `pynum` for the CPython
//! numeric and serialisation semantics that requires).
//!
//! Bounds: inputs are size-checked against the GLB chunk
//! headers and accessor counts before any read; region and
//! vertex counts come from the admitted rig itself. No unsafe
//! code.

#![forbid(unsafe_code)]

pub mod carrier;
pub mod glb;
pub mod proof;
pub mod pyjson;
pub mod pynum;

use std::fmt;
use std::path::PathBuf;

/// Errors returned by the softbody-t2a tools. Expected failures
/// are typed errors, never panics (Tiger Style).
#[derive(Debug)]
pub enum T2aError {
    /// A file could not be read or written.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// Input bytes do not have the structure the tools require.
    Malformed(String),
    /// The admitted rig's sha256 does not match the pin.
    HashMismatch { expected: String, actual: String },
    /// JSON parse failure (CPython `json` semantics).
    Json(String),
    /// A required field is absent from a parsed document.
    Missing(&'static str),
    /// The HOME environment variable is not set.
    NoHome,
}

impl fmt::Display for T2aError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            T2aError::Io { path, source } => {
                write!(f, "{}: {}", path.display(), source)
            }
            T2aError::Malformed(msg) => write!(f, "malformed input: {msg}"),
            T2aError::HashMismatch { expected, actual } => {
                write!(f, "source rig hash mismatch: {actual} != {expected}")
            }
            T2aError::Json(msg) => write!(f, "json: {msg}"),
            T2aError::Missing(field) => write!(f, "missing field: {field}"),
            T2aError::NoHome => write!(f, "HOME is not set"),
        }
    }
}

impl std::error::Error for T2aError {}

impl T2aError {
    pub fn io(path: &std::path::Path, source: std::io::Error) -> T2aError {
        T2aError::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// The user's home directory, mirroring CPython `Path.home()`
/// (which reads `$HOME` on POSIX).
pub fn home_dir() -> Result<PathBuf, T2aError> {
    match std::env::var_os("HOME") {
        Some(h) if !h.is_empty() => Ok(PathBuf::from(h)),
        _ => Err(T2aError::NoHome),
    }
}

/// Lowercase hex sha256 of `bytes`.
/// Lowercase hex encoding of raw bytes (no hashing).
pub fn hex_digest(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    hex_digest(&sha2::Sha256::digest(bytes))
}
