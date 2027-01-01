# Skill Card: dev-anim-torogao-cine-vocab

## Description: Use torogao's cinematic vocabulary — six track kinds with payloads typed per kind, camera sequences/collections/composites as spec data, a typed state-event vocabulary, and time-effect tracks whose scale is a deterministic product of covering spans — complementing torogao-scene-systems.

This skill is ready for use within the Owner's estate.

## Owner — the Owner

### License/Terms of Use: Apache-2.0

## Use Case: Torogao cinematic production at the vocabulary layer: timelines whose tracks are first-class typed citizens, camera work authored as sequence data that can drive engine state through typed events, and time freeze/slow-down as keyable timeline data evaluated deterministically inside frozen-spec renders.

## Requirements / Dependencies:

- The torogao tree (primo ~/.GH/NTRanch/torogao, main at or past f2652621) and a Rust toolchain
- references/CINE_VOCAB_GUIDE.md and references/estate-map.md in this skill

**Requires API Key or External Credential:** No

**Credential Type(s):** [None identified]

## Known Risks and Mitigations:

**Risk:** Data is smuggled through a neighbouring kind's payload, corrupting the catalogue

**Mitigation:** Kind/payload match is enforced at CineClip construction; a mismatch is a named refusal, never coerced

**Risk:** Time scale is evaluated by a plausible-but-wrong law (min, latest, average)

**Mitigation:** The law is the product of covering scales with freeze at exactly 0.0, test-proven on overlapping slows; evaluators are reviewed against guide §5

**Risk:** The vocabulary is described as a camera ECS or recorder implementation

**Mitigation:** Both are NOT-YET-COVERED (guide §6); the crate is spec data with deterministic evaluation

## Reference(s):

- Gap census: hatch `~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3
- Landing account: hatch `~/workspace/zzz-capability-gaps-20261225/child-torogao.md` (torogao main `f2652621`)
- Registry: SK-0717 in the fleet skill-trust registry

## Evaluation Summary:

Evals authored in `evals/evals.json` (4 scenarios: 2 application, 2 adversarial). Graded runs are not yet recorded; under D-1068 the skill is unrated until reviewer/independent records exist. No benchmark verdict is claimed.

## Skill Version: sha256:87dff510602d (content hash of SKILL.md at the authoring gate, 2026-12-25)

## Signature Status: UNSIGNED — no signature is attached. Estate skill signing waits for the estate root ceremony; this card records status only and asserts no signature.
