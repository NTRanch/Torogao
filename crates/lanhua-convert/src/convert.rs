//! The convert and verify pipelines.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use lanhua_data::bundle::{DictSection, GameSection, MapTreeSection};
use lanhua_data::lang::{self, LangClass};
use lanhua_data::model::*;
use lanhua_data::text::{parse_text, render_text};
use lanhua_data::{GameData, validate};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::assets;
use crate::extract;
use crate::ingest;
use crate::translations;

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn lang_name(l: LangClass) -> &'static str {
    match l {
        LangClass::Jp => "jp",
        LangClass::CnSimplified => "cn_simplified",
        LangClass::HanUndetermined => "han_undetermined",
        LangClass::Mixed => "mixed",
        LangClass::Kr => "kr",
        LangClass::NonCjk => "non_cjk",
    }
}

/// Recursively collect `.txt` files under `root` as sorted
/// `/`-separated relative paths; any other file is an error.
fn walk_text(root: &Path) -> Result<Vec<String>, String> {
    fn rec(dir: &Path, prefix: &str, out: &mut Vec<String>) -> Result<(), String> {
        let entries =
            std::fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("read_dir: {e}"))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let ty = entry
                .file_type()
                .map_err(|e| format!("file_type {rel}: {e}"))?;
            if ty.is_dir() {
                rec(&entry.path(), &rel, out)?;
            } else if ty.is_file() {
                if !name.ends_with(".txt") {
                    return Err(format!("text corpus: unaccounted non-.txt file {rel}"));
                }
                out.push(rel);
            } else {
                return Err(format!("text corpus: {rel} is neither file nor directory"));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    rec(root, "", &mut out)?;
    out.sort();
    Ok(out)
}

pub struct ConvertArgs {
    pub seat: PathBuf,
    pub dict_dir: PathBuf,
    pub out: PathBuf,
    pub expect: Option<PathBuf>,
    pub translations: Option<PathBuf>,
}

pub fn run_convert(args: &ConvertArgs) -> Result<String, String> {
    // 1. Dictionaries.
    let cmd_path = args.dict_dir.join("command-dictionary.json");
    let db_path = args.dict_dir.join("database-dictionary.json");
    let cmd_bytes =
        std::fs::read(&cmd_path).map_err(|e| format!("cannot read {}: {e}", cmd_path.display()))?;
    let db_bytes =
        std::fs::read(&db_path).map_err(|e| format!("cannot read {}: {e}", db_path.display()))?;
    let cmd_dict: Value =
        serde_json::from_slice(&cmd_bytes).map_err(|e| format!("command dictionary: {e}"))?;
    let db_dict: Value =
        serde_json::from_slice(&db_bytes).map_err(|e| format!("database dictionary: {e}"))?;
    let cmd_sha = sha256_hex(&cmd_bytes);
    let db_sha = sha256_hex(&db_bytes);

    // 2. wolfparse ingest (lossless-proven).
    let ing = ingest::ingest(&args.seat.join("wolfparse/out"))?;

    // 3. Cured Text corpus (parse + byte-identical re-render).
    let text_root = args.seat.join("translation/Text-cured");
    let text_rels = walk_text(&text_root)?;
    let mut text_files = Vec::new();
    let mut text_hashes: BTreeMap<String, String> = BTreeMap::new();
    for rel in &text_rels {
        let bytes = std::fs::read(text_root.join(rel))
            .map_err(|e| format!("cannot read text {rel}: {e}"))?;
        text_hashes.insert(rel.clone(), sha256_hex(&bytes));
        let parsed = parse_text(rel, &bytes).map_err(|e| format!("{rel}: {e}"))?;
        if render_text(&parsed) != bytes {
            return Err(format!("{rel}: text model re-render is not byte-identical"));
        }
        text_files.push(parsed);
    }

    // 4. B4 string table.
    let mut strings = extract::extract(
        &ing.projects,
        &ing.databases,
        &ing.common_events,
        &ing.maps,
        &ing.tilesets,
        &ing.game_config,
    );

    // 4b. B4 consolidated translations (when supplied): fold the
    // English table into the string entries. Strict — a table
    // that disagrees with the extracted corpus fails the convert.
    let fold = match &args.translations {
        Some(path) => Some(translations::attach(&mut strings, path)?),
        None => None,
    };

    // 5. Assets: census, manifest verification, pack.
    std::fs::create_dir_all(&args.out)
        .map_err(|e| format!("cannot create {}: {e}", args.out.display()))?;
    let pack_path = args.out.join("lanhua.assets");
    let asset_outcome = assets::run(
        &args.seat.join("game"),
        &args.seat.join("extracted-manifest.sha256"),
        &pack_path,
    )?;

    // 6. Assemble, measure, validate.
    let mut game = GameData {
        meta: BundleMeta {
            format_version: lanhua_data::bundle::FORMAT_VERSION,
            title: "lanhua-xuanlan".to_string(),
            source_hashes: ing.source_hashes.clone(),
            source_stats: ing.source_stats.clone(),
            text_hashes,
            command_dict_sha256: cmd_sha.clone(),
            database_dict_sha256: db_sha.clone(),
            counts: CorpusCounts {
                wolfparse_files: ing.file_count as u64,
                ..CorpusCounts::default()
            },
            asset_count_packed: asset_outcome.packed.len() as u64,
            asset_bytes_packed: asset_outcome.pack_bytes,
        },
        dict: DictSection {
            command: cmd_dict,
            database: db_dict,
        },
        projects: ing.projects,
        databases: ing.databases,
        common_events: ing.common_events,
        maps: ing.maps,
        map_tree: MapTreeSection {
            tree: ing.map_tree,
            open_status: ing.open_status,
        },
        tilesets: ing.tilesets,
        game: GameSection {
            config: ing.game_config,
            wolf: ing.game_wolf,
        },
        text_files,
        strings,
        assets: asset_outcome.packed.clone(),
    };
    let measured = game.measure_counts();
    game.meta.counts = measured.clone();
    let report = validate::validate(&game).map_err(|e| e.to_string())?;

    // 7. Census expectations (the GAP-2 / adaptation numbers, when
    // supplied): every field present must match exactly.
    if let Some(expect_path) = &args.expect {
        check_expectations(expect_path, &measured, &asset_outcome)?;
    }

    // 8. Write bundle + manifest + string table.
    let bundle_bytes = game.to_bundle().map_err(|e| e.to_string())?;
    let bundle_path = args.out.join("lanhua.bundle");
    std::fs::write(&bundle_path, &bundle_bytes)
        .map_err(|e| format!("cannot write {}: {e}", bundle_path.display()))?;
    let pack_bytes_disk =
        std::fs::read(&pack_path).map_err(|e| format!("cannot re-read pack: {e}"))?;

    let string_census = string_census(&game.strings);
    let mut by_disposition: BTreeMap<&str, u64> = BTreeMap::new();
    for row in &asset_outcome.rows {
        *by_disposition.entry(row.disposition.as_str()).or_default() += 1;
    }
    let manifest = json!({
        "title": "lanhua-xuanlan",
        "bundle_file": "lanhua.bundle",
        "bundle_sha256": sha256_hex(&bundle_bytes),
        "bundle_bytes": bundle_bytes.len(),
        "assets_file": "lanhua.assets",
        "assets_sha256": sha256_hex(&pack_bytes_disk),
        "assets_bytes": pack_bytes_disk.len(),
        "counts": measured,
        "validation": {
            "distinct_codes": report.distinct_codes,
            "distinct_route_ids": report.distinct_route_ids,
        },
        "dictionaries": {
            "command": {"file": "command-dictionary.json", "sha256": cmd_sha},
            "database": {"file": "database-dictionary.json", "sha256": db_sha},
        },
        "inputs": {
            "wolfparse_files": ing.file_count,
            "text_files": game.text_files.len(),
            "game_tree_files": asset_outcome.rows.len(),
            "manifest_entries": asset_outcome.manifest_entries,
            "manifest_verified": asset_outcome.manifest_verified,
            "by_disposition": by_disposition,
        },
        "string_census": string_census,
        "translations": fold.as_ref().map(|f| json!({
            "file": f.file_name,
            "sha256": f.file_sha256,
            "rows": f.rows,
            "translated_rows": f.translated_rows,
            "passthrough_rows": f.passthrough_rows,
            "entries_attached": f.entries_attached,
        })),
        "assets": asset_outcome.rows.iter().map(|r| json!({
            "path": r.path,
            "size": r.size,
            "sha256": assets::hex(&r.sha256),
            "in_manifest": r.in_manifest,
            "disposition": r.disposition.as_str(),
            "pack_offset": r.pack_offset,
        })).collect::<Vec<_>>(),
    });
    let manifest_path = args.out.join("manifest.json");
    std::fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("cannot write {}: {e}", manifest_path.display()))?;

    let table_path = args.out.join("string-table.jsonl");
    let mut table = String::new();
    for e in &game.strings {
        let mut row = json!({
            "id": e.id,
            "source": e.source,
            "lang": lang_name(e.lang),
            "evidence": e.evidence,
            "text": e.text,
        });
        if let Some(en) = &e.en {
            row["en"] = json!(en);
        }
        table.push_str(&serde_json::to_string(&row).map_err(|e2| e2.to_string())?);
        table.push('\n');
    }
    std::fs::write(&table_path, table)
        .map_err(|e| format!("cannot write {}: {e}", table_path.display()))?;

    let mut summary = format!(
        "converted: bundle {} bytes sha256 {} | assets {} bytes ({} files) | \
         commands {} ({} distinct codes, {} route ids) | strings {} entries",
        bundle_bytes.len(),
        sha256_hex(&bundle_bytes),
        pack_bytes_disk.len(),
        game.assets.len(),
        measured.ce_commands + measured.map_commands,
        report.distinct_codes,
        report.distinct_route_ids,
        game.strings.len(),
    );
    if let Some(f) = &fold {
        summary.push_str(&format!(
            " | translations {} rows ({} translated, {} passthrough) -> {} entries attached",
            f.rows, f.translated_rows, f.passthrough_rows, f.entries_attached
        ));
    }
    Ok(summary)
}

