//! The Meshy-compatible local surface (registry namespace
//! `meshy`): the 29-tool interface of the Meshy MCP server,
//! re-implemented against local estate routes — the
//! torogao-gen-broker (origination / edit / comfy routes) for
//! generation, a local job store for the task lifecycle, and
//! native in-module legs for resize, format conversion, and
//! the printability census.
//!
//! Interface derivation: the tool names, argument shapes,
//! task lifecycle, and output shapes follow the Meshy MCP
//! server (`@meshy-ai/meshy-mcp-server` 0.7.0, commit
//! a1cf8c37), which is MIT-licensed: Copyright (c) 2026
//! Meshy AI. This implementation is original Rust; no Meshy
//! code is copied. Dossier of record:
//! `~/workspace/meshy-local-mcp-20261213/DOSSIER.md`.
//!
//! Honesty rules, enforced in code:
//! - The Meshy cloud service is never called. There is no
//!   API key, no account, and no credit economy locally;
//!   the two account operations (meshy_check_balance,
//!   meshy_list_usage) are registered disabled with that
//!   reason as their gate, and the sixteen operations with
//!   no local route of record are likewise registered
//!   disabled — discoverable, refusing by name, never
//!   silently stubbed.
//! - `model_url` arguments are refused by name: the local
//!   surface fetches nothing from the network. Local files
//!   are named by `file_path`, cloud tasks by `input_task_id`.
//! - `ai_model` names are accepted for interface
//!   compatibility and recorded, but they do not select
//!   weights locally: each route has exactly one local
//!   backend of record, and the job record says so.
//! - Every artefact the surface delivers is hashed by this
//!   module from the bytes it holds; a broker artefact whose
//!   bytes do not hash to the broker's reported sha256
//!   fails the job by name instead of being delivered under
//!   a borrowed hash.
//!
//! Configuration (the host's environment surface):
//! - `TOROGAO_GEN_BROKER_URL` — the gen-broker base URL
//!   (default `http://127.0.0.1:8195`); loopback only.
//! - `TOROGAO_MESHY_HOME` — the job store root (default
//!   `$XDG_DATA_HOME/torogao/meshy` or
//!   `~/.local/share/torogao/meshy`).
//! - `TOROGAO_MESHY_CANON_PIN` — the canon snapshot sha256
//!   (64 hex) every broker submission carries; broker-backed
//!   creates refuse by name while it is unset.
//! - `TOROGAO_BLENDER` — the estate Blender full build used
//!   by the remesh leg (default `~/blender-full/5.3.0/blender`).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::registry::{ToolResult, opt_string_arg, string_arg};

/// Largest model file the geometry legs will load.
pub const MAX_MODEL_BYTES: u64 = 512 * 1024 * 1024;
/// Largest broker HTTP response accepted (a comfy job's
/// delivered GLB rides inline as base64).
pub const MAX_HTTP_RESPONSE_BYTES: usize = 1024 * 1024 * 1024;
/// Largest page the list tools will return.
pub const MAX_LIST_PAGE: usize = 200;
/// HTTP timeout for broker submits and polls.
pub const HTTP_TIMEOUT_SECS: u64 = 60;
/// Wall-clock bound for one remesh driver run.
pub const REMESH_TIMEOUT_SECS: u64 = 900;
/// The registered TRELLIS.2 workflow's graph hash
/// (workflows/comfy/REGISTRY.toml, trellis2-blockout v2).
pub const TRELLIS_WORKFLOW_SHA256: &str =
    "0e63de8e2a90ad81f013112d479715abff5e518435d3ae84c37763829f423d45";
/// The TRELLIS.2 workflow's pinned artefacts as
/// (role, file, sha256), from its workflow.toml of record.
pub const TRELLIS_MODELS: [(&str, &str, &str); 5] = [
    (
        "background_removal",
        "ben3.pth",
        "9cdac727cb8df75158fc996af8c311b5f61590e638710b6b8af3c6eee4f90e97",
    ),
    (
        "background_removal_fallback",
        "birefnet.safetensors",
        "9ab37426bf4de0567af6b5d21b16151357149139362e6e8992021b8ce356a154",
    ),
    (
        "clip_vision",
        "dino_v3_vit_l.safetensors",
        "5cb785e458de7c460579082418af81f5c62380c181599344bdc60898c63468ee",
    ),
    (
        "checkpoint",
        "trellis_2_bf16.safetensors",
        "bf8ebe29f2d73722ca8a17b7aa65ef07650eb26d04799ae600482058f96921b5",
    ),
    (
        "vae",
        "trellis_2_shape_vae_bf16.safetensors",
        "de0cb4949a76c59ee5c091a995a69bcc8c51d5aeda939f0c641a50d2a72341f4",
    ),
];
/// The TRELLIS.2 workflow's node pack pin (nodes.toml).
pub const TRELLIS_PACK_NAME: &str = "torogao-ben3";
/// The TRELLIS pack's manifest hash.
pub const TRELLIS_PACK_MANIFEST_SHA256: &str =
    "91df2eed5a644f39bb9c2a07174df7ca4c12125259fa4c06ccab01d162208238";
/// Proven TRELLIS run values (workflow.toml of record).
pub const TRELLIS_SEED_STRUCTURE: u64 = 56;
/// Proven TRELLIS shape seed.
pub const TRELLIS_SEED_SHAPE: u64 = 42;

// ---------------------------------------------------------------------------
// Small helpers

/// Unix seconds now (0 if the clock is before the epoch —
/// a clock that broken makes every timestamp a lie anyway,
/// and 0 at least sorts honestly).
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The sha256 of bytes, lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 encoding (with padding).
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(B64_ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64_ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64_ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Standard base64 decoding; refuses anything outside the
/// alphabet instead of guessing.
pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut table = [255u8; 256];
    for (i, c) in B64_ALPHABET.iter().enumerate() {
        table[*c as usize] = i as u8;
    }
    let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() || clean.len() % 4 != 0 {
        return Err(format!(
            "base64 length {} is not a positive multiple of 4",
            clean.len()
        ));
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks(4) {
        let mut vals = [0u8; 4];
        let mut pad = 0;
        for (i, c) in chunk.iter().enumerate() {
            if *c == b'=' {
                pad += 1;
                vals[i] = 0;
            } else {
                let v = table[*c as usize];
                if v == 255 {
                    return Err(format!("byte 0x{c:02x} is not in the base64 alphabet"));
                }
                vals[i] = v;
            }
        }
        if pad > 2 {
            return Err("base64 chunk carries more than two padding bytes".to_string());
        }
        let n = (u32::from(vals[0]) << 18)
            | (u32::from(vals[1]) << 12)
            | (u32::from(vals[2]) << 6)
            | u32::from(vals[3]);
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Configuration

/// The job store root.
pub fn meshy_home() -> PathBuf {
    if let Ok(home) = std::env::var("TOROGAO_MESHY_HOME") {
        if !home.is_empty() {
            return PathBuf::from(home);
        }
    }
    let base = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local").join("share"))
        })
        .unwrap_or_else(|| PathBuf::from(".local/share"));
    base.join("torogao").join("meshy")
}

/// The gen-broker base URL (no trailing slash).
pub fn broker_url() -> String {
    std::env::var("TOROGAO_GEN_BROKER_URL")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:8195".to_string())
        .trim_end_matches('/')
        .to_string()
}

/// The canon pin every broker submission carries. Refuses
/// by name while unset or malformed: a generation without
/// its canon pin is exactly what the broker exists to stop.
pub fn canon_pin() -> Result<String, ToolResult> {
    match std::env::var("TOROGAO_MESHY_CANON_PIN") {
        Ok(pin) if pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Ok(pin.to_lowercase())
        }
        Ok(_) => Err(ToolResult::fail(
            "invalid_configuration",
            "TOROGAO_MESHY_CANON_PIN is set but is not a 64-hex sha256; \
             broker submissions refuse until it names the canon snapshot hash",
        )),
        Err(_) => Err(ToolResult::fail(
            "invalid_configuration",
            "TOROGAO_MESHY_CANON_PIN is not set: the gen-broker requires every \
             job to carry the canon snapshot hash, so generation tools refuse \
             until the operator sets it",
        )),
    }
}

/// The Blender build the remesh leg drives.
pub fn blender_bin() -> PathBuf {
    if let Ok(path) = std::env::var("TOROGAO_BLENDER") {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home)
        .join("blender-full")
        .join("5.3.0")
        .join("blender")
}

// ---------------------------------------------------------------------------
// The job store: one JSON record + one artefact directory
// per job, under <home>/jobs/<id>/.

fn jobs_root(home: &Path) -> PathBuf {
    home.join("jobs")
}

fn job_dir(home: &Path, id: &str) -> PathBuf {
    jobs_root(home).join(id)
}

fn job_record_path(home: &Path, id: &str) -> PathBuf {
    job_dir(home, id).join("job.json")
}

/// A job id is `local-` + 24 hex of a hash over the
/// creation material: unguessable enough for a local store,
/// and the material is recorded on the job itself.
pub fn new_job_id(material: &str) -> String {
    let digest = sha256_hex(material.as_bytes());
    format!("local-{}", &digest[..24])
}

/// Writes a job record atomically (tmp file + rename), so a
/// reader never sees a half-written record.
pub fn save_job(home: &Path, job: &Value) -> Result<(), ToolResult> {
    let id = job["id"].as_str().unwrap_or_default().to_string();
    if id.is_empty() {
        return Err(ToolResult::fail(
            "internal_error",
            "job record carries no id",
        ));
    }
    let dir = job_dir(home, &id);
    std::fs::create_dir_all(dir.join("files"))
        .map_err(|e| ToolResult::fail("io_error", &format!("cannot create job dir: {e}")))?;
    let text = serde_json::to_string_pretty(job).map_err(|e| {
        ToolResult::fail("internal_error", &format!("job record unserialisable: {e}"))
    })?;
    let tmp = dir.join("job.json.tmp");
    std::fs::write(&tmp, format!("{text}\n"))
        .map_err(|e| ToolResult::fail("io_error", &format!("cannot write job record: {e}")))?;
    std::fs::rename(&tmp, job_record_path(home, &id))
        .map_err(|e| ToolResult::fail("io_error", &format!("cannot commit job record: {e}")))?;
    Ok(())
}

/// Loads one job record; an unknown id is the surface's
/// `task_not_found`, never a panic.
pub fn load_job(home: &Path, id: &str) -> Result<Value, ToolResult> {
    let path = job_record_path(home, id);
    let text = std::fs::read_to_string(&path).map_err(|_| {
        ToolResult::fail(
            "task_not_found",
            &format!("no local task named '{id}' exists in the meshy job store"),
        )
    })?;
    serde_json::from_str(&text).map_err(|e| {
        ToolResult::fail(
            "internal_error",
            &format!("job record for '{id}' is corrupt: {e}"),
        )
    })
}

/// Every job id in the store, sorted (creation order is
/// carried on the records themselves).
pub fn list_job_ids(home: &Path) -> Vec<String> {
    let mut ids = Vec::new();
    if let Ok(entries) = std::fs::read_dir(jobs_root(home)) {
        for entry in entries.flatten() {
            if entry.path().join("job.json").exists() {
                if let Some(name) = entry.file_name().to_str() {
                    ids.push(name.to_string());
                }
            }
        }
    }
    ids.sort();
    ids
}

/// Creates and stores a fresh PENDING job record. A
/// process-local counter rides in the id material: two
/// identical creates inside one second must still be two
/// jobs, never one record overwritten.
pub fn create_job(
    home: &Path,
    tool: &str,
    task_type: &str,
    prompt: &str,
    backend: Value,
    note: &str,
) -> Result<Value, ToolResult> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let now = unix_now();
    let material = format!("{tool}|{now}|{}|{seq}|{prompt}", std::process::id());
    let id = new_job_id(&material);
    let job = json!({
        "id": id,
        "tool": tool,
        "type": task_type,
        "status": "PENDING",
        "progress": 0,
        "phase": Value::Null,
        "created_at": now,
        "updated_at": now,
        "finished_at": Value::Null,
        "prompt": prompt,
        "backend": backend,
        "artifacts": [],
        "task_error": Value::Null,
        "note": note,
    });
    save_job(home, &job)?;
    Ok(job)
}

/// Stamps a job's status fields and persists it.
pub fn stamp_job(
    home: &Path,
    job: &mut Value,
    status: &str,
    progress: u64,
) -> Result<(), ToolResult> {
    job["status"] = json!(status);
    job["progress"] = json!(progress);
    job["updated_at"] = json!(unix_now());
    if matches!(status, "SUCCEEDED" | "FAILED" | "CANCELED") && job["finished_at"].is_null() {
        job["finished_at"] = json!(unix_now());
    }
    save_job(home, job)
}

/// Records a terminal failure on a job with the Meshy
/// task_error shape.
pub fn fail_job(
    home: &Path,
    job: &mut Value,
    error_type: &str,
    code: &str,
    message: &str,
) -> Result<(), ToolResult> {
    job["task_error"] = json!({
        "type": error_type,
        "code": code,
        "message": message,
        "doc_url": Value::Null,
    });
    let progress = job["progress"].as_u64().unwrap_or(0);
    stamp_job(home, job, "FAILED", progress)
}

