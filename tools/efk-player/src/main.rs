//! efk-player CLI: the by-hand surface of the E1 Effekseer route
//! (the library in `lib.rs` is the through-code surface).
//!
//!   efk-player census <file-or-dir>...
//!   efk-player play [--frames N] <file>
//!   efk-player render [--frames N] <file-or-dir>...
//!   efk-player write <file> <output>
//!   efk-player roundtrip <file-or-dir>...
//!   efk-player inspect <file>
//!   efk-player edit <file> <output> [--resource KIND INDEX PATH]
//!                                   [--dynamic INDEX VALUE]...
//!
//! `census` parses each `.efkefc`, `.efkmodel` or `.efkmat`
//! (directories walk recursively, dispatch is by extension)
//! and reports versions, resource tables, dynamic inputs and the
//! node payload, or the refusal reason by name. `play` steps one
//! effect deterministically and prints the trace + state hash.
//! `render` decodes the node tree, simulates particles and prints
//! per-frame hashes over a fixed camera (the stage-1 renderer).
#![forbid(unsafe_code)]

use efk_player::mat::{parse_mat, write_mat};
use efk_player::model::{parse_model, write_model};
use efk_player::nodes::{bin_bodies, decode_file};
use efk_player::play::{self, DEFAULT_FRAME_BUDGET};
use efk_player::render;
use efk_player::{EfkEdit, RESOURCE_KINDS, apply_edits, parse, write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!(
            "usage: efk-player <census|play|render|write|roundtrip|inspect|edit> [--frames N] <file-or-dir>..."
        );
        return ExitCode::from(2);
    }
    let verb = args[0].as_str();
    if verb == "edit" {
        return run_edit(&args[1..]);
    }
    let mut frames = DEFAULT_FRAME_BUDGET;
    let mut inputs: Vec<String> = Vec::new();
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--frames" => {
                i += 1;
                match args.get(i).and_then(|s| s.parse::<u32>().ok()) {
                    Some(n) => frames = n,
                    None => {
                        eprintln!("--frames needs a number");
                        return ExitCode::from(2);
                    }
                }
            }
            other => inputs.push(other.to_string()),
        }
        i += 1;
    }
    if inputs.is_empty() {
        eprintln!("no input files");
        return ExitCode::from(2);
    }
    match verb {
        "census" => census(&inputs),
        "play" => run_play(&inputs, frames),
        "render" => run_render(&inputs, frames),
        "write" => run_write(&inputs),
        "roundtrip" => run_roundtrip(&inputs),
        "inspect" => run_inspect(&inputs),
        other => {
            eprintln!(
                "unknown verb {other:?} (want census|play|render|write|roundtrip|inspect|edit)"
            );
            ExitCode::from(2)
        }
    }
}

fn collect(inputs: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for input in inputs {
        let p = Path::new(input);
        if p.is_dir() {
            let mut stack = vec![p.to_path_buf()];
            let mut found = Vec::new();
            while let Some(dir) = stack.pop() {
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    for e in entries.flatten() {
                        let path = e.path();
                        if path.is_dir() {
                            stack.push(path);
                        } else if path.extension().is_some_and(|x| {
                            x.eq_ignore_ascii_case("efkefc")
                                || x.eq_ignore_ascii_case("efkmodel")
                                || x.eq_ignore_ascii_case("efkmat")
                        }) {
                            found.push(path);
                        }
                    }
                }
            }
            found.sort();
            out.extend(found);
        } else {
            out.push(p.to_path_buf());
        }
    }
    out
}

