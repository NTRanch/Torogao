//! Headless face of the torogao Phase 2 editor: CLI
//! verbs over the one command stack, `run-script` for
//! the shared scripted-task language, and the op-log
//! session verbs that carry cross-process continuity:
//! `run-script SCRIPT --oplog FILE` resumes the session
//! recorded in FILE (if it exists), runs the script,
//! and writes the extended op-log back; `show-oplog
//! FILE` resumes a session and prints its op-log and
//! export digest — a second process undoing or
//! extending a first process's work is this route.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use torogao_phase2::core::{CAPABILITIES, EditorStack};
use torogao_phase2::script::run_script;

fn read_file(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))
}

fn run_script_on(stack: &mut EditorStack, script: &str) -> Result<String, bool> {
    let mut failed = false;
    let mut out = String::new();
    for line in run_script(stack, script) {
        match line {
            Ok(text) => {
                out.push_str(&text);
                out.push('\n');
            }
            Err(e) => {
                eprintln!("{e}");
                failed = true;
            }
        }
    }
    if failed {
        Err(true)
    } else {
        Ok(out.trim_end().to_string())
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result: Result<String, String> = match args.first().map(String::as_str) {
        Some("capabilities") if args.len() == 1 => Ok(CAPABILITIES.join(",")),
        Some("run-script") if args.len() == 2 || args.len() == 4 => {
            let oplog_path = if args.len() == 4 && args[2] == "--oplog" {
                Some(args[3].clone())
            } else if args.len() == 2 {
                None
            } else {
                return ExitCode::FAILURE;
            };
            match read_file(&args[1]) {
                Ok(script) => {
                    let mut stack = match &oplog_path {
                        Some(path) if std::path::Path::new(path).exists() => {
                            match read_file(path).and_then(|text| EditorStack::resume(&text)) {
                                Ok(stack) => stack,
                                Err(e) => {
                                    eprintln!("{e}");
                                    return ExitCode::FAILURE;
                                }
                            }
                        }
                        _ => EditorStack::new(),
                    };
                    match run_script_on(&mut stack, &script) {
                        Ok(out) => {
                            if let Some(path) = &oplog_path {
                                if let Err(e) = std::fs::write(path, stack.op_log_text()) {
                                    eprintln!("cannot write oplog {path}: {e}");
                                    return ExitCode::FAILURE;
                                }
                            }
                            Ok(out)
                        }
                        Err(_) => return ExitCode::FAILURE,
                    }
                }
                Err(e) => Err(e),
            }
        }
        Some("show-oplog") if args.len() == 2 => match read_file(&args[1]) {
            Ok(text) => match EditorStack::resume(&text) {
                Ok(stack) => {
                    let digest = stack
                        .document()
                        .map(torogao_phase2::EditorDoc::hash)
                        .unwrap_or_default();
                    Ok(format!("{}\ndoc.export {digest}", stack.op_log()))
                }
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        },
        _ => Err(
            "usage: torogao-phase2-cli <capabilities | run-script FILE [--oplog FILE] | \
             show-oplog FILE>"
                .to_string(),
        ),
    };
    match result {
        Ok(line) => {
            if !line.is_empty() {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            if !e.is_empty() {
                eprintln!("{e}");
            }
            ExitCode::FAILURE
        }
    }
}
