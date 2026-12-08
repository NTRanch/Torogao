//! `multiplane-check` — the probe/CLI surface for
//! `torogao-multiplane/1` documents (consumer-coverage
//! programme, tranche 2).
//!
//! Usage:
//!   multiplane-check <file>...
//!       Validate each file; print one line per file and exit
//!       non-zero if any file refuses.
//!   multiplane-check --freeze <file>
//!       Freeze one working document and print the frozen
//!       document's canonical text to stdout.
//!   multiplane-check --canonical <file>
//!       Print the document's canonical form — the exact bytes
//!       the freeze hash covers.
//!   multiplane-check --resolve <frame> <file>
//!       Resolve one frame and print every layer's placement
//!       (name, z, affine) in stack order, floats in the
//!       canonical form, so twin runs compare byte for byte.
//!   multiplane-check --sheet <file>
//!       Print the human-legible staging sheet.
//!   multiplane-check --help | -h
//!       Print the usage line to stdout and exit 0.

use std::process::ExitCode;

use torogao_format::jsonfmt::fmt_f64;
use torogao_format::multiplane::{
    canonical_bytes, freeze_scene, parse_scene, resolve, staging_sheet, validate_scene,
};

const USAGE: &str =
    "usage: multiplane-check [--freeze | --canonical | --resolve <frame> | --sheet] <file>...";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.len() == 2 && args[0] == "--freeze" {
        return freeze(&args[1]);
    }
    if args.len() == 2 && args[0] == "--canonical" {
        return canonical(&args[1]);
    }
    if args.len() == 3 && args[0] == "--resolve" {
        let Ok(frame) = args[1].parse::<i64>() else {
            eprintln!("ERR TRG-MP-FRAME: frame {:?} is not an integer", args[1]);
            return ExitCode::from(2);
        };
        return resolve_frame(&args[2], frame);
    }
    if args.len() == 2 && args[0] == "--sheet" {
        return sheet(&args[1]);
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
                        "OK {path} name={} rate={}/{} range={}..={} pegbars={} layers={} keys={} freeze={hash}",
                        report.name,
                        report.rate_num,
                        report.rate_den,
                        report.range_start,
                        report.range_end,
                        report.pegbars,
                        report.layers,
                        report.keys
                    );
                }
                Err(error) => {
                    println!("ERR {path} {error}");
                    failed = true;
                }
            },
            Err(error) => {
                println!("ERR {path} TRG-MP-READ: {error}");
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

fn read_doc(path: &str) -> Result<serde_json::Value, ExitCode> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TRG-MP-READ: {error}");
            return Err(ExitCode::FAILURE);
        }
    };
    serde_json::from_slice(&bytes).map_err(|error| {
        eprintln!("ERR {path} TRG-MP-NOT-JSON: {error}");
        ExitCode::FAILURE
    })
}

fn freeze(path: &str) -> ExitCode {
    let doc = match read_doc(path) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    match freeze_scene(&doc) {
        Ok(frozen) => {
            println!("{}", canonical_bytes(&frozen));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ERR {path} {error}");
            ExitCode::FAILURE
        }
    }
}

fn canonical(path: &str) -> ExitCode {
    let doc = match read_doc(path) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    println!("{}", canonical_bytes(&doc));
    ExitCode::SUCCESS
}

fn resolve_frame(path: &str, frame: i64) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TRG-MP-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let scene = match parse_scene(&bytes) {
        Ok(scene) => scene,
        Err(error) => {
            println!("ERR {path} {error}");
            return ExitCode::FAILURE;
        }
    };
    match resolve(&scene, frame) {
        Ok(resolved) => {
            println!(
                "FRAME {} {}x{}",
                resolved.frame, resolved.width_px, resolved.height_px
            );
            for placement in &resolved.placements {
                let affine: Vec<String> = placement.affine.iter().map(|v| fmt_f64(*v)).collect();
                println!(
                    "LAYER z={} name={} affine=[{}]",
                    placement.z,
                    placement.name,
                    affine.join(",")
                );
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("ERR {path} {error}");
            ExitCode::FAILURE
        }
    }
}

fn sheet(path: &str) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TRG-MP-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    match parse_scene(&bytes) {
        Ok(scene) => {
            print!("{}", staging_sheet(&scene));
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("ERR {path} {error}");
            ExitCode::FAILURE
        }
    }
}
