//! suppl_eval_tranche.py — supplementary evaluation, closed-loop stitch.
//! Usage: suppl-eval-tranche [--root DIR]
use torogao_motion_matching::drive::Lane;
use torogao_motion_matching::eval::run_suppl;
use torogao_motion_matching::pyjson::dump_indent1;
use torogao_motion_matching::{Result, lane_root};

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (root, _rest) = lane_root(&args);
    let lane = Lane { root };
    let out = run_suppl(&lane, true)?;
    println!("{}", dump_indent1(&out));
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
