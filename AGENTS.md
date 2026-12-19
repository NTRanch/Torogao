# AGENTS.md — NTRanch/torogao

Torogao is Nice Thoughts Ranch's character-animation editor and
engine: 2D puppet rigs, governed expressions, scenes, and a
playroom, with a Persona-style stage UI and a traditional panel UI
("Nerd mode") one toggle away. `CLAUDE.md` in this repo also
exists and carries Claude-specific notes; this file is the
primary instruction file for other agents.

## Where the tree stands

- Torogao began as a downstream fork of Inochi Creator /
  inochi2d (BSD-2-Clause, written in D) and has been ported to
  100% Rust — port phases A–F all gate-passed, landed on `main`.
  The D build, gated through phase P5b, is frozen as the
  reference implementation the port was verified against. The
  port plan is `PORT-PLAN.md`; `FEATURE-GAPS.md` tracks known
  gaps. The tree stays Rust-pure: no new D, and no ComfyUI
  dependency anywhere.
- This is the NSFW-side engine (NTRanch lane). Content and code
  governed by Bloch lane law do not cross to Qompass repos; when
  in doubt about a record's lane, treat NTRanch-origin material
  as NSFW-classified.

## Layout

A large Cargo workspace under `crates/` — among them
`torogao-engine`, `torogao-format`, `torogao-app`,
`torogao-author`, `torogao-cli`, `torogao-combat`,
`torogao-companion`, `torogao-gen`, `torogao-meshfit`,
`lane-gate`, `deform-approx`, and `posed-envelope3` — plus `apps/`,
`scenes/`, `packs/`, `templates/`, `tools/`, `workflows/`, and
`tests/`. The MCP/A2A face (`io.github.NTRanch/torogao`, see
`server.json`) serves one tool registry (57 tools) for realtime
2D puppet projects: inspection and validation, rig templates and
export, governed expressions and characters, audio/viseme work,
physics and effects.

## Build and test — read this before gating

- Toolchain is pinned in `rust-toolchain.toml`; the fast loop is
  cargo on the host, and the Nix flake provides the reproducible
  route (`nix build`, `nix flake check`, `nix develop`).
- Profile trap, proven on primo (2026-12-02) and recorded in
  `flake.nix`: torogao-format's motion-clip golden tests freeze
  naga's SPIR-V emission byte-for-byte, and that emission is
  profile-sensitive. `cargo test --release -p torogao-format
  --test motion_clip_golden` fails 3 goldens on the host too,
  while the dev profile reproduces them exactly. Gate in the dev
  profile — a release-profile golden failure is the known trap,
  not a regression.
- Shipped animation is code: frozen hashed spec → timeline
  compiler → rig/curve data, double-rendered byte-identical.
  Diffusion image-to-video output is reference only, never ships.

## Working rules

- Characters are identity-locked at intake: the keeper portrait
  governs the canon spec, and recognizability is the Owner's eye
  call. Expression work passes only from judged-size stills with
  the moving mechanism named and probe-verified — a morph's name
  is never evidence of what it moves.
- Caption any frame shown to the Owner with its class (fixture /
  construction / finished); quality language attaches only to
  finished-class frames.
- `.agents/roadmap.md` is worked through bloch (`bloch task start
  R-xxx` / `bloch task done R-xxx`, which runs the task's
  `verify:` commands with no override). Its Phase 1–6 items stand
  as recorded — the tree's version was corrected from 1.0.0 to
  0.4.0, and no roadmap item flips on anything but gate evidence.
- Discovery metadata (`server.json`, `.well-known/agent-card.json`)
  describes the live surface; keep it in sync with the registry
  as implemented.
- Never commit secrets or credentials. Land work on a named
  branch; pushes and merges run under the Owner's per-push
  discipline.
