---
name: dev-vulkan-torogao-scene-tooling
description: "Build or review Vulkan scene tooling for torogao, the estate NSFW engine: render-graph construction for torogao-render3d, descriptor strategy, pipeline acquisition under the frozen-spec law, GPU-driven submission, streaming, and renderer-side asset conditioning. Use when torogao work needs a render graph or pass structure, a binding-model decision (descriptor sets, push descriptors, descriptor buffers, descriptor heap), indirect draws or GPU culling, mesh shaders, scene or texture streaming, lightmap UV conditioning for AO bakes, decoded-video frames entering the render graph, offline frozen-spec frame rendering, or renderer profiling. Covers the descriptor ladder on Vulkan 1.4-era facts and graph-derived barriers. Trigger keywords: torogao render graph, render3d scene, descriptor heap, push descriptors, indirect draw, mesh shader, host image copy, lightmap UV, frozen spec render, RenderDoc.Not for compute-kernel placement, which the torogao compute skill governs."
license: Apache-2.0
compatibility: >
  Requires the estate Vulkan toolchain on primo (Vulkan SDK 1.4.370
  packages: vulkan-headers, validation layers, glslang, SPIRV-Tools),
  the torogao tree (primo ~/.GH/NTRanch/torogao), and RenderDoc/
  apitrace for capture work; usable by any coding agent that can
  read the guide and invoke the toolchain. Host code is Rust/ash
  under Tiger Style Rust.
metadata:
  content_label: nsfw
  engine: torogao
  family: vulkan-capability
allowed-tools: Read Edit Bash
---

# Vulkan Scene Tooling — torogao

## Purpose

Torogao's renders are verdicts: frozen scene specs (D-1397)
compile to frames that are hashed and compared. The tooling
layer — how a frame is structured as a graph, how resources
bind, how pipelines are acquired, how assets are conditioned —
is therefore held to a stricter standard than a game engine's:
anything that can move a pixel must be inside the spec's
accounting. This skill is that layer for torogao-render3d.
The Tiger Style Vulkan skill (`dev-cpp-vulkan-apply-tiger-style`)
governs code form; this skill governs scene architecture and
its proof. Full guide:
[references/SCENE_TOOLING_GUIDE.md](references/SCENE_TOOLING_GUIDE.md);
estate map: [references/estate-map.md](references/estate-map.md).

Facts of record (grill intake, hatch
`~/workspace/vulkan-skills-intake-20261225/RECORD.md` §1):
Vulkan 1.4 is the current core (spec build 1.4.372,
2026-12-22); push descriptors and dynamic rendering local
read are 1.4 core; descriptor heap (`VK_EXT_descriptor_heap`,
2026-01-23) is the Working Group's stated replacement
direction for descriptor sets, EXT-stage, ahead of its KHR;
a pipeline-object replacement on `VK_EXT_shader_object` is
in active development. The estate floor contract remains
1.2/1.3; 1.4-era mechanisms enter per device contract.

## Workflow

1. **Declare the frame as a graph first** — passes, named
   reads/writes, transient vs imported resources, queues —
   including compute passes and decoded-video inputs as
   first-class graph citizens (guide §2).
2. **Choose the binding model from the ladder** (guide §3);
   one rung per renderer generation, recorded in the device
   contract.
3. **Choose the pipeline strategy** (guide §4) with its
   D-1397 story: every pipeline input that can move a pixel
   is either in the frozen spec's hash accounting or the
   strategy is inadmissible.
4. **Condition assets at import** (guide §6): geometry,
   textures, UV sets verified against render3d's stated
   requirements; failures refuse by name at import.
5. **Stream inside a named budget** (guide §5); a forced
   synchronous upload is a typed error naming the asset.
6. **Profile with evidence**: timestamp brackets on named
   passes; RenderDoc/apitrace captures on the device the
   claim is about.

## Operating Rules

- **The graph derives the barriers** — emitted with the
  style skill's dependency-naming discipline. A
  hand-inserted barrier the graph did not derive means the
  graph's declarations are wrong; fix the declaration.
- **The frozen spec is the frame's constitution.** The
  graph, the descriptor rung, the pipeline set, and the
  sample patterns are spec-accounted artefacts. A tooling
  change that alters output without altering the spec hash
  is a defect by definition (D-1397).
