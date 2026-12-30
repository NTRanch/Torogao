//! Diagnostic probe (not a gate): records the tip trace of a fixture
//! run and reports sway three ways — raw peak-to-peak over the whole
//! run, last-stride raw peak-to-peak, and the source FEM's published
//! measure (last stride resampled to 60 frames, 10 Hz low-pass
//! 1/(1+(f/10)^4) applied by direct DFT, relative to the settled tip
//! position). Also prints the dominant frequency per axis.

use torogao_bustphys::Sim;

fn fixture(name: &str) -> String {
    let path = format!("{}/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn pp(v: &[f64]) -> f64 {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &x in v {
        lo = lo.min(x);
        hi = hi.max(x);
    }
    (hi - lo) * 1000.0
}

/// Repo's measure filter on N samples spanning window_s seconds:
/// F_k / (1 + (f_k/10)^4) with f_k = k / window_s, via direct DFT.
fn filt10(x: &[f64], window_s: f64) -> Vec<f64> {
    let n = x.len();
    let mut spec: Vec<(f64, f64)> = Vec::with_capacity(n / 2 + 1);
    for k in 0..=n / 2 {
        let (mut re, mut im) = (0.0, 0.0);
        for (j, &v) in x.iter().enumerate() {
            let ang = -2.0 * std::f64::consts::PI * (k * j) as f64 / n as f64;
            re += v * ang.cos();
            im += v * ang.sin();
        }
        let fk = k as f64 / window_s;
        let g = 1.0 / (1.0 + (fk / 10.0).powi(4));
        spec.push((re * g, im * g));
    }
    (0..n)
        .map(|j| {
            let mut acc = spec[0].0;
            for k in 1..n / 2 {
                let ang = 2.0 * std::f64::consts::PI * (k * j) as f64 / n as f64;
                acc += 2.0 * (spec[k].0 * ang.cos() - spec[k].1 * ang.sin());
            }
            if n % 2 == 0 {
                let ang = std::f64::consts::PI * j as f64;
                acc += spec[n / 2].0 * ang.cos() - spec[n / 2].1 * ang.sin();
            }
            acc / n as f64
        })
        .collect()
}

fn dom_freq(x: &[f64], window_s: f64) -> f64 {
    let n = x.len();
    let mean = x.iter().sum::<f64>() / n as f64;
    let mut best = (0.0, 0.0);
    for k in 1..n / 2 {
        let (mut re, mut im) = (0.0, 0.0);
        for (j, &v) in x.iter().enumerate() {
            let ang = -2.0 * std::f64::consts::PI * (k * j) as f64 / n as f64;
            re += (v - mean) * ang.cos();
            im += (v - mean) * ang.sin();
        }
        let mag = (re * re + im * im).sqrt();
        let f = k as f64 / window_s;
        if f > 0.3 && mag > best.1 {
            best = (f, mag);
        }
    }
    best.0
}

fn main() {
    let name = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "reference.json".into());
    let stride_s: f64 = std::env::args()
        .nth(2)
        .map(|s| s.parse().unwrap())
        .unwrap_or(0.72);
    let text = fixture(&name);
    let spec = torogao_bustphys::parse_spec(&text).unwrap();
    let dt = spec.run.dt_s;
    let dur = spec.run.duration_s;
    let mut sim = Sim::new(&text).unwrap();
    let rest = sim.tip_position(0);
    let steps = (dur / dt).round() as u64;
    let mut trace: Vec<[f64; 3]> = Vec::with_capacity(steps as usize);
    for _ in 0..steps {
        sim.step();
        trace.push(sim.tip_position(0));
    }
    for a in 0..3 {
        let col: Vec<f64> = trace.iter().map(|p| p[a]).collect();
        println!("whole-run raw pp axis {a}: {:.1} mm", pp(&col));
    }
    let nwin = (stride_s / dt).round() as usize;
    if trace.len() > nwin {
        let win = &trace[trace.len() - nwin..];
        // Resample to 60 frames like the source (FPS_STRIDE = 60).
        let every = nwin / 60;
        for a in 0..3 {
            let rel: Vec<f64> = win.iter().map(|p| p[a] - rest[a]).collect();
            let resampled: Vec<f64> = (0..60).map(|i| rel[i * every]).collect();
            let f = filt10(&resampled, stride_s);
            println!(
                "last-stride axis {a}: raw pp {:.1} mm | repo-measure pp {:.1} mm | dom freq {:.2} Hz",
                pp(&rel),
                pp(&f),
                dom_freq(&f, stride_s)
            );
        }
    }
    println!("settled tip pos: {:?}", rest);
}
