//! analyse_picks.py — pick/switch-log measurement.
//! Usage: analyse-picks [--root DIR] DRIVE.clip.json REPORT.json QUERY.clip.json
use std::path::Path;
use torogao_motion_matching::analyse::analyse;
use torogao_motion_matching::drive::Lane;
use torogao_motion_matching::pyjson::dump_indent1;
use torogao_motion_matching::{Result, lane_root};

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (root, rest) = lane_root(&args);
    if rest.len() < 3 {
        eprintln!("usage: analyse-picks [--root DIR] DRIVE REPORT QUERY");
        std::process::exit(2);
    }
    let lane = Lane { root };
    let rig = lane.load_rig()?;
    let out = analyse(
        Path::new(&rest[0]),
        Path::new(&rest[1]),
        Path::new(&rest[2]),
        &rig,
    )?;
    println!("{}", dump_indent1(&out));
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
