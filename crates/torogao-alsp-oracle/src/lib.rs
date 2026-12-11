//! The ALSP oracle driver: authoring-time only.
//!
//! ALSP's predictor is a native binary
//! (`wavlm_blendshape_predictor`, from Audio Lip Sync
//! Pro 0.1.3, MIT © 2024 Nick Fisher / Avinium) running
//! two ONNX models — a WavLM backbone and an int8 UNet
//! head — that emit a float32 [T, 61] LiveLink/ARKit
//! blendshape stream. Like Rhubarb on the
//! `torogao-viseme/1` route, that binary is an
//! authoring-time oracle: nothing shipped depends on
//! it. This crate drives it over its JSON-lines worker
//! protocol (protocol 1) and renders its output as the
//! `torogao-alsp-raw/1` document the deterministic
//! converter (`torogao_viseme::alsp`) consumes.
//!
//! The models never enter the repo. They were
//! extracted from the held trial artefact (their
//! SHA-256 verified against the artefact's own
//! embedded-models manifest) and scanned by the estate
//! model gate — verdict PASS, model-gate v1.5 — before
//! first load. Inference-only, hash-pinned, never
//! training data (the lane law). The build record
//! lives in
//! `~/workspace/gumroad-extraction-decisions-20261209/`.
//!
//! Edition limits live in the worker binary, not
//! here: the trial build caps audio at 3 seconds and
//! gates the blink overlay off. This crate reports the
//! edition it observed (`full_version` in the ready
//! message) and enforces nothing itself.

#![forbid(unsafe_code)]

use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use torogao_viseme::AlspRaw;

/// Channels in the predictor's stream.
const CHANNEL_COUNT: usize = 61;
/// How long the worker gets to load its models and
/// answer the ready handshake.
const READY_TIMEOUT: Duration = Duration::from_secs(180);
/// How long one prediction may run.
const PREDICT_TIMEOUT: Duration = Duration::from_secs(180);

/// A typed oracle failure: a stable `TO-` code plus a
/// human message, in the estate's error shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OracleError {
    code: String,
    message: String,
}

