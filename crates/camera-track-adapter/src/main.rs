//! CLI for the camera-track adapter.
//!
//!   camera-track-adapter convert --rate NUM/DEN <input.py> <output.clip.json>
//!       Decode + emit a frozen clip; print the conversion
//!       report (d-json) to stdout. The rate is mandatory: the
//!       Voodoo export carries no frame rate and the adapter
//!       never guesses one.
//!   camera-track-adapter dump-ir <input.py>
//!       Print the decoded IR as d-json (the parity surface).
//!   camera-track-adapter inspect <input.py>
//!       Print a one-line-per-field human summary of the IR.
//!
//! Exit codes: 0 ok; 2 usage; 3 decode refusal (named on
//! stderr); 4 I/O error.

use std::process::ExitCode;

use camera_track_adapter::dialect::decode_auto;
use camera_track_adapter::djson::{Value, to_d_json};
use camera_track_adapter::emit::{Rate, emit, report_json};
use camera_track_adapter::track::CameraTrack;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::from(0),
        Err((code, message)) => {
            eprintln!("{message}");
            ExitCode::from(code)
        }
    }
}

fn run(args: &[String]) -> Result<(), (u8, String)> {
    let Some(command) = args.first() else {
        return Err((2, usage()));
    };
    match command.as_str() {
        "convert" => convert(&args[1..]),
        "dump-ir" => dump_ir(&args[1..]),
        "inspect" => inspect(&args[1..]),
        _ => Err((2, usage())),
    }
}

fn usage() -> String {
    "usage:\n  camera-track-adapter convert --rate NUM/DEN <input.py> <output.clip.json>\n  camera-track-adapter dump-ir <input.py>\n  camera-track-adapter inspect <input.py>".to_string()
}

fn read_input(path: &str) -> Result<(String, String), (u8, String)> {
    let bytes = std::fs::read(path).map_err(|e| (4, format!("cannot read {path}: {e}")))?;
    let text = String::from_utf8(bytes).map_err(|_| {
        (
            3,
            format!("REFUSED ADAPT-INPUT-ENCODING: {path} is not UTF-8"),
        )
    })?;
    let stem = std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "camera-track".to_string());
    Ok((text, stem))
}

fn decode(path: &str) -> Result<CameraTrack, (u8, String)> {
    let (text, stem) = read_input(path)?;
    decode_auto(&text, &stem).map_err(|e| (3, format!("REFUSED {e}")))
}

fn convert(args: &[String]) -> Result<(), (u8, String)> {
    let mut rate: Option<Rate> = None;
    let mut positional: Vec<&String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--rate" {
            let value = args
                .get(i + 1)
                .ok_or((2, "--rate needs a NUM/DEN value".to_string()))?;
            rate = Some(parse_rate(value)?);
            i += 2;
        } else {
            positional.push(&args[i]);
            i += 1;
        }
    }
    let rate = rate.ok_or((
        2,
        "convert requires --rate NUM/DEN: the export carries no frame rate \
         and the adapter never guesses one"
            .to_string(),
    ))?;
    if positional.len() != 2 {
        return Err((2, usage()));
    }
    let track = decode(positional[0])?;
    let (doc, report) = emit(&track, rate).map_err(|e| (3, format!("REFUSED {e}")))?;
    let text = to_d_json(&doc);
    std::fs::write(positional[1], format!("{text}\n"))
        .map_err(|e| (4, format!("cannot write {}: {e}", positional[1])))?;
    println!("{}", to_d_json(&report_json(&report)));
    Ok(())
}

fn parse_rate(value: &str) -> Result<Rate, (u8, String)> {
    let bad = || {
        (
            2,
            format!("invalid --rate {value:?}: expected NUM/DEN, both positive"),
        )
    };
    let (num, den) = match value.split_once('/') {
        Some((n, d)) => (
            n.parse::<u32>().map_err(|_| bad())?,
            d.parse::<u32>().map_err(|_| bad())?,
        ),
        None => (value.parse::<u32>().map_err(|_| bad())?, 1),
    };
    if num == 0 || den == 0 {
        return Err(bad());
    }
    Ok(Rate { num, den })
}

