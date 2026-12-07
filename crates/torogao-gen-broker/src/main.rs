//! torogao-gen-broker — the gen-seat broker service.
//!
//! One primo service fronting BOTH generation seats (see the
//! crate documentation in `lib.rs` for the job document, the
//! sizing model, and the friction this removes):
//!
//! - `route: "origination"` jobs are placed on the
//!   torogao-gen seat (wai txt2img) as an HTTP client of the
//!   seat's own contract.
//! - `route: "edit"` jobs are forwarded, byte for byte, to
//!   the torogao-edit-broker — the edit engine of record —
//!   and its artefacts are re-hashed by this broker before
//!   they are delivered under this broker's sidecar.
//! - `route: "comfy"` jobs run through the torogao-comfy
//!   driver (the C1 contract's engine): the driver owns the
//!   lifecycle, the approvals, the instance custody, and
//!   the C1 job record; the broker delivers the frozen
//!   outputs after re-hashing them, like the edit route's.
//!   `--comfy-external` declares the clone already running
//!   at `--comfy-url` (custody external; the stub harness's
//!   mode) — otherwise the driver launches and stops the
//!   per-class instances itself.
//!
//! Surface — the facade engine contract, shaped exactly as
//! the seat and the T2 broker implement it:
//!
//! - `GET  /health` → `{engine, model_loaded, seat: {...},
//!   edit_broker: {...}, headroom: {...}, queue_depth}`.
//!   `model_loaded` means BOTH upstreams answered and report
//!   loaded — the broker can serve both routes; the blocks
//!   report each upstream separately so the mapping hides
//!   nothing.
//! - `POST /jobs` → `202 {id}` for a job document (validated
//!   by the library; refusals are 400 with the named reason).
//! - `GET  /jobs/<id>` → state plus, at the terminal state,
//!   the broker-written `sidecar` and its sha256; when done,
//!   the delivered frame as `image_png_base64` and every
//!   artefact with its sha256.
//! - `GET  /jobs` → counts by state plus the FIFO queue.
//! - `POST /jobs/<id>/interrupt` → cancel. A QUEUED job
//!   never runs. A RUNNING edit job is interrupted at the T2
//!   broker (which kills its driver). A RUNNING origination
//!   job is interrupted at the seat: the seat has no mid-run
//!   hook, so the job is marked cancelled and its result is
//!   discarded when generation completes — the seat's own
//!   documented semantics, inherited, not hidden.
//!
//! One worker thread runs jobs serially in submission
//! order — one GPU, one honest FIFO. Each job runs under a
//! deadline (default 1800 s, the T2 law): expiry interrupts
//! the upstream and errors the job rather than holding the
//! queue. For origination the worker still waits for the
//! seat to reach a terminal state before placing the next
//! job, because the seat is physically busy until the
//! discarded generation finishes; the JOB is errored at the
//! deadline, its result is never delivered.
//!
//! Headroom is probed per job at run time (nvidia-smi on the
//! A6000), never assumed: `--headroom-file` substitutes a
//! JSON reading for tests and stub harnesses. A failed probe
//! fails the job by name — the broker never guesses VRAM.
//!
//! The broker binds loopback only. It is an engine, not the
//! public surface: the governed facade is the door.
//!
//! Descriptor discipline: the broker is a daemon, and a
//! daemon must not hold its launcher's descriptors. In the
//! 2026-12-07 incident an orphaned broker held the estate
//! heavy-compute lock for ~3 h through a lock descriptor
//! inherited from the enclosing flock(1) — so `main` sheds
//! every inherited descriptor above stderr as its first
//! act (`shed_inherited_fds`, the one contained unsafe
//! exception in this crate: close(2) has no safe spelling).
//!
//! Usage: `torogao-gen-broker [--port 8195]
//!   [--work-dir <dir>] [--seat-url <url>]
//!   [--edit-broker-url <url>] [--comfy-url <url>]
//!   [--gpu-index <n>] [--headroom-file <json>]
//!   [--deadline-secs 1800]
//!   [--comfy-registry <dir>] [--comfy-records <dir>]
//!   [--comfy-approvals <json>] [--comfy-home <dir>]
//!   [--comfy-external]`

#![deny(unsafe_code)]

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use torogao_gen_broker::{
    ArtefactRecord, BODY_BYTES_MAX, ComfyDocument, GenJobDocument, OriginationDocument, Route,
    Sidecar, VramClass, base64_decode, base64_encode, build_provenance, can_never_fit,
    check_edit_fits, fits, parse_job_document, pick_size, png_dimensions, sha256_hex,
    write_sidecar,
};

/// The engine id reported on `/health`.
const ENGINE_ID: &str = "torogao-gen-broker";

/// Largest request header block accepted, in bytes. Bodies
/// are bounded by the library's `BODY_BYTES_MAX`.
const HEADERS_BYTES_MAX: usize = 64 * 1024;

/// Most jobs retained in the broker's table at once.
/// Submissions beyond → 429, so a runaway caller cannot grow
/// the table (or the work directory) without bound.
const JOBS_RETAINED_MAX: usize = 256;

/// The per-job deadline default: the T2 law's 1800 s.
const DEADLINE_SECS_DEFAULT: u64 = 1800;

/// How often the worker polls an upstream job.
const UPSTREAM_POLL_MS: u64 = 500;

/// Consecutive upstream poll failures tolerated before the
/// job errors: a seat that vanished mid-run must fail the
/// job by name, not hang the queue.
const UPSTREAM_POLL_FAILURES_MAX: u32 = 10;

#[derive(Debug, Clone, PartialEq)]
enum JobState {
    Queued,
    Running,
    Done,
    Error(String),
    Cancelled,
}

impl JobState {
    fn name(&self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Done => "done",
            Self::Error(_) => "error",
            Self::Cancelled => "cancelled",
        }
    }
}

/// What the broker remembers about a job: everything except
/// bulky bytes. The submitted body is staged to disk
/// (`request.json`) and the edit block is re-read from it
/// when forwarding, so the table holds metadata only.
struct JobMeta {
    route: Route,
    canon_pin: String,
    vram_class: Option<VramClass>,
    origination: Option<OriginationDocument>,
    comfy: Option<ComfyDocument>,
    edit_seed: Option<u64>,
    edit_config: Option<String>,
    edit_config_label: Option<String>,
    canvas_sha256: Option<String>,
    canvas_dimensions: Option<(u32, u32)>,
}

struct Job {
    state: JobState,
    meta: JobMeta,
    dir: PathBuf,
    submitted_unix: u64,
    error: Option<String>,
    cancel: Arc<AtomicBool>,
    elapsed_ms: Option<u64>,
    upstream_engine: Option<String>,
    upstream_job_id: Option<String>,
    noise_sha256: Option<String>,
    /// Origination: the seat's reported checkpoint identity
    /// (`{id, sha256}`), captured at the terminal poll.
    seat_model: Option<Value>,
    /// Edit: the edit broker's reported weight files
    /// (`[{role, file, sha256}]`), captured at the terminal poll.
    edit_models: Option<Value>,
    size_chosen: Option<(u32, u32)>,
    artefacts: Vec<(ArtefactRecord, PathBuf)>,
    delivered_kind: Option<String>,
    sidecar: Option<Value>,
    sidecar_sha256: Option<String>,
}

