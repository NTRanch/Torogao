//! l2d_intake — the Live2D-class intake pipeline CLI.
//!
//! Usage:
//!   l2d_intake check <image.png>
//!       Run the intake-suitability checklist (full body, both eyes
//!       open, plain background, arms lowered) and print the report
//!       as JSON. Exit 0 = suitable, 1 = unsuitable (the report
//!       names the failures), 2 = usage or load error.
//!   l2d_intake redraw <anchor.png> [--seed N] [--driver PATH]
//!              [--work-dir DIR]
//!       The M1 leg. Runs the checklist first: an anchor that
//!       already satisfies it needs no redraw and none is made.
//!       Otherwise the estate's local edit route produces an
//!       A-pose redraw CANDIDATE, filed beside the anchor under
//!       candidates/a-pose-redraw/ — the anchor is never modified.
//!   l2d_intake complete <anchor.png> <surface...> [--seed N]
//!              [--driver PATH] [--work-dir DIR]
//!       The M4b leg: the local edit route completes the named
//!       hidden wide surface into a full-size CANDIDATE, filed
//!       beside the anchor under candidates/wide-surface-completion/.
//!
//! Candidates are construction-class material pending the Owner's
//! keeper verdict (identity lock Step 0); nothing here promotes
//! one. Generation is the estate's primo-local Qwen edit route
//! only (internal, non-commercial) — no hosted API exists in this
//! tool.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use torogao_l2d_intake::candidates::{CandidateRoute, file_candidate};
use torogao_l2d_intake::checklist::evaluate_checklist;
use torogao_l2d_intake::generate::{
    CandidateGenerator, CompletionRequest, DEFAULT_DRIVER_PATH, QwenEditRoute, RedrawRequest,
};
use torogao_l2d_intake::image::RgbaImage;

/// The default strike seed when `--seed` is not given.
const DEFAULT_SEED: u32 = 1;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("l2d_intake: {message}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let Some((verb, rest)) = args.split_first() else {
        return Err(usage());
    };
    match verb.as_str() {
        "check" => {
            let [image] = rest else {
                return Err(usage());
            };
            let report = evaluate_checklist(&load_png(Path::new(image))?);
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
            Ok(if report.passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        "redraw" => {
            let (anchor, options) = parse_options(rest)?;
            let report = evaluate_checklist(&load_png(&anchor)?);
            if report.passed {
                println!(
                    "checklist: PASS — the anchor already satisfies the intake \
                     checklist; no redraw candidate generated"
                );
                return Ok(ExitCode::SUCCESS);
            }
            for outcome in &report.outcomes {
                if let Some(failure) = &outcome.failure {
                    println!("checklist: {:?} failed: {failure:?}", outcome.id);
                }
            }
            let route = make_route(&anchor, &options)?;
            let generated = route
                .redraw_a_pose(&RedrawRequest {
                    canvas_png: anchor.clone(),
                    seed: options.seed,
                })
                .map_err(|e| e.to_string())?;
            let record = file_candidate(
                &anchor,
                &generated.png_bytes,
                CandidateRoute::APoseRedraw,
                generated.route,
                generated.route_label,
                generated.seed,
                generated.licence_fence,
                Some(report),
            )
            .map_err(|e| e.to_string())?;
            println!("candidate filed: {}", record.candidate_path.display());
            println!("manifest: {}", record.manifest_path.display());
            println!("anchor sha256 (unchanged): {}", record.anchor_sha256);
            println!("candidate sha256: {}", record.candidate_sha256);
            Ok(ExitCode::SUCCESS)
        }
        "complete" => {
            let (anchor, surface, options) = parse_complete(rest)?;
            let route = make_route(&anchor, &options)?;
            let generated = route
                .complete_surface(&CompletionRequest {
                    canvas_png: anchor.clone(),
                    surface,
                    seed: options.seed,
                })
                .map_err(|e| e.to_string())?;
            let record = file_candidate(
                &anchor,
                &generated.png_bytes,
                CandidateRoute::WideSurfaceCompletion,
                generated.route,
                generated.route_label,
                generated.seed,
                generated.licence_fence,
                None,
            )
            .map_err(|e| e.to_string())?;
            println!("candidate filed: {}", record.candidate_path.display());
            println!("manifest: {}", record.manifest_path.display());
            println!("anchor sha256 (unchanged): {}", record.anchor_sha256);
            println!("candidate sha256: {}", record.candidate_sha256);
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(usage()),
    }
}

fn usage() -> String {
    "usage: l2d_intake check <image.png> | l2d_intake redraw <anchor.png> [--seed N] \
     [--driver PATH] [--work-dir DIR] | l2d_intake complete <anchor.png> <surface...> \
     [--seed N] [--driver PATH] [--work-dir DIR]"
        .to_string()
}

struct Options {
    seed: u32,
    driver: Option<PathBuf>,
    work_dir: Option<PathBuf>,
}

fn parse_options(rest: &[String]) -> Result<(PathBuf, Options), String> {
    let Some(anchor) = rest.first() else {
        return Err(usage());
    };
    let mut options = Options {
        seed: DEFAULT_SEED,
        driver: None,
        work_dir: None,
    };
    let mut index = 1;
    while index < rest.len() {
        match rest[index].as_str() {
            "--seed" => {
                let value = rest.get(index + 1).ok_or_else(usage)?;
                options.seed = value.parse().map_err(|_| usage())?;
                index += 2;
            }
            "--driver" => {
                options.driver = Some(PathBuf::from(rest.get(index + 1).ok_or_else(usage)?));
                index += 2;
            }
            "--work-dir" => {
                options.work_dir = Some(PathBuf::from(rest.get(index + 1).ok_or_else(usage)?));
                index += 2;
            }
            _ => return Err(usage()),
        }
    }
    Ok((PathBuf::from(anchor), options))
}

fn parse_complete(rest: &[String]) -> Result<(PathBuf, String, Options), String> {
    // Surface words are the positionals after the anchor, up to the
    // first option flag.
    let Some(anchor) = rest.first() else {
        return Err(usage());
    };
    let mut words: Vec<String> = Vec::new();
    let mut tail: Vec<String> = vec![anchor.clone()];
    let mut in_options = false;
    for item in &rest[1..] {
        if item.starts_with("--") {
            in_options = true;
        }
        if in_options {
            tail.push(item.clone());
        } else {
            words.push(item.clone());
        }
    }
    if words.is_empty() {
        return Err(usage());
    }
    let (anchor_path, options) = parse_options(&tail)?;
    Ok((anchor_path, words.join(" "), options))
}

fn make_route(anchor: &Path, options: &Options) -> Result<QwenEditRoute, String> {
    let driver = options
        .driver
        .clone()
        .unwrap_or_else(|| PathBuf::from(DEFAULT_DRIVER_PATH));
    let work_dir = options.work_dir.clone().unwrap_or_else(|| {
        anchor
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("candidates")
            .join(".work")
    });
    QwenEditRoute::new(driver, work_dir).map_err(|e| e.to_string())
}

fn load_png(path: &Path) -> Result<RgbaImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    RgbaImage::from_png_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}
