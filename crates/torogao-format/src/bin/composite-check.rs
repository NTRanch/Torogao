//! `composite-check` — the probe/CLI surface for
//! `torogao-composite/1` documents (consumer-coverage
//! programme, follow-on 3).
//!
//! Usage:
//!   composite-check <file>...
//!       Validate each file; print one line per file and exit
//!       non-zero if any file refuses.
//!   composite-check --freeze <file>
//!       Freeze one working document and print the frozen
//!       document's canonical text to stdout.
//!   composite-check --canonical <file>
//!       Print the document's canonical form — the exact bytes
//!       the freeze hash covers.
//!   composite-check --sheet <file>
//!       Print the human-legible graph sheet.
//!   composite-check --eval --size <W>x<H>
//!       --input <name>=<r>,<g>,<b>,<a> [--input ...] <file>
//!       Evaluate the graph over solid-colour input layers of
//!       the given size and print the output frame's hash and
//!       every pixel in canonical float form, so twin runs
//!       compare byte for byte.
//!   composite-check --help | -h
//!       Print the usage line to stdout and exit 0.

use std::collections::BTreeMap;
use std::process::ExitCode;

use torogao_format::composite::{
    Frame, canonical_bytes, evaluate, freeze_graph, graph_sheet, parse_graph, validate_graph,
};
use torogao_format::jsonfmt::fmt_f64;

const USAGE: &str = "usage: composite-check [--freeze | --canonical | --sheet | --eval --size <W>x<H> --input <name>=<r>,<g>,<b>,<a> ...] <file>...";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.len() == 2 && args[0] == "--freeze" {
        return freeze(&args[1]);
    }
    if args.len() == 2 && args[0] == "--canonical" {
        return canonical(&args[1]);
    }
    if args.len() == 2 && args[0] == "--sheet" {
        return sheet(&args[1]);
    }
    if !args.is_empty() && args[0] == "--eval" {
        return eval(&args[1..]);
    }
    if args.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for path in &args {
        match std::fs::read(path) {
            Ok(bytes) => match validate_graph(&bytes) {
                Ok(report) => {
                    let hash = report.freeze_sha256.as_deref().unwrap_or("-");
                    println!(
                        "OK {path} name={} nodes={} edges={} output={} freeze={hash}",
                        report.name,
                        report.nodes.len(),
                        report.edges,
                        report.output
                    );
                }
                Err(error) => {
                    println!("ERR {path} {error}");
                    failed = true;
                }
            },
            Err(error) => {
                println!("ERR {path} TRG-CG-READ: {error}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn read_doc(path: &str) -> Result<serde_json::Value, ExitCode> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TRG-CG-READ: {error}");
            return Err(ExitCode::FAILURE);
        }
    };
    serde_json::from_slice(&bytes).map_err(|error| {
        eprintln!("ERR {path} TRG-CG-NOT-JSON: {error}");
        ExitCode::FAILURE
    })
}

fn read_graph(path: &str) -> Result<torogao_format::composite::Graph, ExitCode> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TRG-CG-READ: {error}");
            return Err(ExitCode::FAILURE);
        }
    };
    parse_graph(&bytes).map_err(|error| {
        println!("ERR {path} {error}");
        ExitCode::FAILURE
    })
}

fn freeze(path: &str) -> ExitCode {
    let doc = match read_doc(path) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    match freeze_graph(&doc) {
        Ok(frozen) => {
            println!("{}", canonical_bytes(&frozen));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ERR {path} {error}");
            ExitCode::FAILURE
        }
    }
}

fn canonical(path: &str) -> ExitCode {
    let doc = match read_doc(path) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    println!("{}", canonical_bytes(&doc));
    ExitCode::SUCCESS
}

fn sheet(path: &str) -> ExitCode {
    match read_graph(path) {
        Ok(graph) => {
            print!("{}", graph_sheet(&graph));
            ExitCode::SUCCESS
        }
        Err(code) => code,
    }
}

fn eval(args: &[String]) -> ExitCode {
    let mut size: Option<(u32, u32)> = None;
    let mut inputs: BTreeMap<String, Frame> = BTreeMap::new();
    let mut path: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--size" => {
                let Some(spec) = args.get(i + 1) else {
                    eprintln!("ERR --size needs a <W>x<H> value");
                    return ExitCode::from(2);
                };
                let Some((w, h)) = spec
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
                else {
                    eprintln!("ERR TRG-CG-PARAM: size {spec:?} is not <W>x<H>");
                    return ExitCode::from(2);
                };
                size = Some((w, h));
                i += 2;
            }
            "--input" => {
                let Some(spec) = args.get(i + 1) else {
                    eprintln!("ERR --input needs a <name>=<r>,<g>,<b>,<a> value");
                    return ExitCode::from(2);
                };
                let Some((name, channels)) = spec.split_once('=') else {
                    eprintln!("ERR TRG-CG-PARAM: input {spec:?} is not <name>=<r>,<g>,<b>,<a>");
                    return ExitCode::from(2);
                };
                let values: Vec<f64> = channels
                    .split(',')
                    .filter_map(|v| v.parse::<f64>().ok())
                    .collect();
                if values.len() != 4 {
                    eprintln!("ERR TRG-CG-PARAM: input {spec:?} does not carry four channels");
                    return ExitCode::from(2);
                }
                let Some((w, h)) = size else {
                    eprintln!("ERR --size must come before --input");
                    return ExitCode::from(2);
                };
                match Frame::filled(w, h, [values[0], values[1], values[2], values[3]]) {
                    Ok(frame) => {
                        inputs.insert(name.to_string(), frame);
                    }
                    Err(error) => {
                        eprintln!("ERR {error}");
                        return ExitCode::FAILURE;
                    }
                }
                i += 2;
            }
            other => {
                path = Some(other);
                i += 1;
            }
        }
    }
    let (Some(path), Some(_)) = (path, size) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let graph = match read_graph(path) {
        Ok(graph) => graph,
        Err(code) => return code,
    };
    match evaluate(&graph, &inputs) {
        Ok(frame) => {
            println!("HASH {}", frame.hash());
            for (index, px) in frame.pixels().iter().enumerate() {
                let channels: Vec<String> = px.iter().map(|v| fmt_f64(*v)).collect();
                println!("PX {index} [{}]", channels.join(","));
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("ERR {path} {error}");
            ExitCode::FAILURE
        }
    }
}
