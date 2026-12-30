//! Hand surface for torogao-bustphys: run a spec, inspect its
//! parameter table, run the free-drop calibration, or validate a spec.
//! Dual usability is an acceptance criterion of the design: everything
//! the library does is reachable here by hand.

use std::process::ExitCode;
use torogao_bustphys::{Sim, freeze_hash, parse_spec};

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))
}

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  torogao-bustphys run <spec.json> [out.json]\n  torogao-bustphys inspect <spec.json>\n  torogao-bustphys drop-test <spec.json> [lift_mm]\n  torogao-bustphys validate <spec.json>"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        return usage();
    }
    let cmd = args[1].as_str();
    let path = args[2].as_str();
    let text = match read(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    match cmd {
        "validate" => match parse_spec(&text) {
            Ok(_) => {
                println!("OK hash={}", freeze_hash(&text).unwrap_or_default());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("invalid: {e}");
                ExitCode::FAILURE
            }
        },
        "inspect" => match parse_spec(&text) {
            Ok(spec) => {
                println!("spec hash: {}", freeze_hash(&text).unwrap_or_default());
                println!("{:<46} {:>12} {:>22}  class", "parameter", "value", "range");
                for (name, p) in spec.param_table() {
                    println!(
                        "{:<46} {:>12.6} [{:>9.4}, {:>9.4}]  {}",
                        name,
                        p.value,
                        p.range[0],
                        p.range[1],
                        p.class.as_str()
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("invalid: {e}");
                ExitCode::FAILURE
            }
        },
        "run" => match Sim::new(&text) {
            Ok(mut sim) => {
                let record = sim.run();
                let json = serde_json::to_string_pretty(&record).expect("record serializes");
                if let Some(out) = args.get(3) {
                    if let Err(e) = std::fs::write(out, &json) {
                        eprintln!("error: cannot write {out}: {e}");
                        return ExitCode::FAILURE;
                    }
                } else {
                    println!("{json}");
                }
                if record.finite {
                    ExitCode::SUCCESS
                } else {
                    eprintln!("warning: run went non-finite");
                    ExitCode::FAILURE
                }
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        },
        "drop-test" => {
            // Re-drive the spec as a drop test regardless of its own
            // drive section (the spec's body/features are untouched).
            let mut v: serde_json::Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("error: spec is not valid JSON: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let lift: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(30.0);
            v["drive"] = serde_json::json!({
                "kind": "drop_test",
                "lift_mm": { "value": lift, "range": [1.0, 100.0], "class": "assumption" }
            });
            let text2 = v.to_string();
            match Sim::new(&text2) {
                Ok(mut sim) => {
                    let record = sim.run();
                    match &record.drop {
                        Some(d) => {
                            println!(
                                "zeta: {}",
                                d.zeta
                                    .map(|z| format!("{z:.4}"))
                                    .unwrap_or_else(|| "n/a".into())
                            );
                            println!(
                                "freq_hz: {}",
                                d.freq_hz
                                    .map(|f| format!("{f:.3}"))
                                    .unwrap_or_else(|| "n/a".into())
                            );
                            println!("peaks: {}", d.peaks.len());
                            ExitCode::SUCCESS
                        }
                        None => {
                            eprintln!("error: no drop analysis in record");
                            ExitCode::FAILURE
                        }
                    }
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => usage(),
    }
}
