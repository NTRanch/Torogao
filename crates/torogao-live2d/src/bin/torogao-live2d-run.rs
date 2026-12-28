//! torogao-live2d-run: load a Cubism model set, evaluate it
//! at default parameters and at `--param Id=value`
//! overrides, render both frames, and write a JSON report
//! (counts, bindings applied/unapplied with reasons,
//! non-blank pixels, frame hashes, max vertex displacement
//! between the two evaluations).
//!
//! Usage:
//!   torogao-live2d-run <model_dir> [--param Id=value]...
//!       [--keys-from spec.json] [--size N]
//!       [--out-prefix PATH]
//!
//! Writes `<prefix>-default.png`, `<prefix>-posed.png`, and
//! `<prefix>-report.json` (default prefix: `live2d-run` in
//! the current directory). Exit 0 on success; a load or
//! render failure prints the named refusal and exits 1.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use torogao_live2d::eval::evaluate;
use torogao_live2d::render::{Texture, render};
use torogao_live2d::{Model, Spec};

fn main() -> ExitCode {
    match run() {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("torogao-live2d-run: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> torogao_live2d::Result<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut model_dir: Option<PathBuf> = None;
    let mut overrides = BTreeMap::new();
    let mut keys_from: Option<PathBuf> = None;
    let mut size = 512_usize;
    let mut prefix = PathBuf::from("live2d-run");
    let mut at = 0;
    while at < args.len() {
        match args[at].as_str() {
            "--param" => {
                at += 1;
                let pair = args.get(at).ok_or_else(|| {
                    torogao_live2d::Live2dError::new("usage", "--param needs Id=value")
                })?;
                let (id, value) = pair.split_once('=').ok_or_else(|| {
                    torogao_live2d::Live2dError::new(
                        "usage",
                        format!("--param '{pair}' is not Id=value"),
                    )
                })?;
                let value: f32 = value.parse().map_err(|_| {
                    torogao_live2d::Live2dError::new(
                        "usage",
                        format!("--param '{pair}' value is not a number"),
                    )
                })?;
                overrides.insert(id.to_string(), value);
            }
            "--keys-from" => {
                at += 1;
                keys_from = Some(PathBuf::from(args.get(at).ok_or_else(|| {
                    torogao_live2d::Live2dError::new("usage", "--keys-from needs a spec path")
                })?));
            }
            "--size" => {
                at += 1;
                size = args
                    .get(at)
                    .and_then(|value| value.parse().ok())
                    .filter(|value| *value > 0)
                    .ok_or_else(|| {
                        torogao_live2d::Live2dError::new("usage", "--size needs a positive integer")
                    })?;
            }
            "--out-prefix" => {
                at += 1;
                prefix = PathBuf::from(args.get(at).ok_or_else(|| {
                    torogao_live2d::Live2dError::new("usage", "--out-prefix needs a path")
                })?);
            }
            other if model_dir.is_none() && !other.starts_with("--") => {
                model_dir = Some(PathBuf::from(other));
            }
            other => {
                return Err(torogao_live2d::Live2dError::new(
                    "usage",
                    format!("unknown argument '{other}'"),
                ));
            }
        }
        at += 1;
    }
    let model_dir = model_dir.ok_or_else(|| {
        torogao_live2d::Live2dError::new("usage", "a model directory is required")
    })?;

    let mut model = Model::load_dir(&model_dir)?;
    let mut spec_supplied = 0_usize;
    if let Some(spec_path) = &keys_from {
        let spec = Spec::from_json_str(&std::fs::read_to_string(spec_path)?)?;
        spec_supplied = model.supply_keys_from_spec(&spec);
    }
    let textures: Vec<Texture> = model
        .textures
        .iter()
        .map(|relative| Texture::load(&model_dir.join(relative)))
        .collect::<torogao_live2d::Result<Vec<_>>>()?;

    let defaults = evaluate(&model.moc3, &BTreeMap::new());
    let posed = evaluate(&model.moc3, &overrides);
    let default_frame = render(&model.moc3, &defaults, &textures, size, size)?;
    let posed_frame = render(&model.moc3, &posed, &textures, size, size)?;
    // Twin-run determinism: the same evaluation rendered
    // again must be byte-identical.
    let twin_frame = render(&model.moc3, &defaults, &textures, size, size)?;

    let default_png = sibling(&prefix, "-default.png");
    let posed_png = sibling(&prefix, "-posed.png");
    let report_path = sibling(&prefix, "-report.json");
    default_frame.save_png(&default_png)?;
    posed_frame.save_png(&posed_png)?;

    let unapplied: serde_json::Map<String, serde_json::Value> = defaults
        .unapplied_bindings
        .iter()
        .map(|(reason, count)| (reason.to_string(), serde_json::json!(count)))
        .collect();
    let deformer_unapplied: serde_json::Map<String, serde_json::Value> = defaults
        .deformer_unapplied
        .iter()
        .map(|(reason, count)| (reason.to_string(), serde_json::json!(count)))
        .collect();
    let report = serde_json::json!({
        "model_dir": model_dir.display().to_string(),
        "counts": {
            "parts": model.moc3.parts.len(),
            "parameters": model.moc3.parameters.len(),
            "drawables": model.moc3.drawables.len(),
            "deformers": model.moc3.deformers.len(),
            "bindings": model.moc3.bindings.len(),
            "draw_order_groups": model.moc3.draw_order_groups.len(),
            "textures": model.textures.len(),
            "motions": model.motions.len(),
            "expressions": model.expressions.len(),
            "physics": model.physics.is_some(),
        },
        "bindings": {
            "applied": defaults.applied_bindings,
            "unapplied": unapplied,
            "spec_supplied_keys": spec_supplied,
        },
        "evaluation": {
            "deformer_parented_drawables": defaults.deformer_parented_drawables,
            "deformers_applied": defaults.deformers_applied,
            "deformer_unapplied": deformer_unapplied,
            "masked_drawables": defaults.masked_drawables,
            "max_displacement_default_vs_posed": defaults.max_displacement(&posed),
        },
        "frames": {
            "size": size,
            "default": {
                "non_blank": default_frame.non_blank(),
                "hash": default_frame.frame_hash(),
                "file": default_png.display().to_string(),
            },
            "posed": {
                "non_blank": posed_frame.non_blank(),
                "hash": posed_frame.frame_hash(),
                "file": posed_png.display().to_string(),
            },
            "twin_identical": twin_frame.pixels == default_frame.pixels,
        },
    });
    let text = serde_json::to_string_pretty(&report)?;
    std::fs::write(&report_path, format!("{text}\n"))?;
    Ok(text)
}

fn sibling(prefix: &Path, suffix: &str) -> PathBuf {
    let mut name = prefix.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}
