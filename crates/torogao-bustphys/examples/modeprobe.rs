//! Stage 2d probe: mode anatomy + skin-stiffness channel test.
//! Reports per-ring surface participation (peak-to-peak per axis)
//! for breast 0, the tip pp, the surface-mean pp and the CoM pp,
//! and — for the drop fixture — the gate's own analyze_drop
//! readout. A whole-dome mode reads tip pp close to the
//! surface-mean pp; a tip-localised flap reads tip >> mean.
//!   cargo run -p torogao-bustphys --example modeprobe -- [fixture] [skin_scale]
//! skin_scale multiplies the fixture's skin k1/k2 in the spec
//! text (probe only; no fixture file is touched).
use std::process::exit;
use torogao_bustphys::Sim;
use torogao_bustphys::sim::analyze_drop;
use torogao_bustphys::spec::parse_spec;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "drop.json".into());
    let scale: f64 = args
        .next()
        .map(|s| s.parse().expect("skin_scale is a number"))
        .unwrap_or(1.0);
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/");
    let raw = std::fs::read_to_string(format!("{dir}{path}")).unwrap_or_else(|e| {
        eprintln!("read {path}: {e}");
        exit(2);
    });
    let text = if (scale - 1.0).abs() > 0.0 {
        let mut v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        for b in v["body"]["breasts"].as_array_mut().unwrap() {
            for k in ["k1_pa", "k2_pa"] {
                let cur = b["skin"][k]["value"].as_f64().unwrap();
                b["skin"][k]["value"] = serde_json::json!(cur * scale);
            }
        }
        v.to_string()
    } else {
        raw
    };
    let spec = parse_spec(&text).unwrap();
    let dt = spec.run.dt_s;
    let duration = spec.run.duration_s;
    let lat = &spec.body.breasts[0].lattice;
    let (sectors, rings, layers) = (
        lat.sectors as usize,
        lat.rings as usize,
        lat.layers as usize,
    );
    let per_shell = 1 + (rings - 1) * sectors;
    let surf0 = (layers - 1) * per_shell;
    let n_surf = per_shell;
    let tip = surf0;
    let is_drop = matches!(
        spec.drive,
        torogao_bustphys::spec::Drive::DropTest { .. }
    );
    let lift = match &spec.drive {
        torogao_bustphys::spec::Drive::DropTest { lift_mm } => lift_mm.v() / 1000.0,
        _ => 0.0,
    };
    let warmup = if is_drop {
        0.0
    } else {
        1.0_f64.min(0.2 * duration)
    };

    let mut sim = Sim::new(&text).unwrap();
    let pos0 = sim.debug_node_positions(0);
    let eq_y = pos0[tip][1] - lift;
    let steps = (duration / dt).round() as usize;
    let mut lo = vec![[f64::INFINITY; 3]; n_surf];
    let mut hi = vec![[f64::NEG_INFINITY; 3]; n_surf];
    let (mut com_lo, mut com_hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut trace: Vec<[f64; 2]> = Vec::new();
    for i in 0..steps {
        sim.step();
        let t = (i + 1) as f64 * dt;
        let pos = sim.debug_node_positions(0);
        if is_drop {
            trace.push([t, pos[tip][1] - eq_y]);
        }
        if t < warmup {
            continue;
        }
        for (j, slot) in lo.iter_mut().enumerate() {
            let p = pos[surf0 + j];
            for a in 0..3 {
                slot[a] = slot[a].min(p[a]);
                hi[j][a] = hi[j][a].max(p[a]);
            }
        }
        let mut com = [0.0; 3];
        for p in &pos {
            for a in 0..3 {
                com[a] += p[a];
            }
        }
        for a in 0..3 {
            com[a] /= pos.len() as f64;
            com_lo[a] = com_lo[a].min(com[a]);
            com_hi[a] = com_hi[a].max(com[a]);
        }
    }
    let pp = |j: usize, a: usize| (hi[j][a] - lo[j][a]) * 1000.0;
    // Ring of surface local index j: 0 = tip, else 1 + (j-1)/sectors.
    let ring_of = |j: usize| if j == 0 { 0 } else { 1 + (j - 1) / sectors };
    println!("fixture={path} skin_scale={scale}");
    println!(
        "tip pp mm: [{:.1}, {:.1}, {:.1}]",
        pp(0, 0),
        pp(0, 1),
        pp(0, 2)
    );
    let mut surf_sum = [0.0; 3];
    for j in 0..n_surf {
        for a in 0..3 {
            surf_sum[a] += pp(j, a);
        }
    }
    let surf_mean = [
        surf_sum[0] / n_surf as f64,
        surf_sum[1] / n_surf as f64,
        surf_sum[2] / n_surf as f64,
    ];
    println!(
        "surface-mean pp mm: [{:.1}, {:.1}, {:.1}]",
        surf_mean[0], surf_mean[1], surf_mean[2]
    );
    for r in 0..rings {
        let members: Vec<usize> = (0..n_surf).filter(|&j| ring_of(j) == r).collect();
        let mean_y =
            members.iter().map(|&j| pp(j, 1)).sum::<f64>() / members.len().max(1) as f64;
        println!("ring {r} ({} nodes): mean pp_y = {mean_y:.1} mm", members.len());
    }
    println!(
        "CoM pp mm: [{:.1}, {:.1}, {:.1}]",
        (com_hi[0] - com_lo[0]) * 1000.0,
        (com_hi[1] - com_lo[1]) * 1000.0,
        (com_hi[2] - com_lo[2]) * 1000.0
    );
    if surf_mean[1] > 0.0 {
        println!(
            "participation tip_y / surface-mean_y = {:.2}",
            pp(0, 1) / surf_mean[1]
        );
    }
    if is_drop {
        let d = analyze_drop(&trace);
        println!(
            "drop readout: zeta={:?} freq={:?} peaks={}",
            d.zeta, d.freq_hz, d.peaks.len()
        );
    }
}
