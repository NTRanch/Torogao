//! The backend seam (C1 §9.3: the contract is
//! backend-shaped, not vendor-shaped). The driver talks to
//! ComfyUI only through this trait: submit a bound graph,
//! poll its history, fetch retained outputs as bytes.
//!
//! Two implementations: [`StubBackend`], the scripted
//! in-memory double the conformance harness gates against
//! (the T2 stub-driver pattern), and [`HttpBackend`], a
//! minimal loopback HTTP/1.1 client for the real ComfyUI
//! (`POST /prompt`, `GET /history/<id>`, `GET /view`).

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use serde_json::Value;

use crate::{OUTPUT_BYTES_MAX, sha256_file};

/// One output file a completed backend job retained.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFile {
    /// The engine-side file name (display metadata; the
    /// record's hash is the identity).
    pub filename: String,
    /// The engine-side subfolder (may be empty).
    pub subfolder: String,
    /// The history outputs key it arrived under (`images`,
    /// `gifs`, `3d_files`, …) — recorded as the output kind.
    pub kind: String,
}

/// A backend job's terminal status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendStatus {
    /// The job completed; outputs are retained.
    Completed,
    /// The job failed at the backend; the message is the
    /// backend's own words, bounded.
    Failed(String),
}

/// A completed-or-failed backend job, from its history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    /// Terminal status.
    pub status: BackendStatus,
    /// Retained output files (empty until completion).
    pub outputs: Vec<OutputFile>,
}

/// A backend transport failure. `unreachable` distinguishes
/// "the backend is not there" (C1's `backend_unreachable`,
/// a recoverable failure) from a protocol surprise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendError {
    /// The bounded failure message.
    pub message: String,
    /// Whether this was a reachability failure.
    pub unreachable: bool,
}

impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for BackendError {}

fn unreachable(message: impl Into<String>) -> BackendError {
    BackendError {
        message: message.into(),
        unreachable: true,
    }
}

fn protocol(message: impl Into<String>) -> BackendError {
    BackendError {
        message: message.into(),
        unreachable: false,
    }
}

/// The driver's backend contract. All methods are bounded:
/// submissions are one graph, polls are one history read,
/// output fetches stream to disk under
/// [`OUTPUT_BYTES_MAX`].
pub trait Backend {
    /// Whether the backend answers at all right now.
    fn reachable(&mut self) -> bool;

    /// Submit a bound graph; returns the backend's own
    /// prompt id.
    fn submit(&mut self, graph: &Value, client_id: &str) -> Result<String, BackendError>;

    /// Poll a prompt's history: `None` while it is still
    /// running, `Some` once it reaches a terminal state.
    fn history(&mut self, prompt_id: &str) -> Result<Option<HistoryEntry>, BackendError>;

    /// Fetch one retained output, streaming its bytes to
    /// `dest`; returns `(bytes, sha256)`.
    fn fetch_output(
        &mut self,
        file: &OutputFile,
        dest: &Path,
    ) -> Result<(u64, String), BackendError>;

    /// How many mid-run egress attempts the backend has
    /// observed since the last call (a custom node fetching
    /// on first use, a downloader node firing). The real
    /// custody story is the provenance sweep (DESIGN §4);
    /// the stub models the signal so the driver's
    /// `undeclared_download` response path is exercised in
    /// the harness.
    fn take_egress_attempts(&mut self) -> u32 {
        0
    }
}

// ---------------------------------------------------------------------------
// The stub backend.

/// One scripted round outcome for [`StubBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StubRound {
    /// The round completes, retaining these outputs
    /// (`filename → bytes`).
    Succeed(Vec<(String, Vec<u8>)>),
    /// The round fails at the backend (an attempt; it
    /// consumes no round budget).
    Fail(String),
    /// The round completes but the backend observed a
    /// mid-run egress attempt (a custom node fetching on
    /// first use) — the driver must refuse the job with
    /// `undeclared_download` and freeze nothing.
    Egress(Vec<(String, Vec<u8>)>),
}

#[derive(Debug, Default)]
struct StubInner {
    script: VecDeque<StubRound>,
    pending: HashMap<String, StubRound>,
    outputs: HashMap<String, Vec<u8>>,
    submissions: Vec<Value>,
    egress_attempts: u32,
    next_id: u64,
    reachable: bool,
}

