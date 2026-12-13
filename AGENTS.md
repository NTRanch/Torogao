# AGENTS.md — Torogao (torogao-pen3rev)

## What this repo is

This tree is Torogao, the Nice Thoughts Ranch character-animation
editor: 2D puppet rigs, governed expressions, scenes, and a playroom,
presented through a Persona-style stage UI with a traditional panel
UI ("Nerd mode") one toggle away.

Origin, per the README: Torogao began as a downstream fork of the
Inochi Creator / inochi2d codebase (BSD-2-Clause) written in D, and
has been ported to 100% Rust (port phases A–F, all gate-passed). The
D build — complete and gated through phase P5b — is frozen as the
reference implementation the port was verified against. The plan is
`PORT-PLAN.md`; the README states the Rust port is complete and
landed on `main`.

The registry-facing descriptions: `server.json` (version 0.6.0)
covers the Torogao CLI tools — registry, MCP/A2A servers, scenes,
writer, tutorials, toolbox, and conversion — and
`.well-known/agent-card.json` describes an MCP server (stdio
transport, rmcp) serving one tool registry for realtime 2D puppet
projects.

## Layout

- `crates/` — workspace members named in `Cargo.toml`, among them
  `torogao-app`, `torogao-author`, `torogao-cli`, `torogao-engine`,
  `torogao-format`, `torogao-combat`, `torogao-gen`,
  `torogao-mobile-core`, `torogao-companion`, and `torogao-loops`.
- `contracts/`, `fixtures/`, `packs/`, `scenes/`, `templates/`,
  `workflows/`, `tools/`, `tests/`, `sfx/`, `hv-proof-scene/`,
  `estate-records/` — data, scaffolding, and test material.
- `docs/` — `GAP-ANALYSIS.md`, `PLATE-SPEC.md`,
  `PRIMA-TOROGAO-GAP-ANALYSIS.md`, cast and preview material.
- Root records: `FEATURE-GAPS.md`, `RUNG2-BRIEF.md`, `CHANGELOG.md`,
  `PORT-PLAN.md`.
- `.ai/roadmap.md` — bloch roadmap, kind=unclassified.
- `flake.nix` / `flake.lock`, `rust-toolchain.toml` — pinned tooling.

## Build and test

From the header comments in `flake.nix`:

- `nix build` — sandboxed package build (crane; no network at build
  time, inputs pinned in `flake.lock`).
- `nix flake check` — the package build, whose check phase runs the
  test suite where `doCheck` is set.
- `nix develop` — dev shell with the pinned toolchain and native
  inputs.
- Cargo is the fast dev loop on the host; the roadmap's baseline
  verify commands are `cargo build` and `cargo test`.

Profile caution from `flake.nix`: builds and checks use the dev
profile, not crane's default release. torogao-format's motion-clip
golden tests freeze naga's SPIR-V emission byte-for-byte, that
emission is profile-sensitive, and the dev profile is what the
repo's own `cargo test` gate runs.

## Conventions the evidence states

- The D implementation is a frozen reference; new work is Rust.
- Roadmap discipline (`.ai/roadmap.md`): `bloch task start R-xxx
  --agent <you>` before working a task, `bloch task done R-xxx` on
  completion (it runs every `verify:` command; green only if all
  pass; no override), and `bloch task fail R-xxx --error "..."` to
  record a failure.
- Version caution from the roadmap: the tree's version was corrected
  from 1.0.0 to 0.4.0 (see `CHANGELOG.md`); the 1.0.0 bump is future
  work that closes only on gate evidence.

## Memory and skills

- Memory: lessons learned the hard way land in `.ai/memory/lessons.md`
  via the inbox/promote flow in `.ai/roadmap.md`, surfaced in every
  HANDOFF.
- Skills: no `skills/` directory appears in this repo's root listing.
  `CLAUDE.md` already exists in this repo and covers the Claude Code
  side; check `.claude/skills/` there as it directs.
