//! Stage 2d probe (throwaway diagnostic): the P4 garment
//! protocol's ratio under an in-memory skin k1/k2 scale, so the
//! Stage 2d record can state the P4 residual's before/after under
//! the probed channel without touching any fixture file. The
//! bare-side denominators are modeprobe's reference.json readouts
//! at the same scale (identical drive and body).
//!   cargo run -p torogao-bustphys --example p4probe -- [skin_scale]
use std::process::exit;
use torogao_bustphys::Sim;

fn main() {
    let scale: f64 = std::env::args()
        .nth(1)
        .map(|s| s.parse().expect("skin_scale is a number"))
        .unwrap_or(1.0);
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/");
    let raw = std::fs::read_to_string(format!("{dir}garment.json")).unwrap_or_else(|e| {
        eprintln!("read garment.json: {e}");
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
    let mut sim = Sim::new(&text).unwrap();
    let rec = sim.run();
    let b = &rec.breasts[0];
    println!(
        "garment skin_scale={scale}: tip pp mm = {:?}, pressure RMS = {:?} Pa",
        b.tip_pp_mm, b.pressure_rms_pa
    );
}
