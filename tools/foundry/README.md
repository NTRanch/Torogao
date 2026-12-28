# tools/foundry — the parametric character factory

One self-contained kit, carried byte-identical in both engine trees
(lumen / Qompass AI, torogao / NTRanch) under the engine separation
doctrine: equivalent tooling in each org's own tree, no cross-org
dependency. Landed on both repos' mains by the R1 landing act of
2026-12-25 (base kit + stacked R-6 spring branches merged in one
act per repo). Before that act the kit lived on stacked branches
only; the branch-state wording that already called it "landed"
was an overclaim, cured by this note. Commissioned by the Owner 2026-12-19 ("Yes — process the
primo worktree content for the character-builder programme.") on the
Phase 1 census of record.

## The Rust route (KC8 Python walk, 2026-12-28)

The kit's pure-Python tools are Rust now: the workspace crate
**`crates/torogao-foundry`** (binary `torogao-foundry`) carries the
converter (`template-to-spec`), the landmark instrument
(`measure`), the factory gate (`gate`), the spring derivation
(`spring-derivation`), the physics gate (`physics-gate`), and the
hand-runnable driver (`build`). Conversion was gated by
differentials against the Python originals on identical inputs:
converter, derivation and physics-gate outputs byte-identical;
the instrument and the full gate compared at 1e-9 with identical
gate rows. The two Blender-host scripts were ported natively by the
class-5 leg of the same walk (`foundry-build-character`,
`foundry-build-template` above) and removed. The class-3
`build`/`gate` subcommands still drive the builder script under
Blender exactly as the Python driver and gate did; re-pointing
them at the native builder bins is the coordinator's
consolidation follow-up.

## What is here

| file | what |
|---|---|
| `foundry-build-character` (native bin, `crates/torogao-foundry`) | The D-654 parametric character builder, ported natively in the class-5 Python walk (2026-12-28) at full parity against the Blender original's own outputs (build records identical; GLB positions ≤2.4e-07 m, split normals ≤1.4e-03, morph deltas exact as position-group multisets). The Blender script it replaced was the batch-1 builder of record, primo torogao `estate-records/torogao-models-20261104/build/build_character.py`, sha256 `b50faeb219afea966d7d94ea143254c61653fa3c58e88f761e2940bb0a026fbd`. The batch-2 builder is lost (its seat was cleaned in the 2026-12-17 consolidation; recovery of record names the loss) — batch-1 is the newest surviving builder and the one both production characters were built with. The `.blend` working file is not emitted by the native route (named divergence; the GLB is the artefact of record). |
| `proportion-template-female.json`, `proportion-template-male.json` | `proportion-template/1` — the stature-normalized proportion system measured from the Stylised Base Mesh oracle pair (ADAPT, Owner ruling 2026-12-19). The template gate of record: 27/27 landmarks, both sexes. |
| `foundry-build-template` (native bin, `crates/torogao-foundry`) | The template builder: builds the template's own part kit from a proportion-template spec (the template system's factory route). Ported natively in the class-5 Python walk (2026-12-28) at full parity (all 35 female + 33 male parts: positions ≤1.24e-07 m, bone worlds ≤2.1e-07 m). The `.blend` working file is not emitted (named divergence, as for the character builder). |
| `torogao-foundry template-to-spec` | The converter: proportion-template/1 + a `foundry-delta/1` character delta → a foundry spec for `build_character.py`. Pure function of its inputs (byte-identical output across runs and trees). |
| `torogao-foundry measure` | The factory-route landmark instrument: reads a factory GLB (merged body + skeleton; parts recovered from skin weights) and emits the 27-landmark set in stature fractions. One instrument measures control and candidates alike. |
| `torogao-foundry gate` | The factory-route gate (below). |
| `spring_profiles.json` | `foundry-spring-profiles/1` — the Physics Atelier preset/profile vocabulary as data (below). |
| `torogao-foundry spring-derivation` | The spring derivation: a spec's `physics` section → PMX rigid-body + type-0 6DOF joint records, anchor pairing, collision planning, and helper-bone constructs. Pure function; also runnable standalone on a section file. |
| `torogao-foundry physics-gate` | The spring-derivation gate (below): hand-computed fixtures from the mechanism census; no Blender required. |
| `torogao-foundry build` | The hand-runnable driver: convert + build one character; `--derive-physics` derives a spec's physics records instead. |
| `deltas/` | Reference deltas: `template-female-165.json` (♀ at 1.65 m), `template-male-178.json` (♂ at 1.78 m). |
| `reference/prima_spec.json` | The canonical reference spec (Prima, batch-1 production character) — the gate's control input and the canonical frame's spec of record. |

## The two frames, honestly

The D-654 builder authors in a **canonical frame**: its skeleton
(`bone_table`), weight bands, face sculpt and hair are constants of a
1.68 m frame, scaled only by `(radial_scale, z_scale)`. The arm chain
and finger joints are the only skeleton elements a spec can move.

