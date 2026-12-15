//! part-assembly — the C7 separable-part assembly builder's
//! command surface.
//!
//! - `assemble --spec S.json --out A.json --gates G.json` —
//!   assemble, write the `part-assembly/1` document and the
//!   `part-assembly-gates/1` report. Exit 0 when every gate
//!   passes, 1 when any gate fails (both documents are still
//!   written — a failed assembly is evidence, not silence),
//!   2 when the spec is refused by name.
//! - `verify --spec S.json` — gates only: the report goes to
//!   stdout, no documents are written. Same exit law.
//! - `show --assembly A.json` — a human-readable read of an
//!   assembly document: the stack in draw order with its
//!   bindings. The hand surface's read side.
//! - `cut --spec S.json --source IMG.png --out DIR` — cut a
//!   raster source into parts under a `part-cut-spec/1`
//!   document: one full-canvas PNG per part (the delivered
//!   layer) plus the `part-cut-report/1` document. Same exit
//!   law as `assemble`.
//! - `check --source PARENT.png --layers A.png,B.png` — the
//!   recomposition gate over layers from any source: the
//!   metrics and verdict go to stdout. Layers are named
//!   back-to-front.
//! - `retain --parent P.png --layers A.png,B.png --out DIR
//!   [--inside I.png]` — majority-contributor colour
//!   restoration: writes the corrected layers to DIR under
//!   their input names and reports the corrected count.
//!
//! By hand, the workflow is the same commands over
//! hand-authored spec JSON — see the crate README. There is
//! no other state: the documents are the record.

use std::collections::HashMap;
use std::process::ExitCode;

use torogao_part_assembly::assemble::assemble_bytes;
use torogao_part_assembly::common::sort_keys;
use torogao_part_assembly::complete::retain;
use torogao_part_assembly::cutspec::{cut, parse_spec};
use torogao_part_assembly::raster::Raster;
use torogao_part_assembly::recompose::recompose_metrics;

/// Largest spec document the cut surface will read.
const MAX_SPEC_BYTES: usize = 4_194_304;

type CliResult<T> = Result<T, String>;

fn io_read(path: &str) -> CliResult<Vec<u8>> {
    std::fs::read(path).map_err(|err| format!("read {path}: {err}"))
}

fn io_write(path: &str, bytes: &[u8]) -> CliResult<()> {
    std::fs::write(path, bytes).map_err(|err| format!("write {path}: {err}"))
}

fn parse_flags(args: &[String]) -> HashMap<String, String> {
    let mut flags = HashMap::new();
    let mut index = 0;
    while index < args.len() {
        if args[index].starts_with("--") {
            match args.get(index + 1) {
                Some(value) if !value.starts_with("--") => {
                    flags.insert(args[index].clone(), value.clone());
                    index += 2;
                }
                _ => {
                    flags.insert(args[index].clone(), String::new());
                    index += 1;
                }
            }
        } else {
            index += 1;
        }
    }
    flags
}

fn flag<'a>(flags: &'a HashMap<String, String>, name: &str) -> CliResult<&'a str> {
    flags
        .get(&format!("--{name}"))
        .map(String::as_str)
        .ok_or_else(|| format!("missing --{name}"))
}

/// Serialise a document for the file surface: sorted keys,
/// pretty-printed — deterministic bytes, human-readable.
fn pretty(document: &serde_json::Value) -> CliResult<String> {
    serde_json::to_string_pretty(&sort_keys(document)).map_err(|err| err.to_string())
}