impl OracleError {
    /// Builds an error with a stable code.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> OracleError {
        OracleError {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The stable error code (`TO-...`).
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The human-readable message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for OracleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for OracleError {}

/// The oracle's result type.
pub type OracleResult<T> = Result<T, OracleError>;

/// What one worker run produced.
#[derive(Debug, Clone, PartialEq)]
pub struct OracleRun {
    /// The raw document, ready for the converter.
    pub raw: AlspRaw,
    /// The worker's edition: `false` is the trial build
    /// (3-second cap, blink overlay gated off).
    pub full_version: bool,
    /// The worker protocol version (1).
    pub protocol: u64,
}

/// Runs the worker over one WAV file and returns the
/// raw document. The WAV is the decoded mono 16 kHz
/// form the add-on itself prepares; duration limits
/// are the worker's own (trial: 3 s), surfaced as
/// `TO-WORKER-ERROR` when hit.
pub fn run_worker(binary: &Path, wav: &Path) -> OracleResult<OracleRun> {
    let output_path = temp_output_path();
    let result = run_worker_inner(binary, wav, &output_path);
    let _ = std::fs::remove_file(&output_path);
    result
}

fn run_worker_inner(binary: &Path, wav: &Path, output_path: &Path) -> OracleResult<OracleRun> {
    let mut child = Command::new(binary)
        .arg("--worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| {
            OracleError::new(
                "TO-WORKER-SPAWN",
                format!("cannot spawn worker {}: {err}", binary.display()),
            )
        })?;
    let mut stdin = child.stdin.take().expect("stdin piped");
    let stdout = child.stdout.take().expect("stdout piped");
    // Drain stderr so a chatty worker cannot block on a
    // full pipe; the tail is quoted in failure messages.
    let stderr = child.stderr.take().expect("stderr piped");
    let (err_tx, err_rx) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        let mut reader = stderr;
        let _ = reader.read_to_end(&mut buf);
        if buf.len() > 8192 {
            buf.drain(..buf.len() - 8192);
        }
        let _ = err_tx.send(buf);
    });
    let (line_tx, line_rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if line_tx.send(line).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let stderr_tail = |child: &mut Child| -> String {
        let _ = child.kill();
        match err_rx.recv_timeout(Duration::from_secs(2)) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).trim().to_string(),
            Err(_) => String::new(),
        }
    };

    // Ready handshake.
    let ready_line = next_line(&line_rx, READY_TIMEOUT).map_err(|err| {
        let tail = stderr_tail(&mut child);
        OracleError::new(
            err.code,
            format!("{} (worker stderr tail: {tail})", err.message),
        )
    })?;
    let ready: serde_json::Value = serde_json::from_str(&ready_line).map_err(|err| {
        OracleError::new(
            "TO-WORKER-PROTOCOL",
            format!("ready message does not parse: {err}"),
        )
    })?;
    if ready["type"] == "error" {
        let message = ready["message"].as_str().unwrap_or("unknown error");
        return Err(OracleError::new(
            "TO-WORKER-ERROR",
            format!("worker refused to start: {message}"),
        ));
    }
    if ready["type"] != "ready" {
        let _ = child.kill();
        return Err(OracleError::new(
            "TO-WORKER-PROTOCOL",
            format!("first worker message is not ready: {ready_line}"),
        ));
    }
    let protocol = ready["protocol"].as_u64().unwrap_or(0);
    if protocol != 1 {
        let _ = child.kill();
        return Err(OracleError::new(
            "TO-WORKER-PROTOCOL",
            format!("worker protocol {protocol} is not 1"),
        ));
    }
    let full_version = ready["full_version"].as_bool().unwrap_or(false);
    // The ready message omits output_fps on some
    // builds; the reference client defaults to 50.
    let output_fps = ready["output_fps"].as_u64().unwrap_or(50);
    if output_fps != 50 && output_fps != 60 {
        let _ = child.kill();
        return Err(OracleError::new(
            "TO-WORKER-PROTOCOL",
            format!("worker reports output_fps {output_fps}, not a worker rate (50 or 60)"),
        ));
    }

    // One prediction request.
    let request = serde_json::json!({
        "id": 1,
        "args": [
            "--input",
            wav.to_string_lossy(),
            "--output",
            output_path.to_string_lossy(),
            "--format",
            "npy",
        ],
    });
    send_line(&mut stdin, &request.to_string())?;
    loop {
        let line = next_line(&line_rx, PREDICT_TIMEOUT)?;
        let message: serde_json::Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(_) => continue, // not every line is JSON; the response is.
        };
        if message["id"].as_u64() != Some(1) {
            continue;
        }
        if message["ok"].as_bool() != Some(true) {
            let detail = message["error"].as_str().unwrap_or("unknown error");
            let _ = send_line(&mut stdin, "{\"id\":2,\"command\":\"shutdown\"}");
            let _ = child.kill();
            return Err(OracleError::new(
                "TO-WORKER-ERROR",
                format!("worker prediction failed: {detail}"),
            ));
        }
        break;
    }
    let _ = send_line(&mut stdin, "{\"id\":2,\"command\":\"shutdown\"}");
    wait_for_exit(&mut child);

    let bytes = std::fs::read(output_path).map_err(|err| {
        OracleError::new(
            "TO-IO",
            format!("cannot read worker output {}: {err}", output_path.display()),
        )
    })?;
    let frames = parse_npy(&bytes)?;
    let raw = AlspRaw::from_frames(output_fps as u32, frames).map_err(|err| {
        OracleError::new(
            "TO-RAW-INVALID",
            format!("worker output fails raw validation: {err}"),
        )
    })?;
    Ok(OracleRun {
        raw,
        full_version,
        protocol,
    })
}

fn temp_output_path() -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("alsp-oracle-{}-output.npy", std::process::id()));
    path
}

fn send_line(stdin: &mut std::process::ChildStdin, line: &str) -> OracleResult<()> {
    stdin
        .write_all(line.as_bytes())
        .and_then(|()| stdin.write_all(b"\n"))
        .and_then(|()| stdin.flush())
        .map_err(|err| {
            OracleError::new(
                "TO-WORKER-PROTOCOL",
                format!("cannot write to worker: {err}"),
            )
        })
}

fn next_line(rx: &mpsc::Receiver<String>, timeout: Duration) -> OracleResult<String> {
    match rx.recv_timeout(timeout) {
        Ok(line) => Ok(line),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(OracleError::new(
            "TO-WORKER-TIMEOUT",
            format!("worker did not answer within {}s", timeout.as_secs()),
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(OracleError::new(
            "TO-WORKER-PROTOCOL",
            "worker closed its output stream early",
        )),
    }
}

fn wait_for_exit(child: &mut Child) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
    }
}

