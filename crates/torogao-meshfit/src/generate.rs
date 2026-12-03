//! Generation front end — torogao-owned TRELLIS.2 via ComfyUI.
//!
//! Owner ruling (Matt, 2026-11-29 14:05 PT): any workflow
//! handled by ComfyUI for NSFW media is handled by torogao.
//! This module is what that means for the mesh pipeline's
//! generation step: the workflow graph is a versioned asset
//! pinned in this crate (tools/workflows/), invocation is this
//! crate's driver speaking to ComfyUI's API as a mere execution
//! engine, and the output GLB goes straight to S0 intake
//! (freeze + hash) — there is no ad-hoc ComfyUI path around it.
//!
//! Transport is a minimal bounded HTTP/1.1 client over
//! TcpStream: ComfyUI is a local/LAN engine, so plain HTTP to
//! an explicit base URL is the contract; https URLs are refused
//! rather than hand-rolling TLS.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::error::{MeshfitError, Result};
use crate::hash::sha256_hex;

/// The pinned workflow graph (API format). Versioned with the
/// crate; its SHA-256 is recorded in every generation record.
/// See tools/workflows/WORKFLOW-NOTES.md for provenance and the
/// graph's live-verification status.
pub const TRELLIS2_WORKFLOW_JSON: &str =
    include_str!("../tools/workflows/trellis2_image_to_glb.workflow.json");

/// Workflow asset version, bumped whenever the pinned graph
/// changes.
pub const TRELLIS2_WORKFLOW_VERSION: &str = "trellis2-image-to-glb/4";

/// Whole-generation deadline (queue + execution + fetch).
pub const GENERATION_DEADLINE_MS: u64 = 15 * 60 * 1000;

/// Response body budget (a character GLB sits far below this).
pub const RESPONSE_BYTES_MAX: usize = 512 * 1024 * 1024;

/// Header budget for one HTTP response.
const HEADER_BYTES_MAX: usize = 64 * 1024;

/// SHA-256 of the pinned workflow graph asset.
pub fn workflow_sha256() -> String {
    sha256_hex(TRELLIS2_WORKFLOW_JSON.as_bytes())
}

/// A generation request: the locked design view (already in
/// ComfyUI's input directory under this name — upload is the
/// operator's step, recorded in the run manifest), fixed seeds,
/// and the output prefix the save node writes under.
#[derive(Debug, Clone)]
pub struct GenerationRequest {
    /// Input image file name in ComfyUI's input directory.
    pub input_image: String,
    /// Seed for the structure stage.
    pub seed_structure: u64,
    /// Seed for the shape stage.
    pub seed_shape: u64,
    /// Output filename prefix for the generated GLB.
    pub output_prefix: String,
}

/// A completed generation: the raw GLB bytes (destined for S0
/// intake, which freezes and hashes them) plus provenance.
#[derive(Debug, Clone)]
pub struct GenerationOutput {
    /// The generated GLB bytes.
    pub glb_bytes: Vec<u8>,
    /// ComfyUI prompt id.
    pub prompt_id: String,
    /// File name the server wrote.
    pub output_filename: String,
    /// SHA-256 of the pinned workflow graph that produced it.
    pub workflow_sha256: String,
}

/// Render the pinned graph for one request: placeholder
/// substitution over the parsed JSON. A placeholder that
/// survives substitution is a hard error — a half-rendered
/// graph must never reach the server.
pub fn render_workflow(request: &GenerationRequest) -> Result<Value> {
    let mut graph: Value =
        serde_json::from_str(TRELLIS2_WORKFLOW_JSON).map_err(|err| MeshfitError::Generation {
            detail: format!("pinned workflow does not parse: {err}"),
        })?;
    substitute(&mut graph, request);
    let rendered = graph.to_string();
    for placeholder in [
        "{{INPUT_IMAGE}}",
        "{{SEED_STRUCTURE}}",
        "{{SEED_SHAPE}}",
        "{{OUTPUT_PREFIX}}",
    ] {
        if rendered.contains(placeholder) {
            return Err(MeshfitError::Generation {
                detail: format!("placeholder {placeholder} survived substitution"),
            });
        }
    }
    Ok(graph)
}

