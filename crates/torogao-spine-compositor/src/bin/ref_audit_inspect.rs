//! `ref_audit_inspect` — the human surface of the reference-target
//! registry, event miner and matched-pose audit.
//!
//! Subcommands:
//!
//! - `sheet <registry.json>` — render a registry as a human-readable
//!   sheet (the same data the code surface consumes).
//! - `digest <registry.json>` — print the registry's freeze digest
//!   and whether an embedded digest verifies.
//! - `audit <registry.json> <candidate.json> [out.json]` — run the
//!   audit and print one line per row plus the counts; writes the
//!   full report JSON when `out.json` is given.
//! - `mine <candidate.json> [out.json]` — mine the clip's event
//!   index and print one line per event; writes the full index JSON
//!   when `out.json` is given.
//!
//! File reads are bounded (see `FILE_BYTES_MAX`); a larger file is
//! refused rather than truncated. Exit codes: 0 ok, 1 audit ran but
//! not all rows pass (audit only), 2 usage or input error.

use std::process::ExitCode;
use torogao_spine_compositor::clip_events::{mine_events, ClipMeasure, MineParams};
use torogao_spine_compositor::ref_audit::{audit, AuditOptions};
use torogao_spine_compositor::ref_registry::Registry;

/// Largest input file the inspector will read, in bytes.
const FILE_BYTES_MAX: u64 = 64 * 1024 * 1024;

fn read_bounded(path: &str) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("stat {path}: {e}"))?;
    if meta.len() > FILE_BYTES_MAX {
        return Err(format!(
            "{path} is {} bytes, over the {FILE_BYTES_MAX}-byte read bound",
            meta.len()
        ));
    }
    std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))
}

fn write_out(path: &str, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("write {path}: {e}"))
}

fn load_registry(path: &str) -> Result<Registry, String> {
    let text = read_bounded(path)?;
    Registry::parse(&text).map_err(|e| e.to_string())
}

fn load_candidate(path: &str) -> Result<ClipMeasure, String> {
    let text = read_bounded(path)?;
    ClipMeasure::parse(&text).map_err(|e| e.to_string())
}

fn cmd_sheet(path: &str) -> Result<u8, String> {
    let registry = load_registry(path)?;
    print!("{}", registry.render_sheet());
    Ok(0)
}

fn cmd_digest(path: &str) -> Result<u8, String> {
    let registry = load_registry(path)?;
    let frozen = registry.freeze_digest();
    match &registry.digest {
        Some(embedded) => println!(
            "registry {} digest {frozen} (embedded verifies: {})",
            registry.registry_id,
            embedded == &frozen
        ),
        None => println!(
            "registry {} digest {frozen} (no embedded digest)",
            registry.registry_id
        ),
    }
    Ok(0)
}

fn cmd_audit(registry_path: &str, candidate_path: &str, out: Option<&str>) -> Result<u8, String> {
    let registry = load_registry(registry_path)?;
    let candidate = load_candidate(candidate_path)?;
    let report =
        audit(&registry, &candidate, &AuditOptions::default()).map_err(|e| e.to_string())?;
    for row in &report.results {
        let measured = row
            .measured
            .map(|v| format!("{v}"))
            .unwrap_or_else(|| "-".to_string());
        println!(
            "{:?} {} measured={} target={:?} {}",
            row.verdict,
            row.name,
            measured,
            row.target,
            if row.note.is_empty() {
                String::new()
            } else {
                format!("({})", row.note)
            }
        );
    }
    println!(
        "counts: pass={} fail={} missing={} skipped={} total={} digest={}",
        report.counts.pass,
        report.counts.fail,
        report.counts.missing,
        report.counts.skipped,
        report.counts.total,
        report.digest.as_deref().unwrap_or("-")
    );
    println!(
        "face_order candidate onsets: {:?}; registered onsets: {:?}",
        report.sidecars.face_order.candidate_onsets_ms,
        report.sidecars.face_order.registered_onsets_ms
    );
    if let Some(path) = out {
        write_out(path, &report.to_json())?;
    }
    Ok(if report.all_pass { 0 } else { 1 })
}

fn cmd_mine(candidate_path: &str, out: Option<&str>) -> Result<u8, String> {
    let candidate = load_candidate(candidate_path)?;
    let index = mine_events(&candidate, &MineParams::default()).map_err(|e| e.to_string())?;
    for event in &index.events {
        println!(
            "{:?} {} [{}, {}] {} — {}",
            event.kind, event.channel, event.start_ms, event.end_ms, event.magnitude, event.detail
        );
    }
    println!(
        "events: {} digest={}",
        index.events.len(),
        index.digest.as_deref().unwrap_or("-")
    );
    if let Some(path) = out {
        write_out(path, &index.to_json())?;
    }
    Ok(0)
}

fn usage() -> String {
    "usage: ref_audit_inspect <sheet|digest> <registry.json>\n       ref_audit_inspect audit <registry.json> <candidate.json> [out.json]\n       ref_audit_inspect mine <candidate.json> [out.json]".to_string()
}

fn run(args: &[String]) -> Result<u8, String> {
    match args.first().map(String::as_str) {
        Some("sheet") if args.len() == 2 => cmd_sheet(&args[1]),
        Some("digest") if args.len() == 2 => cmd_digest(&args[1]),
        Some("audit") if args.len() == 3 => cmd_audit(&args[1], &args[2], None),
        Some("audit") if args.len() == 4 => cmd_audit(&args[1], &args[2], Some(&args[3])),
        Some("mine") if args.len() == 2 => cmd_mine(&args[1], None),
        Some("mine") if args.len() == 3 => cmd_mine(&args[1], Some(&args[2])),
        _ => Err(usage()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}
