//! puppet_contract — the puppet-build no-regression gate CLI.
//!
//! Usage:
//!   puppet_contract emit <model.inx>
//!       Print the model's contract manifest as JSON. Register the
//!       output when a build is accepted; it becomes the baseline
//!       the next build is gated against.
//!   puppet_contract check <registered.json> <model.inx>
//!       Emit the new build's manifest and diff it against the
//!       registered one. Prints one line per refusal (a part, axis,
//!       gesture, or physics output present in the registered build
//!       and absent now). Exit 0 = pass, 1 = refusals, 2 = usage or
//!       load error (message on stderr).
//!
//! The gate is the estate's M6 contract gate (image-to-Live2D
//! evaluation, Owner ruling 2026-12-15): a rebuild that silently
//! loses a part, an axis, a gesture, or a physics output refuses
//! BY NAME instead of shipping the loss.

#![forbid(unsafe_code)]

use std::io::Read;
use std::process::ExitCode;

use torogao_rig::contract::{
    ContractManifest, MANIFEST_BYTES_MAX, check_contract, contract_manifest,
};
use torogao_rig::inp::load_inp;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("puppet_contract: {message}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    match args {
        [verb, model] if verb == "emit" => {
            let puppet = load_model(model)?;
            let manifest = contract_manifest(&puppet);
            let json = manifest.to_json().map_err(|e| e.to_string())?;
            println!("{json}");
            Ok(ExitCode::SUCCESS)
        }
        [verb, registered, model] if verb == "check" => {
            let baseline = load_manifest(registered)?;
            let puppet = load_model(model)?;
            let new = contract_manifest(&puppet);
            let refusals = check_contract(&baseline, &new);
            if refusals.is_empty() {
                println!(
                    "contract gate: PASS ({} parts, {} axes, {} gestures, {} physics outputs)",
                    new.counts.parts, new.counts.axes, new.counts.gestures,
                    new.counts.physics_outputs
                );
                Ok(ExitCode::SUCCESS)
            } else {
                for refusal in &refusals {
                    println!("contract gate: REFUSED: {refusal}");
                }
                Ok(ExitCode::from(1))
            }
        }
        _ => Err(
            "usage: puppet_contract emit <model.inx> | puppet_contract check <registered.json> <model.inx>"
                .to_string(),
        ),
    }
}

fn load_model(path: &str) -> Result<torogao_rig::model::Puppet, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    load_inp(&bytes).map_err(|e| format!("load {path}: {e}"))
}

fn load_manifest(path: &str) -> Result<ContractManifest, String> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|e| format!("open {path}: {e}"))?;
    file.take((MANIFEST_BYTES_MAX + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read {path}: {e}"))?;
    ContractManifest::from_json(&bytes).map_err(|e| format!("manifest {path}: {e}"))
}
