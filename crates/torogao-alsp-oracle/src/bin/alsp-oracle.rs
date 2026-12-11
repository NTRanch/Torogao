//! alsp-oracle: the ALSP route's authoring-time
//! oracle driver. Runs the native
//! `wavlm_blendshape_predictor` worker over a WAV file
//! and writes the `torogao-alsp-raw/1` document
//! `alsp-bake` consumes.
//!
//! Usage:
//!   alsp-oracle <worker-binary> <wav-file> <raw-file>
//!
//! The WAV is the decoded mono 16 kHz PCM16 form the
//! add-on itself prepares. Edition limits live in the
//! worker: the trial build caps audio at 3 seconds and
//! gates the blink overlay off (the overlay is
//! therefore spec-derived in the converter, never
//! oracle-verified). The report names the edition
//! observed. The raw file is written via a temporary
//! sibling and a rename, so a failed run never leaves
//! a partial document.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use torogao_alsp_oracle::{OracleError, OracleResult, run_worker};
use torogao_viseme::sha256_hex;

fn main() -> ExitCode {
    match run() {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("alsp-oracle: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> OracleResult<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 3 {
        return Err(OracleError::new(
            "TO-USAGE",
            "usage: alsp-oracle <worker-binary> <wav-file> <raw-file>",
        ));
    }
    let binary = Path::new(&args[0]);
    let wav = Path::new(&args[1]);
    let raw_path = Path::new(&args[2]);
    let run = run_worker(binary, wav)?;
    let json = run.raw.to_json();
    write_atomic(raw_path, json.as_bytes())?;
    Ok(format!(
        "worker (protocol {}) predicted {} frame(s) at {} Hz from {} -> {}; \
         edition: {}; raw sha256 {}",
        run.protocol,
        run.raw.frame_count(),
        run.raw.output_fps(),
        wav.display(),
        raw_path.display(),
        if run.full_version {
            "full"
        } else {
            "TRIAL (3 s cap; blink overlay gated off in the worker)"
        },
        sha256_hex(json.as_bytes()),
    ))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> OracleResult<()> {
    let mut temp_name = path.as_os_str().to_owned();
    temp_name.push(".tmp");
    let temp = PathBuf::from(temp_name);
    std::fs::write(&temp, bytes).map_err(|err| {
        OracleError::new("TO-IO", format!("cannot write {}: {err}", temp.display()))
    })?;
    std::fs::rename(&temp, path).map_err(|err| {
        OracleError::new(
            "TO-IO",
            format!(
                "cannot rename {} to {}: {err}",
                temp.display(),
                path.display()
            ),
        )
    })?;
    Ok(())
}
