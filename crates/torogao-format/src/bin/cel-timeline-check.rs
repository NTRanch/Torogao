//! `cel-timeline-check` — the gate tool for
//! `torogao-cel-timeline/1` documents (Pencil2D grill
//! build 2, NSFW leg).
//!
//! Usage:
//!   cel-timeline-check <file>...
//!       Validate each file; print one line per file and exit
//!       non-zero if any file refuses.
//!   cel-timeline-check --freeze <file>
//!       Freeze one working document and print the frozen
//!       document's canonical text to stdout.
//!   cel-timeline-check --canonical <file>
//!       Print the document's canonical form (the estate
//!       canonical writer over the document without its
//!       freeze block) — the exact bytes the freeze hash
//!       covers.
//!   cel-timeline-check --help | -h
//!       Print the usage line to stdout and exit 0.

use std::process::ExitCode;

use torogao_format::cel_timeline::{canonical_bytes, freeze_document, validate_bytes};

const USAGE: &str = "usage: cel-timeline-check [--freeze | --canonical] <file>...";

/// The name a result line prints for a path: its final
/// component only. Result lines are recorded into conversion
/// reports and compared across runs; an absolute or
/// run-root-relative path would leak the caller's working
/// tree into those bytes and break their determinism. A path
/// with no final component prints as given.
fn display_name(path: &str) -> &str {
    std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.len() == 2 && args[0] == "--freeze" {
        return freeze(&args[1]);
    }
    if args.len() == 2 && args[0] == "--canonical" {
        return canonical(&args[1]);
    }
    if !args.is_empty() && (args[0] == "--freeze" || args[0] == "--canonical") {
        // A flag with the wrong file count is a usage
        // error, never a file literally named `--freeze`.
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    if args.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for path in &args {
        let name = display_name(path);
        match std::fs::read(path) {
            Ok(bytes) => match validate_bytes(&bytes) {
                Ok(report) => {
                    let hash = report.freeze_sha256.as_deref().unwrap_or("-");
                    println!(
                        "OK {name} name={} tracks={} hold_keys={} camera_keys={} sound_clips={} freeze={hash}",
                        report.name,
                        report.tracks,
                        report.hold_keys,
                        report.camera_keys,
                        report.sound_clips
                    );
                }
                Err(error) => {
                    println!("ERR {name} {error}");
                    failed = true;
                }
            },
            Err(error) => {
                println!("ERR {name} TG-CEL-READ: {error}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn canonical(path: &str) -> ExitCode {
    let name = display_name(path);
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {name} TG-CEL-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    match serde_json::from_slice::<serde_json::Value>(&bytes) {
        Ok(doc) => {
            println!("{}", canonical_bytes(&doc));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ERR {name} TG-CEL-NOT-JSON: {error}");
            ExitCode::FAILURE
        }
    }
}

fn freeze(path: &str) -> ExitCode {
    let name = display_name(path);
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {name} TG-CEL-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let doc: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("ERR {name} TG-CEL-NOT-JSON: {error}");
            return ExitCode::FAILURE;
        }
    };
    match freeze_document(&doc) {
        Ok(frozen) => {
            println!("{}", torogao_format::jsonfmt::to_d_json(&frozen));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ERR {name} {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::display_name;

    #[test]
    fn display_name_is_the_basename_from_any_root() {
        // The determinism control: the same document reached
        // from two different run roots prints one name.
        assert_eq!(display_name("/run/a/timelines/x.json"), "x.json");
        assert_eq!(display_name("/other/root/x.json"), "x.json");
        assert_eq!(display_name("x.json"), "x.json");
        assert_eq!(display_name("timelines/x.json"), "x.json");
    }
}
