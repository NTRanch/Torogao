//! bakin-player CLI: census an `.rbpack`, or play a published
//! RPG Bakin game to the first checkpoint of its opening chain
//! with a canonical event trace and hash.

#![forbid(unsafe_code)]

use bakin_player::play;
use bakin_player::rbpack::Pack;
use bakin_player::rbr;
use std::collections::{BTreeMap, HashMap};
use std::process::ExitCode;

fn ext_of(name: &str) -> String {
    match name.rfind('.') {
        Some(i) => name[i..].to_lowercase(),
        None => "(none)".to_string(),
    }
}

/// Load every `.rbr` in the pack's main zip and walk its chunks.
/// Returns (romVersion, file count, signature histogram).
fn rbr_census(pack: &Pack) -> Result<(i16, usize, BTreeMap<i16, usize>), String> {
    let mut version: Option<i16> = None;
    let mut files = 0usize;
    let mut hist: BTreeMap<i16, usize> = BTreeMap::new();
    for member in &pack.zip_members {
        if !member.name.to_lowercase().ends_with(".rbr") {
            continue;
        }
        let payload = pack
            .zip_payload(&member.name)
            .map_err(|e| format!("{}: {e}", member.name))?;
        let (v, chunks) = rbr::walk(&payload).map_err(|e| format!("{}: {e}", member.name))?;
        match version {
            None => version = Some(v),
            Some(seen) if seen != v => {
                return Err(format!("romVersion differs across files: {seen} vs {v}"));
            }
            _ => {}
        }
        files += 1;
        for chunk in chunks {
            *hist.entry(chunk.sig).or_insert(0) += 1;
        }
    }
    Ok((version.unwrap_or(0), files, hist))
}

/// A parsed GameSettings.rbr: head facts, common events, scripts
/// by GUID, and the file's romVersion.
type GameSettings = (
    rbr::GameHead,
    Vec<rbr::Event>,
    HashMap<String, rbr::Script>,
    i16,
);

/// Parse the GameSettings.rbr member: head facts, common events,
/// and scripts by GUID.
fn load_game_settings(pack: &Pack) -> Result<GameSettings, String> {
    let payload = pack
        .zip_payload("GameSettings.rbr")
        .map_err(|e| format!("GameSettings.rbr: {e}"))?;
    let (version, chunks) = rbr::walk(&payload).map_err(|e| e.to_string())?;
    let mut head = None;
    let mut events = Vec::new();
    let mut scripts = HashMap::new();
    for chunk in &chunks {
        let body = &payload[chunk.offset..chunk.offset + chunk.len];
        match chunk.sig {
            rbr::sig::GAME_SETTINGS => {
                head = Some(rbr::game_head(body).map_err(|e| e.to_string())?);
            }
            rbr::sig::EVENT => events.push(rbr::event(body).map_err(|e| e.to_string())?),
            rbr::sig::SCRIPT => {
                let s = rbr::script(body).map_err(|e| e.to_string())?;
                scripts.insert(s.base.guid.clone(), s);
            }
            _ => {}
        }
    }
    let head = head.ok_or("no GameSettings chunk in GameSettings.rbr")?;
    Ok((head, events, scripts, version))
}

/// Resolve a map GUID to (file name, map name, event ref count).
fn load_map(pack: &Pack, want_guid: &str) -> Result<Option<(String, String, usize)>, String> {
    for member in &pack.zip_members {
        if !member.name.to_lowercase().starts_with("map/")
            || !member.name.to_lowercase().ends_with(".rbr")
        {
            continue;
        }
        let payload = pack
            .zip_payload(&member.name)
            .map_err(|e| format!("{}: {e}", member.name))?;
        let (version, chunks) = rbr::walk(&payload).map_err(|e| e.to_string())?;
        for chunk in &chunks {
            if chunk.sig == rbr::sig::MAP {
                let body = &payload[chunk.offset..chunk.offset + chunk.len];
                let (base, refs) = rbr::map_event_refs(body, version).map_err(|e| e.to_string())?;
                if base.guid == want_guid {
                    return Ok(Some((member.name.clone(), base.name, refs.len())));
                }
            }
        }
    }
    Ok(None)
}

fn census(path: &str) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let pack = Pack::load(&data).map_err(|e| e.to_string())?;
    println!("pack title: {}", pack.title);
    println!("verify: PASS (code {})", pack.verify_code);
    println!("entries: {}", pack.entries.len());
    let mut classes: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for entry in &pack.entries {
        let slot = classes.entry(ext_of(&entry.name)).or_insert((0, 0));
        slot.0 += 1;
        slot.1 += entry.orig_size;
    }
    for (ext, (count, bytes)) in &classes {
        println!("entry class {ext}: {count} files, {bytes} bytes");
    }
    println!("zip members: {}", pack.zip_members.len());
    let (version, files, hist) = rbr_census(&pack)?;
    println!("rbr files: {files}, romVersion {version}");
    for (sig, count) in &hist {
        println!("rbr chunk sig {sig}: {count}");
    }
    Ok(())
}

fn play_cmd(path: &str) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let pack = Pack::load(&data).map_err(|e| e.to_string())?;
    let (head, events, scripts, _version) = load_game_settings(&pack)?;
    println!("game: {}", head.base.name);
    println!(
        "start map: {} at ({}, {})",
        head.start_map, head.start_x, head.start_z
    );
    match load_map(&pack, &head.start_map)? {
        Some((file, name, refs)) => {
            println!("start map file: {file} (\"{name}\"), placed events: {refs}");
        }
        None => return Err(format!("start map {} not found", head.start_map)),
    }
    let opening = play::find_opening(&events, &scripts).map_err(|e| e.to_string())?;
    println!(
        "opening: event \"{}\" sheet \"{}\" trigger {} commands {}",
        opening.event_name,
        opening.sheet_name,
        rbr::trigger_name(opening.script.trigger),
        opening.script.commands.len()
    );
    let (trace, checkpoint) = play::run(&opening, &head.start_map).map_err(|e| e.to_string())?;
    for line in &trace {
        println!("{line}");
    }
    println!("{}", play::render_checkpoint(&checkpoint));
    println!("trace_hash: {}", play::trace_hash(&trace));
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.as_slice() {
        [_, verb, path] if verb == "census" => census(path),
        [_, verb, path] if verb == "play" => play_cmd(path),
        _ => Err("usage: bakin-player <census|play> <data.rbpack>".to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
