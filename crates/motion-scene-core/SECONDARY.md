# torogao-secondary-motion/1 — fragment format

The authored secondary-motion layer for the shared motion core
(`motion-scene-core::secondary` schema + validation, rung R0;
`motion-scene-core::secondary_solve` solvers, rung R1;
`motion-scene-core::secondary_chain3d` solver, rung R3). Design of
record: the secondary-motion layer design lane (2026-12-16),
§§1–4 and §8. This document is the format's short spec; the
module docs carry the full rationale.

## Shape

A fragment is one field-strict JSON document:

```json
{
  "format": "torogao-secondary-motion/1",
  "solver_profile": {"id": "osc1d" | "strand2d" | "chain3d", "version": 1},
  "frame_rate_hz": 60.0,
  "substeps": 4,
  "constraint_iterations": 8,
  "conversion": "direct" | "magica-v1" | "dynamicbone-v1" | null,
  "chains": [ … ],
  "anticipation": [ … ]
}
```

Canonical serialisation (sorted keys, shortest round-trip
floats) is byte-stable; the fragment's identity is the SHA-256
of its canonical bytes, in the motion-state freeze-hash shape.

## The mapping rule

Production parameters are normalised authoring scales, not
physical constants. A chain stores both layers:

- `authored` — production-form values (MagicaCloth family or
  DynamicBone family), seeded field-by-field from the D7 reads
  and the Phase 03 census. What a human edits; what an importer
  from read production data writes.
- `solver` — derived physical parameters (ω rad/s, ζ, gravity,
  wind, constraint weights, friction, motion guard, and —
  since rung R3 — the angle-restoration weight curve and the
  angle-limit pair, both always present in canonical form,
  `null` when unset).

`conversion` names the versioned conversion that produces the
solver layer from the authored layer. It is spec data. The
registry resolves `direct` (author ω/ζ outright) and, since
rung R2, `magica-v1` and `dynamicbone-v1` (below). A fragment
with authored values and **no** named conversion refuses at
validation (`TG-SECM-010`); an unknown conversion id refuses
(`TG-SECM-011`); `TG-SECM-012` is reserved for a future named
conversion no build registers yet.

## The R2 conversions (`secondary_convert`)

