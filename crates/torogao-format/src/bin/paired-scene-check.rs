//! `paired-scene-check` — the gate tool for
//! `torogao-paired-scene/1` documents (animation quality-gap
//! programme, Lane GA, G-A item A1).
//!
//! Usage:
//!   paired-scene-check <file>...
//!       Validate each file; print one line per file and exit
//!       non-zero if any file refuses.
//!   paired-scene-check --freeze <compiler> <band> <file>
//!       Freeze one working document (its embedded clips are
//!       frozen by the clip pipeline first) and print the
//!       frozen document's canonical text to stdout.
//!   paired-scene-check --canonical <file>
//!       Print the document's canonical form — the exact bytes
//!       the freeze hash covers.
//!   paired-scene-check --help | -h
//!       Print the usage line to stdout and exit 0.
//!
//! The contact census (G-A item A2) is the companion tool
//! `tools/contact_census.py`, which measures a frozen scene
//! against its rig artefacts.

use std::process::ExitCode;

use torogao_format::motion_clip::canonical_bytes;
use torogao_format::paired_scene::{freeze_scene_document, validate_scene};

const USAGE: &str =
    "usage: paired-scene-check [--freeze <compiler> <band> | --canonical] <file>...";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.len() >= 4 && args[0] == "--freeze" {
        return freeze(&args[1], &args[2], &args[3]);
    }
    if args.len() == 2 && args[0] == "--canonical" {
        return canonical(&args[1]);
    }
    if args.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for path in &args {
        match std::fs::read(path) {
            Ok(bytes) => match validate_scene(&bytes) {
                Ok(report) => {
                    let hash = report.freeze_sha256.as_deref().unwrap_or("-");
                    println!(
                        "OK {path} name={} instances={} contacts={} waivers={} freeze={hash}",
                        report.name,
                        report.instances.len(),
                        report.contacts.len(),
                        report.waivers
                    );
                }
                Err(error) => {
                    println!("ERR {path} {error}");
                    failed = true;
                }
            },
            Err(error) => {
                println!("ERR {path} TG-SCENE-READ: {error}");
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
            eprintln!("ERR {path} TG-SCENE-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    match serde_json::from_slice::<serde_json::Value>(&bytes) {
        Ok(doc) => {
            println!("{}", canonical_bytes(&doc));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ERR {path} TG-SCENE-NOT-JSON: {error}");
            ExitCode::FAILURE
        }
    }
}

fn freeze(compiler: &str, band: &str, path: &str) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TG-SCENE-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let doc: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("ERR {path} TG-SCENE-NOT-JSON: {error}");
            return ExitCode::FAILURE;
        }
    };
    match freeze_scene_document(&doc, compiler, band) {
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