`proportion-template/1` is a different, fully jointed proportion
system. The converter therefore transfers exactly the
spec-addressable surface — torso/pelvis/head/leg section radii
(resampled at the canonical stations in fraction space), the arm
chain and arm radii (girth-equivalent circles; the factory arm is a
circular tube), the hand (per-finger, with phalange lengths solved so
the curled tip lands on the template's `tip_dist`), and bust
placement/amp — and records the rest, per landmark, in the derived
spec's `proportion_projection` block. Nothing is silently dropped:

- **17 landmarks are template-derived** and gated against the
  template (tolerances inherited from the template gate: ±0.015
  stature absolute for heights/breadths/stations, ±3% relative for
  segment lengths, ±5% for girths). The converter also anchors the
  loft to the template's station girths and warps the section
  table's z axis so its girth extrema land on the template's
  stations — the template carries both the table and the landmarks
  as first-class quantities and they are not perfectly consistent;
  every anchor factor and warp point is recorded in the
  projection.
- **10 landmarks are factory-fixed** (head_height, hip_height,
  hip_breadth, knee_height, ankle_height, crotch_y, thigh_len,
  shank_len, foot_len, foot_height): the canonical skeleton and
  foot govern them (hip_breadth is the canonical UpLeg bone
  literal — the spec's `hip_x` moves only the loft centre). They
  are gated against the control build (Prima's own spec through
  the same route and instrument), and the template delta is named
  in the projection. The largest is the foot: the template's foot
  is a longer proportion system (♀ length fraction 0.1239) than the
  factory foot (≈0.0905) — forcing it through the leg loft's bottom
  rows would slab the foot, so the factory keeps its foot and the
  delta stands in the record.
- **Breadth definitions differ**: the template ratios'
  shoulder/hip breadth are part-centroid distances of the oracle kit;
  the factory gate uses joint breadths (bone-head distance), the
  quantity the converter transfers. Both figures are carried in the
  projection's `definition_notes`.

## Use

```sh
# one character, by hand
torogao-foundry build --template proportion-template-female.json \
    --delta deltas/template-female-165.json --out build/female165

# the gate: control + both references, 27 landmarks each
torogao-foundry gate --out build/gate
```

The builder's own contract is now the native bin:
`foundry-build-character <workdir> <spec.json>` (and
`foundry-build-template <spec.json> <stature_m> <out_stem>` for the
template route); the spec's `morphs` list must carry the builder's full
Fac_ name set (the converter emits the canonical 36), and materials
referenced by body faces must be palette keys (the converter emits
the canonical palette; deltas may override entries). Named follow-on:
`foundry_build.py` and `gate.py` still invoke the removed Blender
builders — re-pointing the driver at the native bins is a separate
scoped act; until it lands, the gate's verdicts stand on the parity
recorded in the class-5 remainder account (gate.py's 27 landmarks
evaluated on the native GLBs: 27/27 PASS for both references, zero
verdict changes).

## The gate

`gate.py` builds the canonical control and both reference templates
through the full factory route **in this tree**, measures all three
with the same instrument, and compares: template-derived rows against
the template, factory-fixed rows against the control. Cross-tree
equivalence = both trees' gates PASS and the derived specs are
byte-identical across trees (the converter is a pure function; the
gate asserts determinism by converting twice).

## Physics: spring profiles (Physics Atelier adoption)

Torogao-side adoption of Physics Atelier v0.9 (Owner commission
2026-12-19; assessment of record: hatch
`~/workspace/physics-atelier-assessment-20261219/DETERMINATION.md`).
The artefact — an MMD part-physics authoring tool with no licence
text anywhere in it, treated under the estate's no-licence posture —
was read statically and never executed. Adopted, as this tree's own
copy of the vocabulary and derivation (lumen carries an equivalent
in its tree; no shared file, no cross-tree dependency):

- **The preset/profile vocabulary** (`spring_profiles.json`):
  per-part presets (arm / thigh / belly / hip, with left/right hip
  variants) — mass, both dampings, stiffness, per-axis movement and
  rotation limits — crossed with four feel profiles (soft /
  very_soft / standard / firm) applied as per-axis multiplier
  matrices with mass/damping adjustments. This tuned parameter
  vocabulary is the artefact's substance; the estate's chain
  dynamics and runtime springs are a different layer and stay.
- **The derivation** (`spring_derivation.py`): a spec's optional
  `physics` section (`foundry-physics/1` — bones, parts naming a
  preset + profile, helper-bone constructs, optional pre-existing
  bodies) derives the PMX record set: a capsule body sized from
  the bone span, its static anchor on the parent bone, a type-0
  6DOF spring joint, and the collision-group plan. A delta may
  carry the section through the converter (`physics` key, verbatim;
  absent by default). By hand: `torogao-foundry build --spec s.json
  --derive-physics --out dir`; from code:
  the crate's `spring::derive_physics`. Deterministic —
  same section, byte-identical records.
- **The helper-bone pattern**: an auxiliary bone placed by centre
  + radius, the parent bone's vertex weights repainted onto it
  with radial falloff — SDEF/QDEF vertices, excluded vertices and
  full four-slot vertices are never repainted, only the parent's
  own weight is ever taken, and mirroring flips X around a
  recorded seam and recomputes against the target side's own
  vertices.

Not adopted: the artefact's editor UI and its preview oscillator
(weaker than the estate's owned runtime springs), and the
per-vertex costume-cloth mode — REFERENCE only. Gate:
`torogao-foundry physics-gate --out build/physics-gate` — every
preset × profile combination and the geometry/collision/helper
fixtures checked against values hand-computed from the mechanism
census; the 27-landmark gate above is untouched by this adoption
(the converter's physics passthrough is inert for deltas without
a `physics` key). As of this adoption the two trees' kits diverge
by design — each engine's physics landing is its own.

## Residual

Host wiring is not part of this landing: neither engine's character
pipeline calls the kit yet (no lumen `LumenSpriteTo3D` / torogao
foundry integration) — that integration is a follow-on commission in
each tree. The kit's own route (converter → builder → instrument →
gate) is complete and gated here.
