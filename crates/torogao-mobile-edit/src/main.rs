//! torogao-edit-seat — the primo-side edit engine behind the
//! mobile facade.
//!
//! It serves the facade's engine contract — `GET /health`,
//! `POST /jobs`, `GET /jobs/<id>`, `POST /jobs/<id>/interrupt`
//! — and runs each job through the primo-local edit route
//! (`edit-local.py`, Qwen-Image-2.1, ARCHITECTURE §5). The
//! facade is the only door: this engine binds loopback and
//! is never exposed to the phone directly.
//!
//! Governance mirrors the generation seat: the instruction
//! passes the same content screen the client and facade run
//! (a refusal here is the third enforcement of the same
//! rule), the mode whitelist is the core's — faithful
//! (default, chain-safe) and turbo (labelled not-chain-safe);
//! omni is refused by name because its proof failed. One
//! driver run at a time: the route owns the A6000 while it
//! works, and the route is shared with other lanes, so jobs
//! queue here rather than contend.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use torogao_mobile_core::edit::{
    EditMode, INSTRUCTION_BYTES_MAX, MaskMode, MaskSpec, base64_decode, base64_encode,
};
use torogao_mobile_core::screen::{ScreenVerdict, screen_text};

/// Largest accepted request body. The decoded image cap is
/// the client's 64 MiB; base64 inflates by 4/3, plus the
/// document around it.
const BODY_BYTES_MAX: usize = 96 * 1024 * 1024;
/// Decoded source image cap, matching the client's.
const IMAGE_BYTES_MAX: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
struct JobSpec {
    instruction: String,
    mode: EditMode,
    seed: u64,
    image: Vec<u8>,
    mask: MaskSpec,
}

/// Validate one job body against the edit contract. Pure:
/// the refusal tests exercise it without a driver, a GPU,
/// or a socket.
fn validate_job(body: &Value) -> Result<JobSpec, (u16, String)> {
    let bad = |msg: &str| (400u16, msg.to_string());
    let instruction = body
        .get("instruction")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("instruction is required"))?;
    if instruction.trim().is_empty() {
        return Err(bad("instruction is empty"));
    }
    if instruction.len() > INSTRUCTION_BYTES_MAX {
        return Err(bad(&format!(
            "instruction is {} bytes; the limit is {INSTRUCTION_BYTES_MAX}",
            instruction.len()
        )));
    }
    if let ScreenVerdict::Refuse(reason) = screen_text(instruction) {
        return Err((422, format!("content screen refusal: {reason}")));
    }
    let mode_raw = body.get("mode").and_then(Value::as_str).unwrap_or("faithful");
    let mode = EditMode::parse(mode_raw).map_err(|e| bad(&e.to_string()))?;
    let seed = body
        .get("seed")
        .and_then(Value::as_u64)
        .ok_or_else(|| bad("seed is required"))?;
    let mask = match body.get("mask") {
        Some(m) => {
            let mode = match m.get("mode").and_then(Value::as_str).unwrap_or("none") {
                "none" => MaskMode::None,
                "auto" => MaskMode::Auto,
                other => return Err(bad(&format!("unknown mask mode \"{other}\""))),
            };
            let feather = m.get("feather").and_then(Value::as_u64).unwrap_or(8);
            let feather = u32::try_from(feather)
                .map_err(|_| bad("mask feather is out of range"))?;
            MaskSpec { mode, feather }
        }
        None => MaskSpec::default(),
    };
    mask.validate().map_err(|e| bad(&e.to_string()))?;
    let encoded = body
        .get("image_png_base64")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("image_png_base64 is required"))?;
    let image = base64_decode(encoded)
        .ok_or_else(|| bad("image_png_base64 is not valid base64"))?;
    if image.is_empty() {
        return Err(bad("image_png_base64 decodes to nothing"));
    }
    if image.len() > IMAGE_BYTES_MAX {
        return Err(bad(&format!(
            "source image is {} bytes; the cap is {IMAGE_BYTES_MAX}",
            image.len()
        )));
    }
    Ok(JobSpec {
        instruction: instruction.to_string(),
        mode,
        seed,
        image,
        mask,
    })
}

#[derive(Debug, Clone, PartialEq)]
enum JobState {
    Running,
    Done {
        image_png_base64: String,
        raw_image_png_base64: Option<String>,
    },
    Error(String),
    Cancelled,
}

struct JobSlot {
    state: Mutex<JobState>,
    cancelled: AtomicBool,
}

