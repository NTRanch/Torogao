# Skill Card: dev-anim-torogao-pbd-deform

## Description: Use torogao's PBD deformation core — generated ribbon/rectangle meshes, a deterministic fixed-step solver over the six named constraint classes and three primitive colliders, bone handoff, and freeze/bake byte-identity — with the single-point Volume correction named as the landed simplification it is.

This skill is ready for use within the Owner's estate.

## Owner — the Owner

### License/Terms of Use: Apache-2.0

## Use Case: Torogao deformation production beyond spring secondary motion: ribbons, sheets and soft attachments that generate their own meshes, collide against character/scene primitives, solve under a named constraint set, hand solved particles off to bones, and freeze into baked artefacts for deterministic renders.

## Requirements / Dependencies:

- The torogao tree (primo ~/.GH/NTRanch/torogao, main at or past f2652621) and a Rust toolchain
- references/PBD_DEFORM_GUIDE.md and references/estate-map.md in this skill

**Requires API Key or External Credential:** No

**Credential Type(s):** [None identified]

## Known Risks and Mitigations:

**Risk:** Volume preservation is overstated and a production deforms asymmetrically in ways nobody predicted

**Mitigation:** The single-point correction is named in the guide §5 and must be named wherever volume behaviour is described; the production model is a Phase 7 programme item

**Risk:** Constraint reordering is treated as a cosmetic refactor

**Mitigation:** Declaration order is solve order and therefore semantics; reordering is reviewed as a behaviour change and re-baked

**Risk:** A garment scene assumes mesh-mesh collision the crate does not have

**Mitigation:** Collision surface is the three primitives only; garment-class robustness is NOT-YET-COVERED (guide §6)

## Reference(s):

- Gap census: hatch `~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3
- Landing account: hatch `~/workspace/zzz-capability-gaps-20261225/child-torogao.md` (torogao main `f2652621`)
- Registry: SK-0720 in the fleet skill-trust registry

## Evaluation Summary:

Evals authored in `evals/evals.json` (4 scenarios: 2 application, 2 adversarial). Graded runs are not yet recorded; under D-1068 the skill is unrated until reviewer/independent records exist. No benchmark verdict is claimed.

## Skill Version: sha256:95dac27eeb52 (content hash of SKILL.md at the authoring gate, 2026-12-25)

## Signature Status: UNSIGNED — no signature is attached. Estate skill signing waits for the estate root ceremony; this card records status only and asserts no signature.