/// Where a headroom reading comes from: the real card via
/// nvidia-smi, or a JSON file (`{"free_mib": N,
/// "total_mib": M}`) for stub harnesses and tests.
enum HeadroomSource {
    NvidiaSmi { gpu_index: Option<usize> },
    File(PathBuf),
}

struct Headroom {
    free_mib: u64,
    total_mib: u64,
}

/// A loopback HTTP endpoint (an upstream engine), reduced
/// to a socket address at startup: upstreams are loopback
/// by construction, and resolving once means the worker
/// never does DNS in the hot path.
struct Endpoint {
    url: String,
    addr: SocketAddr,
}

struct Broker {
    jobs: Mutex<HashMap<String, Job>>,
    queue: Mutex<VecDeque<String>>,
    next_id: Mutex<u64>,
    work_dir: PathBuf,
    seat: Endpoint,
    edit_broker: Endpoint,
    comfy: Endpoint,
    headroom: HeadroomSource,
    deadline: Duration,
    comfy_registry: Option<PathBuf>,
    comfy_records: Option<PathBuf>,
    comfy_approvals: Option<PathBuf>,
    comfy_home: PathBuf,
    comfy_external: bool,
}

/// Shed every descriptor inherited from the launcher above
/// stderr. A long-lived daemon holding a descriptor it
/// never opened is a leak with a fuse: when the launcher
/// dies, the daemon keeps the descriptor's semantics —
/// in the 2026-12-07 incident, a flock(2) lock on the
/// estate heavy-compute file — alive indefinitely. The
/// broker opens everything it needs itself, and every
/// descriptor Rust opens is close-on-exec, so nothing the
/// broker spawns can carry its table onward either.
///
/// This is the crate's one contained unsafe exception:
/// close(2) has no safe spelling. The surface is a single
/// call in a loop over this process's own census.
#[allow(unsafe_code)]
fn shed_inherited_fds() {
    let Ok(entries) = std::fs::read_dir("/proc/self/fd") else {
        return;
    };
    let inherited: Vec<i32> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| name.parse::<i32>().ok())
        .filter(|&fd| fd > 2)
        .collect();
    for fd in inherited {
        // SAFETY: close(2) on a descriptor number from this
        // process's own /proc/self/fd census a moment ago.
        // This runs as the first statement of main, before
        // any thread spawns and before the broker opens a
        // descriptor of its own, so no number in the list
        // can have been recycled for a descriptor the broker
        // needs. The census iterator's own descriptor is in
        // the list; it closed when the iterator dropped, and
        // close(2) on an unopen number is a harmless EBADF.
        unsafe {
            libc::close(fd);
        }
    }
}

fn main() {
    // First act, before anything is opened or spawned:
    // shed whatever the launcher handed us (see
    // `shed_inherited_fds`).
    shed_inherited_fds();
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| -> Option<String> {
        args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
    };
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let port: u16 = arg("--port").and_then(|p| p.parse().ok()).unwrap_or(8195);
    let work_dir = arg("--work-dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share/torogao-gen-broker"));
    let deadline = Duration::from_secs(
        arg("--deadline-secs")
            .and_then(|p| p.parse().ok())
            .unwrap_or(DEADLINE_SECS_DEFAULT),
    );
    let endpoint = |flag: &str, default: &str| -> Endpoint {
        let url = arg(flag).unwrap_or_else(|| default.to_string());
        match parse_endpoint(&url) {
            Ok(endpoint) => endpoint,
            Err(message) => {
                eprintln!("torogao-gen-broker: {message}");
                std::process::exit(2);
            }
        }
    };
    // Port discipline (primo, 2026-11-27): 8192 is the gen
    // seat, 8193 is held by the rig engine, 8194 is where
    // the T2 broker runs when deployed for this broker (its
    // packaged unit's 8193 predates the rig engine; Phase 0
    // ran it on 8194), 8195 is this broker.
    let seat = endpoint("--seat-url", "http://127.0.0.1:8192");
    let edit_broker = endpoint("--edit-broker-url", "http://127.0.0.1:8194");
    let comfy = endpoint("--comfy-url", "http://127.0.0.1:8189");
    let headroom = match arg("--headroom-file") {
        Some(path) => HeadroomSource::File(PathBuf::from(path)),
        None => HeadroomSource::NvidiaSmi {
            gpu_index: arg("--gpu-index").and_then(|p| p.parse().ok()),
        },
    };
    let comfy_registry = arg("--comfy-registry").map(PathBuf::from);
    let comfy_records = arg("--comfy-records").map(PathBuf::from);
    let comfy_approvals = arg("--comfy-approvals").map(PathBuf::from);
    let comfy_home = arg("--comfy-home")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share/pax/comfyui-clone"));
    let comfy_external = args.iter().any(|a| a == "--comfy-external");
    if let Err(e) = std::fs::create_dir_all(&work_dir) {
        eprintln!(
            "torogao-gen-broker: cannot create work dir {}: {e}",
            work_dir.display()
        );
        std::process::exit(1);
    }
    let broker = Arc::new(Broker {
        jobs: Mutex::new(HashMap::new()),
        queue: Mutex::new(VecDeque::new()),
        next_id: Mutex::new(seed_next_id(&work_dir)),
        work_dir,
        seat,
        edit_broker,
        comfy,
        headroom,
        deadline,
        comfy_registry,
        comfy_records,
        comfy_approvals,
        comfy_home,
        comfy_external,
    });

    // The worker thread owns the queue: one job at a time,
    // in submission order, across both routes.
    let (tx, rx) = mpsc::channel::<String>();
    {
        let broker = Arc::clone(&broker);
        std::thread::spawn(move || {
            while let Ok(id) = rx.recv() {
                run_one(&broker, &id);
            }
        });
    }

    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("torogao-gen-broker: cannot bind 127.0.0.1:{port}: {e}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "torogao-gen-broker: listening on 127.0.0.1:{port}, seat {}, edit broker {}, work {}",
        broker.seat.url,
        broker.edit_broker.url,
        broker.work_dir.display()
    );
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let broker = Arc::clone(&broker);
        let tx = tx.clone();
        std::thread::spawn(move || {
            let _ = handle(&mut stream, &broker, &tx);
        });
    }
}

/// The next job number, seeded one past the highest `job-N`
/// staging directory already in the work dir — the facade's
/// seeding discipline, so a restarted broker never reissues
/// an id whose outputs already exist.
fn seed_next_id(work_dir: &std::path::Path) -> u64 {
    let mut highest: u64 = 0;
    if let Ok(entries) = std::fs::read_dir(work_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(number) = name
                .strip_prefix("job-")
                .and_then(|rest| rest.parse::<u64>().ok())
            {
                highest = highest.max(number);
            }
        }
    }
    highest + 1
}

fn parse_endpoint(url: &str) -> Result<Endpoint, String> {
    let authority = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("upstream URL {url:?} must be an http:// loopback URL"))?;
    let authority = authority.split('/').next().unwrap_or_default();
    let resolved = authority
        .to_socket_addrs()
        .map_err(|e| format!("upstream URL {url:?} does not resolve: {e}"))?
        .next()
        .ok_or_else(|| format!("upstream URL {url:?} resolves to no address"))?;
    if !resolved.ip().is_loopback() {
        return Err(format!(
            "upstream URL {url:?} is not loopback; the seats are loopback-only"
        ));
    }
    Ok(Endpoint {
        url: url.trim_end_matches('/').to_string(),
        addr: resolved,
    })
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Headroom: the broker probes; it never guesses.

