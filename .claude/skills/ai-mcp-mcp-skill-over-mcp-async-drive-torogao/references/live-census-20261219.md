# Live census — torogao, 2026-12-19 (GQ-05 refresh)

All facts read firsthand on primo via read-only commands
(`primo-ssh`: cat / ls / rg / git log+status, bounded stdio
probes). No service was started; the stdio probes open the
binary, answer, and exit.

## Registry pair of record

- `/opt/torogao/specs/server.json` — name
  `io.github.NTRanch/torogao`, version **0.6.0** in both the
  top-level `version` and `packages[0].version`; versionNote
  records the 0.5.3 CLI line cut over to 0.6.0; generated
  2026-12-16 by gunsmith 0.10.0 from sourceCommit `97cf6a1f`.
- `/opt/torogao/specs/agent-card.json` — name Torogao,
  version 0.6.0, invocation `/opt/torogao/bin/torogao mcp`,
  protocolEra 2026-07-28, transport stdio, implementation
  rmcp; the capabilities extension lists exactly **105
  tools**.

## Live probes (2026-12-19)

Handshake shape for all modern-era faces: `server/discover`
first (a legacy `initialize` draws the era guard's designed
`-32022` refusal), then `tools/list`, every request carrying
`_meta` with `io.modelcontextprotocol/protocolVersion` =
`2026-07-28` and `io.modelcontextprotocol/clientCapabilities`.

- `torogao mcp` — discover OK (supportedVersions
  [2026-07-28]); **tools/list = 105 tools**, first
  `apply-fixes`, agreeing with the card name-for-name at the
  head of the list.
- `actor-mcp` — discover OK; serverInfo actor-mcp 0.1.0;
  **7 tools**: actor_snapshot, actor_current, actor_history,
  actor_pending, actor_evaluate, actor_dry_run,
  actor_strategy. The era-guard abort recorded against the
  older `b03edeb5` build does not reproduce on this build.
- `torogao-model-mcp` — discover OK; **4 tools**: eval,
  export, inspect, tx — agreeing with its card.

## Installed binaries (`/opt/torogao/bin/`, sha256 read live)

| Binary | sha256 (prefix) | Notes |
| --- | --- | --- |
| torogao | `70cbad11…` | usage: `inspect\|validate\|export-rig\|physics-preview\|list-templates\|instantiate-template\|mcp\|a2a\|registry-dump` |
| torogao-app | `9662114b…` | editor app (see the torogao-editor skill) |
| actor-mcp | `58b5c704…` | 2026-12-14 build; 7 tools, handshake clean |
| torogao-model | `37dba513…` | CLI: `eval\|inspect\|render\|repl\|spec`; export stl/obj/glb/3mf/step |
| torogao-model-mcp | `13099ac2…` | 4 tools; registry pair at `/opt/torogao/specs/torogao-model/` (io.github.NTRanch/torogao-model, 0.1.0, from `dc8f4550`) |
| l2d_intake | `28bb7ef1…` | `check\|redraw\|complete <anchor.png>…` |
| puppet_contract | `638e61e8…` | `emit <model.inx>` \| `check <registered.json> <model.inx>` |
| geofunc_probe | `03bc45df…` | 2026-12-18 build; specs at `/opt/torogao/specs/geofunc/`, Python sidecar at `/opt/torogao/tools/geofunc/` |
| tools/rig-check | `b6acb217…` | second torogao-cli binary, under `/opt/torogao/tools/` |

`/opt/torogao/config/` holds exactly `geofunc.env`.

## Version stamps (primo mirror `~/.GH/NTRanch/torogao`)

- Root `Cargo.toml` `[workspace.package]`: 0.6.0.
- `crates/torogao-cli/Cargo.toml`: 0.6.0.
- `CHANGELOG.md` top: **0.6.0 — 2026-11-27**.
- Tags: `v0.6.0` present; retired first line kept as
  `archive/torogao-0.6.0-old-line`; `v0.5.2` also present.
- `crates/torogao-accel/Cargo.toml`: 0.6.0 (excluded
  workspace, hand-kept). `torogao-creator` /
  `torogao-garment-build`: 0.1.0.
- Local `main` ref: `3dc9d65d` (schisma title embedding,
  2026-12-19). Mirror checkout: branch
  `pax/avatar-transfer-adapter-20261219` at `5f9acdd1`,
  dirty (server.json + .well-known/agent-card.json modified,
  untracked scratch) — checkout state, not census status.

## ComfyUI migration state (tree, read live)

- Doctrine: torogao must not depend on or use ComfyUI;
  native executor Phase A landed 2026-12-13; retirement is
  Phase G.
- Native routes present in tree: `crates/torogao-gen`
  (diffusion core, "taking over the NSFW stills lane from
  the external ComfyUI runtime") fronted by
  `torogao-gen-broker` (routes: origination → torogao-gen
  seat; edit → torogao-edit-broker; comfy → torogao-comfy
  driver); `torogao-edit-broker` supports `--native-driver`
  (the sd.cpp seat `torogao-edit-sd-driver`, "runs no
  ComfyUI at all") beside the ComfyUI driver seat
  (edit-local.py, :8189).
- Residue present in tree: `crates/torogao-comfy` (C1
  driver; ports edit 8189 / trellis 8190 / stills 8191),
  `crates/torogao-edit-broker`, `workflows/comfy/` (packs,
  qwen-edit, trellis2-blockout, REGISTRY.toml, CENSUS.md),
  and `/opt/comfyui` on primo.
