//! kag-player CLI: census an XP3, or play a KAG scenario to its
//! first stop with a canonical event trace and hash.

#![forbid(unsafe_code)]

use kag_player::kag::{Bookmark, Player, Store, trace_hash};
use kag_player::xp3::Archive;
use std::process::ExitCode;

struct Xp3Store {
    archive: Archive,
}

impl Store for Xp3Store {
    fn load(&mut self, storage: &str) -> Result<Vec<u8>, String> {
        self.archive
            .extract_named(storage)
            .map_err(|e| e.to_string())
    }
}

struct DirStore {
    root: std::path::PathBuf,
}

impl Store for DirStore {
    fn load(&mut self, storage: &str) -> Result<Vec<u8>, String> {
        // Storage names come from scripts; confine reads to the root
        // by rejecting parent references outright.
        if storage.split('/').any(|part| part == "..") {
            return Err(format!("storage {storage} escapes the script root"));
        }
        let wanted = storage.replace('\\', "/");
        let direct = self.root.join(&wanted);
        if direct.is_file() {
            return std::fs::read(&direct).map_err(|e| e.to_string());
        }
        // Case-insensitive fallback over the root's file list.
        let mut found: Option<std::path::PathBuf> = None;
        fn walk(
            dir: &std::path::Path,
            root: &std::path::Path,
            wanted: &str,
            found: &mut Option<std::path::PathBuf>,
        ) {
            if found.is_some() {
                return;
            }
            let Ok(read) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in read.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, root, wanted, found);
                } else if let Ok(rel) = path.strip_prefix(root)
                    && rel
                        .to_string_lossy()
                        .replace('\\', "/")
                        .eq_ignore_ascii_case(wanted)
                {
                    *found = Some(path.clone());
                    return;
                }
            }
        }
        walk(&self.root, &self.root, &wanted, &mut found);
        match found {
            Some(path) => std::fs::read(&path).map_err(|e| e.to_string()),
            None => Err(format!("no script {storage} under {}", self.root.display())),
        }
    }
}

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  kag-player census <archive.xp3>\n  kag-player play <archive.xp3|dir> [--entry program/first.ks] \
         [--choice N]... [--save-at-event N --save-file F] [--load-file F]\n  kag-player extract <archive.xp3> <entry> <out>"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().map(String::as_str) else {
        return usage();
    };
    match command {
        "census" => {
            let Some(path) = args.get(1) else {
                return usage();
            };
            let bytes = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("read {path}: {e}");
                    return ExitCode::FAILURE;
                }
            };
            match Archive::parse(bytes) {
                Ok(archive) => {
                    let mut ks = 0usize;
                    let mut tjs = 0usize;
                    for entry in archive.entries() {
                        if entry.name.ends_with(".ks") {
                            ks += 1;
                        }
                        if entry.name.ends_with(".tjs") {
                            tjs += 1;
                        }
                    }
                    println!("entries {}", archive.entries().len());
                    println!("scripts ks {ks} tjs {tjs}");
                    for entry in archive.entries() {
                        println!(
                            "entry {} {} {}",
                            entry.name,
                            entry.original_size,
                            entry.segments.len()
                        );
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("census: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "extract" => {
            let (Some(path), Some(name), Some(out)) = (args.get(1), args.get(2), args.get(3))
            else {
                return usage();
            };
            let bytes = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("read {path}: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let archive = match Archive::parse(bytes) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("parse: {e}");
                    return ExitCode::FAILURE;
                }
            };
            match archive.extract_named(name) {
                Ok(data) => match std::fs::write(out, &data) {
                    Ok(()) => {
                        println!("wrote {} bytes", data.len());
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        eprintln!("write {out}: {e}");
                        ExitCode::FAILURE
                    }
                },
                Err(e) => {
                    eprintln!("extract: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "play" => {
            let Some(target) = args.get(1) else {
                return usage();
            };
            let mut entry = "first.ks".to_string();
            let mut choices: Vec<usize> = Vec::new();
            let mut save_at: Option<usize> = None;
            let mut save_file: Option<String> = None;
            let mut load_file: Option<String> = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--entry" => {
                        entry = args.get(i + 1).cloned().unwrap_or_default();
                        i += 2;
                    }
                    "--choice" => {
                        if let Some(n) = args.get(i + 1).and_then(|v| v.parse().ok()) {
                            choices.push(n);
                        }
                        i += 2;
                    }
                    "--save-at-event" => {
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
            let path = std::path::Path::new(target);
            let run = if path.is_dir() {
                let mut store = DirStore {
                    root: path.to_path_buf(),
                };
                let mut player = Player::new(&mut store);
                play_with(
                    &mut player,
                    &entry,
                    &choices,
                    save_at,
                    &save_file,
                    &load_file,
                )
            } else {
                let bytes = match std::fs::read(path) {
                    Ok(b) => b,
                    Err(e) => {
                        eprintln!("read {target}: {e}");
                        return ExitCode::FAILURE;
                    }
                };
                let archive = match Archive::parse(bytes) {
                    Ok(a) => a,
                    Err(e) => {
                        eprintln!("parse: {e}");
                        return ExitCode::FAILURE;
                    }
                };
                let mut store = Xp3Store { archive };
                let mut player = Player::new(&mut store);
                play_with(
                    &mut player,
                    &entry,
                    &choices,
                    save_at,
                    &save_file,
                    &load_file,
                )
            };
            match run {
                Ok((trace, stop, hash)) => {
                    for line in &trace {
                        println!("{line}");
                    }
                    println!("stop {stop:?}");
                    println!("trace_events {}", trace.len());
                    println!("trace_hash {hash:016x}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("play: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => usage(),
    }
}

fn play_with<S: Store>(
    player: &mut Player<'_, S>,
    entry: &str,
    choices: &[usize],
    save_at: Option<usize>,
    save_file: &Option<String>,
    load_file: &Option<String>,
) -> Result<(Vec<String>, kag_player::kag::StopReason, u64), String> {
    if let Some(file) = load_file {
        let line = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
        let bookmark = Bookmark::from_line(&line)?;
        let run = player.resume(&bookmark, choices);
        let hash = trace_hash(&run.trace);
        return Ok((run.trace, run.stop, hash));
    }
    match save_at {
        Some(at) => {
            let (run, bookmark) = player.run_with_save(entry, None, choices, at);
            if let (Some(bookmark), Some(file)) = (bookmark, save_file) {
                std::fs::write(file, bookmark.to_line() + "\n").map_err(|e| e.to_string())?;
            }
            let hash = trace_hash(&run.trace);
            Ok((run.trace, run.stop, hash))
        }
        None => {
            let run = player.run(entry, None, choices);
            let hash = trace_hash(&run.trace);
            Ok((run.trace, run.stop, hash))
        }
    }
}
