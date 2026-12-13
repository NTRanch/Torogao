# AGENTS.md — Torogao (torogao-pen3)

## What this repo is

Torogao, from Nice Thoughts Ranch: a character-animation editor —
2D puppet rigs, governed expressions, scenes, and a playroom — with a
Persona-style stage UI and a traditional panel UI ("Nerd mode") one
toggle away.

Torogao began as a downstream fork of the Inochi Creator / inochi2d
codebase (BSD-2-Clause) written in D. It has been ported to 100% Rust
(port phases A–F, all gate-passed); the D build, complete and gated
through phase P5b, is frozen as the reference implementation the port
was verified against. The port plan is `PORT-PLAN.md`; per the README,
the Rust port is complete and landed on `main`.

`server.json` describes the Torogao CLI tools (registry, MCP/A2A
servers, scenes, writer, tutorials, toolbox, and conversion) at
version 0.6.0, and `.well-known/agent-card.json` describes Torogao as
an MCP server (stdio transport, rmcp) serving one tool registry.

## Layout

- `crates/` — the Rust workspace members, including `torogao-app`,
  `torogao-author`, `torogao-cli`, `torogao-engine`, `torogao-format`,
  `torogao-combat`, `torogao-gen`, `torogao-mobile-core`, and others
  listed in the workspace `Cargo.toml`.
- `contracts/`, `fixtures/`, `packs/`, `scenes/`, `templates/`,
  `workflows/` — project data and scaffolding.
- `docs/` — gap analyses, plate spec, reference images, cast records,
  previews, and rung verdicts.
- `tools/`, `tests/`, `sfx/`, `hv-proof-scene/`, `estate-records/`.
- `FEATURE-GAPS.md`, `RUNG2-BRIEF.md`, `CHANGELOG.md` — status records.
- `flake.nix` / `flake.lock` — Nix flake (see Build below).
- `.ai/roadmap.md` — the bloch roadmap (kind=unclassified).

## Build and test

Evidence in `flake.nix`:

- `nix build` — sandboxed package build (crane; no network at build
  time, all inputs pinned in `flake.lock`).
- `nix flake check` — the package build; its check phase runs the test
  suite where `doCheck` is set.
- `nix develop` — dev shell with the pinned toolchain.
- Cargo remains the fast dev loop on the host. The roadmap's baseline
  verify commands are `cargo build` and `cargo test`.

Profile note from `flake.nix`: this package is built and checked in
the dev profile, not crane's default release, because
torogao-format's motion-clip golden tests freeze naga's SPIR-V
emission byte-for-byte and that emission is profile-sensitive — the
dev profile is what the repo's own `cargo test` gate runs.

## Conventions the evidence states

- Rust-pure port: the D implementation is a frozen reference, not a
  build target.
- Roadmap discipline (`.ai/roadmap.md`): run `bloch task start R-xxx
  --agent <you>` before working a task and `bloch task done R-xxx`
  when complete — done runs every `verify:` command and flips the task
  green only if all pass; there is no override. Record failures with
  `bloch task fail R-xxx --error "..."`.
- The roadmap notes the tree's version was corrected from 1.0.0 to
  0.4.0 (see `CHANGELOG.md`); do not re-bump on assumption — the 1.0.0
  bump closes only on gate evidence.

## Memory and skills

- Memory: lessons learned the hard way land in `.ai/memory/lessons.md`
  via the inbox/promote flow described in `.ai/roadmap.md`, and are
  surfaced in every HANDOFF.
- Skills: no `skills/` directory is shown in this repo's root listing;
  the skills slots to check are `.claude/skills/` (Claude Code) — see
  `CLAUDE.md`, which already exists in this repo.
