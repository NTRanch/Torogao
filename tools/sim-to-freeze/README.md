# sim-to-freeze — deterministic simulation bakes, frozen into motion clips

Lane R3 of the Full Incorporation programme (2026-12-04). This tool
closes the sim fraction: a Blender cloth or Mantaflow FLIP simulation
is baked, sampled onto a small test rig, and **frozen** into a
`torogao-motion-clip/2` document. The frozen clip — never the solver —
is what a consumer replays.

## The law

- Sim output enters the estate **only** through the freeze: the clip
  source document is frozen by `motion-clip-check --freeze`
  (torogao-format) and admitted by its freeze SHA-256.
- Replay is `motion-clip-eval` over the frozen document alone. It is a
  pure document reader: no Blender, no solver, no cache. If a replay
  ever needs the sim, the pipeline has been bypassed.
- Settings are pinned by the class presets in `presets/`, which the
  scene builder now reads (Lane F2, 2026-12-06) — the cloth preset
  (`preset-torogao-cloth-flag-ch1.json`) and the
  Night School D-1 FLIP preset of record
  (`preset-torogao-flip-viscous-ch1.json`, carried over unchanged;
  the builder applies its values at the R3 test scale, resolution 32).
  ~~the estate's first cloth preset~~ **Correction (2026-12-06, Lane
  F2, rule 13): in c439c59d the cloth preset file was 0 bytes and the
  settings lived hardcoded in `sim_scenes.py`, so the "first cloth
  preset" claim was false as landed. F2 fills the preset with the
  pipeline's own values and makes the builder read both presets; the
  claim stands only from the F2 commit.**
- Cloth bake halts the solver explicitly (Lane F2, cure of trial
  remainder R2): `ptcache.bake_all` runs the point cache to
  completion and `point_cache.is_baked` is asserted before any
  sampling; sampling reads only the baked cache. (FLIP already
  baked data + mesh before sampling in c439c59d.)
- Cloth-form fixture clips whose samplers record surface markers
  (the seat garment/hair trial fixtures) also carry the format's
  `surface` residual layer (cure lane, 2026-12-07): the sampled
  marker chain (top -> mid -> tip) with a per-frame residual
  vector per point, computed in `convert` against the reference
  chain FK. Replay stays a pure document read — the evaluator
  emits the residuals beside the channels — and FK + residual
  reproduces the sampled marker positions to float precision,
  where the joint track alone reconstructs them to at most
  2.01 mm (garment) / 57.9 mm (hair). Stock cloth/flip samples
  record no markers, so stock clips carry no layer and their
  freeze hashes are unchanged.

## Code surface (surgical, scriptable)

```sh
torogao-sim2freeze run cloth --workdir DIR \
  --checker  <path>/motion-clip-check \
  --evaluator <path>/motion-clip-eval \
  --scene-py <path>/sim_scenes.py --rig <path>/test-rig.json \
  [--runs 2] [--perturb]
```

`run` builds the scene, bakes it `--runs` times from clean state,
converts each bake to a clip source, freezes and validates each, and
writes `out/<class>-report.json` with: per-run freeze hashes, the
twin-run verdict (byte-identical samples, equal freeze hashes, max
per-frame delta, first divergent frame), the perturb control
(`--perturb`: one sim parameter changed — bending stiffness for
cloth, viscosity for FLIP — must change the freeze hash), and the
replay control (eval digest stable across repeated reads).

Exit code is non-zero unless every gate in the report passes.

## Human surface (by hand, in Blender)

1. Open `scenes/sim2freeze-cloth-flag.blend` or
   `scenes/sim2freeze-flip-buoy.blend` in the official Blender 5.3.0
   build (the pin for IK/rigging-class work; never the PATH build).
2. Cloth: step the timeline (or Bake in the cloth modifier's cache
   panel). FLIP: Bake Data, then Bake Mesh, in the domain's Fluid
   cache panel.
3. Run `sim_scenes.py` from Blender's Scripting workspace with the
   arguments `-- bake cloth|flip <workdir>` to regenerate the samples
   JSON by hand, then freeze it with the CLI stages above.

The scenes are small and named after what they prove: a pinned flag
sheet swinging under tilted gravity (cloth), and a buoy riding a
viscous FLIP pool (fluid). The test rig is `test-rig.json`; the clip's
rig pin is that file's SHA-256.

## Determinism

Twin-run byte-identity is the gate, per class, over the full 61-frame
range (frames 0–60 at 24 fps) — deliberately past frame 48, the
Night School Plan 06 late-slump divergence point. The lane record
(`LANE-R3-SIM-TO-FREEZE.md` in the programme tree) carries the
measured verdict per class and, where a class diverges, the cure or
the bound with its evidence.

## Files

- `sim_scenes.py` — Blender-side scene builders + bakers (runs inside
  Blender; official build only).
- `torogao-sim2freeze` — host CLI (Rust, crate
  `crates/torogao-sim2freeze`): orchestration, samples→clip
  conversion, freeze/validate/eval gates, twin + control
  reporting. Port of the former `sim2freeze.py`, removed
  after its differential gates against the Python original
  passed (KC3 lane, 2026-12-28).
- `presets/` — pinned solver settings per class.
- `test-rig.json` — the test rig the bakes are sampled onto.
