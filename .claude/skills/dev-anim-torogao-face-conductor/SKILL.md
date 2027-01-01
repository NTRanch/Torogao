---
name: dev-anim-torogao-face-conductor
description: "Use torogao's dual-track facial conductor (crate torogao-face-conductor) for character faces in the estate NSFW engine: phoneme and emotion tracks with independent set/update/cache semantics, the atomic set_phoneme_and_emotion combined set, clip-form and frame-form authoring, shape-manager channel values, dedicated eye keys and EyeControl plus a blink track, PhonemeMarkers carrying dialogue timing, and deterministic baked facial sequences (torogao-face-bake/1) reproduced by a BakedPlayer. Use when torogao face work needs coupled phoneme+emotion control, blink/eye channels, dialogue-timed phoneme markers, or a baked face artefact. Trigger keywords: torogao-face-conductor, face conductor, miHoYoEmotion, set_phoneme_and_emotion, PhonemeMarker, EyeControl, blink track, bake_sequence, BakedPlayer, torogao-face-bake.Not for phoneme-to-shape mapping data, which lives in torogao-viseme, not here."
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

# Torogao Face Conductor — dual-track phoneme/emotion facial conductor

## Purpose

ZZZ's face is a conductor, not a single track (census S7, miHoYoEmotion): phoneme and emotion tracks in parallel, clip- and frame-based authoring, shape managers, dedicated eye/blink control, phoneme markers tied to dialogue timing, and baked-sequence playback. Torogao had viseme cues (`torogao-viseme`) and nothing above them. `torogao-face-conductor` (landed 2026-12-25, torogao main `f2652621`, commit `9331ceb0`) is that conductor layer, built on torogao-viseme — not a replacement for it. This skill covers the landed surface only. Full guide:
[references/FACE_CONDUCTOR_GUIDE.md](references/FACE_CONDUCTOR_GUIDE.md);
estate map: [references/estate-map.md](references/estate-map.md).

Provenance: authored from the landed crate and its landing
account — hatch
`~/workspace/zzz-capability-gaps-20261225/child-torogao.md`
(B-foundation landing, torogao main `f2652621`) and the gap
census at hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3.
Registry: SK-0719.

## Workflow

1. **Resolve phonemes through torogao-viseme** — Phoneme cues resolve through torogao-viseme's governed `VisemeMap` onto the Fac_ mouth channels. The conductor never invents a phoneme-to-shape mapping; mapping questions belong to the viseme crate.
2. **Drive the two tracks with their own semantics** — `PhonemeTrack` and `EmotionTrack` each support set (clears the track cache) and update (appends, keeps the cache). Use the combined set when both must change together: both sides are validated before either writes, so a bad half cannot leave a half-written face.
3. **Author in clip form or frame form** — Clip form sequences channel keys over time; `FrameForm` addresses frames directly. Shape-manager channel values ride the emotion side; bounds are `CHANNELS_MAX` 1,024, `KEYS_MAX` 100,000, `FRAMES_MAX` 216,000.
4. **Add eyes, blinks and markers as their own channels** — `EyeKey` (eyelid openness) and `EyeControl` (gaze target + openness scale) are dedicated channels; a `Blink` is a triangular openness dip to 0 at its midpoint. `PhonemeMarker`s carry dialogue-timing positions and must be monotonic.
5. **Bake and replay** — `bake_sequence` produces the `torogao-face-bake/1` artefact (canonical bytes + SHA-256, `BAKE_FPS` 60); `BakedPlayer` reproduces the sequence from the artefact alone. Twin bakes must be byte-identical — that is the determinism gate (13 crate tests, half validation / half adversarial).

## Operating Rules

- **The conductor is the layer above torogao-viseme, not a replacement.** Phoneme cues resolve through the governed VisemeMap onto the Fac_ mouth channels; a conductor-side private mapping is a defect.
- **Set and update are different operations.** Set clears the track's cache; update appends and keeps it. Swapping them changes the face retroactively — choose deliberately, per track.
- **Combined changes go through the atomic set.** `set_phoneme_and_emotion` validates both tracks before either writes (test-proven: no half-write). Writing the two tracks sequentially by hand reintroduces the half-state the atomic set exists to prevent.
- **Blink is a track, not a post-process.** The blink's triangular openness dip composes with eye keys and EyeControl openness scale inside the conductor; clamping eyelids downstream double-applies it.
- **A bake is the artefact of record.** Playback claims are made against `torogao-face-bake/1` bytes and their SHA-256 via BakedPlayer — never against a live conductor re-run described as 'the same'.
- **No ZZZ phoneme inventory is bundled.** The inventory, viseme mapping data and shape-channel layout are data-resident and NOT-YET-COVERED (guide §6); do not present the conductor as carrying ZZZ's data.

## Output Contract

Face work you produce must: resolve phonemes through torogao-viseme's governed map, drive phoneme and emotion as two tracks with explicit set/update choices, make combined changes only through the atomic set, carry eyes/blinks/markers as conductor channels, and freeze results as torogao-face-bake/1 artefacts with twin-bake byte-identity — or it is not done.

## Guardrails

- **Preconditions:** the torogao tree at the compatibility floor above, buildable with the estate Rust toolchain; the full guide in `references/` is read before the crate surface is used.
- **Forbidden:** inventing a conductor-side phoneme-to-shape mapping, or writing the two tracks sequentially by hand where the atomic set applies.
- **Stop conditions:** the work needs a surface the guide marks NOT-YET-COVERED, or a named bound would be exceeded — stop, name the gap, and re-scope; do not improvise around a named refusal.
- **Owner-escalation:** raising a contract bound, changing the set/update cache semantics of the two tracks, or claiming a NOT-YET-COVERED capability is the Owner's act, never a local edit.

## Review Checklist

- [ ] Phoneme cues resolve through torogao-viseme's VisemeMap; no private mapping introduced.
- [ ] Each track's writes are explicitly set (cache cleared) or update (cache kept), as intended.
- [ ] Combined phoneme+emotion changes use set_phoneme_and_emotion only.
- [ ] Eye keys, EyeControl and blinks are conductor channels, not downstream post-processing.
- [ ] PhonemeMarkers monotonic and carrying their dialogue-timing positions.
- [ ] Channel/key/frame counts within CHANNELS_MAX / KEYS_MAX / FRAMES_MAX.
- [ ] Bakes are torogao-face-bake/1 with SHA-256; twin-bake byte-identity shown; playback via BakedPlayer from the artefact alone.
- [ ] No ZZZ phoneme inventory or shape layout claimed — NOT-YET-COVERED (guide §6).