fn probe_headroom(source: &HeadroomSource) -> Result<Headroom, String> {
    match source {
        HeadroomSource::File(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("headroom file {} unreadable: {e}", path.display()))?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| format!("headroom file {} is not JSON: {e}", path.display()))?;
            let free_mib = value["free_mib"]
                .as_u64()
                .ok_or_else(|| "headroom file lacks integer free_mib".to_string())?;
            let total_mib = value["total_mib"]
                .as_u64()
                .ok_or_else(|| "headroom file lacks integer total_mib".to_string())?;
            Ok(Headroom {
                free_mib,
                total_mib,
            })
        }
        HeadroomSource::NvidiaSmi { gpu_index } => {
            let output = Command::new("nvidia-smi")
                .args([
                    "--query-gpu=index,memory.free,memory.total",
                    "--format=csv,noheader,nounits",
                ])
                .output()
                .map_err(|e| format!("nvidia-smi cannot run: {e}"))?;
            if !output.status.success() {
                return Err(format!(
                    "nvidia-smi exited {}: {}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            let text = String::from_utf8_lossy(&output.stdout);
            let mut rows: Vec<(usize, u64, u64)> = Vec::new();
            for line in text.lines() {
                let fields: Vec<&str> = line.split(',').map(str::trim).collect();
                if fields.len() == 3 {
                    if let (Ok(i), Ok(f), Ok(t)) = (
                        fields[0].parse::<usize>(),
                        fields[1].parse::<u64>(),
                        fields[2].parse::<u64>(),
                    ) {
                        rows.push((i, f, t));
                    }
                }
            }
            if rows.is_empty() {
                return Err("nvidia-smi reported no GPUs".to_string());
            }
            // Default: the largest card (the A6000, 46 GiB,
            // against the 4070's 8 GiB) — the generation card
            // by capacity, robust to index order.
            let chosen = match gpu_index {
                Some(wanted) => rows
                    .iter()
                    .find(|(index, _, _)| index == wanted)
                    .ok_or_else(|| format!("nvidia-smi has no GPU at index {wanted}"))?,
                None => rows
                    .iter()
                    .max_by_key(|(_, _, total)| *total)
                    .expect("rows non-empty"),
            };
            Ok(Headroom {
                free_mib: chosen.1,
                total_mib: chosen.2,
            })
        }
    }
}

// ---------------------------------------------------------------------------
// Minimal upstream HTTP client: hand-rolled like the seats'
// servers, loopback only.

fn http_json(
    endpoint: &Endpoint,
    method: &str,
    path: &str,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<(u16, Value), String> {
    let payload = body.map(Value::to_string).unwrap_or_default();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nhost: {}\r\ncontent-type: application/json\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n{payload}",
        endpoint.addr,
        payload.len()
    );
    let mut stream = TcpStream::connect_timeout(&endpoint.addr, timeout)
        .map_err(|e| format!("connect {} failed: {e}", endpoint.url))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("write to {} failed: {e}", endpoint.url))?;
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("read from {} failed: {e}", endpoint.url))?;
    let text = String::from_utf8_lossy(&raw);
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("unparseable response from {}: {:.100}", endpoint.url, text))?;
    let body_text = text.split("\r\n\r\n").nth(1).unwrap_or("");
    let parsed: Value = if body_text.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(body_text)
            .map_err(|e| format!("bad JSON from {}: {e}", endpoint.url))?
    };
    Ok((status, parsed))
}

fn upstream_health(endpoint: &Endpoint) -> Result<Value, String> {
    let (status, body) = http_json(endpoint, "GET", "/health", None, Duration::from_secs(3))?;
    if status != 200 {
        return Err(format!("health answered {status}"));
    }
    Ok(body)
}

