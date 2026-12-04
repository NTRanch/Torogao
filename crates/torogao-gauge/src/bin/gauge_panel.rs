//! gauge-panel: build a character's panel document from
//! the character's own GLB — the panel-generation act.
//!
//! The census is mechanical: every morph target whose
//! name starts with `Fac_` on any mesh becomes a channel,
//! in first-seen order (body mesh first in a well-formed
//! export), with the contract's `[0, 1]` range and neutral
//! 0. The panel is data the gauge ships; nothing about a
//! character is hardcoded in the gauge itself.
//!
//! Usage: gauge-panel --glb <path> --character <name>
//!        --out <panel.json>

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::process::ExitCode;

use expression_gauge_core::{ChannelClass, ChannelDef, Panel};
use torogao_render3d::compare::sha256_hex;
use torogao_render3d::model::load_model;

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(glb), Some(character), Some(out)) = (
        arg(&args, "--glb"),
        arg(&args, "--character"),
        arg(&args, "--out"),
    ) else {
        eprintln!("usage: gauge-panel --glb <path> --character <name> --out <panel.json>");
        return ExitCode::from(2);
    };
    let bytes = match std::fs::read(&glb) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("gauge-panel: read {glb}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let sha = sha256_hex(&bytes);
    let model = match load_model(&bytes) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("gauge-panel: load {glb}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut channels: Vec<ChannelDef> = Vec::new();
    let mut carriage: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for mesh in &model.meshes {
        for name in &mesh.target_names {
            if name.starts_with("Fac_") {
                carriage
                    .entry(name.clone())
                    .or_default()
                    .push(mesh.name.clone());
                if !channels.iter().any(|c: &ChannelDef| &c.name == name) {
                    channels.push(ChannelDef {
                        name: name.clone(),
                        class: ChannelClass::Morph,
                        min: 0.0,
                        max: 1.0,
                        neutral: 0.0,
                        default_smoothing: 0.0,
                    });
                }
            }
        }
    }
    let panel = Panel {
        character: character.clone(),
        source: format!("{glb} sha256 {sha}"),
        channels,
    };
    if let Err(e) = panel.validate() {
        eprintln!("gauge-panel: generated panel refuses validation: {e}");
        return ExitCode::FAILURE;
    }
    let json = match panel.to_json() {
        Ok(j) => j,
        Err(e) => {
            eprintln!("gauge-panel: serialize: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = std::fs::write(&out, &json) {
        eprintln!("gauge-panel: write {out}: {e}");
        return ExitCode::FAILURE;
    }
    println!("character: {character}");
    println!("glb: {glb} sha256 {sha}");
    println!("channels: {}", panel.channels.len());
    for (name, meshes) in &carriage {
        println!("  {name} on {}", meshes.join(", "));
    }
    let heads: Vec<&str> = model
        .nodes
        .iter()
        .filter(|n| {
            n.name.to_lowercase().contains("head") || n.name.to_lowercase().contains("neck")
        })
        .map(|n| n.name.as_str())
        .collect();
    println!("head/neck nodes: {}", heads.join(", "));
    println!("panel written: {out} ({} bytes)", json.len());
    ExitCode::SUCCESS
}
