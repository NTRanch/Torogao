//! The `blosm` CLI — the crate's first integration surface: an
//! estate level-construction tool. It imports OSM extracts and
//! SRTM terrain into `env-set/1` set packages that level-record/1
//! records compose, and can emit the Blender-shaped scene of the
//! same package for the Blender host script.
//!
//! Usage:
//!   blosm import --osm <file.osm|file.pbf> --out <dir>
//!       [--centre <lat> <lon>] [--bounds <w> <s> <e> <n>]
//!       [--env-id <id>] [--blender-out <scene.json>]
//!   blosm terrain --dir <hgt-dir> --extent <lonmin> <latmin> <lonmax> <latmax>
//!       --centre <lat> <lon> --out <dir> [--size 3600|1200]
//!       [--decimate <n>] [--primitive quad|triangle] [--env-id <id>]

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use blosm::blender;
use blosm::osm_model::TransverseMercator;
use blosm::osm_record;
use blosm::osm_select::Bounds;
use blosm::pipeline::{ImportOptions, build_package};
use blosm::set_package::{AnchorPoint, EnvSetPackage, IndexedMesh, SetPiece};
use blosm::terrain_grid::{Primitive, TileSource, build_terrain};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("blosm: {message}");
            ExitCode::FAILURE
        }
    }
}

fn arg_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].as_str())
}

fn arg_f64(args: &[String], flag: &str, offset: usize) -> Option<f64> {
    let pos = args.iter().position(|a| a == flag)?;
    args.get(pos + 1 + offset)?.parse::<f64>().ok()
}

fn run(args: &[String]) -> Result<String, String> {
    match args.first().map(String::as_str) {
        Some("import") => run_import(args),
        Some("terrain") => run_terrain(args),
        _ => Err("usage: blosm <import|terrain> [options]".to_string()),
    }
}

fn run_import(args: &[String]) -> Result<String, String> {
    let osm_path = arg_value(args, "--osm").ok_or("--osm <file> is required")?;
    let out_dir = arg_value(args, "--out").ok_or("--out <dir> is required")?;
    let bytes = std::fs::read(osm_path).map_err(|e| format!("read {osm_path}: {e}"))?;
    let records = if osm_path.ends_with(".pbf") {
        let (records, _timestamp) =
            osm_record::parse_pbf_stream(&bytes).map_err(|e| format!("pbf: {e}"))?;
        records
    } else {
        osm_record::parse_xml(&bytes).map_err(|e| format!("xml: {e}"))?
    };
    let mut options = ImportOptions::default();
    if let Some(env_id) = arg_value(args, "--env-id") {
        options.env_id = env_id.to_string();
    }
    if args.iter().any(|a| a == "--centre") {
        let lat = arg_f64(args, "--centre", 0).ok_or("--centre needs <lat> <lon>")?;
        let lon = arg_f64(args, "--centre", 1).ok_or("--centre needs <lat> <lon>")?;
        options.centre = Some((lat, lon));
    }
    if args.iter().any(|a| a == "--bounds") {
        let west = arg_f64(args, "--bounds", 0).ok_or("--bounds needs <w> <s> <e> <n>")?;
        let south = arg_f64(args, "--bounds", 1).ok_or("--bounds needs <w> <s> <e> <n>")?;
        let east = arg_f64(args, "--bounds", 2).ok_or("--bounds needs <w> <s> <e> <n>")?;
        let north = arg_f64(args, "--bounds", 3).ok_or("--bounds needs <w> <s> <e> <n>")?;
        options.bounds = Some(Bounds {
            west,
            south,
            east,
            north,
        });
    }
    let outcome = build_package(&records, &options).map_err(|e| e.to_string())?;
    outcome
        .package
        .write_to(Path::new(out_dir))
        .map_err(|e| format!("write package: {e}"))?;
    let mut summary = format!(
        "imported {} records -> {} pieces in {out_dir} (manifest sha256 {})",
        records.len(),
        outcome.package.pieces.len(),
        outcome.package.manifest_sha256()
    );
    for warning in &outcome.warnings {
        summary.push_str(&format!("\nwarning: {warning}"));
    }
    if let Some(scene_path) = arg_value(args, "--blender-out") {
        let scene = blender::export_scene(&outcome.package).map_err(|e| e.to_string())?;
        std::fs::write(scene_path, blender::scene_json(&scene))
            .map_err(|e| format!("write scene: {e}"))?;
        summary.push_str(&format!("\nblender scene: {scene_path}"));
    }
    Ok(summary)
}

/// A tile source over a directory of `.hgt` / `.hgt.gz` files.
struct DirTileSource {
    dir: PathBuf,
    size: usize,
}

