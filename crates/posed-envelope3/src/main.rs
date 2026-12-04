//! pen3-eval: CLI for `posed-envelope/3` frozen artefacts
//! (SPEC.md in this crate). Commands:
//!   info    <artefact-dir>
//!   eval    <artefact-dir> <x0>..<xN-1> <out.f64le>
//!           (N = the artefact's input count: 9 for payload
//!           version 1, sum of block inputs for version 2)
//!   sweep   <artefact-dir> <grid.txt> <out.f64le>
//!   verify  <artefact-dir> <garment.glb> <delta_sha256>
//! Refusals print `CODE: message` to stderr and exit 2;
//! usage errors exit 64.

use posed_envelope3::{hex, replay_hash, verify_pins, Pen3Any, Pen3Error};
use std::env;
use std::fs;
use std::path::Path;
use std::process::exit;

fn refuse(e: &Pen3Error) -> ! {
    eprintln!("{e}");
    exit(2);
}

fn load(dir: &str) -> Pen3Any {
    Pen3Any::load(Path::new(dir)).unwrap_or_else(|e| refuse(&e))
}

fn write_f64le(path: &str, data: &[f64]) {
    let mut buf = Vec::with_capacity(data.len() * 8);
    for v in data {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    fs::write(path, buf).unwrap_or_else(|e| {
        refuse(&Pen3Error::Io(format!("cannot write {path}: {e}")))
    });
}

fn parse_f64(s: &str, what: &str) -> f64 {
    s.parse().unwrap_or_else(|_| {
        refuse(&Pen3Error::Format(format!("{what} not a number: {s}")))
    })
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: pen3-eval <info|eval|sweep|verify> ...");
        exit(64);
    }
    match args[1].as_str() {
        "info" => {
            if args.len() != 3 {
                eprintln!("usage: pen3-eval info <artefact-dir>");
                exit(64);
            }
            let a = load(&args[2]);
            match &a {
                Pen3Any::V1(v1) => {
                    println!(
                        "posed-envelope/3 artefact: R={} verts, k={} basis fields, \
                         hidden={}, inputs={}, feature_dim={}",
                        v1.region_verts, v1.k, v1.hidden, v1.n_inputs, v1.feature_dim
                    );
                }
                Pen3Any::V2(v2) => {
                    let blocks: Vec<String> = v2
                        .blocks
                        .iter()
                        .map(|b| {
                            format!(
                                "R={} k={} hidden={}",
                                b.region_verts, b.k, b.hidden
                            )
                        })
                        .collect();
                    println!(
                        "posed-envelope/3 artefact (payload v2): {} blocks, \
                         R={} verts total, inputs={} total; blocks: {}",
                        v2.blocks.len(),
                        v2.region_verts,
                        v2.n_inputs,
                        blocks.join("; ")
                    );
                }
            }
        }
        "eval" => {
            if args.len() < 4 {
                eprintln!(
                    "usage: pen3-eval eval <artefact-dir> <x0>..<xN-1> <out.f64le>"
                );
                exit(64);
            }
            let a = load(&args[2]);
            let n = a.n_inputs();
            if args.len() != 3 + n + 1 {
                eprintln!(
                    "usage: pen3-eval eval <artefact-dir> <x0>..<x{}> <out.f64le> \
                     (this artefact takes {n} inputs)",
                    n - 1
                );
                exit(64);
            }
            let mut x = vec![0.0f64; n];
            for i in 0..n {
                x[i] = parse_f64(&args[3 + i], "pose input");
            }
            let out = a.evaluate(&x).unwrap_or_else(|e| refuse(&e));
            write_f64le(&args[3 + n], &out);
            println!("wrote {} deltas ({} verts)", out.len(), a.region_verts());
        }
        "sweep" => {
            if args.len() != 5 {
                eprintln!("usage: pen3-eval sweep <artefact-dir> <grid.txt> <out.f64le>");
                exit(64);
            }
            let a = load(&args[2]);
            let n = a.n_inputs();
            let grid = fs::read_to_string(&args[3]).unwrap_or_else(|e| {
                refuse(&Pen3Error::Io(format!("cannot read grid: {e}")))
            });
            let mut fields: Vec<f64> = Vec::new();
            let mut weights_per_frame: Vec<Vec<f64>> = Vec::new();
            for (ln, line) in grid.lines().enumerate() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() != n {
                    refuse(&Pen3Error::Format(format!(
                        "grid line {} has {} values, expected {}",
                        ln + 1,
                        parts.len(),
                        n
                    )));
                }
                let mut x = vec![0.0f64; n];
                for i in 0..n {
                    x[i] = parse_f64(parts[i], "grid value");
                }
                let w = a.weights(&x).unwrap_or_else(|e| refuse(&e));
                fields.extend_from_slice(&a.blend(&w));
                weights_per_frame.push(w);
            }
            write_f64le(&args[4], &fields);
            println!(
                "swept {} poses x {} verts; replay_sha256 {}",
                weights_per_frame.len(),
                a.region_verts(),
                hex(&replay_hash(&weights_per_frame))
            );
        }
        "verify" => {
            if args.len() != 5 {
                eprintln!(
                    "usage: pen3-eval verify <artefact-dir> <garment.glb> <delta_sha256>"
                );
                exit(64);
            }
            let garment = fs::read(&args[3]).unwrap_or_else(|e| {
                refuse(&Pen3Error::Io(format!(
                    "cannot read garment {}: {e}",
                    args[3]
                )))
            });
            verify_pins(Path::new(&args[2]), &garment, &args[4])
                .unwrap_or_else(|e| refuse(&e));
            println!("pins verified: garment, base field, payloads");
        }
        other => {
            eprintln!("unknown subcommand {other}");
            exit(64);
        }
    }
}