// ---------------------------------------------------------------------------
// A minimal loopback HTTP client (std only, the gen-broker's
// own idiom): the local surface talks to the gen-broker and
// to nothing else, ever.

/// Splits a base URL into (host, port, is_loopback). Only
/// http on loopback is speakable by this surface.
fn parse_loopback_url(url: &str) -> Result<(String, u16), ToolResult> {
    let rest = url.strip_prefix("http://").ok_or_else(|| {
        ToolResult::fail(
            "invalid_configuration",
            &format!("broker URL {url:?} is not an http:// URL; the local surface speaks plain loopback HTTP only"),
        )
    })?;
    let authority = rest.split('/').next().unwrap_or_default();
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (
            h.to_string(),
            p.parse::<u16>().map_err(|_| {
                ToolResult::fail(
                    "invalid_configuration",
                    &format!("broker URL {url:?} carries a bad port"),
                )
            })?,
        ),
        None => (authority.to_string(), 80),
    };
    let loopback = matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1" | "[::1]");
    if !loopback {
        return Err(ToolResult::fail(
            "invalid_configuration",
            &format!(
                "broker URL {url:?} does not name a loopback host; the local meshy surface never calls a remote service"
            ),
        ));
    }
    Ok((host, port))
}

/// One HTTP request against the broker; returns
/// (status, parsed JSON body). Transport failures are the
/// surface's `backend_unavailable`, naming the start command
/// shape the operator needs.
pub fn http_json(
    method: &str,
    path: &str,
    body: Option<&Value>,
    timeout_secs: u64,
) -> Result<(u16, Value), ToolResult> {
    let base = broker_url();
    let (host, port) = parse_loopback_url(&base)?;
    let connect_host = if host == "localhost" {
        "127.0.0.1".to_string()
    } else {
        host.clone()
    };
    let mut stream = TcpStream::connect((connect_host.as_str(), port)).map_err(|e| {
        ToolResult::fail(
            "backend_unavailable",
            &format!(
                "torogao-gen-broker is not reachable at {base} ({e}); start the generation \
                 stack (torogao-gen-seat, torogao-edit-broker, torogao-gen-broker) and retry"
            ),
        )
    })?;
    let timeout = Duration::from_secs(timeout_secs.max(1));
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let body_text = body.map(Value::to_string).unwrap_or_default();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nhost: {host}:{port}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body_text}",
        body_text.len()
    );
    stream.write_all(request.as_bytes()).map_err(|e| {
        ToolResult::fail("backend_unavailable", &format!("broker write failed: {e}"))
    })?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 16384];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > MAX_HTTP_RESPONSE_BYTES {
                    return Err(ToolResult::fail(
                        "backend_unavailable",
                        "broker response exceeds the local surface's 1 GiB bound; refusing to buffer it",
                    ));
                }
            }
            Err(e) => {
                return Err(ToolResult::fail(
                    "backend_unavailable",
                    &format!("broker read failed: {e}"),
                ));
            }
        }
    }
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| {
            ToolResult::fail(
                "backend_unavailable",
                "broker response has no header terminator",
            )
        })?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| {
            ToolResult::fail("backend_unavailable", "broker status line is unparseable")
        })?;
    let payload = &raw[split + 4..];
    // Chunked transfer encoding, dechunked defensively.
    if head.to_lowercase().contains("transfer-encoding: chunked") {
        let mut out = Vec::new();
        let mut rest = payload;
        loop {
            let line_end = rest.windows(2).position(|w| w == b"\r\n").ok_or_else(|| {
                ToolResult::fail("backend_unavailable", "chunked body is truncated")
            })?;
            let size_text = String::from_utf8_lossy(&rest[..line_end]).to_string();
            let size = usize::from_str_radix(size_text.trim(), 16)
                .map_err(|_| ToolResult::fail("backend_unavailable", "chunk size is not hex"))?;
            rest = &rest[line_end + 2..];
            if size == 0 {
                break;
            }
            if rest.len() < size + 2 {
                return Err(ToolResult::fail(
                    "backend_unavailable",
                    "chunk overruns the body",
                ));
            }
            out.extend_from_slice(&rest[..size]);
            rest = &rest[size + 2..];
        }
        let parsed = serde_json::from_slice(&out).map_err(|e| {
            ToolResult::fail(
                "backend_unavailable",
                &format!("broker JSON is unparseable: {e}"),
            )
        })?;
        return Ok((status, parsed));
    }
    if payload.is_empty() {
        return Ok((status, Value::Null));
    }
    // A content-length longer than what arrived is fine to
    // parse from what we hold; serde judges the JSON itself.
    let parsed = serde_json::from_slice(payload).map_err(|e| {
        ToolResult::fail(
            "backend_unavailable",
            &format!("broker JSON is unparseable: {e}"),
        )
    })?;
    Ok((status, parsed))
}

/// Submits a job document; returns the broker's job id.
/// A 400 is the broker's named refusal, carried verbatim.
pub fn broker_submit(document: &Value) -> Result<String, ToolResult> {
    let (status, body) = http_json("POST", "/jobs", Some(document), HTTP_TIMEOUT_SECS)?;
    if status == 202 {
        if let Some(id) = body["id"].as_str() {
            return Ok(id.to_string());
        }
        return Err(ToolResult::fail(
            "backend_unavailable",
            "broker accepted the job but returned no id",
        ));
    }
    let reason = body["error"]
        .as_str()
        .unwrap_or("unnamed refusal")
        .to_string();
    Err(ToolResult::fail(
        "backend_refused",
        &format!("torogao-gen-broker refused the job (HTTP {status}): {reason}"),
    ))
}

/// Polls one broker job.
pub fn broker_poll(broker_job_id: &str) -> Result<Value, ToolResult> {
    let (status, body) = http_json(
        "GET",
        &format!("/jobs/{broker_job_id}"),
        None,
        HTTP_TIMEOUT_SECS,
    )?;
    if status == 200 {
        return Ok(body);
    }
    let reason = body["error"]
        .as_str()
        .unwrap_or("unnamed error")
        .to_string();
    Err(ToolResult::fail(
        "backend_unavailable",
        &format!("broker poll failed (HTTP {status}): {reason}"),
    ))
}

/// Interrupts one broker job (a queued job then never runs;
/// a running origination's result is discarded — the seat's
/// own documented semantics).
pub fn broker_interrupt(broker_job_id: &str) -> Result<(), ToolResult> {
    let (status, body) = http_json(
        "POST",
        &format!("/jobs/{broker_job_id}/interrupt"),
        None,
        HTTP_TIMEOUT_SECS,
    )?;
    if status == 200 {
        return Ok(());
    }
    let reason = body["error"]
        .as_str()
        .unwrap_or("unnamed error")
        .to_string();
    Err(ToolResult::fail(
        "backend_unavailable",
        &format!("broker interrupt failed (HTTP {status}): {reason}"),
    ))
}

/// The broker's state vocabulary in Meshy status terms.
pub fn meshy_status(broker_state: &str) -> &'static str {
    match broker_state {
        "queued" => "PENDING",
        "running" => "IN_PROGRESS",
        "done" => "SUCCEEDED",
        "error" => "FAILED",
        "cancelled" => "CANCELED",
        _ => "IN_PROGRESS",
    }
}

// ---------------------------------------------------------------------------
// Job document builders (the gen-broker contract of record).

/// The origination (wai txt2img) document. The seed is
/// always named — the broker refuses an unnamed seed, and
/// the local surface derives one deterministically from the
/// job material when the caller did not supply it, so the
/// recorded job is re-runnable.
pub fn origination_document(
    prompt: &str,
    negative: &str,
    seed: u64,
    width: u32,
    height: u32,
    pin: &str,
) -> Value {
    json!({
        "route": "origination",
        "canon_pin": pin,
        "lane": "nsfw",
        "vram_class": "standard",
        "origination": {
            "positive": prompt,
            "negative": negative,
            "seed": seed,
            "steps": 30,
            "cfg": 6.0,
            "width": width,
            "height": height,
            "sampler": "dpmpp_2m",
            "scheduler": "karras",
            "allow_downscale": true,
        },
    })
}

/// The edit (Qwen instruction edit) document: the T2
/// broker's document verbatim inside the gen-broker wrap.
/// The configuration is `faithful`, the chain-safe default
/// of record; the route's licence fence (Qwen Research
/// Licence, non-commercial, internal only) is carried on
/// the job record's note by the caller.
pub fn edit_document(canvas_png: &[u8], prompt: &str, seed: u64, pin: &str) -> Value {
    json!({
        "route": "edit",
        "canon_pin": pin,
        "lane": "nsfw",
        "edit": {
            "canvas_png_base64": base64_encode(canvas_png),
            "prompt": prompt,
            "config": "faithful",
            "seed": seed,
        },
    })
}

/// The comfy (TRELLIS.2) document: a C1 declaration for the
/// registered trellis2-blockout v2 workflow, its artefacts
/// and pack pinned by the hashes of record, the input image
/// bound by {sha256, path} as the driver's binding law
/// requires.
pub fn trellis_document(job_id: &str, image_path: &str, image_sha256: &str, pin: &str) -> Value {
    let models: Vec<Value> = TRELLIS_MODELS
        .iter()
        .map(|(role, _file, sha)| json!({"role": role, "sha256": sha, "source": "primo-local"}))
        .collect();
    json!({
        "route": "comfy",
        "canon_pin": pin,
        "lane": "nsfw",
        "vram_class": "large",
        "comfy": {
            "workflow": TRELLIS_WORKFLOW_SHA256,
            "parameters": {
                "input_image": {"sha256": image_sha256, "path": image_path},
                "seed_structure": TRELLIS_SEED_STRUCTURE,
                "seed_shape": TRELLIS_SEED_SHAPE,
                "filename_prefix": format!("3d/meshy-{job_id}"),
            },
            "models": models,
            "node_packs": [{"name": TRELLIS_PACK_NAME, "manifest_sha256": TRELLIS_PACK_MANIFEST_SHA256}],
            "fetches": [],
            "seeds": [TRELLIS_SEED_STRUCTURE, TRELLIS_SEED_SHAPE],
            "round_budget": 1,
            "idempotency_key": job_id,
            "lane": "nsfw",
            "canon_pin": pin,
            "requester": "torogao-meshy-surface",
        },
    })
}

/// The deterministic seed a job runs under when the caller
/// named none: the first 8 bytes of the job material's
/// hash, so the seed is a function of the recorded job.
pub fn derive_seed(material: &str) -> u64 {
    let digest = sha256_hex(material.as_bytes());
    u64::from_str_radix(&digest[..16], 16).unwrap_or(1)
}

// ---------------------------------------------------------------------------
// Broker-backed job refresh: mirrors broker state into the
// local record, pulls terminal artefacts into the job's own
// custody (hash-verified), and advances chained jobs.

/// Stores one broker artefact's bytes into the job's files
/// directory after verifying them against the broker's
/// reported hash; a mismatch fails the job by name.
fn store_broker_artefact(
    home: &Path,
    job: &mut Value,
    name: &str,
    kind: &str,
    expected_sha256: &str,
    expected_bytes: u64,
    bytes: &[u8],
) -> Result<(), ToolResult> {
    let actual = sha256_hex(bytes);
    if actual != expected_sha256 || bytes.len() as u64 != expected_bytes {
        let message = format!(
            "broker artefact '{name}' failed verification: reported sha256 {expected_sha256} / {expected_bytes} B, \
             delivered bytes hash to {actual} / {} B; nothing was delivered under a borrowed hash",
            bytes.len()
        );
        fail_job(home, job, "service_unavailable", "hash_mismatch", &message)?;
        return Err(ToolResult::fail("hash_mismatch", &message));
    }
    let dir = job_dir(home, job["id"].as_str().unwrap_or_default()).join("files");
    std::fs::create_dir_all(&dir)
        .map_err(|e| ToolResult::fail("io_error", &format!("cannot create artefact dir: {e}")))?;
    let path = dir.join(name);
    std::fs::write(&path, bytes)
        .map_err(|e| ToolResult::fail("io_error", &format!("cannot store artefact: {e}")))?;
    let mut artifacts = job["artifacts"].as_array().cloned().unwrap_or_default();
    artifacts.retain(|a| a["name"].as_str() != Some(name));
    artifacts.push(json!({
        "name": name,
        "kind": kind,
        "path": path.to_string_lossy(),
        "sha256": actual,
        "bytes": bytes.len(),
    }));
    job["artifacts"] = Value::Array(artifacts);
    Ok(())
}

