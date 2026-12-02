//! Lightmap UV authoring tool (B3 follow-on):
//! write a deterministic, non-overlapping chart
//! unwrap into a GLB's authored lightmap set,
//! leaving every other byte of geometry, skins,
//! morphs and materials untouched, so the AO bake
//! has a real lightmap atlas on estate assets.
//!
//!   render3d-lightmap-uv --in GLB --out GLB
//!       [--target-set <1|2>] [--exclude <name-substr>]...
//!       [--texel-density F] [--atlas-size N]
//!       [--padding-texels F] [--manifest FILE]
//!
//! --target-set names the TEXCOORD set authored:
//! 1 (default) for B3-era artefacts, which carry no
//! TEXCOORD_1; 2 for the finish route — pins carry
//! TEXCOORD_1 as live toon data (the Prima pin
//! measured multi-claim 0.9124 as a lightmap;
//! finish-programme-20261201/PRIMA-RECORD.md), so
//! the finish lightmap set is authored append-only
//! as TEXCOORD_2 and TEXCOORD_1 stays byte-untouched.
//! The step refuses, by name, when a non-excluded
//! primitive already carries the TARGET set; it
//! authors that set, never overwrites it.
//!
//! --exclude <name-substr> is repeatable: primitives
//! whose mesh name contains the substring
//! (case-insensitive) are not authored and gain no
//! target-set entry — the finish route excludes
//! hair this way. Exclusions are recorded in the
//! manifest, never silent.
//!
//! The manifest (format render3d-lightmap-uv/1) is
//! printed to stdout and, when --manifest is given,
//! written to that file: the authored set, the
//! parameters of record (target set and exclusions
//! included), the island rule, per-primitive
//! island/coverage/density figures, the excluded
//! primitives, the zero-area faces carried, and the
//! input/output hashes. A refusal names what cannot
//! be charted and writes no output.

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_render3d::lightmapuv::{LightmapParams, author_lightmap_uv};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

/// Every value of a repeatable flag, in order.
fn arg_values(args: &[String], name: &str) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == name)
        .map(|w| w[1].clone())
        .collect()
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let in_path = PathBuf::from(arg_value(&args, "--in").ok_or(
        "usage: render3d-lightmap-uv --in GLB --out GLB [--target-set <1|2>] \
         [--exclude <name-substr>]... [--texel-density F] [--atlas-size N] \
         [--padding-texels F] [--manifest FILE]",
    )?);
    let out_path = PathBuf::from(arg_value(&args, "--out").ok_or("--out GLB is required")?);
    let mut params = LightmapParams::default();
    if let Some(v) = arg_value(&args, "--target-set") {
        params.target_set = v
            .parse()
            .map_err(|e: std::num::ParseIntError| e.to_string())?;
    }
    params.excludes = arg_values(&args, "--exclude");
    if let Some(v) = arg_value(&args, "--texel-density") {
        params.texel_density = v
            .parse()
            .map_err(|e: std::num::ParseFloatError| e.to_string())?;
    }
    if let Some(v) = arg_value(&args, "--atlas-size") {
        params.atlas_size = v
            .parse()
            .map_err(|e: std::num::ParseIntError| e.to_string())?;
    }
    if let Some(v) = arg_value(&args, "--padding-texels") {
        params.padding_texels = v
            .parse()
            .map_err(|e: std::num::ParseFloatError| e.to_string())?;
    }
    let bytes = std::fs::read(&in_path).map_err(|e| e.to_string())?;
    let (out_bytes, report) = author_lightmap_uv(&bytes, &params).map_err(|e| e.to_string())?;
    std::fs::write(&out_path, &out_bytes).map_err(|e| e.to_string())?;
    let primitives: Vec<serde_json::Value> = report
        .primitives
        .iter()
        .map(|p| {
            serde_json::json!({
                "mesh_index": p.mesh_index,
                "primitive_index": p.primitive_index,
                "mesh_name": p.mesh_name,
                "vertices": p.vertices,
                "unused_vertices": p.unused_vertices,
                "faces": p.faces,
                "zero_area_faces_carried": p.zero_area_faces,
                "islands": p.islands,
                "coverage": p.coverage,
                "achieved_density_texels_per_metre": p.achieved_density,
                "min_gap_texels": p.min_gap_texels,
            })
        })
        .collect();
    let excluded_primitives: Vec<serde_json::Value> = report
        .excluded_primitives
        .iter()
        .map(|p| {
            serde_json::json!({
                "mesh_index": p.mesh_index,
                "primitive_index": p.primitive_index,
                "mesh_name": p.mesh_name,
                "matched_exclude": p.matched_exclude,
            })
        })
        .collect();
    // Format stays render3d-lightmap-uv/1: the
    // manifest's shape is unchanged (same top-level
    // object, same primitives array); the authored
    // set and the exclusions are additive fields,
    // which existing readers tolerate. A /2 bump is
    // reserved for a shape change.
    let manifest = serde_json::json!({
        "format": "render3d-lightmap-uv/1",
        "authored_set": params.target_name(),
        "input": in_path.display().to_string(),
        "input_sha256": report.input_sha256,
        "output": out_path.display().to_string(),
        "output_sha256": report.output_sha256,
        "appended_bytes": report.appended_bytes,
        "parameters": {
            "target_set": params.target_set,
            "texel_density_texels_per_metre": params.texel_density,
            "atlas_size": params.atlas_size,
            "padding_texels": params.padding_texels,
            "excludes": params.excludes,
        },
        "island_rule": format!(
            "vertex-connected components (the finest partition a \
             no-split {} assignment admits)",
            params.target_name()
        ),
        "primitives": primitives,
        "excluded_primitives": excluded_primitives,
    });
    let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    println!("{text}");
    if let Some(path) = arg_value(&args, "--manifest") {
        std::fs::write(&path, format!("{text}\n")).map_err(|e| e.to_string())?;
        println!("wrote {path}");
    }
    println!("wrote {}", out_path.display());
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("render3d-lightmap-uv: {detail}");
            ExitCode::FAILURE
        }
    }
}
