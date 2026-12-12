//! `clip-export` — the H4 gate tool for `motion-clip/2`
//! exporters (animation-gap census G-8).
//!
//! Usage:
//!   clip-export gltf <clip> <skeleton> <out.glb> <report.json>
//!       Export to GLB with animations; write the loss report.
//!       The artefact is round-trip verified before it is
//!       written: an export whose measured loss does not
//!       reconcile with its report is refused, not shipped.
//!   clip-export unity <clip> <skeleton> <out.json> <report.json>
//!       Export to the torogao-unity-humanoid/1 muscle-curve
//!       document; same round-trip gate.
//!   clip-export verify-gltf <clip> <skeleton> <in.glb> <report.json>
//!   clip-export verify-unity <clip> <skeleton> <in.json> <report.json>
//!       Re-run the round-trip gate on an existing artefact +
//!       report pair; print the measured per-channel deltas.

use std::process::ExitCode;

use torogao_format::clip_export::{
    export_gltf, export_unity_humanoid, parse_skeleton, verify_gltf, verify_unity_humanoid,
    LossReport,
};

fn read(path: &str) -> Result<Vec<u8>, ExitCode> {
    std::fs::read(path).map_err(|error| {
        eprintln!("ERR {path} TG-EXPORT-READ: {error}");
        ExitCode::FAILURE
    })
}

fn load_report(path: &str) -> Result<LossReport, ExitCode> {
    let bytes = read(path)?;
    serde_json::from_slice(&bytes).map_err(|error| {
        eprintln!("ERR {path} TG-EXPORT-REPORT-JSON: {error}");
        ExitCode::FAILURE
    })
}

fn print_measured(measured: &[((String, String, String), f64)]) {
    for ((kind, name, property), delta) in measured {
        println!("MEASURED {kind} {name} {property} max_delta={delta:.6e}");
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 5 {
        eprintln!(
            "usage: clip-export <gltf|unity|verify-gltf|verify-unity> <clip> <skeleton> <artefact> <report.json>"
        );
        return ExitCode::from(2);
    }
    let (mode, clip_path, skeleton_path, artefact_path, report_path) =
        (&args[0], &args[1], &args[2], &args[3], &args[4]);
    let clip = match read(clip_path) {
        Ok(bytes) => bytes,
        Err(code) => return code,
    };
    let skeleton = match read(skeleton_path).and_then(|bytes| {
        parse_skeleton(&bytes).map_err(|error| {
            eprintln!("ERR {skeleton_path} {error}");
            ExitCode::FAILURE
        })
    }) {
        Ok(skeleton) => skeleton,
        Err(code) => return code,
    };

    match mode.as_str() {
        "gltf" => match export_gltf(&clip, &skeleton) {
            Ok(export) => match verify_gltf(&clip, &skeleton, &export.glb, &export.report) {
                Ok(measured) => {
                    if let Err(error) = std::fs::write(artefact_path, &export.glb) {
                        eprintln!("ERR {artefact_path} TG-EXPORT-WRITE: {error}");
                        return ExitCode::FAILURE;
                    }
                    let report_json = serde_json::to_string_pretty(&export.report)
                        .expect("loss report serialises");
                    if let Err(error) = std::fs::write(report_path, report_json) {
                        eprintln!("ERR {report_path} TG-EXPORT-WRITE: {error}");
                        return ExitCode::FAILURE;
                    }
                    println!(
                        "EXPORT-OK gltf clip={} exported={} dropped={} artefact={} report={}",
                        export.report.clip,
                        export.report.exported_channels,
                        export.report.dropped_channels,
                        artefact_path,
                        report_path
                    );
                    print_measured(&measured);
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("ERR round-trip gate: {error}");
                    ExitCode::FAILURE
                }
            },
            Err(error) => {
                eprintln!("ERR {clip_path} {error}");
                ExitCode::FAILURE
            }
        },
        "unity" => match export_unity_humanoid(&clip, &skeleton) {
            Ok(export) => {
                match verify_unity_humanoid(&clip, &skeleton, &export.document, &export.report) {
                    Ok(measured) => {
                        let doc_json = serde_json::to_string_pretty(&export.document)
                            .expect("unity document serialises");
                        if let Err(error) = std::fs::write(artefact_path, doc_json) {
                            eprintln!("ERR {artefact_path} TG-EXPORT-WRITE: {error}");
                            return ExitCode::FAILURE;
                        }
                        let report_json = serde_json::to_string_pretty(&export.report)
                            .expect("loss report serialises");
                        if let Err(error) = std::fs::write(report_path, report_json) {
                            eprintln!("ERR {report_path} TG-EXPORT-WRITE: {error}");
                            return ExitCode::FAILURE;
                        }
                        println!(
                            "EXPORT-OK unity-humanoid clip={} exported={} dropped={} artefact={} report={}",
                            export.report.clip,
                            export.report.exported_channels,
                            export.report.dropped_channels,
                            artefact_path,
                            report_path
                        );
                        print_measured(&measured);
                        ExitCode::SUCCESS
                    }
                    Err(error) => {
                        eprintln!("ERR round-trip gate: {error}");
                        ExitCode::FAILURE
                    }
                }
            }
            Err(error) => {
                eprintln!("ERR {clip_path} {error}");
                ExitCode::FAILURE
            }
        },
        "verify-gltf" => {
            let glb = match read(artefact_path) {
                Ok(bytes) => bytes,
                Err(code) => return code,
            };
            let report = match load_report(report_path) {
                Ok(report) => report,
                Err(code) => return code,
            };
            match verify_gltf(&clip, &skeleton, &glb, &report) {
                Ok(measured) => {
                    println!("VERIFY-OK gltf channels={}", measured.len());
                    print_measured(&measured);
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("ERR verify-gltf: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        "verify-unity" => {
            let doc_bytes = match read(artefact_path) {
                Ok(bytes) => bytes,
                Err(code) => return code,
            };
            let document: serde_json::Value = match serde_json::from_slice(&doc_bytes) {
                Ok(value) => value,
                Err(error) => {
                    eprintln!("ERR {artefact_path} TG-EXPORT-UNITY-JSON: {error}");
                    return ExitCode::FAILURE;
                }
            };
            let report = match load_report(report_path) {
                Ok(report) => report,
                Err(code) => return code,
            };
            match verify_unity_humanoid(&clip, &skeleton, &document, &report) {
                Ok(measured) => {
                    println!("VERIFY-OK unity-humanoid channels={}", measured.len());
                    print_measured(&measured);
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("ERR verify-unity: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        other => {
            eprintln!("ERR unknown mode {other:?}");
            ExitCode::from(2)
        }
    }
}
