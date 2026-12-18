//! The rmcp server for `torogao-cli mcp`: the tool registry
//! surface and handler dispatch.
//!
//! Domain logic does not move in the WS2-W5 migration — every
//! call delegates to the one registry (`registry::call_tool`),
//! exactly as the hand-rolled dispatcher did, and result shapes
//! are the baseline's: success payloads as canonical d-JSON text
//! content plus `structuredContent`; domain failures as `isError`
//! text carrying `{"error":{"code","message"}}`; the registry's
//! protocol-class failures (`unknown_tool`, `tool_disabled`,
//! `invalid_arguments`) as JSON-RPC `-32602` errors with the
//! stable code in `error.data.code`. Only the framing changes
//! sides of the seam: rmcp owns the envelope, the era guard (see
//! `mcp_guard`) owns the stdio front door, and this type owns
//! the surface.
//!
//! Modern-only posture lives in two places: the era guard
//! refuses `initialize` before the SDK sees it, and
//! [`ServerHandler::supported_protocol_versions`] pins this
//! handler to 2026-07-28, so `server/discover` advertises
//! exactly one version and the SDK validates every request's
//! `_meta` against it.
//!
//! `tools/list` parity note: the baseline's tool entries carried
//! the registry's `torogao:namespace` / `torogao:posture` (and,
//! for disabled tools, `torogao:gate`) keys inside `annotations`.
//! rmcp's `ToolAnnotations` is a closed type — it cannot carry
//! custom keys — so those three keys ride in the tool's `_meta`
//! instead, with the four standard hints in `annotations`
//! carrying the baseline's exact values. No information is lost;
//! its location moves (itemized in the WS2-W5 gate report).

use std::borrow::Cow;
use std::sync::Arc;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, CancelTaskParams, ContentBlock,
    CreateTaskResult, ErrorCode, ExtensionCapabilities, GetTaskParams, GetTaskResult,
    Implementation, InitializeResult, ListPromptsResult, ListResourceTemplatesResult,
    ListResourcesResult, ListToolsResult, MetaObject, PaginatedRequestParams, ProtocolVersion,
    ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, ResourceContents,
    ServerCapabilities, TASKS_EXTENSION_ID, Tool, ToolAnnotations, UpdateTaskParams,
};
use rmcp::service::RequestContext;
use rmcp::task_manager::{TaskExit, TaskManager, TaskOptions};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{Value, json};
use torogao_format::jsonfmt::to_d_json;

use crate::mcp_app;
use crate::registry;
use crate::registry_data::ToolMeta;

/// The registry's protocol-class error codes: the baseline
/// answered these as JSON-RPC `-32602` protocol errors; every
/// other registry failure is a domain `isError` tool result.
const PROTOCOL_ERROR_CODES: [&str; 3] = ["unknown_tool", "tool_disabled", "invalid_arguments"];

/// The server instructions, wired from the capability
/// doc's §1 draft (`docs/capabilities.md`): call/skip rules
/// and the two failure classes, 1,414 chars with a 198-char
/// first line.
const INSTRUCTIONS: &str = r#"Call torogao for torogao project work only: inspect and validate before any export or bake, read every refusal code by name, and never expect an export or disabled tool to change a project in place.
Torogao is the NTRanch character-animation editor's CLI MCP server: one registry of project inspection, validation, rig templates and export, governed expressions and characters, audio and viseme work, physics and effects, GLB mapping, scenes and Playroom sessions, tracking, video timelines, and writer tools over INP/INX projects.
Start read-only: project-info or inspect, then validate, list-states, list-templates, or pack-info for the governing lane pack. Call an export tool only when the caller names the output path or directory; its writes land only there, and the source project is never modified.
Skip torogao entirely for work that is not a torogao project, document, or registry artefact; answer from the working tree instead.
Disabled tools are declared for discovery only: a call returns the protocol error tool_disabled naming its gate, and no retry or alternate spelling lifts it.
Protocol failures (unknown_tool, invalid_arguments) arrive as JSON-RPC -32602 with the stable code in error.data.code; domain failures arrive as isError text carrying {"error":{"code","message"}}. Read the code by name and stop; never invent a project path, state name, or pack name that a read tool has not returned."#;

