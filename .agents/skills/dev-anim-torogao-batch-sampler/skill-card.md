# Skill Card: dev-anim-torogao-batch-sampler

## Description: Use torogao's batch curve sampler — clips registered by name, flat index/parent skeletons, generic curve IDs over ten (bone, component) lanes, the named weighted blend law with identity fill, canonical pose bytes with twin-run byte-identity, and the Animage-shaped component contract.

This skill is ready for use within the Owner's estate.

## Owner — the Owner

### License/Terms of Use: Apache-2.0

## Use Case: Torogao animation production that needs the data-oriented path beside the frozen-spec timeline compiler: batch-sampling many clips over flat bone arrays for crowds, background characters, and the Phase 1 blending core, with poses that are pure functions of their inputs.

## Requirements / Dependencies:

- The torogao tree (primo ~/.GH/NTRanch/torogao, main at or past f2652621) and a Rust toolchain
- references/BATCH_SAMPLER_GUIDE.md and references/estate-map.md in this skill

**Requires API Key or External Credential:** No

**Credential Type(s):** [None identified]

## Known Risks and Mitigations:

**Risk:** A caller treats a named refusal as noise and samples with a guessed substitute input

**Mitigation:** Refusals are the API: surface the SamplerError by name and fix the input or re-scope; the crate's adversarial tests exist precisely on these paths

**Risk:** A local blend convention silently replaces the crate's blend law

**Mitigation:** The law is named in the guide §3 and shared with torogao-crowd; any deviation is a cross-crate consistency defect, caught by Pose::to_bytes comparisons

**Risk:** The sampler is described or used as an Animage graph runtime

**Mitigation:** Graph semantics are NOT-YET-COVERED (guide §6), named as a Phase 1/4 programme item in the parity ledger — the crate contains no graph type

## Reference(s):

- Gap census: hatch `~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3
- Landing account: hatch `~/workspace/zzz-capability-gaps-20261225/child-torogao.md` (torogao main `f2652621`)
- Registry: SK-0716 in the fleet skill-trust registry

## Evaluation Summary:

Evals authored in `evals/evals.json` (4 scenarios: 2 application, 2 adversarial). Graded runs are not yet recorded; under D-1068 the skill is unrated until reviewer/independent records exist. No benchmark verdict is claimed.

## Skill Version: sha256:2464b921cc9d (content hash of SKILL.md at the authoring gate, 2026-12-25)

## Signature Status: UNSIGNED — no signature is attached. Estate skill signing waits for the estate root ceremony; this card records status only and asserts no signature.
