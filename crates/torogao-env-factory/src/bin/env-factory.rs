//! `env-factory` — the by-hand surface of the environment/1
//! factory. A human edits the catalogue and level spec JSON by
//! hand, then runs the same gates the library runs:
//!
//!   env-factory assemble <catalogue.json> <level.json> [--out <record.txt>]
//!   env-factory walk     <catalogue.json> <level.json>
//!   env-factory verify   <record.txt>
//!
//! Exit codes: 0 = all gates pass / record verifies; 1 = a gate
//! failed or verification refused; 2 = the input itself was
//! refused (unparseable, unresolved, contradictory).

use std::process::ExitCode;
use torogao_env_factory::{Catalogue, LevelSpec, assemble, check_all, verify_record};

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))
}

fn print_gates(gates: &[torogao_env_factory::GateResult]) {
    for g in gates {
        println!("gate {} {}", g.gate, if g.pass { "PASS" } else { "FAIL" });
        for line in &g.evidence {
            println!("  {line}");
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: env-factory assemble|walk <catalogue.json> <level.json> [--out <record.txt>]\n       env-factory verify <record.txt>";
    if args.is_empty() {
        eprintln!("{usage}");
        return ExitCode::from(2);
    }
    match args[0].as_str() {
        "verify" => {
            if args.len() != 2 {
                eprintln!("{usage}");
                return ExitCode::from(2);
            }
            match read(&args[1]).and_then(|text| verify_record(&text).map_err(|r| r.to_string())) {
                Ok(hash) => {
                    println!("record verifies; freeze_sha256 {hash}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(1)
                }
            }
        }
        "assemble" | "walk" => {
            if args.len() < 3 {
                eprintln!("{usage}");
                return ExitCode::from(2);
            }
            let (cat_json, spec_json) = match (read(&args[1]), read(&args[2])) {
                (Ok(a), Ok(b)) => (a, b),
                (Err(e), _) | (_, Err(e)) => {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            };
            let catalogue = match Catalogue::load(&cat_json) {
                Ok(c) => c,
                Err(r) => {
                    eprintln!("{r}");
                    return ExitCode::from(2);
                }
            };
            let spec = match LevelSpec::load(&spec_json) {
                Ok(s) => s,
                Err(r) => {
                    eprintln!("{r}");
                    return ExitCode::from(2);
                }
            };
            let asm = match assemble(&spec, &catalogue) {
                Ok(a) => a,
                Err(r) => {
                    eprintln!("{r}");
                    return ExitCode::from(2);
                }
            };
            let gates = check_all(&spec, &asm);
            if args[0] == "walk" {
                for g in gates.iter().filter(|g| g.gate == "T-G1") {
                    println!("gate {} {}", g.gate, if g.pass { "PASS" } else { "FAIL" });
                    for line in &g.evidence {
                        println!("  {line}");
                    }
                }
            } else {
                print_gates(&gates);
                if let Some(path) = args
                    .iter()
                    .position(|a| a == "--out")
                    .and_then(|pos| args.get(pos + 1))
                {
                    let rec = torogao_env_factory::emit_record(&spec, &catalogue, &asm, &gates);
                    if let Err(e) = std::fs::write(path, &rec) {
                        eprintln!("cannot write {path}: {e}");
                        return ExitCode::from(2);
                    }
                    println!("record written to {path}");
                }
            }
            if torogao_env_factory::all_pass(&gates) {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        _ => {
            eprintln!("{usage}");
            ExitCode::from(2)
        }
    }
}
