# torogao Compute & Simulation Guide

The deep reference behind
`dev-vulkan-torogao-compute-simulation`. The landed records
are the primary source for the estimator pattern:
`~/workspace/vulkan-video-rt-review-20261201/REVIEW.md`
(§B1 ray-query AO, §B3 AO bake, §B6 phone/RT boundary) and
the build records B1-RECORD / B3-RECORD / A1-RECORD in
`~/workspace/vulkan-top3-20261201/`. API facts cite the
Vulkan 1.4 specification (docs.vulkan.org, build 1.4.372,
2026-12-22) and the Khronos Vulkan Video announcements; the
grill intake is hatch
`~/workspace/vulkan-skills-intake-20261225/RECORD.md`.

## Contents

1. The landed shape, and why it generalises
2. Placement table
3. Dispatch contracts
4. Memory: scalar layout, addresses, residency
5. Simulation architecture for character/scene production
6. Deterministic compute patterns
7. Proof: the B1/B3 gate shape
8. Vulkan Video: decode position per codec
9. Failure catalogue

## 1. The landed shape, and why it generalises

Torogao's 2026-12-01 tranches established a reusable shape
for GPU compute whose output must be *believed*:

- the estimator's sampling pattern is generated host-side in
  f64 (a Fibonacci direction table) and shared **verbatim**
  by the CPU reference (`src/contactao.rs`) and the GPU pass
  (`shaders/contact_ao.comp`) — the two implementations can
  disagree, and the gate measures whether they do;
- the feature is capability-gated and refuses **by name**
  when enabled without device support — never a silent drop
  to a cheaper path;
- with the feature off, output is byte-identical to the
  pre-feature baseline — the feature cannot contaminate the
  renders it is absent from;
- the bake variant (B3) freezes its output with fixed seeds,
  proves twin bakes hash-identical, and cross-checked its
  estimator against Blender Cycles as an external oracle
  (median |Δ| 0.0000 over covered texels).

Every torogao compute feature in this guide is held to that
shape. Where a feature cannot meet it (a genuinely
order-dependent algorithm), the contract says so and the
feature stays out of gated paths.

## 2. Placement table

| Work shape | Default placement |
|---|---|
| Per-pixel shading, no cross-pixel reads | Fragment |
| Estimators over neighbourhoods/geometry (AO, fields) | Compute |
| Simulation state (cloth, soft body, hair, particles) | Compute, §5 architecture |
| Scatter writes / atomics by design | Compute, atomics named |
| Small + branchy + sequential (< ~10⁴ elements) | CPU, measured |
| Video decode | The A1 dedicated-queue shape, §8 — never a compute shader |

## 3. Dispatch contracts

As the estate rule: pipeline, workgroup `(x, y, z)` with
total vs the contracted limit (256 guaranteed at 1.4;
queried at the floor), dispatch bounds in problem units,
buffers + owners + layouts, queue, sync partners.

Torogao-specific notes:

- Ray-query work additionally names its acceleration
  structure inputs and the TLAS/BLAS rebuild policy per
  scene class; an AS built from stale geometry is a
  contract breach, not a visual bug.
- Bake dispatches are sized in texels of the *target atlas*,
  and the atlas's UV provenance is part of the contract
  (see the scene-tooling skill: no bakeable UV set, no
  production bake).
- Estimator sample counts are specialisation constants with
  stated ranges; changing one re-runs the §7 gates.

## 4. Memory: scalar layout, addresses, residency

- Scalar block layout on every SSBO (1.4 mandatory), host
  structs mirrored field-for-field.
- Buffer device address (1.2 core) is the mechanism for
  AS-adjacent and grid structures; addresses never enter
  frozen artefacts (indices do).
- Simulation buffers are sized from the scene contract's
  element counts; capacity exceed is a typed error. A
  production that "usually fits" is under-contracted.
- Decoded video frames stay GPU-resident as Vulkan images
  and feed the render graph directly (A1) — compute never
  round-trips them through the host.

## 5. Simulation architecture for character/scene production

The estate shape (springs, cloth, soft body, hair,
particles):

1. **Fixed timestep** (`SIM_STEP_SECONDS` named; steps per
   frame capped; leftover carried). Frozen-spec replays
   re-step identically.
