//! The generative candidate routes: M1 A-pose redraw and M4b
//! wide-surface completion, behind one named interface.
//!
//! Estate generator policy binds this module: image work originates
//! with the estate's own generation routes, and edits on an existing
//! canvas run through the primo-local Qwen edit route — the route of
//! record this adapter drives (`edit-local.py`, the estate's local
//! edit driver over its provenance-verified local stack; Qwen
//! Research License, internal and non-commercial only). Both
//! mechanisms here are edits on an existing canvas — a redraw of the
//! intake illustration into an A-pose, and a completion of a hidden
//! surface — so both go through that route. Nothing here calls a
//! hosted API: the estate's no-spend rule holds that a paid-only
//! capability does not count as had, and this lane substitutes
//! nothing.
//!
//! Everything the route produces is a CANDIDATE. Filing, labelling,
//! and the anchor's protection live in [`crate::candidates`]; this
//! module only produces bytes plus the provenance of their making.
//!
//! The route's model stack was gated into the estate at its own
//! landing (provenance manifest of record, verified by the driver
//! itself before every run: it refuses unprovenanced or
//! hash-mismatched components). This adapter therefore loads no
//! model artefact itself; it invokes the gated driver and inherits
//! that gate. A driver that is absent or refuses is a typed
//! [`GenError::RouteUnavailable`] / [`GenError::DriverFailed`],
//! never a silent fallback.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The primo-local edit route's driver, of record.
pub const DEFAULT_DRIVER_PATH: &str =
    "/home/phaedrus/.local/share/pax/primo-local-edit-route-20261127/edit-local.py";
/// Route slug recorded on every candidate this adapter produces.
pub const ROUTE_SLUG: &str = "qwen-edit-local";
/// Human name of the route, recorded on candidates.
pub const ROUTE_LABEL: &str = "primo-local Qwen edit route (edit-local.py)";
/// Licence fence carried by every candidate from this route.
pub const LICENCE_FENCE: &str =
    "Qwen Research License — internal, non-commercial; candidate material only";
/// One strike's deadline. The route's faithful configuration is
/// measured at ~100 s for a 1280x1600 canvas; the deadline carries
/// generous headroom for larger canvases and a cold server start.
pub const STRIKE_DEADLINE_SECONDS: u64 = 900;
/// Cap on each of the driver's captured stdout/stderr, in bytes.
pub const DRIVER_OUTPUT_BYTES_MAX: usize = 1024 * 1024;
/// Cap on a produced candidate's PNG size, in bytes.
pub const CANDIDATE_BYTES_MAX: usize = 256 * 1024 * 1024;

/// A request for the M1 leg: redraw this canvas into an A-pose.
#[derive(Debug, Clone)]
pub struct RedrawRequest {
    /// The intake illustration (PNG on disk; the route reads it).
    pub canvas_png: PathBuf,
    /// Fixed seed: the route is deterministic, a seed replays.
    pub seed: u32,
}

/// A request for the M4b leg: complete one hidden wide surface.
#[derive(Debug, Clone)]
pub struct CompletionRequest {
    /// The canvas showing the character (PNG on disk).
    pub canvas_png: PathBuf,
    /// The surface to complete, in words ("the back of the left
    /// arm, full length", "the back panel of the hair").
    pub surface: String,
    /// Fixed seed: the route is deterministic, a seed replays.
    pub seed: u32,
}

/// One produced candidate image plus its making.
#[derive(Debug, Clone)]
pub struct GeneratedImage {
    /// The candidate PNG's bytes.
    pub png_bytes: Vec<u8>,
    /// Producing route slug ([`ROUTE_SLUG`] for the estate route).
    pub route: &'static str,
    /// Producing route label, for the candidate manifest.
    pub route_label: &'static str,
    /// The seed the strike ran with.
    pub seed: u32,
    /// The licence fence the output carries.
    pub licence_fence: &'static str,
}