- **Dynamic rendering is the default frame shape** on
  contracts naming 1.3+; render-pass/framebuffer structure
  is the floor-era shape, named as such where kept (intake
  S2/X2 — the style skill's core wording is struck on this
  point; the cure is a follow-on, this skill states the
  current idiom).
- **Descriptor ladder**: (1) sets + pools; (2) push
  descriptors (1.4 core); (3) descriptor buffers
  (`VK_EXT_descriptor_buffer`) by generation decision;
  (4) descriptor heap — **evaluate-only**, named-seat spike
  behind a device contract, never a production baseline
  until the KHR lands and a generation decision adopts it.
  No straddling rungs inside a generation.
- **Pipeline strategy**: classic pipelines + serialised
  cache is the default — it is the only strategy whose
  state is fully enumerable into a spec hash today.
  Pipeline binaries (`VK_KHR_pipeline_binary`) admissible
  per contract with a named invalidation story. Shader
  objects (`VK_EXT_shader_object`) evaluate-only: the
  replacement built on them is still in development, and
  call-site state is the opposite of spec accounting.
- **GPU-driven submission is earned by measured counts**;
  mesh shaders (`VK_EXT_mesh_shader`) capability-gated
  with refusal by name. GPU culling that feeds a frozen
  frame follows the compute skill's determinism patterns.
- **Decoded frames enter as imported resources.** The A1
  decoder's GPU-resident images are graph inputs with
  declared state; the graph never reaches around the
  decoder's ownership, and no host copy-back exists in the
  consumer path (A1 record).
- **A bakeable UV set is an import requirement.** The B3
  record's named gap — estate GLBs carry an overlapping
  paint-space TEXCOORD_0 and no TEXCOORD_1 lightmap set —
  is enforced here: a mesh a production bake will touch
  must carry a non-overlapping lightmap UV set, verified
  at import, refused by name when absent.
- **Offline frames render through the same graph** as
  interactive work — offscreen, fixed extent/format/device,
  manifest with device + driver. A divergent offline path
  is a defect: it hides divergence from the very gate the
  renders exist to feed.
- **Profiling claims cite captures**, with device + driver
  attached, or they are not made.

## Output Contract

Scene tooling you produce for torogao must: declare every
frame as a reviewable, spec-accounted graph with
graph-derived barriers; record one descriptor rung and one
pipeline strategy per generation; condition assets at import
with by-name refusals (lightmap UVs included); stream
inside a named budget; and route frozen-spec renders
through the same graph — or it is not done.

## Guardrails

- **Preconditions:** the torogao tree at the compatibility floor above, buildable with the estate Rust toolchain; the full guide in `references/` is read before the crate surface is used.
- **Forbidden:** inserting a barrier the graph did not derive, or letting a tooling change move a pixel without moving the spec hash.
- **Stop conditions:** the work needs a surface the guide marks NOT-YET-COVERED, or a named bound would be exceeded — stop, name the gap, and re-scope; do not improvise around a named refusal.
- **Owner-escalation:** raising a contract bound, changing the one-rung-per-generation descriptor rule and the recorded pipeline strategy, or claiming a NOT-YET-COVERED capability is the Owner's act, never a local edit.

## Review Checklist

- [ ] Frame declared as a graph before recording; compute and video inputs are graph citizens.
- [ ] Every barrier graph-derived and dependency-named; no hand-inserted extras.
- [ ] Spec accounting complete: graph, rung, pipelines, patterns all inside the hash story.
- [ ] Frame shape matches contract (dynamic rendering on 1.3+; floor-era shape named where kept).
- [ ] Descriptor rung recorded; heap, if present, is a named-seat spike only.
- [ ] Pipeline strategy recorded; shader objects in no production path; cache/binaries invalidation story named.
- [ ] Indirect/mesh use names the measured count or capability gate earning it.
- [ ] Streaming budget named; forced sync upload is a typed error naming the asset.
- [ ] Import conditioning verified; lightmap UV presence checked for every bake target.
- [ ] Frozen renders consume the same graph; manifest records device + driver.
- [ ] Performance claims backed by timestamps or captures on named hardware.
