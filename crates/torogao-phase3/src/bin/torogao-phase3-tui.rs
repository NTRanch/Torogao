//! TUI face of the torogao Phase 3 Step 1 mesh core:
//! a terminal face driving the same named commands,
//! the same command stack, and the same op-log as the
//! headless face (DESIGN §3.1). Line-drivable and
//! scriptable: `--scripted FILE` runs the shared
//! scripted-task language; with no arguments it reads
//! command lines from stdin until EOF or `quit`. Every
//! capability of the core is reachable here through
//! the same named commands — not a log viewer.

#![forbid(unsafe_code)]

use std::io::BufRead;
use std::process::ExitCode;

use torogao_phase3::core::MeshStack;
use torogao_phase3::script::{run_line, run_script};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stack = MeshStack::new();

    if args.len() == 2 && args[0] == "--scripted" {
        let script = match std::fs::read_to_string(&args[1]) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("cannot read {}: {e}", args[1]);
                return ExitCode::FAILURE;
            }
        };
        let mut failed = false;
        for line in run_script(&mut stack, &script) {
            match line {
                Ok(text) => println!("{text}"),
                Err(e) => {
                    eprintln!("{e}");
                    failed = true;
                }
            }
        }
        return if failed {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        };
    }

    if !args.is_empty() {
        eprintln!("usage: torogao-phase3-tui [--scripted FILE]");
        return ExitCode::FAILURE;
    }

    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim() == "quit" {
            break;
        }
        match run_line(&mut stack, &line) {
            Some(Ok(text)) => println!("{text}"),
            Some(Err(e)) => eprintln!("{e}"),
            None => {}
        }
    }
    ExitCode::SUCCESS
}
