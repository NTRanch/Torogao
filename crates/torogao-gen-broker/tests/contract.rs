//! End-to-end contract tests for the gen-seat broker binary,
//! run against a stub gen seat and a stub T2 edit broker.
//! No GPU is involved: what is under test is the broker —
//! the unified contract surface, the cross-route FIFO, the
//! headroom sizing (against a stubbed headroom file), the
//! cancel/deadline semantics, the sidecar the broker writes,
//! and its re-hashing of the edit broker's artefacts.
//!
//! Stub seat behaviour, keyed by tokens in the positive
//! prompt:
//! - `FAIL` → the job errors.
//! - `LONG` → the job stays running until interrupted.
//! - `DROP` → the seat forgets the job (polls 404).
//! - otherwise → done immediately, with a deterministic
//!   frame: PNG signature + IHDR at the requested size +
//!   `seat-frame:<seed>:<positive>` as the payload, so the
//!   test can rebuild the exact expected bytes.
//!
//! Stub edit broker behaviour, keyed by tokens in the
//! prompt:
//! - `FAIL` → the job errors.
//! - `LONG` → running until interrupted.
//! - `BADSHA` → done, but the raw artefact's reported
//!   sha256 is deliberately wrong (the broker must catch
//!   it by re-hashing the decoded bytes).
//! - otherwise → done; artefacts follow the real broker's
//!   discipline (raw only, or raw + composited + mask_alpha
//!   when a mask was submitted; delivered = composited when
//!   present).
//!
//! Both stubs append every submission (and interrupt) to
//! log files in the fixture directory, so tests assert what
//! reached each upstream, in what form, and what never did.
//! The stub seat also answers `/system_stats`, playing the
//! ComfyUI-alive probe target when a fixture wants the edit
//! route resident.

#![deny(unsafe_code)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use torogao_gen_broker::{base64_decode, base64_encode, sha256_hex};

mod common;

use common::{FD_DRIVER, FD_PROBE, fd_points_at, plant_inheritable_fd, scratch_dir};

const PIN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

const STUB_SERVER: &str = r#"
import hashlib, json, os, struct, sys, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

def shed_inherited_fds():
    # A fixture stub is a daemon-shaped child: it must not
    # hold descriptors its launcher held (in the 2026-12-07
    # incident, orphaned stubs held the estate heavy-
    # compute lock for ~3 h through an inherited fd). The
    # census listdir's own descriptor is in the list; it is
    # closed by the time the names are read, and closing an
    # unopen number is a caught OSError.
    try:
        names = os.listdir("/proc/self/fd")
    except OSError:
        return
    for name in names:
        try:
            fd = int(name)
        except ValueError:
            continue
        if fd > 2:
            try:
                os.close(fd)
            except OSError:
                pass

shed_inherited_fds()

MODE = sys.argv[1]
PORT = int(sys.argv[2])
DIR = Path(sys.argv[3])
PNG = bytes([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])
LOCK = threading.Lock()
JOBS = {}
NEXT = [1]

def log(name, line):
    with LOCK:
        with open(DIR / name, "a") as f:
            f.write(line + "\n")

def ihdr(w, h):
    return struct.pack(">I", 13) + b"IHDR" + struct.pack(">I", w) + struct.pack(">I", h)

def seat_frame(body):
    payload = f"seat-frame:{body['seed']}:{body['positive']}".encode()
    return PNG + ihdr(body["width"], body["height"]) + payload

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, code, obj):
        data = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def read_body(self):
        n = int(self.headers.get("content-length") or 0)
        return json.loads(self.rfile.read(n) or b"{}")

    def do_GET(self):
        if self.path == "/health":
            if MODE == "seat":
                self.reply(200, {"engine": "torogao-gen", "model_loaded": True, "error": None})
            else:
                self.reply(200, {"engine": "torogao-edit-broker", "model_loaded": True,
                                 "driver_present": True, "comfyui_alive": False, "queue_depth": 0})
            return
        if self.path == "/system_stats":
            self.reply(200, {"system": {"os": "stub"}})
            return
        if self.path == "/jobs":
            counts = {}
            for job in JOBS.values():
                counts[job["state"]] = counts.get(job["state"], 0) + 1
            self.reply(200, {"counts": counts, "queue": []})
            return
        if self.path.startswith("/jobs/"):
            jid = self.path[len("/jobs/"):]
            job = JOBS.get(jid)
            if job is None:
                self.reply(404, {"error": "no such job"})
                return
            if MODE == "seat":
                self.seat_poll(jid, job)
            else:
                self.edit_poll(jid, job)
            return
        self.reply(404, {"error": "not found"})

    def seat_poll(self, jid, job):
        body = job["body"]
        out = {"id": jid, "state": job["state"], "error": job.get("error"),
               "elapsed_ms": 42, "noise_sha256": None,
               "model": {"id": "stub-checkpoint.safetensors",
                         "sha256": "aa" * 32}}
        if job["state"] == "done":
            frame = seat_frame(body)
            import base64
            out["image_png_base64"] = base64.b64encode(frame).decode()
            out["noise_sha256"] = hashlib.sha256(frame).hexdigest()
        self.reply(200, out)

    def edit_poll(self, jid, job):
        body = job["body"]
        out = {"id": jid, "state": job["state"], "error": job.get("error"),
               "elapsed_ms": 42, "config": body.get("config", "faithful"),
               "config_label": "turbo — NOT chain-safe (stub label)"
                               if body.get("config") == "turbo"
                               else "faithful — the chain-safe default of record",
               "seed": body.get("seed", 2701), "queue_position": None}
        if job["state"] == "done":
            import base64
            masked = "mask" in body
            specs = [("raw_edit", f"{jid}_00001_.png", b"raw-" + jid.encode())]
            if masked:
                specs.append(("composited", f"{jid}_comp.png", b"comp-" + jid.encode()))
                specs.append(("mask_alpha", f"{jid}_mask.png", b"mask-" + jid.encode()))
            artefacts = []
            for kind, name, payload in specs:
                data = PNG + payload
                sha = hashlib.sha256(data).hexdigest()
                if "BADSHA" in body["prompt"] and kind == "raw_edit":
                    sha = "0" * 64
                artefacts.append({"name": name, "kind": kind, "sha256": sha,
                                  "bytes": len(data),
                                  "image_png_base64": base64.b64encode(data).decode()})
            out["artefacts"] = artefacts
            delivered = artefacts[1] if masked else artefacts[0]
            out["delivered"] = delivered["kind"]
            out["image_png_base64"] = delivered["image_png_base64"]
        self.reply(200, out)

    def do_POST(self):
        if self.path == "/jobs":
            body = self.read_body()
            with LOCK:
                jid = f"job-{NEXT[0]}"
                NEXT[0] += 1
            if MODE == "seat":
                log("seat-submits.log", json.dumps(body))
                prompt = body.get("positive", "")
                if "DROP" in prompt:
                    self.reply(202, {"id": jid})
                    return
                state = "error" if "FAIL" in prompt else ("running" if "LONG" in prompt else "done")
                JOBS[jid] = {"body": body, "state": state,
                             "error": "stub seat failure, as requested" if state == "error" else None}
            else:
                log("edit-submits.log", json.dumps(body))
                prompt = body.get("prompt", "")
                state = "error" if "FAIL" in prompt else ("running" if "LONG" in prompt else "done")
                JOBS[jid] = {"body": body, "state": state,
                             "error": "stub edit failure, as requested" if state == "error" else None}
            self.reply(202, {"id": jid})
            return
        if self.path.startswith("/jobs/") and self.path.endswith("/interrupt"):
            jid = self.path[len("/jobs/"):-len("/interrupt")]
            log(f"{MODE}-interrupts.log", jid)
            job = JOBS.get(jid)
            if job is None:
                self.reply(404, {"error": "no such job"})
                return
            if job["state"] == "running":
                job["state"] = "cancelled"
            self.reply(200, {"id": jid, "interrupted": True})
            return
        self.reply(404, {"error": "not found"})

ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
"#;