/// One registry entry as an rmcp `Tool`: the baseline's
/// hand-written schema served raw, so the schema delta is zero
/// by construction.
fn tool_definition(tool: &ToolMeta) -> Tool {
    let schema: Value = serde_json::from_str(tool.input_schema_json).unwrap_or(Value::Null);
    let Value::Object(schema_map) = schema else {
        unreachable!("registry schemas are objects");
    };
    let mut definition = Tool::new(
        tool.name.to_string(),
        tool.description.to_string(),
        Arc::new(schema_map),
    );
    definition.title = Some(tool.title.to_string());
    // The declared output schema, pinned from the handler's
    // actual success payload (`output_schemas`); the payload
    // itself already rides as `structuredContent` on every
    // success. The one tool with no entry is the disabled
    // `apply-fixes` — it has no success payload to pin.
    definition.output_schema = crate::output_schemas::output_schema(tool.name);
    definition.annotations = Some(ToolAnnotations::from_raw(
        None,
        Some(tool.posture == "read-only"),
        Some(false),
        Some(tool.posture != "export"),
        Some(false),
    ));
    let mut meta = serde_json::Map::new();
    meta.insert(
        "torogao:namespace".to_string(),
        Value::String(tool.namespace.to_string()),
    );
    meta.insert(
        "torogao:posture".to_string(),
        Value::String(tool.posture.to_string()),
    );
    if tool.posture == "disabled" {
        meta.insert(
            "torogao:gate".to_string(),
            Value::String(tool.gate.to_string()),
        );
    }
    if tool.name == "list-templates" {
        // The MCP Apps link (SEP-1865): the census board's
        // primary backing tool carries `_meta.ui.resourceUri`
        // on its definition; hosts read it from `tools/list`.
        if let Some(ui) = mcp_app::tool_ui_meta().remove("ui") {
            meta.insert("ui".to_string(), ui);
        }
    }
    definition.meta = Some(MetaObject(meta));
    definition
}

/// The baseline's dispatch, unchanged: one registry call, with
/// the result re-shaped into the baseline's wire classes.
fn call_tool(name: &str, arguments: &Value) -> Result<CallToolResult, ErrorData> {
    let result = registry::call_tool(name, arguments);
    if result.is_error {
        if PROTOCOL_ERROR_CODES.contains(&result.error_code.as_str()) {
            return Err(ErrorData::new(
                ErrorCode::INVALID_PARAMS,
                result.error_message.clone(),
                Some(json!({"code": result.error_code})),
            ));
        }
        let content = vec![ContentBlock::text(to_d_json(&result.error_json()))];
        return Ok(CallToolResult::error(content));
    }
    let content = vec![ContentBlock::text(to_d_json(&result.payload))];
    let mut outcome = CallToolResult::success(content);
    outcome.structured_content = Some(result.payload);
    Ok(outcome)
}

/// The server handler. The baseline served sequentially; the
/// registry is stateless per call (handlers read project files
/// from disk), so dispatch runs on a blocking thread and calls
/// may proceed concurrently without shared state.
/// The CLI MCP handler. Stateless for tools (every call delegates
/// to the one registry); the one piece of state is the MCP Tasks
/// store (rmcp's `TaskManager`), which exists only so declaring
/// clients can hold durable handles over the heavy tools named by
/// the `crate::tasks` policy.
#[derive(Clone, Default)]
pub struct CliServer {
    tasks: TaskManager,
}

