//! Emit the E2 Live2D-style puppet (INP1) for a creator
//! profile document.
//!
//! Usage: `creator-live2d <profile.json> <out-dir>`
//!
//! Writes `puppet.inx` and `sidecar.json`. The emission
//! self-validates through the evaluator's own loader
//! before anything is written.

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: creator-live2d <profile.json> <out-dir>");
        std::process::exit(2);
    }
    let text = std::fs::read_to_string(&args[1]).expect("read profile");
    let raw: serde_json::Value = serde_json::from_str(&text).expect("parse profile");
    let record = match torogao_creator::fill_profile(&raw) {
        Ok(record) => record,
        Err(problems) => {
            for p in &problems {
                eprintln!("REFUSED: {p}");
            }
            std::process::exit(1);
        }
    };
    let emission = match torogao_creator::live2d::emit_live2d(&record) {
        Ok(emission) => emission,
        Err(problems) => {
            for p in &problems {
                eprintln!("REFUSED: {p}");
            }
            std::process::exit(1);
        }
    };
    let out = PathBuf::from(&args[2]);
    std::fs::create_dir_all(&out).expect("create out dir");
    std::fs::write(out.join("puppet.inx"), &emission.inx).expect("write puppet");
    std::fs::write(
        out.join("sidecar.json"),
        serde_json::to_string_pretty(&emission.sidecar).expect("sidecar json"),
    )
    .expect("write sidecar");
    println!(
        "LIVE2D {} parts={} params={} bindings={}",
        record.id, emission.parts, emission.params, emission.bindings
    );
}
