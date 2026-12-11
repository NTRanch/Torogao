//! alsp-bake: the `torogao-alsp/1` command-line
//! converter. Reads an ALSP raw predictor document
//! (`torogao-alsp-raw/1`, emitted by `alsp-oracle` from
//! the native worker's output) and writes the
//! converted 60 Hz track document — the same
//! `torogao-viseme-track/1` shape the Rhubarb and
//! pyoko routes emit.
//!
//! Usage:
//!   alsp-bake <raw-file> <track-file> [--duration <seconds>]
//!             [--smoothing <0..1>] [--kalman]
//!             [--blink-wav <wav-file>] [--blink-seed <int>]
//!             [--blink-report <file>]
//!
//! `--duration` is the source audio's true duration in
//! seconds; absent one, the raw stream's own duration
//! is the converted duration. `--smoothing` is the
//! Savitzky–Golay blend strength (default 0 = off),
//! `--kalman` enables the legacy Kalman leg. The blink
//! overlay is spec-derived, never oracle-verified (see
//! `torogao_viseme::alsp_blink`): `--blink-wav` takes
//! the decoded mono 16 kHz PCM16 WAV the add-on itself
//! would feed the detector, and `--blink-report` also
//! writes the detected blink times and candidate peaks
//! as JSON for spec comparison. The conversion report
//! is printed on stdout — including the channels the
//! mapping table ledgers as unmapped, by name;
//! failures print their `TA-` code on stderr and exit
//! non-zero. The track file is written via a temporary
//! sibling and a rename, so a failed conversion never
//! leaves a partial track.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use torogao_viseme::alsp::{AlspOptions, BlinkOverlay, convert_alsp, parse_raw};
use torogao_viseme::alsp_blink::{
    BlinkParams, band_energy_envelope, candidate_peaks, detect_blink_times,
};
use torogao_viseme::error::{VisemeError, VisemeResult};
use torogao_viseme::{AlspMap, sha256_hex};

fn main() -> ExitCode {
    match run() {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("alsp-bake: {err}");
            ExitCode::FAILURE
        }
    }
}

struct Args {
    raw_path: PathBuf,
    track_path: PathBuf,
    duration: Option<f64>,
    smoothing: f64,
    kalman: bool,
    blink_wav: Option<PathBuf>,
    blink_seed: i64,
    blink_report: Option<PathBuf>,
}

fn run() -> VisemeResult<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let parsed = parse_args(&args)?;
    let bytes = std::fs::read(&parsed.raw_path).map_err(|err| {
        VisemeError::new(
            "TA-IO",
            format!("cannot read raw file {}: {err}", parsed.raw_path.display()),
        )
    })?;
    let raw = parse_raw(&bytes)?;
    let map = AlspMap::load()?;
    let mut options = AlspOptions {
        smoothing_strength: parsed.smoothing,
        kalman: parsed.kalman,
        blink: None,
    };
    if let Some(wav_path) = &parsed.blink_wav {
        let audio = read_wav_16k_mono(wav_path)?;
        let params = BlinkParams {
            seed: parsed.blink_seed,
            ..BlinkParams::default()
        };
        if let Some(report_path) = &parsed.blink_report {
            write_blink_report(report_path, &audio, &params)?;
        }
        options.blink = Some(BlinkOverlay {
            audio_16k: audio,
            params,
        });
    }
    let source_sha256 = sha256_hex(&bytes);
    let track = convert_alsp(&raw, &map, &source_sha256, &options, parsed.duration)?;
    write_atomic(&parsed.track_path, track.to_json().as_bytes())?;
    let report = track.report;
    Ok(format!(
        "converted {} frame(s) from {} native frame(s) at {} Hz: {} channel track(s) -> {}; \
         smoothing {}, kalman {}, blinks {} (spec-derived); \
         unmapped channels (no governed Fac_ home): {}",
        report.frames,
        report.frames_in,
        raw.output_fps(),
        report.tracks_emitted,
        parsed.track_path.display(),
        report.smoothing_strength,
        if report.kalman_applied { "on" } else { "off" },
        report.blinks_applied,
        report.channels_unmapped.join(", ")
    ))
}

