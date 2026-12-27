//! gm-player CLI: census a data.win, or step its rooms as a
//! deterministic scene trace with save/resume bookmarks.

#![forbid(unsafe_code)]

use gm_player::form::Form;
use gm_player::scene::{Bookmark, parse_rooms, step_rooms, trace_hash};
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  gm-player census <data.win>\n  gm-player play <data.win> [--save-at-room N --save-file F] [--load-file F]"
    );
    ExitCode::from(2)
}

fn load(path: &str) -> Result<Form, ExitCode> {
    let bytes = std::fs::read(path).map_err(|e| {
        eprintln!("read {path}: {e}");
        ExitCode::FAILURE
    })?;
    Form::parse(bytes).map_err(|e| {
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
    match command {
        "census" => {
            let form = match load(path) {
                Ok(f) => f,
                Err(code) => return code,
            };
            println!("chunks {}", form.chunks().len());
            for chunk in form.chunks() {
                println!(
                    "chunk {} {} {}",
                    chunk.name,
                    chunk.size,
                    form.entry_count(&chunk.name)
                );
            }
            println!("trailing_bytes {}", form.trailing_bytes);
            match form.strings() {
                Ok(strings) => println!("strg_strings {}", strings.len()),
                Err(e) => println!("strg_strings error {e}"),
            }
            if let Some(code) = form.chunk("CODE") {
                println!("code_bytes {}", code.size);
            }
            ExitCode::SUCCESS
        }
        "play" => {
            let mut save_at: Option<usize> = None;
            let mut save_file: Option<String> = None;
            let mut load_file: Option<String> = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--save-at-room" => {
                        save_at = args.get(i + 1).and_then(|v| v.parse().ok());
                        i += 2;
                    }
                    "--save-file" => {
                        save_file = args.get(i + 1).cloned();
                        i += 2;
                    }
                    "--load-file" => {
                        load_file = args.get(i + 1).cloned();
                        i += 2;
                    }
                    _ => return usage(),
                }
            }
            let form = match load(path) {
                Ok(f) => f,
                Err(code) => return code,
            };
            let rooms = match parse_rooms(&form) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("rooms: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let (trace, from) = if let Some(file) = &load_file {
                let line = match std::fs::read_to_string(file) {
                    Ok(l) => l,
                    Err(e) => {
                        eprintln!("read {file}: {e}");
                        return ExitCode::FAILURE;
                    }
                };
                let bookmark = match Bookmark::from_line(&line) {
                    Ok(b) => b,
                    Err(e) => {
                        eprintln!("{e}");
                        return ExitCode::FAILURE;
                    }
                };
                (step_rooms(&rooms, bookmark.room, None), bookmark.room)
            } else if let Some(at) = save_at {
                let prefix = step_rooms(&rooms, 0, Some(at));
                let bookmark = Bookmark {
                    room: at,
                    trace_len: prefix.len(),
                    trace_hash: trace_hash(&prefix),
                };
                if let Some(file) = &save_file
                    && let Err(e) = std::fs::write(file, bookmark.to_line() + "\n")
                {
                    eprintln!("write {file}: {e}");
                    return ExitCode::FAILURE;
                }
                (step_rooms(&rooms, 0, None), 0)
            } else {
                (step_rooms(&rooms, 0, None), 0)
            };
            let instances: usize = rooms.iter().map(|r| r.instances.len()).sum();
            for line in &trace {
                println!("{line}");
            }
            println!("rooms {} from_room {from}", rooms.len());
            println!("instances_total {instances}");
            println!("trace_events {}", trace.len());
            println!("trace_hash {:016x}", trace_hash(&trace));
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}