/// A generation failure. Every variant is a stop with a named
/// reason; there is no fallback route behind any of them.
#[derive(Debug)]
pub enum GenError {
    /// The route cannot be driven from here (driver absent, work
    /// directory unusable). The reason says which.
    RouteUnavailable {
        /// Why the route is unavailable.
        reason: String,
    },
    /// The driver ran and failed (including its own provenance
    /// refusal, which surfaces here with its message).
    DriverFailed {
        /// Process exit code, or -1 when killed by a signal.
        status: i32,
        /// The tail of the driver's stderr, bounded.
        stderr_tail: String,
    },
    /// The strike exceeded its deadline and was stopped.
    TimedOut {
        /// The deadline that was exceeded, in seconds.
        deadline_seconds: u64,
    },
    /// The driver reported success but produced no output file.
    OutputMissing {
        /// The output prefix the driver was given.
        prefix: String,
    },
    /// Local I/O failed around the driver invocation.
    Io(std::io::Error),
}

impl fmt::Display for GenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GenError::RouteUnavailable { reason } => {
                write!(f, "generation route unavailable: {reason}")
            }
            GenError::DriverFailed {
                status,
                stderr_tail,
            } => {
                write!(f, "edit driver failed (exit {status}): {stderr_tail}")
            }
            GenError::TimedOut { deadline_seconds } => {
                write!(
                    f,
                    "generation strike exceeded its {deadline_seconds} s deadline"
                )
            }
            GenError::OutputMissing { prefix } => {
                write!(f, "edit driver produced no output for prefix {prefix}")
            }
            GenError::Io(error) => write!(f, "generation i/o: {error}"),
        }
    }
}

impl std::error::Error for GenError {}

impl From<std::io::Error> for GenError {
    fn from(error: std::io::Error) -> Self {
        GenError::Io(error)
    }
}

/// The named interface both generative legs sit behind. The estate
/// route implements it; tests and future routes implement it too.
pub trait CandidateGenerator {
    /// M1: redraw the request's canvas into an A-pose candidate.
    fn redraw_a_pose(&self, request: &RedrawRequest) -> Result<GeneratedImage, GenError>;

    /// M4b: complete the request's named hidden surface into a
    /// full-size candidate.
    fn complete_surface(&self, request: &CompletionRequest) -> Result<GeneratedImage, GenError>;
}

/// The A-pose redraw instruction, fixed text: the redraw target is
/// the intake checklist's own criteria, stated as a pose.
pub const A_POSE_PROMPT: &str = "Redraw the character in a neutral A-pose for puppet \
    decomposition: full body visible from head to feet, standing straight and facing \
    the viewer, both arms lowered and angled slightly away from the body, both eyes \
    open, plain solid background. Preserve the character's identity, face, hairstyle, \
    outfit and colours exactly.";

/// The wide-surface completion instruction for one named surface.
pub fn completion_prompt(surface: &str) -> String {
    format!(
        "Complete the hidden surface: {surface}. Paint that surface in full, at full \
         size, colour- and shape-matched to the visible parts of the character in \
         this image, as the replacement texture for the occluded region. Preserve \
         the character's identity, outfit and colours exactly."
    )
}

/// The estate's local edit route, driven as a subprocess.
///
/// Construction checks the driver exists; a missing driver is
/// [`GenError::RouteUnavailable`] at construction time, so a lane
/// learns the route is undrivable before it plans strikes around
/// it. The driver itself starts its local server on the estate's
/// GPU of record, verifies its stack against its provenance
/// manifest before running, and composites masked edits so pixels
/// outside an edit mask are the original canvas exactly.
pub struct QwenEditRoute {
    driver: PathBuf,
    work_dir: PathBuf,
    output_dir: PathBuf,
    python: PathBuf,
}

impl QwenEditRoute {
    /// Bind the route at its path of record with the given work
    /// directory (prompt files and strike outputs live there).
    pub fn at_default_path(work_dir: PathBuf) -> Result<Self, GenError> {
        Self::new(PathBuf::from(DEFAULT_DRIVER_PATH), work_dir)
    }

