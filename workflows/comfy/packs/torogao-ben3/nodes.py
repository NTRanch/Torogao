"""torogao-ben3 - ComfyUI node pack: BEN3 background removal.

Estate pack (torogao). Source of record:
  torogao/workflows/comfy/packs/torogao-ben3/
Installed into ~/ComfyUI/custom_nodes/torogao-ben3 (symlink).

The two nodes mirror the ComfyUI core background-removal interface
(comfy_extras/nodes_bg_removal.py) so a registered graph swaps the
loader/remover pair without rewiring downstream consumers:

  LoadBEN3Model(bg_removal_name) -> BEN3_MODEL
  BEN3RemoveBackground(ben3_model, image) -> MASK

The model definition is the vendored upstream module ben3.py beside
this file (PramaLLC/BEN3, HF revision
7b3e49e2b12e5ea3fc18ca52a410dc9fe3e9f538, sha256
a59ae9e429558212fb77e44c691b3c6b7d2385c1efc1b27fc4ee7e5271a1c469),
byte-identical to the release. BEN3.__init__ loads the checkpoint
with weights_only=True (upstream code). The inference entry is
BEN3.inference - the exact path the 2026-12-03 spike measured
(see ~/workspace/ben3-spike-20261203/ADOPTION-RECORD.md).

transformers 5.x key-layout shim (estate code, this file only):
the installed transformers (5.20.2 in the ComfyUI venv) nests the
DINOv3 encoder one level deeper than the layout the checkpoint was
saved with - the model expects encoder.model.layer.* while
ben3.pth carries encoder.layer.* - so BEN3's strict load refuses
the checkpoint (0 keys match the encoder block). LoadBEN3Model.load
wraps the BEN3(...) construction in _dinov3_key_shim, which renames
exactly those keys on the dict torch.load returns, for the duration
of the construction only. The vendored module and the checkpoint
stay byte-identical; with the rename the key sets match exactly
(0 missing, 0 unexpected - proven in isolation 2026-12-03 and by
the integration regression, ADOPTION-RECORD.md section 5).
"""

import contextlib
import importlib.util
from pathlib import Path

import numpy as np
import torch
from PIL import Image

import comfy.model_management as model_management
import folder_paths

_PACK_DIR = Path(__file__).resolve().parent


def _load_ben3_module():
    spec = importlib.util.spec_from_file_location(
        "torogao_ben3_vendored", _PACK_DIR / "ben3.py"
    )
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


BEN3 = _load_ben3_module().BEN3


def _rename_dinov3_encoder_keys(state_dict):
    """Rename encoder.layer.* -> encoder.model.layer.* (see the
    module docstring). Keys already in the new layout do not start
    with the old prefix, so the rename is a no-op for them."""
    if not isinstance(state_dict, dict):
        return state_dict
    renamed = {}
    for key, value in state_dict.items():
        if isinstance(key, str) and key.startswith("encoder.layer."):
            key = "encoder.model.layer." + key[len("encoder.layer."):]
        renamed[key] = value
    return renamed


@contextlib.contextmanager
def _dinov3_key_shim():
    """Scope the key rename to one BEN3 construction: BEN3.__init__
    loads its checkpoint via torch.load, so patch the attribute for
    the duration of the call and restore it afterwards."""
    real_load = torch.load

    def shimmed_load(*args, **kwargs):
        return _rename_dinov3_encoder_keys(real_load(*args, **kwargs))

    torch.load = shimmed_load
    try:
        yield
    finally:
        torch.load = real_load


class LoadBEN3Model:
    """Load a BEN3 checkpoint (.pth) from the background_removal
    model folder. Mirrors core LoadBackgroundRemovalModel."""

    @classmethod
    def INPUT_TYPES(cls):
        files = folder_paths.get_filename_list("background_removal")
        return {
            "required": {
                "bg_removal_name": (
                    sorted(f for f in files if f.endswith(".pth")),
                )
            }
        }

    RETURN_TYPES = ("BEN3_MODEL",)
    RETURN_NAMES = ("ben3_model",)
    FUNCTION = "load"
    CATEGORY = "model/loaders"

    def load(self, bg_removal_name):
        path = folder_paths.get_full_path_or_raise(
            "background_removal", bg_removal_name
        )
        device = model_management.get_torch_device()
        with _dinov3_key_shim():
            model = BEN3(path, device=str(device))
        return (model,)


class BEN3RemoveBackground:
    """Foreground mask from a BEN3 model. Mirrors core
    RemoveBackground: the MASK is the only output."""

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "ben3_model": ("BEN3_MODEL",),
                "image": ("IMAGE",),
            }
        }

    RETURN_TYPES = ("MASK",)
    RETURN_NAMES = ("mask",)
    FUNCTION = "remove"
    CATEGORY = "image/background removal"

    def remove(self, ben3_model, image):
        masks = []
        for i in range(image.shape[0]):
            frame = (
                (image[i].detach().cpu().numpy() * 255.0)
                .round()
                .clip(0, 255)
                .astype(np.uint8)
            )
            pil = Image.fromarray(frame, mode="RGB")
            with torch.inference_mode():
                _, mask_pil = ben3_model.inference(pil)
                masks.append(np.asarray(mask_pil).astype(np.float32) / 255.0)
        return (torch.from_numpy(np.stack(masks, axis=0)),)


NODE_CLASS_MAPPINGS = {
    "LoadBEN3Model": LoadBEN3Model,
    "BEN3RemoveBackground": BEN3RemoveBackground,
}

NODE_DISPLAY_NAME_MAPPINGS = {
    "LoadBEN3Model": "Load BEN3 Model",
    "BEN3RemoveBackground": "Remove Background (BEN3)",
}
