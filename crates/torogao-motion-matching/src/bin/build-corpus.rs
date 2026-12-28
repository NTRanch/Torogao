//! build_corpus.py — authored locomotion corpus builder.
//! Usage: build-corpus [--root DIR] [OUTDIR]  (default OUTDIR = ROOT/corpus)
use std::path::PathBuf;
use torogao_motion_matching::corpus::build_all;
use torogao_motion_matching::{Result, lane_root};

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (root, rest) = lane_root(&args);
    let outdir = rest
        .first()
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("corpus"));
    for p in build_all(&root, &outdir)? {
        println!("{}", p.display());
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
