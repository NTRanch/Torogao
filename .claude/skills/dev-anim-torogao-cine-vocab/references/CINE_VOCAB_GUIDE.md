# torogao-cine-vocab Guide

The deep reference behind `dev-anim-torogao-cine-vocab`. Primary sources: the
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
2. The track catalogue
3. The camera-sequence model
4. The StateEvent vocabulary
5. Time-effect tracks
6. NOT-YET-COVERED (programme-deferred, not usable capability)

## 1. What landed, and what it is for

Census item B5 (RECORD §3) joins three mechanisms: (i) the MoleMole Timeline track catalogue (S8) as first-class sequencer citizens; (ii) PipelineCamera CameraSequence (S9) — sequence collections/composites as the cinematic unit, with a state-event vocabulary that lets camera sequences drive IK, time scale, input and HUD; (iii) time manipulation as a first-class, keyable effect (S16 — time freeze, zone/camera-keyed slow-down). The engines had timeline/dialogue machinery but none of these three vocabularies. The crate landed as torogao main commit `7714e078` with 10 tests, half validation / half adversarial, as a new crate complementing `torogao-scene-systems`.

## 2. The track catalogue

| TrackKind | Name | ClipPayload variant |
|---|---|---|
| `AnimationOverride` | animation-override | `AnimOverride { clip, weight }` |
| `LookAt` | look-at | `LookAt { target, weight }` |
| `Dialogue` | dialogue | `Dialogue { speaker, line_id }` |
| `Audio` | audio | `Audio { clip_id, volume }` |
| `MaterialRecord` | material-record | `MaterialRecord { material, params }` |
| `TextureSheet` | texture-sheet | `TextureSheet { sheet, fps, frame }` |

`TrackKind::ALL` enumerates the six; `ClipPayload::kind()` names the one kind each variant belongs to, and `CineClip` construction refuses a kind/payload mismatch. A `Track` groups clips under one kind. Bounds: `TRACKS_MAX` 4,096; `CLIPS_MAX` 100,000.

## 3. The camera-sequence model

A `CameraSequence` is a list of `Shot { start, duration, .. }` plus `TimedEvent`s. A `CameraCollection` holds sequences under unique names (`SEQUENCES_MAX` 4,096) with lookup by name; duplicate names refuse. A `CameraComposite` holds offset `CompositeEntry`s resolved against a collection — a composite is a programme of sequences, not a copy of them.

## 4. The StateEvent vocabulary

| Event | Effect |
|---|---|
| `EnableLookAtIk` / `DisableLookAtIk` | Look-at IK on/off |
| `TimeSlow { factor }` | Absolute slow-down, 0 < factor ≤ 1 |
| `TimeSlowByAnim { clip, factor }` | Slow-down keyed to a clip's playback |
| `DisableInput` / `EnableInput` | Input off/on |
| `DisableMotionBlur` / `EnableMotionBlur` | Motion blur off/on |
| `DisableHud` / `EnableHud` | HUD off/on |
| `BlackCurtain { opacity }` | Black curtain at opacity 0..=1 |

Validation is at construction: an out-of-range factor is `BadTimeScale`, an out-of-range opacity is `NonFiniteValue`, an empty clip name is `EmptyName`.

## 5. Time-effect tracks

A `TimeTrack` is a list of `TimeKey { start, duration, effect }` spans, where `TimeEffect` is `Freeze` (scale exactly 0.0) or `Slow { factor }`. `time_scale_at(t)` returns the **product** of the scales of all spans covering t — overlapping slows multiply, and any covering freeze makes the product exactly 0.0 (test-proven, including the overlapping-slow case). `advance` integrates a local clock under that scale. Evaluation is a pure function of the track and t; the crate emits no artefact, so exact-value tests are its determinism gate.

## 6. NOT-YET-COVERED (programme-deferred, not usable capability)

- **Data-oriented camera ECS internals** — field-resident in the census evidence; a named programme item. The crate models sequences as spec data; it is not a camera ECS.
- **Recorder capture/restore semantics** — the material-record track kind exists as typed data; the recorder's capture/restore behaviour is field-resident and not built.