fn census(inputs: &[String]) -> ExitCode {
    let files = collect(inputs);
    let mut parsed = 0usize;
    let mut refused = 0usize;
    for f in &files {
        let label = f.display().to_string();
        match std::fs::read(f) {
            Err(e) => {
                println!("REFUSED {label}: cannot read: {e}");
                refused += 1;
            }
            Ok(bytes) => {
                let ext = f
                    .extension()
                    .map(|x| x.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let result: Result<String, String> = match ext.as_str() {
                    "efkmodel" => parse_model(&bytes).map(|m| {
                        let hashes: Vec<String> = m
                            .models
                            .iter()
                            .map(|s| format!("{}/{}", s.vertex_hash, s.face_hash))
                            .collect();
                        format!(
                            "model version={} magnification={} models={} vertices={} faces={} hashes[{}]",
                            m.version,
                            m.magnification,
                            m.models.len(),
                            m.vertex_total(),
                            m.face_total(),
                            hashes.join(" ")
                        )
                    }),
                    "efkmat" => parse_mat(&bytes).map(|m| {
                        let tex: Vec<String> = m
                            .textures
                            .iter()
                            .map(|t| format!("{}={}", t.name, t.path))
                            .collect();
                        let uni: Vec<String> =
                            m.uniforms.iter().map(|u| u.name.clone()).collect();
                        format!(
                            "material version={} textures[{}] uniforms[{}] gene_lines={} gene_hash={} data={}B data_hash={}",
                            m.version,
                            tex.join(" "),
                            uni.join(" "),
                            m.gene_code.lines().count(),
                            m.gene_hash,
                            m.data_size,
                            m.data_hash
                        )
                    }),
                    _ => parse(&bytes).map(|fx| {
                        let mut parts = Vec::new();
                        for (kind, list) in RESOURCE_KINDS.iter().zip(fx.resources.iter()) {
                            if !list.is_empty() {
                                parts.push(format!("{kind}={}", list.len()));
                            }
                        }
                        format!(
                            "info={} skfe={} fallback={} resources[{}] dyn={} payload={}B payload_hash={} edit={}B",
                            fx.info_version,
                            fx.skfe_version,
                            fx.fallback_skfe_version
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| "-".to_string()),
                            parts.join(" "),
                            fx.dynamic_inputs.len(),
                            fx.node_payload.len(),
                            efk_player::hash_hex(&fx.node_payload),
                            fx.edit_size,
                        )
                    }),
                };
                match result {
                    Ok(line) => {
                        parsed += 1;
                        println!("OK {label}: {line}");
                    }
                    Err(reason) => {
                        println!("REFUSED {label}: {reason}");
                        refused += 1;
                    }
                }
            }
        }
    }
    println!(
        "census: {} parsed, {} refused, {} total",
        parsed,
        refused,
        files.len()
    );
    if refused > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Parse `bytes` by extension and serialise the result back.
/// Shared by the `write` and `roundtrip` verbs.
fn write_by_ext(ext: &str, bytes: &[u8]) -> Result<Vec<u8>, String> {
    match ext {
        "efkmodel" => Ok(write_model(&parse_model(bytes)?)),
        "efkmat" => Ok(write_mat(&parse_mat(bytes)?)),
        _ => Ok(write(&parse(bytes)?)),
    }
}

fn ext_of(f: &Path) -> String {
    f.extension()
        .map(|x| x.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn run_write(inputs: &[String]) -> ExitCode {
    if inputs.len() != 2 {
        eprintln!("write takes exactly one input file and one output path");
        return ExitCode::from(2);
    }
    let bytes = match std::fs::read(&inputs[0]) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", inputs[0]);
            return ExitCode::FAILURE;
        }
    };
    match write_by_ext(&ext_of(Path::new(&inputs[0])), &bytes) {
        Ok(out) => match std::fs::write(&inputs[1], &out) {
            Ok(()) => {
                println!("WROTE {}: {} bytes", inputs[1], out.len());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("cannot write {}: {e}", inputs[1]);
                ExitCode::FAILURE
            }
        },
        Err(reason) => {
            eprintln!("REFUSED {}: {reason}", inputs[0]);
            ExitCode::FAILURE
        }
    }
}

/// The Stage 3 gate of record, per file: write(parse(bytes)) must
/// equal the original bytes, and a second parse + write of the
/// written bytes must be byte-identical again (idempotent).
/// Refusals are reported by name and do not fail the run — a file
/// the parser refuses by name (e.g. INFO version 1710) is outside
/// the writer's population by definition. A mismatch fails.
fn run_roundtrip(inputs: &[String]) -> ExitCode {
    let files = collect(inputs);
    let mut identical = 0usize;
    let mut refused = 0usize;
    let mut mismatch = 0usize;
    for f in &files {
        let label = f.display().to_string();
        let bytes = match std::fs::read(f) {
            Ok(b) => b,
            Err(e) => {
                println!("REFUSED {label}: cannot read: {e}");
                refused += 1;
                continue;
            }
        };
        let ext = ext_of(f);
        match write_by_ext(&ext, &bytes) {
            Err(reason) => {
                println!("REFUSED {label}: {reason}");
                refused += 1;
            }
            Ok(written) if written != bytes => {
                println!(
                    "MISMATCH {label}: wrote {} bytes, original {} bytes",
                    written.len(),
                    bytes.len()
                );
                mismatch += 1;
            }
            Ok(written) => match write_by_ext(&ext, &written) {
                Ok(again) if again == written => {
                    identical += 1;
                    println!("OK {label}: {} bytes round-trip identical", bytes.len());
                }
                Ok(_) => {
                    println!("MISMATCH {label}: second write is not idempotent");
                    mismatch += 1;
                }
                Err(reason) => {
                    println!("MISMATCH {label}: written bytes refuse to re-parse: {reason}");
                    mismatch += 1;
                }
            },
        }
    }
    println!(
        "roundtrip: {} identical, {} refused, {} mismatch, {} total",
        identical,
        refused,
        mismatch,
        files.len()
    );
    if mismatch > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Print the editable surface of one `.efkefc`, one fact per
/// line, for machine consumers (ardor's `fx_efk_author`):
/// versions, every resource entry by kind and index, the curve
/// entries, and the dynamic-input defaults.
fn run_inspect(inputs: &[String]) -> ExitCode {
    if inputs.len() != 1 {
        eprintln!("inspect takes exactly one file");
        return ExitCode::from(2);
    }
    let bytes = match std::fs::read(&inputs[0]) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", inputs[0]);
            return ExitCode::FAILURE;
        }
    };
    match parse(&bytes) {
        Ok(fx) => {
            println!("info_version {}", fx.info_version);
            println!("skfe_version {}", fx.skfe_version);
            println!(
                "fallback_skfe_version {}",
                fx.fallback_skfe_version
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "-".to_string())
            );
            for (kind, list) in RESOURCE_KINDS.iter().zip(fx.resources.iter()) {
                for (i, p) in list.iter().enumerate() {
                    println!("resource {kind} {i} {p}");
                }
            }
            for (i, p) in fx.curves.iter().enumerate() {
                println!("resource curves {i} {p}");
            }
            for (i, v) in fx.dynamic_inputs.iter().enumerate() {
                println!("dynamic_input {i} {v}");
            }
            println!("node_payload_bytes {}", fx.node_payload.len());
            println!("edit_bytes {}", fx.edit_size);
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("REFUSED {}: {reason}", inputs[0]);
            ExitCode::FAILURE
        }
    }
}

