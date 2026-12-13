# AGENTS.md — Torogao (torogao-scene3d-20261211)

## What this repo is

A Torogao tree dated 20261211 in its directory name. Torogao, from
Nice Thoughts Ranch, is a character-animation editor: 2D puppet rigs,
governed expressions, scenes, and a playroom, with a Persona-style
stage UI and a traditional panel UI ("Nerd mode") one toggle away.

History from the README: it began as a downstream fork of the Inochi
Creator / inochi2d codebase (BSD-2-Clause) written in D, and has been
ported to 100% Rust (port phases A–F, all gate-passed); the D build,
complete and gated through phase P5b, is frozen as the reference
implementation the port was verified against. See `PORT-PLAN.md`;
the README states the Rust port is complete and landed on `main`.

`server.json` (version 0.6.0) describes the Torogao CLI tools:
registry, MCP/A2A servers, scenes, writer, tutorials, toolbox, and
conversion. `.well-known/agent-card.json` describes the MCP server
(stdio transport, rmcp) serving one tool registry.

## Layout

- `crates/` — workspace members in `Cargo.toml`, including
  `deform-approx`, `lane-gate`, `posed-envelope3`, `torogao-app`,
  `torogao-author`, `torogao-cli`, `torogao-engine`,
  `torogao-format`, `torogao-gen`, and `torogao-meshfit`.
- `apps/` — present in this tree's root listing alongside `crates/`.
- `contracts/`, `fixtures/`, `packs/`, `scenes/`, `templates/`,
  `workflows/`, `tools/`, `tests/`, `sfx/`, `hv-proof-scene/`,
  `estate-records/` — data, scaffolding, and tests.
- `docs/` — `GAP-ANALYSIS.md`, `PLATE-SPEC.md`, `capabilities.md`,
  cast records, previews, and render3d material.
- Root records: `FEATURE-GAPS.md`, `RUNG2-BRIEF.md`, `CHANGELOG.md`.
- `.ai/roadmap.md` — bloch roadmap, kind=unclassified.
- `flake.nix` / `flake.lock`, `rust-toolchain.toml` — pinned tooling.
  A `target/` build directory is present in the root listing.

## Build and test

Per the header comments in `flake.nix`:

- `nix build` — sandboxed package build (crane; no network at build
  time, all inputs pinned in `flake.lock`).
- `nix flake check` — the package build; its check phase runs the
  test suite where `doCheck` is set.
- `nix develop` — dev shell with the pinned toolchain.
- Cargo remains the fast dev loop on the host. The roadmap's baseline
  verify commands are `cargo build` and `cargo test`.

Profile note from `flake.nix`: the package is built and checked in
the dev profile, not crane's default release, because
torogao-format's motion-clip golden tests freeze naga's SPIR-V
emission byte-for-byte and that emission is profile-sensitive; the
dev profile reproduces them exactly and is what the repo's own
`cargo test` gate runs.

## Conventions the evidence states

- Rust-pure work; the D build is a frozen reference implementation.
- Roadmap discipline (`.ai/roadmap.md`): `bloch task start R-xxx
  --agent <you>` before a task, `bloch task done R-xxx` when complete
  (runs every `verify:` command; green only if all pass; no
  override), `bloch task fail R-xxx --error "..."` for failures.
- Version note from the roadmap: the tree's version was corrected
  from 1.0.0 to 0.4.0 (see `CHANGELOG.md`); R-601's 1.0.0 bump remains
  future work that closes only on gate evidence.

## Memory and skills

- Memory: lessons learned the hard way land in `.ai/memory/lessons.md`
  via the inbox/promote flow in `.ai/roadmap.md`, surfaced in every
  HANDOFF.
- Skills: no `skills/` directory appears in this repo's root listing.
  `CLAUDE.md` already exists in this repo for Claude Code specifics.
