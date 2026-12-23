//! `lanhua-convert` — the offline corpus converter for the
//! lanhua-xuanlan clean-room build.
//!
//! Subcommands:
//!
//! - `convert --seat DIR --dict-dir DIR --out DIR [--expect FILE]
//!   [--translations FILE]`
//!   Ingest wolfparse's JSON, the cured Text corpus, and the
//!   extracted asset tree; emit `lanhua.bundle`, `lanhua.assets`,
//!   `manifest.json`, and `string-table.jsonl` into `--out`.
//!   `--translations` folds the consolidated B4 English table
//!   into the bundle's string entries (see `translations`).
//!   Deterministic: the same seat always produces byte-identical
//!   outputs.
//! - `verify --bundle FILE --assets FILE`
//!   Load a bundle through `lanhua-data`, run the dictionary
//!   validation, and hash-verify every packed asset.
//!
//! By code: this CLI is the scripted surface. By hand: the
//! manifest and string table are plain JSON artefacts, readable
//! without the game (DESIGN §7).

#![forbid(unsafe_code)]

mod assets;
mod convert;
mod extract;
mod ingest;
mod translations;

use std::path::PathBuf;

const USAGE: &str = "\
usage:
  lanhua-convert convert --seat DIR --dict-dir DIR --out DIR [--expect FILE] [--translations FILE]
  lanhua-convert verify --bundle FILE --assets FILE";

fn flag(args: &[String], name: &str) -> Result<PathBuf, String> {
    let pos = args
        .iter()
        .position(|a| a == name)
        .ok_or_else(|| format!("missing {name}\n{USAGE}"))?;
    args.get(pos + 1)
        .map(PathBuf::from)
        .ok_or_else(|| format!("{name} needs a value\n{USAGE}"))
}

fn opt_flag(args: &[String], name: &str) -> Option<PathBuf> {
    let pos = args.iter().position(|a| a == name)?;
    args.get(pos + 1).map(PathBuf::from)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("convert") => (|| {
            convert::run_convert(&convert::ConvertArgs {
                seat: flag(&args, "--seat")?,
                dict_dir: flag(&args, "--dict-dir")?,
                out: flag(&args, "--out")?,
                expect: opt_flag(&args, "--expect"),
                translations: opt_flag(&args, "--translations"),
            })
        })(),
        Some("verify") => {
            (|| convert::run_verify(&flag(&args, "--bundle")?, &flag(&args, "--assets")?))()
        }
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(summary) => println!("{summary}"),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}
