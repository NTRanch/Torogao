//! Headless face of the torogao Phase 1 capability
//! core: CLI verbs over the one command stack, plus
//! `run-script` for the shared scripted-task language.
//! This is the reference face for capability, never the
//! only face (DESIGN §3.1).

#![forbid(unsafe_code)]

use std::process::ExitCode;

use torogao_phase1::core::{CAPABILITIES, Command, CommandStack, decide};
use torogao_phase1::script::run_script;

fn read_file(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))
}

fn run_command(cmd: &Command) -> Result<String, String> {
    decide(cmd).map(|o| o.line)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result: Result<String, String> = match args.first().map(String::as_str) {
        Some("capabilities") => Ok(CAPABILITIES.join(",")),
        Some("validate-spec") if args.len() == 2 => {
            read_file(&args[1]).and_then(|text| run_command(&Command::SpecValidate(text)))
        }
        Some("compile-blend") if args.len() == 2 => {
            read_file(&args[1]).and_then(|text| run_command(&Command::BlendCompile(text)))
        }
        Some("solve-ik") if args.len() == 2 => {
            read_file(&args[1]).and_then(|text| run_command(&Command::IkSolve(text)))
        }
        Some("check-register") if args.len() == 2 => {
            read_file(&args[1]).and_then(|text| run_command(&Command::RegisterCheck(text)))
        }
        Some("run-script") if args.len() == 2 => match read_file(&args[1]) {
            Ok(script) => {
                let mut stack = CommandStack::new();
                let mut failed = false;
                let mut out = String::new();
                for line in run_script(&mut stack, &script) {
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
                    Err(String::new())
                } else {
                    Ok(out.trim_end().to_string())
                }
            }
            Err(e) => Err(e),
        },
        _ => Err(
            "usage: torogao-phase1-cli <capabilities | validate-spec FILE | \
             compile-blend FILE | solve-ik FILE | check-register FILE | \
             run-script FILE>"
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
