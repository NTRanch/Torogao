//! `actor-mcp-probe` — the gate harness for `actor-mcp`: an rmcp
//! client (modern Discover) against the spawned server binary. Not
//! a shipped surface; it exists so the gates drive the real wire,
//! with the SDK performing the handshake.
//!
//!   actor-mcp-probe <server-bin> list
//!   actor-mcp-probe <server-bin> call <tool> <args-json-file>
//!
//! Prints one JSON document: for `list`, the tools array; for
//! `call`, {"is_error": ..., "content": [...], "structured": ...}.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation, JsonObject,
    ProtocolVersion,
};
use rmcp::service::{ClientLifecycleMode, ClientServiceExt, RoleClient, RunningService};
use rmcp::transport::TokioChildProcess;
use serde_json::Value;
use tokio::process::Command;

async fn connect(server_bin: &str) -> RunningService<RoleClient, ClientConfig> {
    let command = Command::new(server_bin);
    let (transport, _stderr) = TokioChildProcess::builder(command)
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn actor-mcp");
    let handler = ClientConfig::new(
        ClientCapabilities::default(),
        Implementation::new("actor-mcp-probe", env!("CARGO_PKG_VERSION")),
    );
    handler
        .serve_with_lifecycle(
            transport,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .expect("modern handshake")
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn run() -> Result<String, String> {
    let argv: Vec<String> = std::env::args().collect();
    let server_bin = argv
        .get(1)
        .ok_or("usage: actor-mcp-probe <server-bin> <list|call> [tool] [args-file]")?;
    let mut service = connect(server_bin).await;
    let out = match argv.get(2).map(String::as_str) {
        Some("list") => {
            let tools = service.list_all_tools().await.map_err(|e| e.to_string())?;
            serde_json::to_string(&tools).map_err(|e| e.to_string())?
        }
        Some("call") => {
            let tool = argv.get(3).ok_or("call needs a tool name")?;
            let args_text =
                std::fs::read_to_string(argv.get(4).ok_or("call needs an args JSON file")?)
                    .map_err(|e| e.to_string())?;
            let args_value: Value = serde_json::from_str(&args_text).map_err(|e| e.to_string())?;
            let arguments: JsonObject = args_value
                .as_object()
                .cloned()
                .ok_or("args file must hold a JSON object")?;
            let params = CallToolRequestParams::new(tool.clone()).with_arguments(arguments);
            let result = service.call_tool(params).await.map_err(|e| e.to_string())?;
            let doc = serde_json::json!({
                "is_error": result.is_error.unwrap_or(false),
                "content": serde_json::to_value(&result.content).map_err(|e| e.to_string())?,
                "structured": result.structured_content,
            });
            serde_json::to_string(&doc).map_err(|e| e.to_string())?
        }
        _ => {
            return Err("usage: actor-mcp-probe <server-bin> <list|call> [tool] [args-file]".into())
        }
    };
    let _ = service.close().await;
    Ok(out)
}

fn main() -> ExitCode {
    match run() {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("actor-mcp-probe: {e}");
            ExitCode::FAILURE
        }
    }
}
