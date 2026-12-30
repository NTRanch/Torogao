//! P4 diagnosis: garment vs ablated contact, full precision.
//!   cargo run -p torogao-bustphys --example p4check
use torogao_bustphys::Sim;

fn fixture(name: &str) -> String {
    let path = format!("{}/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn main() {
    let gtext = fixture("garment.json");
    let mut v: serde_json::Value = serde_json::from_str(&gtext).unwrap();
    v["garment"]["contact_stiffness_n_m"]["value"] = serde_json::json!(0.0);
    v["garment"]["contact_damping"]["value"] = serde_json::json!(0.0);
    let ablated = serde_json::to_string(&v).unwrap();

    for (name, text) in [("garment", gtext.clone()), ("ablated", ablated)] {
        let mut sim = Sim::new(&text).unwrap();
        let rec = sim.run();
        let b = &rec.breasts[0];
        println!(
            "{name}: tip_pp = [{:.4}, {:.4}, {:.4}] mm, pressure = {:?}",
            b.tip_pp_mm[0], b.tip_pp_mm[1], b.tip_pp_mm[2], b.pressure_rms_pa
        );
    }
}