    /// Bind the route at an explicit driver path.
    pub fn new(driver: PathBuf, work_dir: PathBuf) -> Result<Self, GenError> {
        if !driver.is_file() {
            return Err(GenError::RouteUnavailable {
                reason: format!("edit driver not found at {}", driver.display()),
            });
        }
        std::fs::create_dir_all(&work_dir)?;
        let work_dir = std::path::absolute(&work_dir)?;
        // The driver's server writes strike outputs under the
        // route's own output directory (see find_output).
        let output_dir = driver
            .parent()
            .map(|dir| dir.join("output"))
            .unwrap_or_else(|| PathBuf::from("output"));
        Ok(QwenEditRoute {
            driver,
            work_dir,
            output_dir,
            python: PathBuf::from("python3"),
        })
    }

    /// Run one edit strike: write the prompt, invoke the driver
    /// with separate argv (never a shell), enforce the deadline,
    /// and collect the composited output PNG.
    ///
    /// The output prefix is passed as a path RELATIVE to the
    /// route's output directory, in this adapter's own `l2d-intake`
    /// subdirectory: the driver's server refuses to save outside
    /// its output folder, so an absolute or caller-relative prefix
    /// either errors or lands somewhere the caller did not choose
    /// (both shapes found by the lane's proof runs, 2026-12-15).
    fn strike(
        &self,
        canvas: &Path,
        prompt: &str,
        seed: u32,
        tag: &str,
    ) -> Result<Vec<u8>, GenError> {
        let prompt_path = self.work_dir.join(format!("prompt-{tag}-{seed}.txt"));
        write_atomic(&prompt_path, prompt.as_bytes())?;
        let prefix = format!("l2d-intake/strike-{tag}-{seed}");
        let mut command = Command::new(&self.python);
        command
            .arg(&self.driver)
            .arg("edit")
            .arg(canvas)
            .arg(&prompt_path)
            .arg(&prefix)
            .arg("--seed")
            .arg(seed.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let output = run_bounded(&mut command)?;
        if output.status != 0 {
            return Err(GenError::DriverFailed {
                status: output.status,
                stderr_tail: tail(&output.stderr, 512),
            });
        }
        let produced = self.find_output(&prefix)?;
        let bytes = read_capped(&produced)?;
        // The filed candidate carries the bytes onward; the
        // route-output copy is a duplicate and is removed.
        let _ = std::fs::remove_file(&produced);
        Ok(bytes)
    }
}

impl CandidateGenerator for QwenEditRoute {
    fn redraw_a_pose(&self, request: &RedrawRequest) -> Result<GeneratedImage, GenError> {
        let png_bytes = self.strike(&request.canvas_png, A_POSE_PROMPT, request.seed, "apose")?;
        Ok(GeneratedImage {
            png_bytes,
            route: ROUTE_SLUG,
            route_label: ROUTE_LABEL,
            seed: request.seed,
            licence_fence: LICENCE_FENCE,
        })
    }

