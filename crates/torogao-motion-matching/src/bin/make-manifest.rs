//! make_manifest.py — regenerate corpus/manifest.json.
//! Usage: make-manifest [--root DIR]
use torogao_motion_matching::drive::Lane;
use torogao_motion_matching::manifest::write_manifest;
use torogao_motion_matching::{Result, lane_root};

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (root, _rest) = lane_root(&args);
    let lane = Lane { root };
    println!("{}", write_manifest(&lane)?);
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