fn string_census(strings: &[StringEntry]) -> Value {
    let mut by_lang: BTreeMap<&str, u64> = BTreeMap::new();
    let mut by_source: BTreeMap<&str, u64> = BTreeMap::new();
    let mut distinct: BTreeSet<&str> = BTreeSet::new();
    let mut cjk_bearing: u64 = 0;
    let mut cjk_chars_total: u64 = 0;
    for e in strings {
        *by_lang.entry(lang_name(e.lang)).or_default() += 1;
        *by_source.entry(e.source.as_str()).or_default() += 1;
        distinct.insert(e.text.as_str());
        if e.lang.is_cjk() {
            cjk_bearing += 1;
            cjk_chars_total += lang::cjk_chars(&e.text);
        }
    }
    json!({
        "entries": strings.len(),
        "distinct_texts": distinct.len(),
        "cjk_bearing": cjk_bearing,
        "cjk_chars": cjk_chars_total,
        "by_lang": by_lang,
        "by_source": by_source,
    })
}

fn check_expectations(
    path: &Path,
    measured: &CorpusCounts,
    asset_outcome: &assets::AssetOutcome,
) -> Result<(), String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("cannot read expectations: {e}"))?;
    let exp: Value = serde_json::from_str(&text).map_err(|e| format!("expectations: {e}"))?;
    let obj = exp.as_object().ok_or("expectations: not an object")?;
    let check = |key: &str, actual: u64| -> Result<(), String> {
        if let Some(want) = obj.get(key) {
            let want = want
                .as_u64()
                .ok_or(format!("expectations: {key} is not a number"))?;
            if want != actual {
                return Err(format!(
                    "expectation failed: {key} — expected {want}, measured {actual}"
                ));
            }
        }
        Ok(())
    };
    let check_arr = |key: &str, actual: &[u64; 4]| -> Result<(), String> {
        if let Some(want) = obj.get(key) {
            let want = want
                .as_array()
                .ok_or(format!("expectations: {key} is not an array"))?;
            for (i, w) in want.iter().enumerate() {
                let w = w
                    .as_u64()
                    .ok_or(format!("expectations: {key}[{i}] not a number"))?;
                if w != actual[i] {
                    return Err(format!(
                        "expectation failed: {key}[{i}] — expected {w}, measured {}",
                        actual[i]
                    ));
                }
            }
        }
        Ok(())
    };
    check_arr("db_types", &measured.db_types)?;
    check_arr("db_records", &measured.db_records)?;
    check("wolfparse_files", measured.wolfparse_files)?;
    check("ce_events", measured.ce_events)?;
    check("ce_commands", measured.ce_commands)?;
    check("maps", measured.maps)?;
    check("map_events", measured.map_events)?;
    check("map_pages", measured.map_pages)?;
    check("map_commands", measured.map_commands)?;
    check("tilesets", measured.tilesets)?;
    check("tiles", measured.tiles)?;
    check("text_files", measured.text_files)?;
    check("text_jp_blocks", measured.text_jp_blocks)?;
    check("string_entries", measured.string_entries)?;
    check("game_tree_files", asset_outcome.rows.len() as u64)?;
    check("manifest_entries", asset_outcome.manifest_entries as u64)?;
    Ok(())
}

pub fn run_verify(bundle_path: &Path, assets_path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(bundle_path)
        .map_err(|e| format!("cannot read {}: {e}", bundle_path.display()))?;
    let data = GameData::from_bundle(&bytes).map_err(|e| e.to_string())?;
    let report = validate::validate(&data).map_err(|e| e.to_string())?;
    assets::verify_pack(assets_path, &data.assets)?;
    Ok(format!(
        "verify OK: {} commands ({} distinct codes, {} route ids), {} maps, \
         {} db records, {} string entries, {} assets hash-verified",
        report.counts.ce_commands + report.counts.map_commands,
        report.distinct_codes,
        report.distinct_route_ids,
        report.counts.maps,
        report.counts.db_records.iter().sum::<u64>(),
        report.counts.string_entries,
        data.assets.len(),
    ))
}
