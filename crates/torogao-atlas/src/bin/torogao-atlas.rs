//! torogao-atlas — the atlas packer's command surface.
//!
//! - `pack --manifest M.json --atlas-out A.rgba --map-out R.json`
//!   Pack the manifest's per-part pages into one atlas plus its
//!   region map. Page paths resolve relative to the manifest.
//! - `verify --manifest M.json --atlas A.rgba --map R.json`
//!   Mechanical per-part pixel identity through the map; a JSON
//!   report goes to stdout.
//! - `validate-map --map R.json`
//!   The map validator alone: hash binding, unique names, gutter
//!   geometry, no overlapping padded rects.
//! - `anchors --manifest M.json --atlas A.rgba --map R.json
//!   --anchors G.json`
//!   Re-run palette anchors (the art-gates shape: `anchors` array
//!   of {part, at:[x,y], want:"#RRGGBB"}) through the atlas.
//!
//! Exit law: 0 = pass, 1 = a gate failed (report still printed),
//! 2 = the input was refused by name (error on stderr).
//! By hand, the workflow is the same commands over hand-authored
//! manifest JSON — see the crate README. The documents are the
//! record; there is no other state.

use std::collections::HashMap;
use std::process::ExitCode;

use torogao_atlas::manifest::PageManifest;
use torogao_atlas::pack::{LoadedPage, pack};
use torogao_atlas::regionmap::{build_map, parse_map, validate_map};
use torogao_atlas::verify::{Anchor, verify_anchors, verify_identity};
use torogao_atlas::{Point, canonical_json, sha256_hex};

type CliResult<T> = Result<T, String>;

fn io_read(path: &str) -> CliResult<Vec<u8>> {
    std::fs::read(path).map_err(|err| format!("read {path}: {err}"))
}

fn io_write(path: &str, bytes: &[u8]) -> CliResult<()> {
    std::fs::write(path, bytes).map_err(|err| format!("write {path}: {err}"))
}

fn parse_flags(args: &[String]) -> HashMap<String, String> {
    let mut flags = HashMap::new();
    let mut index = 0;
    while index + 1 < args.len() {
        if args[index].starts_with("--") {
            flags.insert(args[index][2..].to_string(), args[index + 1].clone());
            index += 2;
        } else {
            index += 1;
        }
    }
    flags
}

fn flag<'a>(flags: &'a HashMap<String, String>, name: &str) -> CliResult<&'a str> {
    flags
        .get(name)
        .map(|value| value.as_str())
        .ok_or_else(|| format!("missing --{name}"))
}

/// A manifest plus its pages, loaded from disk.
struct Loaded {
    manifest: PageManifest,
    manifest_sha256: String,
    page_bytes: Vec<(String, Vec<u8>)>,
    page_sha256: HashMap<String, String>,
}

fn load(manifest_path: &str) -> CliResult<Loaded> {
    let bytes = io_read(manifest_path)?;
    let manifest = PageManifest::from_json(&bytes).map_err(|err| format!("refused: {err}"))?;
    let dir = std::path::Path::new(manifest_path)
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    let mut page_bytes = Vec::with_capacity(manifest.parts.len());
    let mut page_sha256 = HashMap::with_capacity(manifest.parts.len());
    for part in &manifest.parts {
        let path = dir.join(&part.page);
        let data = std::fs::read(&path)
            .map_err(|err| format!("page for {}: read {}: {err}", part.name, path.display()))?;
        page_sha256.insert(part.name.clone(), sha256_hex(&data));
        page_bytes.push((part.name.clone(), data));
    }
    Ok(Loaded {
        manifest_sha256: sha256_hex(&bytes),
        manifest,
        page_bytes,
        page_sha256,
    })
}

fn loaded_pages(loaded: &Loaded) -> Vec<LoadedPage<'_>> {
    loaded
        .page_bytes
        .iter()
        .map(|(name, bytes)| LoadedPage {
            name: name.as_str(),
            bytes: bytes.as_slice(),
        })
        .collect()
}

fn cmd_pack(flags: &HashMap<String, String>) -> CliResult<ExitCode> {
    let loaded = load(flag(flags, "manifest")?)?;
    let pages = loaded_pages(&loaded);
    let packed = pack(&loaded.manifest, &pages).map_err(|err| format!("refused: {err}"))?;
    let map = build_map(
        &loaded.manifest,
        &loaded.manifest_sha256,
        &packed,
        &|name| loaded.page_sha256.get(name).cloned().unwrap_or_default(),
    );
    io_write(flag(flags, "atlas-out")?, &packed.pixels)?;
    io_write(flag(flags, "map-out")?, canonical_json(&map).as_bytes())?;
    println!(
        "packed {} parts into {}x{} atlas (gutter {} px)",
        packed.placements.len(),
        packed.width,
        packed.height,
        torogao_atlas::GUTTER_PX
    );
    Ok(ExitCode::SUCCESS)
}

