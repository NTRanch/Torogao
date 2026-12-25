//! GUI face of the torogao Phase 1 capability core,
//! seeded as a MINIMAL command-stack shell: the Phase 2
//! editor foundation, recorded as a shell in the parity
//! ledger — not the full editor. The shell drives the
//! same named commands over the same command stack as
//! the headless and TUI faces; `--scripted FILE` runs
//! the shared scripted-task language so the surface-
//! parity gate can drive it like the other faces.
//! The banner goes to stderr; stdout carries only
//! command output, so parity diffs stay clean.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use torogao_phase1::core::{CAPABILITIES, CommandStack};
use torogao_phase1::script::run_script;

fn main() -> ExitCode {
    eprintln!(
        "torogao-phase1-gui: minimal command-stack shell (Phase 2 editor \
         foundation) — a shell, not the full editor"
    );
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stack = CommandStack::new();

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

    if args.is_empty() {
        println!("{}", CAPABILITIES.join(","));
        return ExitCode::SUCCESS;
    }

    eprintln!("usage: torogao-phase1-gui [--scripted FILE]");
    ExitCode::FAILURE
}
