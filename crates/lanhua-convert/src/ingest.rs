//! wolfparse JSON ingest.
//!
//! Every file in `wolfparse/out/` is classified by name, parsed
//! into the canonical model, and proven lossless: the typed model
//! re-serialised to a JSON value must equal the source file's
//! `data` value exactly. A field wolfparse grows tomorrow fails
//! here, by name, instead of being dropped on the floor.
//!
//! The envelope (`format`, `source_file`, `source_len`, `stats`)
//! is accounted separately: source hashes and stats land in the
//! bundle's META section.

use std::collections::BTreeMap;
use std::path::Path;

use lanhua_data::model::*;
use serde_json::Value;
use sha2::{Digest, Sha256};

pub struct Ingested {
    pub projects: Vec<ProjectFile>,
    pub databases: Vec<Database>,
    pub common_events: CommonEvents,
    pub maps: Vec<MapData>,
    pub map_tree: MapTree,
    pub open_status: OpenStatus,
    pub tilesets: TileSets,
    pub game_config: GameConfig,
    pub game_wolf: GameWolf,
    pub source_hashes: BTreeMap<String, String>,
    pub source_stats: BTreeMap<String, Value>,
    pub file_count: usize,
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Canonicalise a JSON value for comparison: rebuild every number
/// from its `i64`/`u64` value so representation differences
/// (positive-int vs signed-int storage in serde_json) cannot
/// produce false mismatches. Floats are passed through — the
/// corpus has none, and one appearing would mismatch the typed
/// model (which has no float fields) and fail loudly.
fn canon(v: &Value) -> Value {
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::Number(i.into())
            } else if let Some(u) = n.as_u64() {
                Value::Number(u.into())
            } else {
                v.clone()
            }
        }
        Value::Array(a) => Value::Array(a.iter().map(canon).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), canon(x))).collect()),
        _ => v.clone(),
    }
}

/// Parse one envelope file and prove the typed model lossless
/// against its `data` member.
fn load_typed<T>(name: &str, bytes: &[u8], stats: &mut BTreeMap<String, Value>) -> Result<T, String>
where
    T: serde::de::DeserializeOwned + serde::Serialize,
{
    let root: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("{name}: JSON parse failed: {e}"))?;
    let obj = root
        .as_object()
        .ok_or_else(|| format!("{name}: envelope is not an object"))?;
    let source_file = obj
        .get("source_file")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{name}: envelope has no source_file"))?;
    let expect_source = name.strip_suffix(".json").unwrap_or(name);
    if source_file != expect_source {
        return Err(format!(
            "{name}: envelope source_file {source_file} != expected {expect_source}"
        ));
    }
    let data = obj
        .get("data")
        .ok_or_else(|| format!("{name}: envelope has no data"))?;
    if let Some(s) = obj.get("stats") {
        stats.insert(name.to_string(), s.clone());
    }
    let typed: T = serde_json::from_value(data.clone())
        .map_err(|e| format!("{name}: typed parse failed: {e}"))?;
    let round =
        serde_json::to_value(&typed).map_err(|e| format!("{name}: re-serialise failed: {e}"))?;
    if canon(&round) != canon(data) {
        return Err(format!(
            "{name}: typed model is NOT lossless against the source JSON \
             (a field would be dropped or altered)"
        ));
    }
    Ok(typed)
}

