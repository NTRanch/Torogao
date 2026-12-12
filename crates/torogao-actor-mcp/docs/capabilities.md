# Capability doc — actor-mcp

- **Server:** actor-mcp 0.1.0 (package `actor-mcp`, crate `crates/torogao-actor-mcp`)
- **Implementation:** rmcp
- **Protocol era:** 2026-07-28
- **Transport:** stdio
- **Surface of record:**
  - The installed server at `/opt/torogao/bin/actor-mcp` (it shares the CLI server's `/opt/torogao` home; there is no separate `/opt` home, card, or specs pair for it — `/opt/torogao/specs/` covers the CLI server only)
  - This repo's source (`crates/torogao-actor-mcp/src/main.rs`)
- **Evidence rule:** every claim below traces to a live probe of the installed server (2026-12-11) or to source in this tree — file named where it matters.
- **Scope:** this doc is descriptive and prescriptive only; it changes no code.
- **Placement note:** this doc lives in the crate's own docs (`crates/torogao-actor-mcp/docs/capabilities.md`), because the server has no repo-level surface of its own — it is a guest binary in the CLI server's `/opt` home with no card of its own.
- **Shape of the surface:** stateless by construction — the server holds no state, writes nothing, and has no era guard of its own beyond rmcp's pinned `supported_protocol_versions`; every tool is a pure function over a caller-supplied `actor-snapshot/1` document (source: the module doc and `ActorHandler` in `crates/torogao-actor-mcp/src/main.rs`).

---

## Format spec — the fixed section set for every fleet capability doc

- Every fleet MCP server carries one capability doc in its repo's docs, following this exact section set, in this order:
  - **0. Header**
    - Server name, version, registry name, implementation, protocol era, transport
    - The surface of record (installed binary / card / specs) and the date of the probe the doc rests on
    - Example:
    ```markdown
    # Capability doc — actor-mcp

    - **Server:** actor-mcp 0.1.0 (package `actor-mcp`)
    - **Implementation:** rmcp
    - **Protocol era:** 2026-07-28
    - **Transport:** stdio
    - **Surface of record:** the installed server at `/opt/torogao/bin/actor-mcp` (probe date 2026-12-11)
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
    "instructions": "Call actor-mcp only to inspect an actor-snapshot/1 document you already hold: every tool is a pure read over that document, the server keeps no state, and actor_dry_run never mutates the machine it inspects.\n…\nTyped refusals return as isError text results carrying the inspection core's message - the same text the actor-inspect CLI prints. An unknown tool name is the only protocol error (method not found). Read a refusal by name and stop; never fabricate a snapshot, request, or probe to make a call succeed."
    ```
  - **2. Capability declarations**
    - Field by field, alphabetical (completions, experimental, extensions, logging, prompts, resources, tools)
    - Current declaration (from a live discover/probe or the code)
    - Recommended declaration
    - The behaviour that backs it — or why it stays undeclared
    - No recommended declaration without the behaviour that backs it
    - Example (one field, entered as actor-mcp enters it):
    ```json
    "tools": {}
    ```
    - Example (the field's doc entry):
    ```markdown
    - **Current:** declared `{}`
    - **Recommended:** keep `{}`
    - **Why:** 7 tools served from a compile-time-constant catalog; no `listChanged` (the list is static per build).
    ```
  - **3. Per-tool annotations**
    - A table over *every* tool from a live `tools/list`
    - The four hints (readOnly, destructive, idempotent, openWorld)
    - Current value (or "unset → spec default") and recommended value
    - Each justified by what the tool does in code
    - The meaning of each hint, with its spec citation
    - Example (one tool's row, and the profile it comes from):
    ```markdown
    | actor_snapshot | T | F | T | F | Validate an actor-snapshot/1 document and return it in canonical form with its state hash. |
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
    - **Verdict: none.** Live probes return `prompts: []` and `resourceTemplates: []` — there is no argument surface a `completion/complete` handler could serve.
    ```
  - **5. Structured-output candidates**
    - Which tools should declare `outputSchema` and return `structuredContent` (schema shape sketched for the top candidates)
    - Which stay text, and why
    - Example (one candidate's declaration):
    ```json
    "outputSchema": { "type": "object", "properties": { "state_hash": { "type": "string" } }, "required": ["state_hash"] }
    ```
  - **6. Gaps summary**
    - The delta between current and recommended, ordered by value
    - The implementation backlog this doc creates
    - Example (one gap entry):
    ```markdown
    - **1. `instructions` exists but carries no call/skip rules.**
      - The current 244-char string describes the surface but never says when to skip it or how its one protocol error differs from its refusals.
      - Fix: replace it with the §1 string in `get_info`. One string, no surface change.
    ```

---

## 1. Instructions

- **Current state: present, but description-only.**
  - A live `server/discover` against the installed server returns an `instructions` string of **244 chars on one line**:
    - "actor-machine inspection surface: read-only queries over actor-snapshot/1 documents — snapshot, current, history, pending, guard evaluation, dry-run, strategy. Pure functions over the supplied document; typed refusals return as isError results."
  - In source, the string is set by `with_instructions(...)` in `get_info` (`crates/torogao-actor-mcp/src/main.rs`).
  - It is accurate, and it fits both ceilings — but it carries no call rule beyond the description, no skip rule, and no statement of the one protocol error (unknown tool) versus the `isError` refusals.
- **Counts (recommended replacement):** 1,330 chars total; first line 207 chars.
- **Cite:** [MCP schema — `instructions` on the discover/initialize result](https://modelcontextprotocol.io/specification/2026-07-28/schema)
- **What you enter (current, verbatim):**

```json
"instructions": "actor-machine inspection surface: read-only queries over actor-snapshot/1 documents — snapshot, current, history, pending, guard evaluation, dry-run, strategy. Pure functions over the supplied document; typed refusals return as isError results."
```

- **What you enter (recommended replacement, DRAFT ONLY):**

```json
"instructions": "Call actor-mcp only to inspect an actor-snapshot/1 document you already hold: every tool is a pure read over that document, the server keeps no state, and actor_dry_run never mutates the machine it inspects.\nActor-mcp is the stateless inspection surface for the actor-machine: actor_snapshot validates and canonicalises a snapshot with its state hash; actor_current, actor_history, and actor_pending read the machine's current state, history stack, and pending requests with their guard verdicts; actor_evaluate gives the full guard evaluation of one change request; actor_strategy reports the strategy assignment and, with a probe hit, the branch evaluation and counterfactual.\nPass the snapshot document whole on every call - there is no session, handle, or server-side copy to refer back to. actor_evaluate and actor_dry_run also take the change request object {target, mode, reason}.\nSkip actor-mcp for anything that is not an actor-snapshot/1 document or a change request against one; it authors nothing and stores nothing.\nTyped refusals return as isError text results carrying the inspection core's message - the same text the actor-inspect CLI prints. An unknown tool name is the only protocol error (method not found). Read a refusal by name and stop; never fabricate a snapshot, request, or probe to make a call succeed."
```

- **Draft status: WIRED 2026-12-11** — the replacement string above is set verbatim in `get_info` (`INSTRUCTIONS` in `crates/torogao-actor-mcp/src/main.rs`) on branch `pax/torogao-mcp-features-20261211` (NSFW MCP feature wave); a unit test pins both counts. Not yet on `main` or in the installed `/opt` build.

## 2. Capability declarations

- **Source:** the live `server/discover` result (installed server, 2026-12-11).
- **Current declarations, as returned:**

```json
"capabilities": {
  "tools": {}
}
```

- **Net:**
  - The declared set is minimal and honest: tools only.
  - Unlike its two siblings in this repo, this server answers `prompts/list`, `resources/list`, and `resources/templates/list` with proper empty lists (verified live) while declaring none of those capabilities — the era-correct shape for an undeclared surface.

### completions

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - No surface exists for completions to attach to: live `prompts/list` returns `[]` and `resources/templates/list` returns `[]` (see §4).
  - Declaring it would promise a handler with nothing to complete.
- **Cite:** [MCP — Completion](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/completion)
- **What you enter** (only if a surface existed — actor-mcp enters nothing):

```json
"completions": {}
```

### experimental

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server offers no experimental, non-standard capability.
  - Everything it does is in the era's core surface.
- **Cite:** [MCP schema — `experimental` capability map](https://modelcontextprotocol.io/specification/2026-07-28/schema)
- **What you enter** (actor-mcp enters nothing):

```json
"experimental": {}
```

### extensions

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server declares no `io.modelcontextprotocol/ui` extension and serves no App resource; live `resources/list` returns `[]`.
  - Nothing to keep and nothing to add.
- **Cite:** [MCP — Extensions overview](https://modelcontextprotocol.io/extensions/overview)
- **What you enter** (actor-mcp enters nothing):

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
- **What you enter** (actor-mcp enters nothing):

```json
"logging": {}
```

### prompts

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server defines no prompts, and live `prompts/list` returns `[]` — the correct empty answer for an undeclared capability.
  - Its guidance to callers belongs in `instructions` (§1), not in prompt templates it does not have.
- **Cite:** [MCP — Prompts](https://modelcontextprotocol.io/specification/2026-07-28/server/prompts)
- **What you enter** (actor-mcp enters nothing):

```json
"prompts": { "listChanged": false }
```

### resources

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server serves no resources; live `resources/list` and `resources/templates/list` both return `[]`.
  - The snapshot documents it inspects are caller-supplied tool arguments, not server-held resources — there is nothing for a resource read to serve.
- **Cite:** [MCP — Resources](https://modelcontextprotocol.io/specification/2026-07-28/server/resources)
- **What you enter** (actor-mcp enters nothing):

```json
"resources": {}
```

### tools

- **Current:** declared `{}`
- **Recommended:** keep `{}`
- **Why:**
  - Backed live: 7 tools served from a compile-time-constant catalog (`actor_tools()` in `crates/torogao-actor-mcp/src/main.rs`).
  - No `listChanged` — the tool list cannot change within a build, so the flag's absence is accurate.
  - The `tools/list` and discover results carry a one-hour TTL with public cache scope in source (`CACHE_TTL_MS`), which the constant catalog makes safe.
- **Cite:** [MCP — Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- **What you enter:**

```json
"tools": {}
```

## 3. Per-tool annotations

- **Source:** live `tools/list` against the installed server — **7 tools**, and every one carries all four hints explicitly.
- **In source:** every tool in the catalog is built with the same explicit annotation set in `actor_tools()` (`crates/torogao-actor-mcp/src/main.rs`): readOnly T / destructive F / idempotent T / openWorld F, set per tool at construction — not derived from a posture formula.
- **Defaults:** "spec default" never applies, because nothing is unset.
- **Cite:** [MCP — Tools (annotations)](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- **What you enter — the surface's one profile:**

```json
"annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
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

### All 7 tools (live values)

| Tool | readOnly | destructive | idempotent | openWorld | Justification (from the live tool descriptions and the handler in `src/main.rs`) |
|---|---|---|---|---|---|
| actor_snapshot | T | F | T | F | Validate an actor-snapshot/1 document and return it in canonical form with its state hash. A pure function over the supplied document. |
| actor_current | T | F | T | F | The snapshot machine's current state, with its expiry evaluation (duration, frames remaining, the duration-elapsed guard). Pure read. |
| actor_history | T | F | T | F | The snapshot machine's history stack, oldest interrupted state first. Pure read. |
| actor_pending | T | F | T | F | The snapshot machine's pending change requests, each with its guard verdict (applies, or blocked by a named guard). Pure read — the verdicts are computed, nothing is applied. |
| actor_evaluate | T | F | T | F | Full guard evaluation of one change request against the snapshot machine: every guard with its observed value, the verdict, and the transition it *would* make. The transition is described, never taken. |
| actor_dry_run | T | F | T | F | Dry-run one change request on a fork of the snapshot machine: the guard evaluation plus the predicted post-tick outcome (state hash, current state, new trace lines). Its own description carries the load-bearing line: "The inspected machine is never mutated" — and the server holds no machine to mutate in the first place. |
| actor_strategy | T | F | T | F | The strategy assignment the snapshot carries (which strategies are active, what selected them), plus — with a probe hit — the branch evaluation and the counterfactual under the other hit strategy. Pure read over the document and the optional probe. |

- **Verdict: the profile is correct for all seven; no change recommended.**
  - This is the fleet's cleanest annotation surface: the server is stateless, every tool is a pure function over its arguments (source: `snapshot_arg` builds a fresh machine per call in `call_tool`), so readOnly T is not a claim about discipline — it is the architecture.
  - Idempotent T is exact for the same reason: with no server state, a repeat call with the same snapshot returns the same canonical document, byte-identical to the `actor-inspect` CLI's output on the same input.
  - openWorld F is correct: the domain is the supplied document and the built-in strategy registry, nothing external.

## 4. Completions candidates

- **Verdict: none — plainly, with the evidence.**
- **Why:**
  - Completions attach to prompt arguments and resource-template variables.
  - Live probes of the installed server return `prompts: []` and `resourceTemplates: []`.
  - There is no argument surface a `completion/complete` handler could serve, so the `completions` capability stays undeclared (§2).
- **The near-miss worth recording:**
  - `actor_evaluate`'s and `actor_dry_run`'s `request.target` is chosen from the snapshot's own state names, which *looks* like a completions candidate.
  - But completions do not apply to tool arguments — only to prompt arguments and resource-template variables — and this server is stateless: it holds no set to complete from between calls; the candidate set lives inside the caller's own document.
  - Until this server grows prompts: nothing to build.
- **Cite:** [MCP — Completion](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/completion)
- **What you enter** (the exchange shape, for when a surface exists — actor-mcp serves none today):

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
  - Every successful call already returns `structuredContent`.
  - None of the 7 tools declares an `outputSchema`.
- **In source:** `ok_result` in `crates/torogao-actor-mcp/src/main.rs` parses the inspection core's rendered canonical document back into a `Value` and sets it as the result's `structured_content`, alongside the text content — every answer is the core's canonical document, byte-identical to the `actor-inspect` CLI's output on the same input.
  - Refusals stay `isError` results carrying the typed error's text, with no structured content — by design, and correctly so.
  - An unknown tool name is the one protocol error (`METHOD_NOT_FOUND`); a missing `snapshot` argument is *not* — it returns as an `isError` refusal, per the module doc's dispatch rule.
- **Recommendation:** declare `outputSchema` — the emission already exists; the declaration is what lets clients validate and consume the payload as data. This surface is the fleet's easiest case: all seven payloads are one document family (`actor-snapshot/1` inspection documents) with shapes fixed by the inspection core.
- **Update 2026-12-11 (feature wave, branch `pax/torogao-mcp-features-20261211`):** `outputSchema` is now declared for **all 7 tools** (`output_schema_for` in `crates/torogao-actor-mcp/src/main.rs`), pinned from the inspection core's document builders in `crates/torogao-actor-machine/src/inspect.rs` — every document carries its `format` tag (`actor-current/1`, `actor-evaluation/1`, …) and the machine `state_hash` (the dry-run document: `source_state_hash` plus the nested `evaluation` and `outcome`), which is the actual shape the sketches below approximate.
- **Cite:** [MCP — Tools (`outputSchema` / `structuredContent`)](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)

- **Candidate 1 — actor_snapshot** (the canonical document + hash is the surface's root receipt)
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "state_hash": { "type": "string" }, "snapshot": { "type": "object" } }, "required": ["state_hash"] }
```

- **Candidate 2 — actor_evaluate / actor_dry_run** (the guard verdict is the value callers branch on)
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "verdict": { "type": "string" }, "guards": { "type": "array", "items": { "type": "object", "properties": { "name": { "type": "string" }, "observed": {}, "passed": { "type": "boolean" } } } } }, "required": ["verdict", "guards"] }
```

- **Candidate 3 — actor_current / actor_pending** (state + expiry; requests + verdicts)
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "current": { "type": "object" }, "pending": { "type": "array" } } }
```

- **The remaining tools** (actor_history, actor_strategy):
  - Follow the same pattern at lower urgency — declare once the inspection core's document shapes are pinned as schemas.
  - Field sets above are sketches to be pinned from the inspection core's document definitions at implementation time.
- **What stays text: error results, deliberately.**
  - A refusal is the inspection core's typed message — the same text the CLI prints.
  - Forcing it into a schema would spend the schema budget where no client needs machine shape.
  - The `isError` flag already carries the machine-readable part.

## 6. Gaps summary — the backlog this doc creates, ordered by value

- **Update 2026-12-11 (feature wave, branch `pax/torogao-mcp-features-20261211`):** gaps 1 and 2 below are **implemented on the branch** (the §1 replacement string wired in `get_info`; `outputSchema` declared 7/7, §5 update). Gap 3 (no card/specs pair of its own) remains — it is a gunsmith/bespoke generation act, not a code change, and is carried as the surface's only outstanding item.

- **1. `instructions` exists but carries no rules.**
  - The current string (244 chars, one line) describes the surface accurately but never states the three things a caller gets wrong without it: pass the snapshot whole on every call (there is no handle), skip the server for anything that is not a snapshot document, and read `isError` refusals as the gate working.
  - Fix: replace it with the §1 string in `get_info` (1,330 chars, first line 207). One string, no surface change.
- **2. `outputSchema` declared on 0 of 7 tools while all 7 already return `structuredContent`.**
  - The payload discipline exists; the declaration doesn't — and this is the fleet's cheapest instance of the gap, because all seven payloads are one canonical document family.
  - Fix: pin the inspection documents' shapes and declare them (§5). Pure declaration work against an existing behaviour.
- **3. No card or specs pair of its own.**
  - actor-mcp is a guest in `/opt/torogao`: the `/opt/torogao/specs/` pair covers the CLI server only, so catalogue tooling that reads cards never sees this server's 7 tools, its instructions, or its era pin.
  - Fix: a card/specs pair for actor-mcp under its own name (a gunsmith/bespoke generation act, not a code change) — or an explicit recorded decision that the CLI card's home is its home. Either way, the current silence should become a stated disposition.
- **Everything else probed needs no work:**
  - The capability declarations (tools only, honestly minimal)
  - All 7 tools' annotations — the fleet's cleanest surface
  - The empty-list answers for prompts and resources (the era-correct shape its CLI sibling does not yet match)
  - The absence of completions
