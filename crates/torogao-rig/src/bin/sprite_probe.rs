//! sprite_probe — the hand surface for torogao's sprite runtime
//! consumer (consumer-coverage census class 5, 2026-12-08).
//!
//! Usage: `sprite_probe <model.inx> [--json] [Param=value[,y] ...]`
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
use torogao_rig::{Evaluator, load_inp};

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut json = false;
    let mut path: Option<String> = None;
    let mut assignments: Vec<(String, Vec2)> = Vec::new();
    for arg in &args {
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
