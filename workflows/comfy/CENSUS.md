# M1 registry census — 2026-11-29

Built from `~/workspace/comfyui-nsfw-torogao-20261129/M0-RESULTS.md`
(live evidence), not from DESIGN §1 — per the DESIGN amendment
(2026-11-29 15:02 PT), §(c). Every route, caller family, and node
pack M0 found is dispositioned here; the registry seed set is
DESIGN §2.2's.

## Routes

| Route | Disposition at M1 |
|---|---|
| R-1 Qwen instruction edit | **Registered** as `qwen-edit/1` (faithful graph + turbo variant captured from `edit-local.py`; omni has no binding — refused by construction and by lint). |
| R-2 wai img2img nudge | **Registered** as `wai-img2img-nudge/1` (labelled nudge-only). |
| R-3 Manga panel generation | **Registered** as `wai-manga-panel/1` (txt2img graph + img2img/ipadapter variants captured from `generate_panels.py` with verbatim proof-SPEC gen blocks). |
| R-4 TRELLIS.2 image→3D | **Registered** as `trellis2-blockout/1` (graph captured by executing `build_submit.py` against its source-derived SaveGLB schema; see that workflow's capture note). |
| R-5 Ad-hoc lane generations | **Censused, unregistered.** The historical direct callers M0 found (F-2: keeper-art lanes, art-canon, school-trial, audit-tg-d976, bench-examples, desperado worktrees, and the asset factory's `wf_sdxl` below) are none of them live; their retirement is step M7, after every legitimate caller is re-pointed. The D-675 trial graphs — the one R-5 family with surviving workflow JSON — are registered as evidence-class entries (`trials-20261103/*`, frozen, not for production submission). |
| R-6 Asset-factory Wan2.2 I2V | **Censused; registration deferred to M8 by the DESIGN amendment.** Its four weights are pinned in `REGISTRY.toml` (`[[pinned_artefact]]`, hashes from the amendment). Until M8, `af.py` remains a named tenant of :8191. |

## The asset-factory family (`af.py`, sha256 f979a0a2…)

M0 finding F-4. Four ComfyUI builders live in the factory driver;
the M1 census dispositions each:

- `wf_wan_i2v(...)` — route R-6 (above).
- `wf_ace(...)` — ACE-Step audio (TextEncodeAceStepAudio1.5 →
  SaveAudio; binds `acestep_v1.5_turbo.safetensors`, the ACE
  qwen text encoders, `ace_1.5_vae.safetensors` — the `ace` group
  of `extra_model_paths.yaml`). Dispositioned with the
  asset-factory family per the DESIGN amendment: an audio route
  on the same `/prompt` path, censused here, **not registered** —
  it is not one of the DESIGN §2.2 seed workflows, and no M1 act
  re-points it.
- `wf_sdxl(...)` — SDXL stills builder (CheckpointLoaderSimple +
  optional basic-IPAdapter branch). Censused, unregistered at M1
  (not in the §2.2 seed set); a named tenant of :8191 like R-6.
- `wf_trellis(...)` — a second, textured TRELLIS.2 graph family
  (adds Trellis2TextureStage/PaintMesh over the blockout shape
  chain; SaveGLB directly from the painted mesh). Censused,
  unregistered: the estate now has **two** TRELLIS graph families
  of record — this one and `trellis2-blockout/1`. Consolidation
  is a later step's question (M6 owns the TRELLIS route), not
  M1's.

## Node packs (clone `~/ComfyUI/custom_nodes/`)

| Pack | Disposition |
|---|---|
| `ComfyUI_IPAdapter_plus` @ a0f451a (GPL-3.0) | **Pinned** (manifest SHA-256 in `REGISTRY.toml`); declared by `wai-manga-panel` and `trials-20261103`. |
| `comfyui_controlnet_aux` @ a587a4c (Apache-2.0) | **Pinned**; declared by `trials-20261103` (DWPreprocessor). |
| `snapref` (M0 finding F-1) | **Censused, NOT pinned into any workflow.** Present in the clone (landed 2026-11-09, 3 files, manifest hash recorded in `REGISTRY.toml`), no registered graph uses its nodes, and its node types are not on the registry allowlist — a graph needing it refuses at lint until a registration dispositions it. |

## Other census notes

- `extra_model_paths.yaml` on the box carries **five** groups
  (strobe, wan, upscale, conditioning, ace) — M0 correction to
  DESIGN §1.1's three.
- The meshfit crate's own workflow asset
  (`crates/torogao-meshfit/tools/workflows/trellis2_image_to_glb.
  workflow.json`, on the meshfit branch) is a hand-authored
  abstraction whose notes mark its node wiring UNVERIFIED
  against the live template. The registry's `trellis2-blockout/1`
  — captured from the driver that actually produced the blockout
  GLB — is the definition of record; reconciling the meshfit
  asset with it is M6's work. M1 does not touch that crate.
- No instance was started, no route was re-pointed, and nothing
  was deleted by M1. The blockout lane's :8188 clone route is
  untouched.

## Addendum 2026-12-03 — torogao-ben3 pack (BEN3 integration)

| Pack | Disposition |
|---|---|
| `torogao-ben3` (estate pack, in-tree) | **Pinned** (manifest SHA-256 `91df2eed5a644f39bb9c2a07174df7ca4c12125259fa4c06ccab01d162208238` in `REGISTRY.toml`); source of record `workflows/comfy/packs/torogao-ben3/` (4 files: `__init__.py`, `nodes.py`, `ben3.py`, `README.md`), symlinked into the clone's `custom_nodes`. Vendored `ben3.py` byte-identical to PramaLLC/BEN3 @ `7b3e49e2`; `nodes.py` carries the estate transformers-5.x key-layout shim. Declared by `trellis2-blockout` from version 2 (BEN3 background removal, BiRefNet retained as the v1 fallback variant). Adoption record: `~/workspace/ben3-spike-20261203/ADOPTION-RECORD.md`. |

**Workflow mint (same date):** `trellis2-blockout/2` — graph `0e63de8e...` captured from the updated driver of record (`build_submit.py` c1753019...; nodes 2/3 emit the BEN3 pair, all other registered graphs reproduced byte-identical in the same capture). The v1 graph is retained verbatim as `trellis2-blockout/variants/birefnet.json` (hash `546a36f5...`, the fallback). `workflow.toml` declares `ben3.pth` as the `background_removal` artefact (sha256 `9cdac727...`) and `birefnet.safetensors` as `background_removal_fallback`; `nodes.toml` pins the pack; the two node types are allowlisted with provider `torogao-ben3`.
