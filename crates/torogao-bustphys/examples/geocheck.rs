//! Built-geometry readout for the shape family: per breast, the
//! footprint extents (lateral / up / down semi-axes), the dome
//! height, and the tet volume split dome vs surround, all measured
//! from the built node positions - the numbers the shape family's
//! proportions claim, checked against the build rather than the
//! solve. Run:
//!   cargo run -p torogao-bustphys --example geocheck -- reference.json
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
        // Dome nodes are the first per-breast lattice block: their
        // local extents are the footprint and height of record.
        let lat = &bspec.lattice;
        let per_shell = 1 + (lat.rings as usize - 1) * lat.sectors as usize;
        let n_dome = per_shell * lat.layers as usize;
        let (mut xmax, mut yup, mut ydn, mut zmax) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        for n in geom.nodes.iter().take(n_dome) {
            let lx = (n.pos[0] - geom.centre[0]).abs();
            let ly = n.pos[1] - geom.centre[1];
            let lz = n.pos[2] - geom.centre[2];
            xmax = xmax.max(lx);
            yup = yup.max(ly);
            ydn = ydn.max(-ly);
            zmax = zmax.max(lz);
        }
        let (mut v_dome, mut v_sur) = (0.0_f64, 0.0_f64);
        for (ti, v) in geom.tet_volume0.iter().enumerate() {
            if geom.tet_surround[ti] {
                v_sur += v;
            } else {
                v_dome += v;
            }
        }
        println!(
            "breast {bi}: rx={:.1} mm ry_up={:.1} mm ry_dn={:.1} mm h={:.1} mm \
             tet dome={:.1} mL surround={:.1} mL spec={:.1} mL",
            xmax * 1000.0,
            yup * 1000.0,
            ydn * 1000.0,
            zmax * 1000.0,
            v_dome * 1e6,
            v_sur * 1e6,
            bspec.volume_ml.v()
        );
    }
}
