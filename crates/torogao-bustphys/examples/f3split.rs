//! F3 decomposition: run the gate's protocol under two single-cause
//! mutations of the milking fixture and print the height trend of
//! each, splitting the depletion-shrink failure into its wave and
//! supply-coupling parts.
//!   cargo run -p torogao-bustphys --example f3split
use torogao_bustphys::Sim;

fn fixture(name: &str) -> String {
    let path = format!("{}/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn mutate(text: &str, f: impl Fn(&mut serde_json::Value)) -> String {
    let mut v: serde_json::Value = serde_json::from_str(text).unwrap();
    f(&mut v);
    serde_json::to_string(&v).unwrap()
}

fn run(label: &str, text: &str) {
    let mut sim = Sim::new(text).unwrap();
    let mut fired = false;
    for _ in 0..30000 {
        sim.step();
        if sim.events().iter().any(|e| e.kind == "letdown") {
            fired = true;
            break;
        }
    }
    assert!(fired, "{label}: let-down never fired");
    let h_start = sim.surface_mean_height(0);
    for _ in 0..40000 {
        sim.step();
    }
    let st = sim.state();
    let h_end = sim.surface_mean_height(0);
    println!(
        "{label}: extracted {:.2} mL, supply {:.2} mL, height {h_start:.4} -> {h_end:.4} ({:+.1}%)",
        st.extracted_ml[0],
        st.supply_ml[0],
        100.0 * (h_end / h_start - 1.0)
    );
}

fn main() {
    let text = fixture("milking.json");
    // Wave off: the squeeze force is zero; the wave cycle (and with
    // it the flow window) still runs, so supply still drains.
    let no_wave = mutate(&text, |v| {
        v["features"]["milking"]["wave_amplitude_n"]["value"] = serde_json::json!(0.0);
    });
    run("wave-off   ", &no_wave);
    // Coupling off: supply drains but the volume baseline ignores it.
    let no_couple = mutate(&text, |v| {
        v["features"]["milking"]["lactation"]["volume_coupling"]["value"] =
            serde_json::json!(0.0);
    });
    run("couple-off ", &no_couple);
}