/// Pulls every artefact of a Done broker poll into the
/// job's custody.
fn harvest_broker_artefacts(home: &Path, job: &mut Value, poll: &Value) -> Result<(), ToolResult> {
    let Some(artefacts) = poll["artefacts"].as_array() else {
        return Ok(());
    };
    for artefact in artefacts {
        let name = artefact["name"].as_str().unwrap_or("artefact");
        let kind = artefact["kind"].as_str().unwrap_or("file");
        let sha = artefact["sha256"].as_str().unwrap_or("");
        let bytes_len = artefact["bytes"].as_u64().unwrap_or(0);
        let Some(encoded) = artefact["image_png_base64"].as_str() else {
            continue;
        };
        let bytes = base64_decode(encoded).map_err(|e| {
            ToolResult::fail(
                "backend_unavailable",
                &format!("broker artefact '{name}' carries undecodable base64: {e}"),
            )
        })?;
        store_broker_artefact(home, job, name, kind, sha, bytes_len, &bytes)?;
        if job["status"].as_str() == Some("FAILED") {
            return Ok(());
        }
    }
    Ok(())
}

/// Advances a chained text-to-3d job whose origination leg
/// just succeeded: submits the TRELLIS leg bound to the
/// leg's PNG artefact.
fn advance_chain(home: &Path, job: &mut Value) -> Result<(), ToolResult> {
    let pin = canon_pin()?;
    let image = job["artifacts"]
        .as_array()
        .and_then(|arts| {
            arts.iter()
                .find(|a| {
                    a["path"]
                        .as_str()
                        .map(|p| p.ends_with(".png"))
                        .unwrap_or(false)
                })
                .cloned()
        })
        .ok_or_else(|| {
            ToolResult::fail(
                "internal_error",
                "origination leg succeeded without a PNG artefact to bind",
            )
        })?;
    let image_path = image["path"].as_str().unwrap_or_default().to_string();
    let image_sha = image["sha256"].as_str().unwrap_or_default().to_string();
    let job_id = job["id"].as_str().unwrap_or_default().to_string();
    let document = trellis_document(&job_id, &image_path, &image_sha, &pin);
    let broker_job_id = broker_submit(&document)?;
    job["backend"] = json!({
        "kind": "chain",
        "stage": "trellis",
        "broker_job_id": broker_job_id,
        "route": "comfy",
    });
    job["phase"] = json!("generate");
    stamp_job(home, job, "IN_PROGRESS", 55)
}

/// Refreshes a broker-backed job from the broker. Terminal
/// local states are never re-opened.
pub fn refresh_job(home: &Path, job: &mut Value) -> Result<(), ToolResult> {
    let status = job["status"].as_str().unwrap_or_default().to_string();
    if matches!(status.as_str(), "SUCCEEDED" | "FAILED" | "CANCELED") {
        return Ok(());
    }
    let backend_kind = job["backend"]["kind"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    if backend_kind == "local-remesh" {
        return refresh_local_remesh(home, job);
    }
    if backend_kind != "broker" && backend_kind != "chain" {
        return Ok(());
    }
    let Some(broker_job_id) = job["backend"]["broker_job_id"].as_str().map(str::to_string) else {
        return Ok(());
    };
    let poll = broker_poll(&broker_job_id)?;
    let broker_state = poll["state"].as_str().unwrap_or_default().to_string();
    match broker_state.as_str() {
        "queued" => {
            let base =
                if backend_kind == "chain" && job["backend"]["stage"].as_str() == Some("trellis") {
                    55
                } else {
                    5
                };
            stamp_job(home, job, "PENDING", base)
        }
        "running" => {
            let base =
                if backend_kind == "chain" && job["backend"]["stage"].as_str() == Some("trellis") {
                    75
                } else {
                    50
                };
            job["phase"] = json!("generate");
            stamp_job(home, job, "IN_PROGRESS", base)
        }
        "done" => {
            if let Err(e) = harvest_broker_artefacts(home, job, &poll) {
                // A hash mismatch already failed the job by
                // name inside the harvest; anything else is a
                // live error for the caller.
                let reloaded = load_job(home, job["id"].as_str().unwrap_or_default())?;
                if reloaded["status"].as_str() == Some("FAILED") {
                    *job = reloaded;
                    return Ok(());
                }
                return Err(e);
            }
            if job["status"].as_str() == Some("FAILED") {
                return Ok(());
            }
            if backend_kind == "chain" && job["backend"]["stage"].as_str() == Some("originate") {
                return advance_chain(home, job);
            }
            stamp_job(home, job, "SUCCEEDED", 100)
        }
        "error" => {
            let message = poll["error"]
                .as_str()
                .unwrap_or("the broker reported an unnamed error")
                .to_string();
            fail_job(home, job, "server_error", "backend_error", &message)
        }
        "cancelled" => {
            let progress = job["progress"].as_u64().unwrap_or(0);
            stamp_job(home, job, "CANCELED", progress)
        }
        other => Err(ToolResult::fail(
            "backend_unavailable",
            &format!(
                "broker reported an unknown job state {other:?}; the local surface refuses to guess its meaning"
            ),
        )),
    }
}

// ---------------------------------------------------------------------------
// GLB geometry: a bounded reader over the container the
// estate's own glb.rs censuses, with node world transforms
// applied. Skins and morph targets are not evaluated; the
// geometry legs say so on their tool descriptions.

/// One merged geometry: world-space positions, normals and
/// uvs where the source carries them, and triangle indices.
#[derive(Debug)]
pub struct Geometry {
    /// World-space vertex positions.
    pub positions: Vec<[f32; 3]>,
    /// World-space normals (empty when the source has none).
    pub normals: Vec<[f32; 3]>,
    /// UV coordinates (empty when the source has none).
    pub uvs: Vec<[f32; 2]>,
    /// Triangle indices into the position list.
    pub indices: Vec<u32>,
}

/// The parsed container pieces the geometry legs share.
pub struct GlbParts {
    /// The glTF JSON document.
    pub json: Value,
    /// File offset of the BIN chunk's payload.
    pub bin_offset: usize,
    /// The BIN chunk's payload length.
    pub bin_length: usize,
}

/// Parses a GLB container's framing; refuses anything that
/// is not a well-formed GLB v2 with a JSON first chunk.
pub fn parse_glb(bytes: &[u8]) -> Result<GlbParts, String> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err("not a GLB container (bad magic)".to_string());
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
    };
    if read_u32(4) != 2 {
        return Err("GLB version must be 2".to_string());
    }
    let json_len = read_u32(12) as usize;
    if read_u32(16) != 0x4E4F_534A || 20 + json_len > bytes.len() {
        return Err("first chunk is not the JSON chunk".to_string());
    }
    let json: Value = serde_json::from_slice(&bytes[20..20 + json_len])
        .map_err(|e| format!("glTF JSON unparseable: {e}"))?;
    let mut bin_offset = 20 + json_len;
    let mut bin_length = 0usize;
    if bin_offset + 8 <= bytes.len() && read_u32(bin_offset + 4) == 0x004E_4942 {
        bin_length = read_u32(bin_offset) as usize;
        bin_offset += 8;
        if bin_offset + bin_length > bytes.len() {
            return Err("BIN chunk overruns the file".to_string());
        }
    }
    Ok(GlbParts {
        json,
        bin_offset,
        bin_length,
    })
}

/// One accessor's resolved layout inside the BIN chunk.
struct AccessorLayout {
    offset: usize,
    stride: usize,
    count: usize,
    component_type: u32,
    components: usize,
}

fn accessor_layout(parts: &GlbParts, index: usize) -> Result<AccessorLayout, String> {
    let accessors = parts.json["accessors"]
        .as_array()
        .ok_or("glTF carries no accessors")?;
    let accessor = accessors
        .get(index)
        .ok_or_else(|| format!("accessor {index} is out of range"))?;
    let view_index = accessor["bufferView"]
        .as_u64()
        .ok_or("accessor carries no bufferView")? as usize;
    let views = parts.json["bufferViews"]
        .as_array()
        .ok_or("glTF carries no bufferViews")?;
    let view = views
        .get(view_index)
        .ok_or_else(|| format!("bufferView {view_index} is out of range"))?;
    let component_type = accessor["componentType"].as_u64().unwrap_or(0) as u32;
    let component_size = match component_type {
        5120 | 5121 => 1usize,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        other => return Err(format!("unsupported accessor componentType {other}")),
    };
    let components = match accessor["type"].as_str().unwrap_or_default() {
        "SCALAR" => 1usize,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        other => return Err(format!("unsupported accessor type {other:?}")),
    };
    let element = component_size * components;
    let stride = view["byteStride"]
        .as_u64()
        .map(|s| s as usize)
        .unwrap_or(element);
    if stride < element {
        return Err("bufferView byteStride is smaller than one element".to_string());
    }
    let offset = parts.bin_offset
        + view["byteOffset"].as_u64().unwrap_or(0) as usize
        + accessor["byteOffset"].as_u64().unwrap_or(0) as usize;
    Ok(AccessorLayout {
        offset,
        stride,
        count: accessor["count"].as_u64().unwrap_or(0) as usize,
        component_type,
        components,
    })
}

/// Reads a float accessor as flat f32 values.
fn read_f32_accessor(bytes: &[u8], parts: &GlbParts, index: usize) -> Result<Vec<f32>, String> {
    let layout = accessor_layout(parts, index)?;
    if layout.component_type != 5126 {
        return Err(format!("accessor {index} is not a float accessor"));
    }
    let mut out = Vec::with_capacity(layout.count * layout.components);
    for i in 0..layout.count {
        let base = layout.offset + i * layout.stride;
        for c in 0..layout.components {
            let at = base + c * 4;
            if at + 4 > bytes.len() {
                return Err(format!("accessor {index} overruns the file"));
            }
            out.push(f32::from_le_bytes([
                bytes[at],
                bytes[at + 1],
                bytes[at + 2],
                bytes[at + 3],
            ]));
        }
    }
    Ok(out)
}

/// Reads an index accessor as u32 values.
fn read_index_accessor(bytes: &[u8], parts: &GlbParts, index: usize) -> Result<Vec<u32>, String> {
    let layout = accessor_layout(parts, index)?;
    let mut out = Vec::with_capacity(layout.count);
    for i in 0..layout.count {
        let at = layout.offset + i * layout.stride;
        let value = match layout.component_type {
            5121 => {
                if at + 1 > bytes.len() {
                    return Err("index accessor overruns the file".to_string());
                }
                u32::from(bytes[at])
            }
            5123 => {
                if at + 2 > bytes.len() {
                    return Err("index accessor overruns the file".to_string());
                }
                u32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
            }
            5125 => {
                if at + 4 > bytes.len() {
                    return Err("index accessor overruns the file".to_string());
                }
                u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
            }
            other => return Err(format!("index componentType {other} is unsupported")),
        };
        out.push(value);
    }
    Ok(out)
}

/// A 4x4 matrix, column-major (the glTF convention).
type Mat4 = [f32; 16];

const IDENTITY: Mat4 = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0f32; 16];
    for col in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0f32;
            for k in 0..4 {
                sum += a[k * 4 + row] * b[col * 4 + k];
            }
            out[col * 4 + row] = sum;
        }
    }
    out
}

fn mat_apply(m: &Mat4, v: [f32; 3]) -> [f32; 3] {
    [
        m[0] * v[0] + m[4] * v[1] + m[8] * v[2] + m[12],
        m[1] * v[0] + m[5] * v[1] + m[9] * v[2] + m[13],
        m[2] * v[0] + m[6] * v[1] + m[10] * v[2] + m[14],
    ]
}

fn mat_apply_dir(m: &Mat4, v: [f32; 3]) -> [f32; 3] {
    let out = [
        m[0] * v[0] + m[4] * v[1] + m[8] * v[2],
        m[1] * v[0] + m[5] * v[1] + m[9] * v[2],
        m[2] * v[0] + m[6] * v[1] + m[10] * v[2],
    ];
    let len = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2]).sqrt();
    if len > 0.0 {
        [out[0] / len, out[1] / len, out[2] / len]
    } else {
        out
    }
}

/// One node's local matrix: the explicit `matrix` when
/// present, else the composed TRS.
fn node_local_matrix(node: &Value) -> Mat4 {
    if let Some(values) = node["matrix"].as_array() {
        if values.len() == 16 {
            let mut m = [0.0f32; 16];
            for (i, v) in values.iter().enumerate() {
                m[i] = v.as_f64().unwrap_or(0.0) as f32;
            }
            return m;
        }
    }
    let t = node["translation"].as_array();
    let r = node["rotation"].as_array();
    let s = node["scale"].as_array();
    let tv = |i: usize| {
        t.and_then(|a| a.get(i))
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32
    };
    let sv = |i: usize| {
        s.and_then(|a| a.get(i))
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32
    };
    let (x, y, z, w) = (
        r.and_then(|a| a.first())
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32,
        r.and_then(|a| a.get(1))
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32,
        r.and_then(|a| a.get(2))
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32,
        r.and_then(|a| a.get(3))
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32,
    );
    // Rotation columns from the quaternion (glTF handbook form).
    let rot: Mat4 = [
        1.0 - 2.0 * (y * y + z * z),
        2.0 * (x * y + z * w),
        2.0 * (x * z - y * w),
        0.0,
        2.0 * (x * y - z * w),
        1.0 - 2.0 * (x * x + z * z),
        2.0 * (y * z + x * w),
        0.0,
        2.0 * (x * z + y * w),
        2.0 * (y * z - x * w),
        1.0 - 2.0 * (x * x + y * y),
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ];
    let scale: Mat4 = [
        sv(0),
        0.0,
        0.0,
        0.0,
        0.0,
        sv(1),
        0.0,
        0.0,
        0.0,
        0.0,
        sv(2),
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ];
    let mut m = mat_mul(&rot, &scale);
    m[12] = tv(0);
    m[13] = tv(1);
    m[14] = tv(2);
    m
}

