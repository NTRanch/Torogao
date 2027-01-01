# Estate Map — torogao-face-conductor

Tools, MCPs, and paths this skill touches (Owner rule
2026-12-20).

## Engine of record

- **torogao** (NSFW engine): repo `NTRanch/torogao`; primo
  mirror `~/.GH/NTRanch/torogao` (primo); the crate of record
  is `crates/torogao-face-conductor` (landed on main at `f2652621`,
  2026-12-25).
- Drive skill: `ai-mcp-mcp-skill-over-mcp-async-drive-torogao`.
- Parity ledger of record: `docs/programme/parity-ledger.md`
  in the torogao tree — the foundation's LANDED entry and its
  named programme-deferred remainders live there.

## Sibling skills (this family, NTRanch side)

- `dev-anim-torogao-batch-sampler` (SK-0716)
- `dev-anim-torogao-cine-vocab` (SK-0717)
- `dev-anim-torogao-crowd` (SK-0718)
- `dev-anim-torogao-face-conductor` (SK-0719)
- `dev-anim-torogao-pbd-deform` (SK-0720)
- Vulkan line: `dev-vulkan-torogao-compute-simulation`
  (SK-0709), `dev-vulkan-torogao-scene-tooling` (SK-0710).

## Neighbouring crates

- Built on `torogao-viseme` (phoneme cues, governed `VisemeMap`, Fac_ mouth channels) — the conductor is the layer above it.
- Baked face sequences feed torogao's frozen-spec timeline renders as artefacts; sampling of body animation is `torogao-batch-sampler` (`dev-anim-torogao-batch-sampler`).

## Records

- Gap census: hatch
  `~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3.
- Landing account: hatch
  `~/workspace/zzz-capability-gaps-20261225/child-torogao.md`.
- Skill-family account: hatch
  `~/workspace/zzz-capability-gaps-20261225/child-skills-torogao.md`.
