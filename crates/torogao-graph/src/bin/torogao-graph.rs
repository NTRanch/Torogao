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
//!   torogao-graph corpus check --corpus <dir>
//!       --models <dir> [--device cpu|cuda]
//!       [--out <dir>] [--json]
//!   torogao-graph corpus baseline --corpus <dir>
//!       --models <dir> --reason <text>
//!       [--entry <name>] [--runs <n>]
//!       [--device cpu|cuda] [--date <yyyy-mm-dd>]
//!   torogao-graph face-detail --input <image>
//!       --output <image> --models <dir>
//!       [--checkpoint <name>] [--prompt <text>]
//!       [--negative <text>] [--seed <n>] [--denoise <f>]
//!       [--steps <n>] [--cfg <f>] [--device cpu|cuda]
//!       [--detector-threshold <f>] [--crop-margin <f>]
//!       [--crop-target <n>] [--feather <n>]
//!       [--max-faces <n>]
//!
//! `run` prints a JSON run report on stdout.
//! `face-detail` builds the FaceDetail graph in-process
//! (checkpoint -> two text encodes -> LoadImage ->
//! FaceDetail -> SaveImage), registering the input
//! image first when its bytes are not already a
//! registered input-image, and renames the written PNG
//! to exactly `--output`. `verify`
//! prints one line per artefact and exits non-zero when
//! any artefact fails verification. `register` hashes
//! the file at --path and writes its manifest plus the
//! index entry; it refuses an id that already exists.
//! `corpus check` renders the golden corpus and exits 0
//! only when every entry matches its pinned reference
//! and coverage is complete; `corpus baseline` is the
//! only path that pins references, and it requires a
//! recorded --reason.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use candle_core::Device;
use torogao_graph::corpus::{self, CorpusManifest};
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
        Some("face-detail") => cmd_face_detail(&args[1..]),
        Some("registry") => match args.get(1).map(String::as_str) {
            Some("verify") => cmd_verify(&args[2..]),
            Some("register") => cmd_register(&args[2..]),
            _ => Err(usage_err("registry needs a subcommand: verify | register")),
        },
        Some("corpus") => match args.get(1).map(String::as_str) {
            Some("check") => cmd_corpus_check(&args[2..]),
            Some("baseline") => cmd_corpus_baseline(&args[2..]),
            _ => Err(usage_err("corpus needs a subcommand: check | baseline")),
        },
        _ => Err(usage_err(
            "usage: torogao-graph run|face-detail|registry verify|registry register|corpus check|corpus baseline ...",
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

/// Parse a numeric flag value, refusing plainly when
/// it does not parse.
fn flag_num<T: std::str::FromStr>(flags: &Flags, name: &str, default: T) -> Result<T, GraphError> {
    match flags.get(name) {
        None => Ok(default),
        Some(raw) => raw
            .parse::<T>()
            .map_err(|_| usage_err(&format!("flag {name} value {raw:?} is not a number"))),
    }
}

/// The dual-surface twin of a hand-authored FaceDetail
/// graph: build the equivalent graph in-process
/// (CheckpointLoaderSimple -> CLIPTextEncode x2 ->
/// LoadImage -> FaceDetail -> SaveImage), run it, and
/// rename the written PNG to exactly `--output`. The
/// input image is registered as an input-image
/// artefact first when its bytes are not already
/// registered; the checkpoint defaults to the family's
/// sole registered checkpoint.
fn cmd_face_detail(args: &[String]) -> Result<ExitCode, GraphError> {
    let flags = Flags::parse(args)?;
    let input = PathBuf::from(flags.require("--input")?);
    let output = PathBuf::from(flags.require("--output")?);
    let models = PathBuf::from(flags.require("--models")?);
    let prompt = flags.get("--prompt").unwrap_or("").to_string();
    let negative = flags.get("--negative").unwrap_or("").to_string();
    let seed = flag_num(&flags, "--seed", 0u64)?;
    let denoise = flag_num(&flags, "--denoise", 0.45f64)?;
    let steps = flag_num(&flags, "--steps", 20u64)?;
    let cfg = flag_num(&flags, "--cfg", 7.0f64)?;
    let threshold = flag_num(&flags, "--detector-threshold", 0.5f64)?;
    let margin = flag_num(&flags, "--crop-margin", 0.30f64)?;
    let target = flag_num(&flags, "--crop-target", 1024u64)?;
    let feather = flag_num(&flags, "--feather", 16u64)?;
    let max_faces = flag_num(&flags, "--max-faces", 8u64)?;
    let device = match flags.get("--device").unwrap_or("cuda") {
        "cpu" => Device::Cpu,
        "cuda" => Device::cuda_if_available(0).map_err(GraphError::from)?,
        other => return Err(usage_err(&format!("unknown --device {other:?}"))),
    };
    let mut registry = Registry::load(&models)?;
    let checkpoint_name = match flags.get("--checkpoint") {
        Some(name) => name.to_string(),
        None => {
            let checkpoints = registry.by_role("sdxl", "checkpoint");
            if checkpoints.len() != 1 {
                return Err(usage_err(&format!(
                    "--checkpoint omitted but the registry holds {} checkpoints; name one",
                    checkpoints.len()
                )));
            }
            checkpoints[0]
                .file_names
                .first()
                .cloned()
                .ok_or_else(|| usage_err("the registered checkpoint has no file name"))?
        }
    };
    let input_sha = sha256_file(&input)?;
    let input_name = match registry
        .by_role("sdxl", "input-image")
        .into_iter()
        .find(|a| a.sha256 == input_sha)
    {
        Some(existing) => existing
            .file_names
            .first()
            .cloned()
            .ok_or_else(|| usage_err("the registered input image has no file name"))?,
        None => {
            let file_name = input
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .ok_or_else(|| usage_err("--input has no file name"))?;
            let artefact = Artefact {
                id: format!("face-detail-input-{}", &input_sha[..8]),
                family: "sdxl".to_string(),
                role: "input-image".to_string(),
                path: input.display().to_string(),
                file_names: vec![file_name.clone()],
                sha256: input_sha.clone(),
                bytes: std::fs::metadata(&input)
                    .map_err(|e| torogao_graph::error::io_err("input image", &e))?
                    .len(),
                source: "torogao-graph face-detail CLI input".to_string(),
                licence: "user-supplied input image".to_string(),
                gate: "n/a (input image)".to_string(),
            };
            register(&models, &artefact)?;
            registry = Registry::load(&models)?;
            file_name
        }
    };
    let output_dir = output
        .parent()
        .map(Path::to_path_buf)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("."));
    let prefix = output
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .ok_or_else(|| usage_err("--output has no file stem"))?;
    let graph_value = serde_json::json!({
        "1": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": checkpoint_name}},
        "2": {"class_type": "CLIPTextEncode", "inputs": {"text": prompt, "clip": ["1", 1]}},
        "3": {"class_type": "CLIPTextEncode", "inputs": {"text": negative, "clip": ["1", 1]}},
        "4": {"class_type": "LoadImage", "inputs": {"image": input_name}},
        "5": {"class_type": "FaceDetail", "inputs": {
            "image": ["4", 0], "model": ["1", 0], "positive": ["2", 0], "negative": ["3", 0],
            "seed": seed, "denoise": denoise, "steps": steps, "cfg": cfg,
            "sampler_name": "dpmpp_2m", "scheduler": "karras",
            "detector_threshold": threshold, "crop_margin": margin,
            "crop_target": target, "feather_px": feather, "max_faces": max_faces
        }},
        "6": {"class_type": "SaveImage", "inputs": {"images": ["5", 0], "filename_prefix": prefix}},
    });
    let graph = Graph::from_value(&graph_value)?;
    let mut executor = Executor::new(&registry, device);
    let report = executor.run(&graph, &output_dir)?;
    let written = report
        .outputs
        .first()
        .ok_or_else(|| usage_err("the run wrote no output"))?;
    if *written != output {
        std::fs::rename(written, &output)
            .map_err(|e| torogao_graph::error::io_err("output image", &e))?;
    }
    let report_json = serde_json::json!({
        "output": output.display().to_string(),
        "graph_sha256": report.graph_sha256,
        "executed": report.executed,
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

/// Kept so the binary's path handling reads in one
/// place; the registry root is always passed explicitly.
#[allow(dead_code)]
fn models_root(path: &Path) -> &Path {
    path
}

/// Pull a valueless flag (`--json`) out of the argument
/// list so the pair-based flag reader never sees it.
fn take_bool_flag(args: &[String], name: &str) -> (bool, Vec<String>) {
    let mut rest = Vec::new();
    let mut found = false;
    for arg in args {
        if arg == name {
            found = true;
        } else {
            rest.push(arg.clone());
        }
    }
    (found, rest)
}

fn parse_device(flags: &Flags) -> Result<Device, GraphError> {
    match flags.get("--device").unwrap_or("cuda") {
        "cpu" => Ok(Device::Cpu),
        "cuda" => Device::cuda_if_available(0).map_err(GraphError::from),
        other => Err(usage_err(&format!("unknown --device {other:?}"))),
    }
}

/// Today's date as YYYY-MM-DD, from the system clock.
fn today_string() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_secs() / 86_400) as i64)
        .unwrap_or(0);
    let (y, m, d) = corpus::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn cmd_corpus_check(args: &[String]) -> Result<ExitCode, GraphError> {
    let (json, rest) = take_bool_flag(args, "--json");
    let flags = Flags::parse(&rest)?;
    let corpus_dir = PathBuf::from(flags.require("--corpus")?);
    let models = PathBuf::from(flags.require("--models")?);
    let device = parse_device(&flags)?;
    let out_root = flags.get("--out").map(PathBuf::from).unwrap_or_else(|| {
        std::env::temp_dir().join(format!("torogao-graph-corpus-{}", std::process::id()))
    });
    let manifest = CorpusManifest::load(&corpus_dir)?;
    let registry = Registry::load(&models)?;
    let report = corpus::check(&manifest, &corpus_dir, &registry, &device, &out_root)?;
    if json {
        let report_json = serde_json::json!({
            "passed": report.passed(),
            "entries": report.entries.iter().map(|e| {
                serde_json::json!({"name": e.name, "verdict": e.verdict.label(), "detail": e.detail})
            }).collect::<Vec<_>>(),
            "coverage_missing": report.coverage_missing,
            "coverage_drift": report.coverage_drift.iter().map(|(entry, class)| {
                serde_json::json!({"entry": entry, "class": class})
            }).collect::<Vec<_>>(),
            "out_dir": out_root.display().to_string(),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&report_json).unwrap_or_default()
        );
    } else {
        for e in &report.entries {
            println!("{} {} {}", e.verdict.label(), e.name, e.detail);
        }
        for class in &report.coverage_missing {
            println!("COVERAGE-MISSING {class}");
        }
        for (entry, class) in &report.coverage_drift {
            println!("COVERAGE-DRIFT {entry} {class}");
        }
        let passed = report
            .entries
            .iter()
            .filter(|e| e.verdict == corpus::Verdict::Pass)
            .count();
        println!(
            "corpus check: {}/{} entries pass, {} coverage gaps, {} drift — {}",
            passed,
            report.entries.len(),
            report.coverage_missing.len(),
            report.coverage_drift.len(),
            if report.passed() { "PASS" } else { "FAIL" }
        );
        println!("corpus check: renders under {}", out_root.display());
    }
    Ok(if report.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn cmd_corpus_baseline(args: &[String]) -> Result<ExitCode, GraphError> {
    let flags = Flags::parse(args)?;
    let corpus_dir = PathBuf::from(flags.require("--corpus")?);
    let models = PathBuf::from(flags.require("--models")?);
    let reason = flags.require("--reason")?;
    let device = parse_device(&flags)?;
    let runs = match flags.get("--runs") {
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| usage_err(&format!("--runs {raw:?} is not a count")))?,
        None => corpus::DEFAULT_BASELINE_RUNS,
    };
    let date = flags
        .get("--date")
        .map(str::to_string)
        .unwrap_or_else(today_string);
    let scratch = std::env::temp_dir().join(format!(
        "torogao-graph-corpus-baseline-{}",
        std::process::id()
    ));
    let mut manifest = CorpusManifest::load(&corpus_dir)?;
    let registry = Registry::load(&models)?;
    let lines = corpus::baseline(
        &mut manifest,
        &corpus_dir,
        &registry,
        &device,
        &scratch,
        flags.get("--entry"),
        runs,
        reason,
        &date,
    )?;
    for line in &lines {
        println!(
            "BASELINED {} kind={} old={} new={}",
            line.name,
            line.kind.label(),
            line.old,
            line.new
        );
    }
    println!(
        "corpus baseline: {} entr{} pinned (reason: {reason})",
        lines.len(),
        if lines.len() == 1 { "y" } else { "ies" }
    );
    Ok(ExitCode::SUCCESS)
}
