//! hypnosis-replay: the S2 deterministic-replay binary.
//!
//! Loads the frozen Conf tables from the title's data of record
//! (`crates/torogao-hypnosis/data/conf/`, relative to this crate's
//! manifest unless `HYPNOSIS_CONF_DIR` names another directory),
//! replays a recorded input sequence (the battery fixture by
//! default, or a script file named on the command line), and
//! prints the per-step state checksums and the final checksum.
//! Two runs with the same inputs print byte-identical output
//! (D-1397 twin-run subject).

use std::collections::BTreeMap;
use std::path::PathBuf;

use torogao_hypnosis_core::cm::Tables;
use torogao_hypnosis_core::replay::{replay, BATTERY_SCRIPT};

fn conf_dir() -> PathBuf {
    if let Ok(d) = std::env::var("HYPNOSIS_CONF_DIR") {
        return PathBuf::from(d);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/conf")
}

fn load_tables() -> Result<Tables, String> {
    let dir = conf_dir();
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
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        texts.insert(name.to_string(), text);
    }
    Tables::from_texts(&texts).map_err(|e| e.to_string())
}

fn main() {
    let script = match std::env::args().nth(1) {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("hypnosis-replay: read {path}: {e}");
                std::process::exit(1);
            }
        },
        None => BATTERY_SCRIPT.to_string(),
    };
    let tables = match load_tables() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("hypnosis-replay: tables: {e}");
            std::process::exit(1);
        }
    };
    match replay(&tables, &script) {
        Ok(outcome) => {
            for (i, sum) in outcome.step_checksums.iter().enumerate() {
                println!("step {}: {}", i + 1, sum);
            }
            println!("final: {}", outcome.final_checksum());
        }
        Err(e) => {
            eprintln!("hypnosis-replay: {e}");
            std::process::exit(1);
        }
    }
}
