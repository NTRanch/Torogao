//! `actor-mcp` — the MCP tool surface over the `actor-machine`
//! inspection core (`actor_machine::inspect`), built under the
//! Owner commission of 2026-12-04 (actor-machine inspection).
//!
//! Seven tools, all pure functions over the caller's snapshot
//! document — the server holds no state and writes nothing:
//!   actor_snapshot {snapshot}            -> snapshot doc + state hash
//!   actor_current  {snapshot}            -> current state + expiry
//!   actor_history  {snapshot}            -> history stack
//!   actor_pending  {snapshot}            -> pending requests, each
//!                                           with its guard verdict
//!   actor_evaluate {snapshot, request}   -> full guard evaluation
//!   actor_dry_run  {snapshot, request}   -> evaluation + predicted
//!                                           post-tick outcome
//!   actor_strategy {snapshot, probe?}    -> strategy assignment +
//!                                           branch evaluation
//!
//! Every answer is the inspection core's canonical document,
//! byte-identical to the `actor-inspect` CLI's output on the same
//! input. Domain refusals (the machine's and the inspection layer's
//! typed errors) return as `isError` results carrying the same text
//! the CLI prints. Only dispatch-level problems (unknown tool,
//! missing argument) become protocol errors.
//!
//! Transport and era posture follow the ghost programme's handler
//! pattern: rmcp =3.8.0, modern era only (2026-07-28), stdio.
//!
//! Mechanism only (Bloch law): no scene content, no assets.

#![forbid(unsafe_code)]

use std::borrow::Cow;
use std::process::ExitCode;
use std::sync::Arc;

use actor_machine::inspect::{
    current_doc, dry_run_doc, evaluate_doc, history_doc, pending_doc, probe_from_json, render,
    request_from_json, snapshot_doc, strategy_doc, Snapshot,
};
use actor_machine::{builtin_registry, ActorMachine};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, DiscoverResult,
    ErrorCode, ErrorData, Implementation, ListToolsResult, MetaObject, PaginatedRequestParams,
    ProtocolVersion, ServerCapabilities, ServerConfig as RmcpServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::async_rw::AsyncRwTransport;
use rmcp::{RoleServer, ServerHandler, ServiceExt};
use serde_json::{Map, Value};

/// Freshness hint for cacheable modern results (the tool catalog
/// is a compile-time constant).
const CACHE_TTL_MS: u64 = 3_600_000;

const SNAPSHOT_PROPS: &str = r#"
    "snapshot": {
      "type": "object",
      "description": "An actor-snapshot/1 document (see the actor-machine inspection surface)."
    }"#;

const REQUEST_PROPS: &str = r#",
    "request": {
      "type": "object",
      "description": "A change request: {target, mode (replace|push|pop|enter_director|exit_director), reason}.",
      "properties": {
        "target": {"type": "string"},
        "mode": {"type": "string"},
        "reason": {"type": "string"}
      },
      "required": ["target", "mode", "reason"],
      "additionalProperties": false
    }"#;

