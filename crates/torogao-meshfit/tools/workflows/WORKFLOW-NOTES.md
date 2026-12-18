# TRELLIS.2 generation workflow — provenance and status

Asset: `trellis2_image_to_glb.workflow.json`, version
`trellis2-image-to-glb/3` (constant in `src/generate.rs`; the
driver records the asset's SHA-256 in every generation record).
v3 pinned 2026-11-29 by the Umbra RRS lane (first live
exercise; see the live-verification section below): the v2
graph's eight invented mega-node class types were diffed
against primo's ComfyUI 0.42.0 `/object_info` and the shipped
template and replaced with the native node wiring. v2 asset
sha256 `e6f650212fa9c332c7cb2c22c41555bbecb964e081c03859e1cdd17453651a7b`;
v3 asset sha256 `924d92de6e8c467aa35aadcbc82f3eb89d268643d61841986358869e5b0ed6f1`.
**v4 (2026-12-03, BEN3 integration):** the background-removal
pair is swapped from BiRefNet (`LoadBackgroundRemovalModel` /
`RemoveBackground` over `birefnet.safetensors`) to BEN3
(`LoadBEN3Model` / `BEN3RemoveBackground` over `ben3.pth`,
torogao-ben3 pack) — the same swap as the registry's
`trellis2-blockout/2`, riding on that integration's staged
regression, twin-run determinism, fallback regression, and
end-to-end smoke gates (`~/workspace/ben3-spike-20261203/ADOPTION-RECORD.md`
section 5). Stage shape, seeds, and the placeholder contract are
unchanged. v4 asset sha256 `7d40f149a433c389167daf0ae8789620a95c06b9091591d02ff84788928244da`.
v3 remains the version of record for generations run before
this swap; the BiRefNet fallback lives on as the registry's
`trellis2-blockout` variant `variants/birefnet.json`.
**Landed in-tree 2026-11-30** on branch `pax/trellis-graph-v3-20261130` (local commit only; merge is the Owner's act) and re-verified live the same day — see the landing note at the end of the live-verification section.

**Ownership (Owner ruling, Matt, 2026-11-29 14:05 PT).** Any
workflow handled by ComfyUI for NSFW media is handled by
torogao. For the mesh pipeline that means: this graph is the
definition of record, it lives in the torogao tree under
`crates/torogao-meshfit/tools/workflows/`, the crate's driver
(`src/generate.rs`) is the only invocation path, and outputs
go straight to S0 intake (freeze + hash). ComfyUI is an
execution engine underneath, nothing more. There is no ad-hoc
ComfyUI path around this.

**Proven stage shape.** The stage chain and its parameters
mirror the blockout proof lane's executed run on primo
(2026-11-29, ComfyUI 0.42.0, A6000; record:
`~/workspace/img2-3d-blockout-proof-20261129/RECORD.md`), which
produced `lana_blockout_00001_.glb` from Lana's locked
full-body panel:

LoadImage (the character's *locked* design view — identity
lock governs; the pipeline never improvises a design view) →
BiRefNet background removal → ImageCropToMask (1024², pad 1.0)
→ Trellis2Conditioning → structure KSampler (12 steps, seed
56) → structure VAE decode @32 → shape KSampler (20 steps,
seed 42) → upsample to 1536 → shape refine KSampler (12 steps)
→ shape VAE decode → GLB save. Shape only — no texture stage
(a blockout is geometry). TRELLIS.2 code + weights are MIT;
ComfyUI's native implementation is what runs (upstream's
pipeline carries a non-commercial `nvdiffrast` dependency —
the licence trap is in the upstream repo, not the model, and
not in this route).

**Live-verification status: stage shape PROVEN, node wiring
UNVERIFIED.** The blockout record names stages functionally;
the exact `class_type` strings and input wiring in this asset
were transcribed at build time while primo (where ComfyUI's
shipped TRELLIS.2 workflow template — the proven run's own
source — lives) was unreachable. First live exercise diffs
every class name and wire against that shipped template and
pins the correction as graph v3 if needed — the driver, the
placeholder contract, and the freeze path do not change. A
server refusal of the graph is a recorded generation failure
(`node_errors` surface verbatim in the driver's error), never
a silent fallback to another workflow.

**Live verification — EXECUTED 2026-11-29 (Umbra RRS lane,
working clone). LANDED in-tree 2026-11-30.** Diff sources: primo
ComfyUI 0.42.0 `/object_info` (1,099 node types) and the
shipped template
`comfyui_workflow_templates_json/templates/3d_pixal3d_trellis2_image_to_model.json`
(its TRELLIS.2 branch), cross-checked against the
asset-factory lane's executed `wf_trellis` API graph. Result:
all eight v2 mega-node class types (`BiRefNetRMBG`,
`Trellis2StructureKSampler`, `Trellis2StructureVAEDecode`,
`Trellis2ShapeKSampler`, `Trellis2Upsample`,
`Trellis2ShapeKSamplerRefine`, `Trellis2ShapeVAEDecode`,
`Trellis2SaveGLB`) are ABSENT from the server — v2 could
never have run. Graph v3 expresses the identical stage shape
with the native wiring: LoadImage →
LoadBackgroundRemovalModel (`birefnet.safetensors`) →
RemoveBackground → ImageCropToMask (1024², pad_factor 1.0 —
the proven value of record; the shipped template's widget
reads 1.1) → Trellis2Conditioning (CLIPVisionLoader
`dino_v3_vit_l.safetensors`, the server enum's name) →
structure KSampler (12 steps, seed placeholder; model chain
UNETLoader `trellis_2_bf16.safetensors` → CFGOverride
(1, 0.667, 1) → RescaleCFG 0.7 → ModelSamplingSD3 shift 5) →
VaeDecodeStructureTrellis2 (resolution "32", shape VAE) →
Trellis2ShapeStage → shape KSampler (20 steps, seed
placeholder; model chain CFGOverride (1, 0.769, 1) →
RescaleCFG 0.5) → Trellis2UpsampleStage (1536) → refine
KSampler (12 steps, seed placeholder, scheduler `simple`) →
VaeDecodeShapeTrellis → SaveGLB (filename_prefix
placeholder). Shape only, no texture stage, exactly one GLB
output (the template's structure-voxel save is excluded so
the driver's first-.glb rule cannot fetch the wrong mesh).
The Pixal3D switch branches in the template are wired
directly to the TRELLIS.2 side. This correction is recorded
in the Umbra run record. **Landing note (2026-11-30):** the
pipeline lane has now landed this asset in-tree on branch
`pax/trellis-graph-v3-20261130` (local commit only; merge is
the Owner's act) and re-ran the live exercise from the landed
tree: the v3-pinned driver generated a donor GLB end-to-end
through primo's ComfyUI 0.42.0, and the same invocation with
the v2 asset fails against the same server
(`missing_node_type`, HTTP 400). Landing record:
`~/workspace/trellis-graph-v3-20261130/RECORD.md`.

**Determinism.** Seeds are request parameters, recorded in
the run manifest; the proven run's values (structure 56,
shape 42) are the defaults of record. TRELLIS.2's GPU kernels
are not bit-deterministic (design §3): the generator is a
proposer (D-106) — its output is frozen and hashed at S0, and
everything downstream of the freeze is byte-reproducible
(M5). Per-generator-version variance (repeat-run Chamfer) is
measured once and recorded in the freeze record's variance
note.


---

**Phase 4 re-point (2026-11-30, Tier B).** The embedded asset
`trellis2_image_to_glb.workflow.json` is **deleted** and the
crate's driver no longer speaks to ComfyUI: `generate.rs` now
drives the torogao-native runner
(`tools/trellis2-native/trellis2_runner.py`, definition
`trellis2-native/1`) as a bounded subprocess, and the
generation record pins (runner SHA-256 + weights-manifest
SHA-256 + upstream TRELLIS.2 commit) instead of this asset's
hash. `--comfy` refuses with a pointer to `--trellis2-runner`.
This file remains as the provenance record of the retired
asset and of the oracle graph `trellis2-blockout/1` whose
stage shape the runner replicates; the registry graph of
record itself lives in `workflows/comfy/trellis2-blockout/`
and is untouched. Record: `~/workspace/trellis-tierb-20261130/PHASE-4-RECORD.md`.
