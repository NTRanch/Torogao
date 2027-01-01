---
name: dev-vulkan-torogao-compute-simulation
description: "Build or review Vulkan compute and simulation pipelines for torogao, the estate NSFW engine: the torogao-render3d compute line — ray-query contact AO and AO bakes, cloth and soft-body simulation, hair and spring secondary motion, particle and fluid scene work, and compute feeding frozen-spec renders. Use when torogao work needs a compute shader, a simulation step, an estimator or bake kernel, a deterministic GPU reduction, async queue placement, or the Vulkan Video decode position for a new codec. Covers dispatch contracts on Vulkan 1.4-era limits, scalar block layout, timeline-semaphore double buffering, fixed-timestep simulation, and CPU-reference twin gates in the landed B1/B3 shape. Trigger keywords: torogao compute, render3d, contact AO, AO bake, cloth sim, soft body, vkCmdDispatch, timeline semaphore, subgroup, VP9 decode, AV1 decode.Not for fragment-shader or code-form questions, which the Tiger Style Vulkan skill governs."
license: Apache-2.0
compatibility: >
  Requires the estate Vulkan toolchain on primo (Vulkan SDK 1.4.370
  packages: vulkan-headers, validation layers, glslang, SPIRV-Tools)
  and the torogao tree (primo ~/.GH/NTRanch/torogao); usable by any
  coding agent that can read the guide and invoke the toolchain.
  Host code is Rust/ash under Tiger Style Rust.
metadata:
  content_label: nsfw
  engine: torogao
  family: vulkan-capability
allowed-tools: Read Edit Bash
---

# Vulkan Compute & Simulation — torogao

## Purpose

Torogao already owns the estate's landed Vulkan compute: the
ray-query contact-AO estimator and its bake (2026-12-01, B1/B3),
inside `crates/torogao-render3d`. This skill generalises that
landed shape into torogao's compute discipline — estimators,
bakes, and the simulation work NSFW scene and character
production needs (cloth, soft body, hair, particles, fluids) —
and records torogao's Vulkan Video decode position against the
current codec landscape. The Tiger Style Vulkan skill
(`dev-cpp-vulkan-apply-tiger-style`) governs code form and
carries the landed-work records; this skill governs compute
placement, simulation architecture, and proof. Full guide:
[references/COMPUTE_SIMULATION_GUIDE.md](references/COMPUTE_SIMULATION_GUIDE.md);
estate map: [references/estate-map.md](references/estate-map.md).

Facts of record (grill intake, hatch
`~/workspace/vulkan-skills-intake-20261225/RECORD.md` §1):
Vulkan 1.4 is the current core (spec build 1.4.372,
2026-12-22); 1.4 guarantees `maxComputeWorkGroupInvocations`
≥ 256 and mandates scalar block layout; Vulkan Video decode
now covers H.264, H.265, AV1, and VP9 (`VK_KHR_video_decode_vp9`,
spec 1.4.317, 2025-06). The estate floor contract remains
1.2/1.3 for shipped targets; 1.4 features enter per device
contract.

## Workflow

1. **Place the work first** — fragment vs compute vs CPU, from
   the guide §2 table, recorded in the feature's contract.
   Estimators and simulations are compute by shape; per-pixel
   shading stays fragment.
2. **Write the dispatch contract**: pipeline, workgroup shape
   and invocation total vs the contracted limit, dispatch
   bounds in problem units (texels, springs, particles),
   buffers with owners and scalar layouts, queue, sync partners
   by timeline value.
3. **Step simulations on a fixed timestep**, double-buffered,
   timeline semaphores carrying step currency (guide §5).
   Step count is a function of simulated time only — a frozen
   scene spec must replay the same steps on every run.
4. **Prove against the CPU reference** in the landed shape:
   planted control exact, twin comparison under the per-device
   noise floor, hashes recorded with device + driver (guide §7).
   The B1/B3 gates are the template, not an aspiration.
5. **Review against the checklist.**

## Operating Rules

- **The landed estimator shape is the template.** Fixed
  sample patterns generated host-side in f64 and shared
  verbatim between the CPU reference and the GPU kernel (the
  contact-AO construction); capability-gating with refusal by
  name on unsupported devices; AO-off output byte-identical
  to the pre-feature baseline. A new estimator that cannot
  state its planted control does not land.
