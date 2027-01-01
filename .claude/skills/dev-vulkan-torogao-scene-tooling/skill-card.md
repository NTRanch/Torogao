# Skill Card: dev-vulkan-torogao-scene-tooling

## Description: Build or review Vulkan scene tooling for torogao, the estate NSFW engine — spec-accounted render graphs with derived barriers, the four-rung descriptor ladder, pipeline strategy that survives the frozen-spec hash test, budgeted streaming, and import conditioning that turns the B3 lightmap-UV gap into a gate.

This skill is ready for use within the Owner's estate.

## Owner — the Owner

### License/Terms of Use: Apache-2.0

## Use Case: torogao-render3d scene production under D-1397: frames declared as graphs whose every pixel-moving input is inside the frozen spec's accounting, assets conditioned at import, and frozen renders executed through the same graph as interactive frames.

## Requirements / Dependencies:

- The estate Vulkan toolchain on primo (Vulkan SDK 1.4.370 packages), the torogao tree (primo ~/.GH/NTRanch/torogao), RenderDoc/apitrace for captures
- Sibling skills: dev-cpp-vulkan-apply-tiger-style (code form), dev-vulkan-torogao-compute-simulation (compute passes, bakes, decode), dev-spirv-tiger-style-apply-tiger-style (frozen artefacts)
- references/SCENE_TOOLING_GUIDE.md and references/estate-map.md in this skill

**Requires API Key or External Credential:** No

**Credential Type(s):** [None identified]

## Known Risks and Mitigations:

**Risk:** Tooling state outside the spec accounting changes frames without changing the spec hash

**Mitigation:** Every mechanism is tested against the accounting question — move a pixel, move the hash — and the descriptor rung is recorded in the render manifest

**Risk:** Production bakes discover the missing lightmap UV set mid-run (the B3 gap)

**Mitigation:** Import conditioning requires a non-overlapping TEXCOORD_1 on bake targets and refuses by name; bakes over unconditioned meshes are evaluation-only and labelled

**Risk:** Feedback-stage extensions (descriptor heap, shader objects) become load-bearing before their KHR forms freeze

**Mitigation:** Both are evaluate-only — named-seat spikes behind device contracts; production waits for the KHR and a generation decision

## Reference(s):

- Grill intake of record: hatch `~/workspace/vulkan-skills-intake-20261225/RECORD.md` (findings G1, G3, G4, G5; strikes X1–X3)
- B3 record: hatch `~/workspace/vulkan-top3-20261201/B3-RECORD.md`; Khronos 1.4 release (2024-12-02) and descriptor heap announcements (2026-01-23)

## Evaluation Summary:

Evals authored in `evals/evals.json` (4 scenarios: 2 application, 2 adversarial). Graded runs are not yet recorded; under D-1068 the skill is unrated until reviewer/independent records exist. No benchmark verdict is claimed.

## Skill Version: sha256:0127028f6298 (content hash of SKILL.md at the authoring gate, 2026-12-25)

## Signature Status: UNSIGNED — no signature is attached. Estate skill signing waits for the estate root ceremony; this card records status only and asserts no signature.