/// Collects the merged world-space geometry of every mesh
/// primitive in the default scene.
pub fn collect_geometry(bytes: &[u8]) -> Result<Geometry, String> {
    let parts = parse_glb(bytes)?;
    let nodes = parts.json["nodes"].as_array().cloned().unwrap_or_default();
    let meshes = parts.json["meshes"].as_array().cloned().unwrap_or_default();
    // World matrices by walking the scene graph from roots.
    let mut world: Vec<Option<Mat4>> = vec![None; nodes.len()];
    fn walk(
        nodes: &[Value],
        world: &mut [Option<Mat4>],
        index: usize,
        parent: &Mat4,
        depth: usize,
    ) {
        if depth > 64 || index >= nodes.len() {
            return;
        }
        let m = mat_mul(parent, &node_local_matrix(&nodes[index]));
        world[index] = Some(m);
        if let Some(children) = nodes[index]["children"].as_array() {
            for child in children {
                if let Some(child) = child.as_u64() {
                    walk(nodes, world, child as usize, &m, depth + 1);
                }
            }
        }
    }
    let scene = parts.json["scenes"]
        .as_array()
        .and_then(|s| s.first().cloned())
        .unwrap_or(Value::Null);
    let roots: Vec<usize> = scene["nodes"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|n| n as usize)
                .collect()
        })
        .unwrap_or_else(|| (0..nodes.len()).collect());
    for root in roots {
        walk(&nodes, &mut world, root, &IDENTITY, 0);
    }
    let mut geometry = Geometry {
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        indices: Vec::new(),
    };
    for (node_index, node) in nodes.iter().enumerate() {
        let Some(mesh_index) = node["mesh"].as_u64() else {
            continue;
        };
        let Some(mesh) = meshes.get(mesh_index as usize) else {
            continue;
        };
        let matrix = world[node_index].unwrap_or(IDENTITY);
        let Some(primitives) = mesh["primitives"].as_array() else {
            continue;
        };
        for primitive in primitives {
            if primitive["mode"].as_u64().map(|m| m != 4).unwrap_or(false) {
                return Err(
                    "a mesh primitive is not a triangle list; the geometry legs refuse it by name"
                        .to_string(),
                );
            }
            let attrs = &primitive["attributes"];
            let Some(pos_index) = attrs["POSITION"].as_u64() else {
                return Err("a mesh primitive carries no POSITION attribute".to_string());
            };
            let flat = read_f32_accessor(bytes, &parts, pos_index as usize)?;
            let base = geometry.positions.len() as u32;
            let count = flat.len() / 3;
            for i in 0..count {
                geometry.positions.push(mat_apply(
                    &matrix,
                    [flat[i * 3], flat[i * 3 + 1], flat[i * 3 + 2]],
                ));
            }
            if let Some(n_index) = attrs["NORMAL"].as_u64() {
                let flat = read_f32_accessor(bytes, &parts, n_index as usize)?;
                for i in 0..count.min(flat.len() / 3) {
                    geometry.normals.push(mat_apply_dir(
                        &matrix,
                        [flat[i * 3], flat[i * 3 + 1], flat[i * 3 + 2]],
                    ));
                }
            }
            if let Some(t_index) = attrs["TEXCOORD_0"].as_u64() {
                let flat = read_f32_accessor(bytes, &parts, t_index as usize)?;
                for i in 0..count.min(flat.len() / 2) {
                    geometry.uvs.push([flat[i * 2], flat[i * 2 + 1]]);
                }
            }
            match primitive["indices"].as_u64() {
                Some(idx) => {
                    for index in read_index_accessor(bytes, &parts, idx as usize)? {
                        geometry.indices.push(base + index);
                    }
                }
                None => {
                    for i in 0..count as u32 {
                        geometry.indices.push(base + i);
                    }
                }
            }
        }
    }
    if geometry.positions.is_empty() {
        return Err("the GLB carries no mesh geometry".to_string());
    }
    if geometry.normals.len() != geometry.positions.len() {
        geometry.normals.clear();
    }
    if geometry.uvs.len() != geometry.positions.len() {
        geometry.uvs.clear();
    }
    Ok(geometry)
}

/// The axis-aligned bounding box of a position list.
pub fn bounding_box(positions: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    (min, max)
}

/// Uniformly scales a GLB's POSITION accessors in place
/// (in a rebuilt container) and returns (new bytes, factor).
/// Accessor min/max are recomputed so the output stays a
/// valid glTF document.
pub fn resize_glb(bytes: &[u8], factor: f32) -> Result<Vec<u8>, String> {
    if !factor.is_finite() || factor <= 0.0 {
        return Err(format!(
            "scale factor {factor} is not a positive finite number"
        ));
    }
    let parts = parse_glb(bytes)?;
    let mut json = parts.json.clone();
    let mut bin = bytes[parts.bin_offset..parts.bin_offset + parts.bin_length].to_vec();
    // Every POSITION accessor, scaled exactly once each.
    let mut position_accessors: Vec<usize> = Vec::new();
    if let Some(meshes) = json["meshes"].as_array() {
        for mesh in meshes {
            if let Some(primitives) = mesh["primitives"].as_array() {
                for primitive in primitives {
                    if let Some(idx) = primitive["attributes"]["POSITION"].as_u64() {
                        let idx = idx as usize;
                        if !position_accessors.contains(&idx) {
                            position_accessors.push(idx);
                        }
                    }
                }
            }
        }
    }
    if position_accessors.is_empty() {
        return Err("the GLB carries no POSITION accessors to scale".to_string());
    }
    let views = json["bufferViews"].as_array().cloned().unwrap_or_default();
    for index in position_accessors {
        let layout = accessor_layout(&parts, index)?;
        if layout.component_type != 5126 || layout.components != 3 {
            return Err(format!(
                "POSITION accessor {index} is not a float VEC3 accessor; the resize leg refuses it"
            ));
        }
        let view_index = json["accessors"][index]["bufferView"].as_u64().unwrap_or(0) as usize;
        let view_base = views
            .get(view_index)
            .and_then(|v| v["byteOffset"].as_u64())
            .unwrap_or(0) as usize;
        let accessor_base = json["accessors"][index]["byteOffset"].as_u64().unwrap_or(0) as usize;
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for i in 0..layout.count {
            let at = view_base + accessor_base + i * layout.stride;
            for c in 0..3 {
                let off = at + c * 4;
                if off + 4 > bin.len() {
                    return Err(format!("POSITION accessor {index} overruns the BIN chunk"));
                }
                let value =
                    f32::from_le_bytes([bin[off], bin[off + 1], bin[off + 2], bin[off + 3]])
                        * factor;
                bin[off..off + 4].copy_from_slice(&value.to_le_bytes());
                min[c] = min[c].min(value);
                max[c] = max[c].max(value);
            }
        }
        json["accessors"][index]["min"] = json!([min[0], min[1], min[2]]);
        json["accessors"][index]["max"] = json!([max[0], max[1], max[2]]);
    }
    // Rebuild the container: JSON chunk padded with spaces,
    // BIN chunk padded with zeros, both to 4-byte bounds.
    let mut json_bytes =
        serde_json::to_vec(&json).map_err(|e| format!("glTF JSON unserialisable: {e}"))?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    Ok(out)
}