2. **Double buffering** with **timeline semaphore** currency
   (step *n* signals value *n*).
3. **Named solver envelope**: integrator (semi-implicit
   Euler default; Verlet for cloth), constraint iteration
   count, max stiffness the step is stable at.
4. **Collision against named primitives** from the rig
   (capsules/spheres), listed per character/scene in the
   contract. Self-collision and mesh-mesh collision are
   separate commissions with their own pricing.
5. **Hair** follows the owning character's spring records
   (the panel algebra's derived springs): the GPU step
   mirrors the authored constants; a solver that invents
   its own hair behaviour is rejected at review.
6. **Loud instability**: per-step NaN/energy check fails
   the step with index + element. No silent clamps.

## 6. Deterministic compute patterns

The three estate patterns (elementwise / fixed-order /
named-nondeterminism) with torogao's sharpening: simulation
state and anything feeding a frozen render may use only the
first two. The f64 shared-table construction is the
fixed-order pattern's estimator form. Float controls follow
the GLSL/SPIR-V skills; on 1.4 contracts,
`VK_KHR_shader_float_controls2` modes are named in the
contract for gated kernels.

## 7. Proof: the B1/B3 gate shape

Per compute feature, before it is called landed:

1. **Planted control exact** — an input whose answer is
   known in closed form (B1: grounded underside 1.0000,
   floating 0.0000, |gpu − cpu| 0.0000 at all probe points).
2. **Twin comparison** — GPU vs CPU reference over the
   production-shaped input, difference reported against
   the recorded per-device noise floor (B3: full-grid max
   0.0000 over 10,270 covered texels).
3. **Feature-off identity** — the render/bake with the
   feature disabled is byte-identical to the baseline
   recorded before the feature existed.
4. **External oracle where one exists** — B3's two-way
   comparison against Blender Cycles is the model: agree
   as estimators, name the residual class (bake edges).
5. **Record** — device, driver, kernel hash, input hash,
   difference summary, in the feature's record of record.

## 8. Vulkan Video: decode position per codec

| Codec | API state (cited) | Estate position |
|---|---|---|
| H.264 decode | Core video extensions + `VK_KHR_video_decode_h264` | **Landed** (A1 shape, 2026-12-01) |
| H.265 decode | `VK_KHR_video_decode_h265` | Available, unadopted — per-codec commission in the A1 shape |
| AV1 decode | `VK_KHR_video_decode_av1` (2024-02) | Available, unadopted — same rule |
| VP9 decode | `VK_KHR_video_decode_vp9`, spec 1.4.317 (Khronos blog 2025-06-09); completes the planned decode set | Available, unadopted — same rule |
| Encode (all) | H.264/H.265/AV1 encode + quantization map (2024-11) + intra-refresh (2025-07) | **Rejected for gate-evidence paths** (REVIEW §A2, held at the 2026-12-25 intake); production encode = ffmpeg/NVENC route |

Decode adoption per codec means: its own instance/device on
a caller-named GPU, dedicated decode queue, GPU-resident
frames into the render graph, the codec's unsupported
bitstream subsets refused by name (the A1 H.264 refusal list
is the template: profile/feature subsets the parser does not
implement are named refusals, never partial decodes), and a
bit-exactness gate against ffmpeg on a planted corpus —
decode output for a conformant bitstream is bit-exact by
codec specification, so the gate is equality, not a floor.

## 9. Failure catalogue

| Failure | Cause class | Cure |
|---|---|---|
| Estimator plausible but wrong | No planted control; twin never run | §7 gates before landing |
| Feature-on renders differ, feature-off too | Baseline contaminated at integration | §7.3 feature-off identity gate |
| Sim explodes after minutes | Silent clamp hid instability growth | §5.6 loud instability |
| Hair moves "wrong" vs the authored character | Solver ignored the rig's spring records | §5.5 mirror-the-records rule |
| New codec "supported" by partial decode | Unimplemented subsets decoded anyway | §8 refuse-by-name rule |
| Bake atlas smears at chart edges | Estimator disagreement misread as bug | §7.4 oracle comparison; residual is the bake-edge class |
