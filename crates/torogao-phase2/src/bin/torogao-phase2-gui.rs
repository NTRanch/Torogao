//! GUI face of the torogao Phase 2 editor: the editor
//! surface at VIEWPORT-MODEL level. The face drives the
//! same named commands over the same command stack as
//! the other faces; `--scripted FILE` runs the shared
//! scripted-task language, `--interactive` reads
//! command lines from stdin (the Phase 1 grill's G-3
//! asymmetry — a script-only GUI shell — is cured here:
//! this face accepts interactive lines like the TUI),
//! and `--describe` prints the viewport model (bone
//! gizmos, regions, counts) of the document a script
//! builds. The rasterised viewport is NOT part of this
//! face and is not claimed; it returns to the parity
//! ledger by name. The banner goes to stderr; stdout
//! carries only command output, so parity diffs stay
//! clean.

#![forbid(unsafe_code)]

use std::io::BufRead;
use std::process::ExitCode;

use torogao_phase2::core::{CAPABILITIES, EditorStack};
use torogao_phase2::script::{run_line, run_script};

fn run_scripted(stack: &mut EditorStack, path: &str) -> ExitCode {
    let script = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot read {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = false;
    for line in run_script(stack, &script) {
        match line {
            Ok(text) => println!("{text}"),
            Err(e) => {
                eprintln!("{e}");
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

fn main() -> ExitCode {
    eprintln!(
        "torogao-phase2-gui: editor surface at viewport-model level — the \
         rasterised viewport is not claimed by this face (parity ledger residual)"
    );
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stack = EditorStack::new();

    if args.len() == 2 && args[0] == "--scripted" {
        return run_scripted(&mut stack, &args[1]);
    }

    if args.len() == 2 && args[0] == "--describe" {
        let rc = run_scripted(&mut stack, &args[1]);
        if rc != ExitCode::SUCCESS {
            return rc;
        }
        return match stack.viewport_model() {
            Ok(model) => {
                for gizmo in &model.gizmos {
                    println!(
                        "gizmo {} base={:?} tip={:?}",
                        gizmo.bone, gizmo.base_milli, gizmo.tip_milli
                    );
                }
                println!(
                    "viewport doc={} vertices={} correctives={} ik={} regions={}",
                    model.doc_name,
                    model.vertex_count,
                    model.corrective_count,
                    model.ik_count,
                    model.regions.join(",")
                );
                ExitCode::SUCCESS
            }
            Err(r) => {
                eprintln!("{r}");
                ExitCode::FAILURE
            }
        };
    }

    if args.len() == 1 && args[0] == "--interactive" {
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
        return ExitCode::SUCCESS;
    }

    if args.is_empty() {
        println!("{}", CAPABILITIES.join(","));
        return ExitCode::SUCCESS;
    }

    eprintln!("usage: torogao-phase2-gui [--scripted FILE | --describe FILE | --interactive]");
    ExitCode::FAILURE
}