fn load_map_and_atlas(
    flags: &HashMap<String, String>,
) -> CliResult<(torogao_atlas::regionmap::RegionMap, Vec<u8>)> {
    let map_bytes = io_read(flag(flags, "map")?)?;
    let map = parse_map(&map_bytes).map_err(|err| format!("refused: {err}"))?;
    let atlas = io_read(flag(flags, "atlas")?)?;
    Ok((map, atlas))
}

fn cmd_verify(flags: &HashMap<String, String>) -> CliResult<ExitCode> {
    let loaded = load(flag(flags, "manifest")?)?;
    let (map, atlas) = load_map_and_atlas(flags)?;
    let pages = loaded_pages(&loaded);
    let report = verify_identity(
        &loaded.manifest,
        &pages,
        &atlas,
        map.atlas_width,
        map.atlas_height,
        &map,
    )
    .map_err(|err| format!("refused: {err}"))?;
    let parts: Vec<serde_json::Value> = report
        .parts
        .iter()
        .map(|part| {
            serde_json::json!({
                "name": part.name,
                "pixels_compared": part.pixels_compared,
                "pixels_mismatched": part.pixels_mismatched,
                "first_mismatch": part.first_mismatch.map(|(x, y)| serde_json::json!([x, y])),
            })
        })
        .collect();
    let compared: u64 = report.parts.iter().map(|p| p.pixels_compared).sum();
    let mismatched: u64 = report.parts.iter().map(|p| p.pixels_mismatched).sum();
    let doc = serde_json::json!({
        "format": "atlas-identity-report/1",
        "parts_checked": report.parts.len(),
        "pixels_compared": compared,
        "pixels_mismatched": mismatched,
        "atlas_sha_matches_map": report.atlas_sha_matches_map,
        "all_exact": report.all_exact,
        "parts": parts,
    });
    println!("{}", canonical_json(&doc));
    let pass = report.all_exact && report.atlas_sha_matches_map;
    Ok(if pass {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn cmd_validate_map(flags: &HashMap<String, String>) -> CliResult<ExitCode> {
    let map_bytes = io_read(flag(flags, "map")?)?;
    let map = parse_map(&map_bytes).map_err(|err| format!("refused: {err}"))?;
    match validate_map(&map) {
        Ok(()) => {
            println!(
                "region map valid: {} parts, no overlapping padded rects",
                map.parts.len()
            );
            Ok(ExitCode::SUCCESS)
        }
        Err(err) => {
            eprintln!("refused: {err}");
            Ok(ExitCode::from(2))
        }
    }
}

fn cmd_anchors(flags: &HashMap<String, String>) -> CliResult<ExitCode> {
    let (_loaded, map, atlas) = {
        let loaded = load(flag(flags, "manifest")?)?;
        let (map, atlas) = load_map_and_atlas(flags)?;
        (loaded, map, atlas)
    };
    let gates: serde_json::Value = serde_json::from_slice(&io_read(flag(flags, "anchors")?)?)
        .map_err(|err| format!("anchors document: {err}"))?;
    let anchors: Vec<Anchor> = gates["anchors"]
        .as_array()
        .ok_or("anchors document has no anchors array")?
        .iter()
        .map(|entry| {
            let at = entry["at"].as_array().ok_or("anchor at is not an array")?;
            Ok(Anchor {
                part: entry["part"].as_str().unwrap_or("").to_string(),
                at: Point {
                    x: at.first().and_then(|n| n.as_u64()).unwrap_or(0) as u32,
                    y: at.get(1).and_then(|n| n.as_u64()).unwrap_or(0) as u32,
                },
                want_hex: entry["want"].as_str().unwrap_or("").to_string(),
            })
        })
        .collect::<CliResult<Vec<_>>>()?;
    let outcomes = verify_anchors(&anchors, &atlas, map.atlas_width, &map)
        .map_err(|err| format!("refused: {err}"))?;
    let exact = outcomes.iter().filter(|o| o.exact).count();
    let rows: Vec<serde_json::Value> = outcomes
        .iter()
        .map(|o| {
            serde_json::json!({
                "part": o.part, "at": [o.at.x, o.at.y],
                "got": o.got_hex, "want": o.want_hex, "exact": o.exact,
            })
        })
        .collect();
    let doc = serde_json::json!({
        "format": "atlas-anchor-report/1",
        "anchors_checked": outcomes.len(),
        "anchors_exact": exact,
        "all_exact": exact == outcomes.len(),
        "anchors": rows,
    });
    println!("{}", canonical_json(&doc));
    Ok(if exact == outcomes.len() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        eprintln!("usage: torogao-atlas <pack|verify|validate-map|anchors> --flag value ...");
        return ExitCode::from(2);
    };
    let flags = parse_flags(&args[1..]);
    let result = match command.as_str() {
        "pack" => cmd_pack(&flags),
        "verify" => cmd_verify(&flags),
        "validate-map" => cmd_validate_map(&flags),
        "anchors" => cmd_anchors(&flags),
        other => Err(format!("unknown command {other}")),
    };
    match result {
        Ok(code) => code,
        Err(err) => {
            eprintln!("torogao-atlas: {err}");
            ExitCode::from(2)
        }
    }
}
