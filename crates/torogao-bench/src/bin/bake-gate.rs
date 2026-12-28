//! bake-gate — the E1 bake's GLB-level census gate.
//! Rust conversion of `tools/bake/bake_gate.py`.
//!
//! Usage: bake-gate <baked.glb> <record.json>
//! Exit 0 = gate green; the report prints as JSON either way.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: bake-gate <baked.glb> <record.json>");
        return ExitCode::from(2);
    }
    match torogao_bench::bake_gate::run(&PathBuf::from(&args[1]), &PathBuf::from(&args[2])) {
        Ok(report) => {
            println!("{}", torogao_bench::py_json_sorted(&report));
            if report["ok"].as_bool() == Some(true) {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(e) => {
            eprintln!("bake-gate: {e}");
            ExitCode::from(1)
        }
    }
}