fn substitute(value: &mut Value, request: &GenerationRequest) {
    match value {
        Value::String(text) => {
            if text.as_str() == "{{SEED_STRUCTURE}}" {
                *value = Value::from(request.seed_structure);
                return;
            }
            if text.as_str() == "{{SEED_SHAPE}}" {
                *value = Value::from(request.seed_shape);
                return;
            }
            let replaced = text
                .replace("{{INPUT_IMAGE}}", &request.input_image)
                .replace("{{SEED_STRUCTURE}}", &request.seed_structure.to_string())
                .replace("{{SEED_SHAPE}}", &request.seed_shape.to_string())
                .replace("{{OUTPUT_PREFIX}}", &request.output_prefix);
            if replaced != *text {
                *text = replaced;
            }
        }
        Value::Array(items) => {
            for item in items {
                substitute(item, request);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                substitute(item, request);
            }
        }
        _ => {}
    }
}

struct BaseUrl {
    host: String,
    port: u16,
}

fn parse_base_url(base_url: &str) -> Result<BaseUrl> {
    let rest = base_url
        .strip_prefix("http://")
        .ok_or_else(|| MeshfitError::Generation {
            detail: "ComfyUI base URL must be http:// (local engine; TLS is out of scope)"
                .to_string(),
        })?;
    let authority = rest.split('/').next().unwrap_or("");
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => {
            let port = port.parse::<u16>().map_err(|_| MeshfitError::Generation {
                detail: format!("bad port in base URL {base_url}"),
            })?;
            (host.to_string(), port)
        }
        None => (authority.to_string(), 80),
    };
    if host.is_empty() {
        return Err(MeshfitError::Generation {
            detail: "empty host in ComfyUI base URL".to_string(),
        });
    }
    Ok(BaseUrl { host, port })
}

/// One bounded HTTP request; returns the response body on a 200.
fn http_request(
    base: &BaseUrl,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    deadline: Instant,
) -> Result<Vec<u8>> {
    let address = (base.host.as_str(), base.port)
        .to_socket_addrs()
        .map_err(|err| MeshfitError::Generation {
            detail: format!("resolve: {err}"),
        })?
        .next()
        .ok_or_else(|| MeshfitError::Generation {
            detail: "host resolved to no address".to_string(),
        })?;
    let mut stream =
        TcpStream::connect_timeout(&address, Duration::from_secs(15)).map_err(|err| {
            MeshfitError::Generation {
                detail: format!("connect: {err}"),
            }
        })?;
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(|err| MeshfitError::Generation {
            detail: format!("timeout set: {err}"),
        })?;
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}:{}\r\nConnection: close\r\n",
        base.host, base.port
    );
    if let Some(payload) = body {
        request.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            payload.len()
        ));
    }
    request.push_str("\r\n");
    stream
        .write_all(request.as_bytes())
        .and_then(|()| match body {
            Some(payload) => stream.write_all(payload),
            None => Ok(()),
        })
        .map_err(|err| MeshfitError::Generation {
            detail: format!("write: {err}"),
        })?;
    let mut raw = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        if Instant::now() >= deadline {
            return Err(MeshfitError::Generation {
                detail: "response deadline exceeded".to_string(),
            });
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                raw.extend_from_slice(&chunk[..read]);
                if raw.len() > RESPONSE_BYTES_MAX + HEADER_BYTES_MAX {
                    return Err(MeshfitError::TooLarge {
                        what: "HTTP response",
                        limit: RESPONSE_BYTES_MAX,
                        actual: raw.len(),
                    });
                }
            }
            Err(err) => {
                return Err(MeshfitError::Generation {
                    detail: format!("read: {err}"),
                });
            }
        }
    }
    parse_response(&raw)
}

