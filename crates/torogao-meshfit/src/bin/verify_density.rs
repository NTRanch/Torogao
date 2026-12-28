//! verify_density — gate battery for a density_refit candidate
//! (T12). Rust port of the former `tools/verify_density.py`.
//!
//! Usage: verify_density <original.glb> <candidate.glb> <gates.json>

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 3 {
        eprintln!("usage: verify_density <original.glb> <candidate.glb> <gates.json>");
        return ExitCode::from(2);
    }
    match torogao_meshfit::density::run_verify(&args[0], &args[1]) {
        Ok(g) => {
            let text = serde_json::to_string_pretty(&g).unwrap_or_default();
            if let Err(e) = std::fs::write(&args[2], &text) {
                eprintln!("verify_density: write {}: {e}", args[2]);
                return ExitCode::FAILURE;
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&torogao_meshfit::density::verify_summary(&g))
                    .unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("verify_density: {e}");
            ExitCode::FAILURE
        }
    }
}
