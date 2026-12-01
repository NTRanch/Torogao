//! replicas-check — validate an `ache-replicas/1` toy-replica
//! registry document against the format contract and its own
//! drift-gate digest.
//!
//! Usage: `replicas-check <registry.json>`
//! Exit codes: 0 = PASS (verdict line on stdout), 1 = validation
//! failures (each named on stdout), 2 = usage error.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        return Err("usage: replicas-check <registry.json>".to_string());
    }
    let text =
        std::fs::read_to_string(&args[1]).map_err(|err| format!("cannot read registry: {err}"))?;
    let registry =
        torogao_format::replicas::parse_registry(&text).map_err(|err| format!("{err}"))?;
    match torogao_format::replicas::validate_registry(&registry) {
        Ok(summary) => {
            println!(
                "replicas-check: PASS entries={} distinct_toys={} total_channels={} digest={}",
                summary.entries, summary.distinct_toys, summary.total_channels, registry.digest
            );
            Ok(())
        }
        Err(failures) => {
            for failure in &failures {
                println!("replicas-check: FAIL {failure}");
            }
            Err(format!("{} validation failure(s)", failures.len()))
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) if err.starts_with("usage:") => {
            eprintln!("{err}");
            ExitCode::from(2)
        }
        Err(err) => {
            eprintln!("replicas-check: {err}");
            ExitCode::FAILURE
        }
    }
}