/// The scripted backend double. Clones share one inner
/// state, so a test can hold a handle while the driver
/// owns another. Every submission is recorded verbatim in
/// [`StubBackend::submissions`] — the harness asserts what
/// reached the backend, and what never did.
#[derive(Debug, Clone)]
pub struct StubBackend {
    inner: Rc<RefCell<StubInner>>,
}

impl StubBackend {
    /// A reachable stub that will play `script` round by
    /// round, in submission order.
    pub fn new(script: Vec<StubRound>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(StubInner {
                script: script.into(),
                reachable: true,
                ..StubInner::default()
            })),
        }
    }

    /// A stub that answers nothing (for
    /// `backend_unreachable` cases).
    pub fn unreachable() -> Self {
        Self {
            inner: Rc::new(RefCell::new(StubInner {
                reachable: false,
                ..StubInner::default()
            })),
        }
    }

    /// Make this stub (un)reachable from now on.
    pub fn set_reachable(&self, reachable: bool) {
        self.inner.borrow_mut().reachable = reachable;
    }

    /// Every graph submitted so far, verbatim.
    pub fn submissions(&self) -> Vec<Value> {
        self.inner.borrow().submissions.clone()
    }
}

impl Backend for StubBackend {
    fn reachable(&mut self) -> bool {
        self.inner.borrow().reachable
    }

    fn submit(&mut self, graph: &Value, _client_id: &str) -> Result<String, BackendError> {
        let mut inner = self.inner.borrow_mut();
        if !inner.reachable {
            return Err(unreachable("stub backend is unreachable"));
        }
        inner.submissions.push(graph.clone());
        let round = inner
            .script
            .pop_front()
            .unwrap_or(StubRound::Succeed(Vec::new()));
        inner.next_id += 1;
        let prompt_id = format!("stub-{}", inner.next_id);
        if let StubRound::Succeed(outputs) | StubRound::Egress(outputs) = &round {
            for (name, bytes) in outputs {
                inner
                    .outputs
                    .insert(format!("{prompt_id}/{name}"), bytes.clone());
            }
        }
        inner.pending.insert(prompt_id.clone(), round);
        Ok(prompt_id)
    }

    fn history(&mut self, prompt_id: &str) -> Result<Option<HistoryEntry>, BackendError> {
        let mut inner = self.inner.borrow_mut();
        if !inner.reachable {
            return Err(unreachable("stub backend is unreachable"));
        }
        let Some(round) = inner.pending.remove(prompt_id) else {
            return Ok(None);
        };
        match round {
            StubRound::Fail(message) => Ok(Some(HistoryEntry {
                status: BackendStatus::Failed(message),
                outputs: Vec::new(),
            })),
            StubRound::Succeed(outputs) => Ok(Some(HistoryEntry {
                status: BackendStatus::Completed,
                outputs: outputs
                    .iter()
                    .map(|(name, _)| OutputFile {
                        filename: name.clone(),
                        subfolder: String::new(),
                        kind: "images".to_string(),
                    })
                    .collect(),
            })),
            StubRound::Egress(outputs) => {
                // The round completed, but the backend saw
                // a node try to fetch mid-run: the signal
                // the driver must answer with
                // `undeclared_download`.
                inner.egress_attempts += 1;
                Ok(Some(HistoryEntry {
                    status: BackendStatus::Completed,
                    outputs: outputs
                        .iter()
                        .map(|(name, _)| OutputFile {
                            filename: name.clone(),
                            subfolder: String::new(),
                            kind: "images".to_string(),
                        })
                        .collect(),
                }))
            }
        }
    }

    fn fetch_output(
        &mut self,
        file: &OutputFile,
        dest: &Path,
    ) -> Result<(u64, String), BackendError> {
        let inner = self.inner.borrow();
        // Outputs are keyed "<prompt>/<filename>"; the
        // driver does not pass the prompt id back, so match
        // on the filename suffix.
        let bytes = inner
            .outputs
            .iter()
            .find(|(key, _)| key.ends_with(&format!("/{}", file.filename)))
            .map(|(_, bytes)| bytes.clone())
            .ok_or_else(|| protocol(format!("stub holds no output {}", file.filename)))?;
        drop(inner);
        std::fs::write(dest, &bytes).map_err(|e| protocol(format!("write output: {e}")))?;
        let (hash, n) = sha256_file(dest).map_err(|e| protocol(format!("hash output: {e}")))?;
        Ok((n, hash))
    }

