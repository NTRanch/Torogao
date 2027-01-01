# Estate Map — torogao scene tooling

Tools, MCPs, and paths this skill touches (Owner rule
2026-12-20).

## Engine of record

- **torogao** (NSFW engine): repo `NTRanch/torogao`; primo
  mirror `~/.GH/NTRanch/torogao` (primo); deployed primo
  `/opt/torogao/bin` (0.7.0, 105 tools).
- Scene home: `crates/torogao-render3d` (render graph,
  pipelines, the A1 decoder's graph inputs); Spine atlas
  texturing on torogao main (`ac6ab879`).
- Drive skill: `ai-mcp-mcp-skill-over-mcp-async-drive-torogao`.

## Sibling skills

- `dev-cpp-vulkan-apply-tiger-style` — code form, lifetime,
  swapchain discipline.
- `dev-vulkan-torogao-compute-simulation` — compute passes,
  estimators, bakes that join this graph.
- `dev-glsl-tiger-style-apply-tiger-style` (render3d toon
  model), `dev-spirv-tiger-style-apply-tiger-style` (frozen
  `.spv` artefacts and hashes).
- SFW-side equivalents (separate tree, bloch lane law):
  `dev-vulkan-lumen-scene-tooling`,
  `dev-vulkan-lumen-compute-simulation`.

## Toolchain (primo, verified 2026-12-25)

- Vulkan SDK packages 1.4.370.0-1; `vulkaninfo --summary`
  (loader 1.4.363; NVIDIA 1.4.357; Intel Mesa 1.4.363).
- Captures: RenderDoc and apitrace present on primo.
- Gates: validation + synchronisation validation;
  `spirv-val` on shipped modules.

## Records

- Grill intake: hatch
  `~/workspace/vulkan-skills-intake-20261225/RECORD.md`
  (findings G1, G3, G4, G5; strikes X1–X3).
- B3 lightmap-UV gap of record: hatch
  `~/workspace/vulkan-top3-20261201/B3-RECORD.md`.
- D-1397 frozen-spec discipline: estate doctrines
  (hatch `~/MEMORY.md`, code-as-animation).
