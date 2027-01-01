# Skill Card: dev-vulkan-torogao-compute-simulation

## Description: Build or review Vulkan compute and simulation pipelines for torogao, the estate NSFW engine — the landed B1/B3 estimator and bake shape generalised, deterministic fixed-timestep simulation for cloth, soft body, hair and particles, and the per-codec Vulkan Video decode position.

This skill is ready for use within the Owner's estate.

## Owner — the Owner

### License/Terms of Use: Apache-2.0

## Use Case: torogao-render3d production compute: contact-AO-class estimators and bakes, character/scene simulation whose steps must replay identically inside frozen-spec renders, and in-engine video decode adopted per codec in the A1 shape.

## Requirements / Dependencies:

- The estate Vulkan toolchain on primo (Vulkan SDK 1.4.370 packages) and the torogao tree (primo ~/.GH/NTRanch/torogao)
- Sibling skills: dev-cpp-vulkan-apply-tiger-style (code form + landed-work records), dev-vulkan-torogao-scene-tooling (render graph), dev-spirv-tiger-style-apply-tiger-style (frozen artefacts)
- references/COMPUTE_SIMULATION_GUIDE.md and references/estate-map.md in this skill

**Requires API Key or External Credential:** No

**Credential Type(s):** [None identified]

## Known Risks and Mitigations:

**Risk:** An estimator that looks plausible but is wrong ships without a planted control

**Mitigation:** The B1/B3 gate shape is mandatory: planted control exact, CPU-reference twin under the noise floor, feature-off baseline byte-identity, hashes with device + driver

**Risk:** Simulation instability is hidden by silent clamping and corrupts later frames

**Mitigation:** Loud instability by rule — the step fails with index and element; solver envelopes are contract constants

**Risk:** A new codec is 'supported' by partially decoding bitstream subsets the parser does not implement

**Mitigation:** Per-codec adoption in the A1 shape with unsupported subsets refused by name and a bit-exactness gate against ffmpeg

## Reference(s):

- Grill intake of record: hatch `~/workspace/vulkan-skills-intake-20261225/RECORD.md` (findings G2, G6, G7, G8; holds H1, H2)
- Landed records: hatch `~/workspace/vulkan-top3-20261201/` and `~/workspace/vulkan-video-rt-review-20261201/REVIEW.md`

## Evaluation Summary:

Evals authored in `evals/evals.json` (4 scenarios: 2 application, 2 adversarial). Graded runs are not yet recorded; under D-1068 the skill is unrated until reviewer/independent records exist. No benchmark verdict is claimed.

## Skill Version: sha256:7b991b48b164 (content hash of SKILL.md at the authoring gate, 2026-12-25)

## Signature Status: UNSIGNED — no signature is attached. Estate skill signing waits for the estate root ceremony; this card records status only and asserts no signature.
