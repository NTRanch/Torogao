//! Drop-mode anatomy: after the lift-and-release built into the
//! drop fixture's settle, record y traces for the tip, a surface
//! rim node, a mid-dome node, and the centre of mass; report each
//! series' peak-to-peak and dominant frequency. Tells whether the
//! drop mode is a whole-breast bounce or a local tip mode.
//!   cargo run -p torogao-bustphys --example dropcheck -- drop.json
use std::process::exit;
use torogao_bustphys::Sim;
use torogao_bustphys::spec::parse_spec;

fn dom_freq(x: &[f64], dt: f64) -> f64 {
    let n = x.len();
    let mean = x.iter().sum::<f64>() / n as f64;
    let mut best = (0.0f64, 0.0f64);
    for k in 1..n / 2 {
        let (mut re, mut im) = (0.0, 0.0);
        for (j, &v) in x.iter().enumerate() {
            let ang = -2.0 * std::f64::consts::PI * (k * j) as f64 / n as f64;
            re += (v - mean) * ang.cos();
            im += (v - mean) * ang.sin();
        }
        let p = re * re + im * im;
        if p > best.1 {
            best = (k as f64 / (n as f64 * dt), p);
        }
    }
    best.0
}

fn pp(x: &[f64]) -> f64 {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &v in x {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    (hi - lo) * 1000.0
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "drop.json".into());
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/");
    let text = std::fs::read_to_string(format!("{dir}{path}")).unwrap_or_else(|e| {
        eprintln!("read {path}: {e}");
        exit(2);
    });
    let spec = parse_spec(&text).unwrap();
    let dt = spec.run.dt_s;
    let lat = &spec.body.breasts[0].lattice;
    let (sectors, rings, layers) = (
        lat.sectors as usize,
        lat.rings as usize,
        lat.layers as usize,
    );
    let per_shell = 1 + (rings - 1) * sectors;
    let tip = (layers - 1) * per_shell;
    let rim = (layers - 1) * per_shell + 1 + (rings - 2) * sectors; // surface, last ring, sector 0
    let mid = (layers / 2) * per_shell + 1 + sectors; // middle shell, ring 2, sector 0
    let mut sim = Sim::new(&text).unwrap();
    let steps = (spec.run.duration_s / dt).round() as usize;
    let (mut yt, mut yr, mut ym, mut yc) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for _ in 0..steps {
        sim.step();
        let pos = sim.debug_node_positions(0);
        yt.push(pos[tip][1]);
        yr.push(pos[rim][1]);
        ym.push(pos[mid][1]);
        yc.push(pos.iter().map(|p| p[1]).sum::<f64>() / pos.len() as f64);
    }
    for (name, s) in [("tip", &yt), ("rim", &yr), ("mid", &ym), ("com", &yc)] {
        println!(
            "{name}: pp={:.1} mm, dom freq={:.2} Hz",
            pp(s),
            dom_freq(s, dt)
        );
    }
}