fn dump_ir(args: &[String]) -> Result<(), (u8, String)> {
    if args.len() != 1 {
        return Err((2, usage()));
    }
    let track = decode(&args[0])?;
    println!("{}", to_d_json(&ir_json(&track)));
    Ok(())
}

fn inspect(args: &[String]) -> Result<(), (u8, String)> {
    if args.len() != 1 {
        return Err((2, usage()));
    }
    let track = decode(&args[0])?;
    println!("dialect: {}", track.dialect);
    println!("name: {}", track.name);
    if let Some(first) = track.frames.first() {
        println!(
            "frames: {} ({}..={})",
            track.frames.len(),
            first.frame,
            track.frames.last().expect("non-empty").frame
        );
    }
    println!(
        "statics: lens {} shift ({}, {}) clip ({}, {})",
        track.statics.lens,
        track.statics.shift_x,
        track.statics.shift_y,
        track.statics.clip_start,
        track.statics.clip_end
    );
    println!(
        "helper: {}",
        if track.helper.is_some() {
            "present"
        } else {
            "absent"
        }
    );
    println!(
        "cloud: present {} parsed {} vertices {}",
        track.cloud.present,
        track.cloud.parsed,
        track.cloud.vertices.len()
    );
    for note in &track.header_notes {
        println!("note: {note}");
    }
    Ok(())
}

/// The IR as a d-json document: the parity surface the Python
/// reference decode is compared against, field by field.
fn ir_json(track: &CameraTrack) -> Value {
    let frames = track
        .frames
        .iter()
        .map(|f| {
            Value::obj(vec![
                ("frame", Value::Int(f.frame)),
                ("lens", Value::Float(f.lens)),
                (
                    "matrix_rows",
                    Value::Arr(
                        f.matrix_rows
                            .iter()
                            .map(|row| Value::Arr(row.iter().map(|v| Value::Float(*v)).collect()))
                            .collect(),
                    ),
                ),
            ])
        })
        .collect();
    let helper = match &track.helper {
        Some(h) => Value::obj(vec![
            (
                "location",
                Value::Arr(h.location.iter().map(|v| Value::Float(*v)).collect()),
            ),
            (
                "rotation_euler",
                Value::Arr(h.rotation_euler.iter().map(|v| Value::Float(*v)).collect()),
            ),
            (
                "scale",
                Value::Arr(h.scale.iter().map(|v| Value::Float(*v)).collect()),
            ),
        ]),
        None => Value::Null,
    };
    Value::obj(vec![
        (
            "cloud",
            Value::obj(vec![
                ("parsed", Value::Bool(track.cloud.parsed)),
                ("present", Value::Bool(track.cloud.present)),
                ("sha256", Value::Str(track.cloud.sha256.clone())),
                (
                    "vertices",
                    Value::Arr(
                        track
                            .cloud
                            .vertices
                            .iter()
                            .map(|v| Value::Arr(v.iter().map(|x| Value::Float(*x)).collect()))
                            .collect(),
                    ),
                ),
            ]),
        ),
        ("dialect", Value::Str(track.dialect.to_string())),
        ("frames", Value::Arr(frames)),
        ("helper", helper),
        ("name", Value::Str(track.name.clone())),
        (
            "statics",
            Value::obj(vec![
                ("clip_end", Value::Float(track.statics.clip_end)),
                ("clip_start", Value::Float(track.statics.clip_start)),
                ("lens", Value::Float(track.statics.lens)),
                ("shift_x", Value::Float(track.statics.shift_x)),
                ("shift_y", Value::Float(track.statics.shift_y)),
            ]),
        ),
    ])
}