    fn take_egress_attempts(&mut self) -> u32 {
        let mut inner = self.inner.borrow_mut();
        let n = inner.egress_attempts;
        inner.egress_attempts = 0;
        n
    }
}

// ---------------------------------------------------------------------------
// The HTTP backend (loopback ComfyUI).

/// The largest history/prompt response the client reads,
/// in bytes (history JSON is small; outputs never travel
/// through it).
const RESPONSE_BYTES_MAX: u64 = 16 << 20;

/// A minimal loopback HTTP/1.1 client for ComfyUI's
/// `/prompt`, `/history`, and `/view` endpoints. No TLS,
/// no redirects, no proxies: the contract is local-only
/// (C1 §1.5), and the endpoint is a port on 127.0.0.1.
#[derive(Debug, Clone)]
pub struct HttpBackend {
    port: u16,
    timeout: Duration,
}

impl HttpBackend {
    /// A client for the ComfyUI instance on `port`, with a
    /// per-request timeout.
    pub fn new(port: u16, timeout: Duration) -> Self {
        Self { port, timeout }
    }

    fn request(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<(u32, Vec<u8>), BackendError> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port))
            .map_err(|e| unreachable(format!("connect 127.0.0.1:{}: {e}", self.port)))?;
        stream
            .set_read_timeout(Some(self.timeout))
            .map_err(|e| protocol(format!("set timeout: {e}")))?;
        stream
            .set_write_timeout(Some(self.timeout))
            .map_err(|e| protocol(format!("set timeout: {e}")))?;
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nhost: 127.0.0.1:{}\r\nconnection: close\r\n",
            self.port
        );
        if let Some(body) = body {
            request.push_str(&format!(
                "content-type: application/json\r\ncontent-length: {}\r\n",
                body.len()
            ));
        }
        request.push_str("\r\n");
        stream
            .write_all(request.as_bytes())
            .map_err(|e| unreachable(format!("write request: {e}")))?;
        if let Some(body) = body {
            stream
                .write_all(body)
                .map_err(|e| unreachable(format!("write body: {e}")))?;
        }
        read_response(&mut stream, RESPONSE_BYTES_MAX)
    }

    fn request_to_file(&mut self, path: &str, dest: &Path) -> Result<(u64, String), BackendError> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port))
            .map_err(|e| unreachable(format!("connect 127.0.0.1:{}: {e}", self.port)))?;
        stream
            .set_read_timeout(Some(self.timeout))
            .map_err(|e| protocol(format!("set timeout: {e}")))?;
        let request = format!(
            "GET {path} HTTP/1.1\r\nhost: 127.0.0.1:{}\r\nconnection: close\r\n\r\n",
            self.port
        );
        stream
            .write_all(request.as_bytes())
            .map_err(|e| unreachable(format!("write request: {e}")))?;
        stream_response_to_file(&mut stream, dest, OUTPUT_BYTES_MAX)
    }
}

impl Backend for HttpBackend {
    fn reachable(&mut self) -> bool {
        self.request("GET", "/system_stats", None)
            .is_ok_and(|(code, _)| code == 200)
    }

