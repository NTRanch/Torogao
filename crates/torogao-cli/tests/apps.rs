//! The MCP Apps protocol proof for `torogao mcp` (SEP-1865),
//! following the gunsmith pilot's `tests/apps.rs` shape.
//!
//! A scripted client drives the real binary over stdio through
//! two sessions:
//! - Session A declares `io.modelcontextprotocol/ui`: discover
//!   must advertise the extension back, the census board must be
//!   listable and readable as a `ui://` resource with the Apps
//!   MIME type, and `list-templates` must carry the
//!   `_meta.ui.resourceUri` link on its definition.
//! - Session B withholds the extension: `list-templates` must
//!   return byte-identical text — the App is an enhancement,
//!   never the only path.
//!
//! Plus adversarial reads: an unknown `ui://` URI is a typed
//! refusal, and a URI-less read is refused at the era guard.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};
use torogao_cli::mcp_app;

const TIMEOUT: Duration = Duration::from_secs(60);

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

    fn call_templates(&mut self, client_capabilities: &Value) -> String {
        let frame = self.rpc(
            "tools/call",
            json!({
                "name": "list-templates",
                "arguments": {},
                "_meta": meta(client_capabilities.clone()),
            }),
        );
        let result = frame
            .get("result")
            .unwrap_or_else(|| panic!("no result: {frame}"));
        assert_ne!(
            result.get("isError").and_then(Value::as_bool),
            Some(true),
            "list-templates errored: {frame}"
        );
        result["content"][0]["text"]
            .as_str()
            .expect("text content")
            .to_string()
    }
}

fn ui_caps() -> Value {
    json!({"io.modelcontextprotocol/ui": {"mimeTypes": ["text/html;profile=mcp-app"]}})
}

#[test]
fn apps_session_negotiates_fetches_and_falls_back() {
    // Session A — the client declares the Apps extension.
    let mut a = spawn_server();
    let discovered = a.discover(ui_caps());
    assert_eq!(
        discovered["capabilities"]["extensions"]["io.modelcontextprotocol/ui"]["mimeTypes"],
        json!(["text/html;profile=mcp-app"]),
        "discover advertises the Apps extension: {discovered}"
    );
    assert!(
        discovered["capabilities"]["resources"].is_object(),
        "resources capability advertised: {discovered}"
    );
    assert!(
        discovered["capabilities"]["tools"].is_object(),
        "tools capability kept: {discovered}"
    );

    let frame = a.rpc("resources/list", json!({"_meta": meta(ui_caps())}));
    let resources = frame["result"]["resources"]
        .as_array()
        .expect("resources array");
    assert_eq!(resources.len(), 1, "exactly the board resource");
    let resource = &resources[0];
    assert_eq!(resource["uri"], mcp_app::BOARD_URI);
    assert_eq!(resource["mimeType"], mcp_app::APP_MIME_TYPE);
    for key in [
        "connectDomains",
        "resourceDomains",
        "frameDomains",
        "baseUriDomains",
    ] {
        assert_eq!(resource["_meta"]["ui"]["csp"][key], json!([]), "{key}");
    }
    assert_eq!(resource["_meta"]["ui"]["permissions"], json!({}));

    let frame = a.rpc(
        "resources/read",
        json!({"uri": mcp_app::BOARD_URI, "_meta": meta(ui_caps())}),
    );
    let contents = frame["result"]["contents"]
        .as_array()
        .expect("contents array");
    assert_eq!(contents.len(), 1);
    assert_eq!(contents[0]["mimeType"], mcp_app::APP_MIME_TYPE);
    let html = contents[0]["text"].as_str().expect("html text");
    assert!(
        html.contains("list-templates"),
        "board carries live registry data"
    );
    assert!(html.contains("id=\"board-data\""), "payload block present");
    assert!(
        html.contains("glb-rig-assets") && html.contains("template_inventory"),
        "board carries the extraction-consumption groups + template inventory"
    );

    let frame = a.rpc("tools/list", json!({"_meta": meta(ui_caps())}));
    let tools = frame["result"]["tools"].as_array().expect("tools array");
    let backing = tools
        .iter()
        .find(|t| t["name"] == "list-templates")
        .expect("list-templates served");
    assert_eq!(
        backing["_meta"]["ui"]["resourceUri"],
        mcp_app::BOARD_URI,
        "the backing tool's definition links the App resource"
    );

    let text_a = a.call_templates(&ui_caps());
    drop(a);

    // Session B — the client withholds the extension entirely.
    let mut b = spawn_server();
    b.discover(json!({}));
    let text_b = b.call_templates(&json!({}));
    drop(b);

    assert_eq!(
        text_a, text_b,
        "list-templates text is byte-identical with and without the extension"
    );
}

#[test]
fn unknown_resource_read_is_a_typed_refusal() {
    let mut s = spawn_server();
    s.discover(json!({}));
    let frame = s.rpc(
        "resources/read",
        json!({"uri": "ui://torogao/nope", "_meta": meta(json!({}))}),
    );
    let error = frame.get("error").expect("error frame");
    assert_eq!(error["code"], -32602, "invalid params: {frame}");
    assert!(
        error["message"]
            .as_str()
            .unwrap_or("")
            .contains("unknown resource: ui://torogao/nope"),
        "message names the URI: {frame}"
    );
    drop(s);
}

#[test]
fn read_without_uri_is_refused_at_the_guard() {
    let mut s = spawn_server();
    s.discover(json!({}));
    let frame = s.rpc("resources/read", json!({"_meta": meta(json!({}))}));
    let error = frame.get("error").expect("error frame");
    assert_eq!(error["code"], -32602, "guard params error: {frame}");
    assert_eq!(error["message"], "resources/read requires a uri");
    drop(s);
}