Both conversions share one core, the **discrete-oscillator
equivalence**. The production per-tick form (Phase 08's
validated synthetic single-particle model) is
`x' = (1 − e)·(x + (1 − d)·(x − x_prev))` with retention loss
`d` (either family's damping) and restoring scale `e`
(DynamicBone elasticity; MagicaCloth springPower — a
normalised force scale in the same slot). The continuous
oscillator equivalent to the recurrence's poles is the
conversion: complex poles give ω = √(α² + ω_d²), ζ = α/ω with
α = −fs·½·ln((1−e)(1−d)); real poles give the dominant-pole
rate ω = −fs·ln λ₊, ζ = 1. It reproduces Phase 08's admitted
single-particle fits (6/6 groups) to machine precision —
including g5, whose inert 0.339 does not enter (ω, ζ). Curves
convert pointwise at the union of the input curves' key
depths. Refusals (all `TG-SECM-003` unless noted): restoring
scale ≤ 0 (unit pole, no finite ω), a non-positive tick rate,
values outside the equivalence's domain, a stiffness guard
bound that is not positive, a stored solver block carried
alongside authored values under a deriving conversion
(`TG-SECM-002`), and the other family's authored block under
this conversion's id (`TG-SECM-013`).

- `magica-v1` — tick rate = the fragment's `frame_rate_hz`
  (the population's updateMode 10 is not decoded by any estate
  read). gravity = gravity_scale × 9.81 × gravity_direction;
  distance_weight = max(compression, stretch), else 1;
  bending_weight = the bending_stiffness curve's maximum,
  else 0; motion guard = the authored motion_max_distance.
  Angle restoration converts **by identity** since rung R3
  (the authored stiffness curve becomes the solver weight
  curve unchanged — the D7 read's field form is per-depth
  stiffness weights in [0, 1], the same form the solver
  consumes; a curve leaving [0, 1] refuses `TG-SECM-003`).
  Not converted (validation warns): the wind block (no wind
  source in the read population), the authored angle limit
  (the read carries a single limitAngle value in degrees
  whose referent no estate read establishes, and one value
  does not determine the solver's (min, max) pair — the pair
  is authored outright under `direct`), and the spring
  tuple's limit/ratio/noise (limit semantics unestablished).
  Friction is 0 (the authored schema carries no friction
  field).
- `dynamicbone-v1` — tick rate = the component's
  update_rate_hz (60 Hz on all 91 census rows). The stiffness
  curve becomes the motion guard: the tightest per-node bound
  2·(1 − stiffness(depth))·segment length (Phase 08's clamp
  form, measured from the animated pose). gravity 0, no wind,
  friction 0 (Phase 08's fitted model carries them zero or
  absent), distance_weight 1 (its exact length hold),
  bending_weight 0 (no bending term in its constraint set).
  inert is not converted (validation warns when non-zero):
  root coupling in the estate solvers is structural.

## Chains

```json
{
  "name": "hair_front", "driver": "HairRoot", "blend_weight": 1.0,
  "nodes": [{"name": "n0", "depth": 0.0, "rest": [0,0,0], "radius": 0.02}, …],
  "authored": {…} | null, "solver": {…} | null,
  "colliders": [{"kind": "sphere", "center": [0,1,0], "radius": 0.18},
                {"kind": "capsule", "center": […], "radius": 0.09,
                 "height": 0.4, "direction": 1}],
  "surface_thickness": 0.005,
  "overshoot": {"keys": [[0.0, 0.0], [0.12, 0.04], [0.3, 0.0]], "clamp": 0.25} | null,
  "initial_state": {"kind": "rest"} |
                   {"kind": "explicit", "positions": [[…]], "velocities": [[…]]},
  "loop": "reset" | "carry"
}
```

Nodes are in canonical (spec) order; node 0 is the root, pinned
to the driver, with rest offset at the origin. Depths are
normalised [0, 1], non-decreasing. Per-profile node counts:
`osc1d` exactly 1; `strand2d` 2..=64; `chain3d` 2..=1024.

Depth curves are `{"constant": v}` or `{"keys": [[depth, v], …]}`
(depths strictly increasing in [0, 1], at least 2 keys).

Parameter values outside the read production distributions are
**warnings** on the validation report, never refusals;
structural violations refuse with `TG-SECM-*` codes (listed in
`secondary.rs`).

## Reserved forms

Plane colliders parse as a tag and refuse at validation
(`TG-SECM-014`): they were not found in the readable production
population. MagicaWindZone fields are absent for the same
reason. Neither silently defaults.

## Solvers (R1–R3)

- `osc1d` — per-channel oscillator tracking the channel's own
  authored curve (semi-implicit Euler, target held across
  substeps; the design prototype's semantics). Scoped by the
  prototype's finding: a lagged, smoothed response — not the
  hair/cloth mechanism.
- `strand2d` — driver-coupled strand particles: root pinned to
  the driver stream, free nodes integrated under gravity + wind
  with rational per-depth damping, then bounded constraint
  relaxation (distance, bending, colliders, motion guard) and a
  position-consistent velocity update. Evaluates rest x/y
  components.
- `chain3d` — the driver-coupled 3D profile (rung R3): the
  evaluation input is the chain's **animated pose stream**
  (per frame, the position every node would occupy with the
  layer off). The root is pinned to its animated position;
  every free node is pulled toward its animated position by
  its (ω, ζ) spring with velocity damped relative to the
  node's animated velocity, plus gravity and wind; inertia
  enters through the pose field's motion. The animated target
  is interpolated linearly across a frame's substeps (the
  target velocity is the interpolation slope — a held
  frame-end target makes the follower chase a staircase that
  leads the true ramp, and under constant root acceleration
  the lead grows secularly; the R3 battery's planted controls
  gate the cured behaviour). Bounded relaxation follows the
  design §2 order: distance, bending, angle restoration
  (segment directions pulled toward their animated
  directions by the solver weight curve), angle limit (the
  bend angle at each interior node clamped into the solver
  pair, expressed on cosines), sphere/capsule colliders,
  motion guard; then the position-consistent velocity
  update. Blend-form weights (bending, angle restoration)
  are per-frame totals, distributed evenly over the frame's
  relaxation applications
  (`w_app = 1 − (1 − w)^(1/(substeps × iterations))`), so a
  fragment's meaning does not depend on its solver iteration
  budget — per-application weights compounded a
  population-typical restoration curve into a near-total
  projection and collapsed the layer's deviation to
  milliradians on the R3 corpus gate's first run.
  `TG-SECM-016` now fires only when a fragment is
  evaluated through the wrong solver's entry point.

Anticipation events and authored overshoot shaping are schema +
validation in R0/R1; their evaluation is rung R4.

## Determinism

Evaluation is a pure function of (fragment, driver stream —
for `chain3d`, the base pose stream — and spec'd initial
state): fixed-step semi-implicit integration,
f64, canonical ordering, bounded iteration counts, no wall
clock, no RNG, no platform transcendentals in the integration
path. Same-build twin evaluation is byte-identical (gated);
cross-architecture bit-identity is not claimed.