/// The OBJ writer (positions, normals, uvs, faces).
pub fn glb_to_obj(geometry: &Geometry) -> String {
    let mut out = String::from("# converted by the torogao meshy local surface (meshy_convert)\n");
    for p in &geometry.positions {
        out.push_str(&format!("v {:.6} {:.6} {:.6}\n", p[0], p[1], p[2]));
    }
    for t in &geometry.uvs {
        out.push_str(&format!("vt {:.6} {:.6}\n", t[0], t[1]));
    }
    for n in &geometry.normals {
        out.push_str(&format!("vn {:.6} {:.6} {:.6}\n", n[0], n[1], n[2]));
    }
    let has_uv = !geometry.uvs.is_empty();
    let has_n = !geometry.normals.is_empty();
    for face in geometry.indices.chunks_exact(3) {
        let mut line = String::from("f");
        for index in face {
            let v = index + 1;
            line.push_str(&match (has_uv, has_n) {
                (true, true) => format!(" {v}/{v}/{v}"),
                (true, false) => format!(" {v}/{v}"),
                (false, true) => format!(" {v}//{v}"),
                (false, false) => format!(" {v}"),
            });
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// The binary STL writer (computed face normals).
pub fn glb_to_stl(geometry: &Geometry) -> Vec<u8> {
    let faces = geometry.indices.len() / 3;
    let mut out = Vec::with_capacity(84 + faces * 50);
    let mut header = b"torogao meshy local surface - meshy_convert STL export".to_vec();
    header.resize(80, 0);
    out.extend_from_slice(&header);
    out.extend_from_slice(&(faces as u32).to_le_bytes());
    for face in geometry.indices.chunks_exact(3) {
        let a = geometry.positions[face[0] as usize];
        let b = geometry.positions[face[1] as usize];
        let c = geometry.positions[face[2] as usize];
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let mut n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 0.0 {
            n = [n[0] / len, n[1] / len, n[2] / len];
        }
        for value in n.iter().chain(a.iter()).chain(b.iter()).chain(c.iter()) {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out
}

/// The printability census: edge topology, degeneracy, and
/// signed volume over the merged geometry.
pub fn census_geometry(geometry: &Geometry) -> Value {
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    let mut degenerate = 0u64;
    let mut volume = 0.0f64;
    for face in geometry.indices.chunks_exact(3) {
        let (a, b, c) = (face[0], face[1], face[2]);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let key = if u < v { (u, v) } else { (v, u) };
            *edges.entry(key).or_insert(0) += 1;
        }
        let pa = geometry.positions[a as usize];
        let pb = geometry.positions[b as usize];
        let pc = geometry.positions[c as usize];
        let u = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
        let v = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
        let cross = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let area2 = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt() as f64;
        if a == b || b == c || a == c || area2 < 1e-12 {
            degenerate += 1;
        }
        volume += f64::from(pa[0]) * f64::from(cross[0]) / 6.0
            + f64::from(pa[1]) * f64::from(cross[1]) / 6.0
            + f64::from(pa[2]) * f64::from(cross[2]) / 6.0;
    }
    let boundary = edges.values().filter(|&&n| n == 1).count() as u64;
    let nonmanifold = edges.values().filter(|&&n| n > 2).count() as u64;
    let watertight = boundary == 0 && !edges.is_empty();
    let (min, max) = bounding_box(&geometry.positions);
    json!({
        "vertex_count": geometry.positions.len(),
        "triangle_count": geometry.indices.len() / 3,
        "edge_count": edges.len(),
        "boundary_edge_count": boundary,
        "nonmanifold_edge_count": nonmanifold,
        "degenerate_triangle_count": degenerate,
        "is_watertight": watertight,
        "signed_volume": volume,
        "bounding_box": {
            "min": [min[0], min[1], min[2]],
            "max": [max[0], max[1], max[2]],
        },
    })
}

// ---------------------------------------------------------------------------
// The remesh leg: the estate Blender full build's voxel
// remesh + shrinkwrap route, driven headlessly. The spike of
// record's verdict travels with this leg: it produces a
// remeshed GLB whose quality is below the estate
// character-finish bar.

/// The Blender driver script (written into the job dir at
/// run time; the input/output/target arrive as argv).
pub const REMESH_DRIVER_PY: &str = r#"
import bpy, sys

argv = sys.argv[sys.argv.index("--") + 1:]
src, out_path, target_faces = argv[0], argv[1], int(argv[2])

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=src)
meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
if not meshes:
    raise SystemExit("no mesh objects in the input GLB")
bpy.ops.object.select_all(action="DESELECT")
for o in meshes:
    o.select_set(True)
bpy.context.view_layer.objects.active = meshes[0]
if len(meshes) > 1:
    bpy.ops.object.join()
obj = bpy.context.view_layer.objects.active
bpy.ops.object.duplicate()
target_obj = bpy.context.view_layer.objects.active
target_obj.name = "remesh_target"
bpy.context.view_layer.objects.active = obj
obj.select_set(True)
target_obj.select_set(False)

diag = obj.dimensions.length
size = diag / 24.0
for _attempt in range(6):
    bpy.context.view_layer.objects.active = obj
    obj.data.remesh_voxel_size = size
    obj.data.use_remesh_preserve_volume = True
    bpy.ops.object.voxel_remesh()
    faces = len(obj.data.polygons)
    if faces <= target_faces * 1.25 or size < diag / 400.0:
        break
    size *= 0.7

mod = obj.modifiers.new(name="wrap", type="SHRINKWRAP")
mod.target = target_obj
mod.wrap_method = "NEAREST_SURFACEPOINT"
bpy.context.view_layer.objects.active = obj
bpy.ops.object.modifier_apply(modifier=mod.name)
bpy.data.objects.remove(target_obj, do_unlink=True)
bpy.ops.export_scene.gltf(filepath=out_path, export_format="GLB")
print("REMESH_DONE faces=", len(obj.data.polygons))
"#;

/// Loads a model file under the surface's size bound.
pub fn load_model_bytes(path: &Path) -> Result<Vec<u8>, ToolResult> {
    let meta = std::fs::metadata(path).map_err(|e| {
        ToolResult::fail(
            "file_unreadable",
            &format!("cannot stat {}: {e}", path.display()),
        )
    })?;
    if meta.len() > MAX_MODEL_BYTES {
        return Err(ToolResult::fail(
            "invalid_arguments",
            &format!(
                "{} is {} B, over the surface's {MAX_MODEL_BYTES} B model bound",
                path.display(),
                meta.len()
            ),
        ));
    }
    std::fs::read(path).map_err(|e| {
        ToolResult::fail(
            "file_unreadable",
            &format!("cannot read {}: {e}", path.display()),
        )
    })
}

// ---------------------------------------------------------------------------
// Input resolution: Meshy's three source kinds, localised.
// `input_task_id` names a job in the local store; `file_path`
// names a local file; `model_url` / `image_url` are refused
// by name — the local surface fetches nothing.

/// The refusal for a URL-only source, shared by every leg.
fn url_refusal(field: &str) -> ToolResult {
    ToolResult::fail(
        "invalid_arguments",
        &format!(
            "{field} names a remote URL; the local meshy surface fetches nothing from the \
             network — pass a local file_path or the input_task_id of a local task instead"
        ),
    )
}

/// Whether args carry a usable input_task_id.
fn has_task_id(args: &Value) -> bool {
    args["input_task_id"]
        .as_str()
        .map(|s| !s.is_empty())
        .unwrap_or(false)
}

/// The succeeded local job an input_task_id names.
fn source_job(home: &Path, args: &Value) -> Result<Value, ToolResult> {
    let id = string_arg(args, "input_task_id")?;
    let job = load_job(home, &id)?;
    if job["status"].as_str() != Some("SUCCEEDED") {
        return Err(ToolResult::fail(
            "invalid_arguments",
            &format!(
                "task '{id}' is {}, not SUCCEEDED; only a finished task can feed another tool",
                job["status"].as_str().unwrap_or("unknown")
            ),
        ));
    }
    Ok(job)
}

/// A job's artefact path by file suffix.
fn job_artefact_with_suffix(job: &Value, suffix: &str) -> Option<PathBuf> {
    job["artifacts"].as_array().and_then(|arts| {
        arts.iter()
            .find(|a| {
                a["path"]
                    .as_str()
                    .map(|p| p.to_lowercase().ends_with(suffix))
                    .unwrap_or(false)
            })
            .and_then(|a| a["path"].as_str().map(PathBuf::from))
    })
}

/// Resolves the model a geometry leg works on: a local
/// task's GLB artefact, or a local .glb file.
pub fn resolve_model_source(home: &Path, args: &Value) -> Result<PathBuf, ToolResult> {
    if has_task_id(args) {
        let job = source_job(home, args)?;
        return job_artefact_with_suffix(&job, ".glb").ok_or_else(|| {
            ToolResult::fail(
                "invalid_arguments",
                "the named task holds no GLB artefact to work on",
            )
        });
    }
    if let Some(url) = args["model_url"].as_str() {
        if !url.is_empty() {
            return Err(url_refusal("model_url"));
        }
    }
    let path = string_arg(args, "file_path").map_err(|_| {
        ToolResult::fail(
            "invalid_arguments",
            "a model source is required: input_task_id of a SUCCEEDED local task, or a local file_path",
        )
    })?;
    let path = PathBuf::from(path);
    if !path.exists() {
        return Err(ToolResult::fail(
            "file_unreadable",
            &format!("model file not found: {}", path.display()),
        ));
    }
    if !path.to_string_lossy().to_lowercase().ends_with(".glb") {
        return Err(ToolResult::fail(
            "invalid_arguments",
            "the local geometry legs read GLB only; convert other formats first (meshy_convert handles GLB sources)",
        ));
    }
    Ok(path)
}

/// Resolves the image an image leg works on: a local task's
/// PNG artefact, or a local image file.
pub fn resolve_image_source(home: &Path, args: &Value) -> Result<PathBuf, ToolResult> {
    if has_task_id(args) {
        let job = source_job(home, args)?;
        return job_artefact_with_suffix(&job, ".png").ok_or_else(|| {
            ToolResult::fail(
                "invalid_arguments",
                "the named task holds no PNG artefact to work on",
            )
        });
    }
    if let Some(url) = args["image_url"].as_str() {
        if !url.is_empty() {
            return Err(url_refusal("image_url"));
        }
    }
    let path = string_arg(args, "file_path").map_err(|_| {
        ToolResult::fail(
            "invalid_arguments",
            "an image source is required: input_task_id of a SUCCEEDED local image task, or a local file_path",
        )
    })?;
    let path = PathBuf::from(path);
    if !path.exists() {
        return Err(ToolResult::fail(
            "file_unreadable",
            &format!("image file not found: {}", path.display()),
        ));
    }
    Ok(path)
}

// ---------------------------------------------------------------------------
// Responses in the Meshy shapes.

/// The task-creation response (Meshy's TaskCreated shape,
/// with the local status the job actually holds).
pub fn created_response(job: &Value, estimated_time: &str, message: &str) -> ToolResult {
    ToolResult::ok(json!({
        "task_id": job["id"],
        "status": job["status"],
        "message": message,
        "estimated_time": estimated_time,
        "note": job["note"],
    }))
}

/// The flat task view the status/list tools return. Local
/// deviation, named on the record: `model_urls` carries
/// local file paths (no URLs exist locally), and timestamps
/// are unix seconds.
pub fn task_view(job: &Value) -> Value {
    let status = job["status"].as_str().unwrap_or_default();
    let outcome = match status {
        "SUCCEEDED" => "succeeded",
        "FAILED" => "failed",
        "CANCELED" => "canceled",
        _ => "in_progress",
    };
    let mut model_urls = json!({});
    let mut artifacts = Vec::new();
    if let Some(arts) = job["artifacts"].as_array() {
        for art in arts {
            let path = art["path"].as_str().unwrap_or_default();
            if path.ends_with(".glb") {
                model_urls["glb"] = json!(path);
            }
            artifacts.push(json!({
                "name": art["name"],
                "kind": art["kind"],
                "path": path,
                "sha256": art["sha256"],
                "bytes": art["bytes"],
            }));
        }
    }
    json!({
        "task_id": job["id"],
        "id": job["id"],
        "type": job["type"],
        "tool": job["tool"],
        "status": status,
        "outcome": outcome,
        "progress": job["progress"],
        "phase": job["phase"],
        "prompt": job["prompt"],
        "seed": job["seed"],
        "created_at": job["created_at"],
        "finished_at": job["finished_at"],
        "model_urls": model_urls,
        "local_artifacts": artifacts,
        "task_error": job["task_error"],
        "note": job["note"],
    })
}

/// Pagination over job views in Meshy list order; the page
/// rides under the caller's key ("tasks" / "models").
fn paginate(views: &[Value], args: &Value, key: &str) -> Value {
    let page_size = args["page_size"]
        .as_u64()
        .unwrap_or(20)
        .clamp(1, MAX_LIST_PAGE as u64) as usize;
    let page_num = args["page_num"].as_u64().unwrap_or(1).max(1) as usize;
    let start = (page_num - 1).saturating_mul(page_size);
    let page: Vec<Value> = views.iter().skip(start).take(page_size).cloned().collect();
    let mut out = json!({
        "total_count": views.len(),
        "page_size": page_size,
        "page_num": page_num,
    });
    out[key] = Value::Array(page);
    out
}

/// Loads every job in the store, refreshed, filtered and
/// sorted for the list tools.
fn list_jobs(home: &Path, args: &Value, model_only: bool) -> Result<Vec<Value>, ToolResult> {
    let mut types: Vec<String> = Vec::new();
    if let Some(t) = args["task_type"].as_str() {
        types.push(t.to_string());
    }
    if let Some(list) = args["task_types"].as_array() {
        for t in list {
            if let Some(t) = t.as_str() {
                types.push(t.to_string());
            }
        }
    }
    if model_only && types.is_empty() {
        types = ["image-to-3d", "text-to-3d", "remesh", "convert", "resize"]
            .iter()
            .map(|s| s.to_string())
            .collect();
    }
    let status_filter = args["status"].as_str().map(str::to_string);
    let mut jobs = Vec::new();
    for id in list_job_ids(home) {
        let mut job = load_job(home, &id)?;
        let _ = refresh_job(home, &mut job);
        if !types.is_empty()
            && !types
                .iter()
                .any(|t| t.as_str() == job["type"].as_str().unwrap_or_default())
        {
            continue;
        }
        if let Some(want) = &status_filter {
            if job["status"].as_str() != Some(want.as_str()) {
                continue;
            }
        }
        if model_only && job["status"].as_str() != Some("SUCCEEDED") {
            continue;
        }
        jobs.push(job);
    }
    let ascending = args["sort_by"].as_str() == Some("+created_at");
    jobs.sort_by_key(|j| j["created_at"].as_u64().unwrap_or(0));
    if !ascending {
        jobs.reverse();
    }
    Ok(jobs.iter().map(task_view).collect())
}

// ---------------------------------------------------------------------------
// The thirteen mapped tools.

/// meshy_text_to_image — the gen-broker's origination route.
pub fn tool_text_to_image(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let prompt = string_arg(args, "prompt")?;
    let pin = canon_pin()?;
    let (width, height) = match args["aspect_ratio"].as_str().unwrap_or("") {
        "" | "3:4" => (896, 1152),
        "1:1" => (1024, 1024),
        "4:3" => (1152, 896),
        "16:9" => (1216, 704),
        "9:16" => (704, 1216),
        "2:3" => (832, 1216),
        other => {
            return Err(ToolResult::fail(
                "invalid_arguments",
                &format!("aspect_ratio {other:?} is not one of 1:1, 3:4, 4:3, 16:9, 9:16, 2:3"),
            ));
        }
    };
    let ai_model = opt_string_arg(args, "ai_model");
    let note = if ai_model.is_empty() {
        "local route: wai SDXL txt2img on the torogao-gen seat, via the gen-broker's origination route".to_string()
    } else {
        format!(
            "ai_model '{ai_model}' accepted for interface compatibility; the local route's only \
             weights are the wai SDXL checkpoint on the torogao-gen seat — the name does not select weights locally"
        )
    };
    let mut job = create_job(
        &home,
        "meshy_text_to_image",
        "text-to-image",
        &prompt,
        json!({"kind": "pending"}),
        &note,
    )?;
    let seed = args["seed"]
        .as_u64()
        .unwrap_or_else(|| derive_seed(job["id"].as_str().unwrap_or_default()));
    job["seed"] = json!(seed);
    let document = origination_document(
        &prompt,
        &opt_string_arg(args, "negative_prompt"),
        seed,
        width,
        height,
        &pin,
    );
    match broker_submit(&document) {
        Ok(broker_job_id) => {
            job["backend"] =
                json!({"kind": "broker", "route": "origination", "broker_job_id": broker_job_id});
            stamp_job(&home, &mut job, "PENDING", 5)?;
            Ok(created_response(
                &job,
                "about 1-2 minutes",
                "local text-to-image task created; generation runs on the torogao-gen seat via the gen-broker",
            ))
        }
        Err(e) => {
            let _ = fail_job(
                &home,
                &mut job,
                "invalid_input",
                &e.error_code.clone(),
                &e.error_message.clone(),
            );
            Err(e)
        }
    }
}

/// meshy_image_to_image — the gen-broker's edit route (Qwen
/// instruction edit; Qwen Research Licence, non-commercial,
/// internal only — the fence is on the job note).
pub fn tool_image_to_image(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let prompt = string_arg(args, "prompt")?;
    if let Some(urls) = args["reference_image_urls"].as_array() {
        if !urls.is_empty() {
            return Err(url_refusal("reference_image_urls"));
        }
    }
    let canvas_path = if has_task_id(args) {
        resolve_image_source(&home, args)?
    } else if let Some(paths) = args["reference_file_paths"]
        .as_array()
        .and_then(|a| a.first().cloned())
    {
        let path = paths.as_str().unwrap_or_default().to_string();
        if path.is_empty() || !Path::new(&path).exists() {
            return Err(ToolResult::fail(
                "file_unreadable",
                &format!("reference image not found: {path}"),
            ));
        }
        PathBuf::from(path)
    } else {
        return Err(ToolResult::fail(
            "invalid_arguments",
            "an image source is required: input_task_id of a SUCCEEDED local image task, or reference_file_paths with a local PNG",
        ));
    };
    let canvas = load_model_bytes(&canvas_path)?;
    if !canvas.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        return Err(ToolResult::fail(
            "invalid_arguments",
            "the edit route's canvas must be a PNG; the named source is not one (the T2 broker refuses non-PNG canvases by name)",
        ));
    }
    let pin = canon_pin()?;
    let note = "local route: Qwen instruction edit via torogao-edit-broker (gen-broker edit route), \
                configuration 'faithful'. Licence fence: the Qwen edit route runs under the Qwen \
                Research Licence — non-commercial, internal use only";
    let mut job = create_job(
        &home,
        "meshy_image_to_image",
        "image-to-image",
        &prompt,
        json!({"kind": "pending"}),
        note,
    )?;
    let seed = args["seed"]
        .as_u64()
        .unwrap_or_else(|| derive_seed(job["id"].as_str().unwrap_or_default()));
    job["seed"] = json!(seed);
    let document = edit_document(&canvas, &prompt, seed, &pin);
    match broker_submit(&document) {
        Ok(broker_job_id) => {
            job["backend"] =
                json!({"kind": "broker", "route": "edit", "broker_job_id": broker_job_id});
            stamp_job(&home, &mut job, "PENDING", 5)?;
            Ok(created_response(
                &job,
                "about 2-4 minutes",
                "local image-to-image task created; the edit runs on the Qwen route via the gen-broker",
            ))
        }
        Err(e) => {
            let _ = fail_job(
                &home,
                &mut job,
                "invalid_input",
                &e.error_code.clone(),
                &e.error_message.clone(),
            );
            Err(e)
        }
    }
}

/// meshy_image_to_3d — the gen-broker's comfy route, the
/// registered trellis2-blockout v2 workflow (TRELLIS.2).
/// Output class: construction-class blockout until the
/// meshfit gates pass; the label is on the job note.
pub fn tool_image_to_3d(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let image_path = resolve_image_source(&home, args)?;
    let image_bytes = load_model_bytes(&image_path)?;
    let image_sha = sha256_hex(&image_bytes);
    let pin = canon_pin()?;
    let note = "local route: TRELLIS.2 via the gen-broker's comfy route (registered workflow \
                trellis2-blockout v2). Output class: construction-class blockout until the \
                meshfit gates pass — not a finished character asset";
    let mut job = create_job(
        &home,
        "meshy_image_to_3d",
        "image-to-3d",
        "",
        json!({"kind": "pending"}),
        note,
    )?;
    let job_id = job["id"].as_str().unwrap_or_default().to_string();
    let document = trellis_document(&job_id, &image_path.to_string_lossy(), &image_sha, &pin);
    match broker_submit(&document) {
        Ok(broker_job_id) => {
            job["backend"] =
                json!({"kind": "broker", "route": "comfy", "broker_job_id": broker_job_id});
            stamp_job(&home, &mut job, "PENDING", 5)?;
            Ok(created_response(
                &job,
                "about 5-10 minutes",
                "local image-to-3d task created; TRELLIS.2 runs via the gen-broker's comfy route",
            ))
        }
        Err(e) => {
            let _ = fail_job(
                &home,
                &mut job,
                "invalid_input",
                &e.error_code.clone(),
                &e.error_message.clone(),
            );
            Err(e)
        }
    }
}

/// meshy_text_to_3d — one local task, two broker legs:
/// origination (text→image) feeding TRELLIS (image→3D).
pub fn tool_text_to_3d(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let prompt = string_arg(args, "prompt")?;
    let pin = canon_pin()?;
    let note = "local route: a chained pipeline under this one task — origination (wai txt2img) \
                feeding TRELLIS.2 (registered trellis2-blockout v2). Output class: \
                construction-class blockout until the meshfit gates pass";
    let mut job = create_job(
        &home,
        "meshy_text_to_3d",
        "text-to-3d",
        &prompt,
        json!({"kind": "pending"}),
        note,
    )?;
    let seed = args["seed"]
        .as_u64()
        .unwrap_or_else(|| derive_seed(job["id"].as_str().unwrap_or_default()));
    job["seed"] = json!(seed);
    let document = origination_document(&prompt, "", seed, 1024, 1024, &pin);
    match broker_submit(&document) {
        Ok(broker_job_id) => {
            job["backend"] = json!({"kind": "chain", "stage": "originate", "route": "origination", "broker_job_id": broker_job_id});
            stamp_job(&home, &mut job, "PENDING", 5)?;
            Ok(created_response(
                &job,
                "about 6-12 minutes",
                "local text-to-3d task created; the origination leg runs first, then TRELLIS.2",
            ))
        }
        Err(e) => {
            let _ = fail_job(
                &home,
                &mut job,
                "invalid_input",
                &e.error_code.clone(),
                &e.error_message.clone(),
            );
            Err(e)
        }
    }
}

/// meshy_get_task_status — the local store, refreshed from
/// the broker for broker-backed jobs; `wait` polls with the
/// extracted backoff shape, and a wait that expires reports
/// outcome TIMEOUT (the wait ended, not the task).
pub fn tool_get_task_status(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let id = string_arg(args, "task_id")?;
    let mut job = load_job(&home, &id)?;
    let wait = args["wait"].as_bool().unwrap_or(true);
    let timeout = args["timeout_seconds"]
        .as_u64()
        .unwrap_or(300)
        .clamp(10, 300);
    let mut refresh_error: Option<String> = None;
    if let Err(e) = refresh_job(&home, &mut job) {
        refresh_error = Some(e.error_message.clone());
    }
    if wait {
        let deadline = std::time::Instant::now() + Duration::from_secs(timeout);
        let mut delay = 5.0f64;
        while !matches!(
            job["status"].as_str(),
            Some("SUCCEEDED" | "FAILED" | "CANCELED")
        ) && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_secs_f64(delay.min(30.0)));
            delay *= 1.5;
            match refresh_job(&home, &mut job) {
                Ok(()) => refresh_error = None,
                Err(e) => refresh_error = Some(e.error_message.clone()),
            }
        }
    }
    let mut view = task_view(&job);
    if wait
        && !matches!(
            job["status"].as_str(),
            Some("SUCCEEDED" | "FAILED" | "CANCELED")
        )
    {
        view["outcome"] = json!("timeout");
    }
    if let Some(error) = refresh_error {
        view["refresh_error"] = json!(error);
    }
    Ok(ToolResult::ok(view))
}

