//! torogao-bench — CLI face of the bench's pure tools.
//! Rust conversion of `tools/blender/torogao_bench/census.py`,
//! `clipmath.py` and `clipdoc.py` (the Python modules were
//! library-only; this is the same surface as commands).
//!
//! Subcommands:
//!   census <file.glb>                  GLB census as JSON
//!   digest <doc.clip.json> <from> <ticks>
//!                                      Tier 2 clip digest (hex)
//!   loop-closure <doc.clip.json>       per-channel closure, or
//!                                      `null` for a non-looping clip
//!   evaluate <doc.clip.json> <frame>   every channel's value at
//!                                      a frame, as JSON lines
//!   rig-identity <hierarchy.json>      the clip `rig` value

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::json;

fn load_doc(path: &str) -> Result<serde_json::Value, String> {
    torogao_bench::clipdoc::load_document(&PathBuf::from(path)).map_err(|e| e.to_string())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("");
    match cmd {
        "census" => {
            let path = PathBuf::from(args.get(2).ok_or("census needs a GLB path")?);
            let out = torogao_bench::census::census_glb(&path)?;
            println!("{}", torogao_bench::py_json_sorted(&out));
        }
        "digest" => {
            let doc = load_doc(args.get(2).ok_or("digest needs a document")?)?;
            let from: i64 = args
                .get(3)
                .ok_or("digest needs a from tick")?
                .parse()
                .map_err(|e| format!("from tick: {e}"))?;
            let ticks: i64 = args
                .get(4)
                .ok_or("digest needs a tick count")?
                .parse()
                .map_err(|e| format!("tick count: {e}"))?;
            println!(
                "{}",
                torogao_bench::clipmath::clip_digest(&doc, from, ticks)
            );
        }
        "loop-closure" => {
            let doc = load_doc(args.get(2).ok_or("loop-closure needs a document")?)?;
            match torogao_bench::clipmath::loop_closure(&doc) {
                Some(report) => {
                    let rows: Vec<_> = report
                        .iter()
                        .map(|(id, worst)| json!([id, worst]))
                        .collect();
                    println!("{}", torogao_bench::py_json_sorted(&json!(rows)));
                }
                None => println!("null"),
            }
        }
        "evaluate" => {
            let doc = load_doc(args.get(2).ok_or("evaluate needs a document")?)?;
            let frame: i64 = args
                .get(3)
                .ok_or("evaluate needs a frame")?
                .parse()
                .map_err(|e| format!("frame: {e}"))?;
            for (id, value) in torogao_bench::clipmath::evaluate_all(&doc, frame) {
                println!("{}", json!([id, value]));
            }
        }
        "rig-identity" => {
            let path = PathBuf::from(args.get(2).ok_or("rig-identity needs a path")?);
            let id = torogao_bench::clipdoc::rig_identity(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            println!("{id}");
        }
        _ => {
            return Err(
                "usage: torogao-bench <census|digest|loop-closure|evaluate|rig-identity> ..."
                    .to_string(),
            );
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("torogao-bench: {e}");
            ExitCode::from(1)
        }
    }
}
