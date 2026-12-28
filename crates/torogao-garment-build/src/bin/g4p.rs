//! g4p — the G4-P gate harness entry point.
//!
//! DESIGN.md (posed-envelope-pose-dependent-20261203) section 4.1:
//! G4-P is the posed successor of the per-shell census gates. Its
//! census of record is the pershell instrument in the
//! posed-envelope3 crate (tools/g4p_census.py) — the same code the
//! /3 derivation reads demands through, so the gate and the fit can
//! never drift apart. Section 4.3 tranche T2 owes the
//! productisation of that census as ONE NAMED HARNESS ENTRY POINT
//! in garment-build's tooling; this binary is that entry point. It
//! is deliberately a wrapper, not a rewrite: promoting the census
//! into the Rust builder is explicitly outside the design's cost.
//!
//! Usage: g4p --artefact DIR --scene FILE --scene-name NAME
//!            --garment GLB --body GLB --shell NAME
//!            [--zero] [--frames a,b,c]
//!            [--expect-vf N --expect-worst-mm X]
//!            [--pen3-eval PATH]
//!
//! All arguments are forwarded verbatim to g4p_census.py.
//! --pen3-eval is consumed here when given (it is also a census
//! argument; it is forwarded like the rest). The evaluator binary
//! defaults to the workspace build at
//! <repo>/target/debug/pen3-eval; set PEN3_EVAL to override.
//! Exit status is the census's own.
//!
//! Rust port of tools/g4p.py (KC8 class-4 conversion); behaviour
//! is identical to the Python original, verified against captured
//! ground truth.

use std::path::{Component, Path, PathBuf};

/// Lexically normalize an absolute path (resolve `.`/`..` without
/// touching the filesystem), matching Python's `os.path.abspath`
/// on an already-absolute joined path.
fn abspath(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    out
}

fn main() {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools");
    let repo = abspath(&here.join("../../.."));
    let census = repo
        .join("crates")
        .join("posed-envelope3")
        .join("tools")
        .join("g4p_census.py");
    let default_eval = repo.join("target").join("debug").join("pen3-eval");

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|a| a == "--pen3-eval") {
        let ev = std::env::var("PEN3_EVAL").unwrap_or_else(|_| default_eval.display().to_string());
        let mut with_eval = vec!["--pen3-eval".to_string(), ev];
        with_eval.append(&mut args);
        args = with_eval;
    }
    if !census.exists() {
        eprintln!("g4p: census instrument not found at {}", census.display());
        std::process::exit(2);
    }
    let status = std::process::Command::new("python3")
        .arg(&census)
        .args(&args)
        .status()
        .expect("run census");
    std::process::exit(status.code().unwrap_or(1));
}
