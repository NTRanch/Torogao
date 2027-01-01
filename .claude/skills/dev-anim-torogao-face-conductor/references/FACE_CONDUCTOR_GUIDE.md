# torogao-face-conductor Guide

The deep reference behind `dev-anim-torogao-face-conductor`. Primary sources: the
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
3. Track semantics
4. Eyes, blinks, markers
5. Baked sequences
6. NOT-YET-COVERED (programme-deferred, not usable capability)

## 1. What landed, and what it is for

Census item B2 (RECORD §3): ZZZ's face is a conductor — phoneme ∥ emotion tracks (SetPhoneme / SetEmotion / SetPhonemeAndEmotion + caches), clip- and frame-based authoring forms, shape managers, dedicated eye/blink control (EyeKey/EyeCtrl/blink track), phoneme markers tied to dialogue timing, and baked-sequence playback (the *BakeData family). The engines had viseme crates but no dual-track conductor, no emotion track, no baked facial sequences. The crate landed as torogao main commit `9331ceb0` with 13 tests, half validation / half adversarial.

## 2. Core types

| Type | Role |
|---|---|
| `Conductor` | The two-track conductor; owns both tracks and the combined set |
| `PhonemeTrack` | Cues + markers, with its own cache |
| `EmotionTrack` | Shape-manager channel values, with its own cache |
| `PhonemeCue` | A phoneme cue, resolved through torogao-viseme's `VisemeMap` |
| `PhonemeMarker` | A dialogue-timing position on the phoneme track (monotonic) |
| `ChannelKey` | One keyed channel value (clip-form authoring) |
| `FrameForm` | Frame-addressed authoring form |
| `EyeKey`, `EyeControl` | Eyelid openness keys; gaze target + openness scale |
| `Blink` | Blink-track entry; triangular openness dip |
| `BakedFaceSequence`, `BakedPlayer` | The `torogao-face-bake/1` artefact and its artefact-only player |
| `ConductorError` | The named refusal set |

## 3. Track semantics

Each track has independent set/update/cache semantics: **set clears the track cache; update appends and keeps it**. The combined `set_phoneme_and_emotion` is atomic by construction — both sides are validated before either writes, and the crate's tests prove a failing half leaves neither track written. Bounds: `CHANNELS_MAX` 1,024; `KEYS_MAX` 100,000; `FRAMES_MAX` 60×60×60 = 216,000; bakes run at `BAKE_FPS` 60.

## 4. Eyes, blinks, markers

`EyeKey` carries eyelid openness (1.0 open, 0.0 closed); `EyeControl` carries the gaze target (`look: [f64; 2]`) and an `openness_scale`. A `Blink { start, duration }` contributes an openness multiplier: 1.0 outside the blink, dipping triangularly to 0 at the midpoint (`Blink::openness_at`). `PhonemeMarker`s carry dialogue-timing positions on the phoneme track; monotonicity is enforced — a marker earlier than its predecessor is a named refusal.

## 5. Baked sequences

`bake_sequence(conductor, duration)` evaluates the conductor into a `BakedFaceSequence`: canonical `torogao-face-bake/1` bytes plus their SHA-256. `BakedPlayer` reproduces the sequence from the artefact alone, with no live conductor state. Twin bakes are byte-identical (test-proven); a playback discrepancy is therefore an artefact or player defect, never 'the conductor drifted'.

## 6. NOT-YET-COVERED (programme-deferred, not usable capability)

- **ZZZ's phoneme inventory, viseme mapping and shape-channel layout** — data-resident in the census evidence, a named programme item in the Phase 4 parity ledger. The conductor resolves cues through torogao's own governed `VisemeMap` in torogao-viseme; it does not carry ZZZ's inventory or layout, and no skill or note may describe it as doing so.
