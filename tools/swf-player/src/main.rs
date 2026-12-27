//! swf-player CLI: census an SWF, or step its timelines as a
//! deterministic trace.

#![forbid(unsafe_code)]

use std::process::ExitCode;
use swf_player::swf::{Swf, step_all, trace_hash};

fn usage() -> ExitCode {
    eprintln!("usage:\n  swf-player census <file.swf>\n  swf-player play <file.swf>");
    ExitCode::from(2)
}

fn load(path: &str) -> Result<Swf, ExitCode> {
    let bytes = std::fs::read(path).map_err(|e| {
        eprintln!("read {path}: {e}");
        ExitCode::FAILURE
    })?;
    Swf::parse(bytes).map_err(|e| {
        eprintln!("parse {path}: {e}");
        ExitCode::FAILURE
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().map(String::as_str) else {
        return usage();
    };
    let Some(path) = args.get(1) else {
        return usage();
    };
    let swf = match load(path) {
        Ok(s) => s,
        Err(code) => return code,
    };
    match command {
        "census" => {
            println!("version {}", swf.version);
            println!("compressed {}", swf.compressed);
            println!("frame_rate {}", swf.frame_rate);
            println!("frames {}", swf.frame_count);
            println!("stage_twips {}x{}", swf.width_twips, swf.height_twips);
            println!("tags {}", swf.tags.len());
            for (code, name, count) in swf.census() {
                println!("tag {code} {name} {count}");
            }
            let sprites = swf.tags.iter().filter(|t| t.code == 39).count();
            println!("sprites {sprites}");
            ExitCode::SUCCESS
        }
        "play" => {
            let trace = step_all(&swf);
            for line in &trace {
                println!("{line}");
            }
            println!("trace_events {}", trace.len());
            println!("trace_hash {:016x}", trace_hash(&trace));
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}
