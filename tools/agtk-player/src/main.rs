//! AGTK player — the fleet build route for the Cocos2d-x class
//! (G-T14, 2026-12-27).
//!
//! The class the demand census fingerprinted by `libcocos2d.dll`
//! is uniformly AGTK (Action Game Tsukuru MV / Action Game Maker
//! MV): a Cocos2d-JS runtime executing one project database
//! (`Resources/data/project.json`, `enc`-framed) plus numbered
//! plugin scripts. Fathom censuses and decrypts the data layer;
//! this tool is the torogao-side player: it decrypts a title as
//! shipped, loads the project, and steps its scenes headlessly
//! under the generic AGTK action interpreter.
//!
//! Modes:
//!   census  <dir>                          project census (loader counts)
//!   decrypt <dir> <out-dir>                write decrypted project + plugins
//!   play    <dir> [--boot N] [--title N]   the checkpoint run (see README)
//!           [--budget N] [--settle N]       + twin-run + save/load gates
//!
//! The interpreter core (json / project / interp / save) is ported
//! from the estate's Agnietta cleanroom build — estate-authored
//! clean-room code over the same project format; provenance and
//! residuals are in the README. Plugin JavaScript executes in a
//! sandboxed Boa realm (G-T21, 2026-12-28; src/js.rs): plugins
//! load in title order, their commands, conditions, script
//! commands and per-frame updates run against the bridge, and
//! anything outside the censused AGTK surface is refused by name.

// The ported format model (json / project / interp / save) and the
// plugin state seam carry the full AGTK format: fields and helpers
// the interpreter parses but this player does not read are the
// format's own completeness, not dead code by accident.
#[allow(dead_code)]
mod interp;
#[allow(dead_code)]
mod json;
mod js;
mod pgmmv;
#[allow(dead_code)]
mod plugins;
#[allow(dead_code)]
mod project;
#[allow(dead_code)]
mod save;

#[cfg(test)]
mod tests;

use interp::World;
use json::Json;
use std::path::{Path, PathBuf};

/// project.json size cap (the largest corpus title is ~252 MB).
const MAX_PROJECT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_INFO_BYTES: u64 = 1024 * 1024;

fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Result<u32, String> {
        match c {
            b'A'..=b'Z' => Ok((c - b'A') as u32),
            b'a'..=b'z' => Ok((c - b'a') as u32 + 26),
            b'0'..=b'9' => Ok((c - b'0') as u32 + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("bad base64 byte 0x{c:02x}")),
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return Err(format!("bad base64 length {}", bytes.len()));
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.as_chunks::<4>().0 {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        if pad > 2 {
            return Err("bad base64 padding".into());
        }
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            let v = if c == b'=' { 0 } else { val(c)? };
            n |= v << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

fn read_capped(path: &Path, cap: u64) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > cap {
        return Err(format!(
            "{}: {} bytes exceeds the {cap}-byte cap",
            path.display(),
            meta.len()
        ));
    }
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Load a title directory (the folder holding `Resources/`, or a
/// `Resources/` folder itself, or a folder holding `data/`):
/// unwrap the key, decrypt project.json, parse the project model.
/// Returns the project, the operative key length (the key itself
/// is never printed or stored), and the title's decrypted plugin
/// scripts (prepare/init/numbered, in file order).
fn load_project(
    dir: &Path,
) -> Result<(project::Project, usize, Vec<js::PluginSource>), String> {
    let res = find_resources(dir)?;
    let info_raw = read_capped(&res.join("data/info.json"), MAX_INFO_BYTES)?;
    let info = json::parse(&info_raw)?;
    let key_b64 = info.s("key");
    if key_b64.is_empty() {
        return Err("info.json carries no `key`".into());
    }
    let stored = b64_decode(&key_b64)?;
    let opkey = pgmmv::unwrap_key(&stored).map_err(|e| e.to_string())?;
    let raw = read_capped(&res.join("data/project.json"), MAX_PROJECT_BYTES)?;
    let plain = pgmmv::decrypt_resource(&opkey, &raw).map_err(|e| e.to_string())?;
    let proj = project::load(&plain)?;
    let mut sources: Vec<js::PluginSource> = Vec::new();
    let plugins_dir = res.join("plugins");
    if let Ok(rd) = std::fs::read_dir(&plugins_dir) {
        let mut ps: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .map(|x| x.to_string_lossy().eq_ignore_ascii_case("js"))
                    .unwrap_or(false)
            })
            .collect();
        ps.sort();
        for p in ps {
            let raw = read_capped(&p, MAX_PROJECT_BYTES)?;
            let plain = pgmmv::decrypt_resource(&opkey, &raw).map_err(|e| e.to_string())?;
            let file = p
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            sources.push(js::PluginSource {
                file,
                source: String::from_utf8_lossy(&plain).into_owned(),
            });
        }
    }
    Ok((proj, opkey.len(), sources))
}

fn find_resources(dir: &Path) -> Result<PathBuf, String> {
    for cand in [
        dir.join("Resources"),
        dir.to_path_buf(),
        dir.join("resources"),
    ] {
        if cand.join("data/info.json").is_file() {
            return Ok(cand);
        }
    }
    Err(format!(
        "{}: no Resources/data/info.json under the given directory",
        dir.display()
    ))
}

fn cmd_census(dir: &Path) -> Result<(), String> {
    let (proj, key_len, _sources) = load_project(dir)?;
    let c = project::census(&proj);
    let leaf = |k: &str| proj.leaf_counts.get(k).copied().unwrap_or(0);
    println!("operative-key-len {key_len}");
    println!("scenes {} (loaded {})", leaf("sceneList"), c.scenes);
    println!("objects {} (loaded {})", leaf("objectList"), c.objects);
    println!(
        "animations {} (loaded {})",
        leaf("animationList"),
        c.animations
    );
    println!("texts {}", leaf("textList"));
    println!("plugins {}", leaf("pluginList"));
    println!("actions {}", c.actions);
    println!("links {}", c.links);
    println!("commands {}", c.total_commands);
    println!("commands-fathom-scope {}", c.object_cmd_keys);
    for (scope, n) in &c.cmd_by_scope {
        println!("commands-{scope} {n}");
    }
    Ok(())
}

fn cmd_decrypt(dir: &Path, out_dir: &Path) -> Result<(), String> {
    let res = find_resources(dir)?;
    let info_raw = read_capped(&res.join("data/info.json"), MAX_INFO_BYTES)?;
    let info = json::parse(&info_raw)?;
    let stored = b64_decode(&info.s("key"))?;
    let opkey = pgmmv::unwrap_key(&stored).map_err(|e| e.to_string())?;
    let mut targets: Vec<PathBuf> = vec![res.join("data/project.json")];
    let plugins_dir = res.join("plugins");
    if let Ok(rd) = std::fs::read_dir(&plugins_dir) {
        let mut ps: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().map(|x| x == "js").unwrap_or(false))
            .collect();
        ps.sort();
        targets.extend(ps);
    }
    for t in &targets {
        let raw = read_capped(t, MAX_PROJECT_BYTES)?;
        let plain = pgmmv::decrypt_resource(&opkey, &raw).map_err(|e| e.to_string())?;
        let rel = t.strip_prefix(&res).map_err(|e| e.to_string())?;
        let out = out_dir.join(rel);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&out, &plain).map_err(|e| e.to_string())?;
        println!("{} {}", rel.display(), plain.len());
    }
    Ok(())
}

