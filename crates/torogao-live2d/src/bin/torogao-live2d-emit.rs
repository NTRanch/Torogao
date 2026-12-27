//! torogao-live2d-emit: author or edit a Cubism model set
//! from the estate flat-rig spec.
//!
//! Usage:
//!   torogao-live2d-emit <spec.json> <output_dir>
//!       [--edits edits.json] [--write-spec edited-spec.json]
//!
//! The spec is parsed and validated; the optional edits (a
//! JSON array of named operations — see `Spec::apply_edits`)
//! are applied and the result re-validated; the model set is
//! then written into the (empty) output directory. With
//! `--write-spec`, the edited spec JSON is written out too,
//! so an edit round-trips through the authoring form.
//! Exit 0 on success; a refusal prints its name and exits 1.

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_live2d::Spec;
use torogao_live2d::write::write_model_set;

fn main() -> ExitCode {
    match run() {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("torogao-live2d-emit: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> torogao_live2d::Result<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut edits_path: Option<PathBuf> = None;
    let mut write_spec: Option<PathBuf> = None;
    let mut at = 0;
    while at < args.len() {
        match args[at].as_str() {
            "--edits" => {
                at += 1;
                edits_path = Some(PathBuf::from(args.get(at).ok_or_else(|| {
                    torogao_live2d::Live2dError::new("usage", "--edits needs a path")
                })?));
            }
            "--write-spec" => {
                at += 1;
                write_spec = Some(PathBuf::from(args.get(at).ok_or_else(|| {
                    torogao_live2d::Live2dError::new("usage", "--write-spec needs a path")
                })?));
            }
            other if !other.starts_with("--") => positional.push(PathBuf::from(other)),
            other => {
                return Err(torogao_live2d::Live2dError::new(
                    "usage",
                    format!("unknown argument '{other}'"),
                ));
            }
        }
        at += 1;
    }
    if positional.len() != 2 {
        return Err(torogao_live2d::Live2dError::new(
            "usage",
            "torogao-live2d-emit <spec.json> <output_dir> [--edits edits.json] [--write-spec path]",
        ));
    }
    let mut spec = Spec::from_json_str(&std::fs::read_to_string(&positional[0])?)?;
    spec.validate()?;
    if let Some(path) = &edits_path {
        let edits: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
        spec.apply_edits(&edits)?;
    }
    if let Some(path) = &write_spec {
        std::fs::write(
            path,
            format!("{}\n", serde_json::to_string_pretty(&spec.to_json())?),
        )?;
    }
    let written = write_model_set(&spec, &positional[1])?;
    let files: Vec<serde_json::Value> = written
        .iter()
        .map(|(name, bytes)| serde_json::json!({"file": name, "bytes": bytes}))
        .collect();
    Ok(serde_json::to_string_pretty(&serde_json::json!({
        "model": spec.name,
        "output_dir": positional[1].display().to_string(),
        "files": files,
    }))?)
}
