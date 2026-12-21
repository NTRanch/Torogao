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
