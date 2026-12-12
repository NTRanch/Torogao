# Capability doc — torogao

- **Server:** torogao 0.6.0 (`io.github.NTRanch/torogao`)
- **Implementation:** rmcp
- **Protocol era:** 2026-07-28
- **Transport:** stdio
- **Surface of record:**
  - The installed server at `/opt/torogao/bin/torogao` (invocation `/opt/torogao/bin/torogao mcp`, per `/opt/torogao/specs/server.json` + `agent-card.json`, generated 2026-12-10 by bespoke 0.2.0 from source commit `d8c214ad`)
  - This repo's source on `main` (tip `ef816e3b`)
- **Evidence rule:** every claim below traces to a live probe of the installed server (2026-12-11) or to source in this tree — file named where it matters.
- **Scope:** this doc is descriptive and prescriptive only; it changes no code.
- **Headline finding — three counts, three numbers:**
  - The agent card's prose says the registry serves **57 tools**.
  - The card's own invocation tool list carries **76 tools**, and the live `tools/list` returns exactly those **76**.
  - This repo's `main` source registry (`crates/torogao-cli/src/registry_data.rs`, `TOOL_META`) carries **64 tools** — the 12 live-only tools (the eight interaction `*-define` faces, `battle_evaluate` / `battle_table_validate`, `conversation_graph_validate` / `conversation_graph_walk`) exist on the installed build's lineage (e.g. commit `43f15bb3`, the interaction define faces) and are not on `main`.
  - The live surface governs this doc; §6 carries the drift as a gap.

---

## Format spec — the fixed section set for every fleet capability doc