fn fnv1a(data: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Deterministic state hash: FNV-1a over the canonical save
/// snapshot (sorted stores, scene, live instances).
fn state_hash(w: &mut World) -> u64 {
    // Internals are read at hash time — the engine reads them
    // when it saves, and getInfo is plugin code with its own
    // side effects, so the read cadence is defined here, once
    // per hash, identically for every run.
    js::sync_internals(w);
    fnv1a(json::stringify(&save::snapshot(w)).as_bytes())
}

struct Run {
    world: World<'static>,
    reached_frame: Option<usize>,
    chain: Vec<u64>,
}

fn boot_and_run(
    proj: &'static project::Project,
    sources: &[js::PluginSource],
    boot: i64,
    title: i64,
    budget: usize,
    settle: usize,
) -> Run {
    let mut w = World::new(proj, 0xA67C_2026_1227);
    // Plugins load and initialise before the boot scene, as in
    // the engine.
    js::attach(&mut w, sources.to_vec());
    w.load_scene(boot);
    let mut reached = None;
    for f in 1..=budget {
        w.frame();
        if w.scene_id == title {
            reached = Some(f);
            break;
        }
    }
    let mut chain = Vec::with_capacity(settle);
    if reached.is_some() {
        for _ in 0..settle {
            w.frame();
            chain.push(state_hash(&mut w));
        }
    }
    // The caller leaks the project for the process lifetime, so
    // runs own their worlds against a 'static borrow.
    Run {
        world: w,
        reached_frame: reached,
        chain,
    }
}

fn stores_of(snap: &Json) -> (String, String) {
    (
        json::stringify(snap.get("projectCommonSwitches").unwrap_or(&Json::Null)),
        json::stringify(snap.get("projectCommonVariables").unwrap_or(&Json::Null)),
    )
}

fn cmd_play(
    dir: &Path,
    boot: i64,
    title: i64,
    budget: usize,
    settle: usize,
) -> Result<i32, String> {
    let (proj, key_len, sources) = load_project(dir)?;
    // The worlds borrow the project; leak it for the process
    // lifetime (a short-lived CLI) so runs can own their worlds.
    let proj: &'static project::Project = Box::leak(Box::new(proj));
    println!("operative-key-len {key_len}");
    println!(
        "boot scene {boot}, title scene {title}, budget {budget} frames, settle {settle} frames"
    );

    let mut a = boot_and_run(proj, &sources, boot, title, budget, settle);
    let b = boot_and_run(proj, &sources, boot, title, budget, settle);
    let mut rc = 0;
    match a.reached_frame {
        Some(f) => println!("checkpoint: title scene {title} reached at frame {f}"),
        None => {
            println!("checkpoint: FAIL — title scene {title} not reached within {budget} frames");
            rc = 1;
        }
    }
    if a.chain.is_empty() {
        println!("final-state-hash: none");
    } else {
        println!("final-state-hash {:016x}", a.chain[a.chain.len() - 1]);
    }
    if a.chain == b.chain && a.reached_frame == b.reached_frame {
        println!("twin-run: identical ({} settle hashes)", a.chain.len());
    } else {
        println!("twin-run: FAIL — runs diverged");
        rc = 1;
    }
    // executed vs counted command census for run A
    let mut exec: Vec<(i64, u64)> = a.world.exec_counts.iter().map(|(k, v)| (*k, *v)).collect();
    exec.sort();
    let exec_str: Vec<String> = exec.iter().map(|(t, n)| format!("{t}:{n}")).collect();
    println!("exec-census {}", exec_str.join(" "));
    let mut cond: Vec<(i64, u64)> = a.world.cond_counts.iter().map(|(k, v)| (*k, *v)).collect();
    cond.sort();
    let cond_str: Vec<String> = cond.iter().map(|(t, n)| format!("{t}:{n}")).collect();
    println!("cond-census {}", cond_str.join(" "));
    let loaded = js::loaded_ids(&a.world);
    println!(
        "plugin-js-loaded {} [{}]",
        loaded.len(),
        loaded
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    for (id, why) in js::load_refusals(&a.world) {
        println!("plugin-js-refused {id}: {why}");
    }

    if a.reached_frame.is_some() {
        // ---- save/load (a): snapshot at settle end, restore into a
        // fresh world, resumed hash chain must match the
        // uninterrupted continuation's suffix.
        js::sync_internals(&mut a.world);
        let snap = save::snapshot(&a.world);
        let mut cont: Vec<u64> = Vec::with_capacity(300);
        for _ in 0..300 {
            a.world.frame();
            cont.push(state_hash(&mut a.world));
        }
        let mut c = World::new(proj, 0xA67C_2026_1227);
        // Engine order: plugins initialise at game start (from
        // project internals); the restore then applies the
        // snapshot, and its plugin internals go in through
        // setInternal — a load never re-runs initialize.
        js::attach(&mut c, sources.clone());
        save::restore(&mut c, &snap);
        js::push_internals(&mut c);
        let mut resumed: Vec<u64> = Vec::with_capacity(300);
        for _ in 0..300 {
            c.frame();
            resumed.push(state_hash(&mut c));
        }
        if cont == resumed {
            println!("save-load-snapshot: PASS (300-frame suffix identical)");
        } else {
            let first = cont
                .iter()
                .zip(resumed.iter())
                .position(|(x, y)| x != y)
                .unwrap_or(300);
            println!("save-load-snapshot: FAIL — suffix diverges at frame {first}");
            rc = 1;
        }
        // ---- save/load (b): the class's own loadFile command —
        // a fresh world carrying the snapshot as its save data loads
        // the title scene; the title object's initial action runs
        // loadFile, applying the saved stores.
        let mut d = World::new(proj, 0xA67C_2026_1227);
        js::attach(&mut d, sources.clone());
        d.save_data = Some(snap.clone());
        d.load_scene(title);
        for _ in 0..30 {
            d.frame();
        }
        let applied = d
            .log
            .iter()
            .any(|l| l.contains("loadFile: save data applied"));
        let (sw_a, va_a) = stores_of(&snap);
        let (sw_d, va_d) = stores_of(&save::snapshot(&d));
        if applied && sw_a == sw_d && va_a == va_d && d.scene_id == title {
            println!("save-load-loadfile: PASS (stores + scene applied through cmd 55)");
        } else {
            println!(
                "save-load-loadfile: FAIL — applied={applied} switches-match={} variables-match={} scene={}",
                sw_a == sw_d,
                va_a == va_d,
                d.scene_id
            );
            rc = 1;
        }
    }
    // transcript tail for the record
    let tail: Vec<&String> = a.world.log.iter().take(20).collect();
    for l in tail {
        println!("log {l}");
    }
    Ok(rc)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let run = (|| -> Result<i32, String> {
        match args.get(1).map(|s| s.as_str()) {
            Some("census") => {
                let dir = args.get(2).ok_or("usage: agtk-player census <dir>")?;
                cmd_census(Path::new(dir))?;
                Ok(0)
            }
            Some("decrypt") => {
                let dir = args
                    .get(2)
                    .ok_or("usage: agtk-player decrypt <dir> <out-dir>")?;
                let out = args
                    .get(3)
                    .ok_or("usage: agtk-player decrypt <dir> <out-dir>")?;
                cmd_decrypt(Path::new(dir), Path::new(out))?;
                Ok(0)
            }
            Some("play") => {
                let dir = args.get(2).ok_or("usage: agtk-player play <dir> [--boot N] [--title N] [--budget N] [--settle N]")?;
                let mut boot = 41i64;
                let mut title = 23i64;
                let mut budget = 3600usize;
                let mut settle = 600usize;
                let mut i = 3;
                while i < args.len() {
                    let v = args.get(i + 1).ok_or("flag without a value")?;
                    match args[i].as_str() {
                        "--boot" => boot = v.parse().map_err(|_| "bad --boot")?,
                        "--title" => title = v.parse().map_err(|_| "bad --title")?,
                        "--budget" => budget = v.parse().map_err(|_| "bad --budget")?,
                        "--settle" => settle = v.parse().map_err(|_| "bad --settle")?,
                        other => return Err(format!("unknown flag {other}")),
                    }
                    i += 2;
                }
                cmd_play(Path::new(dir), boot, title, budget, settle)
            }
            _ => Err("usage: agtk-player <census|decrypt|play> ...".into()),
        }
    })();
    match run {
        Ok(rc) => std::process::exit(rc),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    }
}
