# Skill Card: dev-anim-torogao-face-conductor

## Description: Use torogao's dual-track facial conductor — phoneme and emotion tracks with their own set/update/cache semantics over torogao-viseme, an atomic combined set, clip- and frame-form authoring, eye/blink channels, dialogue-timed phoneme markers, and baked sequences that replay from the artefact alone.

This skill is ready for use within the Owner's estate.

## Owner — the Owner

### License/Terms of Use: Apache-2.0

## Use Case: Torogao character-face production where mouth and mood must be driven as two coupled tracks — dialogue scenes with phoneme timing, emotional beats layered over speech, blinks and gaze as first-class channels — and where the result must freeze into a deterministic baked artefact for a frozen-spec render.

## Requirements / Dependencies:

- The torogao tree (primo ~/.GH/NTRanch/torogao, main at or past f2652621) and a Rust toolchain
- references/FACE_CONDUCTOR_GUIDE.md and references/estate-map.md in this skill

**Requires API Key or External Credential:** No

**Credential Type(s):** [None identified]

## Known Risks and Mitigations:

**Risk:** Sequential per-track writes leave a half-written face when the second write fails

**Mitigation:** The atomic set_phoneme_and_emotion validates both sides before either writes; sequential writes are refused at review

**Risk:** A live conductor re-run is presented as the baked sequence

**Mitigation:** Playback claims attach to the torogao-face-bake/1 artefact bytes + SHA-256 reproduced by BakedPlayer; twin-bake byte-identity is the gate

**Risk:** ZZZ's phoneme inventory is assumed to ship with the conductor

**Mitigation:** The inventory/mapping/layout are NOT-YET-COVERED (guide §6), a Phase 4 programme item; the conductor carries torogao's own governed map only

## Reference(s):

- Gap census: hatch `~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3
- Landing account: hatch `~/workspace/zzz-capability-gaps-20261225/child-torogao.md` (torogao main `f2652621`)
- Registry: SK-0719 in the fleet skill-trust registry

## Evaluation Summary:

Evals authored in `evals/evals.json` (4 scenarios: 2 application, 2 adversarial). Graded runs are not yet recorded; under D-1068 the skill is unrated until reviewer/independent records exist. No benchmark verdict is claimed.

## Skill Version: sha256:bd7a5bf9b347 (content hash of SKILL.md at the authoring gate, 2026-12-25)

## Signature Status: UNSIGNED — no signature is attached. Estate skill signing waits for the estate root ceremony; this card records status only and asserts no signature.
