//! meshfit-texture — command line for the texture stage
//! ([`torogao_meshfit::texture`]): real UVs and a baked
//! texture for a position-only generated part, bound to the
//! part's locked design views.
//!
//! Usage: `meshfit-texture --in part.glb --out out.glb
//! --view front=front.png [--view back|left|right|top|bottom=…]
//! [--atlas 2048] [--gutter 8] [--view-power 2.0]
//! [--part NAME]`
//!
//! The `meshfit-texture/1` report is printed to stdout. Exit
//! code 0 on success, 1 when the stage refuses or a file
//! cannot be read or written, 2 on usage errors. The same
//! stage is available to code through
//! `torogao_meshfit::texture::run` — the two surfaces are one
//! implementation, per the estate's dual-usability doctrine.

use std::io::Read as _;
use std::process::ExitCode;

use torogao_meshfit::error::MeshfitError;
use torogao_meshfit::hash;
use torogao_meshfit::texture::{
    INTAKE_BYTES_MAX, TextureParams, ViewInput, ViewName, decode_view_png, run,
};

const USAGE: &str = "usage: meshfit-texture --in part.glb --out out.glb \
--view front=front.png [--view back|left|right|top|bottom=path.png] \
[--atlas 2048] [--gutter 8] [--view-power 2.0] [--part NAME]";

/// Per-view PNG byte cap: design views are page-size images;
/// anything larger is a wrong file, refused before decode.
const VIEW_BYTES_MAX: usize = 64 * 1024 * 1024;

fn main() -> ExitCode {
    match execute() {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(code) => code,
    }
}

fn execute() -> Result<String, ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut input_path: Option<String> = None;
    let mut output_path: Option<String> = None;
    let mut view_specs: Vec<String> = Vec::new();
    let mut params = TextureParams::default();
    let mut index = 0usize;
    let usage_error = |message: &str| -> ExitCode {
        eprintln!("meshfit-texture: {message}");
        eprintln!("{USAGE}");
        ExitCode::from(2)
    };
    while index < args.len() {
        let arg = &args[index];
        let take_value = |index: &mut usize| -> Result<String, ExitCode> {
            *index += 1;
            args.get(*index)
                .cloned()
                .ok_or_else(|| usage_error(&format!("{arg} needs a value")))
        };
        match arg.as_str() {
            "--in" => input_path = Some(take_value(&mut index)?),
            "--out" => output_path = Some(take_value(&mut index)?),
            "--view" => view_specs.push(take_value(&mut index)?),
            "--atlas" => {
                let value = take_value(&mut index)?;
                params.atlas = value
                    .parse()
                    .map_err(|_| usage_error(&format!("--atlas {value} is not a number")))?;
            }
            "--gutter" => {
                let value = take_value(&mut index)?;
                params.gutter = value
                    .parse()
                    .map_err(|_| usage_error(&format!("--gutter {value} is not a number")))?;
            }
            "--view-power" => {
                let value = take_value(&mut index)?;
                params.view_power = value
                    .parse()
                    .map_err(|_| usage_error(&format!("--view-power {value} is not a number")))?;
            }
            "--part" => params.part = take_value(&mut index)?,
            _ => return Err(usage_error(&format!("unknown argument {arg}"))),
        }
        index += 1;
    }
    let input_path = input_path.ok_or_else(|| usage_error("--in is required"))?;
    let output_path = output_path.ok_or_else(|| usage_error("--out is required"))?;
    if view_specs.is_empty() {
        return Err(usage_error("at least one --view is required"));
    }
    let fail = |error: &dyn std::fmt::Display| -> ExitCode {
        eprintln!("meshfit-texture: {error}");
        ExitCode::from(1)
    };
    let input = read_bounded(&input_path, INTAKE_BYTES_MAX).map_err(|err| fail(&err))?;
    let mut views: Vec<ViewInput> = Vec::new();
    for spec in &view_specs {
        let (name, path) = spec
            .split_once('=')
            .ok_or_else(|| usage_error(&format!("--view {spec} is not name=path")))?;
        let name = ViewName::parse(name)
            .ok_or_else(|| usage_error(&format!("--view {spec}: unknown view name")))?;
        if views.iter().any(|view: &ViewInput| view.name == name) {
            return Err(usage_error(&format!(
                "--view {} given twice",
                name.as_str()
            )));
        }
        let bytes = read_bounded(path, VIEW_BYTES_MAX).map_err(|err| fail(&err))?;
        let sha256 = hash::sha256_hex(&bytes);
        let (width, height, rgba) = decode_view_png(&bytes).map_err(|err| fail(&err))?;
        views.push(ViewInput {
            name,
            width,
            height,
            rgba,
            sha256,
        });
    }
    let (output, report) = run(&input, &views, &params).map_err(|err| fail(&err))?;
    std::fs::write(&output_path, &output).map_err(|err| {
        fail(&MeshfitError::Io {
            path: output_path.clone(),
            detail: err.to_string(),
        })
    })?;
    serde_json::to_string_pretty(&report).map_err(|err| fail(&err))
}

/// Read a whole file under a named byte budget: the read is
/// capped at budget + 1 byte, so an oversize file is reported
/// (TooLarge), never loaded whole.
fn read_bounded(path: &str, budget: usize) -> Result<Vec<u8>, MeshfitError> {
    let io_error = |detail: String| MeshfitError::Io {
        path: path.to_string(),
        detail,
    };
    let file = std::fs::File::open(path).map_err(|err| io_error(err.to_string()))?;
    let mut bytes = Vec::new();
    file.take(budget as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| io_error(err.to_string()))?;
    if bytes.len() > budget {
        return Err(MeshfitError::TooLarge {
            what: "input file",
            limit: budget,
            actual: bytes.len(),
        });
    }
    Ok(bytes)
}
