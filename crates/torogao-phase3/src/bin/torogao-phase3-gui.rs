//! GUI face of the torogao Phase 3 mesh core: the
//! editor surface. The face drives the same named
//! commands over the same command stack as the other
//! faces; `--scripted FILE` runs the shared
//! scripted-task language, `--interactive` reads
//! command lines from stdin, and `--describe` prints
//! the viewport model (counts, level, bounds) of the
//! document a script builds. Step 4 adds the
//! rasterised viewport: `--scripted FILE --render
//! PATH [--render-size N]` renders the script's final
//! document to a BMP at PATH through the same
//! software rasteriser the script `render` verb uses,
//! and the pointer path is the script language's
//! `pointer` / `pointer-capture` verbs, shared by
//! every face. The banner goes to stderr; stdout
//! carries only command output, so parity diffs stay
//! clean. Any proof run of this face uses an isolated
//! instance — never the Owner's live editor or
//! terminal (the Owner's-editor rule).

#![forbid(unsafe_code)]

use std::io::BufRead;
use std::process::ExitCode;

use sha2::Digest;
use torogao_phase3::core::{CAPABILITIES, MeshStack};
use torogao_phase3::script::{run_line, run_script};
use torogao_phase3::viewport::{self, DEFAULT_RENDER_SIZE};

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

fn render_after_script(
    stack: &mut MeshStack,
    path: &str,
    size: u32,
) -> ExitCode {
    let doc = match stack.document() {
        Some(d) => d,
        None => {
            eprintln!("NoDocument: no document on the stack; mesh.new must execute first");
            return ExitCode::FAILURE;
        }
    };
    let bmp = match viewport::render_bmp(doc, size) {
        Ok(b) => b,
        Err(r) => {
            eprintln!("{r}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = std::fs::write(path, &bmp) {
        eprintln!("cannot write render to {path}: {e}");
        return ExitCode::FAILURE;
    }
    let digest = sha2::Sha256::digest(&bmp);
    println!(
        "render size={} sha256={} bytes={}",
        size,
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        bmp.len()
    );
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    eprintln!(
        "torogao-phase3-gui: editor surface — viewport-model describe plus \
         the Step 4 rasterised viewport (--render) and pointer verbs"
    );
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stack = MeshStack::new();

    if args.len() >= 2 && args[0] == "--scripted" {
        // Optional trailing pair: --render PATH
        // and/or --render-size N, in either order.
        let mut render: Option<String> = None;
        let mut size: u32 = DEFAULT_RENDER_SIZE;
        let mut rest = &args[2..];
        let mut ok = true;
        while !rest.is_empty() {
            match rest[0].as_str() {
                "--render" if rest.len() >= 2 => {
                    render = Some(rest[1].clone());
                    rest = &rest[2..];
                }
                "--render-size" if rest.len() >= 2 => match rest[1].parse::<u32>() {
                    Ok(n) => {
                        size = n;
                        rest = &rest[2..];
                    }
                    Err(_) => {
                        ok = false;
                        break;
                    }
                },
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            eprintln!(
                "usage: torogao-phase3-gui [--scripted FILE [--render PATH] [--render-size N] | --describe FILE | --interactive]"
            );
            return ExitCode::FAILURE;
        }
        let rc = run_scripted(&mut stack, &args[1]);
        if rc != ExitCode::SUCCESS {
            return rc;
        }
        return match render {
            Some(path) => render_after_script(&mut stack, &path, size),
            None => ExitCode::SUCCESS,
        };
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

    eprintln!("usage: torogao-phase3-gui [--scripted FILE [--render PATH] [--render-size N] | --describe FILE | --interactive]");
    ExitCode::FAILURE
}
