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
//!
//! By hand, the workflow is the same commands over
//! hand-authored spec JSON — see the crate README. There is
//! no other state: the documents are the record.

use std::collections::HashMap;
use std::process::ExitCode;

use torogao_part_assembly::assemble::assemble_bytes;
use torogao_part_assembly::common::sort_keys;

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

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        eprintln!("usage: part-assembly <assemble|verify|show> ...");
        return ExitCode::from(1);
    };
    let rest = &args[1..];
    let result: CliResult<u8> = match command.as_str() {
        "assemble" => cmd_assemble(rest),
        "verify" => cmd_verify(rest),
        "show" => cmd_show(rest),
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
