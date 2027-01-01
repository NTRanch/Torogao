# Skill Card: dev-anim-torogao-crowd

## Description: Use torogao's crowd foundation — a clip-texture baker that samples clips into a byte-stable vertical atlas, a OneState-class CPU graph sampler over the batch sampler, and a montage data model whose evaluator resolves priority deterministically — with the three-path runtime named as not yet covered.

This skill is ready for use within the Owner's estate.

## Owner — the Owner

### License/Terms of Use: Apache-2.0

## Use Case: Torogao crowd production at the data layer: baking NPC clip libraries into clip-texture atlases, giving crowd agents a single-state animation graph sampled through the shared batch sampler, and laying out prioritised montage segments over agent ranges — all as deterministic data and artefacts a later runtime can consume.

## Requirements / Dependencies:

- The torogao tree (primo ~/.GH/NTRanch/torogao, main at or past f2652621) and a Rust toolchain
- references/CROWD_GUIDE.md and references/estate-map.md in this skill

**Requires API Key or External Credential:** No

**Credential Type(s):** [None identified]

## Known Risks and Mitigations:

**Risk:** The data foundation is presented as a running crowd system

**Mitigation:** Runtime, instanced rendering and LookAt-IK are NOT-YET-COVERED (guide §5), named Phase 8/runtime programme items; the crate ships data, a baker, a graph sampler and an evaluator only

**Risk:** A scene quietly depends on montage tie-breaking that was never the rule

**Mitigation:** The rule is named and test-proven — highest priority, lowest segment index on ties; scenes verify overlap resolution against it

**Risk:** Crowd sampling forks the batch sampler's blend law

**Mitigation:** The baker and the OneState graph sample through torogao-batch-sampler by construction; a private sampling path is refused at review

## Reference(s):

- Gap census: hatch `~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3
- Landing account: hatch `~/workspace/zzz-capability-gaps-20261225/child-torogao.md` (torogao main `f2652621`)
- Registry: SK-0718 in the fleet skill-trust registry

## Evaluation Summary:

Evals authored in `evals/evals.json` (4 scenarios: 2 application, 2 adversarial). Graded runs are not yet recorded; under D-1068 the skill is unrated until reviewer/independent records exist. No benchmark verdict is claimed.

## Skill Version: sha256:b04d9f7a6168 (content hash of SKILL.md at the authoring gate, 2026-12-25)

## Signature Status: UNSIGNED — no signature is attached. Estate skill signing waits for the estate root ceremony; this card records status only and asserts no signature.
