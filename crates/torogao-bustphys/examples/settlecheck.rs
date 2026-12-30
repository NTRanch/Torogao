//! Settled-shape error field: design vs gravity-settled positions,
//! grouped by shell. Run:
//!   cargo run -p torogao-bustphys --example settlecheck -- reference.json
use std::process::exit;
use torogao_bustphys::Sim;
use torogao_bustphys::lattice::build_breast;
use torogao_bustphys::spec::parse_spec;

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "reference.json".into());
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/");
    let text = std::fs::read_to_string(format!("{dir}{path}")).unwrap_or_else(|e| {
        eprintln!("read {path}: {e}");
        exit(2);
    });
    let spec = parse_spec(&text).unwrap();
    let areola_frac = spec
        .features
        .as_ref()
        .map(|f| f.areola_radius_frac.v())
        .unwrap_or(0.35);
    let sim = Sim::new(&text).unwrap();
    let lat = &spec.body.breasts[0].lattice;
    let (sectors, rings, layers) = (
        lat.sectors as usize,
        lat.rings as usize,
        lat.layers as usize,
    );
    let per_shell = 1 + (rings - 1) * sectors;
    let geom = build_breast(&spec.body.breasts[0], &spec.body.chest, areola_frac);
    let settled = sim.debug_node_positions(0);
    for shell in 0..layers {
        let (mut mx, mut my, mut mz, mut n) = (0.0, 0.0, 0.0, 0.0);
        let mut worst = 0.0f64;
        for ni in (shell * per_shell)..((shell + 1) * per_shell) {
            let d = geom.nodes[ni].pos;
            let s = settled[ni];
            mx += s[0] - d[0];
            my += s[1] - d[1];
            mz += s[2] - d[2];
            n += 1.0;
            worst = worst.max(
                ((s[0] - d[0]).powi(2) + (s[1] - d[1]).powi(2) + (s[2] - d[2]).powi(2)).sqrt(),
            );
        }
        println!(
            "shell {shell}: mean err = [{:.1}, {:.1}, {:.1}] mm, worst {:.1} mm",
            mx / n * 1000.0,
            my / n * 1000.0,
            mz / n * 1000.0,
            worst * 1000.0
        );
    }
    // Tet volume change at the settled state.
    {
        let tv = |t: &[usize; 4], pos: &[[f64; 3]]| -> f64 {
            let (a, b, c, d) = (pos[t[0]], pos[t[1]], pos[t[2]], pos[t[3]]);
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let w = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
            (u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0])
                + u[2] * (v[0] * w[1] - v[1] * w[0]))
                / 6.0
        };
        let design_pos: Vec<[f64; 3]> = geom.nodes.iter().map(|n| n.pos).collect();
        let (mut sum0, mut sum1) = (0.0, 0.0);
        let (mut jmin, mut jmax, mut neg) = (f64::INFINITY, 0.0f64, 0u32);
        for (ti, t) in geom.tets.iter().enumerate() {
            let v0 = tv(t, &design_pos);
            let v1 = tv(t, &settled);
            sum0 += v0;
            sum1 += v1;
            let j = v1 / geom.tet_volume0[ti];
            jmin = jmin.min(j);
            jmax = jmax.max(j);
            if v1 < 0.0 {
                neg += 1;
            }
        }
        println!(
            "tets: design vol {:.1} mL, settled vol {:.1} mL (ratio {:.4}), J range [{:.3}, {:.3}], inverted {}",
            sum0 * 1e6,
            sum1 * 1e6,
            sum1 / sum0,
            jmin,
            jmax,
            neg
        );
    }
    {
        let t = geom.tets[51];
        println!("tet 51 nodes {t:?}:");
        for &ni in t.iter() {
            println!("  node {ni}: design {:?}", geom.nodes[ni].pos);
        }
    }
    // Per-class spring stretch at the settled state.
    let shell_of = |ni: usize| ni / per_shell;
    let ring_of = |ni: usize| -> usize {
        let local = ni % per_shell;
        if local == 0 {
            0
        } else {
            1 + (local - 1) / sectors
        }
    };
    let mut classes: Vec<(&str, f64, f64, u32)> = Vec::new();
    let mut push = |name: &'static str, lam: f64| {
        if let Some(c) = classes.iter_mut().find(|c| c.0 == name) {
            c.1 += lam;
            c.2 = c.2.max(lam);
            c.3 += 1;
        } else {
            classes.push((name, lam, lam, 1));
        }
    };
    for s in geom.springs.iter() {
        if s.b == usize::MAX {
            let d = ((settled[s.a][0] - geom.nodes[s.a].anchor.unwrap()[0]).powi(2)
                + (settled[s.a][1] - geom.nodes[s.a].anchor.unwrap()[1]).powi(2)
                + (settled[s.a][2] - geom.nodes[s.a].anchor.unwrap()[2]).powi(2))
            .sqrt();
            push("anchor (abs disp, mm)", d * 1000.0);
            continue;
        }
        let len = ((settled[s.a][0] - settled[s.b][0]).powi(2)
            + (settled[s.a][1] - settled[s.b][1]).powi(2)
            + (settled[s.a][2] - settled[s.b][2]).powi(2))
        .sqrt();
        let lam = len / s.rest;
        let name = if shell_of(s.a) != shell_of(s.b) {
            if ring_of(s.a) == ring_of(s.b) {
                "inter-shell vertical"
            } else {
                "inter-shell diagonal"
            }
        } else if ring_of(s.a) == ring_of(s.b) {
            "in-shell ring"
        } else {
            "in-shell radial/diag"
        };
        push(name, lam);
    }
    for (name, sum, max, count) in classes {
        if name.starts_with("anchor") {
            println!(
                "{name}: mean {:.1}, max {:.1} (n={count})",
                sum / count as f64,
                max
            );
        } else {
            println!(
                "{name}: mean lambda {:.3}, max {:.3} (n={count})",
                sum / count as f64,
                max
            );
        }
    }
}