    fn complete_surface(&self, request: &CompletionRequest) -> Result<GeneratedImage, GenError> {
        let prompt = completion_prompt(&request.surface);
        let png_bytes = self.strike(&request.canvas_png, &prompt, request.seed, "surface")?;
        Ok(GeneratedImage {
            png_bytes,
            route: ROUTE_SLUG,
            route_label: ROUTE_LABEL,
            seed: request.seed,
            licence_fence: LICENCE_FENCE,
        })
    }
}

/// Captured output of a bounded subprocess run.
struct BoundedOutput {
    status: i32,
    stderr: Vec<u8>,
}

/// Spawn, drain both pipes on reader threads (a full pipe must
/// never deadlock the strike), poll for exit against the strike
/// deadline, and kill on expiry.
fn run_bounded(command: &mut Command) -> Result<BoundedOutput, GenError> {
    let mut child = command.spawn()?;
    let mut stdout_pipe = child.stdout.take().expect("stdout piped");
    let mut stderr_pipe = child.stderr.take().expect("stderr piped");
    let stdout_thread = std::thread::spawn(move || read_capped_stream(&mut stdout_pipe));
    let stderr_thread = std::thread::spawn(move || read_capped_stream(&mut stderr_pipe));
    let deadline = Instant::now() + Duration::from_secs(STRIKE_DEADLINE_SECONDS);
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status.code().unwrap_or(-1),
            None => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stdout_thread.join();
                    let _ = stderr_thread.join();
                    return Err(GenError::TimedOut {
                        deadline_seconds: STRIKE_DEADLINE_SECONDS,
                    });
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    };
    let _ = stdout_thread.join();
    let stderr = stderr_thread.join().unwrap_or_default();
    Ok(BoundedOutput { status, stderr })
}

impl QwenEditRoute {
    /// The driver's output for a strike, under the route's output
    /// directory: the composited PNG when the strike carried a
    /// mask, else the raw strike PNG. The driver names them
    /// `<prefix>_comp.png` and `<prefix>_NNNNN_.png`.
    fn find_output(&self, prefix: &str) -> Result<PathBuf, GenError> {
        let base = self.output_dir.join(prefix);
        let composited = PathBuf::from(format!("{}_comp.png", base.display()));
        if composited.is_file() {
            return Ok(composited);
        }
        let (Some(dir), Some(stem)) = (base.parent(), base.file_name()) else {
            return Err(GenError::OutputMissing {
                prefix: prefix.to_string(),
            });
        };
        let stem = stem.to_string_lossy();
        let mut raw: Option<PathBuf> = None;
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(stem.as_ref()) && name.ends_with(".png") {
                raw = Some(entry.path());
            }
        }
        raw.ok_or_else(|| GenError::OutputMissing {
            prefix: prefix.to_string(),
        })
    }
}

fn read_capped(path: &Path) -> Result<Vec<u8>, GenError> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take((CANDIDATE_BYTES_MAX + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > CANDIDATE_BYTES_MAX {
        return Err(GenError::RouteUnavailable {
            reason: format!("candidate at {} exceeds the byte cap", path.display()),
        });
    }
    Ok(bytes)
}

/// Write via a sibling temp file and rename, so a reader never
/// sees a half-written prompt or candidate.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, path)
}

/// Drain a pipe, keeping at most [`DRIVER_OUTPUT_BYTES_MAX`]
/// bytes, so a chatty driver can neither deadlock on a full pipe
/// nor balloon the strike's memory.
fn read_capped_stream(stream: &mut impl Read) -> Vec<u8> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                if buffer.len() < DRIVER_OUTPUT_BYTES_MAX {
                    let keep = (DRIVER_OUTPUT_BYTES_MAX - buffer.len()).min(read);
                    buffer.extend_from_slice(&chunk[..keep]);
                }
            }
        }
    }
    buffer
}

fn tail(bytes: &[u8], max: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut start = text.len().saturating_sub(max);
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_driver_is_route_unavailable() {
        let result = QwenEditRoute::new(
            PathBuf::from("/nonexistent/edit-local.py"),
            std::env::temp_dir().join("torogao-l2d-intake-test-work"),
        );
        assert!(matches!(result, Err(GenError::RouteUnavailable { .. })));
    }

    #[test]
    fn prompts_carry_the_checklist_language() {
        assert!(A_POSE_PROMPT.contains("full body"));
        assert!(A_POSE_PROMPT.contains("both eyes open"));
        assert!(A_POSE_PROMPT.contains("arms lowered"));
        assert!(A_POSE_PROMPT.contains("plain solid background"));
        let completion = completion_prompt("the back of the left arm");
        assert!(completion.contains("the back of the left arm"));
        assert!(completion.contains("full size"));
    }
}
