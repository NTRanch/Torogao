//! `motion-clip-freeze` — the freeze compiler for assembled
//! motion clips (F6 motion-matching lane, 2026-12-06).
//!
//! `motion-clip-check --freeze` prints a frozen document to
//! stdout for gate inspection; an authoring pipeline that emits
//! assemblies (the deterministic motion matcher's exporter) needs
//! the same freeze as a named compiler act that writes the frozen
//! artefact to a file. This bin is that act: it routes a working
//! `torogao-motion-clip/2` document through
//! `torogao_format::motion_clip::freeze_document` (the freeze hash
//! + validation machinery `motion-clip-check` enforces) and writes
//!   the frozen document, in the estate D-JSON form, to the output
//!   path. The frozen document validates under `motion-clip-check`;
//!   altering any key after the freeze refuses with
//!   TG-CLIP-FREEZE-MISMATCH.
//!
//! Usage:
//!   motion-clip-freeze <compiler> <band> <input> <output>
//!   motion-clip-freeze --help | -h

use std::process::ExitCode;

use torogao_format::motion_clip::freeze_document;

const USAGE: &str = "usage: motion-clip-freeze <compiler> <band> <input> <output>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.len() != 4 {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let (compiler, band, input, output) = (&args[0], &args[1], &args[2], &args[3]);
    let bytes = match std::fs::read(input) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {input} TG-CLIP-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let doc: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("ERR {input} TG-CLIP-NOT-JSON: {error}");
            return ExitCode::FAILURE;
        }
    };
    match freeze_document(&doc, compiler, band) {
        Ok(frozen) => {
            let text = torogao_format::jsonfmt::to_d_json(&frozen);
            match std::fs::write(output, text) {
                Ok(()) => {
                    let hash = frozen
                        .get("freeze")
                        .and_then(|freeze| freeze.get("sha256"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("-");
                    println!("FROZEN {output} freeze={hash}");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("ERR {output} TG-CLIP-WRITE: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Err(error) => {
            eprintln!("ERR {input} {error}");
            ExitCode::FAILURE
        }
    }
}
