//! torogao-graph — the command-line face of the native
//! graph executor and model registry.
//!
//! Usage:
//!   torogao-graph run --graph <graph.json> --models <dir>
//!       --output <dir> [--device cpu|cuda]
//!       [--set <node>.<input>=<value>]...
//!   torogao-graph registry verify --models <dir>
//!   torogao-graph registry register --models <dir>
//!       --id <id> --family <family> --role <role>
//!       --path <file> --source <text> --licence <text>
//!       --gate <text> [--name <file-name>]...
//!
//! `run` prints a JSON run report on stdout. `verify`
//! prints one line per artefact and exits non-zero when
//! any artefact fails verification. `register` hashes
//! the file at --path and writes its manifest plus the
//! index entry; it refuses an id that already exists.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use candle_core::Device;
use torogao_graph::error::GraphError;
use torogao_graph::graph::sha256_file;
use torogao_graph::registry::{Artefact, Registry, register};
use torogao_graph::{Executor, Graph};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("torogao-graph: {e}");
            ExitCode::from(2)
        }
    }
}

fn dispatch(args: &[String]) -> Result<ExitCode, GraphError> {
    match args.first().map(String::as_str) {
        Some("run") => cmd_run(&args[1..]),
        Some("registry") => match args.get(1).map(String::as_str) {
            Some("verify") => cmd_verify(&args[2..]),
            Some("register") => cmd_register(&args[2..]),
            _ => Err(usage_err("registry needs a subcommand: verify | register")),
        },
        _ => Err(usage_err(
            "usage: torogao-graph run|registry verify|registry register ...",
        )),
    }
}

fn usage_err(detail: &str) -> GraphError {
    GraphError::Parse {
        what: "command line".into(),
        detail: detail.to_string(),
    }
}

/// A minimal flag reader: `--name value` pairs plus the
/// repeatable `--set`/`--name` accumulators.
struct Flags {
    pairs: Vec<(String, String)>,
}

impl Flags {
    fn parse(args: &[String]) -> Result<Flags, GraphError> {
        let mut pairs = Vec::new();
        let mut i = 0;
        while i < args.len() {
            let key = args[i].clone();
            if !key.starts_with("--") {
                return Err(usage_err(&format!("unexpected argument {key:?}")));
            }
            let value = args
                .get(i + 1)
                .ok_or_else(|| usage_err(&format!("flag {key} needs a value")))?;
            pairs.push((key, value.clone()));
            i += 2;
        }
        Ok(Flags { pairs })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn require(&self, name: &str) -> Result<&str, GraphError> {
        self.get(name)
            .ok_or_else(|| usage_err(&format!("missing required flag {name}")))
    }

    fn all(&self, name: &str) -> Vec<&str> {
        self.pairs
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .collect()
    }
}

fn cmd_run(args: &[String]) -> Result<ExitCode, GraphError> {
    let flags = Flags::parse(args)?;
    let graph_path = flags.require("--graph")?;
    let models = PathBuf::from(flags.require("--models")?);
    let output = PathBuf::from(flags.require("--output")?);
    let device = match flags.get("--device").unwrap_or("cuda") {
        "cpu" => Device::Cpu,
        "cuda" => Device::cuda_if_available(0).map_err(GraphError::from)?,
        other => return Err(usage_err(&format!("unknown --device {other:?}"))),
    };
    let text = std::fs::read_to_string(graph_path)
        .map_err(|e| torogao_graph::error::io_err("graph document", &e))?;
    let mut value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| GraphError::Parse {
            what: "graph document".into(),
            detail: e.to_string(),
        })?;
    for set in flags.all("--set") {
        apply_set(&mut value, set)?;
    }
    let graph = Graph::from_value(&value)?;
    let registry = Registry::load(&models)?;
    let mut executor = Executor::new(&registry, device);
    let report = executor.run(&graph, &output)?;
    let report_json = serde_json::json!({
        "graph_sha256": report.graph_sha256,
        "executed": report.executed,
        "outputs": report.outputs.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
        "sampler_facts": report.sampler_facts.iter().map(|(id, hash)| {
            serde_json::json!({"node": id, "noise_sha256": hash})
        }).collect::<Vec<_>>(),
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report_json).unwrap_or_default()
    );
    Ok(ExitCode::SUCCESS)
}

/// Apply one `--set node.input=value` override: the
/// value parses as JSON when it can, else stays a
/// string.
fn apply_set(root: &mut serde_json::Value, set: &str) -> Result<(), GraphError> {
    let (target, raw) = set
        .split_once('=')
        .ok_or_else(|| usage_err(&format!("--set {set:?} is not node.input=value")))?;
    let (node, input) = target
        .split_once('.')
        .ok_or_else(|| usage_err(&format!("--set {set:?} is not node.input=value")))?;
    let parsed: serde_json::Value =
        serde_json::from_str(raw).unwrap_or(serde_json::Value::String(raw.to_string()));
    let node_obj = root
        .get_mut(node)
        .and_then(|n| n.get_mut("inputs"))
        .ok_or_else(|| usage_err(&format!("--set {set:?}: node {node} has no inputs")))?;
    node_obj
        .as_object_mut()
        .ok_or_else(|| usage_err(&format!("--set {set:?}: node {node} inputs not an object")))?
        .insert(input.to_string(), parsed);
    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<ExitCode, GraphError> {
    let flags = Flags::parse(args)?;
    let models = PathBuf::from(flags.require("--models")?);
    let registry = Registry::load(&models)?;
    let lines = registry.verify();
    let mut failures = 0;
    for line in &lines {
        if line.ok {
            println!("OK   {} {}", line.id, line.detail);
        } else {
            failures += 1;
            println!("FAIL {} {}", line.id, line.detail);
        }
    }
    println!(
        "registry verify: {} artefacts, {} ok, {} failed",
        lines.len(),
        lines.len() - failures,
        failures
    );
    Ok(if failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn cmd_register(args: &[String]) -> Result<ExitCode, GraphError> {
    let flags = Flags::parse(args)?;
    let models = PathBuf::from(flags.require("--models")?);
    let path = PathBuf::from(flags.require("--path")?);
    let bytes = std::fs::metadata(&path)
        .map_err(|e| torogao_graph::error::io_err("artefact", &e))?
        .len();
    let sha256 = sha256_file(&path)?;
    let mut file_names: Vec<String> = flags.all("--name").iter().map(|s| s.to_string()).collect();
    if let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_string()) {
        if !file_names.contains(&name) {
            file_names.push(name);
        }
    }
    let artefact = Artefact {
        id: flags.require("--id")?.to_string(),
        family: flags.require("--family")?.to_string(),
        role: flags.require("--role")?.to_string(),
        path: path.display().to_string(),
        file_names,
        sha256,
        bytes,
        source: flags.require("--source")?.to_string(),
        licence: flags.require("--licence")?.to_string(),
        gate: flags.require("--gate")?.to_string(),
    };
    register(&models, &artefact)?;
    println!(
        "registered {} ({} bytes, sha256 {})",
        artefact.id, artefact.bytes, artefact.sha256
    );
    Ok(ExitCode::SUCCESS)
}

/// Kept so the binary's path handling reads in one
/// place; the registry root is always passed explicitly.
#[allow(dead_code)]
fn models_root(path: &Path) -> &Path {
    path
}
