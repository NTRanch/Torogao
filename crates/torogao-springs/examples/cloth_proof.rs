//! AP-05 proof-clip emitter: runs the collided and
//! collider-free proof scenes and writes the freeze-hashed
//! curve document (the proof clip) as JSON to argv[1].
use torogao_springs::cloth::{ClothPreset, GarmentKind, GarmentSpec, run_cloth_proof};

fn main() {
    let out_path = std::env::args()
        .nth(1)
        .expect("usage: cloth_proof <out.json>");
    let spec = GarmentSpec {
        name: "proof_skirt".to_string(),
        kind: GarmentKind::Skirt,
        anchor_joint: "Hips".to_string(),
        radial_chains: 12,
        segments: 4,
        top_radius_m: 0.16,
        bottom_radius_m: 0.34,
        length_m: 0.55,
        preset: ClothPreset::CottonMid,
    };
    let (collided, series) = run_cloth_proof(&spec, true).expect("collided proof");
    let (free, free_series) = run_cloth_proof(&spec, false).expect("free proof");
    let frames: Vec<serde_json::Value> = series
        .iter()
        .zip(free_series.iter())
        .enumerate()
        .map(|(i, (p, f))| {
            serde_json::json!({
                "frame": i,
                "hem_front_collided": p,
                "hem_front_free": f,
            })
        })
        .collect();
    let doc = serde_json::json!({
        "format": "torogao-cloth-proof/1",
        "class": "construction",
        "garment_freeze_hash": spec.freeze_hash(),
        "garment": serde_json::from_str::<serde_json::Value>(&spec.to_json()).expect("spec json"),
        "rate_hz": 60,
        "frames_count": series.len(),
        "collided": {
            "colliders": collided.colliders,
            "peak_correlation": collided.peak_correlation,
            "lag_ms": collided.lag_ms,
            "amplitude_ratio": collided.amplitude_ratio,
            "settle_tail_max_m": collided.settle_tail_max_m,
            "series_freeze_hash": collided.series_freeze_hash,
        },
        "collider_free_control": {
            "colliders": free.colliders,
            "peak_correlation": free.peak_correlation,
            "lag_ms": free.lag_ms,
            "amplitude_ratio": free.amplitude_ratio,
            "settle_tail_max_m": free.settle_tail_max_m,
            "series_freeze_hash": free.series_freeze_hash,
        },
        "frames": frames,
    });
    std::fs::write(
        &out_path,
        serde_json::to_string_pretty(&doc).expect("serialise") + "\n",
    )
    .expect("write");
    println!(
        "collided: r={:.4} lag_ms={:.1} amp={:.4} settle={:.5} hash={}",
        collided.peak_correlation,
        collided.lag_ms,
        collided.amplitude_ratio,
        collided.settle_tail_max_m,
        collided.series_freeze_hash
    );
    println!(
        "free:     r={:.4} lag_ms={:.1} amp={:.4} settle={:.5} hash={}",
        free.peak_correlation,
        free.lag_ms,
        free.amplitude_ratio,
        free.settle_tail_max_m,
        free.series_freeze_hash
    );
}