fn schema(required: &[&str], extra_props: &str) -> String {
    let required_json = required
        .iter()
        .map(|r| format!("\"{r}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "{{\n  \"type\": \"object\",\n  \"properties\": {{{SNAPSHOT_PROPS}{extra_props}\n  }},\n  \"required\": [{required_json}],\n  \"additionalProperties\": false\n}}"
    )
}

/// The static tool catalog. Every tool is born with a complete
/// inputSchema (a `properties` key always present), per the estate
/// conformance conventions.
fn actor_tools() -> Vec<Tool> {
    let snapshot_schema = schema(&["snapshot"], "");
    let request_schema = schema(&["snapshot", "request"], REQUEST_PROPS);
    let strategy_schema = schema(
        &["snapshot"],
        r#",
    "probe": {
      "type": "object",
      "description": "A probe hit: {context: {range_milli, facing_milli, target_guarding, target_airborne}, packet: {hp_damage, poise_damage, knockdown, stun_frames}}.",
      "properties": {
        "context": {"type": "object"},
        "packet": {"type": "object"}
      },
      "required": ["context", "packet"],
      "additionalProperties": false
    }"#,
    );
    let catalog: [(&str, &str, &String); 7] = [
        (
            "actor_snapshot",
            "Validate an actor-snapshot/1 document and return it in canonical form with its state hash.",
            &snapshot_schema,
        ),
        (
            "actor_current",
            "The snapshot machine's current state, with its expiry evaluation (duration, frames remaining, the duration-elapsed guard).",
            &snapshot_schema,
        ),
        (
            "actor_history",
            "The snapshot machine's history stack, oldest interrupted state first.",
            &snapshot_schema,
        ),
        (
            "actor_pending",
            "The snapshot machine's pending change requests, each with its guard verdict (applies, or blocked by a named guard).",
            &snapshot_schema,
        ),
        (
            "actor_evaluate",
            "Full guard evaluation of one change request against the snapshot machine: every guard with its observed value, the verdict, and the transition it would make.",
            &request_schema,
        ),
        (
            "actor_dry_run",
            "Dry-run one change request on a fork of the snapshot machine: the guard evaluation plus the predicted post-tick outcome (state hash, current state, new trace lines). The inspected machine is never mutated.",
            &request_schema,
        ),
        (
            "actor_strategy",
            "The strategy assignment the snapshot carries (which strategies are active, what selected them), plus — with a probe hit — the branch evaluation and the counterfactual under the other hit strategy.",
            &strategy_schema,
        ),
    ];
    catalog
        .iter()
        .map(|(name, summary, schema_json)| {
            let schema: Map<String, Value> =
                serde_json::from_str(schema_json).expect("catalog schemas are valid JSON");
            let mut wire = Tool::new(*name, *summary, Arc::new(schema));
            wire.annotations = Some(
                ToolAnnotations::new()
                    .read_only(true)
                    .destructive(false)
                    .idempotent(true)
                    .open_world(false),
            );
            wire
        })
        .collect()
}

/// The `_meta` every modern result carries: this server's identity.
fn server_info_meta() -> MetaObject {
    let mut meta = MetaObject::new();
    meta.insert(
        "io.modelcontextprotocol/serverInfo".to_owned(),
        serde_json::json!({"name": "actor-mcp", "version": env!("CARGO_PKG_VERSION")}),
    );
    meta
}

/// The MCP handler: stateless, every call a pure function of its
/// arguments over the `actor-machine` inspection core.
pub struct ActorHandler;

fn snapshot_arg(args: &Map<String, Value>) -> Result<(Snapshot, ActorMachine), String> {
    let raw = args
        .get("snapshot")
        .ok_or_else(|| "missing required argument: snapshot".to_owned())?;
    let text = serde_json::to_string(raw).map_err(|e| e.to_string())?;
    let snapshot = Snapshot::from_json(&text).map_err(|e| e.to_string())?;
    let registry = builtin_registry().map_err(|e| e.to_string())?;
    let machine = snapshot.to_machine(registry).map_err(|e| e.to_string())?;
    Ok((snapshot, machine))
}

fn request_arg(args: &Map<String, Value>) -> Result<actor_machine::ChangeRequest, String> {
    let raw = args
        .get("request")
        .ok_or_else(|| "missing required argument: request".to_owned())?;
    let text = serde_json::to_string(raw).map_err(|e| e.to_string())?;
    request_from_json(&text).map_err(|e| e.to_string())
}

fn ok_result(text: String) -> CallToolResponse {
    let structured: Option<Value> = serde_json::from_str(&text).ok();
    let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
    result.structured_content = structured;
    result.meta = Some(server_info_meta());
    CallToolResponse::Complete(result)
}

fn refusal_result(message: String) -> CallToolResponse {
    let mut result = CallToolResult::error(vec![ContentBlock::text(message)]);
    result.meta = Some(server_info_meta());
    CallToolResponse::Complete(result)
}

impl ServerHandler for ActorHandler {
    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(&[ProtocolVersion::V_2026_07_28])
    }

    fn get_info(&self) -> RmcpServerConfig {
        RmcpServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("actor-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "actor-machine inspection surface: read-only queries over \
                 actor-snapshot/1 documents — snapshot, current, history, \
                 pending, guard evaluation, dry-run, strategy. Pure \
                 functions over the supplied document; typed refusals \
                 return as isError results.",
            )
    }

    async fn discover(
        &self,
        _context: RequestContext<RoleServer>,
    ) -> Result<DiscoverResult, ErrorData> {
        let result = DiscoverResult::from_server_info(
            self.supported_protocol_versions().into_owned(),
            self.get_info(),
        )
        .with_ttl_ms(CACHE_TTL_MS)
        .with_cache_scope(rmcp::model::CacheScope::Public);
        Ok(result)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let mut result = ListToolsResult::with_all_items(actor_tools());
        result.ttl_ms = Some(CACHE_TTL_MS);
        result.cache_scope = Some(rmcp::model::CacheScope::Public);
        result.meta = Some(server_info_meta());
        Ok(result)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        const KNOWN_TOOLS: [&str; 7] = [
            "actor_snapshot",
            "actor_current",
            "actor_history",
            "actor_pending",
            "actor_evaluate",
            "actor_dry_run",
            "actor_strategy",
        ];
        if !KNOWN_TOOLS.contains(&&*request.name) {
            return Err(ErrorData::new(
                ErrorCode::METHOD_NOT_FOUND,
                format!("unknown tool: {}", request.name),
                None,
            ));
        }
        let args: Map<String, Value> = request.arguments.unwrap_or_default();
        let (snapshot, machine) = match snapshot_arg(&args) {
            Ok(pair) => pair,
            Err(message) => return Ok(refusal_result(message)),
        };
        match &*request.name {
            "actor_snapshot" => Ok(ok_result(render(&snapshot_doc(&machine)))),
            "actor_current" => Ok(ok_result(render(&current_doc(&machine)))),
            "actor_history" => Ok(ok_result(render(&history_doc(&machine)))),
            "actor_pending" => Ok(ok_result(render(&pending_doc(&machine)))),
            "actor_evaluate" => match request_arg(&args) {
                Ok(req) => Ok(ok_result(render(&evaluate_doc(&machine, &req)))),
                Err(message) => Ok(refusal_result(message)),
            },
            "actor_dry_run" => match request_arg(&args) {
                Ok(req) => match dry_run_doc(&machine, &req) {
                    Ok(doc) => Ok(ok_result(render(&doc))),
                    Err(e) => Ok(refusal_result(e.to_string())),
                },
                Err(message) => Ok(refusal_result(message)),
            },
            "actor_strategy" => {
                let probe = match args.get("probe") {
                    None => None,
                    Some(raw) => {
                        let text = match serde_json::to_string(raw) {
                            Ok(t) => t,
                            Err(e) => return Ok(refusal_result(e.to_string())),
                        };
                        match probe_from_json(&text) {
                            Ok(p) => Some(p),
                            Err(e) => return Ok(refusal_result(e.to_string())),
                        }
                    }
                };
                match strategy_doc(&snapshot, &machine, probe.as_ref()) {
                    Ok(doc) => Ok(ok_result(render(&doc))),
                    Err(e) => Ok(refusal_result(e.to_string())),
                }
            }
            _ => unreachable!("tool names are checked before dispatch"),
        }
    }
}

/// Serves the MCP face over stdio until EOF.
fn serve_stdio() -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("tokio runtime: {e}"))?;
    runtime.block_on(async move {
        let transport = AsyncRwTransport::new_server(tokio::io::stdin(), tokio::io::stdout());
        match ActorHandler.serve(transport).await {
            Ok(running) => running
                .waiting()
                .await
                .map(|_| ())
                .map_err(|e| format!("serve: {e}")),
            Err(rmcp::service::ServerInitializeError::ConnectionClosed(_)) => Ok(()),
            Err(e) => Err(format!("serve: {e}")),
        }
    })
}

fn main() -> ExitCode {
    match serve_stdio() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("actor-mcp: {e}");
            ExitCode::FAILURE
        }
    }
}
