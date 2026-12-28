//! run_eval_tranche.py — closed-loop tranche evaluation.
//! Usage: run-eval-tranche [--root DIR]
use torogao_motion_matching::drive::Lane;
use torogao_motion_matching::eval::run_eval;
use torogao_motion_matching::pyjson::dump_indent1;
use torogao_motion_matching::{Result, lane_root};

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (root, _rest) = lane_root(&args);
    let lane = Lane { root };
    let summary = run_eval(&lane, true)?;
    println!("{}", dump_indent1(&summary));
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