fn parse_response(raw: &[u8]) -> Result<Vec<u8>> {
    let header_end =
        find_subsequence(raw, b"\r\n\r\n").ok_or_else(|| MeshfitError::Generation {
            detail: "response has no header terminator".to_string(),
        })?;
    let header_text =
        std::str::from_utf8(&raw[..header_end]).map_err(|_| MeshfitError::Generation {
            detail: "response headers are not UTF-8".to_string(),
        })?;
    let mut lines = header_text.lines();
    let status_line = lines.next().unwrap_or("");
    if !status_line.contains(" 200 ") && !status_line.ends_with(" 200") {
        return Err(MeshfitError::Generation {
            detail: format!("server answered: {status_line}"),
        });
    }
    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    for line in lines {
        let (name, value) = line.split_once(':').unwrap_or((line, ""));
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => content_length = value.trim().parse().ok(),
            "transfer-encoding" => chunked = value.to_ascii_lowercase().contains("chunked"),
            _ => {}
        }
    }
    let body = &raw[header_end + 4..];
    if chunked {
        return decode_chunked(body);
    }
    match content_length {
        Some(length) => {
            if body.len() < length {
                return Err(MeshfitError::Generation {
                    detail: "response body shorter than Content-Length".to_string(),
                });
            }
            Ok(body[..length].to_vec())
        }
        None => Ok(body.to_vec()),
    }
}