impl ServerHandler for CliServer {
    fn get_info(&self) -> InitializeResult {
        // The baseline's serverInfo: name "torogao", title
        // "Torogao", version = this crate's version (the MCP
        // serverInfo convention; the registry version is the
        // tool-surface constant, a separate domain version).
        let mut server_info = Implementation::default();
        server_info.name = "torogao".to_string();
        server_info.title = Some("Torogao".to_string());
        server_info.version = env!("CARGO_PKG_VERSION").to_string();
        let mut info = InitializeResult::default();
        info.protocol_version = ProtocolVersion::V_2026_07_28;
        let mut capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .build();
        let mut extensions = ExtensionCapabilities::new();
        extensions.insert(
            mcp_app::UI_EXTENSION_ID.to_string(),
            mcp_app::extension_settings(),
        );
        // MCP Tasks (SEP-2663): advertised with empty settings —
        // support, no options. The service layer gates tasks/*
        // and task results on the client's per-request
        // declaration; see `crate::tasks` for the tool policy.
        extensions.insert(TASKS_EXTENSION_ID.to_string(), serde_json::Map::new());
        capabilities.extensions = Some(extensions);
        info.capabilities = capabilities;
        info.server_info = server_info;
        info.instructions = Some(INSTRUCTIONS.to_string());
        info
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(&[ProtocolVersion::V_2026_07_28])
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult {
            tools: registry::list_tools()
                .iter()
                .map(|t| tool_definition(t))
                .collect(),
            ..Default::default()
        })
    }

    /// No prompts are defined: the era-correct answer is an
    /// empty list, not a protocol error (capability doc §6.5;
    /// the era guard forwards the method to this handler).
    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        Ok(ListPromptsResult::default())
    }

    /// No resource templates are defined (the one resource is
    /// a fixed URI): an empty list, as for prompts.
    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        Ok(ListResourceTemplatesResult::default())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(ListResourcesResult {
            resources: vec![mcp_app::board_resource()],
            ..Default::default()
        })
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        if request.uri != mcp_app::BOARD_URI {
            return Err(ErrorData::invalid_params(
                format!("unknown resource: {}", request.uri),
                None,
            ));
        }
        let outcome = tokio::task::spawn_blocking(mcp_app::render_board).await;
        match outcome {
            Ok(html) => Ok(
                ReadResourceResult::new(vec![ResourceContents::TextResourceContents {
                    uri: mcp_app::BOARD_URI.to_string(),
                    mime_type: Some(mcp_app::APP_MIME_TYPE.to_string()),
                    text: html,
                    meta: Some(mcp_app::resource_ui_meta()),
                }])
                .into(),
            ),
            Err(join) => Err(ErrorData::internal_error(
                format!("render task failed: {join}"),
                None,
            )),
        }
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = request.name.to_string();
        let arguments = Value::Object(request.arguments.unwrap_or_default());
        // MCP Tasks (SEP-2663), additive path: a client that
        // declared the extension on this request, calling a
        // policy-eligible heavy tool (`crate::tasks`), gets a
        // CreateTaskResult; the work runs under the TaskManager
        // and the terminal tasks/get inlines the very result the
        // synchronous path returns. Every other call — undeclared
        // client, or a fast tool — keeps the synchronous path
        // below, byte for byte. (The service layer additionally
        // refuses a task result to an undeclared client with
        // -32021, so this branch cannot leak a handle.)
        let declared = context
            .client_capabilities()
            .is_some_and(|caps| caps.supports_tasks());
        if declared && crate::tasks::is_task_eligible(&name) {
            let task = self.tasks.spawn(
                TaskOptions::new()
                    .with_ttl_ms(crate::tasks::TTL_MS)
                    .with_poll_interval_ms(crate::tasks::POLL_MS),
                move |ctx| {
                    Box::pin(async move {
                        let outcome =
                            tokio::task::spawn_blocking(move || call_tool(&name, &arguments)).await;
                        // Cooperative cancel: the registry call is
                        // blocking and cannot be interrupted, so a
                        // cancel that landed while it ran discards
                        // the result instead of delivering it.
                        if ctx.is_cancel_requested() {
                            return Err(TaskExit::Cancelled);
                        }
                        match outcome {
                            Ok(result) => result.map_err(TaskExit::Error),
                            Err(join) => Err(TaskExit::Error(ErrorData::internal_error(
                                format!("tool task failed: {join}"),
                                None,
                            ))),
                        }
                    })
                },
            );
            return Ok(CallToolResponse::Task(CreateTaskResult::new(task)));
        }
        let outcome = tokio::task::spawn_blocking(move || call_tool(&name, &arguments)).await;
        match outcome {
            Ok(result) => result.map(CallToolResponse::from),
            Err(join) => Err(ErrorData::internal_error(
                format!("tool task failed: {join}"),
                None,
            )),
        }
    }

    /// SEP-2663 `tasks/get`: the TaskManager's current state,
    /// with the terminal result/error inlined. Unknown ids are
    /// the manager's `-32602` refusal.
    async fn get_task(
        &self,
        request: GetTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetTaskResult, ErrorData> {
        Ok(GetTaskResult::new(self.tasks.get_task(&request.task_id)?))
    }

    /// SEP-2663 `tasks/update`: deliver `inputResponses` to the
    /// running operation; unknown keys are ignored by the manager
    /// per spec.
    async fn update_task(
        &self,
        request: UpdateTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        self.tasks
            .update_task(&request.task_id, request.input_responses)
    }

    /// SEP-2663 `tasks/cancel`: cooperative — the manager records
    /// the intent and the operation settles the task.
    async fn cancel_task(
        &self,
        request: CancelTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        self.tasks.cancel_task(&request.task_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_definitions_cover_the_registry_with_baseline_hints() {
        let tools = registry::list_tools();
        // Coverage is equality with the registry's own list;
        // the count derives from the live registry, never a
        // pinned literal (post-cure discipline, 2026-12-07).
        assert_eq!(tools.len(), crate::registry_data::TOOL_META.len());
        for tool in &tools {
            let definition = tool_definition(tool);
            assert_eq!(definition.name.as_ref(), tool.name);
            assert_eq!(definition.title.as_deref(), Some(tool.title));
            let annotations = definition.annotations.expect("annotations");
            assert_eq!(
                annotations.read_only_hint,
                Some(tool.posture == "read-only")
            );
            assert_eq!(annotations.destructive_hint, Some(false));
            assert_eq!(annotations.idempotent_hint, Some(tool.posture != "export"));
            assert_eq!(annotations.open_world_hint, Some(false));
            let meta = definition.meta.expect("meta");
            assert_eq!(meta["torogao:namespace"], json!(tool.namespace));
            assert_eq!(meta["torogao:posture"], json!(tool.posture));
            assert_eq!(
                meta.contains_key("torogao:gate"),
                tool.posture == "disabled"
            );
            // Every enabled tool declares the output schema
            // pinned from its handler's success payload; the
            // disabled tool has no success payload and declares
            // none.
            assert_eq!(
                definition.output_schema.is_some(),
                tool.posture != "disabled",
                "tool '{}' output schema presence",
                tool.name
            );
            // The schema is the baseline's own, byte-for-byte as a
            // canonical value.
            let baseline_schema: Value =
                serde_json::from_str(tool.input_schema_json).expect("schema parses");
            assert_eq!(
                Value::Object((*definition.input_schema).clone()),
                baseline_schema
            );
        }
    }

    #[test]
    fn instructions_are_wired_from_the_capability_doc() {
        let info = CliServer::default().get_info();
        let text = info.instructions.expect("instructions are set");
        assert_eq!(text.chars().count(), 1414);
        assert_eq!(
            text.lines().next().expect("first line").chars().count(),
            198
        );
        assert!(text.starts_with("Call torogao for torogao project work only:"));
    }

    #[test]
    fn protocol_error_classes_map_to_invalid_params_with_code_data() {
        let outcome = call_tool("no-such-tool", &json!({}));
        let err = outcome.expect_err("unknown tool is a protocol error");
        assert_eq!(err.code, ErrorCode::INVALID_PARAMS);
        assert_eq!(err.data, Some(json!({"code": "unknown_tool"})));
        let outcome = call_tool("apply-fixes", &json!({"project": "x.inx"}));
        let err = outcome.expect_err("disabled tool is a protocol error");
        assert_eq!(err.data, Some(json!({"code": "tool_disabled"})));
    }

    #[test]
    fn domain_failures_are_is_error_results() {
        let outcome = call_tool("inspect", &json!({"project": "/nonexistent/nope.inx"}))
            .expect("domain failure is a result, not a protocol error");
        assert_eq!(outcome.is_error, Some(true));
        assert_eq!(outcome.structured_content, None);
    }
}
