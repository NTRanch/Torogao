//! `motion-clip-check` — the gate tool for
//! `torogao-motion-clip/2` documents (hand-animation programme
//! Rung H0).
//!
//! Usage:
//!   motion-clip-check <file>...
//!       Validate each file; print one line per file and exit
//!       non-zero if any file refuses.
//!   motion-clip-check --freeze <compiler> <band> <file>
//!       Freeze one working document and print the frozen
//!       document's canonical text to stdout.
//!   motion-clip-check --canonical <file>
//!       Print the document's canonical form (the estate
//!       canonical writer over the document without its
//!       freeze block) — the exact bytes the freeze hash
//!       covers.
//!   motion-clip-check --admitted <registry-file> <file>...
//!       Playback admission: validate each file against the
//!       admitted-clips registry (its own version is the
//!       required version); print one line per file and exit
//!       non-zero if any clip is refused — the refusal names
//!       the clip and the registry version.
//!   motion-clip-check --help | -h
//!       Print the usage line to stdout and exit 0.

use std::process::ExitCode;

use torogao_format::clip_registry::{admit_for_playback, parse_registry};
use torogao_format::motion_clip::{canonical_bytes, freeze_document, validate_clip};

const USAGE: &str = "usage: motion-clip-check [--freeze <compiler> <band> | --canonical | --admitted <registry>] <file>...";

/// The name a result line prints for a path: its final
/// component only. Result lines are recorded into conversion
/// reports and compared across runs; an absolute or
/// run-root-relative path would leak the caller's working
/// tree into those bytes and break their determinism (the
/// leak of record: the animation rung's finding 7). A path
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
    if args.len() >= 4 && args[0] == "--freeze" {
        return freeze(&args[1], &args[2], &args[3]);
    }
    if args.len() == 2 && args[0] == "--canonical" {
        return canonical(&args[1]);
    }
    if args.len() >= 3 && args[0] == "--admitted" {
        return admitted(&args[1], &args[2..]);
    }
    if args.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for path in &args {
        let name = display_name(path);
        match std::fs::read(path) {
            Ok(bytes) => match validate_clip(&bytes) {
                Ok(report) => {
                    let hash = report.freeze_sha256.as_deref().unwrap_or("-");
                    println!(
                        "OK {name} name={} channels={} keys={} freeze={hash}",
                        report.name, report.channels, report.keys
                    );
                }
                Err(error) => {
                    println!("ERR {name} {error}");
                    failed = true;
                }
            },
            Err(error) => {
                println!("ERR {name} TG-CLIP-READ: {error}");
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
            eprintln!("ERR {name} TG-CLIP-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    match serde_json::from_slice::<serde_json::Value>(&bytes) {
        Ok(doc) => {
            println!("{}", canonical_bytes(&doc));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ERR {name} TG-CLIP-NOT-JSON: {error}");
            ExitCode::FAILURE
        }
    }
}

fn admitted(registry_path: &str, paths: &[String]) -> ExitCode {
    let registry_name = display_name(registry_path);
    let registry_bytes = match std::fs::read(registry_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {registry_name} TG-REGISTRY-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let registry = match parse_registry(&registry_bytes) {
        Ok(registry) => registry,
        Err(error) => {
            eprintln!("ERR {registry_name} {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = false;
    for path in paths {
        let name = display_name(path);
        match std::fs::read(path) {
            Ok(bytes) => match admit_for_playback(&bytes, &registry, registry.version) {
                Ok(report) => {
                    println!(
                        "ADMITTED {name} name={} registry={} version={}",
                        report.name, registry.registry, registry.version
                    );
                }
                Err(error) => {
                    println!("REFUSED {name} {error}");
                    failed = true;
                }
            },
            Err(error) => {
                println!("ERR {name} TG-CLIP-READ: {error}");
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

fn freeze(compiler: &str, band: &str, path: &str) -> ExitCode {
    let name = display_name(path);
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {name} TG-CLIP-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let doc: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("ERR {name} TG-CLIP-NOT-JSON: {error}");
            return ExitCode::FAILURE;
        }
    };
    match freeze_document(&doc, compiler, band) {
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
        // The determinism control: the same clip reached from
        // two different run roots prints one name.
        assert_eq!(display_name("/run/a/clips/x.json"), "x.json");
        assert_eq!(display_name("/other/root/x.json"), "x.json");
        assert_eq!(display_name("x.json"), "x.json");
        assert_eq!(display_name("clips/x.json"), "x.json");
    }
}