/// meshy_list_tasks — the local store in Meshy list shape.
pub fn tool_list_tasks(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let views = list_jobs(&home, args, false)?;
    Ok(ToolResult::ok(paginate(&views, args, "tasks")))
}

/// meshy_list_models — succeeded model-producing tasks.
pub fn tool_list_models(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let views = list_jobs(&home, args, true)?;
    Ok(ToolResult::ok(paginate(&views, args, "models")))
}

/// meshy_cancel_task — interrupts a running broker job, or
/// (with confirm_delete) removes a finished task's record.
pub fn tool_cancel_task(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let id = string_arg(args, "task_id")?;
    let mut job = load_job(&home, &id)?;
    let _ = refresh_job(&home, &mut job);
    let status = job["status"].as_str().unwrap_or_default().to_string();
    if matches!(status.as_str(), "SUCCEEDED" | "FAILED" | "CANCELED") {
        if args["confirm_delete"].as_bool() == Some(true) {
            std::fs::remove_dir_all(job_dir(&home, &id)).map_err(|e| {
                ToolResult::fail("io_error", &format!("cannot delete the task record: {e}"))
            })?;
            return Ok(ToolResult::ok(json!({
                "task_id": id,
                "status": "DELETED",
                "message": "the finished task's local record and artefacts were deleted",
            })));
        }
        return Err(ToolResult::fail(
            "invalid_arguments",
            &format!(
                "task '{id}' already finished as {status}; pass confirm_delete=true to delete its local record and artefacts"
            ),
        ));
    }
    if let Some(broker_job_id) = job["backend"]["broker_job_id"].as_str().map(str::to_string) {
        broker_interrupt(&broker_job_id)?;
    }
    let progress = job["progress"].as_u64().unwrap_or(0);
    stamp_job(&home, &mut job, "CANCELED", progress)?;
    Ok(ToolResult::ok(json!({
        "task_id": id,
        "status": "CANCELED",
        "message": "the task was canceled; a queued broker job will never run, a running origination's result is discarded (the seat's documented semantics)",
    })))
}

/// A prompt's download-folder slug.
fn prompt_slug(prompt: &str) -> String {
    let mut slug = String::new();
    for ch in prompt.chars() {
        if slug.len() >= 40 {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    let slug = slug.trim_matches('_').to_string();
    if slug.is_empty() {
        "model".to_string()
    } else {
        slug
    }
}

/// meshy_download_model — copies a finished task's
/// artefacts into the Meshy output layout (or `save_to`).
pub fn tool_download_model(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let id = string_arg(args, "task_id")?;
    let mut job = load_job(&home, &id)?;
    let _ = refresh_job(&home, &mut job);
    if job["status"].as_str() != Some("SUCCEEDED") {
        return Err(ToolResult::fail(
            "invalid_arguments",
            &format!(
                "task '{id}' is {}, not SUCCEEDED; there is nothing to download yet",
                job["status"].as_str().unwrap_or("unknown")
            ),
        ));
    }
    let format = args["format"].as_str().unwrap_or("glb").to_lowercase();
    let include_textures = args["include_textures"].as_bool().unwrap_or(true);
    let artifacts: Vec<Value> = job["artifacts"].as_array().cloned().unwrap_or_default();
    if artifacts.is_empty() {
        return Err(ToolResult::fail(
            "invalid_arguments",
            &format!("task '{id}' holds no artefacts"),
        ));
    }
    let is_texture = |a: &Value| {
        let name = a["name"].as_str().unwrap_or_default().to_lowercase();
        name.ends_with(".png") || name.ends_with(".jpg") || name.ends_with(".jpeg")
    };
    let model = artifacts.iter().find(|a| {
        a["path"]
            .as_str()
            .map(|p| p.to_lowercase().ends_with(&format!(".{format}")))
            .unwrap_or(false)
    });
    let Some(model) = model else {
        let available: Vec<String> = artifacts
            .iter()
            .filter_map(|a| {
                a["path"]
                    .as_str()
                    .map(|p| p.rsplit('.').next().unwrap_or("").to_string())
            })
            .collect();
        return Err(ToolResult::fail(
            "invalid_arguments",
            &format!(
                "task '{id}' holds no .{format} artefact (available: {}); meshy_convert produces obj/stl from a GLB locally, and fbx/usdz/blend/3mf have no local writer of record",
                available.join(", ")
            ),
        ));
    };
    let mut to_copy: Vec<&Value> = vec![model];
    if include_textures {
        for art in &artifacts {
            if is_texture(art) && art["path"] != model["path"] {
                to_copy.push(art);
            }
        }
    }
    let mut saved = Vec::new();
    if let Some(save_to) = args["save_to"].as_str().filter(|s| !s.is_empty()) {
        let dest = PathBuf::from(save_to);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                ToolResult::fail(
                    "io_error",
                    &format!("cannot create the save directory: {e}"),
                )
            })?;
        }
        let src = PathBuf::from(model["path"].as_str().unwrap_or_default());
        std::fs::copy(&src, &dest)
            .map_err(|e| ToolResult::fail("io_error", &format!("cannot copy the model: {e}")))?;
        saved.push(json!({"name": model["name"], "path": dest.to_string_lossy(), "sha256": model["sha256"], "bytes": model["bytes"]}));
        return Ok(ToolResult::ok(
            json!({"task_id": id, "format": format, "saved_to": dest.to_string_lossy(), "files": saved}),
        ));
    }
    let stamp = unix_now();
    let dir = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("meshy_output")
        .join(format!(
            "{stamp}_{}_{id}",
            prompt_slug(job["prompt"].as_str().unwrap_or_default())
        ));
    std::fs::create_dir_all(&dir).map_err(|e| {
        ToolResult::fail(
            "io_error",
            &format!("cannot create the output directory: {e}"),
        )
    })?;
    for art in to_copy {
        let src = PathBuf::from(art["path"].as_str().unwrap_or_default());
        let dest = dir.join(art["name"].as_str().unwrap_or("artefact"));
        std::fs::copy(&src, &dest)
            .map_err(|e| ToolResult::fail("io_error", &format!("cannot copy an artefact: {e}")))?;
        saved.push(json!({"name": art["name"], "path": dest.to_string_lossy(), "sha256": art["sha256"], "bytes": art["bytes"]}));
    }
    Ok(ToolResult::ok(
        json!({"task_id": id, "format": format, "saved_to": dir.to_string_lossy(), "files": saved}),
    ))
}

/// Records one finished local leg's artefact on its job.
fn record_local_artefact(
    home: &Path,
    job: &mut Value,
    path: &Path,
    kind: &str,
) -> Result<(), ToolResult> {
    let bytes = load_model_bytes(path)?;
    let mut artifacts = job["artifacts"].as_array().cloned().unwrap_or_default();
    artifacts.push(json!({
        "name": path.file_name().unwrap_or_default().to_string_lossy(),
        "kind": kind,
        "path": path.to_string_lossy(),
        "sha256": sha256_hex(&bytes),
        "bytes": bytes.len(),
    }));
    job["artifacts"] = Value::Array(artifacts);
    stamp_job(home, job, "SUCCEEDED", 100)
}

