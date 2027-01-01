//! `cel-timeline-eval` — the evaluation tool for
//! `torogao-cel-timeline/1` documents (Pencil2D grill
//! build 2, NSFW leg).
//!
//! Usage:
//!   cel-timeline-eval <file> <frame>
//!       Print the compiled state of one frame as canonical
//!       JSON.
//!   cel-timeline-eval --render <file>
//!       Print the render digest: the lowercase hex SHA-256
//!       of the document's rendered bytes over its range,
//!       with the frame count. Two runs over one document
//!       print the same digest (the double-render gate).
//!   cel-timeline-eval --help | -h
//!       Print the usage line to stdout and exit 0.

use std::process::ExitCode;

use sha2::{Digest, Sha256};
use torogao_format::cel_timeline::{parse_document, render_bytes, render_frame};

const USAGE: &str = "usage: cel-timeline-eval [--render] <file> [frame]";

/// The name a result line prints for a path: its final
/// component only (see `cel-timeline-check`).
fn display_name(path: &str) -> &str {
    std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

fn load(path: &str) -> Result<torogao_format::cel_timeline::CelTimeline, ExitCode> {
    let name = display_name(path);
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {name} TG-CEL-READ: {error}");
            return Err(ExitCode::FAILURE);
        }
    };
    let doc: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("ERR {name} TG-CEL-NOT-JSON: {error}");
            return Err(ExitCode::FAILURE);
        }
    };
    match parse_document(&doc) {
        Ok(timeline) => Ok(timeline),
        Err(error) => {
            eprintln!("ERR {name} {error}");
            Err(ExitCode::FAILURE)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.len() == 2 && args[0] == "--render" {
        let timeline = match load(&args[1]) {
            Ok(timeline) => timeline,
            Err(code) => return code,
        };
        let bytes = render_bytes(&timeline);
        let digest = Sha256::digest(bytes.as_bytes());
        let mut hex = String::with_capacity(64);
        for byte in digest {
            hex.push_str(&format!("{byte:02x}"));
        }
        let frames = timeline.range.1 - timeline.range.0 + 1;
        println!(
            "RENDER {} frames={frames} sha256={hex}",
            display_name(&args[1])
        );
        return ExitCode::SUCCESS;
    }
    if args.len() == 2 {
        let timeline = match load(&args[0]) {
            Ok(timeline) => timeline,
            Err(code) => return code,
        };
        let frame: i64 = match args[1].parse() {
            Ok(frame) => frame,
            Err(_) => {
                eprintln!("ERR frame {:?} is not an integer", args[1]);
                return ExitCode::from(2);
            }
        };
        println!(
            "{}",
            torogao_format::jsonfmt::to_d_json(&render_frame(&timeline, frame))
        );
        return ExitCode::SUCCESS;
    }
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use super::display_name;

    #[test]
    fn display_name_is_the_basename_from_any_root() {
        assert_eq!(display_name("/run/a/timelines/x.json"), "x.json");
        assert_eq!(display_name("x.json"), "x.json");
    }
}
