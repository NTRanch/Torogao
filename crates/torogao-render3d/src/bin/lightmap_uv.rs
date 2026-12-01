//! Lightmap UV authoring tool (B3 follow-on):
//! write a deterministic, non-overlapping chart
//! unwrap into a GLB's TEXCOORD_1 set, leaving
//! every other byte of geometry, skins, morphs and
//! materials untouched, so the AO bake has a real
//! lightmap atlas on estate assets.
//!
//!   render3d-lightmap-uv --in GLB --out GLB
//!       [--texel-density F] [--atlas-size N]
//!       [--padding-texels F] [--manifest FILE]
//!
//! The manifest (format render3d-lightmap-uv/1) is
//! printed to stdout and, when --manifest is given,
//! written to that file: parameters of record, the
//! island rule, per-primitive island/coverage/
//! density figures, the zero-area faces carried,
//! and the input/output hashes. A refusal names
//! what cannot be charted and writes no output.

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_render3d::lightmapuv::{LightmapParams, author_lightmap_uv};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let in_path = PathBuf::from(
        arg_value(&args, "--in").ok_or("usage: render3d-lightmap-uv --in GLB --out GLB")?,
    );
    let out_path = PathBuf::from(arg_value(&args, "--out").ok_or("--out GLB is required")?);
    let mut params = LightmapParams::default();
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
    let manifest = serde_json::json!({
        "format": "render3d-lightmap-uv/1",
        "input": in_path.display().to_string(),
        "input_sha256": report.input_sha256,
        "output": out_path.display().to_string(),
        "output_sha256": report.output_sha256,
        "appended_bytes": report.appended_bytes,
        "parameters": {
            "texel_density_texels_per_metre": params.texel_density,
            "atlas_size": params.atlas_size,
            "padding_texels": params.padding_texels,
        },
        "island_rule": "vertex-connected components (the finest partition a \
                        no-split TEXCOORD_1 assignment admits)",
        "primitives": primitives,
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
