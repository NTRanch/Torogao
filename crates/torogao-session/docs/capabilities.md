# Capability doc — torogao-session

- **Server:** torogao-session — served as `torogao-editor-interop` 0.1.0 (workspace version 0.6.0)
- **Implementation:** rmcp
- **Protocol era:** 2026-07-28
- **Transport:** in-process in `torogao-app` (the session host); no standalone stdio binary
- **Surface of record:**
  - **SOURCE-DERIVED — no live probe exists.** This crate is library-only: it has no binary, no `/opt` home, and no card in `/opt/torogao/specs/` (the one card/server.json pair there covers the CLI server only).
  - It is served in-process by `torogao-app` (`crates/torogao-app/src/main.rs`: `--session-serve <model.inx> --session-dir <dir>`; host in `crates/torogao-app/src/session_host.rs`), which requires a live model, a session directory, and a capability-token handshake before any list call is reachable.
  - Probing it live would mean building and running `torogao-app` against a real project — outside this doc lane's list-only probe discipline — so every claim below rests on source in this tree, named by file, and is labelled source-derived wherever the distinction matters.
  - Source of record: `crates/torogao-session/src/mcp_server.rs`, `registry.rs`, `session.rs`, `state.rs` on `main` (tip `ef816e3b`), read 2026-12-11.
