//! `motion-state-check` — the gate tool for
//! `torogao-motion-state/1` documents (animation-gap G-2).
//!
//! Usage:
//!   motion-state-check <file>...
//!       Validate each state-set file; print one line per
//!       file and exit non-zero if any file refuses.
//!   motion-state-check --freeze <compiler> <band> <file>
//!       Freeze one working document and print the frozen
//!       document's canonical text to stdout.
//!   motion-state-check --canonical <file>
//!       Print the document's canonical form (the exact bytes
//!       the freeze hash covers).
//!   motion-state-check --trace <script> <statedoc> <clip>...
//!       Load the state set with its registry clips and run
//!       the trace script, printing the per-frame trace and
//!       the run digest.
//!   motion-state-check --help | -h
//!       Print the usage line to stdout and exit 0.

use std::process::ExitCode;

use torogao_format::FormatClipEngine;
use torogao_format::motion_clip::canonical_bytes;
use torogao_format::motion_state::{
    freeze_state_document, parse_script, parse_state_set, run_script, trace_digest, trace_lines,
    validate_state_set, StatePlayer,
};

const USAGE: &str = "usage: motion-state-check [--freeze <compiler> <band> | --canonical | --trace <script>] <file>...";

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
    if args.len() >= 4 && args[0] == "--trace" {
        return trace(&args[1], &args[2], &args[3..]);
    }
    if args.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for path in &args {
        match std::fs::read(path) {
            Ok(bytes) => match validate_state_set(&FormatClipEngine, &bytes) {
                Ok(report) => {
                    let hash = report.freeze_sha256.as_deref().unwrap_or("-");
                    println!(
                        "OK {path} name={} layers={} states={} transitions={} parameters={} clips={} freeze={hash}",
                        report.name,
                        report.layers,
                        report.states,
                        report.transitions,
                        report.parameters,
                        report.clips
                    );
                }
                Err(error) => {
                    println!("ERR {path} {error}");
                    failed = true;
                }
            },
            Err(error) => {
                println!("ERR {path} TG-STATE-READ: {error}");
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

fn read_json(path: &str) -> Result<serde_json::Value, ExitCode> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TG-STATE-READ: {error}");
            return Err(ExitCode::FAILURE);
        }
    };
    serde_json::from_slice(&bytes).map_err(|error| {
        eprintln!("ERR {path} TG-STATE-NOT-JSON: {error}");
        ExitCode::FAILURE
    })
}

fn canonical(path: &str) -> ExitCode {
    match read_json(path) {
        Ok(doc) => {
            println!("{}", canonical_bytes(&doc));
            ExitCode::SUCCESS
        }
        Err(code) => code,
    }
}

fn freeze(compiler: &str, band: &str, path: &str) -> ExitCode {
    let doc = match read_json(path) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    match freeze_state_document(&FormatClipEngine, &doc, compiler, band) {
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

fn trace(script_path: &str, state_path: &str, clip_paths: &[String]) -> ExitCode {
    let script_text = match std::fs::read_to_string(script_path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("ERR {script_path} TG-STATE-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let state_bytes = match std::fs::read(state_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {state_path} TG-STATE-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let set = match parse_state_set(&FormatClipEngine, &state_bytes) {
        Ok(set) => set,
        Err(error) => {
            eprintln!("ERR {state_path} {error}");
            return ExitCode::FAILURE;
        }
    };
    let script = match parse_script(&script_text, &set) {
        Ok(script) => script,
        Err(error) => {
            eprintln!("ERR {script_path} {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut clip_bytes: Vec<Vec<u8>> = Vec::new();
    for path in clip_paths {
        match std::fs::read(path) {
            Ok(bytes) => clip_bytes.push(bytes),
            Err(error) => {
                eprintln!("ERR {path} TG-STATE-READ: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    let refs: Vec<&[u8]> = clip_bytes.iter().map(Vec::as_slice).collect();
    let mut player = match StatePlayer::load(&FormatClipEngine, set, &refs) {
        Ok(player) => player,
        Err(error) => {
            eprintln!("ERR {state_path} {error}");
            return ExitCode::FAILURE;
        }
    };
    match run_script(&mut player, &script) {
        Ok(samples) => {
            for line in trace_lines(&samples) {
                println!("{line}");
            }
            println!("digest {}", trace_digest(&samples));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ERR {script_path} {error}");
            ExitCode::FAILURE
        }
    }
}
