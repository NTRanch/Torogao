//! The G-1 continuation gate as a runnable face: the
//! corpus-scale blend gate (double-compile over the
//! generated frozen clip corpus, continuity measured,
//! contact error against per-clip baselines). Prints
//! the measured report as JSON; the numbers are the
//! landing evidence for G-1 and G-4 (the asserted
//! `boundary_max_step_milli` value, reported — not just
//! tested).

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    match torogao_phase2::corpus::run_corpus() {
        Ok(report) => {
            let value = serde_json::json!({
                "specs": report.specs,
                "double_compile_identical": report.double_compile_identical,
                "boundary_max_step_milli": report.max_boundary_step_milli,
                "continuity_bound_milli": report.continuity_bound_milli,
                "continuity_pass": report.continuity_pass,
                "contact_samples": report.contact_samples,
                "max_contact_error_milli": report.max_contact_error_milli,
                "mean_contact_error_milli": report.mean_contact_error_milli,
            });
            println!("{value}");
            if report.double_compile_identical == report.specs && report.continuity_pass {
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