/// Ingest the whole `wolfparse/out/` directory.
pub fn ingest(out_dir: &Path) -> Result<Ingested, String> {
    let mut names: Vec<String> = Vec::new();
    let entries = std::fs::read_dir(out_dir)
        .map_err(|e| format!("cannot list {}: {e}", out_dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("read_dir: {e}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".json") {
            names.push(name);
        }
    }
    names.sort();

    let mut source_hashes: BTreeMap<String, String> = BTreeMap::new();
    let mut source_stats: BTreeMap<String, Value> = BTreeMap::new();
    let mut raw: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for name in &names {
        let bytes =
            std::fs::read(out_dir.join(name)).map_err(|e| format!("cannot read {name}: {e}"))?;
        source_hashes.insert(name.clone(), sha256_hex(&bytes));
        raw.insert(name.clone(), bytes);
    }

    let get = |name: &str| -> Result<&Vec<u8>, String> {
        raw.get(name)
            .ok_or_else(|| format!("wolfparse output is missing {name}"))
    };

    let mut databases: Vec<Database> = Vec::new();
    let mut projects: Vec<ProjectFile> = Vec::new();
    for db in DB_ORDER {
        databases.push(load_typed::<Database>(
            &format!("{db}.dat.json"),
            get(&format!("{db}.dat.json"))?,
            &mut source_stats,
        )?);
        projects.push(load_typed::<ProjectFile>(
            &format!("{db}.project.json"),
            get(&format!("{db}.project.json"))?,
            &mut source_stats,
        )?);
    }
    let common_events: CommonEvents = load_typed(
        "CommonEvent.dat.json",
        get("CommonEvent.dat.json")?,
        &mut source_stats,
    )?;
    let map_tree: MapTree = load_typed(
        "MapTree.dat.json",
        get("MapTree.dat.json")?,
        &mut source_stats,
    )?;
    let open_status: OpenStatus = load_typed(
        "MapTreeOpenStatus.dat.json",
        get("MapTreeOpenStatus.dat.json")?,
        &mut source_stats,
    )?;
    let tilesets: TileSets = load_typed(
        "TileSetData.dat.json",
        get("TileSetData.dat.json")?,
        &mut source_stats,
    )?;
    let game_config: GameConfig =
        load_typed("Game.dat.json", get("Game.dat.json")?, &mut source_stats)?;
    let game_wolf: GameWolf =
        load_typed("Game.wolf.json", get("Game.wolf.json")?, &mut source_stats)?;

    // Maps: MapNNN.mps.json, stored in numeric order; the numeric
    // keys must be contiguous from 0 (a gap is a missing map).
    let mut maps: Vec<(u32, MapData)> = Vec::new();
    for name in raw.keys() {
        if let Some(rest) = name.strip_prefix("Map") {
            if let Some(num) = rest.strip_suffix(".mps.json") {
                if num.len() == 3 && num.bytes().all(|b| b.is_ascii_digit()) {
                    let idx: u32 = num.parse().map_err(|_| format!("{name}: bad map index"))?;
                    let m: MapData = load_typed(name, get(name)?, &mut source_stats)?;
                    maps.push((idx, m));
                    continue;
                }
            }
        }
        // Anything not classified above or below is an error.
        const KNOWN: [&str; 14] = [
            "CDataBase.dat.json",
            "CDataBase.project.json",
            "CommonEvent.dat.json",
            "DataBase.dat.json",
            "DataBase.project.json",
            "Game.dat.json",
            "Game.wolf.json",
            "MapTree.dat.json",
            "MapTreeOpenStatus.dat.json",
            "SysDataBaseBasic.dat.json",
            "SysDataBaseBasic.project.json",
            "SysDatabase.dat.json",
            "SysDatabase.project.json",
            "TileSetData.dat.json",
        ];
        if !KNOWN.contains(&name.as_str()) {
            return Err(format!("unclassified wolfparse output file: {name}"));
        }
    }
    maps.sort_by_key(|(i, _)| *i);
    for (pos, (idx, _)) in maps.iter().enumerate() {
        if *idx != pos as u32 {
            return Err(format!(
                "map files are not contiguous: position {pos} holds Map{idx:03}"
            ));
        }
    }

    Ok(Ingested {
        projects,
        databases,
        common_events,
        maps: maps.into_iter().map(|(_, m)| m).collect(),
        map_tree,
        open_status,
        tilesets,
        game_config,
        game_wolf,
        source_hashes,
        source_stats,
        file_count: names.len(),
    })
}
