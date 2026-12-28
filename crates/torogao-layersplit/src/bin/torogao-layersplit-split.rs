//! torogao-layersplit-split: the layersplit/1 producer.
//! Usage mirrors the former Python driver:
//!   torogao-layersplit-split <input> <out_dir>
//!     [--isnet PATH] [--cascade PATH]
//!     [--model-gate-cmd CMD] [--cascade-source URL]
//! Env fallbacks: LAYERSPLIT_ISNET, LAYERSPLIT_CASCADE,
//! LAYERSPLIT_MODEL_GATE_CMD.

use std::path::PathBuf;
use torogao_layersplit::split::{driver, producer};

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var(k)
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut pos: Vec<String> = Vec::new();
    let mut a = driver::Args {
        input: PathBuf::new(), out_dir: PathBuf::new(),
        isnet: env_path("LAYERSPLIT_ISNET"),
        cascade: env_path("LAYERSPLIT_CASCADE"),
        gate_cmd: std::env::var("LAYERSPLIT_MODEL_GATE_CMD").ok().filter(|s| !s.is_empty()),
        cascade_source: "https://raw.githubusercontent.com/nagadomi/lbpcascade_animeface/master/lbpcascade_animeface.xml".into(),
    };
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--isnet" => {
                i += 1;
                a.isnet = argv.get(i).map(PathBuf::from);
            }
            "--cascade" => {
                i += 1;
                a.cascade = argv.get(i).map(PathBuf::from);
            }
            "--model-gate-cmd" => {
                i += 1;
                a.gate_cmd = argv.get(i).cloned();
            }
            "--cascade-source" => {
                i += 1;
                if let Some(v) = argv.get(i) {
                    a.cascade_source = v.clone();
                }
            }
            other if other.starts_with("--") => {
                eprintln!("unknown flag {other}");
                std::process::exit(2);
            }
            other => pos.push(other.to_string()),
        }
        i += 1;
    }
    if pos.len() != 2 {
        eprintln!(
            "usage: torogao-layersplit-split <input> <out_dir> [--isnet P] [--cascade P] [--model-gate-cmd C] [--cascade-source U]"
        );
        std::process::exit(2);
    }
    a.input = PathBuf::from(&pos[0]);
    a.out_dir = PathBuf::from(&pos[1]);
    let _ = producer::ALPHA_THRESHOLD; // constants live in producer
    match driver::split(&a) {
        Ok(()) => {}
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