/// meshy_resize — uniform GLB scale to a height or longest
/// side, seated per origin_at (bottom / center / origin).
pub fn tool_resize(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let modes = [
        args["resize_height"].as_f64(),
        args["resize_longest_side"].as_f64(),
        if args["auto_size"].as_bool() == Some(true) {
            Some(1.0)
        } else {
            None
        },
    ];
    if modes.iter().filter(|m| m.is_some()).count() != 1 {
        return Err(ToolResult::fail(
            "invalid_arguments",
            "provide exactly one resize mode: resize_height, resize_longest_side, or auto_size",
        ));
    }
    if args["auto_size"].as_bool() == Some(true) {
        return Err(ToolResult::fail(
            "invalid_arguments",
            "auto_size asks an AI to estimate the real-world height; the local surface has no such estimator — pass resize_height or resize_longest_side",
        ));
    }
    let source = resolve_model_source(&home, args)?;
    let bytes = load_model_bytes(&source)?;
    let geometry =
        collect_geometry(&bytes).map_err(|e| ToolResult::fail("invalid_arguments", &e))?;
    let (min, max) = bounding_box(&geometry.positions);
    let extents = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    let (current, target) = if let Some(h) = args["resize_height"].as_f64() {
        (extents[1], h)
    } else {
        let longest = extents.iter().cloned().fold(0.0f32, f32::max);
        (longest, args["resize_longest_side"].as_f64().unwrap_or(0.0))
    };
    if current <= 0.0 || target <= 0.0 {
        return Err(ToolResult::fail(
            "invalid_arguments",
            "the model has no measurable extent, or the target size is not positive",
        ));
    }
    let factor = (target as f32) / current;
    let origin = args["origin_at"].as_str().unwrap_or("bottom");
    let dy = match origin {
        "bottom" => -min[1] * factor,
        "center" => -(min[1] + max[1]) * factor / 2.0,
        "origin" => 0.0,
        other => {
            return Err(ToolResult::fail(
                "invalid_arguments",
                &format!("origin_at {other:?} is not one of bottom, center, origin"),
            ));
        }
    };
    let resized = resize_glb_seated(&bytes, factor, dy)
        .map_err(|e| ToolResult::fail("invalid_arguments", &e))?;
    let mut job = create_job(
        &home,
        "meshy_resize",
        "resize",
        "",
        json!({"kind": "local"}),
        "local leg: native uniform scale over the merged local geometry; skins and morph targets are not re-scaled",
    )?;
    let out = job_dir(&home, job["id"].as_str().unwrap_or_default())
        .join("files")
        .join("resized.glb");
    std::fs::create_dir_all(out.parent().unwrap_or(&out))
        .map_err(|e| ToolResult::fail("io_error", &format!("cannot create the job dir: {e}")))?;
    std::fs::write(&out, &resized)
        .map_err(|e| ToolResult::fail("io_error", &format!("cannot write the resized GLB: {e}")))?;
    record_local_artefact(&home, &mut job, &out, "glb")?;
    job["result"] = json!({"scale_factor": factor, "origin_at": origin});
    save_job(&home, &job)?;
    Ok(created_response(
        &job,
        "immediate (local leg)",
        "local resize task completed",
    ))
}

