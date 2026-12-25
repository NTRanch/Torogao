//! GUI face of the torogao Phase 3 Step 1 mesh core:
//! the editor surface at VIEWPORT-MODEL level (the
//! Phase 2 GUI class). The face drives the same named
//! commands over the same command stack as the other
//! faces; `--scripted FILE` runs the shared
//! scripted-task language, `--interactive` reads
//! command lines from stdin, and `--describe` prints
//! the viewport model (counts, level, bounds) of the
//! document a script builds. The rasterised viewport
//! and the pointer stroke path are Step 4 of this
//! phase and are NOT part of this face; they return to
//! the parity ledger by name. The banner goes to
//! stderr; stdout carries only command output, so
//! parity diffs stay clean. Any proof run of this face
//! uses an isolated instance — never the Owner's live
//! editor or terminal (the Owner's-editor rule).

#![forbid(unsafe_code)]

use std::io::BufRead;
use std::process::ExitCode;

use torogao_phase3::core::{CAPABILITIES, MeshStack};
use torogao_phase3::script::{run_line, run_script};

fn run_scripted(stack: &mut MeshStack, path: &str) -> ExitCode {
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
        "torogao-phase3-gui: editor surface at viewport-model level — the \
         rasterised viewport + pointer stroke path is Phase 3 Step 4, not \
         claimed by this face (parity ledger residual)"
    );
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stack = MeshStack::new();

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
                println!(
                    "viewport doc={} level={} vertices={} faces={} quads={} triangles={} masked={} bounds_min={:?} bounds_max={:?}",
                    model.doc_name,
                    model.level,
                    model.vertex_count,
                    model.face_count,
                    model.quad_count,
                    model.triangle_count,
                    model.masked_count,
                    model.bounds_min,
                    model.bounds_max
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

    eprintln!("usage: torogao-phase3-gui [--scripted FILE | --describe FILE | --interactive]");
    ExitCode::FAILURE
}
