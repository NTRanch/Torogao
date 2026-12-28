//! torogao-motion-matching — motion matching over
//! `torogao-motion-clip/2`: a pose-search database, trajectory +
//! pose features, open/closed-loop stitch drives, the authored
//! locomotion corpus builder, and the evaluation runners.
//!
//! Rust port of the former `tools/motion-matching` Python tools
//! (mm.py, mm_cli.py, stitch_closed.py, analyse_picks.py,
//! build_corpus.py, make_manifest.py, run_eval.py,
//! run_eval_tranche.py, suppl_eval.py, suppl_eval_tranche.py).
//! mm.py's documented CLI surface does not exist in the Python
//! file (it imports argparse but defines no entry point), so it
//! ports as the library core only; every other tool keeps its CLI
//! surface as a bin of the same name. Behaviour is gated by
//! differentials against the Python ground truth of record — the
//! committed corpus/ and eval/ artefacts, which the Python tools
//! reproduce byte-identically on live main (verified 2026-12-28),
//! plus captured analyse_picks outputs under tests/gt/.
//!
//! Bounds: clip ranges, channel counts and corpus sizes are
//! validated on load; all searches are linear over the bounded
//! database. No unsafe code.

#![forbid(unsafe_code)]

pub mod analyse;
pub mod corpus;
pub mod drive;
pub mod eval;
pub mod manifest;
pub mod mm;
pub mod pyjson;
pub mod rng;
pub mod stitch;

use std::path::PathBuf;

/// Errors returned by the motion-matching tools. Expected
/// failures are typed errors, never panics (Tiger Style).
#[derive(Debug)]
pub enum MmError {
    /// Input failed validation; message is bounded context.
    Invalid(String),
    /// An I/O or JSON failure on a named file.
    Io { path: String, message: String },
}

impl std::fmt::Display for MmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MmError::Invalid(m) => write!(f, "invalid input: {m}"),
            MmError::Io { path, message } => write!(f, "io {path}: {message}"),
        }
    }
}

impl std::error::Error for MmError {}

/// Convenience alias for tool results.
pub type Result<T> = std::result::Result<T, MmError>;

/// Resolve the motion-matching lane root for a bin: `--root`
/// argument, else `$MM_ROOT`, else `tools/motion-matching` under
/// the working directory when it exists, else the working
/// directory itself. (The Python tools locate themselves by file
/// path; the Rust bins take the root explicitly.)
pub fn lane_root(args: &[String]) -> (PathBuf, Vec<String>) {
    let mut rest: Vec<String> = Vec::new();
    let mut root: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--root" && i + 1 < args.len() {
            root = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            rest.push(args[i].clone());
            i += 1;
        }
    }
    if let Some(r) = root {
        return (r, rest);
    }
    if let Ok(env_root) = std::env::var("MM_ROOT") {
        if !env_root.is_empty() {
            return (PathBuf::from(env_root), rest);
        }
    }
    let cwd_tool = PathBuf::from("tools").join("motion-matching");
    if cwd_tool.join("corpus").is_dir() {
        return (cwd_tool, rest);
    }
    (PathBuf::from("."), rest)
}

/// Bin entry-point helper: run, print the error, exit non-zero.
pub fn run_main(f: impl FnOnce() -> Result<()>) {
    if let Err(e) = f() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