/// Apply named splice edits (see `apply_edits`) and write the
/// result to a new file. The input is never modified.
fn run_edit(args: &[String]) -> ExitCode {
    let mut positional: Vec<&String> = Vec::new();
    let mut edits: Vec<EfkEdit> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--resource" => {
                let (kind, index, value) = match (args.get(i + 1), args.get(i + 2), args.get(i + 3))
                {
                    (Some(k), Some(n), Some(v)) => match n.parse::<usize>() {
                        Ok(n) => (k.clone(), n, v.clone()),
                        Err(_) => {
                            eprintln!("--resource index must be a number: {n}");
                            return ExitCode::from(2);
                        }
                    },
                    _ => {
                        eprintln!("--resource needs KIND INDEX PATH");
                        return ExitCode::from(2);
                    }
                };
                edits.push(EfkEdit::Resource { kind, index, value });
                i += 4;
            }
            "--dynamic" => {
                let (index, value) = match (args.get(i + 1), args.get(i + 2)) {
                    (Some(n), Some(v)) => match (n.parse::<usize>(), v.parse::<f32>()) {
                        (Ok(n), Ok(v)) if v.is_finite() => (n, v),
                        _ => {
                            eprintln!("--dynamic needs INDEX VALUE (a finite f32)");
                            return ExitCode::from(2);
                        }
                    },
                    _ => {
                        eprintln!("--dynamic needs INDEX VALUE");
                        return ExitCode::from(2);
                    }
                };
                edits.push(EfkEdit::DynamicInput { index, value });
                i += 3;
            }
            other if other.starts_with("--") => {
                eprintln!("unknown edit flag {other:?}");
                return ExitCode::from(2);
            }
            _ => {
                positional.push(&args[i]);
                i += 1;
            }
        }
    }
    if positional.len() != 2 {
        eprintln!("edit takes exactly one input file and one output path");
        return ExitCode::from(2);
    }
    if edits.is_empty() {
        eprintln!("edit needs at least one --resource or --dynamic splice");
        return ExitCode::from(2);
    }
    let bytes = match std::fs::read(positional[0]) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", positional[0]);
            return ExitCode::FAILURE;
        }
    };
    let fx = match parse(&bytes) {
        Ok(fx) => fx,
        Err(reason) => {
            eprintln!("REFUSED {}: {reason}", positional[0]);
            return ExitCode::FAILURE;
        }
    };
    match apply_edits(&fx, &edits) {
        Ok(out) => match std::fs::write(positional[1], &out) {
            Ok(()) => {
                println!(
                    "EDITED {}: {} bytes, {} edits",
                    positional[1],
                    out.len(),
                    edits.len()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("cannot write {}: {e}", positional[1]);
                ExitCode::FAILURE
            }
        },
        Err(reason) => {
            eprintln!("REFUSED {}: {reason}", positional[0]);
            ExitCode::FAILURE
        }
    }
}

