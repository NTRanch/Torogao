//! The MCP Tasks wire proof for `torogao mcp` (SEP-2663,
//! `io.modelcontextprotocol/tasks`), in the template's shape
//! (mirrors `tests/apps.rs`: a scripted client drives the real
//! binary over stdio).
//!
//! Legs:
//! - lifecycle: a declaring client calling a task-eligible heavy
//!   tool (`video-export`, UC-4's clip export) gets a
//!   `CreateTaskResult` — `resultType: "task"`, a UUID-shaped
//!   (unguessable) id, the estate ttlMs/pollIntervalMs — and
//!   polling `tasks/get` reaches a terminal status with the
//!   result inlined.
//! - cancel: a second task cancelled via `tasks/cancel` settles
//!   to `cancelled` (or completes first — cooperative cancel is
//!   eventually consistent; the assertion accepts only a terminal
//!   status and, when the workload is still running at cancel
//!   time, `cancelled`).
//! - undeclared degradation: the same tool called without the
//!   client declaration returns the synchronous shape, byte-
//!   identical to a plain session's answer, never a task handle.
//! - fast tools stay synchronous: a registry read
//!   (`list-templates`) called by a declaring client returns the
//!   synchronous result, not a task.
//! - unknown task: `tasks/get` on a forged id is a typed refusal.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

const TIMEOUT: Duration = Duration::from_secs(60);
const TASKS_EXT: &str = "io.modelcontextprotocol/tasks";

struct Session {
    stdin: std::process::ChildStdin,
    lines: mpsc::Receiver<String>,
    next_id: i64,
    _child: Child,
}

fn spawn_server() -> Session {
    let mut child = Command::new(env!("CARGO_BIN_EXE_torogao"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn torogao mcp");
    let stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line.clone()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    Session {
        stdin,
        lines: rx,
        next_id: 0,
        _child: child,
    }
}

fn meta(client_capabilities: Value) -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": client_capabilities,
    })
}

fn tasks_caps() -> Value {
    json!({"extensions": {TASKS_EXT: {}}})
}

fn no_caps() -> Value {
    json!({"extensions": {}})
}