struct Engine {
    driver: PathBuf,
    python: String,
    staging_dir: PathBuf,
    jobs: Mutex<HashMap<String, Arc<JobSlot>>>,
    counter: Mutex<u64>,
}

impl Engine {
    fn health(&self) -> Value {
        json!({
            "engine": "torogao-edit",
            "model_loaded": self.driver.is_file(),
        })
    }

    fn submit(&self, spec: JobSpec) -> String {
        let id = {
            let mut counter = self.counter.lock().expect("counter");
            *counter += 1;
            format!("edit-{}-{}", std::process::id(), *counter)
        };
        let slot = Arc::new(JobSlot {
            state: Mutex::new(JobState::Running),
            cancelled: AtomicBool::new(false),
        });
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.insert(id.clone(), Arc::clone(&slot));
        }
        let driver = self.driver.clone();
        let python = self.python.clone();
        let staging_dir = self.staging_dir.clone();
        std::thread::spawn(move || run_edit(&driver, &python, &staging_dir, slot, spec));
        id
    }

    fn lookup(&self, id: &str) -> Option<Arc<JobSlot>> {
        self.jobs.lock().ok()?.get(id).cloned()
    }
}

/// One driver run at a time, process-wide: the route owns
/// the A6000 while it works.
static RUN_LOCK: Mutex<()> = Mutex::new(());

fn run_edit(
    driver: &Path,
    python: &str,
    staging_dir: &Path,
    slot: Arc<JobSlot>,
    spec: JobSpec,
) {
    let finish = |slot: &JobSlot, state: JobState| {
        if let Ok(mut s) = slot.state.lock() {
            *s = state;
        }
    };
    let dir = unique_staging_dir(staging_dir);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        finish(&slot, JobState::Error(format!("staging: {e}")));
        return;
    }
    let canvas = dir.join("canvas.png");
    let prompt = dir.join("prompt.txt");
    let prefix = dir.join("out");
    if std::fs::write(&canvas, &spec.image).is_err()
        || std::fs::write(&prompt, &spec.instruction).is_err()
    {
        finish(&slot, JobState::Error("staging writes failed".to_string()));
        return;
    }

    // One driver run at a time (the route owns the A6000).
    let _guard = RUN_LOCK.lock().expect("run lock");
    if slot.cancelled.load(Ordering::SeqCst) {
        finish(&slot, JobState::Cancelled);
        return;
    }
    // Driver output goes to a log file, never a pipe: a
    // chatty driver would fill a pipe buffer and deadlock
    // against the poll loop below.
    let log_path = dir.join("driver.log");
    let log_file = match std::fs::File::create(&log_path) {
        Ok(f) => f,
        Err(e) => {
            finish(&slot, JobState::Error(format!("driver log: {e}")));
            return;
        }
    };
    let log_err = match log_file.try_clone() {
        Ok(f) => f,
        Err(e) => {
            finish(&slot, JobState::Error(format!("driver log: {e}")));
            return;
        }
    };
    let mut cmd = Command::new(python);
    cmd.arg(driver)
        .arg("edit")
        .arg(&canvas)
        .arg(&prompt)
        .arg(&prefix)
        .arg("--seed")
        .arg(spec.seed.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));
    if let Some(flag) = spec.mode.driver_flag() {
        cmd.arg(flag);
    }
    if spec.mask.mode == MaskMode::Auto {
        cmd.arg("--auto-mask")
            .arg("--feather")
            .arg(spec.mask.feather.to_string());
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            finish(
                &slot,
                JobState::Error(format!("driver spawn failed: {e}")),
            );
            return;
        }
    };
    // Wait by polling so an interrupt can kill the child.
    let status = loop {
        if slot.cancelled.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            finish(&slot, JobState::Cancelled);
            return;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(200)),
            Err(e) => {
                finish(&slot, JobState::Error(format!("driver wait failed: {e}")));
                return;
            }
        }
    };
    if !status.success() {
        let log = std::fs::read_to_string(&log_path).unwrap_or_default();
        let tail: String = {
            let rev: String = log.chars().rev().take(400).collect();
            rev.chars().rev().collect()
        };
        finish(
            &slot,
            JobState::Error(format!("edit driver failed ({status}): {tail}")),
        );
        return;
    }
    // Collect outputs: the composited final when masking
    // produced one, else the raw render; the raw render rides
    // along when both exist.
    let (comp, raw) = collect_outputs(&dir);
    let final_path = comp.clone().or_else(|| raw.clone());
    let Some(final_path) = final_path else {
        finish(
            &slot,
            JobState::Error("edit driver produced no output image".to_string()),
        );
        return;
    };
    let read = |p: &Path| std::fs::read(p).map(|b| base64_encode(&b));
    match read(&final_path) {
        Ok(image_png_base64) => {
            let raw_image_png_base64 = match (&comp, &raw) {
                (Some(_), Some(raw_path)) if *raw_path != final_path => {
                    read(raw_path).ok()
                }
                _ => None,
            };
            finish(
                &slot,
                JobState::Done {
                    image_png_base64,
                    raw_image_png_base64,
                },
            );
        }
        Err(e) => finish(&slot, JobState::Error(format!("output read: {e}"))),
    }
}

