//! density_refit — density/topology re-fit of named GLB meshes
//! (T12). Rust port of the former `tools/density_refit.py`.
//!
//! Usage: density_refit <in.glb> <out.glb> --meshes A,B
//!        [--loops N] --report <report.json>

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut positional: Vec<String> = Vec::new();
    let mut meshes: Option<String> = None;
    let mut loops: usize = 2;
    let mut report: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--meshes" => {
                i += 1;
                meshes = args.get(i).cloned();
            }
            "--loops" => {
                i += 1;
                loops = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(2);
            }
            "--report" => {
                i += 1;
                report = args.get(i).cloned();
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    let (Some(meshes), Some(report)) = (meshes, report) else {
        eprintln!("usage: density_refit <in.glb> <out.glb> --meshes A,B [--loops N] --report R");
        return ExitCode::from(2);
    };
    if positional.len() != 2 {
        eprintln!("usage: density_refit <in.glb> <out.glb> --meshes A,B [--loops N] --report R");
        return ExitCode::from(2);
    }
    match torogao_meshfit::density::run_refit(&positional[0], &meshes, loops) {
        Ok((glb, report_v)) => {
            if let Err(e) = std::fs::write(&positional[1], &glb) {
                eprintln!("density_refit: write {}: {e}", positional[1]);
                return ExitCode::FAILURE;
            }
            let text = serde_json::to_string_pretty(&report_v).unwrap_or_default();
            if let Err(e) = std::fs::write(&report, &text) {
                eprintln!("density_refit: write {report}: {e}");
                return ExitCode::FAILURE;
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&report_v["parts"]).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("density_refit: {e}");
            ExitCode::FAILURE
        }
    }
}
