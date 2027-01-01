# torogao-pbd-deform Guide

The deep reference behind `dev-anim-torogao-pbd-deform`. Primary sources: the
landed crate in the torogao tree (primo
`~/.GH/NTRanch/torogao/crates/`, main `f2652621`), its landing
account at hatch
`~/workspace/zzz-capability-gaps-20261225/child-torogao.md`,
and the gap census at hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3. Where
this guide and the crate's own doc comments disagree, the
crate wins and the guide is the defect.

## Contents

1. What landed, and what it is for
2. Mesh generation
3. The constraint set
4. Colliders and the solver
5. Named simplification: the Volume correction
6. NOT-YET-COVERED (programme-deferred, not usable capability)

## 1. What landed, and what it is for

Census item B3 (RECORD §3): ZZZ has an engine-level PBD deformer that generates its own ribbon/rectangle meshes and collides them against sphere/capsule/box colliders, with a named constraint set (distance, fix, volume, angle-limit, angle-motor, joint) and a bone handoff. The engines' secondary motion was R-6 springs (character-local) and deform-approx; no PBD solver existed in either tree. The crate landed as torogao main commit `0e8586b4` with 11 tests, half validation / half adversarial.

## 2. Mesh generation

`generate_ribbon(RibbonSpec)` (segments/width/length/arc radius) and `generate_rectangle(RectangleSpec)` (cols/rows/size) produce the particle mesh and its topology, including mesh-edge distance-constraint wiring. `UvControls` (repeat/offset) are generation parameters, so UV behaviour is part of the spec, not a post-edit. Degenerate specs (non-finite or non-positive sizes) refuse by name at generation.

## 3. The constraint set

| Class | Meaning |
|---|---|
| `Distance { a, b, rest, stiffness }` | Keep two particles at a rest distance |
| `Fix { particle, target }` | Pin a particle to a fixed target |
| `Volume { tet, rest_volume, stiffness }` | Preserve a tetrahedron's signed volume — see §5 for the landed correction shape |
| `AngleLimit { a, b, c, min, max }` | Clamp the angle at b into [min, max] radians |
| `AngleMotor { a, b, c, target, stiffness }` | Drive the angle at b toward a target |
| `Joint { a, b, max_distance }` | Ball joint: keep two particles within a max distance |

Validation is at construction: stiffness must lie in 0.0..=1.0 (`NegativeStiffness`), angle ranges within [0, π] and ordered (`BadAngleRange`), a zero rest volume is `DegenerateTetra`, non-finite or negative sizes are `BadSize`.

## 4. Colliders and the solver

Colliders are `Sphere { center, radius }`, `Capsule { a, b, radius }` and `Box { center, half_extents }` (axis-aligned). The `Solver` steps at a fixed step for a fixed iteration count, solving constraints **in declaration order** — the result is a pure function of (mesh, constraints, colliders, step count). `Solver::bake` freezes a run to bytes that are identical across twin runs (test-proven). Bounds: `PARTICLES_MAX` 65,536; `SEGMENTS_MAX` 4,096; `CONSTRAINTS_MAX` 1,000,000; `ITERATIONS_MAX` 256; `BAKE_STEPS_MAX` 1,000,000.

## 5. Named simplification: the Volume correction

The landed Volume constraint applies its correction to the tetrahedron's **fourth particle only** (single-point correction), rather than distributing it across all four. This is recorded in the landing account and the parity ledger as the foundation's scope line. Consequences an author must respect: volume error is corrected asymmetrically, so tetra orientation relative to the correction point matters, and high-fidelity volume preservation is not a claim this crate supports. Any description of the crate that omits this line overstates the surface.

## 6. NOT-YET-COVERED (programme-deferred, not usable capability)

- **The production solver integration order / stiffness model** — census disposition STUDY-DEEPER; a named programme item in the Phase 7 parity ledger.
- **Garment-class collision robustness** — mesh-mesh and self-collision are not in the crate; the landed collision surface is the three primitive colliders only. Also a Phase 7 programme item.