    fn submit(&mut self, graph: &Value, client_id: &str) -> Result<String, BackendError> {
        let body = serde_json::json!({"prompt": graph, "client_id": client_id});
        let bytes = serde_json::to_vec(&body).expect("a graph always serialises");
        let (code, response) = self.request("POST", "/prompt", Some(&bytes))?;
        if code != 200 {
            return Err(protocol(format!(
                "POST /prompt answered {code}: {}",
                String::from_utf8_lossy(&response)
                    .chars()
                    .take(200)
                    .collect::<String>()
            )));
        }
        let value: Value = serde_json::from_slice(&response)
            .map_err(|e| protocol(format!("POST /prompt response is not JSON: {e}")))?;
        value
            .get("prompt_id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| protocol("POST /prompt response carries no prompt_id".to_string()))
    }

    fn history(&mut self, prompt_id: &str) -> Result<Option<HistoryEntry>, BackendError> {
        let (code, response) = self.request("GET", &format!("/history/{prompt_id}"), None)?;
        if code != 200 {
            return Err(protocol(format!("GET /history answered {code}")));
        }
        let value: Value = serde_json::from_slice(&response)
            .map_err(|e| protocol(format!("history response is not JSON: {e}")))?;
        let Some(entry) = value.get(prompt_id) else {
            return Ok(None);
        };
        let status_str = entry
            .pointer("/status/status_str")
            .and_then(Value::as_str)
            .unwrap_or("");
        let status = if status_str == "error" {
            BackendStatus::Failed(
                entry
                    .pointer("/status/messages")
                    .map(|m| m.to_string())
                    .unwrap_or_else(|| "backend error".to_string())
                    .chars()
                    .take(500)
                    .collect(),
            )
        } else {
            BackendStatus::Completed
        };
        let mut outputs = Vec::new();
        if let Some(nodes) = entry.get("outputs").and_then(Value::as_object) {
            for node_outputs in nodes.values() {
                let Some(node_outputs) = node_outputs.as_object() else {
                    continue;
                };
                for (kind, files) in node_outputs {
                    let Some(files) = files.as_array() else {
                        continue;
                    };
                    for file in files {
                        let Some(filename) = file.get("filename").and_then(Value::as_str) else {
                            continue;
                        };
                        outputs.push(OutputFile {
                            filename: filename.to_string(),
                            subfolder: file
                                .get("subfolder")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            kind: kind.clone(),
                        });
                    }
                }
            }
        }
        Ok(Some(HistoryEntry { status, outputs }))
    }

    fn fetch_output(
        &mut self,
        file: &OutputFile,
        dest: &Path,
    ) -> Result<(u64, String), BackendError> {
        let path = format!(
            "/view?filename={}&subfolder={}&type=output",
            percent_encode(&file.filename),
            percent_encode(&file.subfolder),
        );
        self.request_to_file(&path, dest)
    }
}

/// Percent-encode a query value: everything outside the
/// unreserved set is `%XX`.
fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Read one HTTP response (status + body) from `stream`,
/// honouring content-length or chunked framing, bounded
/// by `body_max`.
fn read_response(stream: &mut TcpStream, body_max: u64) -> Result<(u32, Vec<u8>), BackendError> {
    let mut raw = Vec::new();
    let mut buffer = [0u8; 1 << 14];
    let header_end = loop {
        if let Some(pos) = find(&raw, b"\r\n\r\n") {
            break pos + 4;
        }
        let read = stream
            .read(&mut buffer)
            .map_err(|e| unreachable(format!("read response: {e}")))?;
        if read == 0 {
            return Err(protocol("response ended before headers completed"));
        }
        raw.extend_from_slice(&buffer[..read]);
        if raw.len() > (1 << 20) {
            return Err(protocol("response headers exceed the bound"));
        }
    };
    let head = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let status: u32 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| protocol("response carries no status"))?;
    let chunked = head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked");
    let content_length: Option<u64> = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    });
    let mut body = raw.split_off(header_end);
    let wanted = if chunked {
        None
    } else {
        content_length.map(|n| n.min(body_max))
    };
    loop {
        let complete = match wanted {
            Some(n) => (body.len() as u64) >= n,
            None => chunked_complete(&body),
        };
        if complete {
            break;
        }
        let read = stream
            .read(&mut buffer)
            .map_err(|e| unreachable(format!("read body: {e}")))?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buffer[..read]);
        if body.len() as u64 > body_max {
            return Err(protocol("response body exceeds the bound"));
        }
    }
    if chunked {
        body = dechunk(&body)?;
    } else if let Some(n) = wanted {
        body.truncate(n as usize);
    }
    Ok((status, body))
}

