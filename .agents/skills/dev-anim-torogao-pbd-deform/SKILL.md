---
name: dev-anim-torogao-pbd-deform
description: "Use torogao's PBD deformation core (crate torogao-pbd-deform) for deformable meshes in the estate NSFW engine: generated ribbon and rectangle meshes with UV controls, a deterministic fixed-step Solver running the six named constraint classes (Distance, Fix, Volume, AngleLimit, AngleMotor, Joint) in declaration order, sphere/capsule/box primitive colliders, the bone handoff from solved particles, and freeze/bake with twin-run byte-identity. Use when torogao work needs cloth-class or ribbon deformation, a PBD constraint set, primitive-collider deformation, or a baked deformation artefact. Trigger keywords: torogao-pbd-deform, PBD, position based dynamics, generate_ribbon, generate_rectangle, Constraint::Volume, AngleMotor, bone_handoff, Solver::bake, PBDDeform.Not for garment-class or mesh-mesh collision, which this crate does not cover."
license: Apache-2.0
compatibility: >
  Requires the torogao tree (primo ~/.GH/NTRanch/torogao, main at or
  past f2652621) and a Rust toolchain able to build the crate;
  usable by any coding agent that can read the guide and invoke
  cargo. Host code is Rust under Tiger Style Rust.
metadata:
  content_label: nsfw
  engine: torogao
  family: anim-foundations
allowed-tools: Read Edit Bash
---

# Torogao PBD Deform — position-based deformation core

## Purpose

ZZZ carries an engine-level PBD deformer (census S10, PBDDeform) that generates its own ribbon/rectangle meshes, collides them against sphere/capsule/box colliders, solves a named constraint set, and hands off to bones. Torogao's secondary motion was R-6 springs and deform-approx — no PBD solver, no generated-mesh deformation, no primitive-collider cloth class. `torogao-pbd-deform` (landed 2026-12-25, torogao main `f2652621`, commit `0e8586b4`) is that foundation. This skill covers the landed surface only, including its named simplification. Full guide:
[references/PBD_DEFORM_GUIDE.md](references/PBD_DEFORM_GUIDE.md);
estate map: [references/estate-map.md](references/estate-map.md).

Provenance: authored from the landed crate and its landing
account — hatch
`~/workspace/zzz-capability-gaps-20261225/child-torogao.md`
(B-foundation landing, torogao main `f2652621`) and the gap
census at hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3.
Registry: SK-0720.

## Workflow

1. **Generate the mesh** — `generate_ribbon(RibbonSpec)` (segments/width/length/arc radius) or `generate_rectangle(RectangleSpec)` (cols/rows/size), with `UvControls` repeat/offset as parameters. Degenerate specs are named refusals.
2. **Declare constraints in order** — Build the constraint list from the six classes — Distance, Fix, Volume, AngleLimit, AngleMotor, Joint — plus mesh-edge distance-constraint wiring. Declaration order is solve order; it is part of the result, so order deliberately.
3. **Place colliders** — Add `Collider::Sphere`, `Collider::Capsule` or `Collider::Box` primitives. These three are the landed collision surface; there is no mesh-mesh collision in this crate.
4. **Step the solver** — `Solver` runs a fixed step for a fixed iteration count (`ITERATIONS_MAX` 256), constraints in declaration order. The result is a pure function of the inputs — no wall-clock, no adaptive stepping.
5. **Hand off to bones and bake** — `bone_handoff` maps solved particles to bone transforms with rest-relative offsets via `BoneBinding`. `Solver::bake` freezes a run; twin bakes are byte-identical (11 crate tests, half validation / half adversarial).

## Operating Rules

- **Declaration order is semantics.** The solver processes constraints in declaration order for a fixed iteration count; reordering the list is a behaviour change and must be reviewed as one.
- **The Volume constraint's correction is single-point — say so.** Volume applies its correction to the tetrahedron's fourth particle only. That is the landed foundation's named simplification (guide §5), not the production volume model; never describe it as full volume preservation.
- **Colliders are the three primitives, full stop.** Sphere, capsule, axis-aligned box. Garment-class and mesh-mesh collision robustness are NOT-YET-COVERED (guide §6); work needing them is a programme item, not a crate feature.
- **Fixed step, fixed iterations, no adaptation.** Determinism is the product: a bake must replay byte-identically. Adaptive dt or iteration counts tuned per run break the artefact contract.
- **Stiffness is validated, not clamped.** Stiffness outside 0.0..=1.0, non-finite sizes, degenerate tetrahedra and bad angle ranges are named `PbdError`s at construction — fix the spec, do not pre-clamp inputs to sneak past validation.
- **Bounds are contract constants**: `PARTICLES_MAX` 65,536; `SEGMENTS_MAX` 4,096; `CONSTRAINTS_MAX` 1,000,000; `ITERATIONS_MAX` 256; `BAKE_STEPS_MAX` 1,000,000.

## Output Contract

PBD work you produce must: generate meshes through the crate's ribbon/rectangle generators, declare its full constraint set in an explicit order over the six named classes, collide only against the three primitive colliders, step at a fixed step and iteration count, hand off through bone_handoff, prove bakes by twin-run byte-identity, and name the single-point Volume simplification wherever volume behaviour is described — or it is not done.

## Guardrails

- **Preconditions:** the torogao tree at the compatibility floor above, buildable with the estate Rust toolchain; the full guide in `references/` is read before the crate surface is used.
- **Forbidden:** pre-clamping inputs to sneak past construction validation, or describing the single-point Volume correction as full volume preservation.
- **Stop conditions:** the work needs a surface the guide marks NOT-YET-COVERED, or a named bound would be exceeded — stop, name the gap, and re-scope; do not improvise around a named refusal.
- **Owner-escalation:** raising a contract bound, changing the constraint declaration order, which is solve order and therefore semantics, or claiming a NOT-YET-COVERED capability is the Owner's act, never a local edit.

## Review Checklist

- [ ] Mesh from generate_ribbon/generate_rectangle with explicit UvControls; no hand-rolled topology.
- [ ] Constraint list complete, in deliberate declaration order, using only the six named classes.
- [ ] Colliders limited to Sphere/Capsule/Box; no mesh-mesh collision assumed.
- [ ] Fixed step and fixed iteration count (≤ ITERATIONS_MAX); no adaptive stepping.
- [ ] Volume behaviour described as single-point correction where it matters.
- [ ] Bone handoff via BoneBinding/bone_handoff with rest-relative offsets.
- [ ] Bakes proven by twin-run byte-identity of Solver::bake output.
- [ ] Production integration/stiffness model and garment robustness not claimed — NOT-YET-COVERED (guide §6).
