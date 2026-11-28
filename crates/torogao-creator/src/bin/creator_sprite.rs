//! Emit the E3 sprite set for a creator profile document.
//!
//! Usage: `creator-sprite <profile.json> <out-dir>`
//!
//! Fills the profile against the catalogue (refusals print
//! and exit 1), emits the sprite set, and writes
//! `still.png`, `idle-sheet.png`, `expression-sheet.png`
//! and `sidecar.json` into the output directory. A pure
//! function of the profile: same document, same bytes.

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: creator-sprite <profile.json> <out-dir>");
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
    let emission = match torogao_creator::sprite::emit_sprite(&record) {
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
    std::fs::write(out.join("still.png"), &emission.still_png).expect("write still");
    std::fs::write(out.join("idle-sheet.png"), &emission.idle_sheet_png)
        .expect("write idle sheet");
    std::fs::write(
        out.join("expression-sheet.png"),
        &emission.expression_sheet_png,
    )
    .expect("write expression sheet");
    std::fs::write(
        out.join("sidecar.json"),
        serde_json::to_string_pretty(&emission.sidecar).expect("sidecar json"),
    )
    .expect("write sidecar");
    println!("SPRITE {} record_sha256={}", record.id, record.sha256());
}