/// A running fixture: stub seat, stub edit broker, gen
/// broker, and the directories they share.
struct Fixture {
    children: Vec<Child>,
    port: u16,
    root: PathBuf,
    headroom_path: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .expect("bind ephemeral")
        .local_addr()
        .expect("local addr")
        .port()
}

/// Descriptors this process holds above stderr, from its
/// own /proc/self/fd census. The census iterator's own
/// descriptor appears in the list; it is closed by the time
/// the iterator has been consumed, and the one caller treats
/// a stale number as a no-op (its fcntl fails EBADF).
fn held_fds() -> Vec<i32> {
    let Ok(entries) = std::fs::read_dir("/proc/self/fd") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| name.parse::<i32>().ok())
        .filter(|&fd| fd > 2)
        .collect()
}

/// Mark every descriptor this process holds above stderr
/// close-on-exec, immediately before a spawn: the fixture's
/// children (broker and stubs alike) are daemon-shaped and
/// must start from stdio alone, never from their launcher's
/// table — in the 2026-12-07 incident the enclosing
/// flock(1)'s lock descriptor rode exactly this path into
/// orphans that held the lock for ~3 h. Marking changes
/// only what exec does with a descriptor: a lock this
/// process holds through one stays held while it runs.
#[allow(unsafe_code)]
fn scrub_inherited_fds() {
    for fd in held_fds() {
        // SAFETY: fcntl F_SETFD on a descriptor this process
        // owns, from its own census a moment ago; a stale
        // number (the census descriptor itself) fails EBADF
        // and is skipped by the flags check.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags >= 0 {
                libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
    }
}

/// Spawn with a scrubbed descriptor table (see
/// `scrub_inherited_fds`). Every fixture spawn goes through
/// here; the descriptor regression test below fails if a
/// plain `.spawn()` creeps back in.
fn spawn_scrubbed(command: &mut Command, what: &str) -> Child {
    scrub_inherited_fds();
    command.spawn().expect(what)
}

