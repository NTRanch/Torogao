//! Bounded subprocess execution for stage tools (Blender
//! scripts, Meshroom). Tiger Style rules: argv is passed as
//! separate values (never through a shell), stdout/stderr are
//! drained with byte caps, a deadline kills the child, and the
//! child is always reaped.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::error::{MeshfitError, Result};

/// Default per-stage deadline: 30 minutes. Blender conform runs
/// on character meshes sit far below this; the bound exists so
/// a wedged stage cannot hold the pipeline forever.
pub const STAGE_DEADLINE_MS: u64 = 30 * 60 * 1000;

/// Default combined stdout+stderr capture cap per stage.
pub const STAGE_OUTPUT_BYTES_MAX: usize = 16 * 1024 * 1024;

/// The outcome of a bounded run.
pub struct StageOutput {
    /// Exit code, when the process exited normally.
    pub exit_code: Option<i32>,
    /// Captured stdout (truncated at the cap, with the
    /// truncation recorded in `truncated`).
    pub stdout: String,
    /// Captured stderr, same treatment.
    pub stderr: String,
    /// True when either stream hit the capture cap.
    pub truncated: bool,
}

fn drain(
    stream: impl Read + Send + 'static,
    cap: usize,
) -> std::thread::JoinHandle<(Vec<u8>, bool)> {
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let mut truncated = false;
        let mut reader = stream;
        let mut chunk = [0u8; 8192];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    if buffer.len() < cap {
                        let take = (cap - buffer.len()).min(read);
                        buffer.extend_from_slice(&chunk[..take]);
                        if take < read {
                            truncated = true;
                        }
                    } else {
                        truncated = true;
                    }
                }
                Err(_) => break,
            }
        }
        (buffer, truncated)
    })
}

/// Run `tool` with `argv`, bounded by deadline and output caps.
///
/// Refuses (typed error) when the tool cannot be spawned or the
/// deadline expires; a non-zero exit is NOT an error here — it
/// is reported in the outcome and the caller decides what it
/// means for its stage.
pub fn run_bounded(tool: &'static str, argv: &[String], deadline_ms: u64) -> Result<StageOutput> {
    run_bounded_in(tool, argv, deadline_ms, None)
}

/// [`run_bounded`] with an optional working directory for the
/// child (the OptCuts stage binary writes its outputs into its
/// working directory).
pub fn run_bounded_in(
    tool: &'static str,
    argv: &[String],
    deadline_ms: u64,
    cwd: Option<&Path>,
) -> Result<StageOutput> {
    assert!(
        !argv.is_empty(),
        "run_bounded needs at least the program name"
    );
    let mut command = Command::new(&argv[0]);
    command.args(&argv[1..]);
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| MeshfitError::Subprocess {
            tool,
            detail: format!("spawn {}: {err}", argv[0]),
        })?;
    let stdout_pipe = child.stdout.take().expect("piped stdout");
    let stderr_pipe = child.stderr.take().expect("piped stderr");
    let stdout_thread = drain(stdout_pipe, STAGE_OUTPUT_BYTES_MAX);
    let stderr_thread = drain(stderr_pipe, STAGE_OUTPUT_BYTES_MAX);
    let deadline = Instant::now() + Duration::from_millis(deadline_ms);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(MeshfitError::Subprocess {
                        tool,
                        detail: format!("deadline {deadline_ms} ms exceeded; child killed"),
                    });
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(err) => {
                return Err(MeshfitError::Subprocess {
                    tool,
                    detail: format!("wait: {err}"),
                });
            }
        }
    };
    let (stdout_bytes, stdout_truncated) = stdout_thread.join().unwrap_or((Vec::new(), true));
    let (stderr_bytes, stderr_truncated) = stderr_thread.join().unwrap_or((Vec::new(), true));
    Ok(StageOutput {
        exit_code: status.code(),
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        truncated: stdout_truncated || stderr_truncated,
    })
}
