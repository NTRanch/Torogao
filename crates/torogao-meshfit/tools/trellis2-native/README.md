# trellis2-native — torogao-native TRELLIS.2 runner (trellis2-native/1)

Tier B Phase 3 deliverable. `trellis2_runner.py` drives the pinned
upstream TRELLIS.2 tree (microsoft/TRELLIS.2 @ `75fbf018`, weights
manifest-verified at startup) at stage level — never `pipeline.run()` —
replicating the estate oracle graph `trellis2-blockout/1`:

estate BiRefNet matte (upstream code, estate box weights, ComfyUI
preprocess replicated) → estate crop replication → sparse structure
(seed 56) → shape SLat 512 (seed 42, 20 steps) → decoder upsample ×4 +
quantize at a pinned 1536 grid (CP-3: the upstream token-cap step-down
loop is deliberately not run) → shape SLat 1024 (seed 42, 12 steps) →
shape decode → runner-owned GLB adapter (raw decoded mesh, deterministic
attribute order).

## Fail-closed boundaries

- **nvdiffrast stub** (`stubs/nvdiffrast/`): `o_voxel.postprocess`
  imports `nvdiffrast.torch` unguarded, so the convert chain cannot be
  imported in an nvdiffrast-free environment without a stand-in. The
  runner first asserts nvdiffrast is genuinely absent, then puts this
  torogao-owned stub on its own `sys.path` (never installed anywhere)
  and verifies the imported module is the stub. Every raster entry
  point raises `NvdiffrastStubbedError` if called. `postprocess.to_glb`
  is never called; the GLB adapter is the runner's own trimesh writer.
- **Conditioning**: production runs require the gated DINOv3 intake
  (PLAN §1.3 Owner acts) plus an `intake-pin.json` of record in the
  intake directory. While those are absent the runner refuses by name
  (`conditioning_unavailable`). `--cond-fixture <file.pt>` runs the
  pipeline around precomputed cond tensors for gate purposes; such
  runs record `conditioning: "fixture"` and are never production runs.
- **Weights**: every file in `weights.toml` is size- and sha256-checked
  at startup, and the BiRefNet box weights are checked against the
  registry pin of record. Any mismatch refuses by name before GPU work.
- **Device**: runs assert the A6000 by name (`--allow-any-device` is a
  deliberate override, recorded in the run record).

## Run record

Every run writes a JSON record (`--record`): runner hash, upstream
commit, weights verification, device, conditioning mode, merged sampler
params per stage, seeds, stage timings, token counts, matte/crop
statistics, and the output census (vertices, faces, bytes, sha256).
Exit codes: 0 pass, 2 named refusal, 1 error.

## Paths

All runner defaults (weights root, `weights.toml`, TRELLIS.2 src,
BiRefNet src, BiRefNet box weights) resolve under
`~/.local/share/models/trellis2-native` (the runner's `MODEL_HOME`).
Repointed 2026-12-20 from the former
`~/.local/share/pax/trellis2-native` symlink under the estate
no-symlink ruling; the models tree is the governed home of record.
The BiRefNet box-weights default formerly pointed into `~/ComfyUI`
(removed under ruling 2026-12-20); it now resolves to
`birefnet/birefnet.safetensors` under `MODEL_HOME`, re-downloaded
from the estate HF repo `NTRanch/BiRefNet` and verified against the
registry pin of record. `--birefnet-weights` still overrides it.

## Meshfit intake (trellis-intake/1)

The runner's output enters the torogao pipeline at meshfit S0 —
through one verification, whether the run was driven or done by
hand:

- `meshfit generate --trellis2-runner <this runner> ...` — the
  code surface. The driver invokes the runner as a bounded
  subprocess and cross-checks the returned record against the
  artefacts received (see `generate::verify_run_record`).
- `meshfit trellis-intake --glb <donor.glb> --record <record.json>
  [--runner <trellis2_runner.py>] [--out <intake.json>]` — the
  hand surface, for a runner output produced outside `generate`
  (a hand run, a banked run being re-admitted). The same
  verification runs: record status and version, the pinned
  definition triple (runner hash — recomputed from the `--runner`
  file when given — weights-manifest hash, upstream commit), the
  output-size budget, and the record's output hash against the
  GLB bytes. The emitted `trellis-intake/1` document carries the
  definition, the run's provenance (conditioning, input image,
  seeds, sampler parameters — all read from the record, never
  caller-asserted), a `production` flag that is false for
  fixture-conditioned runs, and the S0 freeze record, whose
  variance note is derived from the definition hash.

A pair that does not verify is refused by name; there is no
unverified path from a TRELLIS.2 output file into the pipeline.
Plain `meshfit intake` (free-text variance note) is for
non-generator inputs only.

Output budget: the runner's production decode at the pinned
1536 HR grid measured 822,809,148 bytes (prima run, 2026-12-16);
`generate::OUTPUT_BYTES_MAX` is 2 GiB, sized to that measurement
with headroom. The ~13 MB fixture decode is not the calibration.

## Interpreter of record

The runner needs a Python with torch 2.6.0+cu124, transformers
5.24.1, cumesh, flex_gemm, o_voxel, trimesh, and **no importable
nvdiffrast** (the stub assertion refuses any environment that has
one — including the estate shim installed in the 2026-12-25
upstream-pipeline venv at `~/.local/share/trellis2/.venv`, which
therefore cannot run this runner). As of 2026-12-25 the verified
interpreter is the Phase-D environment at
`~/.local/share/pax/trellis2-phase-d-20261216/venv/bin/python`
(Python 3.12.16): startup assertions, the weights manifest, both
pins, and the import chain all verified against the models home
that day. That venv lives in a lane seat; a governed venv home
for the runner is the named follow-on. Name the interpreter via
`--trellis2-python` or `$TRELLIS2_RUNNER_PYTHON`.

## Smoke harness

`run_smoke.sh` (beside this README) chains generation → intake
end to end and asserts the intake document. Its generation step
is gated on the DINOv3 intake directory exactly as production
is; see the script's header for the gated step and what
unblocks it.
