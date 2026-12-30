//! Build-time geometry checks: tet volume sum vs the spec volume,
//! smallest spring rest, smallest tet. Run:
//!   cargo run -p torogao-bustphys --example volcheck -- reference.json
use std::process::exit;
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
    let spec = parse_spec(&text).unwrap_or_else(|e| {
        eprintln!("parse: {e}");
        exit(2);
    });
    let areola_frac = spec
        .features
        .as_ref()
        .map(|f| f.areola_radius_frac.v())
        .unwrap_or(0.35);
    for (bi, bspec) in spec.body.breasts.iter().enumerate() {
        let geom = build_breast(bspec, &spec.body.chest, areola_frac);
        let sum: f64 = geom.tet_volume0.iter().sum();
        let spec_ml = bspec.volume_ml.v();
        println!(
            "breast {bi}: nodes={} springs={} tets={} sum_tet_vol={:.1} mL spec={:.1} mL ratio={:.4}",
            geom.nodes.len(),
            geom.springs.len(),
            geom.tets.len(),
            sum * 1e6,
            spec_ml,
            sum * 1e6 / spec_ml
        );
        let (mi, ms) = geom
            .springs
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.rest.partial_cmp(&b.1.rest).unwrap())
            .unwrap();
        println!(
            "  min spring rest: idx={mi} rest={:.3e} a={} b={} (b==MAX: {})",
            ms.rest,
            ms.a,
            ms.b,
            ms.b == usize::MAX
        );
        let min_tet = geom
            .tet_volume0
            .iter()
            .fold(f64::INFINITY, |a, &v| a.min(v));
        let neg = geom.tet_volume0.iter().filter(|&&v| v <= 0.0).count();
        println!("  min tet vol={min_tet:.3e} nonpositive={neg}");
    }
}
