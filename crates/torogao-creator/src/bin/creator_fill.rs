//! Fill a creator profile document into its canonical
//! record and write the record JSON.
//!
//! Usage: `creator-fill <profile.json> <record.json>`
//!
//! Refusals print and exit 1. The written record is the
//! canonical `torogao-character/1` document (with the
//! `torogao-creator/1` section) that every emitter and
//! the E1 bake consume.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: creator-fill <profile.json> <record.json>");
        std::process::exit(2);
    }
    let text = std::fs::read_to_string(&args[1]).expect("read profile");
    let raw: serde_json::Value = serde_json::from_str(&text).expect("parse profile");
    match torogao_creator::fill_profile(&raw) {
        Ok(record) => {
            std::fs::write(&args[2], record.canonical_bytes()).expect("write record");
            println!("RECORD {} sha256={}", record.id, record.sha256());
        }
        Err(problems) => {
            for p in &problems {
                eprintln!("REFUSED: {p}");
            }
            std::process::exit(1);
        }
    }
}
