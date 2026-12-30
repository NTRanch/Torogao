//! F3 diagnosis: step the milking fixture and print arousal, the
//! let-down state and any events every 2 s of sim time.
//!   cargo run -p torogao-bustphys --example f3check
use torogao_bustphys::Sim;

fn fixture(name: &str) -> String {
    let path = format!("{}/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn main() {
    let text = fixture("milking.json");
    let mut sim = Sim::new(&text).unwrap();
    let mut last = 0.0;
    for _ in 0..30000 {
        sim.step();
        let st = sim.state();
        if st.time_s - last >= 2.0 {
            last = st.time_s;
            println!(
                "t={:.1} arousal={:.3} supply={:.2} extracted={:.2} events={}",
                st.time_s,
                st.arousal[0],
                st.supply_ml[0],
                st.extracted_ml[0],
                sim.events().len()
            );
        }
    }
    for e in sim.events() {
        println!("event: {} at {:.2} s", e.kind, e.time_s);
    }
}
