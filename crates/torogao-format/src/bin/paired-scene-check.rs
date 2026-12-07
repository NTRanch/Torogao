//! `paired-scene-check` — the gate tool for
//! `torogao-paired-scene/1` documents (animation quality-gap
//! programme, Lane GA, G-A item A1).
//!
//! Usage:
//!   paired-scene-check <file>...
//!       Validate each file; print one line per file and exit
//!       non-zero if any file refuses.
//!   paired-scene-check --freeze <compiler> <band> <file>
//!       Freeze one working document (its embedded clips are
//!       frozen by the clip pipeline first) and print the
//!       frozen document's canonical text to stdout.
//!   paired-scene-check --canonical <file>
//!       Print the document's canonical form — the exact bytes
//!       the freeze hash covers.
//!   paired-scene-check --pin-gate <file> <instance>=<glb>...
//!       The pin gate (Lane F1): verify each rig artefact
//!       against the SHA-256 its instance names, then measure
//!       every declared pin from the artefacts alone. On a
//!       working document this is the author-time surface
//!       (bone existence + bind verification, refused by
//!       name); on a frozen document it is the admission gate
//!       (additionally the 2 mm post-freeze contact-drift
//!       ceiling, refused by name).
//!   paired-scene-check --help | -h
//!       Print the usage line to stdout and exit 0.
//!
//! The contact census (G-A item A2) is the companion tool
//! `tools/contact_census.py`, which measures a frozen scene
//! against its rig artefacts.

use std::process::ExitCode;

use std::collections::HashMap;

use torogao_format::motion_clip::canonical_bytes;
use torogao_format::paired_scene::{
    freeze_scene_document, validate_scene, validate_scene_document,
};
use torogao_format::pin_gate::{
    Rig, admission_refusal, artefact_sha256, bind_refusal, measure_pins,
};

const USAGE: &str = "usage: paired-scene-check [--freeze <compiler> <band> | --canonical | --pin-gate <instance>=<glb>...] <file>...";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.len() >= 4 && args[0] == "--freeze" {
        return freeze(&args[1], &args[2], &args[3]);
    }
    if args.len() >= 3 && args[0] == "--pin-gate" {
        return pin_gate(&args[1], &args[2..]);
    }
    if args.len() == 2 && args[0] == "--canonical" {
        return canonical(&args[1]);
    }
    if args.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for path in &args {
        match std::fs::read(path) {
            Ok(bytes) => match validate_scene(&bytes) {
                Ok(report) => {
                    let hash = report.freeze_sha256.as_deref().unwrap_or("-");
                    println!(
                        "OK {path} name={} instances={} contacts={} waivers={} pins={} freeze={hash}",
                        report.name,
                        report.instances.len(),
                        report.contacts.len(),
                        report.waivers,
                        report.pins.len()
                    );
                }
                Err(error) => {
                    println!("ERR {path} {error}");
                    failed = true;
                }
            },
            Err(error) => {
                println!("ERR {path} TG-SCENE-READ: {error}");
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

fn pin_gate(path: &str, rig_args: &[String]) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TG-SCENE-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let doc: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("ERR {path} TG-SCENE-NOT-JSON: {error}");
            return ExitCode::FAILURE;
        }
    };
    // The scene must validate under its own rules first — on
    // a frozen document this is where a tampered key refuses
    // (the embedded clip's freeze hash no longer reproduces).
    let report = match validate_scene_document(&doc) {
        Ok(report) => report,
        Err(error) => {
            println!("ERR {path} {error}");
            return ExitCode::FAILURE;
        }
    };
    if report.pins.is_empty() {
        println!(
            "ERR {path} TG-SCENE-PIN: scene declares no pins; the pin gate has nothing to measure"
        );
        return ExitCode::FAILURE;
    }
    // Resolve the rig artefacts the instances name, verifying
    // each against its declared artefact_sha256.
    let mut rigs: HashMap<String, Rig> = HashMap::new();
    for arg in rig_args {
        let Some((id, glb_path)) = arg.split_once('=') else {
            eprintln!("ERR {path} TG-SCENE-PIN-RIG: rig argument {arg:?} is not <instance>=<glb>");
            return ExitCode::FAILURE;
        };
        let glb_bytes = match std::fs::read(glb_path) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("ERR {path} TG-SCENE-READ: rig {id}: {error}");
                return ExitCode::FAILURE;
            }
        };
        let declared = doc["instances"]
            .as_array()
            .and_then(|list| {
                list.iter()
                    .find(|instance| instance["id"].as_str() == Some(id))
            })
            .and_then(|instance| instance["artefact_sha256"].as_str())
            .unwrap_or("");
        let actual = artefact_sha256(&glb_bytes);
        if actual != declared {
            println!(
                "ERR {path} TG-SCENE-PIN-RIG: rig {id} artefact sha256 {actual} does not match the scene's declared {declared}"
            );
            return ExitCode::FAILURE;
        }
        match Rig::from_glb(&glb_bytes) {
            Ok(rig) => {
                rigs.insert(id.to_string(), rig);
            }
            Err(error) => {
                println!("ERR {path} {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    let frozen = report.freeze_sha256.is_some();
    match measure_pins(&doc, &rigs) {
        Ok(measurements) => {
            let mut failed = false;
            for measurement in &measurements {
                println!(
                    "PIN {path} name={} bind_error_mm={:.4} max_drift_mm={:.4} mean_drift_mm={:.4}",
                    measurement.name,
                    measurement.bind_error_mm,
                    measurement.max_drift_mm,
                    measurement.mean_drift_mm
                );
                // Frozen: the admission gate (drift, then
                // bind). Working: author time (bind only —
                // drift is reported above, not yet gated).
                let refusal = if frozen {
                    admission_refusal(measurement)
                } else {
                    bind_refusal(measurement)
                };
                if let Some(error) = refusal {
                    println!("ERR {path} {error}");
                    failed = true;
                }
            }
            if failed {
                ExitCode::FAILURE
            } else if frozen {
                println!(
                    "OK {path} pin-gate frozen admission passed ({} pins)",
                    measurements.len()
                );
                ExitCode::SUCCESS
            } else {
                println!(
                    "OK {path} pin-gate author-time bind check passed ({} pins; scene not frozen, drift not gated)",
                    measurements.len()
                );
                ExitCode::SUCCESS
            }
        }
        Err(error) => {
            println!("ERR {path} {error}");
            ExitCode::FAILURE
        }
    }
}

fn canonical(path: &str) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TG-SCENE-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    match serde_json::from_slice::<serde_json::Value>(&bytes) {
        Ok(doc) => {
            println!("{}", canonical_bytes(&doc));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ERR {path} TG-SCENE-NOT-JSON: {error}");
            ExitCode::FAILURE
        }
    }
}

fn freeze(compiler: &str, band: &str, path: &str) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ERR {path} TG-SCENE-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let doc: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("ERR {path} TG-SCENE-NOT-JSON: {error}");
            return ExitCode::FAILURE;
        }
    };
    match freeze_scene_document(&doc, compiler, band) {
        Ok(frozen) => {
            println!("{}", torogao_format::jsonfmt::to_d_json(&frozen));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("ERR {path} {error}");
            ExitCode::FAILURE
        }
    }
}
