//! `torogao-map` — the by-hand face of torogao-map. The library is
//! the through-code face; this CLI is the human face over the same
//! functions (dual usability).
//!
//! Usage:
//!   torogao-map validate <bundle.json>
//!   torogao-map nav-check <bundle.json> <collision_layer> <blocking_tile>...
//!   torogao-map extract-tiles <painting.png> <tile_px>
//!   torogao-map extract-props <painting.png> <cell_px>
//!   torogao-map export <bundle.json> <tiled|godot|ldtk>
//!   torogao-map autotile

use std::collections::BTreeSet;
use std::process::ExitCode;

use torogao_map::{
    MapBundle, blob47_masks, export_godot, export_ldtk, export_tiled, extract_props,
    extract_terrain_tiles, nav_check, wang16_seam_proof,
};

fn load_bundle(path: &str) -> Result<MapBundle, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("cannot parse {path}: {e}"))
}

fn load_png(path: &str) -> Result<image::RgbaImage, String> {
    image::open(path)
        .map(|i| i.to_rgba8())
        .map_err(|e| format!("cannot read {path}: {e}"))
}

fn run(args: &[String]) -> Result<String, String> {
    let cmd = args.first().map(String::as_str).unwrap_or("");
    match cmd {
        "validate" => {
            let bundle = load_bundle(args.get(1).ok_or("validate: missing bundle")?)?;
            let errors = bundle.validate();
            serde_json::to_string(&serde_json::json!({
                "hash": bundle.hash(), "valid": errors.is_empty(), "errors": errors,
            }))
            .map_err(|e| e.to_string())
        }
        "nav-check" => {
            let bundle = load_bundle(args.get(1).ok_or("nav-check: missing bundle")?)?;
            let layer = args.get(2).ok_or("nav-check: missing collision layer")?;
            let mut blocking = BTreeSet::new();
            for a in &args[3..] {
                blocking.insert(a.parse().map_err(|_| "bad blocking tile")?);
            }
            let report = nav_check(&bundle, layer, &blocking)?;
            serde_json::to_string(&report).map_err(|e| e.to_string())
        }
        "extract-tiles" => {
            let painting = load_png(args.get(1).ok_or("extract-tiles: missing painting")?)?;
            let tile: u32 = args
                .get(2)
                .ok_or("extract-tiles: missing tile size")?
                .parse()
                .map_err(|_| "bad tile size")?;
            let ex = extract_terrain_tiles(&painting, tile);
            serde_json::to_string(&ex).map_err(|e| e.to_string())
        }
        "extract-props" => {
            let painting = load_png(args.get(1).ok_or("extract-props: missing painting")?)?;
            let cell: u32 = args
                .get(2)
                .ok_or("extract-props: missing cell size")?
                .parse()
                .map_err(|_| "bad cell size")?;
            let props = extract_props(&painting, cell);
            serde_json::to_string(&props).map_err(|e| e.to_string())
        }
        "export" => {
            let bundle = load_bundle(args.get(1).ok_or("export: missing bundle")?)?;
            let errors = bundle.validate();
            if !errors.is_empty() {
                return Err(format!("bundle does not validate: {errors:?}"));
            }
            let (text, report) = match args.get(2).map(String::as_str) {
                Some("tiled") => export_tiled(&bundle),
                Some("godot") => export_godot(&bundle),
                Some("ldtk") => export_ldtk(&bundle),
                other => return Err(format!("export: unknown format {other:?}")),
            };
            eprintln!(
                "unexported: {}",
                report.unexported.join("; ")
            );
            Ok(text)
        }
        "autotile" => serde_json::to_string(&serde_json::json!({
            "wang16_tiles": 16,
            "wang16_seam_blocks_checked": wang16_seam_proof(),
            "blob47_masks": blob47_masks().len(),
        }))
        .map_err(|e| e.to_string()),
        _ => Err(format!(
            "unknown subcommand {cmd:?}; expected validate|nav-check|extract-tiles|extract-props|export|autotile"
        )),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