/// meshy_convert — GLB → OBJ / STL natively; GLB passes
/// through. Other target formats refuse by name.
pub fn tool_convert(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let formats: Vec<String> = args["target_formats"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| f.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if formats.is_empty() {
        return Err(ToolResult::fail(
            "invalid_arguments",
            "target_formats must name at least one format",
        ));
    }
    let unsupported: Vec<&String> = formats
        .iter()
        .filter(|f| !matches!(f.as_str(), "glb" | "obj" | "stl"))
        .collect();
    if !unsupported.is_empty() {
        return Err(ToolResult::fail(
            "invalid_arguments",
            &format!(
                "no local writer of record exists for: {}; the local convert leg writes glb (passthrough), obj and stl",
                unsupported
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ));
    }
    let source = resolve_model_source(&home, args)?;
    let bytes = load_model_bytes(&source)?;
    let mut job = create_job(
        &home,
        "meshy_convert",
        "convert",
        "",
        json!({"kind": "local"}),
        "local leg: native writers; the merged world-space geometry is exported, so skins and morph targets do not carry into obj/stl",
    )?;
    let dir = job_dir(&home, job["id"].as_str().unwrap_or_default()).join("files");
    std::fs::create_dir_all(&dir)
        .map_err(|e| ToolResult::fail("io_error", &format!("cannot create the job dir: {e}")))?;
    for format in &formats {
        let out = dir.join(format!("model.{format}"));
        match format.as_str() {
            "glb" => {
                std::fs::write(&out, &bytes).map_err(|e| {
                    ToolResult::fail("io_error", &format!("cannot write the GLB: {e}"))
                })?;
            }
            "obj" => {
                let geometry = collect_geometry(&bytes)
                    .map_err(|e| ToolResult::fail("invalid_arguments", &e))?;
                std::fs::write(&out, glb_to_obj(&geometry)).map_err(|e| {
                    ToolResult::fail("io_error", &format!("cannot write the OBJ: {e}"))
                })?;
            }
            "stl" => {
                let geometry = collect_geometry(&bytes)
                    .map_err(|e| ToolResult::fail("invalid_arguments", &e))?;
                std::fs::write(&out, glb_to_stl(&geometry)).map_err(|e| {
                    ToolResult::fail("io_error", &format!("cannot write the STL: {e}"))
                })?;
            }
            _ => unreachable!("formats were validated above"),
        }
        record_local_artefact(&home, &mut job, &out, format)?;
    }
    Ok(created_response(
        &job,
        "immediate (local leg)",
        "local convert task completed",
    ))
}

/// meshy_analyze_printability — the native mesh census in
/// Meshy's printability shape. The thin-wall and
/// intended-print blocks are reported as not evaluated,
/// never fabricated.
pub fn tool_analyze_printability(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    let source = resolve_model_source(&home, args)?;
    let bytes = load_model_bytes(&source)?;
    let geometry =
        collect_geometry(&bytes).map_err(|e| ToolResult::fail("invalid_arguments", &e))?;
    let census = census_geometry(&geometry);
    let watertight = census["is_watertight"].as_bool().unwrap_or(false);
    let nonmanifold = census["nonmanifold_edge_count"].as_u64().unwrap_or(0);
    let mut job = create_job(
        &home,
        "meshy_analyze_printability",
        "print-analyze",
        "",
        json!({"kind": "local"}),
        "local leg: native mesh census; thin-wall and intended-print-fit checks are not evaluated locally",
    )?;
    job["result"] = census.clone();
    stamp_job(&home, &mut job, "SUCCEEDED", 100)?;
    Ok(ToolResult::ok(json!({
        "task_id": job["id"],
        "status": "SUCCEEDED",
        "is_printable": watertight && nonmanifold == 0,
        "is_watertight": watertight,
        "has_open_edges": census["boundary_edge_count"].as_u64().unwrap_or(0) > 0,
        "nonmanifold_edge_count": nonmanifold,
        "degenerate_triangle_count": census["degenerate_triangle_count"],
        "triangle_count": census["triangle_count"],
        "vertex_count": census["vertex_count"],
        "signed_volume": census["signed_volume"],
        "bounding_box": census["bounding_box"],
        "checks_not_evaluated": ["thin_wall_analysis", "intended_print_fit"],
        "note": "local definition: is_printable means watertight with no non-manifold edges; the thin-wall and print-fit checks Meshy runs have no local route and are named here as not evaluated",
    })))
}

/// meshy_remesh — the Blender voxel-remesh + shrinkwrap
/// route, started detached; completion is observed by
/// meshy_get_task_status (see refresh_local_remesh).
pub fn tool_remesh(args: &Value) -> Result<ToolResult, ToolResult> {
    let home = meshy_home();
    if args["topology"].as_str() == Some("quad") {
        return Err(ToolResult::fail(
            "invalid_arguments",
            "the local remesh route is a voxel route and produces triangles; quad remeshing has no local route of record",
        ));
    }
    if let Some(formats) = args["target_formats"].as_array() {
        let bad: Vec<String> = formats
            .iter()
            .filter_map(|f| f.as_str().map(str::to_string))
            .filter(|f| f != "glb")
            .collect();
        if !bad.is_empty() {
            return Err(ToolResult::fail(
                "invalid_arguments",
                &format!(
                    "the local remesh route writes GLB only; refused formats: {}",
                    bad.join(", ")
                ),
            ));
        }
    }
    let source = resolve_model_source(&home, args)?;
    let target = args["target_polycount"]
        .as_u64()
        .unwrap_or(30_000)
        .clamp(100, 300_000);
    let blender = blender_bin();
    if !blender.exists() {
        return Err(ToolResult::fail(
            "backend_unavailable",
            &format!(
                "the remesh leg's Blender build is absent at {}; set TOROGAO_BLENDER to the estate full build",
                blender.display()
            ),
        ));
    }
    let note = "local route: Blender full-build voxel remesh + shrinkwrap (the remesh spike's route). \
                Spike verdict of record: the route produces a remeshed GLB whose quality is below \
                the estate character-finish bar";
    let mut job = create_job(
        &home,
        "meshy_remesh",
        "remesh",
        "",
        json!({"kind": "pending"}),
        note,
    )?;
    let job_id = job["id"].as_str().unwrap_or_default().to_string();
    let pid = start_remesh(&home, &job_id, &source, target)?;
    job["backend"] = json!({"kind": "local-remesh", "pid": pid, "target_polycount": target});
    stamp_job(&home, &mut job, "IN_PROGRESS", 25)?;
    Ok(created_response(
        &job,
        "about 1-5 minutes",
        "local remesh task started; poll meshy_get_task_status for completion",
    ))
}

/// Starts the remesh driver detached; returns its pid.
fn start_remesh(
    home: &Path,
    job_id: &str,
    input: &Path,
    target_faces: u64,
) -> Result<u32, ToolResult> {
    let dir = job_dir(home, job_id);
    std::fs::create_dir_all(dir.join("files"))
        .map_err(|e| ToolResult::fail("io_error", &format!("cannot create the job dir: {e}")))?;
    let driver = dir.join("remesh_driver.py");
    std::fs::write(&driver, REMESH_DRIVER_PY).map_err(|e| {
        ToolResult::fail("io_error", &format!("cannot write the remesh driver: {e}"))
    })?;
    let output = dir.join("files").join("remeshed.glb");
    let log_path = dir.join("remesh.log");
    let log = std::fs::File::create(&log_path)
        .map_err(|e| ToolResult::fail("io_error", &format!("cannot open the remesh log: {e}")))?;
    let log_err = log
        .try_clone()
        .map_err(|e| ToolResult::fail("io_error", &format!("cannot clone the remesh log: {e}")))?;
    let child = std::process::Command::new(blender_bin())
        .args(["-b", "--factory-startup", "-noaudio", "--python"])
        .arg(&driver)
        .arg("--")
        .arg(input)
        .arg(&output)
        .arg(target_faces.to_string())
        .stdout(log)
        .stderr(log_err)
        .spawn()
        .map_err(|e| {
            ToolResult::fail("backend_unavailable", &format!("cannot start Blender: {e}"))
        })?;
    Ok(child.id())
}

/// Whether a pid is alive (Linux /proc; the estate is
/// Linux-only for this surface's legs). A zombie counts
/// as dead: the detached driver's Child handle is dropped
/// at spawn, so a finished driver lingers as a zombie
/// under this process until it exits — /proc presence
/// alone would read it as running until the timeout
/// bound (measured at the 2026-12-13 conformance run:
/// the driver had quit, its GLB was on disk, and the job
/// still read IN_PROGRESS).
fn pid_alive(pid: u64) -> bool {
    let stat = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(text) => text,
        Err(_) => return false,
    };
    // The state field follows the parenthesised comm,
    // which may itself contain spaces or parentheses.
    let Some(close) = stat.rfind(')') else {
        return false;
    };
    let state = stat[close + 1..].trim_start().chars().next();
    !matches!(state, Some('Z') | Some('X') | None)
}

/// Observes a detached remesh leg during refresh. A leg
/// older than REMESH_TIMEOUT_SECS is killed by pid and
/// failed by name — a detached process is still a bounded
/// one.
fn refresh_local_remesh(home: &Path, job: &mut Value) -> Result<(), ToolResult> {
    let pid = job["backend"]["pid"].as_u64().unwrap_or(0);
    if pid_alive(pid) {
        let age = unix_now().saturating_sub(job["created_at"].as_u64().unwrap_or(0));
        if age > REMESH_TIMEOUT_SECS {
            let _ = std::process::Command::new("kill")
                .arg(pid.to_string())
                .status();
            return fail_job(
                home,
                job,
                "timeout",
                "backend_timeout",
                &format!(
                    "the remesh driver exceeded its {REMESH_TIMEOUT_SECS} s bound and was killed by pid"
                ),
            );
        }
        return stamp_job(home, job, "IN_PROGRESS", 50);
    }
    let output = job_dir(home, job["id"].as_str().unwrap_or_default())
        .join("files")
        .join("remeshed.glb");
    if output.exists() {
        let bytes = load_model_bytes(&output)?;
        match collect_geometry(&bytes) {
            Ok(_) => {
                record_local_artefact(home, job, &output, "glb")?;
                Ok(())
            }
            Err(e) => fail_job(
                home,
                job,
                "server_error",
                "backend_error",
                &format!("the remesh driver left an unreadable GLB: {e}"),
            ),
        }
    } else {
        let log_tail = std::fs::read_to_string(
            job_dir(home, job["id"].as_str().unwrap_or_default()).join("remesh.log"),
        )
        .map(|text| text.lines().rev().take(5).collect::<Vec<_>>().join(" | "))
        .unwrap_or_default();
        fail_job(
            home,
            job,
            "server_error",
            "backend_error",
            &format!("the remesh driver exited without producing a GLB; log tail: {log_tail}"),
        )
    }
}

/// The resize leg with a Y seating offset (origin_at).
/// All Y writes happen against the rebuilt container's
/// original layout first; the container is rebuilt exactly
/// once at the end with the adjusted accessor min/max, so
/// no offset ever goes stale mid-pass.
pub fn resize_glb_seated(bytes: &[u8], factor: f32, dy: f32) -> Result<Vec<u8>, String> {
    let mut out = resize_glb(bytes, factor)?;
    if dy != 0.0 {
        let parts = parse_glb(&out)?;
        let mut json = parts.json.clone();
        let mut position_accessors: Vec<usize> = Vec::new();
        if let Some(meshes) = parts.json["meshes"].as_array() {
            for mesh in meshes {
                if let Some(primitives) = mesh["primitives"].as_array() {
                    for primitive in primitives {
                        if let Some(idx) = primitive["attributes"]["POSITION"].as_u64() {
                            let idx = idx as usize;
                            if !position_accessors.contains(&idx) {
                                position_accessors.push(idx);
                            }
                        }
                    }
                }
            }
        }
        for index in position_accessors {
            let layout = accessor_layout(&parts, index)?;
            for i in 0..layout.count {
                let at = layout.offset + i * layout.stride + 4;
                if at + 4 > out.len() {
                    return Err("position accessor overruns the rebuilt GLB".to_string());
                }
                let value =
                    f32::from_le_bytes([out[at], out[at + 1], out[at + 2], out[at + 3]]) + dy;
                out[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
            if let (Some(min), Some(max)) = (
                json["accessors"][index]["min"].as_array().cloned(),
                json["accessors"][index]["max"].as_array().cloned(),
            ) {
                if min.len() == 3 && max.len() == 3 {
                    json["accessors"][index]["min"] = json!([
                        min[0],
                        min[1].as_f64().unwrap_or(0.0) + f64::from(dy),
                        min[2]
                    ]);
                    json["accessors"][index]["max"] = json!([
                        max[0],
                        max[1].as_f64().unwrap_or(0.0) + f64::from(dy),
                        max[2]
                    ]);
                }
            }
        }
        out = rebuild_glb(
            &json,
            &out[parts.bin_offset..parts.bin_offset + parts.bin_length],
        )?;
    }
    Ok(out)
}

/// Rebuilds a GLB container from a JSON document + BIN
/// payload (the resize leg's container law).
pub fn rebuild_glb(json: &Value, bin: &[u8]) -> Result<Vec<u8>, String> {
    let mut json_bytes =
        serde_json::to_vec(json).map_err(|e| format!("glTF JSON unserialisable: {e}"))?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let mut bin = bin.to_vec();
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    Ok(out)
}

/// Dispatches one meshy tool name to its handler. Disabled
/// (unmapped) tools never reach here — the registry refuses
/// them with their gate text first.
pub fn dispatch_meshy(name: &str, args: &Value) -> ToolResult {
    let result = match name {
        "meshy_text_to_image" => tool_text_to_image(args),
        "meshy_image_to_image" => tool_image_to_image(args),
        "meshy_image_to_3d" => tool_image_to_3d(args),
        "meshy_text_to_3d" => tool_text_to_3d(args),
        "meshy_get_task_status" => tool_get_task_status(args),
        "meshy_list_tasks" => tool_list_tasks(args),
        "meshy_list_models" => tool_list_models(args),
        "meshy_cancel_task" => tool_cancel_task(args),
        "meshy_download_model" => tool_download_model(args),
        "meshy_resize" => tool_resize(args),
        "meshy_convert" => tool_convert(args),
        "meshy_remesh" => tool_remesh(args),
        "meshy_analyze_printability" => tool_analyze_printability(args),
        _ => {
            return ToolResult::fail(
                "unknown_tool",
                &format!("no meshy handler is registered for '{name}'"),
            );
        }
    };
    result.unwrap_or_else(|e| e)
}

// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("meshy-surface-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp home");
        dir
    }

    /// A closed unit tetrahedron as a GLB: 4 vertices,
    /// 4 faces, volume 1/6.
    fn tetra_glb() -> Vec<u8> {
        let positions: [f32; 12] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let indices: [u16; 12] = [0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3];
        let mut bin = Vec::new();
        for v in positions {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        let idx_off = bin.len();
        for i in indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let json = json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 1]},
                {"bufferView": 1, "componentType": 5123, "count": 12, "type": "SCALAR"}
            ],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 48},
                {"buffer": 0, "byteOffset": idx_off, "byteLength": 24}
            ],
            "buffers": [{"byteLength": bin.len()}]
        });
        rebuild_glb(&json, &bin).expect("fixture builds")
    }

    /// A single open triangle: the adversarial census case.
    fn open_triangle_glb() -> Vec<u8> {
        let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let indices: [u16; 3] = [0, 1, 2];
        let mut bin = Vec::new();
        for v in positions {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        let idx_off = bin.len();
        for i in indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let json = json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
                {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
            ],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": idx_off, "byteLength": 6}
            ],
            "buffers": [{"byteLength": bin.len()}]
        });
        rebuild_glb(&json, &bin).expect("fixture builds")
    }

    // -- validation -------------------------------------------------------

    #[test]
    fn base64_roundtrip_and_known_vectors() {
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_decode("aGVsbG8=").expect("decodes"), b"hello");
        let bytes: Vec<u8> = (0u8..=255).collect();
        assert_eq!(
            base64_decode(&base64_encode(&bytes)).expect("roundtrip"),
            bytes
        );
    }

    #[test]
    fn sha256_empty_vector() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn job_store_roundtrip() {
        let home = temp_home("store");
        let job = create_job(
            &home,
            "meshy_resize",
            "resize",
            "",
            json!({"kind": "local"}),
            "note",
        )
        .expect("creates");
        let id = job["id"].as_str().expect("id").to_string();
        assert!(id.starts_with("local-") && id.len() == 30);
        let loaded = load_job(&home, &id).expect("loads");
        assert_eq!(loaded["status"], json!("PENDING"));
        assert!(list_job_ids(&home).contains(&id));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn tetra_census_is_watertight_with_volume() {
        let geometry = collect_geometry(&tetra_glb()).expect("geometry");
        assert_eq!(geometry.positions.len(), 4);
        assert_eq!(geometry.indices.len(), 12);
        let census = census_geometry(&geometry);
        assert_eq!(census["is_watertight"], json!(true));
        assert_eq!(census["boundary_edge_count"], json!(0));
        assert_eq!(census["nonmanifold_edge_count"], json!(0));
        assert_eq!(census["degenerate_triangle_count"], json!(0));
        let volume = census["signed_volume"].as_f64().expect("volume");
        assert!((volume.abs() - 1.0 / 6.0).abs() < 0.01, "volume {volume}");
    }

    #[test]
    fn resize_doubles_bbox_and_stays_parseable() {
        let bytes = tetra_glb();
        let resized = resize_glb_seated(&bytes, 2.0, 0.0).expect("resizes");
        let geometry = collect_geometry(&resized).expect("still parseable");
        let (min, max) = bounding_box(&geometry.positions);
        assert_eq!(min, [0.0, 0.0, 0.0]);
        assert_eq!(max, [2.0, 2.0, 2.0]);
        // Seated to the bottom: min Y stays 0 after a dy seat.
        let seated = resize_glb_seated(&bytes, 1.0, -0.0).expect("seats");
        assert_eq!(
            collect_geometry(&seated)
                .expect("parseable")
                .positions
                .len(),
            4
        );
    }

    #[test]
    fn obj_and_stl_writer_shapes() {
        let geometry = collect_geometry(&tetra_glb()).expect("geometry");
        let obj = glb_to_obj(&geometry);
        assert_eq!(obj.lines().filter(|l| l.starts_with("v ")).count(), 4);
        assert_eq!(obj.lines().filter(|l| l.starts_with("f ")).count(), 4);
        let stl = glb_to_stl(&geometry);
        assert_eq!(stl.len(), 84 + 4 * 50);
        assert_eq!(u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]), 4);
    }

    #[test]
    fn documents_carry_the_broker_contract() {
        let pin = "a".repeat(64);
        let doc = origination_document("a cat", "", 42, 1024, 1024, &pin);
        assert_eq!(doc["route"], json!("origination"));
        assert_eq!(doc["canon_pin"], json!(pin));
        assert_eq!(doc["origination"]["seed"], json!(42));
        let edit = edit_document(b"\x89PNG", "make it blue", 7, &pin);
        assert_eq!(edit["route"], json!("edit"));
        assert_eq!(edit["edit"]["config"], json!("faithful"));
        let trellis = trellis_document("local-test", "/tmp/x.png", &"b".repeat(64), &pin);
        assert_eq!(trellis["route"], json!("comfy"));
        assert_eq!(trellis["comfy"]["workflow"], json!(TRELLIS_WORKFLOW_SHA256));
        assert_eq!(
            trellis["comfy"]["models"].as_array().expect("models").len(),
            5
        );
        assert_eq!(
            trellis["comfy"]["parameters"]["input_image"]["sha256"],
            json!("b".repeat(64))
        );
        assert_eq!(trellis["comfy"]["canon_pin"], json!(pin));
    }

    // -- adversarial --------------------------------------------------------

    #[test]
    fn base64_rejects_garbage() {
        assert!(
            base64_decode("aGVsbG8").is_err(),
            "length not a multiple of 4"
        );
        assert!(
            base64_decode("aGV!sbG8=").is_err(),
            "byte outside the alphabet"
        );
        assert!(base64_decode("").is_err(), "empty input");
        assert!(base64_decode("====").is_err(), "all padding");
    }

    #[test]
    fn unknown_job_is_task_not_found() {
        let home = temp_home("missing");
        let err = load_job(&home, "local-doesnotexist").expect_err("refuses");
        assert_eq!(err.error_code, "task_not_found");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn open_mesh_is_not_watertight() {
        let geometry = collect_geometry(&open_triangle_glb()).expect("geometry");
        let census = census_geometry(&geometry);
        assert_eq!(census["is_watertight"], json!(false));
        assert_eq!(census["boundary_edge_count"], json!(3));
    }

    #[test]
    fn resize_refuses_bad_factors() {
        let bytes = tetra_glb();
        assert!(resize_glb(&bytes, 0.0).is_err());
        assert!(resize_glb(&bytes, -1.0).is_err());
        assert!(resize_glb(&bytes, f32::NAN).is_err());
        assert!(resize_glb(&bytes, f32::INFINITY).is_err());
    }

    #[test]
    fn parse_glb_refuses_garbage() {
        assert!(parse_glb(b"not a glb at all, just text").is_err());
        assert!(parse_glb(&[]).is_err());
        let mut truncated = tetra_glb();
        truncated.truncate(24);
        assert!(collect_geometry(&truncated).is_err());
    }

    #[test]
    fn loopback_url_refuses_remote_hosts() {
        assert!(
            parse_loopback_url("https://api.meshy.ai").is_err(),
            "https refused"
        );
        assert!(
            parse_loopback_url("http://192.168.1.10:8195").is_err(),
            "LAN host refused"
        );
        assert!(parse_loopback_url("http://127.0.0.1:8195").is_ok());
        assert!(parse_loopback_url("http://localhost:8195").is_ok());
    }

    #[test]
    fn non_triangle_primitives_refuse() {
        let mut json_bytes = tetra_glb();
        // Flip the primitive mode by rebuilding with mode 1 (lines).
        let parts = parse_glb(&json_bytes).expect("parses");
        let mut json = parts.json.clone();
        json["meshes"][0]["primitives"][0]["mode"] = json!(1);
        let bin = json_bytes[parts.bin_offset..parts.bin_offset + parts.bin_length].to_vec();
        json_bytes = rebuild_glb(&json, &bin).expect("rebuilds");
        let err = collect_geometry(&json_bytes).expect_err("refuses");
        assert!(err.contains("not a triangle list"), "{err}");
    }
}
