# torogao-secondary-motion/1 — fragment format

The authored secondary-motion layer for the shared motion core
(`motion-scene-core::secondary` schema + validation, rung R0;
`motion-scene-core::secondary_solve` solvers, rung R1). Design of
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
  wind, constraint weights, friction, motion guard).

`conversion` names the versioned conversion that produced the
solver layer from the authored layer. It is spec data. The
registry in this build resolves only `direct` (author ω/ζ
outright). `magica-v1` / `dynamicbone-v1` are known ids whose
conversions are rung R2: a fragment naming one validates and
refuses at evaluation (`TG-SECM-012`) rather than inventing a
mapping. A fragment with authored values and **no** named
conversion refuses at validation (`TG-SECM-010`).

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

## Solvers (R1)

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
- `chain3d` — schema known; the solver is rung R3 and refuses
  (`TG-SECM-016`).

Anticipation events and authored overshoot shaping are schema +
validation in R0/R1; their evaluation is rung R4.

## Determinism

Evaluation is a pure function of (fragment, driver stream,
spec'd initial state): fixed-step semi-implicit integration,
f64, canonical ordering, bounded iteration counts, no wall
clock, no RNG, no platform transcendentals in the integration
path. Same-build twin evaluation is byte-identical (gated);
cross-architecture bit-identity is not claimed.