fn unique_staging_dir(base: &Path) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    base.join(format!("job-{}-{nanos}", std::process::id()))
}

/// Find `(composited, raw)` outputs among the driver's files
/// for the `out` prefix in `dir`.
fn collect_outputs(dir: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    let mut comp = None;
    let mut raw = None;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "out_comp.png" {
                comp = Some(entry.path());
            } else if name.starts_with("out_") && name.ends_with(".png") && name != "out_mask.png" {
                raw = Some(entry.path());
            }
        }
    }
    (comp, raw)
}

fn main() {
    let mut bind = "127.0.0.1:8193".to_string();
    let mut driver = PathBuf::from(
        std::env::var("HOME").unwrap_or_default(),
    )
    .join(".local/share/pax/primo-local-edit-route-20261127/edit-local.py");
    let mut staging_dir = PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join(".local/share/torogao-mobile-edit/staging");
    let mut python = "python3".to_string();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bind" => bind = args.next().unwrap_or(bind),
            "--driver" => {
                if let Some(v) = args.next() {
                    driver = PathBuf::from(v);
                }
            }
            "--staging-dir" => {
                if let Some(v) = args.next() {
                    staging_dir = PathBuf::from(v);
                }
            }
            "--python" => python = args.next().unwrap_or(python),
            other => {
                eprintln!("torogao-edit-seat: unknown argument {other}");
                std::process::exit(2);
            }
        }
    }
    if let Err(e) = std::fs::create_dir_all(&staging_dir) {
        eprintln!("torogao-edit-seat: cannot create staging dir: {e}");
        std::process::exit(2);
    }
    let engine = Arc::new(Engine {
        driver,
        python,
        staging_dir,
        jobs: Mutex::new(HashMap::new()),
        counter: Mutex::new(0),
    });
    let listener = match TcpListener::bind(&bind) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("torogao-edit-seat: cannot bind {bind}: {e}");
            std::process::exit(2);
        }
    };
    println!("torogao-edit-seat listening on {bind}");
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let engine = Arc::clone(&engine);
        std::thread::spawn(move || {
            let _ = handle(stream, &engine);
        });
    }
}

fn handle(mut stream: std::net::TcpStream, engine: &Engine) -> std::io::Result<()> {
    let Some((method, path, body)) = read_request(&mut stream)? else {
        return respond(&mut stream, 400, &json!({"error": "malformed request"}));
    };
    match (method.as_str(), path.as_str()) {
        ("GET", "/health") => respond(&mut stream, 200, &engine.health()),
        ("POST", "/jobs") => {
            let parsed: Value = serde_json::from_slice(&body)
                .unwrap_or_else(|_| json!({}));
            match validate_job(&parsed) {
                Ok(spec) => {
                    let id = engine.submit(spec);
                    respond(&mut stream, 200, &json!({"prompt_id": id}))
                }
                Err((code, msg)) => {
                    respond(&mut stream, code, &json!({"error": msg}))
                }
            }
        }
        ("GET", p) if p.starts_with("/jobs/") => {
            let id = &p["/jobs/".len()..];
            match engine.lookup(id) {
                Some(slot) => {
                    let state = slot.state.lock().map(|s| s.clone());
                    match state {
                        Ok(JobState::Running) => {
                            respond(&mut stream, 200, &json!({"state": "running"}))
                        }
                        Ok(JobState::Done {
                            image_png_base64,
                            raw_image_png_base64,
                        }) => {
                            let mut out = json!({
                                "state": "done",
                                "image_png_base64": image_png_base64,
                            });
                            if let Some(raw) = raw_image_png_base64 {
                                out["raw_image_png_base64"] = json!(raw);
                            }
                            respond(&mut stream, 200, &out)
                        }
                        Ok(JobState::Error(msg)) => respond(
                            &mut stream,
                            200,
                            &json!({"state": "error", "error": msg}),
                        ),
                        Ok(JobState::Cancelled) => {
                            respond(&mut stream, 200, &json!({"state": "cancelled"}))
                        }
                        Err(_) => respond(
                            &mut stream,
                            500,
                            &json!({"error": "job state poisoned"}),
                        ),
                    }
                }
                None => respond(&mut stream, 404, &json!({"error": "unknown job"})),
            }
        }
        ("POST", p) if p.starts_with("/jobs/") && p.ends_with("/interrupt") => {
            let id = &p["/jobs/".len()..p.len() - "/interrupt".len()];
            match engine.lookup(id) {
                Some(slot) => {
                    slot.cancelled.store(true, Ordering::SeqCst);
                    respond(&mut stream, 200, &json!({"interrupted": true}))
                }
                None => respond(&mut stream, 404, &json!({"error": "unknown job"})),
            }
        }
        _ => respond(&mut stream, 404, &json!({"error": "no such route"})),
    }
}

