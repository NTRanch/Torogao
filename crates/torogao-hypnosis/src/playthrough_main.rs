//! hypnosis-playthrough: the S4 scripted full playthrough binary.
//!
//! The S7 proof-harness leg (harness contract: data dirs as argv
//! plus `--route <name>`; exit 0 and a `playthrough.*PASS` line on
//! success). Drives one heroine's CM route through the 30-day
//! campaign in `torogao_hypnosis_core::playthrough` and asserts
//! the campaign ends on the day-30 `BigEndTalk` graph with the
//! heroine at her completion threshold.
//!
//! Usage: hypnosis-playthrough <conf_dir> <dialogue_dir> --route <name>
//! The conf dir may instead come from `HYPNOSIS_CONF_DIR`, and the
//! dialogue dir from `HYPNOSIS_DIALOGUE_DIR`; positional dirs win.
//! The dialogue dir is checked for the route heroine's frozen
//! graphs (the CM route's own data) before the campaign runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use torogao_hypnosis_core::cm::Tables;
use torogao_hypnosis_core::playthrough::{ROUTES, run_route};

fn load_tables(dir: &Path) -> Result<Tables, String> {
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    for name in [
        "ConfNPC",
        "ConfYDExp",
        "ConfNPCEXP",
        "ConfSkillCost",
        "ConfBtnSkillLV",
        "ConfShopItem",
        "ConfSXNeedYD",
        "ConfGameDefaultData",
    ] {
        let path = dir.join(format!("{name}.json"));
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        texts.insert(name.to_string(), text);
    }
    Tables::from_texts(&texts).map_err(|e| e.to_string())
}

/// Frozen-graph filename fragment per route heroine (the S1
/// importer's graph naming: `ChatCMBossGirl…`, `ChatNvFangDong…`,
/// `ChatRenQi…` families).
fn route_fragment(route: &str) -> &str {
    match route {
        "BossGirl" => "Boss",
        "NvFangDongGirl" => "NvFangDong",
        "RenQiGirl" => "RenQi",
        _ => route,
    }
}

fn count_route_graphs(dir: &Path, route: &str) -> Result<usize, String> {
    let frag = route_fragment(route);
    let mut n = 0;
    let entries =
        std::fs::read_dir(dir).map_err(|e| format!("read dialogue dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".json") && name.contains(frag) {
            n += 1;
        }
    }
    Ok(n)
}

fn is_conf_dir(p: &Path) -> bool {
    p.join("ConfGameDefaultData.json").is_file()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut route: Option<String> = None;
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--route" {
            i += 1;
            route = args.get(i).cloned();
        } else {
            dirs.push(PathBuf::from(&args[i]));
        }
        i += 1;
    }
    let route = match route {
        Some(r) if ROUTES.contains(&r.as_str()) => r,
        Some(r) => {
            eprintln!("hypnosis-playthrough: unknown route {r} (routes: {ROUTES:?})");
            std::process::exit(1);
        }
        None => {
            eprintln!("hypnosis-playthrough: --route <name> is required");
            std::process::exit(1);
        }
    };
    let mut conf_dir: Option<PathBuf> = None;
    let mut dialogue_dir: Option<PathBuf> = None;
    for d in &dirs {
        if is_conf_dir(d) {
            conf_dir = Some(d.clone());
        } else {
            dialogue_dir = Some(d.clone());
        }
    }
    if conf_dir.is_none() {
        if let Ok(d) = std::env::var("HYPNOSIS_CONF_DIR") {
            conf_dir = Some(PathBuf::from(d));
        }
    }
    if dialogue_dir.is_none() {
        if let Ok(d) = std::env::var("HYPNOSIS_DIALOGUE_DIR") {
            dialogue_dir = Some(PathBuf::from(d));
        }
    }
    let conf_dir = match conf_dir {
        Some(d) => d,
        None => {
            let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/conf");
            if is_conf_dir(&d) {
                d
            } else {
                eprintln!("hypnosis-playthrough: no conf dir given or found");
                std::process::exit(1);
            }
        }
    };
    let tables = match load_tables(&conf_dir) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("hypnosis-playthrough: tables: {e}");
            std::process::exit(1);
        }
    };
    if let Some(dd) = &dialogue_dir {
        match count_route_graphs(dd, &route) {
            Ok(0) => {
                eprintln!(
                    "hypnosis-playthrough: no frozen graphs for route {route} in {}",
                    dd.display()
                );
                std::process::exit(1);
            }
            Ok(n) => println!("hypnosis-playthrough route {route}: {n} frozen graphs present"),
            Err(e) => {
                eprintln!("hypnosis-playthrough: {e}");
                std::process::exit(1);
            }
        }
    }
    match run_route(&tables, &route) {
        Ok(out) => {
            println!(
                "hypnosis-playthrough route {}: days={} commands={} cmdu={} threshold={} end={} checksum={}",
                out.route,
                out.days,
                out.commands,
                out.cmdu,
                out.threshold,
                out.end_graph,
                out.checksum
            );
            println!("playthrough route {}: PASS", out.route);
        }
        Err(e) => {
            eprintln!("hypnosis-playthrough: {e}");
            println!("playthrough route {route}: FAIL");
            std::process::exit(1);
        }
    }
}
