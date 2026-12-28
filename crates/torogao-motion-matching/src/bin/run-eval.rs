//! run_eval.py — stage-3 baseline evaluation.
//! Usage: run-eval [--root DIR]
use torogao_motion_matching::drive::Lane;
use torogao_motion_matching::eval::run_eval;
use torogao_motion_matching::pyjson::dump_indent1;
use torogao_motion_matching::{Result, lane_root};

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (root, _rest) = lane_root(&args);
    let lane = Lane { root };
    let summary = run_eval(&lane, false)?;
    println!("{}", dump_indent1(&summary));
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
