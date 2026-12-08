//! `torogao-strip` — the hand surface for the strip/GIF
//! authoring tooling. A human drives the same library a
//! program calls: split a strip, assemble a GIF, inspect
//! a GIF's timing. Every refusal is named and exits 2;
//! a refused input never leaves an output artefact.
//!
//! Usage:
//!   torogao-strip split <strip.png> <frames> <out-dir>
//!       [--width W] [--height H]
//!   torogao-strip gif <out.gif> <frame.png>...
//!       [--duration-ms N]
//!   torogao-strip strip-gif <strip.png> <frames> <out.gif>
//!       [--duration-ms N] [--width W] [--height H]
//!   torogao-strip inspect <file.gif>
//!   torogao-strip sequence <from> <to> <forward|reverse|pingpong>

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use torogao_strip::{
    IDLE_FRAME_DURATION_MS, IDLE_GIF_HEIGHT, IDLE_GIF_WIDTH, LoopCount, SequenceDirection,
    StripError, build_gif, expand_sequence, inspect_gif, load_rgba, save_png, split_strip,
};

fn usage() -> String {
    "usage:\n  torogao-strip split <strip.png> <frames> <out-dir> [--width W] [--height H]\n  torogao-strip gif <out.gif> <frame.png>... [--duration-ms N]\n  torogao-strip strip-gif <strip.png> <frames> <out.gif> [--duration-ms N] [--width W] [--height H]\n  torogao-strip inspect <file.gif>\n  torogao-strip sequence <from> <to> <forward|reverse|pingpong>"
        .to_string()
}

/// Parsed CLI arguments: positionals plus `--key value` options.
type ParsedArgs = (Vec<String>, Vec<(String, String)>);

/// Split positionals from `--key value` options.
fn parse_args(args: &[String]) -> Result<ParsedArgs, StripError> {
    let mut pos = Vec::new();
    let mut opts = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(key) = a.strip_prefix("--") {
            let value = args
                .get(i + 1)
                .ok_or_else(|| StripError::BadParam(format!("option --{key} requires a value")))?;
            opts.push((key.to_string(), value.clone()));
            i += 2;
        } else {
            pos.push(a.clone());
            i += 1;
        }
    }
    Ok((pos, opts))
}

fn opt_u32(opts: &[(String, String)], key: &str, default: u32) -> Result<u32, StripError> {
    match opts.iter().find(|(k, _)| k == key) {
        Some((_, v)) => v
            .parse::<u32>()
            .map_err(|_| StripError::BadParam(format!("--{key} must be a number, got {v:?}"))),
        None => Ok(default),
    }
}

fn parse_u32(value: &str, what: &str) -> Result<u32, StripError> {
    value
        .parse::<u32>()
        .map_err(|_| StripError::BadParam(format!("{what} must be a number, got {value:?}")))
}

fn run_split(pos: &[String], opts: &[(String, String)]) -> Result<String, StripError> {
    if pos.len() != 3 {
        return Err(StripError::BadParam(format!(
            "split takes <strip.png> <frames> <out-dir>\n{}",
            usage()
        )));
    }
    let frames = parse_u32(&pos[1], "frames")?;
    let width = opt_u32(opts, "width", IDLE_GIF_WIDTH)?;
    let height = opt_u32(opts, "height", IDLE_GIF_HEIGHT)?;
    let strip = load_rgba(Path::new(&pos[0]))?;
    // Split fully in memory before touching the output
    // directory: a refused strip writes nothing.
    let split = split_strip(&strip, frames, width, height)?;
    let out_dir = PathBuf::from(&pos[2]);
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| StripError::Io(format!("creating {}: {e}", out_dir.display())))?;
    for (i, frame) in split.iter().enumerate() {
        save_png(frame, &out_dir.join(format!("frame_{i:03}.png")))?;
    }
    Ok(format!(
        "split: {} frames -> {} ({}x{} each)",
        split.len(),
        out_dir.display(),
        width,
        height
    ))
}

