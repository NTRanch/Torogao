//! A5 bench: ns/step of the paired-spring module vs the Tier R
//! continuum `Sim`, same machine, same run. Usage:
//!   cargo run --release --example paired_bench -- crates/torogao-bustphys/fixtures/reference.json
//! (run from the workspace root; the path is the continuum spec.)

use std::time::Instant;
use torogao_bustphys::Sim;
use torogao_bustphys::paired::{PairParams, Paired};

fn main() {
    let spec_path = std::env::args()
        .nth(1)
        .expect("usage: paired_bench <bustphys spec.json>");
    let text = std::fs::read_to_string(&spec_path).expect("read spec");

    // Continuum Sim: time step() over a settled sim.
    let mut sim = Sim::new(&text).expect("build Sim");
    for _ in 0..10 {
        sim.step();
    }
    let n_sim = 200u32;
    let t0 = Instant::now();
    for _ in 0..n_sim {
        sim.step();
    }
    let sim_ns = t0.elapsed().as_nanos() as f64 / n_sim as f64;

    // Paired module: one advance(1/60) is 4 substeps at 240 Hz, so
    // time raw substeps through advance calls and divide.
    let p = PairParams::reference();
    let mut pair = Paired::new();
    pair.sides[0].x = [0.0, 0.02, 0.0];
    let n_frames = 20_000u32;
    let t1 = Instant::now();
    for _ in 0..n_frames {
        pair.advance(&p, 1.0 / 60.0, [0.0, -9.8, 0.0], 0.0, 0.0, [0.0; 3]);
    }
    let pair_frame_ns = t1.elapsed().as_nanos() as f64 / n_frames as f64;
    let pair_sub_ns = pair_frame_ns / 4.0;

    println!("continuum Sim::step      : {sim_ns:12.0} ns/step");
    println!("paired advance(1/60)     : {pair_frame_ns:12.0} ns/frame (4 substeps)");
    println!("paired substep           : {pair_sub_ns:12.0} ns/substep");
    println!(
        "ratio (Sim step / paired substep): {:.0}x",
        sim_ns / pair_sub_ns
    );
    println!("final pair energy (sanity): {:.6}", pair.energy(&p));
}