fn parse_args(args: &[String]) -> VisemeResult<Args> {
    let usage = "usage: alsp-bake <raw-file> <track-file> [--duration <seconds>] \
                 [--smoothing <0..1>] [--kalman] [--blink-wav <wav-file>] \
                 [--blink-seed <int>] [--blink-report <file>]";
    if args.len() < 2 {
        return Err(VisemeError::new("TA-USAGE", usage));
    }
    let mut parsed = Args {
        raw_path: PathBuf::from(&args[0]),
        track_path: PathBuf::from(&args[1]),
        duration: None,
        smoothing: 0.0,
        kalman: false,
        blink_wav: None,
        blink_seed: 0,
        blink_report: None,
    };
    let mut rest = &args[2..];
    let value_of = |rest: &[String], flag: &str| -> VisemeResult<String> {
        rest.get(1)
            .map(|value| value.to_string())
            .ok_or_else(|| VisemeError::new("TA-USAGE", format!("{flag} needs a value; {usage}")))
    };
    while !rest.is_empty() {
        match rest[0].as_str() {
            "--duration" => {
                let value = value_of(rest, "--duration")?;
                parsed.duration = Some(value.parse().map_err(|_| {
                    VisemeError::new(
                        "TA-USAGE",
                        format!("--duration value {value:?} is not a number"),
                    )
                })?);
                rest = &rest[2..];
            }
            "--smoothing" => {
                let value = value_of(rest, "--smoothing")?;
                parsed.smoothing = value.parse().map_err(|_| {
                    VisemeError::new(
                        "TA-USAGE",
                        format!("--smoothing value {value:?} is not a number"),
                    )
                })?;
                rest = &rest[2..];
            }
            "--kalman" => {
                parsed.kalman = true;
                rest = &rest[1..];
            }
            "--blink-wav" => {
                parsed.blink_wav = Some(PathBuf::from(value_of(rest, "--blink-wav")?));
                rest = &rest[2..];
            }
            "--blink-seed" => {
                let value = value_of(rest, "--blink-seed")?;
                parsed.blink_seed = value.parse().map_err(|_| {
                    VisemeError::new(
                        "TA-USAGE",
                        format!("--blink-seed value {value:?} is not an integer"),
                    )
                })?;
                rest = &rest[2..];
            }
            "--blink-report" => {
                parsed.blink_report = Some(PathBuf::from(value_of(rest, "--blink-report")?));
                rest = &rest[2..];
            }
            other => {
                return Err(VisemeError::new(
                    "TA-USAGE",
                    format!("unknown argument {other:?}; {usage}"),
                ));
            }
        }
    }
    if parsed.blink_report.is_some() && parsed.blink_wav.is_none() {
        return Err(VisemeError::new(
            "TA-USAGE",
            "--blink-report requires --blink-wav",
        ));
    }
    Ok(parsed)
}

/// Reads a PCM16 mono 16 kHz WAV — the decoded form the
/// add-on feeds its blink detector. Anything else is a
/// typed refusal: the detector's constants are stated
/// at 16 kHz and the estate does not silently resample.
fn read_wav_16k_mono(path: &Path) -> VisemeResult<Vec<f64>> {
    let bytes = std::fs::read(path).map_err(|err| {
        VisemeError::new(
            "TA-IO",
            format!("cannot read blink WAV {}: {err}", path.display()),
        )
    })?;
    let bad = |message: &str| {
        VisemeError::new(
            "TA-WAV-INVALID",
            format!("blink WAV {}: {message}", path.display()),
        )
    };
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad("not a RIFF/WAVE file"));
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<&[u8]> = None;
    let mut at = 12usize;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body_start = at + 8;
        let body_end = body_start.saturating_add(size).min(bytes.len());
        match id {
            b"fmt " => {
                if size >= 16 {
                    let body = &bytes[body_start..body_end];
                    fmt = Some((
                        u16::from_le_bytes(body[0..2].try_into().unwrap()),
                        u16::from_le_bytes(body[2..4].try_into().unwrap()),
                        u32::from_le_bytes(body[4..8].try_into().unwrap()),
                        u16::from_le_bytes(body[14..16].try_into().unwrap()),
                    ));
                }
            }
            b"data" => data = Some(&bytes[body_start..body_end]),
            _ => {}
        }
        at = body_start + size + (size % 2);
    }
    let (format, channels, rate, bits) = fmt.ok_or_else(|| bad("no fmt chunk"))?;
    if format != 1 || channels != 1 || rate != 16_000 || bits != 16 {
        return Err(bad(&format!(
            "expected PCM16 mono 16 kHz, got format {format}, {channels} channels, \
             {rate} Hz, {bits} bits"
        )));
    }
    let data = data.ok_or_else(|| bad("no data chunk"))?;
    if data.len() % 2 != 0 {
        return Err(bad("odd data length for PCM16"));
    }
    Ok(data
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]) as f64 / 32_768.0)
        .collect())
}

/// The blink spec-comparison report: the band-energy
/// envelope, its candidate peaks, and the detected
/// blink times for the same audio the overlay consumes.
fn write_blink_report(path: &Path, audio: &[f64], params: &BlinkParams) -> VisemeResult<()> {
    let (envelope, hop_s) = band_energy_envelope(audio, 16_000, params);
    let peaks = candidate_peaks(&envelope, hop_s);
    let times = detect_blink_times(audio, 16_000, params);
    let doc = serde_json::json!({
        "sample_rate": 16_000,
        "hop_seconds": hop_s,
        "envelope": envelope,
        "candidate_peaks": peaks
            .iter()
            .map(|(t, e)| serde_json::json!({"t": t, "energy": e}))
            .collect::<Vec<_>>(),
        "blink_times": times,
        "seed": params.seed,
    });
    let mut text = serde_json::to_string_pretty(&doc).map_err(|err| {
        VisemeError::new("TA-IO", format!("blink report does not serialise: {err}"))
    })?;
    text.push('\n');
    write_atomic(path, text.as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> VisemeResult<()> {
    let mut temp_name = path.as_os_str().to_owned();
    temp_name.push(".tmp");
    let temp = PathBuf::from(temp_name);
    std::fs::write(&temp, bytes).map_err(|err| {
        VisemeError::new("TA-IO", format!("cannot write {}: {err}", temp.display()))
    })?;
    std::fs::rename(&temp, path).map_err(|err| {
        VisemeError::new(
            "TA-IO",
            format!(
                "cannot rename {} to {}: {err}",
                temp.display(),
                path.display()
            ),
        )
    })?;
    Ok(())
}