- **Evidence rule:** every claim below traces to source in this tree — file named where it matters. No live-probe claim is made anywhere in this doc.
- **Scope:** this doc is descriptive and prescriptive only; it changes no code.
- **Placement note:** this doc lives in the crate's own docs (`crates/torogao-session/docs/capabilities.md`), not the repo-root docs, because the server has no repo-level surface of its own — no binary, no card, no `/opt` home; its surface exists only inside `torogao-app`.
- **Count note:** the registry carries **9 tools**, not 7 — the two beyond the commonly listed seven are `play_control` and `session_verify` (source: `registry()` in `crates/torogao-session/src/registry.rs`; the crate's own drift test asserts the 9-tool set against the generated A2A card).

---

## Format spec — the fixed section set for every fleet capability doc

- Every fleet MCP server carries one capability doc in its repo's docs, following this exact section set, in this order:
  - **0. Header**
    - Server name, version, registry name, implementation, protocol era, transport
    - The surface of record (installed binary / card / specs) and the date of the probe the doc rests on
    - Example:
    ```markdown
    # Capability doc — torogao-session

    - **Server:** torogao-session — served as `torogao-editor-interop` 0.1.0
    - **Implementation:** rmcp
    - **Protocol era:** 2026-07-28
    - **Transport:** in-process in `torogao-app`
    - **Surface of record:** SOURCE-DERIVED from `crates/torogao-session/src/` (read date 2026-12-11); no live probe surface exists
    ```
  - **1. Instructions**
    - The server's `instructions` string, drafted to the surveyed pattern (see the fleet instructions survey)
    - First line ≤ 250 chars carrying the key rule (some clients show only the first 250 chars of a deferred server's first line)
    - Call rules paired with skip rules
    - Failure behaviour stated
    - Total ≤ 2,048 chars (the known client truncation ceiling)
    - The doc prints the string verbatim and its two counts
    - Example (excerpt — the string as entered, first and last lines shown):
    ```json
    "instructions": "Use torogao-session only inside a live torogao-app session: read editor_state first, present the session capability token in every request's _meta, and mutate only through session_apply_op with a fresh base_hash.\n…\nA refusal is a JSON-RPC -32000 error with data.refusal naming the code (for example TG-SES-STALE or TG-SES-NO-HOST): re-read state on TG-SES-STALE, and stop on a decide() deny - there is no override."
    ```
  - **2. Capability declarations**
    - Field by field, alphabetical (completions, experimental, extensions, logging, prompts, resources, tools)
    - Current declaration (from a live discover/probe or the code)
    - Recommended declaration
    - The behaviour that backs it — or why it stays undeclared
    - No recommended declaration without the behaviour that backs it
    - Example (one field, entered as torogao-session enters it):
    ```json
    "tools": {}
    ```
    - Example (the field's doc entry):
    ```markdown
    - **Current:** declared `{}` (source: `get_info` enables tools only)
    - **Recommended:** keep `{}`
    - **Why:** 9 tools served from the one registry; no `listChanged` (the list is static per build).
    ```
  - **3. Per-tool annotations**
    - A table over *every* tool from a live `tools/list` — or, where no live surface exists, over the source registry that generates `tools/list`, labelled as such
    - The four hints (readOnly, destructive, idempotent, openWorld)
    - Current value (or "unset → spec default") and recommended value
    - Each justified by what the tool does in code
    - The meaning of each hint, with its spec citation
    - Example (one tool's row, and the profile it comes from):
    ```markdown
    | editor_state | T | F | T | F | Full session snapshot: project, scene, selection, viewport, all parameters, state hash, genesis hash, op-log head. |
    ```
    ```json
    "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
    ```
  - **4. Completions candidates**
    - Which prompt arguments / resource-template variables should complete, and from which server-held set
    - If no surface exists where completions apply, the doc says so plainly, with the evidence
    - Example (the exchange a candidate would serve):
    ```json
    → { "method": "completion/complete",
        "params": {
          "ref": { "type": "ref/prompt", "name": "recall" },
          "argument": { "name": "note", "value": "dec" } } }

    ← { "result": { "completion": {
          "values": ["decisions.md", "december-walk.md"],
          "total": 2, "hasMore": false } } }
    ```
    - Example (the no-surface verdict, as this doc states it):
    ```markdown
    - **Verdict: none.** The handler defines no prompts and no resource templates in source — there is no argument surface a `completion/complete` handler could serve.
    ```
  - **5. Structured-output candidates**
    - Which tools should declare `outputSchema` and return `structuredContent` (schema shape sketched for the top candidates)
    - Which stay text, and why
    - Example (one candidate's declaration):
    ```json
    "outputSchema": { "type": "object", "properties": { "state_hash": { "type": "string" }, "genesis_hash": { "type": "string" } }, "required": ["state_hash"] }
    ```
  - **6. Gaps summary**
    - The delta between current and recommended, ordered by value
    - The implementation backlog this doc creates
    - Example (one gap entry):
    ```markdown
    - **1. The posture formula annotates the one mutation path as idempotent.**
      - `session_apply_op` carries idempotent T although a repeat with the same `base_hash` refuses TG-SES-STALE.
      - Fix: per-tool annotation overrides beside the formula in `tool_for`.
    ```

---

## 1. Instructions

- **Current state: none.**
  - In source, `get_info` (`crates/torogao-session/src/mcp_server.rs`, `impl ServerHandler for SessionServer`) builds the discover result with protocol version, `enable_tools()` capabilities, server info (`torogao-editor-interop` 0.1.0), and the session handle in `_meta` (`torogao/session`, `torogao/genesis_hash`, `torogao/state_hash`, `torogao/tools`) — no `instructions` field is set.
  - The handler keeps no per-connection state; clients present the capability token in every request's `_meta`, checked by the crate's `mcp_guard` before anything reaches the handler.
- **Counts:** 1,243 chars total; first line 212 chars.
- **Cite:** [MCP schema — `instructions` on the discover/initialize result](https://modelcontextprotocol.io/specification/2026-07-28/schema)
- **What you enter:**

```json
"instructions": "Use torogao-session only inside a live torogao-app session: read editor_state first, present the session capability token in every request's _meta, and mutate only through session_apply_op with a fresh base_hash.\nTorogao-session is the live editor-state interop surface served in-process by torogao-app (server name torogao-editor-interop): editor_state, scene_hierarchy, selection_context, and param_state read the one live session; play_state and play_control drive its animation player; session_verify replays the op log; session_compile emits the canonical session record.\nRead before you write: take state_hash from editor_state or the discover handle as base_hash, and re-read after any refusal. session_apply_op is the only mutation path - one typed op (param_set, node_set_visible, node_set_transform, selection_set, viewport_set), gated by session auth, base_hash freshness, and the AUTH-D2 decide() gate, whose deny is final.\nSkip this server when no torogao-app session is live; use the torogao CLI server for files on disk instead.\nA refusal is a JSON-RPC -32000 error with data.refusal naming the code (for example TG-SES-STALE or TG-SES-NO-HOST): re-read state on TG-SES-STALE, and stop on a decide() deny - there is no override."
```

- **Draft status: WIRED 2026-12-11** — the string above is set verbatim in `get_info` (`INSTRUCTIONS` in `crates/torogao-session/src/mcp_server.rs`) on branch `pax/torogao-mcp-features-20261211` (NSFW MCP feature wave); a unit test pins both counts. Not yet on `main`.

## 2. Capability declarations

- **Source:** `get_info` in `crates/torogao-session/src/mcp_server.rs` (source-derived; no live discover was possible — see the header).
- **Current declarations, as built in source:**

```json
"capabilities": {
  "tools": {}
}
```

- **Net:**
  - The declared set is minimal and honest: tools only.
  - The discover result's real richness is outside `capabilities` — the session handle in `_meta` — and the capability-class gap is the missing `instructions` (§1).

### completions

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - No surface exists for completions to attach to: the handler defines no prompts and no resources or resource templates in source (see §4).
  - Declaring it would promise a handler with nothing to complete.
- **Cite:** [MCP — Completion](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/completion)
- **What you enter** (only if a surface existed — torogao-session enters nothing):

```json
"completions": {}
```

### experimental

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server offers no experimental, non-standard capability in the `capabilities` object.
  - Its non-standard surface — the session handle (`torogao/session`, `torogao/genesis_hash`, `torogao/state_hash`, `torogao/tools`) — rides in the discover result's `_meta`, and the per-tool `torogao:namespace` / `torogao:posture` / `torogao:gate` keys ride in each tool's `_meta`; neither is a capability declaration, and neither needs the `experimental` map to be honest.
- **Cite:** [MCP schema — `experimental` capability map](https://modelcontextprotocol.io/specification/2026-07-28/schema)
- **What you enter** (torogao-session enters nothing):

```json
"experimental": {}
```

### extensions

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - Unlike its CLI sibling, this server declares no `io.modelcontextprotocol/ui` extension and serves no App resource in source.
  - Nothing to keep and nothing to add.
- **Cite:** [MCP — Extensions overview](https://modelcontextprotocol.io/extensions/overview)
- **What you enter** (torogao-session enters nothing):

```json
"extensions": { "io.modelcontextprotocol/ui": { "mimeTypes": ["text/html;profile=mcp-app"] } }
```

### logging

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The handler emits no `notifications/message` in source.
  - Logging is also deprecated in the 2026-07-28 era.
  - Nothing to declare.
- **Cite:** [MCP — Logging](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/logging)
- **What you enter** (torogao-session enters nothing):

```json
"logging": {}
```

### prompts

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The handler defines no prompts in source; `SessionServer` implements only `get_info`, `list_tools`, and `call_tool`.
  - Its guidance to callers belongs in `instructions` (§1), not in prompt templates it does not have.
- **Cite:** [MCP — Prompts](https://modelcontextprotocol.io/specification/2026-07-28/server/prompts)
- **What you enter** (torogao-session enters nothing):

```json
"prompts": { "listChanged": false }
```

### resources

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The handler serves no resources in source — session state is exposed through tools (`editor_state` and its siblings), not through resource reads.
  - Declaring `resources` would promise a `list_resources` the handler does not implement.
- **Cite:** [MCP — Resources](https://modelcontextprotocol.io/specification/2026-07-28/server/resources)
- **What you enter** (torogao-session enters nothing):

```json
"resources": {}
```

### tools

- **Current:** declared `{}` (source: `ServerCapabilities::builder().enable_tools()`)
- **Recommended:** keep `{}`
- **Why:**
  - Backed in source: 9 tools served from the one registry (`registry()` in `crates/torogao-session/src/registry.rs`), which also generates the A2A agent card — the crate's own test asserts the two name sets match.
  - No `listChanged` — the tool list cannot change within a build, so the flag's absence is accurate.
- **Cite:** [MCP — Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- **What you enter:**

```json
"tools": {}
```

## 3. Per-tool annotations

- **Source:** the source registry that generates `tools/list` — **9 tools** (source-derived; no live `tools/list` exists to probe — see the header).
- **In source** (`tool_for` in `crates/torogao-session/src/mcp_server.rs`): the hints are *derived from the registry posture*, with the same formula as the CLI sibling:
  - `readOnlyHint` = (posture == `read-only`)
  - `destructiveHint` = false, always
  - `idempotentHint` = (posture != `export`) — and no session tool carries the `export` posture, so **every** session tool is annotated idempotent T
  - `openWorldHint` = false, always
  - The registry's `namespace`, `posture`, and `gate` fields ride in the tool's `_meta` as `torogao:namespace` / `torogao:posture` / `torogao:gate` (the gate is present on all nine here, not only on gated postures).
- **Defaults:** "spec default" never applies on this surface, because the formula sets all four hints for every tool.
- **Cite:** [MCP — Tools (annotations)](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- **What you enter — the read-only profile:**

```json
"annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
```

- **What you enter — the non-read profile** (the formula's output for the `write`, `record`, and `session` postures):

```json
"annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
```

- **What each hint means** (spec wording, [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)):
  - **`readOnlyHint`** — if true, the tool does not modify its environment.
    - Default when omitted: **false**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **`destructiveHint`** — if true, the tool may perform destructive updates to its environment; if false, the tool performs only additive updates.
    - Meaningful only when `readOnlyHint` is false.
    - Default when omitted: **true**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **`idempotentHint`** — if true, calling the tool repeatedly with the same arguments will have no additional effect on its environment.
    - Meaningful only when `readOnlyHint` is false.
    - Default when omitted: **false**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **`openWorldHint`** — if true, the tool may interact with an "open world" of external entities; if false, the tool's domain of interaction is closed.
    - The schema's own example: the world of a web search tool is open, whereas that of a memory tool is not.
    - Default when omitted: **true**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **Standing caveat (the schema's own note):** all annotation properties are *hints* — they are not guaranteed to faithfully describe tool behaviour, and clients should never make tool-use decisions based on annotations received from untrusted servers.
    - Cite: [MCP — Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)

### All 9 tools (source-derived values; recommendations in the verdicts)

| Tool | readOnly | destructive | idempotent | openWorld | Justification (from the registry definitions in `crates/torogao-session/src/registry.rs`) |
|---|---|---|---|---|---|
| editor_state | T | F | T | F | Full session snapshot: project, scene, selection, viewport, all parameters with values and declared ranges, state hash, genesis hash, op-log head. Posture `read-only`. |
| scene_hierarchy | T | F | T | F | Node tree: id, name, kind, parent, visible, zsort, child counts; count-capped at 4096 nodes, `parent` pages one subtree. Posture `read-only`. |
| selection_context | T | F | T | F | Per selected node: its record, ancestors, children, bound parameters with current values, and zsort neighbours. Posture `read-only`. |
| param_state | T | F | T | F | One parameter (by `name`) or all: value, min, max, and binding summary. Posture `read-only`. |
| play_state | T | F | T | F | Playing/paused/stopping, current animation, playhead frame and step, loop state, speed, applied expression/state, live evaluation output hash; served from the app host's live player. Posture `read-only`. |
| session_verify | T | F | T | F | Replays the session op log against genesis in-process; reports chain status, replayed hash, live hash, equality. Posture `read-only`. |
| play_control | F | F | **T → F** | F | `play \| pause \| stop \| seek \| step \| apply_state` against the live player; drives evaluation only, authors nothing, never op-logged. Posture `session`. Idempotent F recommended: `step` advances the playhead and `play` starts motion — a repeat is a new effect, not a no-op; only `seek` to a fixed frame converges. |
| session_apply_op | F | **F → T** | **T → F** | F | One typed mutation op (`param_set \| node_set_visible \| node_set_transform \| selection_set \| viewport_set`); the only mutation path. Posture `write`. Destructive T recommended: an op overwrites live editor state (a parameter value, a transform, visibility) — an overwrite of existing data, the spec's own destructive example. Idempotent F recommended: a repeat with the same `base_hash` refuses TG-SES-STALE once the first op lands, and that refusal is information the caller must see, not a silent no-op. |
| session_compile | F | F | T | F | Emits `base.ron` + `ops.jsonl` + `project.ron` + `session.json` into `out_dir`; refuses TG-SES-UNCAPTURABLE / TG-SES-LOG-CHAIN and writes nothing on refusal. Posture `record`. Keep current: re-emitting the same session to the same directory converges to the same record (a fresh replay must reproduce the live state hash exactly), so idempotent T is exact; the write is a record emission, not an overwrite of live state, so destructive F stands — with the caveat that re-using an `out_dir` replaces the record files there. |

- **Verdict — read-only tools (6):** the T/F/T/F profile is correct for every one; each is a pure read over the live session state (or, for `session_verify`, a pure in-process replay that reports hashes and changes nothing). No change recommended.
- **openWorld F is correct for all 9:** the surface interacts only with the one live session it serves, never with an external or open set of entities.
- **Structural note:** because the hints are a pure function of posture, and the posture set here (`read-only`, `session`, `write`, `record`) contains no `export`, the formula's idempotent rule degenerates to "always T" on this surface — the two corrections above cannot be expressed without per-tool overrides in `tool_for`. That is §6 gap 1.

## 4. Completions candidates

- **Verdict: none — plainly, with the evidence.**
- **Why:**
  - Completions attach to prompt arguments and resource-template variables.
  - The handler defines no prompts and no resources or resource templates in source; `SessionServer` implements only `get_info`, `list_tools`, and `call_tool`.
  - There is no argument surface a `completion/complete` handler could serve, so the `completions` capability stays undeclared (§2).
- **The near-miss worth recording:**
  - `param_state`'s `name` argument and `session_apply_op`'s op fields are chosen from server-held sets (the live session's parameters and nodes), which *look* like completions candidates.
  - But completions do not apply to tool arguments — only to prompt arguments and resource-template variables.
  - The session-held sets are already served, correctly, by the read tools (`param_state`, `scene_hierarchy`, `selection_context`).
  - Until this server grows prompts: nothing to build.
- **Cite:** [MCP — Completion](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/completion)
- **What you enter** (the exchange shape, for when a surface exists — torogao-session serves none today):

```json
→ { "method": "completion/complete",
    "params": {
      "ref": { "type": "ref/prompt", "name": "recall" },
      "argument": { "name": "note", "value": "dec" } } }

← { "result": { "completion": {
      "values": ["decisions.md", "december-walk.md"],
      "total": 2, "hasMore": false } } }
```

## 5. Structured-output candidates

- **The finding inverts the usual gap (source-derived):**
  - Every successful call returns its payload via `CallToolResult::structured(payload)` in `call_tool` (`crates/torogao-session/src/mcp_server.rs`) — the rmcp constructor that carries the payload as `structuredContent`.
  - None of the 9 tools declares an `outputSchema` (`tool_for` sets name, title, annotations, and `_meta` only).
- **Failures are not results at all on this surface:**
  - A refusal is a JSON-RPC error: `-32000`, the refusal's message, and `data: {"refusal": <code>}` — the baseline's error frame, preserved exactly.
  - That is a stronger machine shape than an `isError` text result, and correctly so for a gated mutation surface.
- **Recommendation:** declare `outputSchema` — the emission already exists; the declaration is what lets clients validate and consume the payload as data.
- **Cite:** [MCP — Tools (`outputSchema` / `structuredContent`)](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- **Update 2026-12-11 (feature wave, branch `pax/torogao-mcp-features-20261211`):** `outputSchema` is now declared for **all 9 tools** (`output_schema_for` in `crates/torogao-session/src/mcp_server.rs`), pinned from the actual `Host::call_tool` payload constructions in `crates/torogao-session/src/host.rs` — which correct the sketches below where they differ: `editor_state`'s `scene` is the scene *name string* (plus `node_count`, `nodes_by_kind`, `selection`, `op_log_len`, `op_log_head`); `session_verify` also carries `chain_intact`; `session_compile` returns `{genesis_hash, final_hash, ops_applied, record}` (not `out_dir`/`state_hash`); `session_apply_op` returns `{seq, pre, post, state_hash, verdict}` (not `pre_hash`/`post_hash`). `param_state` declares no `required` — its named and all-parameters shapes share no key.

- **Candidate 1 — editor_state** (the snapshot every session starts and re-reads)
  - State format `torogao-editor-state/1` (`STATE_FORMAT` in `crates/torogao-session/src/state.rs`).
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "format": { "type": "string" }, "state_hash": { "type": "string" }, "genesis_hash": { "type": "string" }, "scene": { "type": "object" }, "params": { "type": "object" } }, "required": ["format", "state_hash"] }
```

- **Candidate 2 — session_verify** (the replay verdict is three values and a boolean)
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "replayed_hash": { "type": "string" }, "live_hash": { "type": "string" }, "equal": { "type": "boolean" } }, "required": ["replayed_hash", "live_hash", "equal"] }
```

- **Candidate 3 — session_compile** (the record's location and its reproduced hash are the receipt)
  - Shape per `CompileOutcome` in `crates/torogao-session/src/session.rs`, to be pinned at implementation time.
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "out_dir": { "type": "string" }, "state_hash": { "type": "string" } }, "required": ["out_dir", "state_hash"] }
```

- **Candidate 4 — session_apply_op** (the receipt is the op-log entry: pre/post hashes)
  - Shape per `LogEntry` in `crates/torogao-session/src/session.rs`, to be pinned at implementation time.
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "pre_hash": { "type": "string" }, "post_hash": { "type": "string" } } }
```

- **The remaining reads** (scene_hierarchy, selection_context, param_state, play_state) and `play_control`:
  - Follow the same pattern at lower urgency — declare once the shape is pinned.
- **What stays protocol, deliberately: refusals.**
  - A refusal here is already machine-shaped (`-32000` + `data.refusal` naming the code: TG-SES-STALE, TG-SES-NO-HOST, TG-SES-UNCAPTURABLE, TG-SES-LOG-CHAIN, or a decide() deny).
  - No schema work is needed or wanted on that path.

## 6. Gaps summary — the backlog this doc creates, ordered by value

- **Update 2026-12-11 (feature wave, branch `pax/torogao-mcp-features-20261211`):** gaps 1–3 below are **implemented on the branch** — per-tool annotation overrides in `tool_for` (`session_apply_op` now F/T/F/F, `play_control` idempotent F; every other tool keeps the posture formula), the §1 instructions wired in `get_info`, and `outputSchema` declared for all 9 tools (§5 update). Gap 4 (no live probe surface) remains, unchanged — it is an observability gap, not a behaviour gap. Nothing else is outstanding from this doc.

- **1. The posture formula annotates the one mutation path as idempotent — and as the surface's only write, it is the hint a client will act on.**
  - `session_apply_op` carries idempotent T (a repeat refuses TG-SES-STALE, it does not converge) and destructive F (an op overwrites live editor state).
  - `play_control` carries idempotent T although `step` and `play` have fresh effects on every call.
  - The cause is structural: with no `export` posture in this registry, the shared formula's idempotent rule (`posture != export`) is T for everything.
  - Fix: per-tool annotation overrides in `tool_for` for `session_apply_op` (F/T/F/F) and `play_control` (idempotent F), per §3.
- **2. No `instructions` — on the one surface where the call rules are safety-relevant.**
  - The token-in-`_meta` rule, the read-before-write `base_hash` discipline, and the decide()-deny-is-final rule are exactly what the field exists to carry; today a client learns them only from refusals.
  - Fix: set the §1 string in `get_info`. One string, no surface change.
- **3. `outputSchema` declared on 0 of 9 tools while every success already returns `structuredContent`.**
  - The payload discipline exists; the declaration doesn't.
  - Fix: pin each tool's return shape and declare it, `editor_state` and `session_verify` first (§5). Pure declaration work against an existing behaviour.
- **4. No live probe surface exists for this server — the doc itself is the evidence.**
  - Library-only, in-process, token-gated, and model-bound: no list-only probe can reach it without standing up a full `torogao-app` session.
  - That is a defensible design for an editor-interop surface, but it means this surface's conformance can only ever be source-audited (or probed by a dedicated session-host harness, which would be its own commission).
  - Recorded as a gap of observability, not of behaviour: nothing to fix in the server; the follow-on, if wanted, is a probe harness, not a code change.
- **Everything else in source needs no work:**
  - The capability declarations (tools only, honestly minimal)
  - The six read-only tools' annotations
  - The absence of completions, prompts, and resources
  - The refusal frame (`-32000` + `data.refusal`), which is better shaped than the fleet's usual `isError` text