- Every fleet MCP server carries one capability doc in its repo's docs, following this exact section set, in this order:
  - **0. Header**
    - Server name, version, registry name, implementation, protocol era, transport
    - The surface of record (installed binary / card / specs) and the date of the probe the doc rests on
    - Example:
    ```markdown
    # Capability doc — torogao

    - **Server:** torogao 0.6.0 (`io.github.NTRanch/torogao`)
    - **Implementation:** rmcp
    - **Protocol era:** 2026-07-28
    - **Transport:** stdio
    - **Surface of record:** the installed server at `/opt/torogao/bin/torogao` (probe date 2026-12-11)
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
    "instructions": "Call torogao for torogao project work only: inspect and validate before any export or bake, read every refusal code by name, and never expect an export or disabled tool to change a project in place.\n…\nProtocol failures (unknown_tool, invalid_arguments) arrive as JSON-RPC -32602 with the stable code in error.data.code; domain failures arrive as isError text carrying {\"error\":{\"code\",\"message\"}}. Read the code by name and stop; never invent a project path, state name, or pack name that a read tool has not returned."
    ```
  - **2. Capability declarations**
    - Field by field, alphabetical (completions, experimental, extensions, logging, prompts, resources, tools)
    - Current declaration (from a live discover/probe or the code)
    - Recommended declaration
    - The behaviour that backs it — or why it stays undeclared
    - No recommended declaration without the behaviour that backs it
    - Example (one field, entered as torogao enters it):
    ```json
    "tools": {}
    ```
    - Example (the field's doc entry):
    ```markdown
    - **Current:** declared `{}`
    - **Recommended:** keep `{}`
    - **Why:** 76 tools served from the one registry; no `listChanged` (the list is static per build).
    ```
  - **3. Per-tool annotations**
    - A table over *every* tool from a live `tools/list`
    - The four hints (readOnly, destructive, idempotent, openWorld)
    - Current value (or "unset → spec default") and recommended value
    - Each justified by what the tool does in code
    - The meaning of each hint, with its spec citation
    - Example (one tool's row, and the profile it comes from):
    ```markdown
    | inspect | T | F | T | F | Loads an INP/INX project and returns its census. |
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
    - **Verdict: none.** Live probes return `-32601` for `prompts/list` and `resources/templates/list`, and the single resource is a fixed URI with no template variables — there is no argument surface a `completion/complete` handler could serve.
    ```
  - **5. Structured-output candidates**
    - Which tools should declare `outputSchema` and return `structuredContent` (schema shape sketched for the top candidates)
    - Which stay text, and why
    - Example (one candidate's declaration):
    ```json
    "outputSchema": { "type": "object", "properties": { "result": { "type": "string" }, "findings": { "type": "array" } }, "required": ["result"] }
    ```
  - **6. Gaps summary**
    - The delta between current and recommended, ordered by value
    - The implementation backlog this doc creates
    - Example (one gap entry):
    ```markdown
    - **1. Card-vs-registry-vs-source tool-count drift (57 / 76 / 64).**
      - The card prose, the live registry, and `main` source name three different surfaces.
      - Fix: land the installed lineage's 12 tools on `main` (or rebuild the card from the live registry) so one count is true everywhere.
    ```

---

## 1. Instructions

- **Current state: none.**
  - A live `server/discover` against the installed server returns `supportedVersions`, `capabilities`, and `serverInfo` — no `instructions`.
  - In source, `get_info` (`crates/torogao-cli/src/mcp_server.rs`, `impl ServerHandler for CliServer`) sets protocol version, `enable_tools()` capabilities, and server info only; no instructions are set anywhere in the crate.
- **Counts:** 1,414 chars total; first line 198 chars.
- **Cite:** [MCP schema — `instructions` on the discover/initialize result](https://modelcontextprotocol.io/specification/2026-07-28/schema)
- **What you enter:**

```json
"instructions": "Call torogao for torogao project work only: inspect and validate before any export or bake, read every refusal code by name, and never expect an export or disabled tool to change a project in place.\nTorogao is the NTRanch character-animation editor's CLI MCP server: one registry of project inspection, validation, rig templates and export, governed expressions and characters, audio and viseme work, physics and effects, GLB mapping, scenes and Playroom sessions, tracking, video timelines, and writer tools over INP/INX projects.\nStart read-only: project-info or inspect, then validate, list-states, list-templates, or pack-info for the governing lane pack. Call an export tool only when the caller names the output path or directory; its writes land only there, and the source project is never modified.\nSkip torogao entirely for work that is not a torogao project, document, or registry artefact; answer from the working tree instead.\nDisabled tools are declared for discovery only: a call returns the protocol error tool_disabled naming its gate, and no retry or alternate spelling lifts it.\nProtocol failures (unknown_tool, invalid_arguments) arrive as JSON-RPC -32602 with the stable code in error.data.code; domain failures arrive as isError text carrying {\"error\":{\"code\",\"message\"}}. Read the code by name and stop; never invent a project path, state name, or pack name that a read tool has not returned."
```

- **Draft status: WIRED 2026-12-11** — the string above is set verbatim in `get_info` (`INSTRUCTIONS` in `crates/torogao-cli/src/mcp_server.rs`) on branch `pax/torogao-mcp-features-20261211` (NSFW MCP feature wave); a unit test pins both counts. Not yet on `main` or in the installed `/opt` build.

## 2. Capability declarations

- **Source:** the live `server/discover` result (installed server, 2026-12-11).
- **Current declarations, as returned:**

```json
"capabilities": {
  "extensions": { "io.modelcontextprotocol/ui": { "mimeTypes": ["text/html;profile=mcp-app"] } },
  "resources": {},
  "tools": {}
}
```

- **Net:**
  - The declared set is honest for the live surface.
  - Two honesty defects sit beside it, not inside it: the missing `instructions` (§1) and the `prompts/list` / `resources/templates/list` methods answering `-32601` instead of empty lists (§6).

### completions

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - No surface exists for completions to attach to: live `prompts/list` and `resources/templates/list` answer `-32601 method_not_found` (see §4).
  - Declaring it would promise a handler with nothing to complete.
- **Cite:** [MCP — Completion](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/completion)
- **What you enter** (only if a surface existed — torogao enters nothing):

```json
"completions": {}
```

### experimental

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server offers no experimental, non-standard capability.
  - Everything it does is in the era's core surface or the one declared extension.
  - The registry's own `torogao:namespace` / `torogao:posture` / `torogao:gate` keys ride in each tool's `_meta` (source: `tool_definition` in `crates/torogao-cli/src/mcp_server.rs`) — per-tool metadata, not a capability-class experiment.
- **Cite:** [MCP schema — `experimental` capability map](https://modelcontextprotocol.io/specification/2026-07-28/schema)
- **What you enter** (torogao enters nothing):

```json
"experimental": {}
```

### extensions

- **Current:** `io.modelcontextprotocol/ui` with `mimeTypes: ["text/html;profile=mcp-app"]`
- **Recommended:** keep, unchanged
- **Why:**
  - Backed live: `resources/list` returns exactly one resource, `ui://torogao/census-board` (the census + validation board, `text/html;profile=mcp-app`).
  - `list-templates` carries the matching `_meta.ui.resourceUri` link to that board.
  - Note the source divergence: `main`'s `crates/torogao-cli/src/mcp_server.rs` sets only `enable_tools()` — the UI extension and board are served by the installed build and are not reproducible from `main` alone (see §6 gap 1).
- **Cite:** [MCP — Extensions overview](https://modelcontextprotocol.io/extensions/overview)
- **What you enter:**

```json
"extensions": { "io.modelcontextprotocol/ui": { "mimeTypes": ["text/html;profile=mcp-app"] } }
```

### logging

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server emits no `notifications/message` on the probed surface.
  - Logging is also deprecated in the 2026-07-28 era.
  - Nothing to declare.
- **Cite:** [MCP — Logging](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/logging)
- **What you enter** (torogao enters nothing):

```json
"logging": {}
```

### prompts

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server defines no prompts; live `prompts/list` answers `-32601 method_not_found` rather than an empty list (a §6 defect, not a declaration gap).
  - Its guidance to callers belongs in `instructions` (§1), not in prompt templates it does not have.
- **Cite:** [MCP — Prompts](https://modelcontextprotocol.io/specification/2026-07-28/server/prompts)
- **What you enter** (torogao enters nothing):

```json
"prompts": { "listChanged": false }
```

### resources

- **Current:** declared `{}`
- **Recommended:** keep `{}`
- **Why:**
  - Backed live: `resources/list` returns exactly one resource (the census board above).
  - No `subscribe` — no resource-update notifications exist.
  - No `listChanged` — the list is one static entry per build; both flags correctly absent.
  - `resources/templates/list` answering `-32601` is a handler defect (§6), not a declaration defect.
- **Cite:** [MCP — Resources](https://modelcontextprotocol.io/specification/2026-07-28/server/resources)
- **What you enter:**

```json
"resources": {}
```

### tools

- **Current:** declared `{}`
- **Recommended:** keep `{}`
- **Why:**
  - Backed live: 76 tools served from the one registry (`crates/torogao-cli/src/registry.rs`, `list_tools()` over `TOOL_META`).
  - No `listChanged` — the tool list cannot change within a build, so the flag's absence is accurate.
- **Cite:** [MCP — Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- **What you enter:**

```json
"tools": {}
```

## 3. Per-tool annotations

- **Source:** live `tools/list` against the installed server — **76 tools**, and every one carries all four hints explicitly.
- **In source** (`tool_definition` in `crates/torogao-cli/src/mcp_server.rs`, same formula on `main`): the hints are *derived from the registry posture*, not set per tool:
  - `readOnlyHint` = (posture == `read-only`)
  - `destructiveHint` = false, always
  - `idempotentHint` = (posture != `export`)
  - `openWorldHint` = false, always
  - The registry's `torogao:namespace` / `torogao:posture` (and `torogao:gate` for the disabled tool) ride in the tool's `_meta`, because rmcp's `ToolAnnotations` is a closed type.
- **Defaults:** "spec default" never applies on the live surface, because nothing is unset.
- **Cite:** [MCP — Tools (annotations)](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- **What you enter — the read-only profile:**

```json
"annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
```

- **What you enter — the export profile:**

```json
"annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false }
```

- **What you enter — the disabled profile** (current, for `apply-fixes`; §6 recommends changing it):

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

### All 76 tools (live values; recommendations follow the table)

- **Reading note:** the Justification column is the tool's own live description (first sentence(s), verbatim from `tools/list`); the posture behind each row is in the tool's `_meta` (`torogao:posture`).
- **Profiles in the table:** read-only posture = T/F/T/F; export posture = F/F/F/F; the one disabled tool = F/F/T/F.

| Tool | readOnly | destructive | idempotent | openWorld | Justification (from the live tool description) |
|---|---|---|---|---|---|
| apply-fixes | F | F | T | F | Would rewrite a project file to repair validation findings automatically. Declared for discovery only: project-writing tools stay disabled until a later phase lands the write gate. |
| apply-state | T | F | T | F | Runs the deterministic physics preview with a stored expression state and/or stage variant applied as an input layer. Read-class: it returns curves and changes no project. |
| attack_record_validate | T | F | T | F | Validate an attack/1 record document against the combat-data crate: parse + shape validation, plus binding validation when any registry argument (clip_ids, collider_sets, templates) is supplied. Refusals name the CombatError variant. |
| audio-bake | F | F | F | F | Bakes a WAV file's amplitude envelope (house attack/release follower constants) into a torogao-curves/1 document that drives parameters. |
| audio-render | F | F | F | F | Renders a recipe deterministically to a 48 kHz 24-bit WAV master normalized to the loudness standard, plus a manifest (recipe hash, seed, engine, measured loudness and true peak, license). Writes only into the named output directory. |
| audio-validate | T | F | T | F | Checks a torogao-audio-recipe/1 document against the recipe schema and returns findings with stable TG-AUDIO- codes. |
| awareness-meter-define | T | F | T | F | Defines and validates a torogao-awareness-meter/1 document: a leveled suspicion meter (cap, per-level threshold and duration, thresholds strictly increasing) plus per-source cooldowns split by player state. Read-only: returns the canonical definition or a TG-AWARE-* refusal. |
| battle_evaluate | T | F | T | F | Run the battle/1 algebra evaluators over one case table (statblock_cases, recovery_cases, judge_cases, or frame_sim_cases with the frame_rows companion) and return the canonical result text with its sha256. Refusals carry the spec's E_* codes. |
| battle_table_validate | T | F | T | F | Parse and validate one battle/1 table (shared-core battle spec, bundled by torogao) against the spec's validators; companion tables (skills, buffs, frame_rows) enable the cross-table validators and case evaluators. Refusals carry the spec's E_* codes. |
| conversation_graph_validate | T | F | T | F | Run the conversation-graph/1.0 spec validator (bundled by torogao) over one graph document; returns {valid, refusals} with the spec's CG-* codes in the spec's pinned validator order. |
| conversation_graph_walk | T | F | T | F | Run the conversation-graph/1.0 deterministic walker (10,000-step bound) over one graph document under a walk script ({steps, language?}); returns the canonical trace text with its sha256, byte-identical to the spec reference walker over the same inputs. A validation refusal is a typed failure carrying the CG-* code; a walk refusal is the trace's final record. |
| create-character | F | F | F | F | The Character Creator, headless: lane pack + base template + presets + a character record (consent validated against the pack's model) become a NEW project carrying the pack's governed states. |
| durability-define | T | F | T | F | Defines and validates a torogao-durability/1 document: per-part equipment durability values, each with a break threshold in (0, durability]. Read-only: returns the canonical definition or a TG-DURABILITY-* refusal. |
| effects-compile | F | F | F | F | Compiles a torogao-effects/1 stack against a project's live parameters into a torogao-effects-manifest/1. |
| effects-validate | T | F | T | F | Validates a torogao-effects/1 stack; with a project, dashboard bindings resolve against its live parameters. |
| encounter_wave_census | T | F | T | F | Parse, validate, and deterministically simulate a wave/1 encounter, returning the census text (event trace + spawn census) exactly as the wave1 CLI prints it, with its sha256. Refusals carry the wave1 CLI's refusal text. |
| encounter_wave_roundtrip | T | F | T | F | Parse a wave/1 document and return its canonical form, with byte_identical reporting whether the input already was the canonical bytes (the CLI encodes a mismatch as exit 1 + 'differs'; the tool returns the verdict as data). |
| encounter_wave_validate | T | F | T | F | Parse and validate a wave/1 encounter document against the ratified format rules (roster/flag references, mode rules, the boss-placement rule). Returns {"valid": true, "name": ...} or an isError refusal carrying the wave1 CLI's refusal text. |
| escape-gauge-define | T | F | T | F | Defines and validates a torogao-escape-gauge/1 document: an alternating-input (left/right) escape gauge with a per-press gain, a per-tick decay, and an escape threshold in (0, 1]. Read-only: returns the canonical definition or a TG-ESCAPE-* refusal. |
| events-author | F | F | F | F | Validates an event spec against the project's animations (unknown motion / beyond duration refuse, typed) and writes a NEW project file carrying the events. |
| events-list | T | F | T | F | Reads the consumer layer's motionEvents of a project. |
| export-rig | F | F | F | F | Converts a project to the lumen-rig model format, writing the model and a conversion report (mapped / approximated / dropped, every entry reasoned) to the named output directory. Writes only to that directory; the project itself is never modified. |
| expression-check | T | F | T | F | Checks a project's states against a lane pack's governed expression set; missing names are listed (TG-EXPR-MISSING). |
| fluid-sim | F | F | F | F | Runs the deterministic fixed-step fluid simulation for a scene's emitters against the project's EXT hit areas and writes the torogao-fluid/1 landing record. |
| gauge-define | T | F | T | F | Defines and validates a torogao-dual-gauge/1 document: exactly two gauges, each advancing and regressing per fixed tick, clamped to [0, 1]. Read-only: returns the canonical definition or a TG-GAUGE-* refusal. |
| glb-expression-check | T | F | T | F | Cross-medium governance: every governed expression of the pack must map to morphs the GLB actually has, at weights in [0, 1]. |
| glb-info | T | F | T | F | Reads a GLB container: nodes, meshes, skins, morph targets, animations. |
| glb-resolve-expression | T | F | T | F | Resolves one governed expression name to its morph weights from an expression map. |
| hitareas-author | F | F | F | F | Writes a NEW project file whose consumer layer carries the spec's hit areas; the spec is validated first (unknown part or bad shape refuses the write). The source project is never modified. |
| hitareas-list | T | F | T | F | Lists a project's consumer-layer hit areas (names, shapes, part bindings). |
| inspect | T | F | T | F | Loads an INP/INX project and returns its census: metadata, node tree, parameters, parts, and texture slots. |
| instantiate-template | F | F | F | F | Instantiates a puppet template plus zero or more physics-chain presets into a NEW INP puppet file at the named output path. Writes only that file; no existing project is modified. |
| lipsync-analyze | F | F | F | F | Measures a WAV (RMS, zero-crossing, spectral centroid per 1/60 s frame) and writes a lip-sync PROPOSAL: track, baked curves, and the features behind every event. Never auto-applied. |
| list-states | T | F | T | F | Lists a project's stored expression states, stage variants, blend shapes, hit areas, tracking claims, and rating meta from its vendor-extension section. |
| list-templates | T | F | T | F | Lists the rig templates and physics-chain presets available for instantiation (base puppets, the six physics presets, and any lane-pack templates). |
| pack-info | T | F | T | F | Returns a lane pack in full: lane profile, rating rules and stamp contract, consent model, governed expression set, tracking sets, arc ladder, and word-count bounds. |
| physics-preview | T | F | T | F | Steps a project's physics at a fixed rate (default 60/s) under a scripted input track and returns every parameter's curve as a canonical torogao-curves/1 document. The run is a pure function of the project, the track, and the rate: identical inputs produce byte-identical curve files. |
| playroom-compose | F | F | F | F | Runs the session's full composition (state, variant, controllers, drivers, scene fluids) and returns the snapshot: series, expressions fired, fluid runs. |
| playroom-create | F | F | F | F | The Playroom creator tool: creates a character project (create-character machinery) and opens a session on it in one call. |
| playroom-open | F | F | F | F | Creates a torogao-playroom/1 session for a character: pack, scene, activity, expression state, vocal lane. |
| playroom-set | F | F | F | F | Sets one session field (scene, activity, expressionState, variant, vocalMode, vocalIntensity, drivers). A session file rewrites itself — the one self-writing document. |
| prefset-apply | F | F | F | F | Applies a named set to a session, validating wardrobe articles and their parts against the character (TG-WARDROBE-UNKNOWN-PART on a missing part). |
| prefset-list | T | F | T | F | Lists the named preference sets in the sets directory (Addition S data default). |
| prefset-save | F | F | F | F | Saves a named torogao-preference-set/1 set — from a set document or harvested from a session (wardrobe, morphs, appearance, controllers). |
| project-info | T | F | T | F | Reads only the INP container (no puppet load): file size, metadata, payload sections, and texture section summary. Fast, and works on projects the loader would reject. |
| puzzle-derive-define | T | F | T | F | Defines and validates a torogao-puzzle-derive/1 rule set: the expected puzzle state as a pure function of a unit's serial code (prefix bands, digit parity, digit-sum band, all carried as data). With a serial argument, also returns the derived state. Read-only: returns the canonical definition or a TG-PUZZLE-* refusal. |
| rating-check | T | F | T | F | Returns the rating stamp a project would export with, and reports a typed mismatch when the rating is one its lane forbids. |
| restraint-state-define | T | F | T | F | Defines and validates a torogao-restraint-state/1 document: a multi-stage restraint state whose stages each name the mash count that escapes them. Read-only: returns the canonical definition or a TG-RESTRAINT-* refusal. |
| scene-info | T | F | T | F | Returns the census of a scene document (torogao-scene/1): plates, fixtures, props, fluid emitters, characters, effects. |
| scene-validate | T | F | T | F | Validates a scene structurally and, with a project, grounded: anchor parts, hook parameters, dashboard bindings, emitter sources and consent records against the pack consent model. |
| score-table-define | T | F | T | F | Defines and validates a torogao-score-table/1 document: an event-priced score award table plus a peak-then-decay escape resolution (peak, decay per tick, floor). Read-only: returns the canonical definition or a TG-SCORE-* refusal. |
| segment_manifest_freeze | T | F | T | F | Validate and freeze a segment-manifest/1 document: returns the frozen document in canonical bytes (text) plus its freeze hash. A tampered frozen document is refused SEG-FREEZE-MISMATCH. |
| segment_manifest_validate | T | F | T | F | Validate a segment-manifest/1 document against the format's typed rules. Returns {"valid": true} or an isError result naming the SEG-* refusal. |
| segment_play | T | F | T | F | Play a segment-manifest/1 document through the generic scene player (one director clock, surrender/restore, embargo) and return the deterministic segment-trace/1 document. |
| session-build | F | F | F | F | Compiles a session into a torogao-audio-recipe/1 (phases become crossfaded binaural stems) and renders it through the P2 audio renderer into the named output directory. |
| session-validate | T | F | T | F | Structural validation of a torogao-session/1 document, including the subliminal depth and solo-peak rules. |
| sfx-list | T | F | T | F | Lists the SFX library index: named entries authored as deterministic audio recipes, attachable as cue points in scene data. |
| stat-counter-define | T | F | T | F | Defines and validates a torogao-stat-counters/1 document: stat counters carried on a character record, each with a [min, max] range and an initial value inside it. Read-only: returns the canonical definition or a TG-STAT-* refusal. |
| tracking-bake | F | F | F | F | Resamples a tracking take onto the step grid by linear interpolation into a torogao-curves/1 set the preview consumes through the authored-motion override. |
| tracking-check | T | F | T | F | Checks a project's parameters against a governed tracking set: every ID present (TG-TRACK-MISSING) and in range (TG-TRACK-RANGE). |
| tracking-validate | T | F | T | F | Validates a torogao-tracking-take/1 take against a pack tracking set: known IDs, declared ranges, ordered times. |
| tutorial-check | F | F | F | F | Runs one lesson's machine check against a project through the criteria validator, preview composer, coverage helpers and export builder; on a pass, records the completion in the progress store (user state only). |
| tutorial-list | T | F | T | F | Lists the lessons of a lane pack's tutorial track (torogao-lessons/1 data) with levels, XP and check kinds. |
| tutorial-status | T | F | T | F | Reads the local tutorial progress store (Addition S state path by default): XP total, completions, lessons remaining. |
| validate | T | F | T | F | Runs the structural validation gates over a project and returns the findings (stable TG- codes); a clean project returns result "clean" with an empty findings list. |
| video-build | F | F | F | F | Sequences a flat clip list back-to-back onto one video track as a torogao-timeline/1 document. |
| video-export | F | F | F | F | Writes the edit-decision artifacts for a timeline: ffmpeg concat list, JSON EDL, chapters. Transcoding is out of scope for the editing core. |
| video-tempo | T | F | T | F | Measures clip boundaries against the tempo beat grid: which cuts land on the beat and by how much others miss. |
| video-validate | T | F | T | F | Validates a torogao-timeline/1 document: clip ranges, per-track overlap, motionTake references, overlays. |
| viseme-author | F | F | F | F | Turns an authoring spec (explicit event ends) into a canonical torogao-viseme-track/1, validating visemes, order and overlaps. |
| viseme-bake | F | F | F | F | Bakes a viseme track (timed viseme events) into a torogao-curves/1 document over the contract mouth parameters, using the contract's hold/blend rule. |
| viseme-check | T | F | T | F | Checks a project against the viseme contract: every contract mouth parameter must be present (error TG-VISEME-PARAM-MISSING) and bound or driven (warning TG-VISEME-PARAM-UNBOUND). |
| viseme-validate | T | F | T | F | Validates a track's format, order and overlaps, plus the project's mouth parameters against the viseme contract. |
| voice-check | T | F | T | F | Validates a voice record: estate-synthetic provenance only (TG-VOICE-PROVENANCE) and a versioned anchor (TG-VOICE-ANCHOR). |
| writer-draft | F | F | F | F | Builds the writer core's scaffold first — a canon gap returns the gap and the model is never asked — then fills its slots through the lane transport and gates the draft (deny scan, word bounds, refrain closing); any failure refuses the whole draft, named. |
| writer-scaffold | F | F | F | F | Builds a canon-grounded scene scaffold for (character x kink x stage), or a loud gap report naming the missing canon when the canon does not cover the request. Model-free and deterministic. |

- **Verdict — read-only tools (50):** the T/F/T/F profile is correct for every one; each is a pure read, validation, or deterministic simulation over caller-supplied documents or a project it does not modify. No change recommended.
- **Verdict — export tools (25):** the F/F/F/F profile is correct as a blanket.
  - Each writes only new artefacts at a caller-named output path (or, for `hitareas-author` / `events-author`, a NEW project file; the source project is never modified), so destructive F is exact.
  - Idempotent F is load-bearing for two of them in different ways: `writer-draft` fills its slots through a model transport (not deterministic), and `tutorial-check` records completion in the progress store on a pass — a repeat is not the same call.
  - For the deterministic file-writers, F is the safe reading: a repeat overwrites the named output, which is an effect a client should not assume away.
- **The exceptions — this section's real findings:**
  - **`apply-fixes` (disabled): F / F → T / T → F / F recommended.**
    - The tool never runs today — a call is a `tool_disabled` protocol error naming the mutation gate — so its current hints describe a refusal, not the tool.
    - The hints should describe the gated behaviour: "would rewrite a project file to repair validation findings" is an in-place overwrite of an existing project, which is the spec's own example of a destructive update; and a repair pass is not idempotent (a second pass acts on the already-repaired file).
    - Until the posture formula can express a disabled profile, the current T on idempotent is the single most misleading hint on the surface: it invites a client to treat a project-rewriting tool as freely repeatable.
  - **`playroom-set` (export): destructive F → T recommended.**
    - Its own description states the exception: "A session file rewrites itself — the one self-writing document."
    - Every other export writes a new artefact; this one overwrites an existing session document in place, so it should not share their destructive F.
- **openWorld F is correct for all 76:** every tool interacts only with caller-named files, documents, and the server's own registry and lane packs, never with an external or open set of entities.
  - `writer-draft`'s model transport is the nearest miss — it reaches a configured lane transport, a closed, operator-configured endpoint, not an open world.
- **Structural note:** because the hints are a pure function of posture (three postures, three profiles), neither exception above can be expressed today — they need per-tool overrides beside the formula in `tool_definition`. That is part of §6 gap 3.

## 4. Completions candidates

- **Verdict: none — plainly, with the evidence.**
- **Why:**
  - Completions attach to prompt arguments and resource-template variables.
  - Live probes of the installed server answer `prompts/list` and `resources/templates/list` with `-32601 method_not_found`.
  - The single resource is a fixed URI (`ui://torogao/census-board`) with no template variables.
  - There is no argument surface a `completion/complete` handler could serve, so the `completions` capability stays undeclared (§2).
- **The near-miss worth recording:**
  - Several read tools take names chosen from server-held sets — `list-states`' state names, `list-templates`' template names, `pack-info`'s pack names — which *look* like completions candidates.
  - But completions do not apply to tool arguments — only to prompt arguments and resource-template variables.
  - If torogao ever grows prompts, their arguments become the first real candidates, completing from the registry's own census.
  - Until then: nothing to build.
- **Cite:** [MCP — Completion](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/completion)
- **What you enter** (the exchange shape, for when a surface exists — torogao serves none today):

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

- **The finding inverts the usual gap:**
  - Every successful tool call already returns `structuredContent`.
  - None of the 76 tools declares an `outputSchema`.
- **Update 2026-12-11 (feature wave, branch `pax/torogao-mcp-features-20261211`):** `outputSchema` is now declared for **75 of 76** tools (`crates/torogao-cli/src/output_schemas.rs`, wired in `tool_definition`). Each schema is pinned from the handler's actual `ToolResult::ok` payload construction — keys and value types from `handlers` / `families` / the per-family modules — which corrects three of this section's sketches against the actual returns: `validate` also carries `file`; the `*-define` acceptance payload is `{definition, format, valid, name, …summary}` (not `definition` alone); `segment_manifest_freeze` returns `{canonical, canonical_sha256, document, freeze_hash}`. The one tool with no schema is `apply-fixes`: it is disabled, so no success payload exists to pin. Schemas declare the always-emitted keys as `required` and never set `additionalProperties: false` (several payloads add situational keys, e.g. `code` on a findings-bearing `expression-check`).
- **In source:** `call_tool` in `crates/torogao-cli/src/mcp_server.rs` sets `structured_content = Some(result.payload)` on every success, alongside the canonical d-JSON text content.
  - Domain failures stay `isError` results carrying `{"error":{"code","message"}}` as text, with no structured content — by design, and correctly so.
  - Protocol failures (`unknown_tool`, `tool_disabled`, `invalid_arguments`) are JSON-RPC `-32602` errors with the stable code in `error.data.code`.
- **Recommendation:** declare `outputSchema` — the emission already exists; the declaration is what lets clients validate and consume the payload as data.
- **Cite:** [MCP — Tools (`outputSchema` / `structuredContent`)](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)

- **Candidate 1 — validate / scene-validate / session-validate** (the validation surface every caller runs before a write)
  - Shape per the tools' own descriptions (findings with stable TG- codes; a clean project returns `result: "clean"` with an empty findings list).
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "result": { "type": "string" }, "findings": { "type": "array", "items": { "type": "object", "properties": { "code": { "type": "string" }, "message": { "type": "string" } } } } }, "required": ["result", "findings"] }
```

- **Candidate 2 — inspect / project-info** (the census every session starts with)
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "metadata": { "type": "object" }, "parameters": { "type": "array" }, "parts": { "type": "array" } } }
```

- **Candidate 3 — the `*-define` family** (awareness-meter-define, durability-define, escape-gauge-define, gauge-define, puzzle-derive-define, restraint-state-define, score-table-define, stat-counter-define)
  - All eight share one contract: the canonical definition document, or a typed TG- refusal.
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "definition": { "type": "object" } }, "required": ["definition"] }
```

- **Candidate 4 — battle_evaluate / encounter_wave_census / conversation_graph_walk** (canonical text + hash results)
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "text": { "type": "string" }, "sha256": { "type": "string" } }, "required": ["text", "sha256"] }
```

- **Candidate 5 — segment_manifest_freeze** (the frozen document + its freeze hash is the receipt)
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "document": { "type": "string" }, "freeze_hash": { "type": "string" } } }
```

- **The remaining tools:**
  - Follow the same pattern at lower urgency — declare once each handler's return shape is pinned.
  - Field sets above are sketches to be pinned from the handlers' return values at implementation time.
- **What stays text: error results, deliberately.**
  - A refusal is a sentence with a stable code (`TG-*`, `SEG-*`, `CG-*`, `E_*`).
  - Forcing it into a schema would spend the schema budget where no client needs machine shape.
  - The `isError` flag (and, for protocol failures, `error.data.code`) already carries the machine-readable part.

## 6. Gaps summary — the backlog this doc creates, ordered by value

- **Update 2026-12-11 (feature wave, branch `pax/torogao-mcp-features-20261211`):** gaps 2, 4, and 5 below are **implemented on the branch** (instructions wired, §1; `outputSchema` on 75/76, §5; `prompts/list` + `resources/templates/list` answer empty lists — the cure sits in the era guard's forward list in `crates/torogao-cli/src/mcp_guard.rs` plus explicit empty-list handlers in `mcp_server.rs`). Gap 1 (the count drift) is **carried, not cured** — it is an Owner landing act, outside this lane's scope; note the branch's source registry already carries all 76 names, so the source count on current `main` reads 76, not 64 — the card prose (57) and the card's lineage remain the stale surfaces. Gap 3 (the two annotation exceptions) is **carried by task ruling**: this lane was instructed not to churn the CLI surface's annotations; the recommendation below stands for a later lane. Remaining, re-ranked: (1) the count drift / card regeneration; (2) gap 3's per-tool annotation overrides.

- **1. Card-vs-registry-vs-source tool-count drift: 57 / 76 / 64.**
  - The agent card's prose says 57 tools; the card's own invocation list and the live `tools/list` both carry 76; `main` source carries 64.
  - The 12 live-only tools (eight interaction `*-define` faces, two battle tools, two conversation-graph tools) and the Apps board + UI extension are served by the installed build but are not reproducible from `main` — a rebuild from `main` silently drops them while the card keeps advertising them.
  - Fix: land the installed lineage on `main` (or rebuild + regenerate the card from the live registry) so one count is true in prose, card, source, and binary. An Owner act per landing.
- **2. No `instructions`.**
  - Every client session currently meets a 76-tool registry as a bare tool list, and the non-obvious rules (read-first, export-writes-only-to-named-output, disabled means disabled, the two failure classes) are exactly what the field exists to carry.
  - Fix: set the §1 string in `get_info`. One string, no surface change.
- **3. The posture formula mis-annotates two tools.**
  - `apply-fixes` (disabled) carries idempotent T for a tool whose gated behaviour is an in-place project rewrite (recommended F/T/F/F in §3), and `playroom-set` shares destructive F with the new-file exports although it rewrites its session file in place (recommended T).
  - Fix: per-tool annotation overrides beside the posture formula in `tool_definition`.
- **4. `outputSchema` declared on 0 of 76 tools while all 76 already return `structuredContent`.**
  - The payload discipline exists; the declaration doesn't.
  - Fix: pin each tool's return shape and declare it, validations and censuses first (§5). Pure declaration work against an existing behaviour.
- **5. `prompts/list` and `resources/templates/list` answer `-32601` instead of empty lists.**
  - The capabilities are honestly undeclared, but a client probing the standard list methods meets a protocol error where the era's shape is an empty list.
  - Fix: answer both with empty lists (the actor-mcp sibling in this same repo already does — see its capability doc).
- **Everything else probed needs no work:**
  - The capability declarations (tools, resources, the UI extension)
  - The remaining 74 tools' annotations
  - The absence of completions and prompts

---

## 7. Scene runtime — scene-3d/1 (Phase 1, landed 2026-12-11 on `pax/scene3d-runtime-20261211`)

This section documents a library surface, not an MCP tool: the
3D scene runtime in `crates/torogao-render3d` (programme record:
`cleanroom-3d-capability-20261211/RECORD.md`, Phase 1). It is
recorded here because this doc is the repo's capability doc of
record; the sections above govern the MCP server.

- **The format — `scene-3d/1`** (`src/scene3d.rs`,
  `SCENE3D_FORMAT`): one fail-closed JSON document
  (`deny_unknown_fields` throughout, the env-set/1 idiom)
  describing a hierarchy of nodes. Each node carries `id`,
  optional `parent`, and a local TRS (`position`,
  `rotation_deg` XYZ euler, `scale`; glTF space, metres);
  world matrices compose through every ancestor. Node kinds:
  - `piece` — a set piece: a procedural primitive
    (`box|cylinder|sphere|torus`, the arc's builders) with a
    material and an optional toon binding, **or** a `glb`
    reference whose meshes become set pieces under the
    node's world transform.
  - `character` — a cast GLB plus a pose source:
    `{"kind": "rest"}` (the named static pose — the GLB's
    own rest pose) or `{"kind": "clip", "clip", "skeleton",
    "channels", "frame"}` (a torogao-motion-clip/1
    reference, bound and evaluated by the existing pose
    layer). The node's world transform is the staging act:
    it composes into the joint matrices.
  - `light` — `directional` with `role: sun|fill` (exactly
    one sun required, one fill at most) or a local
    `point`/`spot` practical with colour, energy, `range`,
    and for spots `inner_deg`/`outer_deg` plus an optional
    `look_at` node. At most 16 locals (the packet bound).
  - `camera` — named; either world-space `eye`/`target`/`up`
    or a transform camera (eye at the node, looking down
    its local −Z), with an optional lens (`fov_y_deg` or
    explicit tangents). The document names its
    `active_camera`; every camera is recorded by name.
  - `anchor` — a named empty: the staging-marker mechanism
    (camera marks, character pins, spot targets,
    lighting-group roots). The document's `lighting_group`
    names one.
  - The loader refuses, by name and never by panic:
    duplicate ids, unknown kinds, unknown parents, parent
    cycles, a missing/unknown active camera, a missing or
    duplicated sun, out-of-range light parameters
    (energy, range, cone angles, group), more than 16
    locals, a second character, degenerate cameras, and
    missing asset files (typed `Io`).
- **The build**: the loader EXTENDS `ArcScene` rather than
  replacing it — pieces land in `ArcScene::pieces` with
  composed world matrices, locals in the new
  `ArcScene::local_lights`, and env-set/1 documents keep
  loading unchanged (back-compat test in the scene3d
  suite). `Scene3d::pack()` crosses the existing backend
  packet boundary (`PackedScene::local_lights` is the new
  packet field); `StagedCharacter` carries the staged
  model's draw data.
- **Interior lights in the render path**: point + spot
  lights travel through the packet boundary into a
  fixed-size uniform array (appended after the C-3 bake
  fields in the shared uniform block; layout table in
  `backend/vulkan.rs`) and shade in both fragment paths —
  the toon model (per-light ramp diffuse + specular,
  per-light light-group reception) and the legacy R5 model
  — via the shared `shaders/locallights.glsl` chunk.
  Distance window `(1 − d/range)²`, zero at the range;
  spot cone smoothstep between the inner and outer angles;
  **no shadows for point/spot** (the sun keeps the one
  shadow map). The CPU mirror of both windows is
  `setscene::local_light_factor`, unit-tested against the
  stated formulas. Light-group contribution passes zero
  non-member locals (`lightgroups::group_scene` /
  `solo_scene`), preserving the pass algebra. A scene with
  no locals renders **bit-identical** to before the
  extension (witnessed: the fixture with its locals zeroed
  reproduces the pre-extension frame hash exactly).
- **The bin — `scene3d-still`** (env-still's shape):
  `scene3d-still --scene DOC --out DIR [--fixture DIR]`
  renders the composed scene TWICE and asserts byte-
  identical SHA-256 readbacks (the D-1397 twin-run
  witness); `--fixture` attaches a toon fixture manifest
  for the character, as in env-still. The cast bins and
  the alone-under-plate-rig pattern are unchanged.
- **The by-hand surface for Phase 1 is the document
  itself**: a scene is authored by writing the JSON — the
  committed fixture
  `crates/torogao-render3d/tests/fixtures/scene3d/lounge.scene3d.json`
  (an interior room: floor/ceiling/walls, couch, table,
  lamp, emissive screen; Prima staged at a `stage_mark`
  anchor in rest pose; a warm point practical at the lamp,
  a cool spot key aimed at the mark, the directional pair;
  two named cameras) is the worked example.
- **Gates** (2026-12-11, primo, NVIDIA RTX A6000):
  - Battery: torogao-render3d lib **155/0** (baseline
    142/0 + 13 new scene3d tests, split validation /
    adversarial), torogao-scene-systems **13/0**,
    torogao-motion-clip **54/0**; the full render3d suite
    (all targets) green; `tests/scene3d_proving.rs` loads
    and censuses the fixture in the normal battery.
  - Proof frame: `docs/render3d/scene3d/scene3d.png`
    (finished class), rendered by `scene3d-still` from the
    fixture — twin-run readback SHA-256
    `2e0abf10dbf806a263de8d6207430859f28f32af01b8842db302f256b06b0fb0`,
    identical across both renders; the same twin assertion
    is the ignored GPU test in `scene3d_proving.rs`
    (run explicitly, like proving.rs).
  - clippy: no warnings in any file this landing touched;
    the crate carries 11 pre-existing warnings at base
    under the current toolchain (h264.rs, finish.rs,
    aobake.rs, backend/video.rs, backend/vulkan.rs:547,
    bin/ao_trial.rs) — unchanged, not this landing's.
    rustfmt: clean on every touched file (the crate is not
    whole-crate fmt-clean at base; unrelated files were
    left byte-identical).
- **Phase-2 remainder (honest list, all UNPROVEN until a
  trial consumes them)**: camera direction (paths, cuts,
  follow evaluated by the renderer); GLB environment
  assets as a *library* convention (Phase 1 loads GLB set
  pieces, but there is no prop/asset catalogue or staged-
  input manifest discipline for environments); UI overlay
  compositing over a 3D frame; a hand editor for scenes
  (command-stack standard); idle/presence in 3D;
  multi-character staging (Phase 1 refuses a second
  character by name); interactive presentation (render3d
  remains offscreen-only; a Bevy-shell title consumes the
  scene runtime as data + this renderer, the boundary the
  Strobe lane owns from its side); point/spot shadows;
  shared-core extraction of the scene runtime for lumen.