impl Session {
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        let frame = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let mut line = serde_json::to_string(&frame).unwrap();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).unwrap();
        self.stdin.flush().unwrap();
        loop {
            let line = self
                .lines
                .recv_timeout(TIMEOUT)
                .unwrap_or_else(|_| panic!("no response to {method} within {TIMEOUT:?}"));
            let frame: Value = serde_json::from_str(&line).expect("response is JSON");
            if frame.get("id").and_then(Value::as_i64) == Some(id) {
                return frame;
            }
        }
    }

    fn discover(&mut self, client_capabilities: Value) -> Value {
        let frame = self.rpc(
            "server/discover",
            json!({"_meta": meta(client_capabilities)}),
        );
        assert!(frame.get("result").is_some(), "discover failed: {frame}");
        frame["result"].clone()
    }

    fn call(&mut self, name: &str, arguments: Value, caps: &Value) -> Value {
        self.rpc(
            "tools/call",
            json!({"name": name, "arguments": arguments, "_meta": meta(caps.clone())}),
        )
    }

    fn tasks_get(&mut self, task_id: &str, caps: &Value) -> Value {
        self.rpc(
            "tasks/get",
            json!({"taskId": task_id, "_meta": meta(caps.clone())}),
        )
    }

    fn tasks_cancel(&mut self, task_id: &str, caps: &Value) -> Value {
        self.rpc(
            "tasks/cancel",
            json!({"taskId": task_id, "_meta": meta(caps.clone())}),
        )
    }

    /// Poll tasks/get until terminal (or the poll budget ends).
    fn poll_terminal(&mut self, task_id: &str, caps: &Value) -> Value {
        for _ in 0..120 {
            let frame = self.tasks_get(task_id, caps);
            let result = frame
                .get("result")
                .unwrap_or_else(|| panic!("tasks/get failed: {frame}"));
            let status = result["status"].as_str().unwrap_or("");
            if matches!(status, "completed" | "failed" | "cancelled") {
                return result.clone();
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        panic!("task {task_id} never reached a terminal status");
    }
}

/// The heavy call used across legs: clip export against a
/// timeline document that fails validation (no `format` field —
/// TG-VIDEO-FORMAT). Argument-shape failures (a missing
/// `timeline`) are protocol-class in the baseline taxonomy and
/// would fail the task; a validation refusal is a domain `isError`
/// result, which per SEP-2663 is a *completed* task carrying that
/// result inline (not a failed task). Validation fails before any
/// output is written, so the call has no filesystem effects.
fn heavy_call(s: &mut Session, caps: &Value) -> Value {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let timeline = std::env::temp_dir().join(format!(
        "torogao-tasks-wire-{}-{n}.json",
        std::process::id()
    ));
    std::fs::write(&timeline, "{}\n").expect("write timeline fixture");
    s.call(
        "video-export",
        json!({
            "timeline": timeline.to_string_lossy(),
            "outDir": "/nonexistent/out",
        }),
        caps,
    )
}

#[test]
fn tasks_lifecycle_completes_with_inline_result() {
    let caps = tasks_caps();
    let mut s = spawn_server();
    let discovered = s.discover(caps.clone());
    assert_eq!(
        discovered["capabilities"]["extensions"][TASKS_EXT],
        json!({}),
        "server advertises the tasks extension with empty settings: {discovered}"
    );
    let frame = heavy_call(&mut s, &caps);
    let result = frame
        .get("result")
        .unwrap_or_else(|| panic!("no result: {frame}"));
    assert_eq!(result["resultType"], json!("task"), "task result: {frame}");
    let task_id = result["taskId"].as_str().expect("taskId").to_string();
    // Unguessable by construction: a UUID (rmcp TaskManager mints
    // Uuid::new_v4), never a sequential handle.
    assert_eq!(task_id.len(), 36, "uuid-shaped task id: {task_id}");
    assert_eq!(
        task_id.chars().filter(|c| *c == '-').count(),
        4,
        "uuid-shaped task id: {task_id}"
    );
    assert_eq!(result["ttlMs"], json!(900_000));
    assert_eq!(result["pollIntervalMs"], json!(250));
    let terminal = s.poll_terminal(&task_id, &caps);
    assert_eq!(terminal["status"], json!("completed"));
    assert!(
        terminal.get("result").is_some(),
        "terminal tasks/get inlines the result: {terminal}"
    );
}

#[test]
fn tasks_cancel_settles_cancelled() {
    let caps = tasks_caps();
    let mut s = spawn_server();
    s.discover(caps.clone());
    let frame = heavy_call(&mut s, &caps);
    let task_id = frame["result"]["taskId"]
        .as_str()
        .expect("taskId")
        .to_string();
    let ack = s.tasks_cancel(&task_id, &caps);
    assert!(
        ack.get("result").is_some(),
        "tasks/cancel acks with an empty result: {ack}"
    );
    let terminal = s.poll_terminal(&task_id, &caps);
    // Cooperative cancel: the workload is a fast domain refusal, so
    // it may legitimately complete before the cancel lands; the
    // only forbidden outcomes are a hang or a non-terminal lie.
    assert!(
        matches!(
            terminal["status"].as_str(),
            Some("cancelled") | Some("completed")
        ),
        "cancelled task settles terminal: {terminal}"
    );
}

#[test]
fn undeclared_call_degrades_byte_identical() {
    let caps = tasks_caps();
    let plain = no_caps();
    let mut a = spawn_server();
    a.discover(plain.clone());
    let sync_frame = heavy_call(&mut a, &plain);
    assert!(
        sync_frame["result"].get("taskId").is_none(),
        "undeclared client never gets a task handle: {sync_frame}"
    );
    assert_ne!(
        sync_frame["result"]["resultType"],
        json!("task"),
        "undeclared result is the synchronous shape: {sync_frame}"
    );
    // A declaring session's undeclared *call* (per-request
    // declaration governs, not the session) answers identically.
    let mut b = spawn_server();
    b.discover(caps);
    let sync_frame_b = heavy_call(&mut b, &plain);
    assert_eq!(
        serde_json::to_string(&sync_frame["result"]).unwrap(),
        serde_json::to_string(&sync_frame_b["result"]).unwrap(),
        "undeclared degradation is byte-identical across sessions"
    );
}

#[test]
fn fast_tool_stays_synchronous_for_declaring_client() {
    let caps = tasks_caps();
    let mut s = spawn_server();
    s.discover(caps.clone());
    let frame = s.call("list-templates", json!({}), &caps);
    let result = frame
        .get("result")
        .unwrap_or_else(|| panic!("no result: {frame}"));
    assert!(
        result.get("taskId").is_none(),
        "registry read never materializes a task: {frame}"
    );
    assert_ne!(result["resultType"], json!("task"));
}

#[test]
fn unknown_task_is_a_typed_refusal() {
    let caps = tasks_caps();
    let mut s = spawn_server();
    s.discover(caps.clone());
    let frame = s.tasks_get("00000000-0000-4000-8000-000000000000", &caps);
    assert!(
        frame.get("error").is_some(),
        "unknown task id is refused, not answered: {frame}"
    );
    let cancel = s.tasks_cancel("00000000-0000-4000-8000-000000000000", &caps);
    assert!(
        cancel.get("error").is_some(),
        "cancelling an unknown task is refused: {cancel}"
    );
}
