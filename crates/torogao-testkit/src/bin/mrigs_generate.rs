//! Regenerates the M fixture rigs deterministically.
//! Rust port of `fixtures/m-rigs/generate.py`.
//!
//! Usage: mrigs-generate <torogao-cli> <m-rigs-dir>
//! Runs create-character once per manifest fixture into
//! <m-rigs-dir>/rigs/. The rigs themselves are build products,
//! not source: the repo carries identities, ground truth, the
//! manifest and this generator.

use std::process::ExitCode;
use torogao_testkit::{get, load_json, run_cmd};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let cli = &args[1];
    let root = &args[2];
    let manifest = load_json(&format!("{root}/manifest.json"));
    let out_dir = format!("{root}/rigs");
    std::fs::create_dir_all(&out_dir).expect("create rigs dir");
    for fx in torogao_testkit::arr(get(&manifest, "fixtures")) {
        let out = format!("{root}/{}", torogao_testkit::as_str(get(fx, "rig")));
        let mut cmd: Vec<String> = vec![
            "create-character".into(),
            "--identity".into(),
            format!("{root}/{}", torogao_testkit::as_str(get(fx, "identity"))),
            "--pack".into(),
            torogao_testkit::as_str(get(fx, "pack")).to_string(),
            "--out".into(),
            out,
        ];
        let presets: Vec<String> = torogao_testkit::arr(get(fx, "presets"))
            .iter()
            .map(|p| torogao_testkit::as_str(p).to_string())
            .collect();
        for preset in &presets {
            cmd.push("--preset".into());
            cmd.push(preset.clone());
        }
        let proc = run_cmd(cli, &cmd, &[], 600);
        if proc.rc != 0 {
            println!(
                "FAIL {}: {} {}",
                torogao_testkit::as_str(get(fx, "id")),
                proc.stdout,
                proc.stderr
            );
            return ExitCode::from(1);
        }
        println!(
            "generated {} ({}, presets={})",
            torogao_testkit::as_str(get(fx, "id")),
            torogao_testkit::as_str(get(fx, "pack")),
            if presets.is_empty() {
                "none".to_string()
            } else {
                presets.join(",")
            }
        );
    }
    ExitCode::SUCCESS
}