impl TileSource for DirTileSource {
    fn tile_size(&self) -> usize {
        self.size
    }

    fn tile_posts(&self, sw_lat: i32, sw_lon: i32) -> Option<Vec<i16>> {
        let name = blosm::terrain_grid::hgt_file_name(sw_lat as f64, sw_lon as f64);
        let raw_path = self.dir.join(format!("{name}.hgt"));
        let gz_path = self.dir.join(format!("{name}.hgt.gz"));
        let bytes = if raw_path.exists() {
            std::fs::read(raw_path).ok()?
        } else {
            let gz = std::fs::read(gz_path).ok()?;
            gunzip(&gz)?
        };
        let expected = (self.size + 1) * (self.size + 1) * 2;
        if bytes.len() != expected {
            return None;
        }
        let mut posts = Vec::with_capacity((self.size + 1) * (self.size + 1));
        for pair in bytes.as_chunks::<2>().0 {
            posts.push(i16::from_be_bytes([pair[0], pair[1]]));
        }
        Some(posts)
    }
}

/// Minimal gzip member decode: parse the header, inflate the
/// DEFLATE body (the crate's bounded decoder), ignore the trailer.
fn gunzip(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 18 || data[0] != 0x1f || data[1] != 0x8b || data[2] != 8 {
        return None;
    }
    let flags = data[3];
    let mut pos = 10;
    if flags & 0x04 != 0 {
        // FEXTRA
        if pos + 2 > data.len() {
            return None;
        }
        let xlen = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2 + xlen;
    }
    if flags & 0x08 != 0 {
        // FNAME
        while pos < data.len() && data[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flags & 0x10 != 0 {
        // FCOMMENT
        while pos < data.len() && data[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if flags & 0x02 != 0 {
        pos += 2; // FHCRC
    }
    if pos >= data.len() {
        return None;
    }
    blosm::pbf::inflate(&data[pos..]).ok()
}

fn run_terrain(args: &[String]) -> Result<String, String> {
    let dir = arg_value(args, "--dir").ok_or("--dir <hgt-dir> is required")?;
    let out_dir = arg_value(args, "--out").ok_or("--out <dir> is required")?;
    let extent = (
        arg_f64(args, "--extent", 0).ok_or("--extent needs 4 numbers")?,
        arg_f64(args, "--extent", 1).ok_or("--extent needs 4 numbers")?,
        arg_f64(args, "--extent", 2).ok_or("--extent needs 4 numbers")?,
        arg_f64(args, "--extent", 3).ok_or("--extent needs 4 numbers")?,
    );
    let centre = (
        arg_f64(args, "--centre", 0).ok_or("--centre needs <lat> <lon>")?,
        arg_f64(args, "--centre", 1).ok_or("--centre needs <lat> <lon>")?,
    );
    let size: usize = arg_value(args, "--size")
        .unwrap_or("3600")
        .parse()
        .map_err(|_| "--size must be a number".to_string())?;
    let decimate: usize = arg_value(args, "--decimate")
        .unwrap_or("100")
        .parse()
        .map_err(|_| "--decimate must be a number".to_string())?;
    let primitive = match arg_value(args, "--primitive").unwrap_or("quad") {
        "quad" => Primitive::Quad,
        "triangle" => Primitive::Triangle,
        other => return Err(format!("--primitive: unknown {other:?}")),
    };
    let source = DirTileSource {
        dir: PathBuf::from(dir),
        size,
    };
    let projection = TransverseMercator::new(centre.0, centre.1);
    let grid = build_terrain(&source, extent, &projection, decimate, primitive)
        .map_err(|e| e.to_string())?;
    let env_id = arg_value(args, "--env-id").unwrap_or("env-set").to_string();
    let piece = SetPiece {
        name: "terrain".to_string(),
        layer: "terrain".to_string(),
        mesh: IndexedMesh {
            positions: grid.vertices.iter().map(|v| [v.x, v.y, v.z]).collect(),
            faces: grid.faces.clone(),
            edges: Vec::new(),
        },
        anchors: vec![AnchorPoint {
            name: "origin".to_string(),
            position: [0.0, 0.0, 0.0],
        }],
        tags: Default::default(),
        height_offset: grid.height_offset,
    };
    let package = EnvSetPackage {
        env_id,
        pieces: vec![piece],
    };
    package
        .write_to(Path::new(out_dir))
        .map_err(|e| format!("write package: {e}"))?;
    Ok(format!(
        "terrain {}x{} ({} vertices, {} faces, height_offset {}) -> {out_dir} (manifest sha256 {})",
        grid.cols,
        grid.rows,
        grid.vertices.len(),
        grid.faces.len(),
        grid.height_offset,
        package.manifest_sha256()
    ))
}
