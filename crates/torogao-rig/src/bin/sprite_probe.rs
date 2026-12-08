//! sprite_probe — the hand surface for torogao's sprite runtime
//! consumer (consumer-coverage census class 5, 2026-12-08).
//!
//! Usage: `sprite_probe <model.inx> [--json] [Param=value[,y] ...]
//!        [--atlas <sheet.png> --out <frame.png>
//!         [--width N] [--height N] [--scale F]]`
//!
//! With `--atlas`, the probe also renders the driven frame
//! through the sprite draw path: the atlas image (PNG or TGA)
//! is registered under every binding's atlas name, the frame is
//! rasterized with `render_frame_with_sprites`, and the canvas
//! is written to `--out` as a PNG — the hand surface for
//! inspecting which cell was actually drawn, not just selected.
//!
//! Loads an INP1 puppet, drives one frame with the given
//! parameter assignments (each `Param=value` sets the parameter's
//! x component, `Param=x,y` sets both), and prints the evaluated
//! sprite cell selection of every binding in the model's estate
//! `ai.qompass.torogao.sprites` extension, in declaration order:
//! the node and atlas names, the selected cell, and its grid
//! position (column, row). With `--json` the selections print as
//! one JSON array — the byte-stable form the twin-run gate diffs.
//!
//! A model with no sprite extension prints an empty selection
//! list (text: nothing; JSON: `[]`) and exits 0: no consumer
//! surface is also a reportable answer. Load and argument errors
//! print to stderr and exit 2.

use std::process::ExitCode;

use torogao_rig::math::Vec2;
use torogao_rig::render::SpriteAtlases;
use torogao_rig::texture::{DecodeStats, decode_texture};
use torogao_rig::{Evaluator, load_inp, render_frame_with_sprites};

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut json = false;
    let mut path: Option<String> = None;
    let mut assignments: Vec<(String, Vec2)> = Vec::new();
    let mut atlas_path: Option<String> = None;
    let mut out_path: Option<String> = None;
    let mut width: usize = 40;
    let mut height: usize = 40;
    let mut scale: f32 = 1.0;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--atlas" => {
                atlas_path = Some(iter.next().ok_or("--atlas needs a file argument")?.clone());
                continue;
            }
            "--out" => {
                out_path = Some(iter.next().ok_or("--out needs a file argument")?.clone());
                continue;
            }
            "--width" => {
                width = iter
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--width needs a positive integer")?;
                continue;
            }
            "--height" => {
                height = iter
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--height needs a positive integer")?;
                continue;
            }
            "--scale" => {
                scale = iter
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--scale needs a number")?;
                continue;
            }
            _ => {}
        }
        if arg == "--json" {
            json = true;
            continue;
        }
        if path.is_none() {
            path = Some(arg.clone());
            continue;
        }
        let (name, raw) = arg
            .split_once('=')
            .ok_or_else(|| format!("assignment {arg:?} is not Param=value[,y]"))?;
        let mut parts = raw.split(',');
        let x: f32 = parts
            .next()
            .and_then(|p| p.parse().ok())
            .ok_or_else(|| format!("assignment {arg:?} has a non-numeric x"))?;
        let y: f32 = match parts.next() {
            None => 0.0,
            Some(p) => p
                .parse()
                .map_err(|_| format!("assignment {arg:?} has a non-numeric y"))?,
        };
        if parts.next().is_some() {
            return Err(format!("assignment {arg:?} has too many components"));
        }
        assignments.push((name.to_owned(), Vec2::new(x, y)));
    }
    let Some(path) = path else {
        return Err("usage: sprite_probe <model.inx> [--json] [Param=value[,y] ...]".to_owned());
    };
    let bytes = std::fs::read(&path).map_err(|e| format!("read {path}: {e}"))?;
    let model = load_inp(&bytes).map_err(|e| format!("load {path}: {e}"))?;
    let mut evaluator = Evaluator::new(model);
    evaluator.begin_frame();
    for (name, value) in &assignments {
        evaluator
            .set_param(name, *value)
            .map_err(|e| format!("set {name}: {e}"))?;
    }
    evaluator.end_frame(0.0);
    if let Some(atlas_file) = &atlas_path {
        let out = out_path
            .as_deref()
            .ok_or("--atlas needs --out <frame.png> to write the rendered frame")?;
        let bytes = std::fs::read(atlas_file).map_err(|e| format!("read {atlas_file}: {e}"))?;
        let encoding = if atlas_file.to_ascii_lowercase().ends_with(".tga") {
            1
        } else {
            0
        };
        let mut stats = DecodeStats::default();
        let texture = decode_texture(&bytes, encoding, &mut stats)
            .map_err(|e| format!("decode atlas {atlas_file}: {e}"))?;
        let mut atlases = SpriteAtlases::new();
        for binding in &evaluator.model().sprites {
            atlases.register(binding.atlas.clone(), texture.clone());
        }
        let canvas = render_frame_with_sprites(&evaluator, width, height, scale, &atlases)
            .map_err(|e| format!("render with atlas {atlas_file}: {e}"))?;
        let image = image::RgbaImage::from_raw(
            canvas.width as u32,
            canvas.height as u32,
            canvas.pixels.clone(),
        )
        .ok_or("rendered canvas does not fit an RGBA image")?;
        image
            .save_with_format(out, image::ImageFormat::Png)
            .map_err(|e| format!("write {out}: {e}"))?;
        eprintln!(
            "sprite_probe: rendered {}x{} frame with atlas {atlas_file} to {out}",
            canvas.width, canvas.height
        );
    }
    let model = evaluator.model();
    if json {
        let rows: Vec<serde_json::Value> = evaluator
            .sprite_selections()
            .iter()
            .enumerate()
            .map(|(index, selection)| {
                let binding = &model.sprites[index];
                serde_json::json!({
                    "node": model.nodes[selection.node].name,
                    "atlas": selection.atlas,
                    "cell": selection.cell,
                    "column": selection.cell % binding.columns,
                    "row": selection.cell / binding.columns,
                    "columns": binding.columns,
                    "cells": binding.cells,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string(&rows).map_err(|e| format!("serialize: {e}"))?
        );
    } else {
        for (index, selection) in evaluator.sprite_selections().iter().enumerate() {
            let binding = &model.sprites[index];
            println!(
                "sprite node={} atlas={} cell={} column={} row={} columns={} cells={}",
                model.nodes[selection.node].name,
                selection.atlas,
                selection.cell,
                selection.cell % binding.columns,
                selection.cell / binding.columns,
                binding.columns,
                binding.cells,
            );
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("sprite_probe: {why}");
            ExitCode::from(2)
        }
    }
}