fn spawn_stub(root: &Path, mode: &str, port: u16) -> Child {
    let script = root.join("stub.py");
    spawn_scrubbed(
        Command::new("python3")
            .args([
                script.to_str().expect("script path"),
                mode,
                &port.to_string(),
                root.to_str().expect("root path"),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
        "stub spawns",
    )
}

/// Start a fixture. `comfy_alive` points the broker's
/// ComfyUI probe at the stub seat (which answers
/// /system_stats) or at a dead port. `deadline_secs` is the
/// broker's per-job deadline.
fn start_fixture(test_name: &str, comfy_alive: bool, deadline_secs: u64) -> Fixture {
    start_fixture_with_seat(test_name, comfy_alive, deadline_secs, true)
}

fn start_fixture_with_seat(
    test_name: &str,
    comfy_alive: bool,
    deadline_secs: u64,
    seat_present: bool,
) -> Fixture {
    let root = std::env::temp_dir().join(format!(
        "torogao-gen-broker-contract-{test_name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("fixture root");
    std::fs::write(root.join("stub.py"), STUB_SERVER).expect("stub script");
    let work_dir = root.join("work");
    std::fs::create_dir_all(&work_dir).expect("work dir");
    let headroom_path = root.join("headroom.json");
    set_headroom(&headroom_path, 45_507, 46_068);

    let seat_port = free_port();
    let edit_port = free_port();
    let mut children = Vec::new();
    if seat_present {
        children.push(spawn_stub(&root, "seat", seat_port));
    }
    children.push(spawn_stub(&root, "edit", edit_port));
    let port = free_port();
    let comfy_url = if comfy_alive {
        format!("http://127.0.0.1:{seat_port}")
    } else {
        "http://127.0.0.1:1".to_string()
    };
    let stderr_path = root.join("broker.stderr.log");
    let stderr_file = std::fs::File::create(&stderr_path).expect("stderr log");
    let mut broker = Command::new(env!("CARGO_BIN_EXE_torogao-gen-broker"));
    broker
        .args([
            "--port",
            &port.to_string(),
            "--work-dir",
            work_dir.to_str().expect("work path"),
            "--seat-url",
            &format!("http://127.0.0.1:{seat_port}"),
            "--edit-broker-url",
            &format!("http://127.0.0.1:{edit_port}"),
            "--comfy-url",
            &comfy_url,
            "--headroom-file",
            headroom_path.to_str().expect("headroom path"),
            "--deadline-secs",
            &deadline_secs.to_string(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file));
    let broker = spawn_scrubbed(&mut broker, "broker spawns");
    children.push(broker);
    // Wait for the surface to answer, and for BOTH stubs to
    // answer too — a stub that failed to start (or is still
    // in interpreter startup under load) must not read as a
    // broker failure: the broker's worker submits to the
    // edit stub the moment a job arrives, so the fixture is
    // not up until the edit stub serves too.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let broker_up = request(port, "GET", "/health", None).is_ok();
        let seat_up = !seat_present || request(seat_port, "GET", "/health", None).is_ok();
        let edit_up = request(edit_port, "GET", "/health", None).is_ok();
        if broker_up && seat_up && edit_up {
            break;
        }
        assert!(Instant::now() < deadline, "fixture did not come up");
        std::thread::sleep(Duration::from_millis(100));
    }
    Fixture {
        children,
        port,
        root,
        headroom_path,
    }
}

fn set_headroom(path: &Path, free_mib: u64, total_mib: u64) {
    std::fs::write(
        path,
        json!({"free_mib": free_mib, "total_mib": total_mib}).to_string(),
    )
    .expect("headroom file");
}

fn log_lines(fixture: &Fixture, name: &str) -> Vec<String> {
    std::fs::read_to_string(fixture.root.join(name))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// One HTTP round trip; returns the status code and the
/// parsed JSON body.
fn request(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<(u16, Value), String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    let payload = body.map(Value::to_string).unwrap_or_default();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nhost: 127.0.0.1\r\ncontent-type: application/json\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n{payload}",
        payload.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw).map_err(|e| e.to_string())?;
    let status: u16 = raw
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("unparseable response: {raw:.100}"))?;
    let body_text = raw.split("\r\n\r\n").nth(1).unwrap_or("");
    let parsed = serde_json::from_str(body_text).map_err(|e| format!("bad json body: {e}"))?;
    Ok((status, parsed))
}

fn png(width: u32, height: u32, tag: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    bytes.extend_from_slice(&13u32.to_be_bytes());
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(tag);
    bytes
}

fn origination_body(positive: &str) -> Value {
    json!({
        "route": "origination",
        "canon_pin": PIN,
        "origination": {
            "positive": positive,
            "negative": "blurry",
            "seed": 271101,
            "width": 832,
            "height": 1216,
        },
    })
}

fn edit_body(prompt: &str) -> Value {
    json!({
        "route": "edit",
        "canon_pin": PIN,
        "edit": {
            "canvas_png_base64": base64_encode(&png(1600, 1000, b"canvas")),
            "prompt": prompt,
        },
    })
}

fn submit(port: u16, body: &Value) -> (u16, Value) {
    request(port, "POST", "/jobs", Some(body)).expect("submit round trip")
}

fn poll(port: u16, id: &str) -> Value {
    let (status, body) = request(port, "GET", &format!("/jobs/{id}"), None).expect("poll");
    assert_eq!(status, 200, "poll {id}: {body}");
    body
}

fn wait_state(port: u16, id: &str, wanted: &str, deadline_secs: u64) -> Value {
    let deadline = Instant::now() + Duration::from_secs(deadline_secs);
    loop {
        let body = poll(port, id);
        if body["state"] == wanted {
            return body;
        }
        assert!(
            Instant::now() < deadline,
            "job {id} did not reach {wanted}: {body}"
        );
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn sidecar_on_disk(fixture: &Fixture, id: &str) -> Value {
    let path = fixture.root.join(format!("work/{id}/sidecar.json"));
    let text = std::fs::read_to_string(&path).expect("sidecar written by the broker");
    serde_json::from_str(&text).expect("sidecar is json")
}

// -- The happy paths ---------------------------------------------------------

#[test]
fn health_reports_the_fronted_contract() {
    let fixture = start_fixture("health", true, 1800);
    let (status, body) = request(fixture.port, "GET", "/health", None).expect("health");
    assert_eq!(status, 200);
    assert_eq!(body["engine"], "torogao-gen-broker");
    assert_eq!(body["model_loaded"], true);
    assert_eq!(body["seat"]["model_loaded"], true);
    assert_eq!(body["edit_broker"]["model_loaded"], true);
    assert_eq!(body["headroom"]["free_mib"], 45_507);
    assert_eq!(body["headroom"]["total_mib"], 46_068);
    assert_eq!(body["queue_depth"], 0);
}

#[test]
fn an_origination_job_runs_and_writes_a_complete_sidecar() {
    let fixture = start_fixture("origination", true, 1800);
    let (status, body) = submit(fixture.port, &origination_body("a portrait of a knight"));
    assert_eq!(status, 202, "{body}");
    let id = body["id"].as_str().expect("job id").to_string();

    let done = wait_state(fixture.port, &id, "done", 20);
    assert_eq!(done["route"], "origination");
    assert_eq!(done["canon_pin"], PIN);
    assert_eq!(done["size_chosen"], json!({"width": 832, "height": 1216}));
    assert_eq!(done["delivered"], "origination");

    // The delivered frame is the stub seat's deterministic
    // frame, byte for byte.
    let expected = png(832, 1216, b"seat-frame:271101:a portrait of a knight");
    let delivered =
        base64_decode(done["image_png_base64"].as_str().expect("b64")).expect("decodes");
    assert_eq!(delivered, expected);
    let artefacts = done["artefacts"].as_array().expect("artefacts");
    assert_eq!(artefacts.len(), 1);
    assert_eq!(artefacts[0]["sha256"], sha256_hex(&expected));

    // The sidecar on disk is complete against ground truth,
    // and the poll's reported sidecar sha is the file's sha.
    let sidecar = sidecar_on_disk(&fixture, &id);
    assert_eq!(sidecar["route"], "origination");
    assert_eq!(sidecar["state"], "done");
    assert_eq!(sidecar["canon_pin"], PIN);
    assert_eq!(sidecar["positive"], "a portrait of a knight");
    assert_eq!(sidecar["negative"], "blurry");
    assert_eq!(sidecar["seed"], 271101);
    assert_eq!(sidecar["sampler"], "dpmpp_2m");
    assert_eq!(sidecar["scheduler"], "karras");
    assert_eq!(
        sidecar["size_requested"],
        json!({"width": 832, "height": 1216})
    );
    assert_eq!(
        sidecar["size_chosen"],
        json!({"width": 832, "height": 1216})
    );
    assert_eq!(sidecar["upstream_engine"], "torogao-gen");
    assert_eq!(sidecar["noise_sha256"], sha256_hex(&expected));
    assert_eq!(sidecar["artefacts"][0]["sha256"], sha256_hex(&expected));
    assert_eq!(sidecar["artefacts"][0]["bytes"], expected.len());
    let sidecar_bytes =
        std::fs::read(fixture.root.join(format!("work/{id}/sidecar.json"))).expect("sidecar bytes");
    assert_eq!(done["sidecar_sha256"], sha256_hex(&sidecar_bytes));
    assert_eq!(done["sidecar"], sidecar);

    // The uniform provenance block (generation-record/1):
    // model, workflow, seed and parameters all of record.
    let provenance = &sidecar["provenance"];
    assert_eq!(provenance["record"], "generation-record/1");
    assert_eq!(provenance["seat"], "torogao-gen-broker");
    assert_eq!(provenance["models"][0]["id"], "stub-checkpoint.safetensors");
    assert_eq!(provenance["models"][0]["role"], "checkpoint");
    assert_eq!(provenance["models"][0]["sha256"], "aa".repeat(32));
    assert_eq!(provenance["workflow"]["id"], "torogao-gen/origination");
    assert_eq!(provenance["seed"], 271101);
    assert_eq!(provenance["reproducibility"]["class"], "same_seat");
    assert!(
        provenance["reproducibility"]["residue"]
            .as_str()
            .expect("residue named")
            .contains("seeded counter stream")
    );
    assert_eq!(provenance["origin_lane"], "NTRanch");
    assert_eq!(provenance["content_label"], "nsfw");
    assert_eq!(provenance["artefacts"][0]["sha256"], sha256_hex(&expected));

    // The seat received the recipe, fully explicit.
    let submits = log_lines(&fixture, "seat-submits.log");
    assert_eq!(submits.len(), 1);
    let sent: Value = serde_json::from_str(&submits[0]).expect("seat body json");
    // The record's parameters are that exact body, and the
    // workflow hash is its hash.
    assert_eq!(provenance["parameters"], sent);
    assert_eq!(
        provenance["workflow"]["sha256"],
        sha256_hex(serde_json::to_string(&sent).expect("canonical").as_bytes())
    );
    assert_eq!(sent["width"], 832);
    assert_eq!(sent["height"], 1216);
    assert_eq!(sent["steps"], 30);
    assert_eq!(sent["sampler"], "dpmpp_2m");
    assert_eq!(sent["scheduler"], "karras");
}

#[test]
fn an_edit_job_runs_through_the_t2_broker_and_is_rehashed() {
    let fixture = start_fixture("edit", true, 1800);
    let mut body = edit_body("widen the straps, this region only");
    body["edit"]["mask"] = json!({"kind": "auto"});
    let canvas = png(1600, 1000, b"canvas");
    let (status, submitted) = submit(fixture.port, &body);
    assert_eq!(status, 202, "{submitted}");
    let id = submitted["id"].as_str().expect("job id").to_string();

    let done = wait_state(fixture.port, &id, "done", 20);
    assert_eq!(done["config"], "faithful");
    assert_eq!(done["seed"], 2701);
    assert_eq!(done["delivered"], "composited");
    let kinds: Vec<&str> = done["artefacts"]
        .as_array()
        .expect("artefacts")
        .iter()
        .map(|a| a["kind"].as_str().expect("kind"))
        .collect();
    assert_eq!(kinds, ["raw_edit", "composited", "mask_alpha"]);
    // Every reported sha is the sha of the bytes delivered
    // alongside it — the broker re-hashed them itself.
    for artefact in done["artefacts"].as_array().expect("artefacts") {
        let bytes =
            base64_decode(artefact["image_png_base64"].as_str().expect("b64")).expect("decodes");
        assert_eq!(artefact["sha256"], sha256_hex(&bytes));
    }

    let sidecar = sidecar_on_disk(&fixture, &id);
    assert_eq!(sidecar["route"], "edit");
    assert_eq!(sidecar["edit_config"], "faithful");
    assert_eq!(sidecar["seed"], 2701);
    assert_eq!(sidecar["canvas_sha256"], sha256_hex(&canvas));
    assert_eq!(
        sidecar["canvas_dimensions"],
        json!({"width": 1600, "height": 1000})
    );
    assert_eq!(sidecar["upstream_engine"], "torogao-edit-broker");
    assert_eq!(sidecar["canon_pin"], PIN);
    let provenance = &sidecar["provenance"];
    assert_eq!(provenance["record"], "generation-record/1");
    assert_eq!(provenance["workflow"]["id"], "torogao-edit-broker/edit");
    assert_eq!(provenance["seed"], 2701);
    assert_eq!(provenance["reproducibility"]["class"], "external_engine");
    assert_eq!(provenance["models"][0]["role"], "edit_config");
    assert_eq!(provenance["models"][0]["id"], "faithful");
    assert!(provenance["models"][0]["sha256"].is_null());
    assert!(
        provenance["reproducibility"]["residue"]
            .as_str()
            .expect("residue named")
            .contains("did not report weight hashes")
    );

    // The edit broker received the lane's document verbatim.
    let submits = log_lines(&fixture, "edit-submits.log");
    assert_eq!(submits.len(), 1);
    let sent: Value = serde_json::from_str(&submits[0]).expect("edit body json");
    assert_eq!(sent["prompt"], "widen the straps, this region only");
    assert_eq!(sent["mask"]["kind"], "auto");
    assert_eq!(sent["canvas_png_base64"], base64_encode(&canvas));
}

// -- Sizing: the headroom mechanism --------------------------------------------

#[test]
fn origination_downscales_to_the_largest_fitting_rung() {
    let fixture = start_fixture("downscale", true, 1800);
    // The stub seat reports its model loaded, so only the
    // activation term is charged: the full size needs
    // 8,892 + 2,048 margin = 10,940 MiB; 10,000 free admits
    // the 0.85 rung (704x1032, 6,385 + 2,048) only.
    set_headroom(&fixture.headroom_path, 10_000, 46_068);
    let (status, body) = submit(fixture.port, &origination_body("a portrait"));
    assert_eq!(status, 202, "{body}");
    let id = body["id"].as_str().expect("job id").to_string();
    let done = wait_state(fixture.port, &id, "done", 20);
    assert_eq!(
        done["size_requested"],
        json!({"width": 832, "height": 1216})
    );
    assert_eq!(done["size_chosen"], json!({"width": 704, "height": 1032}));
    let submits = log_lines(&fixture, "seat-submits.log");
    let sent: Value = serde_json::from_str(&submits[0]).expect("seat body json");
    assert_eq!(sent["width"], 704);
    assert_eq!(sent["height"], 1032);
    let sidecar = sidecar_on_disk(&fixture, &id);
    assert_eq!(
        sidecar["size_chosen"],
        json!({"width": 704, "height": 1032})
    );
}

#[test]
fn origination_refuses_by_name_when_no_rung_fits() {
    let fixture = start_fixture("no-fit", true, 1800);
    set_headroom(&fixture.headroom_path, 3_000, 46_068);
    let (status, body) = submit(fixture.port, &origination_body("a portrait"));
    assert_eq!(status, 202, "{body}");
    let id = body["id"].as_str().expect("job id").to_string();
    let errored = wait_state(fixture.port, &id, "error", 20);
    let message = errored["error"].as_str().expect("error message");
    assert!(message.contains("headroom"), "{message}");
    assert!(message.contains("refused by name"), "{message}");
    // The seat was never submitted to: no OOM, no job.
    assert!(log_lines(&fixture, "seat-submits.log").is_empty());
    let sidecar = sidecar_on_disk(&fixture, &id);
    assert_eq!(sidecar["state"], "error");
    assert!(
        sidecar["error"]
            .as_str()
            .expect("sidecar error")
            .contains("headroom")
    );
}

#[test]
fn an_edit_that_does_not_fit_is_refused_by_name_at_run_time() {
    // ComfyUI is NOT resident in this fixture, so the edit
    // pays the route's base load: 17,408 + 7,031 activation
    // + 2,048 margin > 10,000 free.
    let fixture = start_fixture("edit-no-fit", false, 1800);
    set_headroom(&fixture.headroom_path, 10_000, 46_068);
    let (status, body) = submit(fixture.port, &edit_body("widen the straps"));
    assert_eq!(status, 202, "{body}");
    let id = body["id"].as_str().expect("job id").to_string();
    let errored = wait_state(fixture.port, &id, "error", 20);
    let message = errored["error"].as_str().expect("error message");
    assert!(message.contains("headroom"), "{message}");
    assert!(message.contains("refused by name"), "{message}");
    assert!(log_lines(&fixture, "edit-submits.log").is_empty());
}

#[test]
fn a_job_that_can_never_fit_is_refused_at_submit() {
    let fixture = start_fixture("never-fit", true, 1800);
    // A card of 8,192 MiB total: an 832x1216 origination
    // needs 17,596 MiB cold. Refused at submit, by name.
    set_headroom(&fixture.headroom_path, 8_192, 8_192);
    let (status, refused) = submit(fixture.port, &origination_body("a portrait"));
    assert_eq!(status, 400, "{refused}");
    let message = refused["error"].as_str().expect("error");
    assert!(message.contains("can never fit"), "{message}");
    let (_, jobs) = request(fixture.port, "GET", "/jobs", None).expect("jobs");
    assert_eq!(jobs["counts"], json!({}));
    assert!(log_lines(&fixture, "seat-submits.log").is_empty());
}

// -- FIFO and cancel -------------------------------------------------------------

#[test]
fn jobs_run_fifo_across_routes() {
    let fixture = start_fixture("fifo", true, 1800);
    let (_, first) = submit(fixture.port, &origination_body("LONG first"));
    let first_id = first["id"].as_str().expect("id").to_string();
    let (_, second) = submit(fixture.port, &edit_body("fast second"));
    let second_id = second["id"].as_str().expect("id").to_string();

    wait_state(fixture.port, &first_id, "running", 15);
    let second_poll = poll(fixture.port, &second_id);
    assert_eq!(second_poll["state"], "queued");
    assert_eq!(second_poll["queue_position"], 0);
    // The edit broker has received nothing while the
    // origination holds the worker.
    assert!(log_lines(&fixture, "edit-submits.log").is_empty());

    let (status, _) = request(
        fixture.port,
        "POST",
        &format!("/jobs/{first_id}/interrupt"),
        None,
    )
    .expect("interrupt first");
    assert_eq!(status, 200);
    wait_state(fixture.port, &first_id, "cancelled", 15);
    wait_state(fixture.port, &second_id, "done", 20);
    assert_eq!(log_lines(&fixture, "edit-submits.log").len(), 1);
}

#[test]
fn a_cancelled_queued_job_never_runs() {
    let fixture = start_fixture("cancel-queued", true, 1800);
    let (_, first) = submit(fixture.port, &origination_body("LONG first"));
    let first_id = first["id"].as_str().expect("id").to_string();
    let (_, second) = submit(fixture.port, &origination_body("queued second"));
    let second_id = second["id"].as_str().expect("id").to_string();
    wait_state(fixture.port, &first_id, "running", 15);

    let (status, _) = request(
        fixture.port,
        "POST",
        &format!("/jobs/{second_id}/interrupt"),
        None,
    )
    .expect("interrupt queued");
    assert_eq!(status, 200);
    let (status, _) = request(
        fixture.port,
        "POST",
        &format!("/jobs/{first_id}/interrupt"),
        None,
    )
    .expect("interrupt running");
    assert_eq!(status, 200);
    wait_state(fixture.port, &first_id, "cancelled", 15);
    wait_state(fixture.port, &second_id, "cancelled", 15);
    std::thread::sleep(Duration::from_millis(600));
    // Only the first job ever reached the seat.
    assert_eq!(log_lines(&fixture, "seat-submits.log").len(), 1);
}

#[test]
fn a_cancelled_running_edit_is_interrupted_upstream() {
    let fixture = start_fixture("cancel-edit", true, 1800);
    let (_, submitted) = submit(fixture.port, &edit_body("LONG edit"));
    let id = submitted["id"].as_str().expect("id").to_string();
    wait_state(fixture.port, &id, "running", 15);
    // Wait until the edit broker actually holds the job.
    let deadline = Instant::now() + Duration::from_secs(15);
    while log_lines(&fixture, "edit-submits.log").is_empty() {
        assert!(Instant::now() < deadline, "edit never submitted upstream");
        std::thread::sleep(Duration::from_millis(100));
    }
    let (status, _) =
        request(fixture.port, "POST", &format!("/jobs/{id}/interrupt"), None).expect("interrupt");
    assert_eq!(status, 200);
    wait_state(fixture.port, &id, "cancelled", 15);
    assert_eq!(log_lines(&fixture, "edit-interrupts.log").len(), 1);
    let sidecar = sidecar_on_disk(&fixture, &id);
    assert_eq!(sidecar["state"], "cancelled");
}

#[test]
fn the_deadline_errors_a_long_job_and_interrupts_the_seat() {
    let fixture = start_fixture("deadline", true, 3);
    let (_, submitted) = submit(fixture.port, &origination_body("LONG deadline"));
    let id = submitted["id"].as_str().expect("id").to_string();
    let errored = wait_state(fixture.port, &id, "error", 30);
    let message = errored["error"].as_str().expect("error message");
    assert!(message.contains("deadline"), "{message}");
    assert_eq!(log_lines(&fixture, "seat-interrupts.log").len(), 1);
}

// -- Upstream failures -------------------------------------------------------------

#[test]
fn a_seat_that_loses_the_job_fails_it_by_name() {
    let fixture = start_fixture("drop", true, 1800);
    let (_, submitted) = submit(fixture.port, &origination_body("DROP this one"));
    let id = submitted["id"].as_str().expect("id").to_string();
    let errored = wait_state(fixture.port, &id, "error", 20);
    let message = errored["error"].as_str().expect("error message");
    assert!(message.contains("no longer knows"), "{message}");
}

#[test]
fn an_unreachable_seat_fails_the_job_by_name() {
    let fixture = start_fixture_with_seat("no-seat", true, 1800, false);
    let (_, submitted) = submit(fixture.port, &origination_body("a portrait"));
    let id = submitted["id"].as_str().expect("id").to_string();
    let errored = wait_state(fixture.port, &id, "error", 20);
    let message = errored["error"].as_str().expect("error message");
    assert!(message.contains("unreachable"), "{message}");
}

#[test]
fn a_seat_failure_surfaces_as_an_error_state() {
    let fixture = start_fixture("seat-fail", true, 1800);
    let (_, submitted) = submit(fixture.port, &origination_body("FAIL this one"));
    let id = submitted["id"].as_str().expect("id").to_string();
    let errored = wait_state(fixture.port, &id, "error", 20);
    let message = errored["error"].as_str().expect("error message");
    assert!(message.contains("stub seat failure"), "{message}");
}

// -- Refusals and verification controls ----------------------------------------------

#[test]
fn an_edit_artefact_with_a_wrong_upstream_sha_fails_the_job() {
    let fixture = start_fixture("badsha", true, 1800);
    let (_, submitted) = submit(fixture.port, &edit_body("BADSHA widen the straps"));
    let id = submitted["id"].as_str().expect("id").to_string();
    let errored = wait_state(fixture.port, &id, "error", 20);
    let message = errored["error"].as_str().expect("error message");
    assert!(message.contains("sha mismatch"), "{message}");
    assert!(message.contains("delivered nothing"), "{message}");
    // Nothing was delivered under the borrowed hash.
    assert!(errored["artefacts"].is_null());
    let sidecar = sidecar_on_disk(&fixture, &id);
    assert_eq!(sidecar["state"], "error");
    assert_eq!(sidecar["artefacts"], json!([]));
}

#[test]
fn omni_through_the_gen_broker_is_refused_and_creates_nothing() {
    let fixture = start_fixture("omni", true, 1800);
    let mut body = edit_body("widen the straps");
    body["edit"]["config"] = json!("omni");
    let (status, refused) = submit(fixture.port, &body);
    assert_eq!(status, 400, "{refused}");
    let message = refused["error"].as_str().expect("error");
    assert!(message.contains("not offered"), "{message}");
    assert!(message.contains("re-composes"), "{message}");
    let (_, jobs) = request(fixture.port, "GET", "/jobs", None).expect("jobs");
    assert_eq!(jobs["counts"], json!({}));
    assert!(log_lines(&fixture, "edit-submits.log").is_empty());
}

#[test]
fn malformed_submissions_are_refused() {
    let fixture = start_fixture("malformed", true, 1800);
    // Unknown top-level field.
    let mut body = origination_body("a portrait");
    body["priority"] = json!(1);
    let (status, _) = submit(fixture.port, &body);
    assert_eq!(status, 400);
    // Missing canon pin.
    let mut body = origination_body("a portrait");
    body.as_object_mut().unwrap().remove("canon_pin");
    let (status, refused) = submit(fixture.port, &body);
    assert_eq!(status, 400);
    assert!(
        refused["error"]
            .as_str()
            .expect("error")
            .contains("canon_pin"),
        "{refused}"
    );
    // Unknown route.
    let mut body = origination_body("a portrait");
    body["route"] = json!("video");
    let (status, _) = submit(fixture.port, &body);
    assert_eq!(status, 400);
    // Not JSON at all.
    let mut stream = TcpStream::connect(("127.0.0.1", fixture.port)).expect("connect");
    stream
        .write_all(b"POST /jobs HTTP/1.1\r\nhost: x\r\ncontent-length: 4\r\n\r\nnope")
        .expect("write");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read");
    assert!(raw.starts_with("HTTP/1.1 400"), "{raw:.60}");
}

#[test]
fn unknown_jobs_are_not_found() {
    let fixture = start_fixture("unknown", true, 1800);
    let (status, _) = request(fixture.port, "GET", "/jobs/job-99", None).expect("poll");
    assert_eq!(status, 404);
    let (status, _) =
        request(fixture.port, "POST", "/jobs/job-99/interrupt", None).expect("interrupt");
    assert_eq!(status, 404);
}

// -- The comfy route (M2) ------------------------------------------------------
//
// The driver runs against a stub ComfyUI (the C1 HTTP shape:
// /system_stats, /prompt, /history/<id>, /view) with custody
// external — the same stub-backend discipline as the driver's
// own conformance harness, one level up. The registry fixture
// is a one-workflow registry built in the test; approvals are
// the driver's standing-approval list, as a JSON file.

const COMFY_STUB: &str = r#"
import json, os, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

def shed_inherited_fds():
    # See STUB_SERVER: a daemon-shaped fixture child sheds
    # its launcher's descriptors at startup.
    try:
        names = os.listdir("/proc/self/fd")
    except OSError:
        return
    for name in names:
        try:
            fd = int(name)
        except ValueError:
            continue
        if fd > 2:
            try:
                os.close(fd)
            except OSError:
                pass

shed_inherited_fds()

PORT = int(sys.argv[1])
OUT = b"comfy-stub-output-bytes"

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, code, data, ctype="application/json"):
        self.send_response(code)
        self.send_header("content-type", ctype)
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/system_stats":
            self.reply(200, json.dumps({"system": {"os": "stub"}}).encode())
            return
        if self.path.startswith("/history/"):
            pid = self.path[len("/history/"):]
            body = {pid: {"status": {"status_str": "success", "completed": True},
                          "outputs": {"2": {"images": [{"filename": "stub_00001_.png",
                                                         "subfolder": "",
                                                         "type": "output"}]}}}}
            self.reply(200, json.dumps(body).encode())
            return
        if self.path.startswith("/view"):
            self.reply(200, OUT, "application/octet-stream")
            return
        self.reply(404, json.dumps({"error": "not found"}).encode())

    def do_POST(self):
        if self.path == "/prompt":
            n = int(self.headers.get("content-length") or 0)
            self.rfile.read(n)
            self.reply(200, json.dumps({"prompt_id": "stub-prompt-1",
                                        "number": 1, "node_errors": {}}).encode())
            return
        self.reply(404, json.dumps({"error": "not found"}).encode())

ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
"#;

const COMFY_OUTPUT: &[u8] = b"comfy-stub-output-bytes";

/// Build the one-workflow registry fixture; returns the
/// registry dir, the graph hash, and the artefact/canvas
/// paths with their hashes.
fn write_comfy_registry(root: &Path) -> (PathBuf, String, PathBuf, String, PathBuf, String) {
    let registry = root.join("registry");
    let wf = registry.join("stub-stills");
    std::fs::create_dir_all(&wf).expect("workflow dir");
    let graph = json!({
        "1": {"class_type": "LoadImage", "inputs": {"image": "canvas.png"}},
        "2": {"class_type": "SaveImage", "inputs": {"filename_prefix": "stub", "images": ["1", 0]}}
    });
    let graph_bytes = torogao_comfy::canonical_bytes(&graph);
    let graph_hash = torogao_comfy::sha256_hex(&graph_bytes);
    std::fs::write(wf.join("graph.json"), &graph_bytes).expect("graph");
    let artefact = root.join("stub-model.safetensors");
    std::fs::write(&artefact, b"fixture model bytes").expect("artefact");
    let artefact_sha = torogao_comfy::sha256_hex(b"fixture model bytes");
    let canvas = root.join("canvas.png");
    std::fs::write(&canvas, b"fixture canvas bytes").expect("canvas");
    let canvas_sha = torogao_comfy::sha256_hex(b"fixture canvas bytes");
    std::fs::write(
        wf.join("workflow.toml"),
        format!(
            "name = \"stub-stills\"\nversion = \"1\"\nlane = \"nsfw\"\n\
             class = \"production\"\ngraph = \"graph.json\"\n\
             graph_sha256 = \"{graph_hash}\"\nrequires_canvas = true\n\n\
             [[parameters]]\nname = \"canvas\"\nnode = \"1\"\ninput = \"image\"\n\
             kind = \"canvas\"\nrequired = true\n\n\
             [[parameters]]\nname = \"filename_prefix\"\nnode = \"2\"\n\
             input = \"filename_prefix\"\nkind = \"string\"\nrequired = true\n\n\
             [[artefacts]]\nrole = \"checkpoint\"\nfile = \"stub-model.safetensors\"\n\
             sha256 = \"{artefact_sha}\"\nbytes = {}\npath = {:?}\n",
            b"fixture model bytes".len(),
            artefact.to_string_lossy(),
        ),
    )
    .expect("workflow.toml");
    std::fs::write(wf.join("nodes.toml"), "core_only = true\n").expect("nodes.toml");
    let allowlist =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../workflows/comfy/tools/allowlist.toml");
    std::fs::create_dir_all(registry.join("tools")).expect("tools dir");
    std::fs::copy(&allowlist, registry.join("tools/allowlist.toml")).expect("allowlist copy");
    std::fs::write(
        registry.join("REGISTRY.toml"),
        format!(
            "[registry]\nversion = \"1\"\n\n[[workflow]]\nname = \"stub-stills\"\n\
             version = \"1\"\nclass = \"production\"\ndir = \"stub-stills\"\n\
             graph = \"graph.json\"\ngraph_sha256 = \"{graph_hash}\"\n"
        ),
    )
    .expect("REGISTRY.toml");
    (
        registry,
        graph_hash,
        artefact,
        artefact_sha,
        canvas,
        canvas_sha,
    )
}

fn start_comfy_fixture(test_name: &str, approvals_json: &str) -> (Fixture, String) {
    let root = std::env::temp_dir().join(format!(
        "torogao-gen-broker-contract-{test_name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("fixture root");
    std::fs::write(root.join("stub.py"), STUB_SERVER).expect("stub script");
    std::fs::write(root.join("comfy_stub.py"), COMFY_STUB).expect("comfy stub script");
    let work_dir = root.join("work");
    std::fs::create_dir_all(&work_dir).expect("work dir");
    let headroom_path = root.join("headroom.json");
    set_headroom(&headroom_path, 45_507, 46_068);
    let (registry, graph_hash, ..) = write_comfy_registry(&root);
    let records = root.join("c1-records");
    let approvals = root.join("approvals.json");
    // "{HASH}" in the approvals text stands for the fixture's
    // graph hash, known only once the registry is built.
    let approvals_text = approvals_json.replace("{HASH}", &graph_hash);
    std::fs::write(&approvals, approvals_text).expect("approvals file");

    let seat_port = free_port();
    let edit_port = free_port();
    let comfy_port = free_port();
    let mut children = Vec::new();
    children.push(spawn_stub(&root, "seat", seat_port));
    children.push(spawn_stub(&root, "edit", edit_port));
    let comfy_stub = spawn_scrubbed(
        Command::new("python3")
            .args([
                root.join("comfy_stub.py")
                    .to_str()
                    .expect("comfy stub path"),
                &comfy_port.to_string(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
        "comfy stub spawns",
    );
    children.push(comfy_stub);
    let port = free_port();
    let stderr_path = root.join("broker.stderr.log");
    let stderr_file = std::fs::File::create(&stderr_path).expect("stderr log");
    let mut broker = Command::new(env!("CARGO_BIN_EXE_torogao-gen-broker"));
    broker
        .args([
            "--port",
            &port.to_string(),
            "--work-dir",
            work_dir.to_str().expect("work path"),
            "--seat-url",
            &format!("http://127.0.0.1:{seat_port}"),
            "--edit-broker-url",
            &format!("http://127.0.0.1:{edit_port}"),
            "--comfy-url",
            &format!("http://127.0.0.1:{comfy_port}"),
            "--headroom-file",
            headroom_path.to_str().expect("headroom path"),
            "--deadline-secs",
            "1800",
            "--comfy-registry",
            registry.to_str().expect("registry path"),
            "--comfy-records",
            records.to_str().expect("records path"),
            "--comfy-approvals",
            approvals.to_str().expect("approvals path"),
            "--comfy-external",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file));
    let broker = spawn_scrubbed(&mut broker, "broker spawns");
    children.push(broker);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let broker_up = request(port, "GET", "/health", None).is_ok();
        let seat_up = request(seat_port, "GET", "/health", None).is_ok();
        let edit_up = request(edit_port, "GET", "/health", None).is_ok();
        // The comfy stub must be serving too: the driver
        // probes /system_stats the moment a job executes,
        // and a still-starting stub reads as an unreachable
        // backend — a fixture race, not a broker failure.
        let comfy_up = request(comfy_port, "GET", "/system_stats", None).is_ok();
        if broker_up && seat_up && edit_up && comfy_up {
            break;
        }
        assert!(Instant::now() < deadline, "comfy fixture did not come up");
        std::thread::sleep(Duration::from_millis(100));
    }
    (
        Fixture {
            children,
            port,
            root,
            headroom_path,
        },
        graph_hash,
    )
}

fn comfy_body(graph_hash: &str, artefact_sha: &str, canvas: &Path, canvas_sha: &str) -> Value {
    json!({
        "route": "comfy",
        "canon_pin": PIN,
        "comfy": {
            "workflow": graph_hash,
            "lane": "nsfw",
            "requester": "contract-test",
            "canon_pin": PIN,
            "idempotency_key": "contract-comfy-1",
            "seeds": [7],
            "round_budget": 2,
            "parameters": {
                "canvas": {"sha256": canvas_sha, "path": canvas.to_string_lossy()},
                "filename_prefix": "contract"
            },
            "models": [{
                "sha256": artefact_sha,
                "role": "checkpoint",
                "source": "contract-fixture"
            }]
        }
    })
}

fn comfy_fixture_parts(fixture: &Fixture) -> (PathBuf, String, PathBuf, String) {
    // Rebuild the hashes from the fixture's own files: the
    // registry builder is deterministic, so a second call
    // into a scratch root reproduces the same graph hash;
    // the artefact/canvas paths are the fixture's own.
    let artefact = fixture.root.join("stub-model.safetensors");
    let artefact_sha = torogao_comfy::sha256_hex(b"fixture model bytes");
    let canvas = fixture.root.join("canvas.png");
    let canvas_sha = torogao_comfy::sha256_hex(b"fixture canvas bytes");
    (artefact, artefact_sha, canvas, canvas_sha)
}

#[test]
fn a_comfy_job_runs_through_the_driver_and_records() {
    let approvals = json!([{
        "approver": "owner",
        "requester": "contract-test",
        "workflow_hashes": ["{HASH}"],
        "expires_unix": 4_102_444_800u64
    }])
    .to_string();
    let (fixture, graph_hash) = start_comfy_fixture("comfy-happy", &approvals);
    let (_artefact, artefact_sha, canvas, canvas_sha) = comfy_fixture_parts(&fixture);
    let (status, submitted) = submit(
        fixture.port,
        &comfy_body(&graph_hash, &artefact_sha, &canvas, &canvas_sha),
    );
    assert_eq!(status, 202, "{submitted}");
    let id = submitted["id"].as_str().expect("job id").to_string();
    let done = wait_state(fixture.port, &id, "done", 30);
    assert_eq!(done["route"], "comfy");
    let job_hash = done["comfy_job_hash"].as_str().expect("comfy job hash");
    assert_eq!(job_hash.len(), 64);
    let artefact_b64 = done["artefacts"][0]["image_png_base64"]
        .as_str()
        .expect("artefact bytes");
    assert_eq!(
        base64_decode(artefact_b64).expect("base64"),
        COMFY_OUTPUT,
        "the delivered artefact is the stub's frozen output"
    );
    let sidecar = sidecar_on_disk(&fixture, &id);
    assert_eq!(sidecar["route"], "comfy");
    assert_eq!(sidecar["comfy_job_hash"], job_hash);
    assert_eq!(sidecar["upstream_engine"], "torogao-comfy");
    // The C1 record stands on disk, in the lane's storage,
    // at its terminal state.
    let record_path = fixture
        .root
        .join(format!("c1-records/nsfw/{job_hash}/record.json"));
    let record_text = std::fs::read_to_string(&record_path).expect("C1 record written");
    assert!(
        record_text.contains("\"state\": \"recorded\""),
        "C1 record is recorded: {record_text:.200}"
    );
}

#[test]
fn a_comfy_job_naming_an_unregistered_workflow_fails_by_name() {
    let (fixture, _hash) = start_comfy_fixture("comfy-unregistered", "[]");
    let (_artefact, artefact_sha, canvas, canvas_sha) = comfy_fixture_parts(&fixture);
    let unknown = "f".repeat(64);
    let (status, submitted) = submit(
        fixture.port,
        &comfy_body(&unknown, &artefact_sha, &canvas, &canvas_sha),
    );
    assert_eq!(status, 202, "{submitted}");
    let id = submitted["id"].as_str().expect("job id").to_string();
    let errored = wait_state(fixture.port, &id, "error", 30);
    let message = errored["error"].as_str().unwrap_or("");
    assert!(
        message.contains("unregistered_workflow"),
        "fails by name: {message}"
    );
}

#[test]
fn a_comfy_declaration_without_an_idempotency_key_is_refused_at_submit() {
    let (fixture, graph_hash) = start_comfy_fixture("comfy-nokey", "[]");
    let (_artefact, artefact_sha, canvas, canvas_sha) = comfy_fixture_parts(&fixture);
    let mut body = comfy_body(&graph_hash, &artefact_sha, &canvas, &canvas_sha);
    body["comfy"]
        .as_object_mut()
        .expect("comfy object")
        .remove("idempotency_key");
    let (status, refused) = submit(fixture.port, &body);
    assert_eq!(status, 400, "{refused}");
    let message = refused["error"].as_str().unwrap_or("");
    assert!(message.contains("idempotency_key"), "{message}");
}

#[test]
fn a_comfy_job_without_a_standing_approval_fails_by_name() {
    let (fixture, graph_hash) = start_comfy_fixture("comfy-unapproved", "[]");
    let (_artefact, artefact_sha, canvas, canvas_sha) = comfy_fixture_parts(&fixture);
    let (status, submitted) = submit(
        fixture.port,
        &comfy_body(&graph_hash, &artefact_sha, &canvas, &canvas_sha),
    );
    assert_eq!(status, 202, "{submitted}");
    let id = submitted["id"].as_str().expect("job id").to_string();
    let errored = wait_state(fixture.port, &id, "error", 30);
    let message = errored["error"].as_str().unwrap_or("");
    assert!(
        message.contains("unapproved_execution"),
        "fails by name: {message}"
    );
}

// -- Descriptor hygiene ---------------------------------------------------------
//
// Regression for the 2026-12-07 incident (T8 record §4): no
// fixture child — broker or stub — may hold a descriptor its
// launcher held. The plant is a descriptor with FD_CLOEXEC
// cleared, the state flock(1) leaves its lock descriptor in.

#[test]
fn fixture_children_do_not_inherit_held_descriptors() {
    let dir = scratch_dir("fdplant");
    let plant_path = dir.join("plant.bin");
    std::fs::write(&plant_path, b"plant").expect("plant file");
    let probe_path = dir.join("probe.py");
    std::fs::write(&probe_path, FD_PROBE).expect("probe script");
    let verdict_path = dir.join("verdict.txt");
    // Positive control, self-contained: a driver that opens
    // the plant, marks it inheritable, and execs the probe
    // must report YES — otherwise a clean fixture census
    // below would prove nothing.
    let mut control = Command::new("python3")
        .args([
            "-c",
            FD_DRIVER,
            probe_path.to_str().expect("probe path"),
            verdict_path.to_str().expect("verdict path"),
            plant_path.to_str().expect("plant path"),
        ])
        .spawn()
        .expect("control spawns");
    control.wait().expect("control exits");
    assert_eq!(
        std::fs::read_to_string(&verdict_path).expect("verdict"),
        "YES",
        "positive control: the probe must see an inheritable descriptor"
    );
    let _plant = plant_inheritable_fd(&plant_path);
    let fixture = start_fixture("fdhygiene", true, 1800);
    for child in &fixture.children {
        assert!(
            !fd_points_at(child.id(), &plant_path),
            "fixture child {} inherited the planted descriptor",
            child.id()
        );
    }
    drop(fixture);
    let _ = std::fs::remove_dir_all(&dir);
}
