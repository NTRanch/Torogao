# torogao-crowd Guide

The deep reference behind `dev-anim-torogao-crowd`. Primary sources: the
landed crate in the torogao tree (primo
`~/.GH/NTRanch/torogao/crates/`, main `f2652621`), its landing
account at hatch
`~/workspace/zzz-capability-gaps-20261225/child-torogao.md`,
and the gap census at hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3. Where
this guide and the crate's own doc comments disagree, the
crate wins and the guide is the defect.

## Contents

1. What landed, and what it is for
2. The clip-texture baker
3. The OneState graph sampler
4. The montage model
5. NOT-YET-COVERED (programme-deferred, not usable capability)

## 1. What landed, and what it is for

Census item B4 (RECORD §3): ZZZ crowd animation is a three-path architecture — a CPU animator with script-defined animation graphs (OneState/SimpleOneState), a clip-texture GPU path (clip textures + vertical atlas + instancing), and a montage manager over both, plus a LookAt-IK pass with fades. Neither engine had any crowd system. The crate landed as torogao main commit `0d19a0ee` with 7 tests, half validation / half adversarial, building the data foundation all three paths share.

## 2. The clip-texture baker

`bake_clip_texture` samples a registered clip through `torogao-batch-sampler` and freezes it as a `ClipTexture`: a vertical atlas whose rows are frames and whose columns are bones × `CHANNELS_PER_BONE` (10 — the sampler's ten Component lanes). Serialised as `torogao-clip-texture/1` bytes; twin bakes are byte-identical (test-proven). Frame counts are bounded by `ATLAS_FRAMES_MAX` 1,000,000.

## 3. The OneState graph sampler

`OneStateGraph { clip, speed, looping }` is the census's OneState/SimpleOneState shape as data. `sample(registry, skeleton, agent_time)` scales the agent's local time by `speed`, wraps it modulo the clip duration when `looping` is set, and samples through the batch sampler's `sample_clip`. Construction refuses an empty clip name (`EmptyClipName`) and a non-finite or non-positive speed (`BadSpeed`).

## 4. The montage model

A `MontageSegment` carries a clip name, an `i32` priority, a start and duration, and an inclusive agent range (`agent_first..=agent_last`). `Montage::new` validates: at most `SEGMENTS_MAX` 100,000 segments, non-empty clip names, finite positive durations, and `agent_last >= agent_first` (`SegmentOutOfRange`). `Montage::evaluate(agent, time)` is deterministic: among segments covering the agent at that time, the highest priority wins and ties break to the lowest segment index (test-proven); it returns the winning clip and its segment-local time, or `None`.

## 5. NOT-YET-COVERED (programme-deferred, not usable capability)

- **The full three-path crowd runtime** — the CPU/GPU/montage runtime dispatch as a running system is a named programme item in the Phase 8/runtime parity ledgers. This crate is the data foundation the paths share.
- **The instanced rendering path** — clip textures are baked data; nothing in this crate draws an instanced crowd.
- **The LookAt-IK job pass** (with fades) — not built; also a named programme item.
