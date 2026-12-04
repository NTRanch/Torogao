//! `actor-inspect` — the hand face of the actor-machine inspection
//! surface (see `actor_machine::inspect`). It answers the same
//! queries, with the same canonical documents, as the library API
//! and the `actor-mcp` server.
//!
//!   actor-inspect <input> snapshot|current|history|pending|strategy|trace
//!   actor-inspect <input> evaluate|dry-run <request.json>
//!   actor-inspect <input> strategy --probe <probe.json>
//!
//! `<input>` is a snapshot file (`actor-snapshot/1` JSON) or a trace
//! file (a `trace_dump` output). Over a trace file only the `trace`
//! and `current` queries are answerable — a trace carries no queue
//! or history bookkeeping — and the rest are refused by name.
//!
//! Exit codes: 0 = document printed; 2 = typed refusal (stderr);
//! 1 = usage / IO error.

use std::process::ExitCode;

use actor_machine::inspect::{probe_from_json, request_from_json, Snapshot};
use actor_machine::{
    builtin_registry, current_doc, dry_run_doc, evaluate_doc, history_doc, pending_doc, render,
    snapshot_doc, strategy_doc, trace_current_doc, trace_doc, trace_file_doc,
};

fn refusal(message: &str) -> ExitCode {
    eprintln!("actor-inspect: {message}");
    ExitCode::from(2)
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: actor-inspect <input> \
         <snapshot|current|history|pending|strategy|trace> [--probe <file>]\n       \
         actor-inspect <input> <evaluate|dry-run> <request.json>"
    );
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let (Some(input_path), Some(query)) = (argv.first(), argv.get(1)) else {
        return usage();
    };
    let Ok(text) = std::fs::read_to_string(input_path) else {
        eprintln!("actor-inspect: cannot read input file '{input_path}'");
        return ExitCode::FAILURE;
    };

    if !text.trim_start().starts_with('{') {
        return trace_mode(&text, query);
    }

    // Snapshot mode.
    let snapshot = match Snapshot::from_json(&text) {
        Ok(s) => s,
        Err(e) => return refusal(&e.to_string()),
    };
    let registry = match builtin_registry() {
        Ok(r) => r,
        Err(e) => return refusal(&e.to_string()),
    };
    let machine = match snapshot.to_machine(registry) {
        Ok(m) => m,
        Err(e) => return refusal(&e.to_string()),
    };

    match query.as_str() {
        "snapshot" => println!("{}", render(&snapshot_doc(&machine))),
        "current" => println!("{}", render(&current_doc(&machine))),
        "history" => println!("{}", render(&history_doc(&machine))),
        "pending" => println!("{}", render(&pending_doc(&machine))),
        "trace" => println!("{}", render(&trace_doc(&machine))),
        "strategy" => {
            let probe = match probe_arg(&argv) {
                Ok(p) => p,
                Err(code) => return code,
            };
            match strategy_doc(&snapshot, &machine, probe.as_ref()) {
                Ok(doc) => println!("{}", render(&doc)),
                Err(e) => return refusal(&e.to_string()),
            }
        }
        "evaluate" | "dry-run" => {
            let Some(request_path) = argv.get(2) else {
                return usage();
            };
            let Ok(request_text) = std::fs::read_to_string(request_path) else {
                eprintln!("actor-inspect: cannot read request file '{request_path}'");
                return ExitCode::FAILURE;
            };
            let request = match request_from_json(&request_text) {
                Ok(r) => r,
                Err(e) => return refusal(&e.to_string()),
            };
            let doc = if query == "evaluate" {
                evaluate_doc(&machine, &request)
            } else {
                match dry_run_doc(&machine, &request) {
                    Ok(d) => d,
                    Err(e) => return refusal(&e.to_string()),
                }
            };
            println!("{}", render(&doc));
        }
        other => {
            eprintln!("actor-inspect: unknown query '{other}'");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn probe_arg(argv: &[String]) -> Result<Option<actor_machine::ProbeHit>, ExitCode> {
    let Some(pos) = argv.iter().position(|a| a == "--probe") else {
        return Ok(None);
    };
    let Some(path) = argv.get(pos + 1) else {
        return Err(usage());
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        eprintln!("actor-inspect: cannot read probe file '{path}'");
        return Err(ExitCode::FAILURE);
    };
    match probe_from_json(&text) {
        Ok(p) => Ok(Some(p)),
        Err(e) => Err(refusal(&e.to_string())),
    }
}

/// Trace-file mode: `trace_dump` output. Only the queries a trace
/// can honestly answer are served; the rest are refused by name.
fn trace_mode(text: &str, query: &str) -> ExitCode {
    let mut lines: Vec<String> = Vec::new();
    let mut recorded_hash: Option<u64> = None;
    for line in text.lines() {
        if let Some(hex) = line.strip_prefix("trace-hash ") {
            recorded_hash = u64::from_str_radix(hex.trim(), 16).ok();
        } else if !line.is_empty() {
            lines.push(line.to_owned());
        }
    }
    match query {
        "trace" => {
            println!("{}", render(&trace_file_doc(&lines, recorded_hash)));
            ExitCode::SUCCESS
        }
        "current" => {
            println!("{}", render(&trace_current_doc(&lines)));
            ExitCode::SUCCESS
        }
        other => refusal(&format!(
            "query '{other}' requires a snapshot input (a trace file carries \
             no queue or history bookkeeping)"
        )),
    }
}
