//! `lanhua-walk` — the headless corpus-walk driver.
//!
//! Usage:
//!   lanhua-walk <bundle> [--report <path>] [--save <path>]
//!                 [--map-stride N] [--per-event-steps N]
//!
//! Loads a leg-1 `lanhua.bundle`, runs the corpus walk
//! (lanhua_runtime::walk), prints the summary, optionally writes
//! the JSON report, and optionally writes the post-walk state as
//! a native save — verifying the save round-trip in-process
//! (save -> load -> save must be byte-identical).

use std::process::ExitCode;

use lanhua_data::GameData;
use lanhua_runtime::State;
use lanhua_runtime::walk::{WalkConfig, walk};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!(
            "usage: lanhua-walk <bundle> [--report <path>] [--save <path>] [--map-stride N] [--per-event-steps N]"
        );
        return ExitCode::from(2);
    }
    let bundle_path = args[0].clone();
    let mut report_path: Option<String> = None;
    let mut save_path: Option<String> = None;
    let mut config = WalkConfig::default();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--report" => {
                i += 1;
                report_path = args.get(i).cloned();
            }
            "--save" => {
                i += 1;
                save_path = args.get(i).cloned();
            }
            "--map-stride" => {
                i += 1;
                config.map_stride = parse_or(&args, i, config.map_stride);
            }
            "--per-event-steps" => {
                i += 1;
                config.per_event_steps = parse_or(&args, i, config.per_event_steps);
            }
            other => {
                eprintln!("lanhua-walk: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    match run(&bundle_path, &config, report_path, save_path) {
        Ok(summary) => {
            print!("{summary}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("lanhua-walk: {e}");
            ExitCode::FAILURE
        }
    }
}

fn parse_or<T: std::str::FromStr>(args: &[String], i: usize, fallback: T) -> T {
    args.get(i)
        .and_then(|s| s.parse::<T>().ok())
        .unwrap_or(fallback)
}

fn run(
    bundle_path: &str,
    config: &WalkConfig,
    report_path: Option<String>,
    save_path: Option<String>,
) -> Result<String, Box<dyn std::error::Error>> {
    let bytes = std::fs::read(bundle_path)?;
    let data = GameData::from_bundle(&bytes)?;
    let outcome = walk(data, config)?;
    let mut summary = outcome.report.summary();
    if let Some(path) = report_path {
        let json = serde_json::to_string_pretty(&outcome.report)?;
        std::fs::write(&path, json)?;
        summary.push_str(&format!("report written: {path}\n"));
    }
    if let Some(path) = save_path {
        let state = &outcome.machine.state;
        let save1 = state.save_bytes()?;
        let loaded = State::from_save_bytes(&save1)?;
        let save2 = loaded.save_bytes()?;
        if save1 != save2 {
            return Err("save round-trip mismatch: save -> load -> save differs".into());
        }
        if loaded != *state {
            return Err("save round-trip mismatch: loaded state differs".into());
        }
        std::fs::write(&path, &save1)?;
        summary.push_str(&format!(
            "save written: {path} ({} bytes, round-trip byte-identical)\n",
            save1.len()
        ));
    }
    Ok(summary)
}
