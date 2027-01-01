---
name: game-engine-operate-torogao-editor
description: >-
  Operate the Torogao editor app itself as a user: the 12 Persona
  areas (Playroom, Creator, Scenes, Effects, Audio, Writer, Video,
  Tracking, Toolbox, Convert, Tutorials, Settings), Persona stage
  vs Nerd mode, rig/scene/playroom workflows, and the editor
  command skeleton. Use when opening, driving, touring, or
  teaching Torogao the application, when a lane must use the
  editor UI rather than author animation through code, or when
  checking what an area does. Distinct from
  game-authoring-animate-a-character (which owns animation construction
  routes and gates) and ai-mcp-mcp-skill-over-mcp-async-drive-torogao (the CLI/MCP surface).
  Trigger keywords: torogao editor, Persona stage, Nerd mode,
  Playroom, Creator area, torogao-app, area previews,
  --persona-audit.
compatibility: Requires the torogao-app binary of record on primo (/opt/torogao/bin/torogao-app) and a Persona stage or headless-eval route.
metadata:
  evidence:
    strength: self-reported
    supporting-families: 0
    maturity: unrated
  origin_lane: ntranch
  content_label: nsfw
---

# Torogao Editor — operating the app

Torogao (repo `NTRanch/torogao`, version of record **0.6.0** —
`/opt/torogao/specs/server.json` carries 0.6.0 in both version
fields, read live 2026-12-19) is
Nice Thoughts Ranch's character-animation editor: 2D puppet rigs,
governed expressions, scenes, and a playroom. Began as a fork of
Inochi Creator / inochi2d (D, BSD-2-Clause), ported to **100%
Rust** (phases A–F gate-passed); the D build is the frozen
reference. The app crate is `crates/torogao-app`; the installed
app of record is `/opt/torogao/bin/torogao-app` (sha256
`9662114b…`, read live 2026-12-19).

## Two presentations, one skeleton

- **Persona stage (default)** — whole-UI stage: rail, title, host
  strip, command stage. Model in `torogao-app/src/persona.rs`.
- **Nerd mode** — traditional panel UI, user toggle, default OFF.

Both drive the **same commands, state, and records**; every
registry capability reachable in Nerd mode must be reachable in
Persona (parity is a gate, checked headlessly with
`--persona-audit`, which prints the Persona model's twelve
readability-rule checks). Per the estate editor command-stack
standard, mutations flow through named commands — never invent a
direct-mutation path the app does not expose.

Audio silence is structural here: the Persona build plays no
audio; confirmation is motion + proportion + palette, and
refusals read as typed, visible refusals.

## The 12 areas (rail order)

Verified against `crates/torogao-app/src/persona.rs` in the
primo mirror, read live 2026-12-19: the twelve area titles
below appear in exactly this rail order.

| Area | What the user does there |
| --- | --- |
| Playroom | Load a repertoire, play/stop performances (Stop → Play restarts from frame 0; Play picks the first animation), session/state work (`playroom-*`, `session-validate`, `apply-state`, `physics-preview`, `list-states`) |
| Creator | Create characters, author hitareas/events, instantiate templates, packs and prefsets (`create-character`, `hitareas-author`, `events-author`, `instantiate-template`, `pack-info`, `prefset-*`) |
| Scenes | Scene info and validation (`scene-info`, `scene-validate`) |
| Effects | Effects validate/compile, fluid sim (`effects-validate`, `effects-compile`, `fluid-sim`) |
| Audio | Bake, render, validate audio (`audio-bake`, `audio-render`, `audio-validate`) — files only, never playback on primo |
| Writer | Writing surface for scene/story text |
| Video | Video surface (recording/export workflows) |
| Tracking | Tracking / VMC-OSC interop surface |
| Toolbox | Utility tools homed by functional class |
| Convert | Format conversion surface |
| Tutorials | Guided tutorials |
| Settings | App settings |

Command families are grouped in `persona.rs` (`F2`/`F3`/`F6`/
`F8`/`F9`/`F10`/`F11` classes in the skeleton table); read that
table before claiming a command exists — do not invent one.

## Previews are stage previews, not feature demos

`docs/previews/` holds one silent MP4 per area, recorded from the
app itself (Xvfb 1280×900, fixture `yui-repertoire.inx`) — all
twelve MP4s and the README verified present in the primo mirror,
read live 2026-12-19.
`docs/previews/README.md` is explicit: each shows the area's
**stage** (rail, title, host strip, command stage) with the host
repertoire loaded — tools are listed, not exercised — and the
Playroom puppet carries no textures (moving geometry is the
fixture's honest look). Caption them fixture/stage class per the
hero-review rules; never present a preview as a finished feature
demo. Verification of record: sampled frames classified against
the Phase F per-area eye sheets, 3–8× margin.

## Operating rules

1. **Identify the area first**, then its command list from
   `persona.rs` / the stage itself — never from memory.
2. **Dual usability:** anything done by hand must also be
   drivable to surgical precision through code (CLI/headless —
   see `ai-mcp-mcp-skill-over-mcp-async-drive-torogao`); if a workflow exists only as clicks,
   say so as a gap, don't improvise a second path.
3. **Headless checks before eye claims:** `--persona-audit` for
   the Persona model, `--headless-eval` (`headless.rs`) for
   parameter evaluation. The look itself is the Owner's eye gate,
   never self-approved.
4. Rigs, scenes, and playroom content are NSFW-lane material:
   keep worked examples in-lane (Bloch law).

## Not this skill

- Building/animating a character (routes, identity lock, A10
  gates): `game-authoring-animate-a-character` and the parametric-build
  family.
- CLI verbs, MCP/A2A, broker, format migrations, release sync:
  `ai-mcp-mcp-skill-over-mcp-async-drive-torogao`.
- Mesh fitting from images/video: `game-3d-convert-img-video-mesh`.

## Guardrails

- Preconditions: the app build of record is identified from the live census (references/live-census-20261219.md and the app itself), not from memory.
- Forbidden: claiming an area's behaviour from memory instead of its command list; self-approving the look of any area or preview — the eye gate is the Owner's; improvising a click-only second path where dual usability requires a code route.
- Stop conditions: the live app disagrees with the census of record — stop and record the drift instead of teaching from the stale census.
- Owner escalation: visual verdicts on the editor's look, and any census correction that changes a taught workflow, go to the Owner.

## Outputs

- Artefacts and homes: the driven editor session's products (audit output, eval results, toured/taught workflow notes) recorded in the commissioning lane's record; no artefact is written into the app tree by this skill.
- Verification: --persona-audit for the Persona model and --headless-eval for parameter evaluation run before any claim about behaviour or look.
- Failure output: a headless check failure is reported as a failure with its output — never restated as a visual claim.
