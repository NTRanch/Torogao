---
name: dev-anim-torogao-crowd
description: "Use torogao's crowd animation foundation (crate torogao-crowd) for crowd work in the estate NSFW engine: the deterministic clip-texture baker (bake_clip_texture sampling clips through torogao-batch-sampler into a vertical atlas, torogao-clip-texture/1), the OneStateGraph single-state CPU graph sampler (clip, speed, looping as data), and the Montage data model with its deterministic priority evaluator over inclusive agent ranges. Use when torogao work needs crowd clip textures, a OneState-class crowd graph, or montage segment data for NPC crowds. Trigger keywords: torogao-crowd, NPCCrowd, bake_clip_texture, clip texture, torogao-clip-texture, OneStateGraph, Montage, crowd animation.Not for instanced crowd rendering or LookAt-IK, which this foundation does not provide."
license: Apache-2.0
compatibility: >
  Requires the torogao tree (primo ~/.GH/NTRanch/torogao, main at or
  past f2652621) and a Rust toolchain able to build the crate;
  usable by any coding agent that can read the guide and invoke
  cargo. Host code is Rust under Tiger Style Rust.
metadata:
  content_label: nsfw
  engine: torogao
  family: anim-foundations
allowed-tools: Read Edit Bash
---

# Torogao Crowd — clip-texture baker, OneState graph, montage foundation

## Purpose

ZZZ's crowd animation (census S4, NPCCrowd.Animation) is a bespoke three-path architecture: a CPU animator with script-defined graphs (OneState/SimpleOneState), a clip-texture GPU path (clip textures + vertical atlas + instancing), and a montage manager over both, plus a LookAt-IK pass. Torogao had no crowd system at all. `torogao-crowd` (landed 2026-12-25, torogao main `f2652621`, commit `0d19a0ee`) builds the data foundation all three paths share. This skill covers that foundation only — the runtime paths are named as not yet covered. Full guide:
[references/CROWD_GUIDE.md](references/CROWD_GUIDE.md);
estate map: [references/estate-map.md](references/estate-map.md).

Provenance: authored from the landed crate and its landing
account — hatch
`~/workspace/zzz-capability-gaps-20261225/child-torogao.md`
(B-foundation landing, torogao main `f2652621`) and the gap
census at hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3.
Registry: SK-0718.

## Workflow

1. **Bake clip textures from registered clips** — `bake_clip_texture` samples a clip through `torogao-batch-sampler` into a `ClipTexture`: rows are frames, columns are bones × `CHANNELS_PER_BONE` (10) channels, serialised as `torogao-clip-texture/1` bytes. Twin bakes are byte-identical.
2. **Give agents a OneState graph** — `OneStateGraph::new(clip, speed, looping)` is a single-state graph as data; `sample(registry, skeleton, agent_time)` advances the agent's local time (speed-scaled, wrapped when looping) and samples through the batch sampler. Empty clip names and non-positive or non-finite speeds are named refusals.
3. **Lay out the montage as data** — `Montage` holds `MontageSegment`s — clip, priority, start, duration, and an inclusive agent range (`agent_first..=agent_last`). Segment counts are bounded by `SEGMENTS_MAX` 100,000; reversed agent ranges refuse.
4. **Evaluate deterministically** — `Montage::evaluate(agent, time)` returns the winning segment's clip and segment-local time: highest priority wins, ties break to the lowest segment index. There is no randomness and no iteration-order dependence to tune.

## Operating Rules

- **The baker samples through torogao-batch-sampler.** Clip textures are sampler output frozen into an atlas; a private sampling path inside crowd work would fork the blend law and the determinism story.
- **The atlas layout is the artefact format.** Rows = frames, columns = bones × 10 channels, `torogao-clip-texture/1` bytes. Consumers key off that layout; do not re-pack columns locally.
- **Montage resolution is a named rule, not emergent behaviour.** Highest priority wins; ties break to the lowest segment index (test-proven). If a scene needs different resolution, that is new data or a new model — not an evaluator tweak smuggled into a scene.
- **This is a data foundation, not a crowd runtime.** There is no instanced rendering path, no three-path runtime dispatch, and no LookAt-IK pass in this crate (guide §5). Describing baked atlases and montage data as a running crowd system overstates the surface.
- **Bounds are contract constants**: `CHANNELS_PER_BONE` 10; `ATLAS_FRAMES_MAX` 1,000,000; `SEGMENTS_MAX` 100,000.

## Output Contract

Crowd work you produce must: bake clip textures through torogao-batch-sampler into the torogao-clip-texture/1 layout with twin-bake byte-identity, express agent animation as OneStateGraph data sampled through the sampler, express montage as Montage segment data resolved by the named priority rule, and claim no runtime, rendering or LookAt-IK capability — or it is not done.

## Guardrails

- **Preconditions:** the torogao tree at the compatibility floor above, buildable with the estate Rust toolchain; the full guide in `references/` is read before the crate surface is used.
- **Forbidden:** sampling a private fork of the blend law inside crowd work, or re-packing the torogao-clip-texture/1 atlas layout.
- **Stop conditions:** the work needs a surface the guide marks NOT-YET-COVERED, or a named bound would be exceeded — stop, name the gap, and re-scope; do not improvise around a named refusal.
- **Owner-escalation:** raising a contract bound, changing the montage resolution rule (highest priority wins; ties break to the lowest segment index), or claiming a NOT-YET-COVERED capability is the Owner's act, never a local edit.

## Review Checklist

- [ ] Clip textures baked via bake_clip_texture through the batch sampler; atlas layout rows=frames, columns=bones×10.
- [ ] Twin-bake byte-identity shown for every clip-texture artefact.
- [ ] OneStateGraph clip names non-empty; speeds finite and positive; looping behaviour explicit.
- [ ] Montage segments have valid inclusive agent ranges and positive durations; count within SEGMENTS_MAX.
- [ ] Overlaps resolved by the named rule (highest priority, lowest index on ties) — verified, not assumed.
- [ ] No runtime/instancing/LookAt-IK capability claimed — NOT-YET-COVERED (guide §5).
