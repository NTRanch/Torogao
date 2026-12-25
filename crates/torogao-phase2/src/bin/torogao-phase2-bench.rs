//! The Phase 2 falsifier leg as a runnable face: the
//! interactive-rate measurement of the editor command
//! stack on a factory-scale document (256 bones,
//! 16,384 vertices). Prints the measured report as
//! JSON. The measurement is reported either way: if
//! `interactive_pass` is false, that IS the falsifier
//! finding and the landing account must carry it as
//! one — this binary exits non-zero in that case so
//! the finding cannot be silently greened.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let commands: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(200);
    match torogao_phase2::bench::run_bench(commands) {
        Ok(report) => {
            let value = serde_json::json!({
                "commands": report.commands,
                "bones": report.bones,
                "vertices": report.vertices,
                "elapsed_us": report.elapsed_us,
                "mean_command_us": report.mean_command_us,
                "commands_per_sec": report.commands_per_sec,
                "interactive_bar_us": report.interactive_bar_us,
                "interactive_pass": report.interactive_pass,
            });
            println!("{value}");
            if report.interactive_pass {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
