//! torogao-albedo — Rust port of the former tools/albedo-author
//! Python suite.
//!
//! Subcommands (one per former script):
//!   palette-census SRC_PNG OUT_JSON        (palette_census.py)
//!   author RIG_GLB ANCHORS_JSON OUT_GLB WORKDIR
//!          [--shift-hue REGION DEGREES]... (albedo_author.py)
//!   gate RIG CANDIDATE ANCHORS_JSON        (albedo_gate.py)
//!   attach BUNDLE_GLB CANDIDATE_GLB OUT_GLB (attach_albedo.py)
//!   bundle SRC_GLB OUTDIR                  (author_solenne_bundle_v2.py)
//!   lbs-pose SRC_GLB OUT_GLB POSE          (lbs_pose.py)
//!
//! Exit codes mirror the Python tools: the gate exits 0 iff all
//! gates pass, other tools exit 0 on success and 1 on a typed error
//! (the Python originals exit 1 with a traceback on bad input).

#![forbid(unsafe_code)]

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use torogao_albedo::author;
use torogao_albedo::bundle;
use torogao_albedo::lbs;
use torogao_albedo::palette;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let run = dispatch(&args, &mut out);
    let _ = out.flush();
    match run {
        Ok(code) => code,
        Err(e) => {
            eprintln!("torogao-albedo: {e}");
            ExitCode::from(1)
        }
    }
}

fn need(args: &[String], n: usize, usage: &str) -> Result<(), String> {
    if args.len() < n {
        return Err(format!("usage: {usage}"));
    }
    Ok(())
}

fn dispatch(args: &[String], out: &mut dyn Write) -> Result<ExitCode, String> {
    let (cmd, rest) = args
        .split_first()
        .ok_or_else(|| "usage: torogao-albedo <subcommand> ...".to_string())?;
    match cmd.as_str() {
        "palette-census" => {
            need(rest, 2, "palette-census SRC_PNG OUT_JSON")?;
            palette::palette_run(&PathBuf::from(&rest[0]), &PathBuf::from(&rest[1]), out)
                .map_err(|e| e.to_string())?;
            Ok(ExitCode::SUCCESS)
        }
        "author" => {
            need(
                rest,
                4,
                "author RIG ANCHORS OUT WORKDIR [--shift-hue REGION DEGREES]",
            )?;
            // The Python parse: triples from argv[5:], stepping by 3
            // while i < len(args) - 2.
            let extra = &rest[4..];
            let mut shifts: Vec<(String, f64)> = Vec::new();
            let mut i = 0usize;
            // Python: for i in range(0, len(args) - 2, 3)
            while i + 2 < extra.len() {
                if extra[i] == "--shift-hue" {
                    let deg: f64 = extra[i + 2]
                        .parse()
                        .map_err(|_| format!("bad degrees {}", extra[i + 2]))?;
                    shifts.push((extra[i + 1].clone(), deg));
                }
                i += 3;
            }
            author::author_run(
                &PathBuf::from(&rest[0]),
                &PathBuf::from(&rest[1]),
                &PathBuf::from(&rest[2]),
                &PathBuf::from(&rest[3]),
                &shifts,
                out,
            )
            .map_err(|e| e.to_string())?;
            Ok(ExitCode::SUCCESS)
        }
        "gate" => {
            need(rest, 3, "gate RIG CANDIDATE ANCHORS")?;
            let ok = author::gate_run(
                &PathBuf::from(&rest[0]),
                &PathBuf::from(&rest[1]),
                &PathBuf::from(&rest[2]),
                out,
            )
            .map_err(|e| e.to_string())?;
            Ok(if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        "attach" => {
            need(rest, 3, "attach BUNDLE CANDIDATE OUT")?;
            author::attach_run(
                &PathBuf::from(&rest[0]),
                &PathBuf::from(&rest[1]),
                &PathBuf::from(&rest[2]),
                out,
            )
            .map_err(|e| e.to_string())?;
            Ok(ExitCode::SUCCESS)
        }
        "bundle" => {
            need(rest, 2, "bundle SRC_GLB OUTDIR")?;
            bundle::bundle_run(&PathBuf::from(&rest[0]), &PathBuf::from(&rest[1]), out)
                .map_err(|e| e.to_string())?;
            Ok(ExitCode::SUCCESS)
        }
        "lbs-pose" => {
            need(rest, 3, "lbs-pose SRC OUT POSE")?;
            lbs::lbs_run(
                &PathBuf::from(&rest[0]),
                &PathBuf::from(&rest[1]),
                &rest[2],
                out,
            )
            .map_err(|e| e.to_string())?;
            Ok(ExitCode::SUCCESS)
        }
        other => Err(format!("unknown subcommand {other}")),
    }
}
