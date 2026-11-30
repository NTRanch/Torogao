# TRELLIS.2 generation workflow — provenance and status

Asset: `trellis2_image_to_glb.workflow.json`, version
`trellis2-image-to-glb/2` (constant in `src/generate.rs`; the
driver records the asset's SHA-256 in every generation record).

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

**Determinism.** Seeds are request parameters, recorded in
the run manifest; the proven run's values (structure 56,
shape 42) are the defaults of record. TRELLIS.2's GPU kernels
are not bit-deterministic (design §3): the generator is a
proposer (D-106) — its output is frozen and hashed at S0, and
everything downstream of the freeze is byte-reproducible
(M5). Per-generator-version variance (repeat-run Chamfer) is
measured once and recorded in the freeze record's variance
note.