- **Determinism patterns are the same three** as the estate
  rule (elementwise / fixed-order / named-nondeterminism).
  Bare atomic float accumulation into a gated result is
  refused by name. Simulation state is never in the
  named-nondeterminism class: a sim that feeds a frozen
  render steps deterministically or it does not ship.
- **Scalar block layout for every SSBO**, host struct
  mirrored field-for-field (intake G5; the GLSL skill's
  layout discipline applied to compute).
- **Workgroup totals obey the contract tier**: ≤ 256 under a
  1.4 contract; the queried device limit under the floor.
  Excess invocations return before any access.
- **Simulations fail loudly.** NaN or energy blow-up fails
  the step with step index and offending element; no silent
  clamping. Solver envelopes (dt, stiffness, iteration
  counts) are named constants in the contract.
- **Cloth and soft body collide with named primitives only**
  (capsules/spheres from the character rig) until a contract
  prices more; hair springs follow the panel/spring algebra
  of the character that owns them — a generic hair solver
  that ignores the rig's own spring records is a defect.
- **Async queues are earned by measured overlap** (streaming
  beside rendering, per the 1.4 streaming mandate); timeline
  semaphores are the sync currency for everything except
  presentation (intake G7).
- **Subgroups under contract**: size and op mask queried and
  named; 1.4-core subgroup rotate named as such on 1.4
  contracts; partitioned subgroups evaluate-only.
- **ML-adjacent compute is experiment-only**: cooperative
  matrix, `VK_ARM_tensors`, float8 — capability-gated spikes
  in named seats, never a render3d baseline (intake G8).
- **Vulkan Video decode position (intake G6, H2)**: H.264
  decode is landed in the A1 shape (dedicated decode queue,
  GPU-resident frames, unsupported bitstream subsets refused
  by name). H.265 and AV1 decode are available in the API
  and unadopted — adoption is a per-codec commission in the
  A1 shape, not a drift. VP9 decode (2025-06) completes the
  planned decode set; same rule. **Encode stays rejected**
  for every gate-evidence path (REVIEW §A2, re-grilled and
  held at this intake): AV1 encode and quantization-map
  extensions existing does not reopen it; hardware encoder
  bytes stay out of gate evidence, and production encode
  remains the ffmpeg/NVENC route of record.

## Output Contract

Compute work you produce for torogao must: carry a written
dispatch contract, step simulations deterministically on a
fixed timestep behind timeline semaphores, follow the landed
estimator shape (f64 shared tables, planted control, twin
proof, baseline-identity with the feature off), name every
atomic with its determinism story, and record hashes with
device + driver — or it is not done.

## Guardrails

- **Preconditions:** the torogao tree at the compatibility floor above, buildable with the estate Rust toolchain; the full guide in `references/` is read before the crate surface is used.
- **Forbidden:** feeding a gated result from bare atomic float accumulation, or silently clamping a blown-up simulation step.
- **Stop conditions:** the work needs a surface the guide marks NOT-YET-COVERED, or a named bound would be exceeded — stop, name the gap, and re-scope; do not improvise around a named refusal.
- **Owner-escalation:** raising a contract bound, changing the landed estimator shape (f64 shared tables, planted control, twin proof), or claiming a NOT-YET-COVERED capability is the Owner's act, never a local edit.

## Review Checklist

- [ ] Placement decision recorded with the guide §2 reason.
- [ ] Dispatch contract: workgroup vs contracted limit, bounds in problem units, excess guard.
- [ ] SSBOs scalar-layout, host structs mirrored, offsets commented.
- [ ] Simulation: fixed timestep, double buffer, timeline values named, loud instability.
- [ ] Estimator/bake: f64 shared sample table, planted control exact, twin within floor, feature-off baseline byte-identical.
- [ ] Atomics listed with contention bound + determinism story; none feeding gated results bare.
- [ ] Capability-gated features refuse by name outside the contract (ray query shape).
- [ ] Codec work: decode in the A1 shape per codec; no encoder bytes in any gate path.
- [ ] No cooperative-matrix / tensor / float8 in any baseline path.
- [ ] Validation clean with synchronisation validation (style skill gate, inherited).