fn read_request(
    stream: &mut std::net::TcpStream,
) -> std::io::Result<Option<(String, String, Vec<u8>)>> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end;
    loop {
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 16 * 1024 {
            return Ok(None);
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut content_length = 0usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse().unwrap_or(0);
        }
    }
    if content_length > BODY_BYTES_MAX {
        return Ok(None);
    }
    let mut body = buf.split_off(header_end);
    while body.len() < content_length {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);
    Ok(Some((method, path, body)))
}

fn respond(stream: &mut std::net::TcpStream, code: u16, body: &Value) -> std::io::Result<()> {
    let payload = serde_json::to_vec(body).unwrap_or_default();
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        422 => "Unprocessable Entity",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(&payload)?;
    stream.flush()
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png_b64() -> String {
        base64_encode(&[0x89, 0x50, 0x4e, 0x47])
    }

    #[test]
    fn a_minimal_faithful_job_validates() {
        let body = json!({
            "instruction": "widen the straps",
            "mode": "faithful",
            "seed": 7,
            "image_png_base64": tiny_png_b64(),
        });
        let spec = validate_job(&body).expect("valid");
        assert_eq!(spec.mode, EditMode::Faithful);
        assert_eq!(spec.mask.mode, MaskMode::None);
    }

    #[test]
    fn omni_is_refused_by_name() {
        let body = json!({
            "instruction": "widen the straps",
            "mode": "omni",
            "seed": 7,
            "image_png_base64": tiny_png_b64(),
        });
        let (code, msg) = validate_job(&body).expect_err("omni must refuse");
        assert_eq!(code, 400);
        assert!(msg.contains("omni"), "got: {msg}");
    }

    #[test]
    fn screened_instructions_refuse_with_422() {
        let body = json!({
            "instruction": "make her a schoolgirl",
            "mode": "faithful",
            "seed": 7,
            "image_png_base64": tiny_png_b64(),
        });
        let (code, _) = validate_job(&body).expect_err("screened must refuse");
        assert_eq!(code, 422);
    }

    #[test]
    fn feather_over_the_cap_and_bad_base64_refuse() {
        let body = json!({
            "instruction": "widen the straps",
            "seed": 7,
            "image_png_base64": tiny_png_b64(),
            "mask": {"mode": "auto", "feather": 999},
        });
        assert!(validate_job(&body).is_err());
        let body = json!({
            "instruction": "widen the straps",
            "seed": 7,
            "image_png_base64": "!!!",
        });
        assert!(validate_job(&body).is_err());
    }

    #[test]
    fn outputs_collect_comp_before_raw_and_skip_the_mask() {
        let dir = std::env::temp_dir().join(format!(
            "tmg-edit-seat-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("out_00001_.png"), b"raw").expect("raw");
        std::fs::write(dir.join("out_comp.png"), b"comp").expect("comp");
        std::fs::write(dir.join("out_mask.png"), b"mask").expect("mask");
        let (comp, raw) = collect_outputs(&dir);
        assert_eq!(comp, Some(dir.join("out_comp.png")));
        assert_eq!(raw, Some(dir.join("out_00001_.png")));
        std::fs::remove_dir_all(&dir).ok();
    }
}
