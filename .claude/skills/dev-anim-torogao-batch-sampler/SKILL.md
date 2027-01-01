---
name: dev-anim-torogao-batch-sampler
description: "Use torogao's batch curve sampler (crate torogao-batch-sampler) for data-oriented animation in the estate NSFW engine: registering clips by name in a ClipRegistry, flat index/parent Skeleton arrays, curves addressed by generic CurveId over (bone, component) lanes, weighted multi-clip sample_batch sampling, Pose::to_bytes canonical pose bytes, and the Animage-shaped AnimageComponent contract (typed ControlParam in, last-frame pose in, posed bones out). Use when torogao animation work needs batch sampling, clip blending inputs for the Phase 1 blending core, curve-ID addressing, or a deterministic pose artefact. Trigger keywords: torogao-batch-sampler, batch sampler, ClipRegistry, CurveId, sample_batch, AnimageComponent, ControlParam, Pose::to_bytes, NapAnimator, Animage.Not for graph or state-machine animation runtime work, which this crate does not provide."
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

# Torogao Batch Sampler — data-oriented batch curve sampling

## Purpose

Torogao's frozen-spec timeline compiler is its authoring path; it is not a batch sampler. `torogao-batch-sampler` (landed 2026-12-25, torogao main `f2652621`, commit `1ad9e4f4` + warning cure) is the data-oriented path the ZZZ census (S2 NapAnimator + S3 Animage) showed the engine missing: clips registered by name, bones as flat arrays, curves addressed by generic IDs, and weighted multi-clip sampling that is blend-ready. This skill is the operating guide for that landed surface only. Full guide:
[references/BATCH_SAMPLER_GUIDE.md](references/BATCH_SAMPLER_GUIDE.md);
estate map: [references/estate-map.md](references/estate-map.md).

Provenance: authored from the landed crate and its landing
account — hatch
`~/workspace/zzz-capability-gaps-20261225/child-torogao.md`
(B-foundation landing, torogao main `f2652621`) and the gap
census at hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3.
Registry: SK-0716.

## Workflow

1. **Build the skeleton first** — Construct `Skeleton` as flat index/parent arrays; a parent must precede its child — the constructor refuses any other order by name. Bone count is bounded by `BONES_MAX` (4,096).
2. **Register clips by name** — Add each `Clip` (curves of `Key`s addressed by `CurveId`, each targeting one `Component` lane of one bone) to a `ClipRegistry`; duplicate or unknown clip names are named refusals, never silent overwrites. Bounds: `CLIPS_MAX` 4,096, `CURVES_PER_CLIP_MAX` 65,536, `KEYS_PER_CURVE_MAX` 100,000, keys sorted.
3. **Sample** — Use `sample_clip` for one clip or `sample_batch` for a weighted set of `ClipWeight`s (at most `BATCH_CLIPS_MAX` 256). The blend law is the crate's: weighted lane mean, identity fill below total weight 1.0, sign-aligned normalised quaternion sum. Weights that are negative or NaN are refused.
4. **Drive it Animage-style where the contract fits** — `AnimageComponent` takes typed `ControlParam`s (Float/Int/Vec2/Vec3/Vec4/PosQuat/PosQuatWithScale) plus the last-frame pose and returns posed bones; the batch shortfall is re-filled from the last frame, not from identity. The `time` Float param is the sample time; one `weight.<clip>` Float param per contributing clip carries its weight; a param of the wrong type is a `ParamTypeMismatch` refusal.
5. **Prove determinism** — Sampling is a pure function. Where a pose leaves the crate, compare `Pose::to_bytes` canonical bytes across twin runs — byte-identity is the gate, as in the crate's own tests (12 tests, half validation / half adversarial).

## Operating Rules

- **Curves are addressed by `CurveId`, never by property-path strings.** The generic curve ID over a (bone, `Component`) lane is the addressing scheme of record; the ten lanes are PosX/PosY/PosZ, QuatX/QuatY/QuatZ/QuatW, ScaleX/ScaleY/ScaleZ, each with its identity-pose value.
- **The blend law is named and fixed.** Weighted lane mean; identity fill below total weight 1.0; quaternions sign-aligned before the normalised sum. Do not substitute a local blending convention — downstream crates (torogao-crowd) sample through this law.
- **Refusals are the API.** Unknown/duplicate clips, negative or NaN weights, unsorted keys, out-of-range bones, and param type mismatches all return named `SamplerError`s. Catching one and sampling anyway with a guessed input is a defect.
- **Bounds are contract constants**, not tuning knobs: `BONES_MAX`, `CLIPS_MAX`, `CURVES_PER_CLIP_MAX`, `KEYS_PER_CURVE_MAX`, `BATCH_CLIPS_MAX`. Work that exceeds them is re-scoped, not accommodated by raising a constant in passing.
- **No graph layer exists yet.** There is no Animage graph semantics in this crate — no state graph, no transitions. See NOT-YET-COVERED in the guide; do not describe the sampler as a graph runtime.

## Output Contract

Sampler work you produce must: register clips by name in a ClipRegistry over a validated flat Skeleton, address curves by CurveId over the ten Component lanes, sample through sample_clip/sample_batch under the named blend law, surface every SamplerError by name, and — wherever a pose becomes an artefact — carry Pose::to_bytes twin-run byte-identity evidence, or it is not done.

## Guardrails

- **Preconditions:** the torogao tree at the compatibility floor above, buildable with the estate Rust toolchain; the full guide in `references/` is read before the crate surface is used.
- **Forbidden:** registering or sampling against an unvalidated Skeleton, or addressing curves by property-path strings.
- **Stop conditions:** the work needs a surface the guide marks NOT-YET-COVERED, or a named bound would be exceeded — stop, name the gap, and re-scope; do not improvise around a named refusal.
- **Owner-escalation:** raising a contract bound, changing the blend law (weighted lane mean, identity fill below total weight 1.0, sign-aligned normalised quaternion sum), or claiming a NOT-YET-COVERED capability is the Owner's act, never a local edit.

## Review Checklist

- [ ] Skeleton parents precede children; bone count within BONES_MAX.
- [ ] Clips registered by name; no duplicate/unknown names at sample time.
- [ ] Curve keys sorted; curve and key counts within the named bounds.
- [ ] Batch weights finite and non-negative; batch size within BATCH_CLIPS_MAX.
- [ ] Blend results use the crate's law (identity fill, sign-aligned quaternion sum) — no local substitute.
- [ ] AnimageComponent params typed as declared; `time` and `weight.<clip>` Float params present as the contract requires.
- [ ] Pose artefacts proven by Pose::to_bytes twin-run byte-identity.
- [ ] No graph semantics claimed — Animage graph layer is NOT-YET-COVERED (guide §6).
