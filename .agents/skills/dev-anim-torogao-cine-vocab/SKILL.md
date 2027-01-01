---
name: dev-anim-torogao-cine-vocab
description: "Use torogao's cinematic vocabulary (crate torogao-cine-vocab) for cinematic work in the estate NSFW engine: the six-kind timeline track catalogue (animation-override, look-at, dialogue, audio, material-record, texture-sheet) with typed ClipPayloads, the camera-sequence model (CameraSequence shots and timed events, CameraCollection, CameraComposite), the StateEvent vocabulary (look-at IK, time slow, input, motion blur, HUD, black curtain), and TimeTrack freeze/slow spans with deterministic time_scale_at evaluation. Use when torogao cinematic work needs sequencer track types, camera sequences as data, state events, or keyable time manipulation. Trigger keywords: torogao-cine-vocab, TrackKind, ClipPayload, CameraSequence, CameraComposite, StateEvent, TimeTrack, time_scale_at, MoleMole Timeline, PipelineCamera.Not for scene-systems or ECS work, and not for recorder capture semantics."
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

# Torogao Cine Vocab — cinematic track, camera-sequence and time-effect vocabulary

## Purpose

Three legible, data-shaped cinematic mechanisms from the ZZZ census (S8 MoleMole Timeline, S9 PipelineCamera, S16 time manipulation) had no torogao vocabulary: the track-type catalogue, camera sequences as the cinematic unit with a state-event vocabulary, and time manipulation as a first-class keyable effect. `torogao-cine-vocab` (landed 2026-12-25, torogao main `f2652621`, commit `7714e078`) builds all three as spec data with deterministic evaluation, complementing `torogao-scene-systems` (whose surface it does not touch). This skill covers the landed vocabulary only. Full guide:
[references/CINE_VOCAB_GUIDE.md](references/CINE_VOCAB_GUIDE.md);
estate map: [references/estate-map.md](references/estate-map.md).

Provenance: authored from the landed crate and its landing
account — hatch
`~/workspace/zzz-capability-gaps-20261225/child-torogao.md`
(B-foundation landing, torogao main `f2652621`) and the gap
census at hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3.
Registry: SK-0717.

## Workflow

1. **Author tracks from the catalogue** — Pick from the six `TrackKind`s (`TrackKind::ALL`) and give each `CineClip` the `ClipPayload` variant that belongs to that kind. A kind/payload mismatch is refused at construction — there is no untyped clip.
2. **Build camera work as sequences** — A `CameraSequence` is shots plus `TimedEvent`s; a `CameraCollection` holds sequences under unique names with lookup by name; a `CameraComposite` resolves offset entries against a collection. The sequence — not a loose camera clip — is the cinematic unit.
3. **Drive engine state with StateEvents** — Sequence events are typed `StateEvent`s: Enable/DisableLookAtIk, TimeSlow / TimeSlowByAnim, Disable/EnableInput, Disable/EnableMotionBlur, Disable/EnableHud, BlackCurtain { opacity }. Factors and opacities are validated (0 < factor ≤ 1; opacity 0..=1).
4. **Key time effects on a TimeTrack** — `TimeTrack` holds `TimeKey` spans of `TimeEffect::Freeze` or `Slow { factor }`. `time_scale_at(t)` is the product of the covering spans' scales (freeze is exactly 0.0); `advance` scales a local clock by it. Overlapping slows multiply — that is the named law (10 crate tests, half validation / half adversarial).

## Operating Rules

- **Payloads are typed per kind, without exception.** Each `ClipPayload` variant belongs to exactly one `TrackKind` (`ClipPayload::kind`); a mismatch refuses at construction. Smuggling data through a neighbouring kind's payload corrupts the catalogue's meaning for every consumer.
- **The camera sequence is the unit.** Shots and timed events live inside a `CameraSequence`; collections name sequences uniquely; composites resolve against collections. Loose camera clips outside a sequence are not the model.
- **State changes are events, not side effects.** IK, time scale, input, motion blur, HUD and the black curtain change only through typed, validated `StateEvent`s at timed positions — never through a cinematic reaching into engine state directly.
- **Time scale is a product, freeze is exactly zero.** `time_scale_at` multiplies the scales of all covering spans; a covering Freeze contributes exactly 0.0. An evaluator that takes the minimum, the latest, or averages is a different (wrong) law.
- **This crate complements torogao-scene-systems; it does not extend it.** The scene-systems surface is untouched. Camera ECS internals and recorder capture/restore semantics are NOT-YET-COVERED (guide §6).
- **Bounds are contract constants**: `TRACKS_MAX` 4,096; `CLIPS_MAX` 100,000; `SEQUENCES_MAX` 4,096.

## Output Contract

Cinematic work you produce must: build tracks only from the six TrackKinds with their own typed payloads, author camera work as CameraSequences resolved through collections and composites, express every engine-state change as a validated StateEvent, and evaluate time effects through TimeTrack's product law with freeze at exactly 0.0 — or it is not done.

## Guardrails

- **Preconditions:** the torogao tree at the compatibility floor above, buildable with the estate Rust toolchain; the full guide in `references/` is read before the crate surface is used.
- **Forbidden:** giving a CineClip a ClipPayload variant that does not belong to its TrackKind, or changing engine state outside a typed StateEvent.
- **Stop conditions:** the work needs a surface the guide marks NOT-YET-COVERED, or a named bound would be exceeded — stop, name the gap, and re-scope; do not improvise around a named refusal.
- **Owner-escalation:** raising a contract bound, changing the time law (product of covering spans; Freeze contributes exactly 0.0), or claiming a NOT-YET-COVERED capability is the Owner's act, never a local edit.

## Review Checklist

- [ ] Every track's kind is one of TrackKind::ALL; every clip's payload variant matches its track kind.
- [ ] Camera work lives in CameraSequences; collection names unique; composites resolve against a collection.
- [ ] State changes appear only as typed StateEvents with validated factors/opacities.
- [ ] TimeTrack evaluation uses the product law; overlapping slows multiply; freeze contributes exactly 0.0.
- [ ] Counts within TRACKS_MAX / CLIPS_MAX / SEQUENCES_MAX.
- [ ] torogao-scene-systems surface untouched; no ECS or recorder semantics claimed — NOT-YET-COVERED (guide §6).
