//! `sprite-intake` — the by-hand face of torogao-sprite-intake.
//! The library is the through-code face; this CLI is the human face
//! over the same functions (dual usability). Every subcommand
//! prints one JSON report line on stdout.
//!
//! Usage:
//!   sprite-intake matte <in.png> <out.png> [key_r key_g key_b] [softness]
//!   sprite-intake grid-recover <in.png> <out.png>
//!   sprite-intake colour-lock <master.png> <frame.png> <out.png> [bands]
//!   sprite-intake sheet-qc <frame.png>...
//!   sprite-intake loop-select <frame.png>... (min_len max_len)
//!   sprite-intake descriptors <frame.png>
//!   sprite-intake cycle-qa <master.png> <frame.png>... [--ref <ref.png>...]

use std::process::ExitCode;

use torogao_sprite_intake::{
    LoopClass, QcThresholds, colour_lock, cycle_qa, palette_descriptors, recover_grid, select_loop,
    sheet_qc, soft_matte,
};

fn load(path: &str) -> Result<image::RgbaImage, String> {
    image::open(path)
        .map(|i| i.to_rgba8())
        .map_err(|e| format!("cannot read {path}: {e}"))
}

fn save(img: &image::RgbaImage, path: &str) -> Result<(), String> {
    img.save(path)
        .map_err(|e| format!("cannot write {path}: {e}"))
}

fn run(args: &[String]) -> Result<String, String> {
    let cmd = args.first().map(String::as_str).unwrap_or("");
    match cmd {
        "matte" => {
            let input = load(args.get(1).ok_or("matte: missing input")?)?;
            let key = match (args.get(3), args.get(4), args.get(5)) {
                (Some(r), Some(g), Some(b)) => Some([
                    r.parse().map_err(|_| "bad key_r")?,
                    g.parse().map_err(|_| "bad key_g")?,
                    b.parse().map_err(|_| "bad key_b")?,
                ]),
                _ => None,
            };
            let softness: f32 = args
                .get(6)
                .map(|s| s.parse().map_err(|_| "bad softness"))
                .transpose()?
                .unwrap_or(0.25);
            let (out, report) = soft_matte(&input, key, softness);
            save(&out, args.get(2).ok_or("matte: missing output")?)?;
            serde_json::to_string(&report).map_err(|e| e.to_string())
        }
        "grid-recover" => {
            let input = load(args.get(1).ok_or("grid-recover: missing input")?)?;
            let (out, report) = recover_grid(&input, None);
            save(&out, args.get(2).ok_or("grid-recover: missing output")?)?;
            serde_json::to_string(&report).map_err(|e| e.to_string())
        }
        "colour-lock" => {
            let master = load(args.get(1).ok_or("colour-lock: missing master")?)?;
            let frame = load(args.get(2).ok_or("colour-lock: missing frame")?)?;
            let bands: u32 = args
                .get(4)
                .map(|s| s.parse().map_err(|_| "bad bands"))
                .transpose()?
                .unwrap_or(4);
            let (out, report) = colour_lock(&master, &frame, bands);
            save(&out, args.get(3).ok_or("colour-lock: missing output")?)?;
            serde_json::to_string(&report).map_err(|e| e.to_string())
        }
        "sheet-qc" => {
            let mut frames = Vec::new();
            for p in &args[1..] {
                frames.push(load(p)?);
            }
            if frames.is_empty() {
                return Err("sheet-qc: no frames".into());
            }
            let report = sheet_qc(&frames, &QcThresholds::default());
            serde_json::to_string(&report).map_err(|e| e.to_string())
        }
        "loop-select" => {
            if args.len() < 3 {
                return Err("loop-select: needs frames plus min_len max_len".into());
            }
            let n = args.len();
            let min_len: usize = args[n - 2].parse().map_err(|_| "bad min_len")?;
            let max_len: usize = args[n - 1].parse().map_err(|_| "bad max_len")?;
            let mut frames = Vec::new();
            for p in &args[1..n - 2] {
                frames.push(load(p)?);
            }
            let choice = select_loop(&frames, min_len, max_len, LoopClass::Generic)
                .ok_or("loop-select: no loop fits the bounds")?;
            serde_json::to_string(&choice).map_err(|e| e.to_string())
        }
        "descriptors" => {
            let input = load(args.get(1).ok_or("descriptors: missing input")?)?;
            let report = palette_descriptors(&input);
            serde_json::to_string(&report).map_err(|e| e.to_string())
        }
        "cycle-qa" => {
            let master = load(args.get(1).ok_or("cycle-qa: missing master")?)?;
            let palette: Vec<[u8; 3]> = palette_descriptors(&master)
                .into_iter()
                .map(|d| d.colour)
                .collect();
            let mut frames = Vec::new();
            let mut reference = Vec::new();
            let mut in_ref = false;
            for p in &args[2..] {
                if p == "--ref" {
                    in_ref = true;
                    continue;
                }
                if in_ref {
                    reference.push(load(p)?);
                } else {
                    frames.push(load(p)?);
                }
            }
            if frames.is_empty() {
                return Err("cycle-qa: needs at least one frame".into());
            }
            let report = cycle_qa(
                &frames,
                &palette,
                if in_ref { Some(&reference) } else { None },
            );
            serde_json::to_string(&report).map_err(|e| e.to_string())
        }
        _ => Err(format!(
            "unknown subcommand {cmd:?}; expected matte|grid-recover|colour-lock|sheet-qc|loop-select|descriptors|cycle-qa"
        )),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