fn run_play(inputs: &[String], frames: u32) -> ExitCode {
    if inputs.len() != 1 {
        eprintln!("play takes exactly one file");
        return ExitCode::from(2);
    }
    let bytes = match std::fs::read(&inputs[0]) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", inputs[0]);
            return ExitCode::FAILURE;
        }
    };
    match parse(&bytes) {
        Ok(fx) => {
            let out = play::play(&fx, frames);
            for line in &out.trace {
                println!("{line}");
            }
            println!("state_hash {}", out.state_hash);
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("REFUSED {}: {reason}", inputs[0]);
            ExitCode::FAILURE
        }
    }
}

fn run_render(inputs: &[String], frames: u32) -> ExitCode {
    let files = collect(inputs);
    let single = files.len() == 1;
    let mut rendered = 0usize;
    let mut refused = 0usize;
    for f in &files {
        let label = f.display().to_string();
        let bytes = match std::fs::read(f) {
            Ok(b) => b,
            Err(e) => {
                println!("REFUSED {label}: cannot read: {e}");
                refused += 1;
                continue;
            }
        };
        match decode_file(&bytes) {
            Ok(fx) => {
                let bodies = bin_bodies(&bytes).expect("decode_file already walked the container");
                let out = render::render_effect(&fx, bodies[0], frames);
                rendered += 1;
                println!(
                    "RENDERED {label}: skfe={} frames={} chain={} max_particles={} spawned={}",
                    fx.version, frames, out.chain_hash, out.max_particles, out.total_spawned
                );
                if single {
                    for (i, h) in out.frame_hashes.iter().enumerate() {
                        if (i + 1) % 64 == 0 || i + 1 == out.frame_hashes.len() {
                            println!("frame {} hash {}", i + 1, h);
                        }
                    }
                }
            }
            Err(reason) => {
                println!("REFUSED {label}: {reason}");
                refused += 1;
            }
        }
    }
    println!(
        "render: {} rendered, {} refused, {} total",
        rendered,
        refused,
        files.len()
    );
    if refused > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
