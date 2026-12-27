//! ardor-import: convert an ardor project directory into a
//! torogao-author project through the AUTH-G verb pipeline.
//!
//! Usage: ardor-import <ardor-project-dir> <out-dir>
//!
//! Prints the conversion report as one JSON object: the
//! authored project's sha256, the request count, the ardor
//! constructs left unmapped (by name), and the conventions
//! supplied (by name). A refusal names the construct and
//! exits 1.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: ardor-import <ardor-project-dir> <out-dir>");
        return ExitCode::from(2);
    }
    let ardor_dir = std::path::Path::new(&args[1]);
    let out_dir = std::path::Path::new(&args[2]);
    match torogao_frontend::convert::convert(ardor_dir, out_dir) {
        Ok(report) => {
            let doc = serde_json::json!({
                "project_sha256": report.project_sha256,
                "requests_applied": report.requests_applied,
                "unmapped": report.unmapped,
                "notes": report.notes,
            });
            println!("{doc}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("ardor-import: {e}");
            ExitCode::FAILURE
        }
    }
}
