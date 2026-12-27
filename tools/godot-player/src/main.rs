//! godot-player CLI: the by-hand surface of the G-T16 Godot
//! route (the library in `lib.rs` is the through-code surface).
//!
//!   godot-player census <pack-or-exe>...
//!   godot-player play [--frames N] <pack-or-exe>...
//!
//! `census` prints, per pack: header facts, entry counts by class,
//! MD5 verification totals, the project settings surface, and a
//! per-scene node census. `play` loads the title's main scene and
//! steps it to the first engine-scheduled checkpoint, printing
//! the full trace and the twin-run state hash.
#![forbid(unsafe_code)]

use godot_player::ecfg;
use godot_player::pck::{Pack, Vfs};
use godot_player::play::{self, DEFAULT_FRAME_BUDGET};
use godot_player::{rsrc, scene, tscn};
use std::collections::BTreeMap;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: godot-player <census|play> [--frames N] <pack-or-exe>...");
        return ExitCode::from(2);
    }
    let verb = args[0].as_str();
    let mut frames = DEFAULT_FRAME_BUDGET;
    let mut files: Vec<String> = Vec::new();
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--frames" => {
                i += 1;
                match args.get(i).and_then(|s| s.parse::<u32>().ok()) {
                    Some(n) => frames = n,
                    None => {
                        eprintln!("--frames needs a number");
                        return ExitCode::from(2);
                    }
                }
            }
            other => files.push(other.to_string()),
        }
        i += 1;
    }
    if files.is_empty() {
        eprintln!("no input files");
        return ExitCode::from(2);
    }
    let mut hosts: Vec<(String, Vec<u8>)> = Vec::new();
    for f in &files {
        match std::fs::read(f) {
            Ok(bytes) => hosts.push((f.clone(), bytes)),
            Err(e) => {
                eprintln!("cannot read {f}: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    match verb {
        "census" => census(&hosts),
        "play" => run_play(hosts, frames),
        other => {
            eprintln!("unknown verb {other:?} (want census|play)");
            ExitCode::from(2)
        }
    }
}

fn open_pack(label: &str, bytes: &[u8]) -> Result<Pack, String> {
    if bytes.starts_with(b"GDPC") {
        Pack::load(bytes, label)
    } else {
        Pack::load_host(bytes, label)
    }
}

fn census(hosts: &[(String, Vec<u8>)]) -> ExitCode {
    let mut packs = Vec::new();
    for (label, bytes) in hosts {
        match open_pack(label, bytes) {
            Ok(p) => packs.push(p),
            Err(e) => {
                println!("pack {label}: ERROR {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let bytes_of: Vec<&[u8]> = hosts.iter().map(|(_, b)| b.as_slice()).collect();
    let vfs = Vfs::new(packs);
    for (idx, pack) in vfs.packs.iter().enumerate() {
        let bytes = bytes_of[idx];
        println!(
            "pack {} format={} engine={}.{}.{} flags=0x{:x} base={} entries={}",
            pack.label,
            pack.format_version,
            pack.engine[0],
            pack.engine[1],
            pack.engine[2],
            pack.pack_flags,
            pack.base,
            pack.entries.len()
        );
        if pack.directory_encrypted {
            println!(
                "  directory ENCRYPTED: inventory ends at the header; payload access refused by name"
            );
            continue;
        }
        if pack.directory_salt {
            println!("  directory salt present (v4 sparse+encrypted layout fact; never decrypted)");
        }
        for note in &pack.notes {
            println!("  note: {note}");
        }
        let mut by_ext: BTreeMap<String, usize> = BTreeMap::new();
        let mut encrypted: Vec<&str> = Vec::new();
        let mut removals = 0usize;
        let mut deltas = 0usize;
        for e in &pack.entries {
            *by_ext.entry(e.extension()).or_default() += 1;
            if e.encrypted() {
                encrypted.push(&e.path);
            }
            if e.removal() {
                removals += 1;
            }
            if e.delta() {
                deltas += 1;
            }
        }
        let (ok, bad) = pack.verified_count(bytes);
        println!("  md5 verified={ok} bad={bad} removals={removals} deltas={deltas}");
        for p in &encrypted {
            println!("  encrypted entry (payload refused): {p}");
        }
        let ext_summary: Vec<String> = by_ext.iter().map(|(k, v)| format!("{k}:{v}")).collect();
        println!("  extensions: {}", ext_summary.join(" "));
        // Project settings surface.
        if let Some(e) = pack.find("project.binary").or_else(|| {
            pack.entries
                .iter()
                .find(|x| x.path.ends_with("project.binary"))
        }) {
            match pack.payload(bytes, e) {
                Ok(raw) => {
                    let settings = ecfg::parse_project_binary(raw, pack.engine[0]);
                    println!(
                        "  project.binary walk={} entries={} stop={}",
                        settings.class,
                        settings.entries.len(),
                        settings.stop.as_deref().unwrap_or("-")
                    );
                    if let Some(name) = settings
                        .get("application/config/name")
                        .and_then(|v| v.as_str())
                    {
                        println!("  project name: {name}");
                    }
                    if let Some(main) = settings.main_scene() {
                        println!("  main scene: {main}");
                    }
                }
                Err(err) => println!("  project.binary: {err}"),
            }
        }
        // Scene census: parse every scene entry, count nodes.
        let mut scenes_ok = 0usize;
        let mut scenes_failed: Vec<String> = Vec::new();
        let mut total_nodes = 0usize;
        for e in &pack.entries {
            let is_scn = e.path.ends_with(".scn");
            let is_tscn = e.path.ends_with(".tscn");
            if !is_scn && !is_tscn {
                continue;
            }
            let parsed = (|| -> Result<scene::Scene, String> {
                let raw = pack.payload(bytes, e)?;
                if is_scn {
                    let doc = rsrc::parse(raw)?;
                    scene::from_packed_scene(&doc, &e.path)
                } else {
                    let text = String::from_utf8(raw.to_vec())
                        .map_err(|_| "scene is not UTF-8 text".to_string())?;
                    tscn::parse(&text, &e.path)
                }
            })();
            match parsed {
                Ok(s) => {
                    scenes_ok += 1;
                    total_nodes += s.node_count();
                }
                Err(err) => scenes_failed.push(format!("{}: {}", e.path, err)),
            }
        }
        println!(
            "  scenes parsed={scenes_ok} failed={} nodes_total={total_nodes}",
            scenes_failed.len()
        );
        for f in scenes_failed.iter().take(10) {
            println!("  scene failed: {f}");
        }
        if scenes_failed.len() > 10 {
            println!("  … and {} more scene failures", scenes_failed.len() - 10);
        }
    }
    if !vfs.shadowed.is_empty() {
        println!("shadowed entries (later pack wins):");
        for (path, loser, winner) in &vfs.shadowed {
            println!("  {path}: {loser} shadowed by {winner}");
        }
    }
    ExitCode::SUCCESS
}

fn run_play(hosts: Vec<(String, Vec<u8>)>, frames: u32) -> ExitCode {
    match play::play(hosts, frames) {
        Ok(outcome) => {
            for line in &outcome.trace {
                println!("{line}");
            }
            println!(
                "result main_scene={} project={} nodes={} connections={} checkpoint_frame={} reason={} state_hash={}",
                outcome.main_scene,
                outcome.project_name.as_deref().unwrap_or("-"),
                outcome.node_count,
                outcome.connection_count,
                outcome.checkpoint_frame,
                outcome.checkpoint_reason,
                outcome.state_hash
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("play failed: {e}");
            ExitCode::FAILURE
        }
    }
}