fn run_gif(pos: &[String], opts: &[(String, String)]) -> Result<String, StripError> {
    if pos.len() < 2 {
        return Err(StripError::BadParam(format!(
            "gif takes <out.gif> <frame.png>...\n{}",
            usage()
        )));
    }
    let duration = opt_u32(opts, "duration-ms", IDLE_FRAME_DURATION_MS)?;
    let mut frames = Vec::with_capacity(pos.len() - 1);
    for p in &pos[1..] {
        frames.push(load_rgba(Path::new(p))?);
    }
    // build_gif validates every frame before creating the
    // output: a mismatched set leaves no partial GIF.
    build_gif(&frames, Path::new(&pos[0]), duration)?;
    Ok(format!(
        "gif: {} frames x {duration} ms -> {}",
        frames.len(),
        pos[0]
    ))
}

fn run_strip_gif(pos: &[String], opts: &[(String, String)]) -> Result<String, StripError> {
    if pos.len() != 3 {
        return Err(StripError::BadParam(format!(
            "strip-gif takes <strip.png> <frames> <out.gif>\n{}",
            usage()
        )));
    }
    let frames = parse_u32(&pos[1], "frames")?;
    let width = opt_u32(opts, "width", IDLE_GIF_WIDTH)?;
    let height = opt_u32(opts, "height", IDLE_GIF_HEIGHT)?;
    let duration = opt_u32(opts, "duration-ms", IDLE_FRAME_DURATION_MS)?;
    let strip = load_rgba(Path::new(&pos[0]))?;
    let split = split_strip(&strip, frames, width, height)?;
    build_gif(&split, Path::new(&pos[2]), duration)?;
    Ok(format!(
        "strip-gif: {} frames ({}x{}, {duration} ms) -> {}",
        split.len(),
        width,
        height,
        pos[2]
    ))
}

fn run_inspect(pos: &[String]) -> Result<String, StripError> {
    if pos.len() != 1 {
        return Err(StripError::BadParam(format!(
            "inspect takes <file.gif>\n{}",
            usage()
        )));
    }
    let report = inspect_gif(Path::new(&pos[0]))?;
    let delays: Vec<String> = report.delays_ms.iter().map(u32::to_string).collect();
    let loop_text = match report.loop_count {
        LoopCount::Once => "once".to_string(),
        LoopCount::Infinite => "infinite".to_string(),
        LoopCount::Times(n) => format!("times({n})"),
    };
    Ok(format!(
        "width={}\nheight={}\nframes={}\ndelays_ms={}\nloop={}",
        report.width,
        report.height,
        report.frame_count,
        delays.join(","),
        loop_text
    ))
}

fn run_sequence(pos: &[String]) -> Result<String, StripError> {
    if pos.len() != 3 {
        return Err(StripError::BadParam(format!(
            "sequence takes <from> <to> <direction>\n{}",
            usage()
        )));
    }
    let from = parse_u32(&pos[0], "from")?;
    let to = parse_u32(&pos[1], "to")?;
    let direction = match pos[2].as_str() {
        "forward" => SequenceDirection::Forward,
        "reverse" => SequenceDirection::Reverse,
        "pingpong" => SequenceDirection::PingPong,
        other => {
            return Err(StripError::BadParam(format!(
                "direction must be forward|reverse|pingpong, got {other:?}"
            )));
        }
    };
    let seq = expand_sequence(from, to, direction)?;
    let parts: Vec<String> = seq.iter().map(u32::to_string).collect();
    Ok(parts.join(","))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((verb, rest)) = args.split_first() else {
        eprintln!("error: no verb given\n{}", usage());
        return ExitCode::from(2);
    };
    let result = parse_args(rest).and_then(|(pos, opts)| match verb.as_str() {
        "split" => run_split(&pos, &opts),
        "gif" => run_gif(&pos, &opts),
        "strip-gif" => run_strip_gif(&pos, &opts),
        "inspect" => run_inspect(&pos),
        "sequence" => run_sequence(&pos),
        other => Err(StripError::BadParam(format!(
            "unknown verb {other:?}\n{}",
            usage()
        ))),
    });
    match result {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
