//! `facecurves-check` — the gate tool for
//! `torogao-facecurves/1` documents, at CLI parity with
//! `motion-clip-check`.
//!
//! Usage:
//!   facecurves-check <file>...
//!       Validate each file; print one line per file and exit
//!       non-zero if any file refuses.
//!   facecurves-check --freeze <compiler> <band> <file>
//!       Freeze one working document and print the frozen
//!       document's canonical text to stdout.
//!   facecurves-check --canonical <file>
//!       Print the document's canonical form (the estate
//!       canonical writer over the document without its
//!       freeze block) — the exact bytes the freeze hash
//!       covers.

use std::process::ExitCode;

use torogao_format::facecurves::{
    canonical_bytes, freeze_document, load_document, validate_facecurves,
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() >= 4 && args[0] == "--freeze" {
        return freeze(&args[1], &args[2], &args[3]);
    }
    if args.len() == 2 && args[0] == "--canonical" {
        return canonical(&args[1]);
    }
    if args.is_empty() {
        eprintln!("usage: facecurves-check [--freeze <compiler> <band> | --canonical] <file>...");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for path in &args {
        match std::fs::read(path) {
            Ok(bytes) => match validate_facecurves(&bytes) {
                Ok(report) => {
                    let hash = report.freeze_sha256.as_deref().unwrap_or("-");
                    println!(
                        "OK {path} channels={} values={} fps={} frames={} freeze={hash}",
                        report.channels, report.values, report.fps, report.frame_count
                    );
                }
                Err(error) => {
                    println!("ERR {path} {error}");
                    failed = true;
                }
            },
            Err(error) => {
                println!("ERR {path} TG-FACE-READ: {error}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn canonical(path: &str) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TG-FACE-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    match load_document(&bytes) {
        Ok(doc) => {
            println!("{}", canonical_bytes(&doc));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ERR {path} {error}");
            ExitCode::FAILURE
        }
    }
}

fn freeze(compiler: &str, band: &str, path: &str) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TG-FACE-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let doc = match load_document(&bytes) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("ERR {path} {error}");
            return ExitCode::FAILURE;
        }
    };
    match freeze_document(&doc, compiler, band) {
        Ok(frozen) => {
            println!("{}", torogao_format::jsonfmt::to_d_json(&frozen));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ERR {path} {error}");
            ExitCode::FAILURE
        }
    }
}
