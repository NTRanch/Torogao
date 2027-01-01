# torogao-batch-sampler Guide

The deep reference behind `dev-anim-torogao-batch-sampler`. Primary sources: the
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
2. Core types
3. Sampling and the blend law
4. Refusals and bounds
5. The AnimageComponent contract
6. NOT-YET-COVERED (programme-deferred, not usable capability)

## 1. What landed, and what it is for

The crate is the foundation of census item B1 (RECORD §3): ZZZ runs a second, data-oriented animation path beside Mecanim — clips registered, bones as flat index/parent arrays, curves addressed by generic curve IDs, sampling batch and thread-safe, and the Animage component contract of typed control parameters in, last-frame bone state in, posed bones out. Torogao had none of this: its animation was the frozen-spec timeline compiler, and the Phase 1 blending core presupposes exactly this sampler. The crate landed as torogao main commit `1ad9e4f4` (warning cure `f2652621`) with 12 tests, half validation / half adversarial.

## 2. Core types

| Type | Role |
|---|---|
| `Skeleton` | Flat index/parent bone arrays; parent-must-precede-child validated at construction |
| `CurveId(pub u32)` | Generic curve identifier — addressing is by ID, not property path |
| `Component` | The ten scalar lanes of a bone's local transform (Pos/Quat/Scale XYZW), each with an identity value and a lane index |
| `Key`, `Curve`, `Clip` | Keyframed curves grouped into named clips |
| `ClipRegistry` | Name-keyed clip store; duplicate and unknown names are named errors |
| `BonePose`, `Pose` | The sampled output; `Pose::to_bytes` is the canonical byte encoding |
| `ClipWeight` | One (clip, weight, time) batch request |
| `ControlParam`, `AnimageComponent` | The Animage-shaped component contract (§5) |
| `SamplerError` | The named refusal set every caller must surface |

## 3. Sampling and the blend law

`sample_clip(registry, skeleton, name, time)` samples one clip. `sample_batch` takes up to `BATCH_CLIPS_MAX` (256) `ClipWeight`s and produces one posed bone array under the crate's blend law:

- each lane accumulates the weighted mean of the contributing clips' lane values;
- where the total weight is below 1.0, the shortfall is filled from the lane's identity value;
- quaternion lanes are sign-aligned before summation and the sum is normalised.

Sampling is a pure function of its inputs: same registry, skeleton, requests and times give the same pose, byte for byte under `Pose::to_bytes`. The crate's twin-run byte-identity test is the gate shape for any artefact built on a pose.

## 4. Refusals and bounds

Named refusals (all test-covered): unknown clip, duplicate clip registration, negative or NaN weight, unsorted curve keys, out-of-range bone index, param type mismatch, and each bound exceeded — `BONES_MAX` 4,096; `CLIPS_MAX` 4,096; `CURVES_PER_CLIP_MAX` 65,536; `KEYS_PER_CURVE_MAX` 100,000; `BATCH_CLIPS_MAX` 256. A refusal is a contract answer, not a failure to work around: fix the input or re-scope the work.

## 5. The AnimageComponent contract

`AnimageComponent` holds a `BTreeMap<String, ControlParam>`; `ControlParam` is Float/Int/Vec2/Vec3/Vec4/PosQuat/PosQuatWithScale. `evaluate(registry, skeleton, last_frame)` reads the `time` Float param as the sample time and one `weight.<clip>` Float param per contributing clip, batch-samples, and blends the result over the last-frame pose by the weight shortfall — the fill base here is the last frame, where `sample_batch` fills from identity. A param present with the wrong variant is `SamplerError::ParamTypeMismatch`.

## 6. NOT-YET-COVERED (programme-deferred, not usable capability)

- **Animage graph semantics** — the graph layer above this sampler (states, transitions, graph evaluation) is field-resident in the census evidence and is a named programme item in the Phase 1/4 parity ledgers. This crate has no graph type; do not author work that assumes one.
- **Measured ZZZ motion as input** — feeding census-measured ZZZ clip values into this sampler waits on the fathom key-value curve decode (census item A1b, an RE programme item). The sampler samples clips you construct; it does not import ZZZ motion data.