fn comfy_alive(comfy: &Endpoint) -> bool {
    http_json(
        comfy,
        "GET",
        "/system_stats",
        None,
        Duration::from_millis(1500),
    )
    .map(|(status, _)| status == 200)
    .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// The worker: one job at a time, FIFO, across both routes.

enum RunOutcome {
    Done,
    Failed(String),
    Cancelled,
}

fn run_one(broker: &Broker, id: &str) {
    let (meta, dir, cancel) = {
        let mut jobs = broker.jobs.lock().unwrap();
        let Some(job) = jobs.get_mut(id) else { return };
        dequeue(broker, id);
        if job.state != JobState::Queued {
            return;
        }
        if job.cancel.load(Ordering::SeqCst) {
            drop(jobs);
            finish(broker, id, RunOutcome::Cancelled, None);
            return;
        }
        job.state = JobState::Running;
        // JobMeta is not Clone (it carries the prompts); the
        // worker takes what it needs by reference-free
        // snapshot fields instead.
        (
            JobSnapshot::from(&job.meta),
            job.dir.clone(),
            Arc::clone(&job.cancel),
        )
    };
    let started = Instant::now();
    let outcome = match meta.route {
        Route::Origination => run_origination(broker, id, &meta, &dir, &cancel, started),
        Route::Edit => run_edit(broker, id, &meta, &dir, &cancel, started),
        Route::Comfy => run_comfy(broker, id, &meta, &dir, &cancel, started),
    };
    finish(broker, id, outcome, Some(started));
}

/// A by-value snapshot of the job metadata the worker runs
/// against (the table's copy keeps serving polls and the
/// sidecar; the worker needs only the route, the
/// origination request, and the canvas dimensions).
struct JobSnapshot {
    route: Route,
    origination: Option<OriginationDocument>,
    canvas_dimensions: Option<(u32, u32)>,
    comfy: Option<ComfyDocument>,
}

impl From<&JobMeta> for JobSnapshot {
    fn from(meta: &JobMeta) -> Self {
        Self {
            route: meta.route,
            origination: meta.origination.clone(),
            canvas_dimensions: meta.canvas_dimensions,
            comfy: meta.comfy.clone(),
        }
    }
}

fn dequeue(broker: &Broker, id: &str) {
    let mut queue = broker.queue.lock().unwrap();
    queue.retain(|queued| queued != id);
}

fn set_upstream(broker: &Broker, id: &str, engine: &str, upstream_id: &str) {
    let mut jobs = broker.jobs.lock().unwrap();
    if let Some(job) = jobs.get_mut(id) {
        job.upstream_engine = Some(engine.to_string());
        job.upstream_job_id = Some(upstream_id.to_string());
    }
}

/// Drive one upstream job to its terminal state under the
/// broker's cancel flag and deadline. `submit` has already
/// placed the job upstream; this loop polls it, interrupts
/// it at most once (on cancel or deadline), and reports the
/// upstream's terminal poll body. The deadline ERRORS the
/// job (the T2 law) but the loop still waits for the
/// upstream to actually finish — the GPU is busy until it
/// does, and the next placement must not pretend otherwise.
fn await_upstream(
    broker: &Broker,
    endpoint: &Endpoint,
    upstream_id: &str,
    cancel: &AtomicBool,
    started: Instant,
) -> UpstreamEnd {
    let mut interrupted = false;
    let mut deadline_hit = false;
    let mut poll_failures = 0u32;
    loop {
        if !interrupted && (cancel.load(Ordering::SeqCst) || started.elapsed() > broker.deadline) {
            deadline_hit = started.elapsed() > broker.deadline && !cancel.load(Ordering::SeqCst);
            let _ = http_json(
                endpoint,
                "POST",
                &format!("/jobs/{upstream_id}/interrupt"),
                None,
                Duration::from_secs(3),
            );
            interrupted = true;
        }
        match http_json(
            endpoint,
            "GET",
            &format!("/jobs/{upstream_id}"),
            None,
            Duration::from_secs(10),
        ) {
            Ok((200, body)) => {
                poll_failures = 0;
                match body["state"].as_str().unwrap_or("") {
                    "done" | "error" | "cancelled" => {
                        return UpstreamEnd { body, deadline_hit };
                    }
                    _ => {}
                }
            }
            Ok((404, _)) => {
                return UpstreamEnd {
                    body: json!({
                        "state": "lost",
                        "error": format!(
                            "the upstream no longer knows job {upstream_id} \
                             (it restarted?) — the result is discarded"
                        ),
                    }),
                    deadline_hit,
                };
            }
            Ok((status, _)) => {
                poll_failures += 1;
                if poll_failures > UPSTREAM_POLL_FAILURES_MAX {
                    return UpstreamEnd {
                        body: json!({
                            "state": "lost",
                            "error": format!(
                                "upstream poll answered {status} repeatedly — \
                                 the job's outcome is unknown and is not delivered"
                            ),
                        }),
                        deadline_hit,
                    };
                }
            }
            Err(message) => {
                poll_failures += 1;
                if poll_failures > UPSTREAM_POLL_FAILURES_MAX {
                    return UpstreamEnd {
                        body: json!({
                            "state": "lost",
                            "error": format!(
                                "upstream unreachable while polling ({message}) — \
                                 the job's outcome is unknown and is not delivered"
                            ),
                        }),
                        deadline_hit,
                    };
                }
            }
        }
        std::thread::sleep(Duration::from_millis(UPSTREAM_POLL_MS));
    }
}

struct UpstreamEnd {
    body: Value,
    deadline_hit: bool,
}

fn run_origination(
    broker: &Broker,
    id: &str,
    meta: &JobSnapshot,
    dir: &std::path::Path,
    cancel: &AtomicBool,
    started: Instant,
) -> RunOutcome {
    let doc = meta.origination.as_ref().expect("origination snapshot");
    let headroom = match probe_headroom(&broker.headroom) {
        Ok(headroom) => headroom,
        Err(message) => {
            return RunOutcome::Failed(format!(
                "headroom probe failed: {message} — the broker never guesses VRAM"
            ));
        }
    };
    let seat_health = match upstream_health(&broker.seat) {
        Ok(health) => health,
        Err(message) => {
            return RunOutcome::Failed(format!(
                "the gen seat is unreachable at {}: {message}",
                broker.seat.url
            ));
        }
    };
    let model_resident = seat_health["model_loaded"].as_bool().unwrap_or(false);
    let choice = match pick_size(doc, headroom.free_mib, model_resident) {
        Ok(choice) => choice,
        Err(refusal) => return RunOutcome::Failed(refusal.to_string()),
    };
    {
        let mut jobs = broker.jobs.lock().unwrap();
        if let Some(job) = jobs.get_mut(id) {
            job.size_chosen = Some((choice.width, choice.height));
        }
    }
    let (status, submitted) = match http_json(
        &broker.seat,
        "POST",
        "/jobs",
        Some(&doc.seat_body(choice.width, choice.height)),
        Duration::from_secs(10),
    ) {
        Ok(pair) => pair,
        Err(message) => {
            return RunOutcome::Failed(format!("submitting to the gen seat failed: {message}"));
        }
    };
    if status != 202 {
        return RunOutcome::Failed(format!(
            "the gen seat refused the job ({status}): {}",
            submitted["error"].as_str().unwrap_or("<no reason given>")
        ));
    }
    let upstream_id = submitted["id"].as_str().unwrap_or_default().to_string();
    set_upstream(broker, id, "torogao-gen", &upstream_id);
    let end = await_upstream(broker, &broker.seat, &upstream_id, cancel, started);
    if end.deadline_hit {
        return RunOutcome::Failed(format!(
            "the job exceeded the {} s deadline and was interrupted at the seat; \
             its result is discarded",
            broker.deadline.as_secs()
        ));
    }
    match end.body["state"].as_str().unwrap_or("") {
        "done" => {
            if cancel.load(Ordering::SeqCst) {
                return RunOutcome::Cancelled;
            }
            let Some(encoded) = end.body["image_png_base64"].as_str() else {
                return RunOutcome::Failed(
                    "the gen seat reported done without a frame".to_string(),
                );
            };
            let bytes = match base64_decode(encoded) {
                Ok(bytes) => bytes,
                Err(message) => {
                    return RunOutcome::Failed(format!(
                        "the gen seat's frame is not valid base64: {message}"
                    ));
                }
            };
            let path = dir.join("frame.png");
            if let Err(e) = std::fs::write(&path, &bytes) {
                return RunOutcome::Failed(format!("cannot write the frame: {e}"));
            }
            let record = ArtefactRecord {
                name: "frame.png".to_string(),
                kind: "origination".to_string(),
                sha256: sha256_hex(&bytes),
                bytes: bytes.len() as u64,
            };
            let mut jobs = broker.jobs.lock().unwrap();
            if let Some(job) = jobs.get_mut(id) {
                job.artefacts = vec![(record, path)];
                job.delivered_kind = Some("origination".to_string());
                job.noise_sha256 = end.body["noise_sha256"].as_str().map(str::to_string);
                job.seat_model = end.body.get("model").cloned().filter(|m| !m.is_null());
            }
            RunOutcome::Done
        }
        "cancelled" => RunOutcome::Cancelled,
        "error" | "lost" => RunOutcome::Failed(format!(
            "the gen seat failed the job: {}",
            end.body["error"].as_str().unwrap_or("<no reason given>")
        )),
        other => RunOutcome::Failed(format!("the gen seat answered an unknown state {other:?}")),
    }
}

/// The comfy route (M2): one C1 job through the torogao-comfy
/// driver. The broker owns the HTTP surface and the job
/// directory; the driver owns the lifecycle, the approvals,
/// the custody, and the C1 record. The broker never
/// self-approves: a job no standing approval covers fails by
/// name. Frozen outputs are copied into the job directory
/// and RE-HASHED here before delivery, the edit route's
/// discipline: a mismatch against the C1 record fails the
/// job by name. The broker deadline bounds the driver's
/// polling; a cancel lands between rounds (a round in flight
/// is the driver's own poll, bounded by the same deadline).
#[allow(clippy::too_many_lines)]
fn run_comfy(
    broker: &Broker,
    id: &str,
    meta: &JobSnapshot,
    dir: &std::path::Path,
    cancel: &AtomicBool,
    _started: Instant,
) -> RunOutcome {
    let comfy = meta.comfy.as_ref().expect("comfy snapshot");
    let (Some(registry_dir), Some(records_dir)) =
        (broker.comfy_registry.clone(), broker.comfy_records.clone())
    else {
        return RunOutcome::Failed(
            "comfy route is not configured on this broker (start it with \
             --comfy-registry and --comfy-records)"
                .to_string(),
        );
    };
    let registry = match torogao_comfy::registry::Registry::load(&registry_dir) {
        Ok(registry) => registry,
        Err(error) => {
            return RunOutcome::Failed(format!("comfy registry refused: {error}"));
        }
    };
    let workflow = match registry.lookup(&comfy.declaration.workflow_sha256) {
        Some(workflow) => workflow.clone(),
        None => {
            return RunOutcome::Failed(format!(
                "unregistered_workflow: {} is not in the registry",
                comfy.declaration.workflow_sha256
            ));
        }
    };
    let class = torogao_comfy::custody::class_for_workflow(&workflow.name);
    let headroom = match probe_headroom(&broker.headroom) {
        Ok(headroom) => headroom,
        Err(message) => {
            return RunOutcome::Failed(format!(
                "headroom probe failed: {message} — the broker never guesses VRAM"
            ));
        }
    };
    if !fits(class.cold_need_mib(), headroom.free_mib) {
        return RunOutcome::Failed(format!(
            "headroom: the {} class needs {} MiB cold, {} MiB free ({} MiB margin \
             held) — refused by name rather than OOMing the clone",
            class.name(),
            class.cold_need_mib(),
            headroom.free_mib,
            torogao_gen_broker::HEADROOM_MARGIN_MIB,
        ));
    }
    let mut config =
        torogao_comfy::DriverConfig::new(records_dir.clone(), broker.comfy_home.clone());
    config.poll_deadline = broker.deadline;
    let mode = if broker.comfy_external {
        torogao_comfy::custody::CustodyMode::External {
            endpoint: broker.comfy.addr.to_string(),
        }
    } else {
        torogao_comfy::custody::CustodyMode::Managed
    };
    let backend_port = broker.comfy.addr.port();
    let external = broker.comfy_external;
    let factory: torogao_comfy::driver::BackendFactory =
        Box::new(move |class: torogao_comfy::custody::RouteClass| {
            let port = if external { backend_port } else { class.port() };
            Box::new(torogao_comfy::backend::HttpBackend::new(
                port,
                Duration::from_secs(120),
            )) as Box<dyn torogao_comfy::backend::Backend>
        });
    let launcher: Box<dyn torogao_comfy::custody::Launcher> = if broker.comfy_external {
        Box::new(torogao_comfy::custody::FakeLauncher::default())
    } else {
        Box::new(torogao_comfy::custody::ProcessLauncher::default())
    };
    let mut driver = torogao_comfy::Driver::new(
        registry,
        config,
        factory,
        launcher,
        Box::new(torogao_comfy::driver::LocalFetcher),
        mode,
    );
    if let Some(path) = &broker.comfy_approvals {
        match std::fs::read_to_string(path) {
            Ok(approvals_text) => {
                match serde_json::from_str::<Vec<torogao_comfy::driver::StandingApproval>>(
                    &approvals_text,
                ) {
                    Ok(approvals) => {
                        for approval in approvals {
                            driver.add_standing_approval(approval);
                        }
                    }
                    Err(error) => {
                        return RunOutcome::Failed(format!(
                            "standing approvals file {} is not a standing-approval \
                             list: {error}",
                            path.display()
                        ));
                    }
                }
            }
            Err(error) => {
                return RunOutcome::Failed(format!(
                    "standing approvals file {} unreadable: {error}",
                    path.display()
                ));
            }
        }
    }
    let job_hash = match driver.submit(&comfy.body, unix_now()) {
        Ok(job_hash) => job_hash,
        Err(error) => return RunOutcome::Failed(error.to_string()),
    };
    set_upstream(broker, id, "torogao-comfy", &job_hash);
    let Some(submitted) = driver.record(&job_hash) else {
        return RunOutcome::Failed(format!(
            "the C1 record for job {job_hash} vanished after submit"
        ));
    };
    if submitted.state != torogao_comfy::driver::JobState::Approved {
        return RunOutcome::Failed(format!(
            "unapproved_execution: job {} is {} and holds no approval (no standing \
             approval covers it and the broker never self-approves)",
            job_hash,
            submitted.state.name()
        ));
    }
    if cancel.load(Ordering::SeqCst) {
        return RunOutcome::Cancelled;
    }
    // One round per broker job: a failed attempt fails the
    // job by name (the attempt stands in the C1 record, and
    // the declaration's idempotency key makes a lane's
    // resubmission safe). More rounds are the lane's call,
    // declared in the next submission.
    let (retained_round, retained_outputs) = match driver.execute_round(&job_hash, unix_now()) {
        Ok(torogao_comfy::driver::RoundReport::Retained { round, outputs }) => (round, outputs),
        Ok(torogao_comfy::driver::RoundReport::AttemptFailed { message }) => {
            return RunOutcome::Failed(format!(
                "the comfy backend failed job {job_hash}: {message} (the attempt \
                     is recorded in the C1 record)"
            ));
        }
        Err(error) => return RunOutcome::Failed(error.to_string()),
    };
    if let Err(error) = driver.close(&job_hash, unix_now()) {
        return RunOutcome::Failed(error.to_string());
    }
    let mut records: Vec<(ArtefactRecord, PathBuf)> = Vec::new();
    for output in &retained_outputs {
        let source = records_dir
            .join(&submitted.lane)
            .join(&job_hash)
            .join(&output.path);
        let name = format!("comfy-round{retained_round}-{}", output.filename);
        let dest = dir.join(&name);
        let bytes = match std::fs::read(&source) {
            Ok(bytes) => bytes,
            Err(error) => {
                return RunOutcome::Failed(format!(
                    "frozen output {} unreadable: {error}",
                    source.display()
                ));
            }
        };
        let actual = sha256_hex(&bytes);
        if actual != output.sha256 {
            return RunOutcome::Failed(format!(
                "frozen output {name} sha mismatch: the C1 record froze {}, \
                 the bytes hash to {actual} — delivered nothing",
                output.sha256
            ));
        }
        if let Err(error) = std::fs::write(&dest, &bytes) {
            return RunOutcome::Failed(format!("cannot write artefact {name}: {error}"));
        }
        records.push((
            ArtefactRecord {
                name,
                kind: output.kind.clone(),
                sha256: actual,
                bytes: bytes.len() as u64,
            },
            dest,
        ));
    }
    if records.is_empty() {
        return RunOutcome::Failed("the comfy job retained no outputs".to_string());
    }
    let delivered_kind = records[0].0.kind.clone();
    let mut jobs = broker.jobs.lock().unwrap();
    if let Some(job) = jobs.get_mut(id) {
        job.artefacts = records;
        job.delivered_kind = Some(delivered_kind);
    }
    RunOutcome::Done
}

fn run_edit(
    broker: &Broker,
    id: &str,
    meta: &JobSnapshot,
    dir: &std::path::Path,
    cancel: &AtomicBool,
    started: Instant,
) -> RunOutcome {
    let headroom = match probe_headroom(&broker.headroom) {
        Ok(headroom) => headroom,
        Err(message) => {
            return RunOutcome::Failed(format!(
                "headroom probe failed: {message} — the broker never guesses VRAM"
            ));
        }
    };
    let (canvas_w, canvas_h) = meta.canvas_dimensions.unwrap_or((0, 0));
    let canvas_pixels = u64::from(canvas_w) * u64::from(canvas_h);
    if let Err(refusal) =
        check_edit_fits(canvas_pixels, headroom.free_mib, comfy_alive(&broker.comfy))
    {
        return RunOutcome::Failed(refusal.to_string());
    }
    // Forward the lane's own document, byte for byte: it is
    // re-read from the staged request, and the edit block is
    // extracted exactly as submitted.
    let request_text = match std::fs::read_to_string(dir.join("request.json")) {
        Ok(text) => text,
        Err(e) => return RunOutcome::Failed(format!("cannot re-read the staged job: {e}")),
    };
    let request_value: Value = match serde_json::from_str(&request_text) {
        Ok(value) => value,
        Err(e) => return RunOutcome::Failed(format!("the staged job is not JSON: {e}")),
    };
    let edit_body = request_value["edit"].clone();
    let (status, submitted) = match http_json(
        &broker.edit_broker,
        "POST",
        "/jobs",
        Some(&edit_body),
        Duration::from_secs(30),
    ) {
        Ok(pair) => pair,
        Err(message) => {
            return RunOutcome::Failed(format!(
                "the edit broker is unreachable at {}: {message}",
                broker.edit_broker.url
            ));
        }
    };
    if status != 202 {
        return RunOutcome::Failed(format!(
            "the edit broker refused the job ({status}): {}",
            submitted["error"].as_str().unwrap_or("<no reason given>")
        ));
    }
    let upstream_id = submitted["id"].as_str().unwrap_or_default().to_string();
    set_upstream(broker, id, "torogao-edit-broker", &upstream_id);
    let end = await_upstream(broker, &broker.edit_broker, &upstream_id, cancel, started);
    if end.deadline_hit {
        return RunOutcome::Failed(format!(
            "the job exceeded the {} s deadline and was interrupted at the edit \
             broker; its result is discarded",
            broker.deadline.as_secs()
        ));
    }
    match end.body["state"].as_str().unwrap_or("") {
        "done" => {
            if cancel.load(Ordering::SeqCst) {
                return RunOutcome::Cancelled;
            }
            // Every artefact the T2 broker reports is decoded
            // and RE-HASHED here: the sha in this broker's
            // sidecar is computed from the bytes this broker
            // holds, and a mismatch against the upstream's
            // reported sha fails the job by name — a corrupted
            // or substituted frame is never delivered under a
            // borrowed hash.
            let mut records: Vec<(ArtefactRecord, PathBuf)> = Vec::new();
            if let Some(artefacts) = end.body["artefacts"].as_array() {
                for artefact in artefacts {
                    let name = artefact["name"].as_str().unwrap_or("artefact.png");
                    let kind = artefact["kind"].as_str().unwrap_or("unknown");
                    let reported = artefact["sha256"].as_str().unwrap_or("");
                    let Some(encoded) = artefact["image_png_base64"].as_str() else {
                        return RunOutcome::Failed(format!(
                            "the edit broker's artefact {name} carries no bytes"
                        ));
                    };
                    let bytes = match base64_decode(encoded) {
                        Ok(bytes) => bytes,
                        Err(message) => {
                            return RunOutcome::Failed(format!(
                                "the edit broker's artefact {name} is not valid base64: {message}"
                            ));
                        }
                    };
                    let actual = sha256_hex(&bytes);
                    if actual != reported {
                        return RunOutcome::Failed(format!(
                            "artefact {name} sha mismatch: the edit broker reported \
                             {reported}, the decoded bytes hash to {actual} — \
                             delivered nothing"
                        ));
                    }
                    let path = dir.join(name);
                    if let Err(e) = std::fs::write(&path, &bytes) {
                        return RunOutcome::Failed(format!("cannot write artefact {name}: {e}"));
                    }
                    records.push((
                        ArtefactRecord {
                            name: name.to_string(),
                            kind: kind.to_string(),
                            sha256: actual,
                            bytes: bytes.len() as u64,
                        },
                        path,
                    ));
                }
            }
            if records.is_empty() {
                return RunOutcome::Failed(
                    "the edit broker reported done without artefacts".to_string(),
                );
            }
            let delivered = end.body["delivered"].as_str().map(str::to_string);
            let mut jobs = broker.jobs.lock().unwrap();
            if let Some(job) = jobs.get_mut(id) {
                job.artefacts = records;
                job.delivered_kind = delivered;
                job.edit_models = end.body.get("models").cloned().filter(|m| !m.is_null());
            }
            RunOutcome::Done
        }
        "cancelled" => RunOutcome::Cancelled,
        "error" | "lost" => RunOutcome::Failed(format!(
            "the edit broker failed the job: {}",
            end.body["error"].as_str().unwrap_or("<no reason given>")
        )),
        other => RunOutcome::Failed(format!(
            "the edit broker answered an unknown state {other:?}"
        )),
    }
}

/// The uniform generation-record/1 block for a job at its
/// terminal state, assembled from the job's own record: the
/// model identities its route reported, the workflow hash of
/// the exact document that ran, the resolved seed, the full
/// effective parameter set, and the route's named residue.
/// Origination and edit jobs carry no per-job lane label, so
/// their content label is the Bloch default for unclassified
/// NTRanch origin: nsfw. A comfy job's label is its
/// declaration's own lane.
fn provenance_for(job: &Job, artefacts: &[ArtefactRecord]) -> Value {
    let meta = &job.meta;
    match meta.route {
        Route::Origination => {
            let doc = meta.origination.as_ref();
            let (width, height) = job
                .size_chosen
                .or_else(|| doc.map(|d| (d.width, d.height)))
                .unwrap_or((0, 0));
            let parameters = doc
                .map(|d| d.seat_body(width, height))
                .unwrap_or(Value::Null);
            let workflow_sha256 = sha256_hex(
                serde_json::to_string(&parameters)
                    .unwrap_or_default()
                    .as_bytes(),
            );
            let (models, note) = match &job.seat_model {
                Some(model) => (
                    json!([{
                        "id": model["id"],
                        "role": "checkpoint",
                        "version": Value::Null,
                        "sha256": model["sha256"],
                    }]),
                    None,
                ),
                None => (
                    json!([]),
                    Some(
                        "the gen seat did not report its checkpoint hash, so \
                         the model is identified only by the seat's \
                         configured checkpoint",
                    ),
                ),
            };
            build_provenance(
                meta.route,
                models,
                "torogao-gen/origination",
                &workflow_sha256,
                doc.map(|d| d.seed),
                parameters,
                artefacts,
                "nsfw",
                note,
            )
        }
        Route::Edit => {
            // The workflow of record is the lane's own edit
            // document, re-read from the staged request exactly
            // as the forwarding path reads it.
            let parameters = std::fs::read_to_string(job.dir.join("request.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .map(|value| value["edit"].clone())
                .unwrap_or(Value::Null);
            let workflow_sha256 = sha256_hex(
                serde_json::to_string(&parameters)
                    .unwrap_or_default()
                    .as_bytes(),
            );
            let (models, note) = match &job.edit_models {
                Some(reported) => {
                    let models = reported
                        .as_array()
                        .map(|files| {
                            files
                                .iter()
                                .map(|f| {
                                    json!({
                                        "id": f["file"],
                                        "role": f["role"],
                                        "version": Value::Null,
                                        "sha256": f["sha256"],
                                    })
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    (Value::Array(models), None)
                }
                None => (
                    json!([{
                        "id": meta.edit_config,
                        "role": "edit_config",
                        "version": Value::Null,
                        "sha256": Value::Null,
                    }]),
                    Some(
                        "the edit driver did not report weight hashes (the \
                         Python-driver route), so the edit stack is \
                         identified by its config name only",
                    ),
                ),
            };
            build_provenance(
                meta.route,
                models,
                "torogao-edit-broker/edit",
                &workflow_sha256,
                meta.edit_seed,
                parameters,
                artefacts,
                "nsfw",
                note,
            )
        }
        Route::Comfy => {
            let Some(comfy) = &meta.comfy else {
                return Value::Null;
            };
            let declaration = &comfy.declaration;
            let models = declaration
                .models
                .iter()
                .map(|m| {
                    json!({
                        "id": m.source,
                        "role": m.role,
                        "version": Value::Null,
                        "sha256": m.sha256,
                    })
                })
                .collect::<Vec<_>>();
            let parameters = json!({
                "parameters": declaration.parameters,
                "seeds": declaration.seeds,
                "round_budget": declaration.round_budget,
            });
            build_provenance(
                meta.route,
                Value::Array(models),
                "torogao-comfy/c1",
                &declaration.workflow_sha256,
                declaration.seeds.first().copied(),
                parameters,
                artefacts,
                declaration.lane.name(),
                None,
            )
        }
    }
}

/// Terminal bookkeeping for every job, on every path: set
/// the state, then write the sidecar — a failed or cancelled
/// job's provenance is written too, with its error.
fn finish(broker: &Broker, id: &str, outcome: RunOutcome, started: Option<Instant>) {
    let mut jobs = broker.jobs.lock().unwrap();
    let Some(job) = jobs.get_mut(id) else { return };
    job.elapsed_ms = started.map(|s| s.elapsed().as_millis() as u64);
    match outcome {
        RunOutcome::Done => job.state = JobState::Done,
        RunOutcome::Failed(message) => {
            job.error = Some(message.clone());
            job.state = JobState::Error(message);
        }
        RunOutcome::Cancelled => job.state = JobState::Cancelled,
    }
    let artefacts: Vec<ArtefactRecord> = job.artefacts.iter().map(|(r, _)| r.clone()).collect();
    let provenance = provenance_for(job, &artefacts);
    let sidecar = Sidecar {
        job_id: id.to_string(),
        route: job.meta.route,
        state: job.state.name().to_string(),
        canon_pin: job.meta.canon_pin.clone(),
        vram_class: job.meta.vram_class,
        positive: job.meta.origination.as_ref().map(|d| d.positive.clone()),
        negative: job.meta.origination.as_ref().map(|d| d.negative.clone()),
        seed: match job.meta.route {
            Route::Origination => job.meta.origination.as_ref().map(|d| d.seed),
            Route::Edit => job.meta.edit_seed,
            Route::Comfy => job
                .meta
                .comfy
                .as_ref()
                .and_then(|d| d.declaration.seeds.first().copied()),
        },
        sampler: job.meta.origination.as_ref().map(|d| d.sampler.clone()),
        scheduler: job.meta.origination.as_ref().map(|d| d.scheduler.clone()),
        steps: job.meta.origination.as_ref().map(|d| d.steps),
        cfg: job.meta.origination.as_ref().map(|d| d.cfg),
        size_requested: job.meta.origination.as_ref().map(|d| (d.width, d.height)),
        size_chosen: job.size_chosen,
        edit_config: job.meta.edit_config.clone(),
        canvas_sha256: job.meta.canvas_sha256.clone(),
        canvas_dimensions: job.meta.canvas_dimensions,
        upstream_engine: job.upstream_engine.clone(),
        upstream_job_id: job.upstream_job_id.clone(),
        noise_sha256: job.noise_sha256.clone(),
        comfy_job_hash: job
            .meta
            .comfy
            .as_ref()
            .map(|d| torogao_comfy::declaration::job_hash(&d.declaration)),
        provenance,
        artefacts,
        delivered_kind: job.delivered_kind.clone(),
        error: job.error.clone(),
        submitted_unix: job.submitted_unix,
        finished_unix: unix_now(),
        elapsed_ms: job.elapsed_ms,
    };
    match write_sidecar(&job.dir, &sidecar) {
        Ok((_, sha)) => {
            job.sidecar = Some(sidecar.to_value());
            job.sidecar_sha256 = Some(sha);
        }
        Err(e) => {
            eprintln!("torogao-gen-broker: cannot write sidecar for {id}: {e}");
        }
    }
}

// ---------------------------------------------------------------------------
// The HTTP surface.

fn handle(
    stream: &mut TcpStream,
    broker: &Broker,
    tx: &mpsc::Sender<String>,
) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end;
    loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find(&buf, b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > HEADERS_BYTES_MAX {
            return respond(stream, 431, &json!({"error": "headers too large"}));
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let content_length: usize = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .and_then(|v| v.trim().parse().ok())
        })
        .unwrap_or(0);
    if content_length > BODY_BYTES_MAX {
        return respond(stream, 413, &json!({"error": "body too large"}));
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    match (method, path) {
        ("GET", "/health") => {
            let seat = upstream_health(&broker.seat);
            let edit = upstream_health(&broker.edit_broker);
            let seat_loaded = seat
                .as_ref()
                .map(|h| h["model_loaded"].as_bool().unwrap_or(false))
                .unwrap_or(false);
            let edit_loaded = edit
                .as_ref()
                .map(|h| h["model_loaded"].as_bool().unwrap_or(false))
                .unwrap_or(false);
            let headroom = probe_headroom(&broker.headroom);
            respond(
                stream,
                200,
                &json!({
                    "engine": ENGINE_ID,
                    // Both upstreams answered and report
                    // loaded: the broker can serve both
                    // routes. The blocks below report each
                    // side separately.
                    "model_loaded": seat_loaded && edit_loaded,
                    "seat": {
                        "url": broker.seat.url,
                        "reachable": seat.is_ok(),
                        "model_loaded": seat_loaded,
                    },
                    "edit_broker": {
                        "url": broker.edit_broker.url,
                        "reachable": edit.is_ok(),
                        "model_loaded": edit_loaded,
                    },
                    "headroom": match &headroom {
                        Ok(h) => json!({"free_mib": h.free_mib, "total_mib": h.total_mib}),
                        Err(message) => json!({"error": message}),
                    },
                    "queue_depth": broker.queue.lock().unwrap().len(),
                }),
            )
        }
        ("GET", "/jobs") => {
            let jobs = broker.jobs.lock().unwrap();
            let mut counts = HashMap::new();
            for job in jobs.values() {
                *counts.entry(job.state.name()).or_insert(0u64) += 1;
            }
            let queue: Vec<String> = broker.queue.lock().unwrap().iter().cloned().collect();
            respond(stream, 200, &json!({"counts": counts, "queue": queue}))
        }
        ("POST", "/jobs") => submit(stream, broker, tx, &body),
        ("GET", p) if p.starts_with("/jobs/") => {
            let id = &p["/jobs/".len()..];
            poll(stream, broker, id)
        }
        ("POST", p) if p.starts_with("/jobs/") && p.ends_with("/interrupt") => {
            let id = &p["/jobs/".len()..p.len() - "/interrupt".len()];
            let jobs = broker.jobs.lock().unwrap();
            if let Some(job) = jobs.get(id) {
                job.cancel.store(true, Ordering::SeqCst);
                respond(stream, 200, &json!({"id": id, "interrupted": true}))
            } else {
                respond(stream, 404, &json!({"error": "no such job"}))
            }
        }
        _ => respond(stream, 404, &json!({"error": "not found"})),
    }
}

fn submit(
    stream: &mut TcpStream,
    broker: &Broker,
    tx: &mpsc::Sender<String>,
    body: &[u8],
) -> std::io::Result<()> {
    let parsed: Value = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(e) => return respond(stream, 400, &json!({"error": format!("bad json: {e}")})),
    };
    let document = match parse_job_document(&parsed) {
        Ok(document) => document,
        Err(refusal) => {
            return respond(stream, 400, &json!({"error": refusal.to_string()}));
        }
    };
    // The can-never-fit refusal: a job whose cold need plus
    // the margin exceeds the whole card is refused HERE, by
    // name, not queued to fail later. When the probe itself
    // fails the job is still accepted — the worker's probe
    // will fail it by name, and submit stays honest about
    // what it checked.
    if let Ok(headroom) = probe_headroom(&broker.headroom) {
        let need = document.cold_need_mib();
        if can_never_fit(need, headroom.total_mib) {
            return respond(
                stream,
                400,
                &json!({"error": format!(
                    "headroom: this job needs {need} MiB cold and the card holds {} MiB \
                     in total — it can never fit and is refused by name at submit",
                    headroom.total_mib
                )}),
            );
        }
    }
    if broker.jobs.lock().unwrap().len() >= JOBS_RETAINED_MAX {
        return respond(
            stream,
            429,
            &json!({"error": "broker job table is full; poll and let jobs finish"}),
        );
    }
    let id = {
        let mut next = broker.next_id.lock().unwrap();
        let id = format!("job-{}", *next);
        *next += 1;
        id
    };
    let dir = broker.work_dir.join(&id);
    if let Err(e) =
        std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join("request.json"), body))
    {
        return respond(
            stream,
            500,
            &json!({"error": format!("cannot stage job files for {id}: {e}")}),
        );
    }
    let meta = meta_of(&document);
    broker.jobs.lock().unwrap().insert(
        id.clone(),
        Job {
            state: JobState::Queued,
            meta,
            dir,
            submitted_unix: unix_now(),
            error: None,
            cancel: Arc::new(AtomicBool::new(false)),
            elapsed_ms: None,
            upstream_engine: None,
            upstream_job_id: None,
            noise_sha256: None,
            seat_model: None,
            edit_models: None,
            size_chosen: None,
            artefacts: Vec::new(),
            delivered_kind: None,
            sidecar: None,
            sidecar_sha256: None,
        },
    );
    broker.queue.lock().unwrap().push_back(id.clone());
    let _ = tx.send(id.clone());
    respond(stream, 202, &json!({"id": id}))
}

/// Derive the table metadata from a validated document. The
/// edit canvas's hash and dimensions are computed HERE, at
/// submit, from the submitted bytes — the sidecar's canvas
/// ground truth is the broker's own measurement.
fn meta_of(document: &GenJobDocument) -> JobMeta {
    let (edit_seed, edit_config, edit_config_label, canvas_sha256, canvas_dimensions) =
        match &document.edit {
            Some(edit) => (
                Some(edit.seed),
                Some(edit.config.name().to_string()),
                Some(edit.config.label().to_string()),
                Some(sha256_hex(&edit.canvas_png)),
                png_dimensions(&edit.canvas_png),
            ),
            None => (None, None, None, None, None),
        };
    JobMeta {
        route: document.route,
        canon_pin: document.canon_pin.clone(),
        vram_class: document.vram_class,
        origination: document.origination.clone(),
        comfy: document.comfy.clone(),
        edit_seed,
        edit_config,
        edit_config_label,
        canvas_sha256,
        canvas_dimensions,
    }
}

fn poll(stream: &mut TcpStream, broker: &Broker, id: &str) -> std::io::Result<()> {
    let jobs = broker.jobs.lock().unwrap();
    let Some(job) = jobs.get(id) else {
        return respond(stream, 404, &json!({"error": "no such job"}));
    };
    let queue_position = if job.state == JobState::Queued {
        broker
            .queue
            .lock()
            .unwrap()
            .iter()
            .position(|queued| queued == id)
    } else {
        None
    };
    let mut out = json!({
        "id": id,
        "route": job.meta.route.name(),
        "state": job.state.name(),
        "error": job.error,
        "elapsed_ms": job.elapsed_ms,
        "canon_pin": job.meta.canon_pin,
        "vram_class": job.meta.vram_class.map(|c| c.name()),
        "queue_position": queue_position,
    });
    match job.meta.route {
        Route::Origination => {
            let doc = job.meta.origination.as_ref().expect("origination meta");
            out["seed"] = json!(doc.seed);
            out["size_requested"] = json!({"width": doc.width, "height": doc.height});
            out["size_chosen"] = match job.size_chosen {
                Some((w, h)) => json!({"width": w, "height": h}),
                None => Value::Null,
            };
        }
        Route::Edit => {
            out["seed"] = json!(job.meta.edit_seed);
            out["config"] = json!(job.meta.edit_config);
            out["config_label"] = json!(job.meta.edit_config_label);
        }
        Route::Comfy => {
            let doc = job.meta.comfy.as_ref().expect("comfy meta");
            out["seed"] = json!(doc.declaration.seeds.first().copied());
            out["workflow_sha256"] = json!(doc.declaration.workflow_sha256);
            out["comfy_job_hash"] = json!(torogao_comfy::declaration::job_hash(&doc.declaration));
        }
    }
    if job.sidecar.is_some() {
        out["sidecar"] = job.sidecar.clone().unwrap_or(Value::Null);
        out["sidecar_sha256"] = json!(job.sidecar_sha256);
    }
    if job.state == JobState::Done {
        let mut list = Vec::new();
        let mut delivered_b64 = Value::Null;
        for (record, path) in &job.artefacts {
            let image = match std::fs::read(path) {
                Ok(bytes) => Value::String(base64_encode(&bytes)),
                Err(_) => Value::Null,
            };
            if job.delivered_kind.as_deref() == Some(record.kind.as_str()) {
                delivered_b64 = image.clone();
            }
            list.push(json!({
                "name": record.name,
                "kind": record.kind,
                "sha256": record.sha256,
                "bytes": record.bytes,
                "image_png_base64": image,
            }));
        }
        out["artefacts"] = Value::Array(list);
        out["image_png_base64"] = delivered_b64;
        out["delivered"] = json!(job.delivered_kind);
    }
    respond(stream, 200, &out)
}

fn respond(stream: &mut TcpStream, code: u32, body: &Value) -> std::io::Result<()> {
    let text = body.to_string();
    let reason = match code {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        404 => "Not Found",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\ncontent-type: application/json\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n",
        text.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(text.as_bytes())?;
    stream.flush()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}