/// Stream one HTTP response's body to `dest`, hashing as
/// it lands; returns `(bytes, sha256)`.
fn stream_response_to_file(
    stream: &mut TcpStream,
    dest: &Path,
    body_max: u64,
) -> Result<(u64, String), BackendError> {
    use sha2::Digest;
    // Read the headers first (bounded, in memory), then
    // stream the body. Chunked framing is decoded by
    // buffering — view responses in the harness are small;
    // the content-length path streams truly.
    let mut raw = Vec::new();
    let mut buffer = [0u8; 1 << 14];
    let header_end = loop {
        if let Some(pos) = find(&raw, b"\r\n\r\n") {
            break pos + 4;
        }
        let read = stream
            .read(&mut buffer)
            .map_err(|e| unreachable(format!("read response: {e}")))?;
        if read == 0 {
            return Err(protocol("response ended before headers completed"));
        }
        raw.extend_from_slice(&buffer[..read]);
        if raw.len() > (1 << 20) {
            return Err(protocol("response headers exceed the bound"));
        }
    };
    let head = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let status: u32 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| protocol("response carries no status"))?;
    if status != 200 {
        return Err(protocol(format!("GET /view answered {status}")));
    }
    let chunked = head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked");
    if chunked {
        let mut body = raw.split_off(header_end);
        loop {
            if chunked_complete(&body) {
                break;
            }
            let read = stream
                .read(&mut buffer)
                .map_err(|e| unreachable(format!("read body: {e}")))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buffer[..read]);
            if body.len() as u64 > body_max {
                return Err(protocol("response body exceeds the bound"));
            }
        }
        let body = dechunk(&body)?;
        std::fs::write(dest, &body).map_err(|e| protocol(format!("write output: {e}")))?;
        return Ok((body.len() as u64, crate::sha256_hex(&body)));
    }
    let mut hasher = sha2::Sha256::new();
    let mut file =
        std::fs::File::create(dest).map_err(|e| protocol(format!("create output: {e}")))?;
    let mut total: u64 = 0;
    let mut pending = raw.split_off(header_end);
    loop {
        if !pending.is_empty() {
            hasher.update(&pending);
            file.write_all(&pending)
                .map_err(|e| protocol(format!("write output: {e}")))?;
            total += pending.len() as u64;
            pending = Vec::new();
            if total > body_max {
                return Err(protocol("response body exceeds the bound"));
            }
            continue;
        }
        let read = stream
            .read(&mut buffer)
            .map_err(|e| unreachable(format!("read body: {e}")))?;
        if read == 0 {
            break;
        }
        pending = buffer[..read].to_vec();
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    Ok((total, out))
}

fn chunked_complete(body: &[u8]) -> bool {
    // The terminal chunk is "0\r\n" followed by trailers
    // ending at an empty line; for this client, seeing the
    // terminal chunk marker at a chunk boundary suffices —
    // dechunk validates the framing strictly.
    body.windows(5).any(|w| w == b"0\r\n\r\n") || body.ends_with(b"0\r\n\r\n")
}

fn dechunk(body: &[u8]) -> Result<Vec<u8>, BackendError> {
    let mut out = Vec::new();
    let mut rest = body;
    loop {
        let Some(line_end) = find(rest, b"\r\n") else {
            return Err(protocol("chunked body is truncated"));
        };
        let size_text = String::from_utf8_lossy(&rest[..line_end]).to_string();
        let size = usize::from_str_radix(size_text.trim().split(';').next().unwrap_or(""), 16)
            .map_err(|_| protocol("chunked body has a bad chunk size"))?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if rest.len() < size + 2 {
            return Err(protocol("chunked body is truncated"));
        }
        out.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stub_records_what_reached_it() {
        let mut stub = StubBackend::new(vec![StubRound::Succeed(vec![(
            "out.png".to_string(),
            vec![1, 2, 3],
        )])]);
        let graph = serde_json::json!({"1": {"class_type": "LoadImage", "inputs": {}}});
        let prompt = stub.submit(&graph, "job").expect("submit");
        let entry = stub.history(&prompt).expect("history").expect("done");
        assert_eq!(entry.status, BackendStatus::Completed);
        assert_eq!(entry.outputs.len(), 1);
        assert_eq!(stub.submissions().len(), 1);
    }

    #[test]
    fn percent_encoding_escapes_separators() {
        assert_eq!(percent_encode("a/b c.png"), "a%2Fb%20c.png");
    }
}