fn cmd_assemble(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let spec_path = flag(&flags, "spec")?;
    let out = flag(&flags, "out")?;
    let gates_out = flag(&flags, "gates")?;
    let bytes = io_read(spec_path)?;
    let assembled = match assemble_bytes(&bytes) {
        Ok(assembled) => assembled,
        Err(err) => {
            eprintln!("part-assembly: REFUSED {err}");
            return Ok(2);
        }
    };
    let assembly_hash = assembled
        .document
        .get("hash_binding")
        .and_then(|b| b.get("spec_hash"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    io_write(out, pretty(&assembled.document)?.as_bytes())?;
    io_write(
        gates_out,
        pretty(&assembled.gates.to_document(&assembly_hash))?.as_bytes(),
    )?;
    println!(
        "{}",
        serde_json::json!({
            "subject": assembled.gates.subject,
            "medium": assembled.gates.medium,
            "verdict": if assembled.gates.passed() { "pass" } else { "fail" },
            "gate_rows": assembled.gates.rows.len(),
            "failed_rows": assembled.gates.failures().len(),
            "source_hash": assembled.source_hash,
            "input_hash_verified": assembled.input_hash_verified,
            "assembly_hash": assembly_hash,
            "out": out,
            "gates": gates_out,
        })
    );
    Ok(if assembled.gates.passed() { 0 } else { 1 })
}

fn cmd_verify(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let spec_path = flag(&flags, "spec")?;
    let bytes = io_read(spec_path)?;
    let assembled = match assemble_bytes(&bytes) {
        Ok(assembled) => assembled,
        Err(err) => {
            eprintln!("part-assembly: REFUSED {err}");
            return Ok(2);
        }
    };
    let assembly_hash = assembled
        .document
        .get("hash_binding")
        .and_then(|b| b.get("spec_hash"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    println!("{}", pretty(&assembled.gates.to_document(&assembly_hash))?);
    Ok(if assembled.gates.passed() { 0 } else { 1 })
}

fn cmd_show(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let path = flag(&flags, "assembly")?;
    let bytes = io_read(path)?;
    let document: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|err| format!("assembly JSON: {err}"))?;
    if document.get("format").and_then(serde_json::Value::as_str) != Some("part-assembly/1") {
        eprintln!("part-assembly: {path} is not a part-assembly/1 document");
        return Ok(2);
    }
    let medium = document
        .get("medium")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("?");
    let subject = document
        .get("subject")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("?");
    println!("{subject} ({medium}) — assembled stack, draw order ascending:");
    if let Some(stack) = document.get("stack").and_then(serde_json::Value::as_array) {
        for row in stack {
            let id = row
                .get("part_id")
                .or_else(|| row.get("drawable_id"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("?");
            let order = row
                .get("draw_order")
                .or_else(|| row.get("render_order_position"))
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let binding = row
                .get("owning_anchor")
                .or_else(|| row.get("parent_part_id"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            println!("  [{order:>4}] {id}  {binding}");
        }
    }
    if let Some(skinning) = document.get("skinning") {
        let parts = skinning
            .get("parts")
            .and_then(serde_json::Value::as_array)
            .map(Vec::len)
            .unwrap_or(0);
        println!(
            "skinning: {} (stratum {}, {} parts, {} vertices)",
            skinning
                .get("extension")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("?"),
            skinning
                .get("stratum")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("?"),
            parts,
            skinning
                .get("total_vertices")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0)
        );
    }
    if let Some(composite) = document.get("composite") {
        println!(
            "composite sha256: {}",
            composite
                .get("sha256")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("?")
        );
    }
    Ok(0)
}

fn load_raster(path: &str) -> CliResult<Raster> {
    let bytes = io_read(path)?;
    Raster::from_png_bytes(&bytes).map_err(|err| format!("{path}: {err}"))
}

fn layer_paths(flags: &HashMap<String, String>) -> CliResult<Vec<String>> {
    let listed = flag(flags, "layers")?;
    let paths: Vec<String> = listed
        .split(',')
        .map(|path| path.trim().to_string())
        .filter(|path| !path.is_empty())
        .collect();
    if paths.is_empty() {
        return Err("--layers names no files".to_string());
    }
    Ok(paths)
}

fn cmd_cut(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let spec_path = flag(&flags, "spec")?;
    let source_path = flag(&flags, "source")?;
    let out_dir = flag(&flags, "out")?;
    let spec_bytes = io_read(spec_path)?;
    if spec_bytes.len() > MAX_SPEC_BYTES {
        eprintln!(
            "part-assembly: REFUSED INPUT_TOO_LARGE: spec is {} bytes, bound is {MAX_SPEC_BYTES}",
            spec_bytes.len()
        );
        return Ok(2);
    }
    let document: serde_json::Value =
        serde_json::from_slice(&spec_bytes).map_err(|err| format!("spec JSON: {err}"))?;
    let spec = match parse_spec(&document) {
        Ok(spec) => spec,
        Err(err) => {
            eprintln!("part-assembly: REFUSED {err}");
            return Ok(2);
        }
    };
    let source = load_raster(source_path)?;
    let outcome = match cut(&spec, &source) {
        Ok(outcome) => outcome,
        Err(err) => {
            eprintln!("part-assembly: REFUSED {err}");
            return Ok(2);
        }
    };
    std::fs::create_dir_all(out_dir).map_err(|err| format!("create {out_dir}: {err}"))?;
    for part in &outcome.parts {
        let path = format!("{out_dir}/{}.png", part.name);
        io_write(
            &path,
            &part
                .delivered
                .to_png_bytes()
                .map_err(|err| err.to_string())?,
        )?;
    }
    let report = outcome.to_document(&spec, &document);
    let report_path = format!("{out_dir}/report.json");
    io_write(&report_path, pretty(&report)?.as_bytes())?;
    println!(
        "{}",
        serde_json::json!({
            "subject": spec.subject,
            "verdict": if outcome.gates.passed() { "pass" } else { "fail" },
            "parts": outcome.parts.len(),
            "failed_rows": outcome.gates.failures().len(),
            "source_sha256": outcome.source_sha256,
            "spec_hash_verified": spec.spec_hash_verified,
            "report": report_path,
            "out": out_dir,
        })
    );
    Ok(if outcome.gates.passed() { 0 } else { 1 })
}

fn cmd_check(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let source_path = flag(&flags, "source")?;
    let reference = load_raster(source_path)?;
    let paths = layer_paths(&flags)?;
    let mut layers: Vec<Raster> = Vec::new();
    for path in &paths {
        layers.push(load_raster(path)?);
    }
    let refs: Vec<&Raster> = layers.iter().collect();
    let metrics = recompose_metrics(&reference, &refs).map_err(|err| err.to_string())?;
    let iou_min = flag(&flags, "iou-min").unwrap_or("1.0");
    let mean_max = flag(&flags, "mean-error-max").unwrap_or("0.0");
    let high_max = flag(&flags, "high-error-max").unwrap_or("0");
    let iou_min: f64 = iou_min.parse().map_err(|_| "bad --iou-min".to_string())?;
    let mean_max: f64 = mean_max
        .parse()
        .map_err(|_| "bad --mean-error-max".to_string())?;
    let high_max: u64 = high_max
        .parse()
        .map_err(|_| "bad --high-error-max".to_string())?;
    let passed = metrics.silhouette_iou >= iou_min
        && metrics.mean_premultiplied_error <= mean_max
        && metrics.high_error_pixels <= high_max;
    println!(
        "{}",
        pretty(&serde_json::json!({
            "format": "part-cut-check/1",
            "source": source_path,
            "layers": paths,
            "metrics": {
                "silhouette_iou": metrics.silhouette_iou,
                "mean_premultiplied_error": metrics.mean_premultiplied_error,
                "high_error_pixels": metrics.high_error_pixels,
                "compared_pixels": metrics.compared_pixels,
            },
            "thresholds": {
                "partition_iou_min": iou_min,
                "partition_mean_error_max": mean_max,
                "partition_high_error_max": high_max,
            },
            "verdict": if passed { "pass" } else { "fail" },
        }))?
    );
    Ok(if passed { 0 } else { 1 })
}

fn cmd_retain(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let parent_path = flag(&flags, "parent")?;
    let out_dir = flag(&flags, "out")?;
    let parent = load_raster(parent_path)?;
    let inside = match flags.get("--inside") {
        Some(path) => Some(load_raster(path)?),
        None => None,
    };
    let paths = layer_paths(&flags)?;
    let mut layers: Vec<Raster> = Vec::new();
    for path in &paths {
        layers.push(load_raster(path)?);
    }
    let mut refs: Vec<&mut Raster> = layers.iter_mut().collect();
    let corrected = retain(&parent, &mut refs, inside.as_ref()).map_err(|err| err.to_string())?;
    std::fs::create_dir_all(out_dir).map_err(|err| format!("create {out_dir}: {err}"))?;
    let mut written: Vec<String> = Vec::new();
    for (path, layer) in paths.iter().zip(layers.iter()) {
        let name = path.rsplit('/').next().unwrap_or(path.as_str());
        let out_path = format!("{out_dir}/{name}");
        io_write(
            &out_path,
            &layer.to_png_bytes().map_err(|err| err.to_string())?,
        )?;
        written.push(out_path);
    }
    println!(
        "{}",
        serde_json::json!({
            "parent": parent_path,
            "corrected_px": corrected,
            "written": written,
        })
    );
    Ok(0)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        eprintln!("usage: part-assembly <assemble|verify|show|cut|check|retain> ...");
        return ExitCode::from(1);
    };
    let rest = &args[1..];
    let result: CliResult<u8> = match command.as_str() {
        "assemble" => cmd_assemble(rest),
        "verify" => cmd_verify(rest),
        "show" => cmd_show(rest),
        "cut" => cmd_cut(rest),
        "check" => cmd_check(rest),
        "retain" => cmd_retain(rest),
        other => Err(format!("unknown subcommand {other}")),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("part-assembly: {message}");
            ExitCode::from(1)
        }
    }
}