/// Parses the worker's `.npy` output: a version-1/2/3
/// NumPy array file holding a C-order `<f4` array of
/// shape (T, 61). Anything else is a typed refusal —
/// the format is the worker's contract, and a drift in
/// it must be loud, not absorbed.
pub fn parse_npy(bytes: &[u8]) -> OracleResult<Vec<[f64; CHANNEL_COUNT]>> {
    let bad = |message: &str| OracleError::new("TO-NPY-INVALID", message.to_string());
    if bytes.len() < 10 || &bytes[0..6] != b"\x93NUMPY" {
        return Err(bad("not an .npy file (bad magic)"));
    }
    let major = bytes[6];
    let (header_len, header_start) = match major {
        1 => {
            if bytes.len() < 10 {
                return Err(bad("truncated .npy header"));
            }
            (u16::from_le_bytes([bytes[8], bytes[9]]) as usize, 10usize)
        }
        2 | 3 => {
            if bytes.len() < 12 {
                return Err(bad("truncated .npy header"));
            }
            (
                u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize,
                12usize,
            )
        }
        other => return Err(bad(&format!("unsupported .npy version {other}"))),
    };
    let header_end = header_start
        .checked_add(header_len)
        .filter(|end| *end <= bytes.len())
        .ok_or_else(|| bad("header length runs past the file"))?;
    let header = std::str::from_utf8(&bytes[header_start..header_end])
        .map_err(|_| bad("header is not UTF-8"))?;
    if !header.contains("'descr': '<f4'") && !header.contains("\"descr\": \"<f4\"") {
        return Err(bad(&format!("array descr is not '<f4': {header}")));
    }
    if !header.contains("'fortran_order': False") {
        return Err(bad(&format!("array is not C-order: {header}")));
    }
    let shape_at = header
        .find("'shape':")
        .ok_or_else(|| bad(&format!("header carries no shape: {header}")))?;
    let open = header[shape_at..]
        .find('(')
        .ok_or_else(|| bad("shape is not a tuple"))?
        + shape_at;
    let close = header[open..]
        .find(')')
        .ok_or_else(|| bad("shape tuple does not close"))?
        + open;
    let dims: Vec<&str> = header[open + 1..close]
        .split(',')
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect();
    if dims.len() != 2 {
        return Err(bad(&format!("shape is not 2-D: {}", &header[open..=close])));
    }
    let frames: usize = dims[0]
        .parse()
        .map_err(|_| bad("frame count does not parse"))?;
    let channels: usize = dims[1]
        .parse()
        .map_err(|_| bad("channel count does not parse"))?;
    if channels != CHANNEL_COUNT {
        return Err(bad(&format!(
            "array carries {channels} channels, expected {CHANNEL_COUNT}"
        )));
    }
    if frames == 0 {
        return Err(bad("array carries no frames"));
    }
    let data = &bytes[header_end..];
    let expected = frames * CHANNEL_COUNT * 4;
    if data.len() != expected {
        return Err(bad(&format!(
            "data section is {} bytes, expected {expected} for ({frames}, {CHANNEL_COUNT})",
            data.len()
        )));
    }
    let mut out: Vec<[f64; CHANNEL_COUNT]> = Vec::with_capacity(frames);
    for frame in data.chunks_exact(CHANNEL_COUNT * 4) {
        let mut row = [0.0f64; CHANNEL_COUNT];
        for (channel, cell) in row.iter_mut().enumerate() {
            let start = channel * 4;
            *cell = f64::from(f32::from_le_bytes([
                frame[start],
                frame[start + 1],
                frame[start + 2],
                frame[start + 3],
            ]));
        }
        out.push(row);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::parse_npy;

    /// Builds a minimal .npy v1.0 file: header padded
    /// with spaces to a 64-byte total alignment, as
    /// numpy writes it.
    fn npy(frames: &[[f64; 61]]) -> Vec<u8> {
        let dict = format!(
            "{{'descr': '<f4', 'fortran_order': False, 'shape': ({}, 61), }}",
            frames.len()
        );
        let mut header = dict.into_bytes();
        // Magic (6) + version (2) + header len (2) +
        // header must align to 64.
        let total = 10 + header.len() + 1;
        let pad = (64 - (total % 64)) % 64;
        header.extend(std::iter::repeat_n(b' ', pad));
        header.push(b'\n');
        let mut out = Vec::new();
        out.extend_from_slice(b"\x93NUMPY");
        out.extend_from_slice(&[1, 0]);
        out.extend_from_slice(&(header.len() as u16).to_le_bytes());
        out.extend_from_slice(&header);
        for frame in frames {
            for value in frame {
                out.extend_from_slice(&(*value as f32).to_le_bytes());
            }
        }
        out
    }

    #[test]
    fn npy_round_trip() {
        let mut a = [0.0f64; 61];
        a[17] = 0.5;
        let mut b = [0.0f64; 61];
        b[0] = 1.0;
        let parsed = parse_npy(&npy(&[a, b])).expect("parses");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0][17], 0.5);
        assert_eq!(parsed[1][0], 1.0);
    }

    #[test]
    fn npy_bad_magic_is_refused() {
        let err = parse_npy(b"not an npy file at all").expect_err("must refuse");
        assert_eq!(err.code(), "TO-NPY-INVALID");
    }

    #[test]
    fn npy_truncated_data_is_refused() {
        let mut bytes = npy(&[[0.0f64; 61]; 2]);
        bytes.truncate(bytes.len() - 4);
        let err = parse_npy(&bytes).expect_err("must refuse");
        assert_eq!(err.code(), "TO-NPY-INVALID");
    }
}
