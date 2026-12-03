# torogao-ben3 — BEN3 background-removal node pack

Estate ComfyUI node pack (torogao). Adopted 2026-12-03 under the
Owner's adoption ruling (08:39 PT) and per-instance dependency
go-ahead (08:41 PT). Adoption record of record:
`~/workspace/ben3-spike-20261203/ADOPTION-RECORD.md` (licence gate
§1, caller census §2, integration §5); spike measurements in
`~/workspace/ben3-spike-20261203/RECORD.md`.

## Nodes

| class_type | inputs | outputs |
|---|---|---|
| `LoadBEN3Model` | `bg_removal_name` (`.pth` files in `models/background_removal`) | `BEN3_MODEL` |
| `BEN3RemoveBackground` | `ben3_model`, `image` | `MASK` |

The pair mirrors the ComfyUI core background-removal interface
(`LoadBackgroundRemovalModel` / `RemoveBackground`, whose only
output is the MASK), so registered graphs swap the pair without
rewiring downstream consumers (`ImageCropToMask`, `MaskPreview`).

## Contents and provenance

- `nodes.py` — estate node code (this pack).
- `ben3.py` — **vendored upstream module, byte-identical** to
  PramaLLC/BEN3 at HF revision
  `7b3e49e2b12e5ea3fc18ca52a410dc9fe3e9f538`:
  sha256 `a59ae9e429558212fb77e44c691b3c6b7d2385c1efc1b27fc4ee7e5271a1c469`.
  It defines the DINOv3 ViT-B/16 + DPT hypothesis generator and
  loads its checkpoint with `weights_only=True`.
- Checkpoint (not in git): `~/ComfyUI/models/background_removal/ben3.pth`,
  464,534,494 bytes, sha256
  `9cdac727cb8df75158fc996af8c311b5f61590e638710b6b8af3c6eee4f90e97`
  — the pin of record, also declared as a hashed artefact in
  `trellis2-blockout/workflow.toml`.

## transformers 5.x key-layout shim

The ComfyUI venv's transformers (5.20.2) nests the DINOv3 encoder
one level deeper than the checkpoint's saved layout: the model
expects `encoder.model.layer.*`, `ben3.pth` carries
`encoder.layer.*`, and BEN3's strict load therefore refuses the
checkpoint. `nodes.py` carries an estate-code shim for exactly
this: `LoadBEN3Model.load` wraps the `BEN3(...)` construction so
the dict `torch.load` returns has those keys renamed for the
duration of the construction. The vendored module and the
checkpoint stay byte-identical; with the rename the key sets
match exactly (0 missing, 0 unexpected). Proven by the
integration regression in ADOPTION-RECORD.md section 5.

## Licence

BEN3 code + generator: MIT per the HF card ("subject to
applicable third-party licensing terms"; no LICENSE file in the
upstream repo, the card statement is the evidence of record). The
checkpoint embeds Meta's DINOv3 encoder weights, so the DINOv3
License rides with it: it permits this estate use (inference in
the asset pipeline); its distribution conditions are watch items
recorded in ADOPTION-RECORD.md §1 — in particular, **if a product
ever bundles the checkpoint itself**, distribution must be under
the DINOv3 Agreement with a copy attached and "Built with DINOv3"
prominently displayed. Inference only — the training data is
proprietary and not included; never train on this artefact.

## Install

The pack's source of record is this directory in the torogao
tree. Installation is a symlink:

```
ln -s ~/.GH/NTRanch/torogao/workflows/comfy/packs/torogao-ben3 \
      ~/ComfyUI/custom_nodes/torogao-ben3
```

## Registry manifest

The pack's `manifest_sha256` (REGISTRY.toml census, pinned per
workflow in `nodes.toml`) is the SHA-256 of the registry
canonicalisation (`json-sort-keys-compact-utf8-v1`) of the map
`{relative_path: sha256}` over the pack's files (`__init__.py`,
`nodes.py`, `ben3.py`, `README.md`). Recompute after any pack
edit and update the census + pins in the same act, or the
registry lint refuses (`pack_pin_mismatch`).
