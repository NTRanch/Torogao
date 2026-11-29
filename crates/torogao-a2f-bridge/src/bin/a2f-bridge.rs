//! a2f-bridge: the bridge CLI.
//!
//! Subcommands:
//!   import  --in SDK.json --out curves.json [--allow-unmapped]
//!           [--detail "model id"]   (prints the import report)
//!   census  --a curves.json --b curves.json [--tol 0.001]
//!           (exit 1 unless the census passes)
//!   fixture --out curves.json       (the synthetic drive signal)
//!   hash    --in curves.json        (sha256 of the canonical bytes)

use std::process::ExitCode;

use torogao_a2f_bridge::{CurveSet, census, fixture, import_a2f_json};

fn arg(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == key).map(|w| w[1].clone())
}

fn has(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(|s| s.as_str()) else {
        eprintln!("usage: a2f-bridge <import|census|fixture|hash> [flags]");
        return ExitCode::from(2);
    };
    match run(cmd, &args[1..]) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cmd: &str, args: &[String]) -> Result<ExitCode, Box<dyn std::error::Error>> {
    match cmd {
        "import" => {
            let input = arg(args, "--in").ok_or("--in required")?;
            let out = arg(args, "--out").ok_or("--out required")?;
            let detail = arg(args, "--detail").unwrap_or_else(|| "unspecified".into());
            let bytes = std::fs::read(&input)?;
            let (set, report) = import_a2f_json(&bytes, &detail, has(args, "--allow-unmapped"))?;
            std::fs::write(&out, set.to_bytes()?)?;
            println!("channels: {}", set.channels.len());
            println!("frames: {} @ {} fps", set.frame_count, set.fps);
            for (from, to) in &report.renamed {
                println!("renamed: {from} -> {to}");
            }
            for name in &report.unmapped {
                println!("unmapped (excluded, on record): {name}");
            }
            for (name, n) in &report.out_of_range {
                println!("out-of-range: {name}: {n} samples outside [0,1]");
            }
            println!("sha256: {}", set.sha256_hex()?);
            Ok(ExitCode::SUCCESS)
        }
        "census" => {
            let a = CurveSet::from_bytes(&std::fs::read(arg(args, "--a").ok_or("--a required")?)?)?;
            let b = CurveSet::from_bytes(&std::fs::read(arg(args, "--b").ok_or("--b required")?)?)?;
            let tol: f32 = arg(args, "--tol")
                .map(|s| s.parse())
                .transpose()?
                .unwrap_or(0.001);
            let report = census(&a, &b, tol);
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(if report.pass {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        "fixture" => {
            let out = arg(args, "--out").ok_or("--out required")?;
            let set = fixture::fixture()?;
            std::fs::write(&out, set.to_bytes()?)?;
            println!(
                "fixture: {} channels, {} frames @ {} fps",
                set.channels.len(),
                set.frame_count,
                set.fps
            );
            println!("sha256: {}", set.sha256_hex()?);
            Ok(ExitCode::SUCCESS)
        }
        "hash" => {
            let set =
                CurveSet::from_bytes(&std::fs::read(arg(args, "--in").ok_or("--in required")?)?)?;
            println!("{}", set.sha256_hex()?);
            Ok(ExitCode::SUCCESS)
        }
        other => Err(format!("unknown subcommand {other}").into()),
    }
}
