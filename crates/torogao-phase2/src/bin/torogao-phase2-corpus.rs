//! The G-1 continuation gate as a runnable face: the
//! corpus-scale blend gate (double-compile over the
//! clip corpus, continuity measured, contact error
//! against per-clip baselines). Prints the measured
//! report as JSON; the numbers are the landing evidence
//! for G-1 and G-4 (the asserted
//! `boundary_max_step_milli` value, reported — not just
//! tested).
//!
//! Modes: with no argument the gate runs over the
//! FROZEN corpus files of record (cure F-2:
//! `fixtures/clip-corpus/` in this crate, verified
//! against `MANIFEST.sha256`) — that file-driven run is
//! the gate run of record. `--generated` runs the same
//! gate over the in-code generator (the pre-F-2 route,
//! kept for provenance comparison). `--freeze` writes
//! the frozen corpus files from the generator and
//! prints the freeze hash.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn print_report(report: &torogao_phase2::corpus::CorpusReport) -> ExitCode {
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

fn main() -> ExitCode {
    let mode = std::env::args().nth(1);
    let result = match mode.as_deref() {
        Some("--freeze") => {
            return match torogao_phase2::corpus::freeze_corpus(
                &torogao_phase2::corpus::corpus_dir(),
            ) {
                Ok(freeze_hash) => {
                    println!("{{\"freeze_hash\":\"{freeze_hash}\"}}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            };
        }
        Some("--generated") => torogao_phase2::corpus::run_corpus(),
        Some(other) => {
            eprintln!("unknown mode {other:?}: expected no argument, --generated, or --freeze");
            return ExitCode::FAILURE;
        }
        None => torogao_phase2::corpus::run_corpus_from_files(
            &torogao_phase2::corpus::corpus_dir(),
        ),
    };
    match result {
        Ok(report) => print_report(&report),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
