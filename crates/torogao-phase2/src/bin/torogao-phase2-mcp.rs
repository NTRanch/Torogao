//! MCP face of the torogao Phase 2 editor: an MCP
//! server (JSON-RPC over stdio, newline-delimited)
//! whose tools are exactly the editor's named commands
//! on the one command stack — the Phase 1 residual "the
//! MCP face is NOT added" closed for the Phase 2 set.
//! The tool census equals the command census
//! (`CAPABILITIES`); a census diff fails the landing's
//! own battery. The server holds one `EditorStack` for
//! its process lifetime, so a client session gets the
//! same undo/redo and op-log semantics as every other
//! face. Tool arguments: `{ "payload": "<json text>" }`
//! — the same payload text the scripted language
//! carries; payload-free commands take no arguments.
//!
//! Tiger Style (MCP): bounded surface (the census and
//! nothing else), complete schemas per tool, explicit
//! error results (a refusal is returned as an `isError`
//! tool result naming the refusal, never a silent
//! success), no hidden behaviour.

#![forbid(unsafe_code)]

use std::io::{BufRead, Write};

use torogao_phase2::core::{CAPABILITIES, Command, EditorStack};

fn tool_defs() -> serde_json::Value {
    let tools: Vec<serde_json::Value> = CAPABILITIES
        .iter()
        .map(|name| {
            serde_json::json!({
                "name": name,
                "description": format!(
                    "torogao Phase 2 editor command {name} on the shared command stack"
                ),
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "payload": {
                            "type": "string",
                            "description": "the command payload as JSON text (omit for payload-free commands)"
                        }
                    },
                    "additionalProperties": false
                },
                "annotations": {
                    "readOnlyHint": matches!(*name, "doc.export" | "viewport.describe"),
                    "destructiveHint": false,
                    "idempotentHint": false,
                    "openWorldHint": false
                }
            })
        })
        .collect();
    serde_json::json!(tools)
}

fn respond(out: &mut impl Write, id: &serde_json::Value, result: serde_json::Value) {
    let msg = serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result});
    let _ = writeln!(out, "{msg}");
    let _ = out.flush();
}

fn respond_error(out: &mut impl Write, id: &serde_json::Value, code: i64, message: &str) {
    let msg = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message}
    });
    let _ = writeln!(out, "{msg}");
    let _ = out.flush();
}

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut stack = EditorStack::new();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let request: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                respond_error(
                    &mut stdout,
                    &serde_json::Value::Null,
                    -32700,
                    &format!("parse error: {e}"),
                );
                continue;
            }
        };
        let id = request
            .get("id")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        let method = request
            .get("method")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        // Notifications (no id) never get a response.
        let is_notification = request.get("id").is_none();

        match method {
            "initialize" => {
                if !is_notification {
                    respond(
                        &mut stdout,
                        &id,
                        serde_json::json!({
                            "protocolVersion": "2024-11-05",
                            "capabilities": {"tools": {}},
                            "serverInfo": {
                                "name": "torogao-phase2-mcp",
                                "version": "0.1.0"
                            },
                            "instructions": "torogao Phase 2 editor over the one command stack. Tools are the editor's named commands; payload is the command payload as JSON text. doc.new must execute before document commands."
                        }),
                    );
                }
            }
            "ping" => {
                if !is_notification {
                    respond(&mut stdout, &id, serde_json::json!({}));
                }
            }
            "tools/list" => {
                if !is_notification {
                    respond(&mut stdout, &id, serde_json::json!({"tools": tool_defs()}));
                }
            }
            "tools/call" => {
                if is_notification {
                    continue;
                }
                let params = request
                    .get("params")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let name = params
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let payload = params
                    .get("arguments")
                    .and_then(|a| a.get("payload"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let result = Command::from_name_payload(name, payload)
                    .map_err(|e| e)
                    .and_then(|cmd| stack.execute(&cmd).map_err(|r| r.to_string()));
                match result {
                    Ok(outcome) => respond(
                        &mut stdout,
                        &id,
                        serde_json::json!({
                            "content": [{"type": "text", "text": outcome.line}],
                            "isError": false
                        }),
                    ),
                    Err(e) => respond(
                        &mut stdout,
                        &id,
                        serde_json::json!({
                            "content": [{"type": "text", "text": e}],
                            "isError": true
                        }),
                    ),
                }
            }
            _ => {
                if !is_notification {
                    respond_error(
                        &mut stdout,
                        &id,
                        -32601,
                        &format!("method not found: {method}"),
                    );
                }
            }
        }
    }
}