fn decode_chunked(body: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = body;
    loop {
        let line_end = find_subsequence(rest, b"\r\n").ok_or_else(|| MeshfitError::Generation {
            detail: "chunked body: missing chunk size line".to_string(),
        })?;
        let size_text = std::str::from_utf8(&rest[..line_end])
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("");
        let size =
            usize::from_str_radix(size_text.trim(), 16).map_err(|_| MeshfitError::Generation {
                detail: "chunked body: bad chunk size".to_string(),
            })?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if rest.len() < size + 2 {
            return Err(MeshfitError::Generation {
                detail: "chunked body: truncated chunk".to_string(),
            });
        }
        out.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
        if out.len() > RESPONSE_BYTES_MAX {
            return Err(MeshfitError::TooLarge {
                what: "HTTP response",
                limit: RESPONSE_BYTES_MAX,
                actual: out.len(),
            });
        }
    }
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// A ComfyUI driver bound to one base URL.
pub struct ComfyClient {
    base: BaseUrl,
}

impl ComfyClient {
    /// Bind to a ComfyUI base URL (http only).
    pub fn new(base_url: &str) -> Result<ComfyClient> {
        Ok(ComfyClient {
            base: parse_base_url(base_url)?,
        })
    }

    /// Queue a rendered graph; returns the prompt id.
    pub fn queue_prompt(&self, graph: &Value, deadline: Instant) -> Result<String> {
        let payload = serde_json::json!({
            "prompt": graph,
            "client_id": "torogao-meshfit",
        });
        let body = serde_json::to_vec(&payload).expect("payload serializes");
        let response = http_request(&self.base, "POST", "/prompt", Some(&body), deadline)?;
        let document: Value =
            serde_json::from_slice(&response).map_err(|err| MeshfitError::Generation {
                detail: format!("/prompt response is not JSON: {err}"),
            })?;
        if let Some(errors) = document.get("node_errors") {
            if errors.as_object().is_some_and(|map| !map.is_empty()) {
                return Err(MeshfitError::Generation {
                    detail: format!("server refused the workflow graph: {errors}"),
                });
            }
        }
        document
            .get("prompt_id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| MeshfitError::Generation {
                detail: "/prompt response carries no prompt_id".to_string(),
            })
    }

    /// Fetch one prompt's history record.
    pub fn history(&self, prompt_id: &str, deadline: Instant) -> Result<Value> {
        let response = http_request(
            &self.base,
            "GET",
            &format!("/history/{prompt_id}"),
            None,
            deadline,
        )?;
        serde_json::from_slice(&response).map_err(|err| MeshfitError::Generation {
            detail: format!("/history response is not JSON: {err}"),
        })
    }

    /// Fetch a file the server produced via /view.
    pub fn fetch_view(
        &self,
        filename: &str,
        subfolder: &str,
        kind: &str,
        deadline: Instant,
    ) -> Result<Vec<u8>> {
        let path = format!(
            "/view?filename={}&subfolder={}&type={}",
            percent_encode(filename),
            percent_encode(subfolder),
            percent_encode(kind)
        );
        http_request(&self.base, "GET", &path, None, deadline)
    }
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Find the first .glb output in a history record, in
/// deterministic (sorted node-id) order. Returns
/// (filename, subfolder, type).
pub fn find_glb_output(history: &Value, prompt_id: &str) -> Option<(String, String, String)> {
    let outputs = history.get(prompt_id)?.get("outputs")?.as_object()?;
    let mut node_ids: Vec<&String> = outputs.keys().collect();
    node_ids.sort();
    for node_id in node_ids {
        let node_output = &outputs[node_id];
        let Some(map) = node_output.as_object() else {
            continue;
        };
        let mut keys: Vec<&String> = map.keys().collect();
        keys.sort();
        for key in keys {
            let Some(entries) = map[key].as_array() else {
                continue;
            };
            for entry in entries {
                let Some(filename) = entry.get("filename").and_then(Value::as_str) else {
                    continue;
                };
                if filename.to_ascii_lowercase().ends_with(".glb") {
                    let subfolder = entry
                        .get("subfolder")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let kind = entry
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("output")
                        .to_string();
                    return Some((filename.to_string(), subfolder, kind));
                }
            }
        }
    }
    None
}

/// Run one generation end to end: render the pinned graph,
/// queue it, poll history to the deadline, fetch the GLB.
/// The caller hands `glb_bytes` to S0 intake — generation
/// never writes pipeline state directly.
pub fn generate(client: &ComfyClient, request: &GenerationRequest) -> Result<GenerationOutput> {
    let deadline = Instant::now() + Duration::from_millis(GENERATION_DEADLINE_MS);
    let graph = render_workflow(request)?;
    let prompt_id = client.queue_prompt(&graph, deadline)?;
    loop {
        if Instant::now() >= deadline {
            return Err(MeshfitError::Generation {
                detail: format!("prompt {prompt_id} did not complete before the deadline"),
            });
        }
        let history = client.history(&prompt_id, deadline)?;
        if let Some((filename, subfolder, kind)) = find_glb_output(&history, &prompt_id) {
            let glb_bytes = client.fetch_view(&filename, &subfolder, &kind, deadline)?;
            return Ok(GenerationOutput {
                glb_bytes,
                prompt_id,
                output_filename: filename,
                workflow_sha256: workflow_sha256(),
            });
        }
        let status = history
            .get(&prompt_id)
            .and_then(|record| record.get("status"))
            .and_then(|status| status.get("status_str"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if status == "error" {
            return Err(MeshfitError::Generation {
                detail: format!("prompt {prompt_id} failed on the server"),
            });
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request() -> GenerationRequest {
        GenerationRequest {
            input_image: "lana_locked_fullbody.png".into(),
            seed_structure: 20261129,
            seed_shape: 20261130,
            output_prefix: "meshfit/lana".to_string(),
        }
    }

    #[test]
    fn workflow_renders_with_all_placeholders_substituted() {
        let graph = render_workflow(&request()).expect("renders");
        let text = graph.to_string();
        assert!(text.contains("lana_locked_fullbody.png"));
        assert!(text.contains("20261129"));
        assert!(!text.contains("{{"));
        // The pinned asset parses and hashes stably.
        assert_eq!(workflow_sha256().len(), 64);
        assert_eq!(workflow_sha256(), workflow_sha256());
    }

    #[test]
    fn finds_glb_output_in_history() {
        let history = json!({
            "abc": {
                "status": {"status_str": "success"},
                "outputs": {
                    "9": {"gltf": [{"filename": "lana_00001_.glb", "subfolder": "meshfit", "type": "output"}]},
                    "3": {"images": [{"filename": "preview.png", "subfolder": "", "type": "output"}]}
                }
            }
        });
        let found = find_glb_output(&history, "abc").expect("found");
        assert_eq!(found.0, "lana_00001_.glb");
        assert_eq!(found.1, "meshfit");
    }

    #[test]
    fn https_base_url_is_refused() {
        assert!(ComfyClient::new("https://example.invalid:8188").is_err());
        assert!(ComfyClient::new("http://127.0.0.1:8188").is_ok());
    }

    #[test]
    fn chunked_response_decodes() {
        let body = b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n";
        let decoded = decode_chunked(body).expect("decodes");
        assert_eq!(decoded, b"Wikipedia");
    }
}
