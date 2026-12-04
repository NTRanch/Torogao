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
- Settings are pinned by the class presets in `presets/` — the estate's
  first cloth preset (`preset-torogao-cloth-flag-ch1.json`) and the
  Night School D-1 FLIP preset of record
  (`preset-torogao-flip-viscous-ch1.json`, carried over unchanged).

## Code surface (surgical, scriptable)

```sh
python3 sim2freeze.py run cloth --workdir DIR \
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
- `sim2freeze.py` — host CLI: orchestration, samples→clip conversion,
  freeze/validate/eval gates, twin + control reporting.
- `presets/` — pinned solver settings per class.
- `test-rig.json` — the test rig the bakes are sampled onto.
