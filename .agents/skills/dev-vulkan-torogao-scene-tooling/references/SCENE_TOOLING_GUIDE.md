# torogao Scene Tooling Guide

The deep reference behind `dev-vulkan-torogao-scene-tooling`.
Torogao's twist on the shared scene-tooling discipline is
D-1397: renders are frozen-spec verdicts, so the tooling
layer is part of the spec's accounting. API facts cite the
Vulkan 1.4 specification (docs.vulkan.org, build 1.4.372,
2026-12-22), the Khronos 1.4 release (2024-12-02), the
Roadmap 2026 / descriptor heap announcements (Khronos
blogs, 2026-01), and the SIGGRAPH 2026 Vulkan BOF deck;
the grill intake is hatch
`~/workspace/vulkan-skills-intake-20261225/RECORD.md`.

## Contents

1. Scene tooling under a frozen-spec law
2. The render graph: declaration, transients, derived barriers, video inputs
3. The descriptor ladder
4. Pipeline acquisition under spec accounting
5. Streaming and residency
6. Asset conditioning: the B3 UV rule and friends
7. GPU-driven submission and mesh shaders
8. Frozen renders through the same graph
9. Profiling discipline
10. Failure catalogue

## 1. Scene tooling under a frozen-spec law

A game engine's scene layer optimises for iteration speed.
Torogao's optimises for *accountability*: given a frozen
spec and a named device, the frame is determined, and the
gate compares it against its twin. Every tooling decision
in this guide is therefore tested against one question —
**can this move a pixel without moving the spec hash?** If
yes, it is either brought inside the accounting or refused.

## 2. The render graph

**Declaration.** Passes with named reads/writes, attachments
with load/store intent, queue assignment, and pass kind
(graphics / compute / transfer / video-consume). Compute
passes arrive from the compute skill's contracts; decoded
video frames arrive as imported resources with the decoder's
declared image state (A1: GPU-resident, dedicated decode
queue, no host copy-back).

**Transients** are graph-owned and alias only on
graph-proven non-overlap. A transient that must persist
(simulation history, accumulation buffers) is imported and
named — persistence is a declaration, not an accident of
allocation.

**Derived barriers** are computed from declarations and
emitted with dependency names, exactly as the lumen guide
states; synchronisation validation is the adversarial check.
Dynamic rendering local read (1.4 core) is declared as a
pass property where a pass reads its own framebuffer
neighbourhood (cel banding, local toning), never improvised
as a subpass dependency.

**Frame shape.** Dynamic rendering on 1.3+ contracts;
render passes/framebuffers only under a floor contract that
names them. (The style skill's SKILL.md still teaches the
old shape first — struck at intake X2; this guide's shape
is the current one.)

## 3. The descriptor ladder

Identical ladder to the estate rule (sets → push
descriptors → descriptor buffers → heap, evaluate-only),
with torogao's sharpening: **the rung is part of the spec
accounting**. A scene frozen under rung 1 does not silently
re-render under rung 3 in a later tool version; the rung is
recorded in the render manifest beside device + driver.
Descriptor indexing and buffer device address (1.2 core)
are named in the contract when used — BDA values themselves
never enter artefacts (indices do), because an address is
not reproducible content.

Descriptor heap status, for the record: announced
2026-01-23 as a complete descriptor-set replacement that
does not interact with the set API at all; EXT, feedback
stage, KHR targeted at a future Roadmap milestone (Khronos
blogs, 2026-01). Estate posture: spike in a named seat
behind a device contract; production waits.

## 4. Pipeline acquisition under spec accounting

| Strategy | Spec-accounting story | Posture |
|---|---|---|
| Classic pipelines + serialised cache | Pipeline state enumerable in code; cache freezable and hashed | **Default** |
| Pipeline binaries (`VK_KHR_pipeline_binary`) | Blobs keyed by implementation; admissible only with a named invalidation + re-derivation story | Per contract |
| Shader objects (`VK_EXT_shader_object`) | State lives at call sites — the anti-shape for spec accounting; replacement still in development (SIGGRAPH 2026 BOF) | Evaluate-only |

Pipeline creation cost is managed by the cache and by
pipeline libraries where a contract names them. A pipeline
whose state cannot be enumerated for the record does not
render a gated frame.

## 5. Streaming and residency

Per-frame upload budget and per-class residency budgets as
named constants; host image copy (1.4 core) or the
dedicated transfer queue as the carrier (1.4's streaming
mandate); LRU eviction within class; hero assets pinned by
name in the scene contract. A forced synchronous upload is
a typed error naming the asset — under a frozen spec, a
stall is also a *timing* divergence, and timing is part of
what the spec froze.

## 6. Asset conditioning: the B3 UV rule and friends

Verified at import, refused by name:

- **Geometry**: named index type, complete attributes for
  the render3d material model (toon: painted face SDF,
  per-ID ramp, packed lightmap — per the GLSL skill),
  bounds stored.
- **UV sets**: TEXCOORD_0 is paint-space and may overlap —
  that is its job. **Any mesh a production bake touches
  must additionally carry a non-overlapping lightmap UV
  set (TEXCOORD_1)**. This is the B3 record's sentence —
  "the estate GLBs carry no bakeable atlas UV … production
  per-derivation bakes need a lightmap UV set authored" —
  converted from a named follow-on into an import gate.
  Until a mesh carries the set, bakes over it are
  evaluation-only and say so.
- **Textures**: format/colour space named; mip chain
  complete or generated at import; atlas pages from the
  Spine texturing line carry their declared-size
  normalisation in the asset record (nine pages ship at
  half their declared atlas size — the record, not the
  renderer, absorbs that fact).
- **Video**: bitstreams enter through the decoder's
  refusal list (A1 shape); a scene referencing an
  unimplemented subset fails at import, not at first frame.

## 7. GPU-driven submission and mesh shaders

Indirect draws/dispatches with named capacities; GPU
culling under the compute skill's determinism patterns
(a culled instance in a frozen frame is a *decision*, and
decisions are deterministic or named). Mesh shaders
(`VK_EXT_mesh_shader`) capability-gated, refusal by name,
adopted per scene class on measured need.

## 8. Frozen renders through the same graph

The frozen-spec pipeline (offscreen targets, fixed
extent/format/samples, named device, manifest with device
+ driver, noise-floor twin comparison) executes the same
graph declaration as interactive frames. Passes existing in
only one path are defects in both directions.

## 9. Profiling discipline

Timestamp brackets sized from the graph's pass count;
two-frame-delayed readback; RenderDoc/apitrace captures on
primo as the evidence form for GPU-behaviour claims;
numbers enter records with device + driver or not at all.
Under a frozen spec, profiling additionally answers: which
pass's cost *varies* between twin runs — variance is a
finding even when the mean is fine.

## 10. Failure catalogue

| Failure | Cause class | Cure |
|---|---|---|
| Frame changes, spec hash doesn't | Tooling state outside the accounting | §1 test applied per mechanism |
| Bake smears / bake refused mid-run | Lightmap UV set absent | §6 import gate |
| Descriptor rung drift between tool versions | Rung not in the manifest | §3 manifest rule |
| Startup stalls grow with scene count | Pipeline strategy absorbing creation cost silently | §4 cache discipline + profiling |
| Offline render prettier than interactive | Divergent offline path | §8 same-graph rule |
| Video scene blacks at first frame | Unimplemented bitstream subset found at render | §6 import-time refusal |
