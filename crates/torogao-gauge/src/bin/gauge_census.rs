//! gauge-census: the rule-10 census for a panel — drive
//! every key solo to its maximum, settled, and measure
//! what the render actually does.
//!
//! For each panel channel: the count of pixels that
//! differ from the neutral frame and their bounding box.
//! A key whose solo drive changes nothing is *silent* —
//! reported by name in the census output, never hidden:
//! a morph's name is not evidence of what it moves, and
//! the census is the evidence. The neutral frame renders
//! twice and must be byte-identical (the twin-run
//! witness) or the census refuses to report at all.
//!
//! Usage: gauge-census --panel <panel.json> --glb
//!        <character.glb> --out <report.json>
//!        [--presets <dir>]

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_gauge::host::{GaugeHost, load_panel_file};
use torogao_gauge::op::Op;

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

/// Differing-pixel count and bounding box between two
/// RGBA frames of the same size.
fn diff_stats(a: &[u8], b: &[u8], width: u32, height: u32) -> (u64, Option<[u32; 4]>) {
    let mut count = 0_u64;
    let mut bbox: Option<[u32; 4]> = None;
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            if a[i..i + 4] != b[i..i + 4] {
                count += 1;
                bbox = Some(match bbox {
                    None => [x, y, x, y],
                    Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
                });
            }
        }
    }
    (count, bbox)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(panel_path), Some(glb_path), Some(out)) = (
        arg(&args, "--panel"),
        arg(&args, "--glb"),
        arg(&args, "--out"),
    ) else {
        eprintln!(
            "usage: gauge-census --panel <panel.json> --glb <character.glb> --out <report.json>"
        );
        return ExitCode::from(2);
    };
    let preset_dir = arg(&args, "--presets")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("presets"));
    let panel = match load_panel_file(std::path::Path::new(&panel_path)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("gauge-census: {e}");
            return ExitCode::FAILURE;
        }
    };
    let glb = match std::fs::read(&glb_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("gauge-census: read {glb_path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut host = match GaugeHost::load(panel, &glb, preset_dir) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("gauge-census: host: {e}");
            return ExitCode::FAILURE;
        }
    };
    let base = match host.render() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("gauge-census: neutral render failed (environmental?): {e}");
            return ExitCode::FAILURE;
        }
    };
    let twin = match host.render() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("gauge-census: twin render failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    if twin.0 != base.0 {
        eprintln!(
            "gauge-census: TWIN-RUN WITNESS FAILED — two neutral renders differ; the census would be noise, refusing to report"
        );
        return ExitCode::FAILURE;
    }
    println!("twin-run witness: identical ({}x{})", base.1, base.2);
    let keys: Vec<(String, f32)> = host
        .session()
        .panel()
        .channels
        .iter()
        .map(|c| (c.name.clone(), c.max))
        .collect();
    let mut entries: Vec<serde_json::Value> = Vec::new();
    for (key, max) in &keys {
        let run = (|| -> Result<(u64, Option<[u32; 4]>), String> {
            host.apply_op(&Op::Set {
                key: key.clone(),
                value: *max,
            })
            .map_err(|e| e.to_string())?;
            host.apply_op(&Op::Settle).map_err(|e| e.to_string())?;
            let frame = host.render().map_err(|e| e.to_string())?;
            let stats = diff_stats(&base.0, &frame.0, base.1, base.2);
            host.apply_op(&Op::ResetAll).map_err(|e| e.to_string())?;
            host.apply_op(&Op::Settle).map_err(|e| e.to_string())?;
            Ok(stats)
        })();
        match run {
            Ok((count, bbox)) => {
                let silent = count == 0;
                println!(
                    "{key}: {count} px{} bbox {:?}",
                    if silent { " SILENT" } else { "" },
                    bbox
                );
                entries.push(serde_json::json!({
                    "key": key,
                    "diff_pixels": count,
                    "bbox": bbox,
                    "silent": silent,
                }));
            }
            Err(e) => {
                eprintln!("gauge-census: key {key}: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let report = serde_json::json!({
        "format": "torogao-gauge-census/1",
        "panel": panel_path,
        "glb": glb_path,
        "frame": { "width": base.1, "height": base.2 },
        "twin_run_identical": true,
        "keys": entries,
    });
    match std::fs::write(
        &out,
        serde_json::to_string_pretty(&report).unwrap_or_default(),
    ) {
        Ok(()) => {
            println!("census written: {out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("gauge-census: write {out}: {e}");
            ExitCode::FAILURE
        }
    }
}
