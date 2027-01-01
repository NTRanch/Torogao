//! Stage 2d audit (throwaway diagnostic): compare the surface
//! skin springs' tributary areas as built (A = V_node / L_eff,
//! the tissue-column fix-up in lattice.rs) against the continuum
//! membrane cross-section the FEM's skin layer implies
//! (thickness x tributary width, tributary width estimated per
//! endpoint as the mean distance to that node's other surface
//! neighbours). If the built areas are already at or above the
//! membrane areas, the lattice skin is not under-represented
//! in-plane and stiffness cannot be the missing channel.
//!   cargo run -p torogao-bustphys --example skinarea
use torogao_bustphys::lattice::{Law, build_breast};
use torogao_bustphys::spec::parse_spec;

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn main() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/");
    let raw = std::fs::read_to_string(format!("{dir}drop.json")).unwrap();
    let spec = parse_spec(&raw).unwrap();
    let bspec = &spec.body.breasts[0];
    let areola_frac = spec
        .features
        .as_ref()
        .map(|f| f.areola_radius_frac.v())
        .unwrap_or(0.35);
    let g = build_breast(bspec, &spec.body.chest, areola_frac);
    let t = bspec.skin.thickness_m.v();
    let surf: std::collections::BTreeSet<usize> = g.surface.iter().copied().collect();
    // Per-surface-node mean neighbour spacing (surface springs only).
    let mut spacing: std::collections::BTreeMap<usize, Vec<f64>> = Default::default();
    for s in &g.springs {
        if s.law == Law::Skin && surf.contains(&s.a) && surf.contains(&s.b) {
            let d = dist(g.nodes[s.a].pos, g.nodes[s.b].pos);
            spacing.entry(s.a).or_default().push(d);
            spacing.entry(s.b).or_default().push(d);
        }
    }
    let mean_spacing = |i: usize| -> f64 {
        let v = &spacing[&i];
        v.iter().sum::<f64>() / v.len() as f64
    };
    let mut ratios: Vec<f64> = Vec::new();
    let (mut n_grid, mut n_fold) = (0usize, 0usize);
    for s in &g.springs {
        if s.law != Law::Skin {
            continue;
        }
        if surf.contains(&s.a) && surf.contains(&s.b) {
            n_grid += 1;
            let w = 0.5 * (mean_spacing(s.a) + mean_spacing(s.b));
            let a_membrane = t * w;
            ratios.push(s.area / a_membrane);
        } else {
            n_fold += 1;
        }
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = ratios.len();
    println!(
        "surface grid skin springs: {n_grid}, fold/other skin springs: {n_fold}, thickness {t} m"
    );
    println!(
        "A_built / A_membrane: min {:.2}, median {:.2}, max {:.2}",
        ratios[0],
        ratios[n / 2],
        ratios[n - 1]
    );
}
