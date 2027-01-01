# Estate Map — torogao-pbd-deform

Tools, MCPs, and paths this skill touches (Owner rule
2026-12-20).

## Engine of record

- **torogao** (NSFW engine): repo `NTRanch/torogao`; primo
  mirror `~/.GH/NTRanch/torogao` (primo); the crate of record
  is `crates/torogao-pbd-deform` (landed on main at `f2652621`,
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

- R-6 springs and `deform-approx` remain torogao's character-local secondary motion; this crate is the PBD class beside them, not a replacement.
- Solved output reaches bones through `bone_handoff`; body posing itself is `torogao-batch-sampler` (`dev-anim-torogao-batch-sampler`).

## Records

- Gap census: hatch
  `~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3.
- Landing account: hatch
  `~/workspace/zzz-capability-gaps-20261225/child-torogao.md`.
- Skill-family account: hatch
  `~/workspace/zzz-capability-gaps-20261225/child-skills-torogao.md`.
