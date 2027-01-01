# Estate Map — torogao compute & simulation

Tools, MCPs, and paths this skill touches (Owner rule
2026-12-20).

## Engine of record

- **torogao** (NSFW engine): repo `NTRanch/torogao`; primo
  mirror `~/.GH/NTRanch/torogao` (primo); deployed primo
  `/opt/torogao/bin` (torogao 0.7.0, 105 tools).
- Compute home: `crates/torogao-render3d` — `src/h264.rs`,
  `src/backend/video.rs` (A1 decode), `src/contactao.rs` +
  `shaders/contact_ao.comp` (B1), `src/aobake.rs` +
  `render3d-ao-bake` binary (B3).
- Drive skill: `ai-mcp-mcp-skill-over-mcp-async-drive-torogao`.

## Sibling skills

- `dev-cpp-vulkan-apply-tiger-style` — code form + the
  landed-work records this skill generalises.
- `dev-vulkan-torogao-scene-tooling` — the render graph the
  compute passes and decoded frames join.
- `dev-glsl-tiger-style-apply-tiger-style`,
  `dev-spirv-tiger-style-apply-tiger-style` — shader
  contracts, frozen artefacts.
- SFW-side equivalents (separate tree, bloch lane law):
  `dev-vulkan-lumen-compute-simulation`,
  `dev-vulkan-lumen-scene-tooling`.

## Toolchain (primo, verified 2026-12-25)

- Vulkan SDK packages 1.4.370.0-1; devices per
  `vulkaninfo --summary` (loader 1.4.363; NVIDIA 1.4.357).
- Gates: validation + synchronisation validation;
  `glslangValidator`, `spirv-val`; ffmpeg as the decode
  bit-exactness oracle; Blender (primo `/opt/Blender`) as
  the bake estimator oracle of record (B3 shape).

## Records

- Landed compute: hatch `~/workspace/vulkan-top3-20261201/`
  (A1/B1/B3 records); census + verdicts: hatch
  `~/workspace/vulkan-video-rt-review-20261201/REVIEW.md`.
- Grill intake: hatch
  `~/workspace/vulkan-skills-intake-20261225/RECORD.md`
  (findings G2, G6, G7, G8; holds H1, H2).
