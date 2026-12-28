//! lint_registry — the ComfyUI workflow registry lint
//! as a standalone gate: the operator route that
//! replaced the retired Python `tools/lint_registry.py`
//! (Python-walk class-7 ruling, 2026-12-28).
//!
//! Usage: `lint_registry [registry-dir]` — the registry
//! directory defaults to `workflows/comfy` (run from the
//! torogao tree root). Prints the lint's own verdict
//! lines and exits 0 on PASS, 1 on any violation.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let root = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("workflows/comfy"));
    match torogao_comfy::registry::lint_registry(&root) {
        Ok(summary) => {
            println!(
                "REGISTRY LINT: PASS ({} graphs, {} allowlisted node types)",
                summary.graphs_checked, summary.allowlisted_types
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            println!(
                "REGISTRY LINT: FAIL ({} violation(s))",
                err.violations.len()
            );
            for violation in &err.violations {
                println!("  {violation}");
            }
            ExitCode::FAILURE
        }
    }
}
