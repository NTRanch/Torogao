#!/usr/bin/env python3
"""trellis2_runner.py — torogao-native TRELLIS.2 shape-only runner.

Contract: trellis2-native/1 (TRELLIS Tier B, Phase 3). Drives the pinned
upstream TRELLIS.2 tree (microsoft/TRELLIS.2 @ 75fbf018) at stage level —
never ``pipeline.run()`` — replicating the estate oracle graph
``trellis2-blockout/1`` stage for stage:

  estate matte (BiRefNet, upstream code + estate box weights, ComfyUI's
  preprocess replicated) -> estate crop replication -> sparse structure
  (seed 56) -> shape SLat LR 512 (seed 42, 20 steps) -> decoder upsample
  x4 + quantize at a pinned 1536 HR grid (CP-3: no token-cap loop) ->
  shape SLat HR 1024 (seed 42, 12 steps) -> shape decode -> runner-owned
  GLB adapter (raw decoded mesh; ``o_voxel.postprocess.to_glb`` is never
  called — it is unreachable behind the fail-closed nvdiffrast stub).

Startup assertions (any failure refuses by name before GPU work):
  * weights.toml — every manifest file present, size and sha256 match;
  * the BiRefNet box weights match the registry pin of record;
  * nvdiffrast is absent from the environment, then the torogao stub is
    on sys.path and verifiably the module that got imported;
  * the CUDA device is the A6000 (unless --allow-any-device);
  * conditioning: gated DINOv3 weights (with a pin of record) or an
    explicit --cond-fixture. There is no silent substitute: while the
    gated intake is absent, production runs refuse by name.

Exit codes: 0 success, 2 named refusal, 1 other error. A JSON run record
(--record) is written in every case once arguments are parsed.
"""

import argparse
import hashlib
import importlib.util
import json
import os
import subprocess
import sys
import time
import traceback

import numpy as np
import torch
import torch.nn.functional as F
from PIL import Image

RUNNER_ID = "trellis2-native/1"

# Registry pin of record: workflows/comfy/trellis2-blockout/workflow.toml
# [[artefacts]] role = "background_removal".
BIREFNET_WEIGHTS_SHA256 = "9ab37426bf4de0567af6b5d21b16151357149139362e6e8992021b8ce356a154"
BIREFNET_WEIGHTS_BYTES = 444473596

HOME = os.path.expanduser("~")
LANE_HOME = os.path.join(HOME, ".local", "share", "pax", "trellis2-native")
DEFAULT_WEIGHTS_ROOT = os.path.join(LANE_HOME, "weights")
DEFAULT_MANIFEST = os.path.join(LANE_HOME, "weights.toml")
DEFAULT_TRELLIS2_SRC = os.path.join(LANE_HOME, "src", "trellis2")
DEFAULT_BIREFNET_SRC = os.path.join(LANE_HOME, "src", "BiRefNet")
DEFAULT_BIREFNET_WEIGHTS = os.path.join(
    HOME, "ComfyUI", "models", "background_removal", "birefnet.safetensors"
)

# Estate sampler overrides over weights/trellis2-4b/pipeline.json params
# (Phase 1 CP-2 translation table; graph trellis2-blockout/1 of record).
SS_OVERRIDES = {"guidance_interval": [0.75, 1.0]}
SHAPE_LR_OVERRIDES = {"steps": 20, "guidance_interval": [0.5, 1.0]}
SHAPE_HR_OVERRIDES = {"guidance_interval": [0.5, 1.0]}
SS_RESOLUTION = 32
LR_RESOLUTION = 512
HR_RESOLUTION = 1536  # CP-3 pin: fixed; the upstream token-cap loop is not run.
DEFAULT_SEEDS = {"seed_ss": 56, "seed_shape_lr": 42, "seed_shape_hr": 42}

# Shape-path models only (texture models are out of Tier B scope).
MODEL_PREFIXES = {
    "sparse_structure_flow_model": "trellis2-4b/ckpts/ss_flow_img_dit_1_3B_64_bf16",
    "sparse_structure_decoder": "trellis-image-large/ckpts/ss_dec_conv3d_16l8_fp16",
    "shape_slat_decoder": "trellis2-4b/ckpts/shape_dec_next_dc_f16c32_fp16",
    "shape_slat_flow_model_512": "trellis2-4b/ckpts/slat_flow_img2shape_dit_1_3B_512_bf16",
    "shape_slat_flow_model_1024": "trellis2-4b/ckpts/slat_flow_img2shape_dit_1_3B_1024_bf16",
}


class RunnerRefusal(Exception):
    """A named, fail-closed refusal. ``name`` is the machine-stable id."""

    def __init__(self, name, detail):
        super().__init__("%s: %s" % (name, detail))
        self.name = name
        self.detail = detail


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(8 * 1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def verify_weights(manifest_path, weights_root):
    """Every file in weights.toml present, size- and hash-exact."""
    import tomllib

    with open(manifest_path, "rb") as f:
        manifest = tomllib.load(f)
    entries = manifest.get("file", [])
    checked = 0
    for entry in entries:
        rel = entry["path"]
        path = os.path.join(weights_root, rel)
        if not os.path.isfile(path):
            raise RunnerRefusal(
                "weights_verification", "manifest file missing: %s" % rel
            )
        size = os.path.getsize(path)
        if size != entry["bytes"]:
            raise RunnerRefusal(
                "weights_verification",
                "size mismatch for %s: %d != %d" % (rel, size, entry["bytes"]),
            )
        digest = sha256_file(path)
        if digest != entry["sha256"]:
            raise RunnerRefusal(
                "weights_verification",
                "sha256 mismatch for %s: %s != %s" % (rel, digest, entry["sha256"]),
            )
        checked += 1
    return {"manifest": manifest_path, "manifest_sha256": sha256_file(manifest_path),
            "files_checked": checked}


def verify_birefnet_pin(weights_path):
    if not os.path.isfile(weights_path):
        raise RunnerRefusal("birefnet_pin", "box weights missing: %s" % weights_path)
    size = os.path.getsize(weights_path)
    if size != BIREFNET_WEIGHTS_BYTES:
        raise RunnerRefusal(
            "birefnet_pin", "size mismatch: %d != %d" % (size, BIREFNET_WEIGHTS_BYTES)
        )
    digest = sha256_file(weights_path)
    if digest != BIREFNET_WEIGHTS_SHA256:
        raise RunnerRefusal("birefnet_pin", "sha256 mismatch: %s" % digest)
    return {"path": weights_path, "sha256": digest, "bytes": size}


def bootstrap_stub(runner_dir):
    """Fail-closed nvdiffrast handling.

    1. nvdiffrast must be genuinely absent from the environment (the
       runner's stub dir is not yet on sys.path at this point).
    2. The runner's own stub dir is prepended to sys.path and the
       imported module is verified to be the torogao stub.
    """
    spec = importlib.util.find_spec("nvdiffrast")
    if spec is not None:
        raise RunnerRefusal(
            "nvdiffrast_present",
            "a real nvdiffrast is importable at %s; the trellis2-native "
            "environment must not have it (CP-6)" % (spec.origin,),
        )
    stub_dir = os.path.join(runner_dir, "stubs")
    sys.path.insert(0, stub_dir)
    import nvdiffrast
    import nvdiffrast.torch as dr

    if getattr(nvdiffrast, "__torogao_stub__", False) is not True:
        raise RunnerRefusal("nvdiffrast_stub", "imported nvdiffrast is not the torogao stub")
    if getattr(dr, "__torogao_stub__", False) is not True:
        raise RunnerRefusal("nvdiffrast_stub", "imported nvdiffrast.torch is not the torogao stub")
    dr_file = os.path.realpath(dr.__file__)
    if not dr_file.startswith(os.path.realpath(stub_dir) + os.sep):
        raise RunnerRefusal(
            "nvdiffrast_stub", "nvdiffrast.torch resolved outside the runner stub dir: %s" % dr_file
        )
    return {"stub_dir": stub_dir, "nvdiffrast_torch_file": dr_file}


def assert_device(allow_any):
    if not torch.cuda.is_available():
        raise RunnerRefusal("device", "CUDA is not available")
    name = torch.cuda.get_device_name(0)
    if not allow_any and "A6000" not in name:
        raise RunnerRefusal(
            "device",
            "refusing to run on '%s': the trellis2-native seat is the A6000 "
            "(pass --allow-any-device to override deliberately)" % name,
        )
    return {"index": 0, "name": name}


# ---------------------------------------------------------------- matte ---

def load_birefnet(birefnet_src, weights_path, device):
    """Upstream ZhengPeng7/BiRefNet code + the estate box weights.

    The box file's state dict must match the upstream model's key set
    exactly (strict load); anything else refuses by name.
    """
    sys.path.insert(0, birefnet_src)
    from models.birefnet import BiRefNet

    model = BiRefNet(bb_pretrained=False)
    from safetensors.torch import load_file

    sd = load_file(weights_path)
    try:
        model.load_state_dict(sd, strict=True)
    except Exception as e:
        raise RunnerRefusal("birefnet_load", "strict load of box weights failed: %s" % e)
    model.eval()
    model.to(device)
    return model


def estate_matte(model, image_rgb, device):
    """Replicates ComfyUI's RemoveBackground encode_image exactly:
    clip_preprocess (resize to 1024x1024 bicubic/antialias, 8-bit
    quantize, mean 0 / std 1) -> forward -> bicubic resize of the logits
    back to the input size (antialias=False) -> sigmoid.
    """
    w, h = image_rgb.size
    arr = np.asarray(image_rgb).astype(np.float32) / 255.0
    x = torch.from_numpy(arr).permute(2, 0, 1).unsqueeze(0).to(device)
    if x.shape[-2:] != (1024, 1024):
        x = F.interpolate(x, size=(1024, 1024), mode="bicubic", antialias=True)
    x = torch.clip(255.0 * x, 0, 255).round() / 255.0
    with torch.no_grad():
        out = model(x)
    logits = out[-1] if isinstance(out, (list, tuple)) else out
    logits = F.interpolate(logits, size=(h, w), mode="bicubic", antialias=False)
    mask = logits.sigmoid()[0, 0].detach().cpu().numpy().astype(np.float32)
    stats = {
        "mask_mean": float(mask.mean()),
        "mask_fg_fraction_gt_0.5": float((mask > 0.5).mean()),
        "mask_min": float(mask.min()),
        "mask_max": float(mask.max()),
    }
    return mask, stats


# ----------------------------------------------------------------- crop ---

def _lanczos_resize_pil(arr_img, new_w, new_h):
    return arr_img.resize((new_w, new_h), Image.LANCZOS)


def estate_crop(image_rgb, mask):
    """Replicates ComfyUI's ImageCropToMask node (graph node 5) with the
    graph's values: max size 1024, pad_factor 1.0, grow_mask 0, mask
    threshold 0.05, foreground = alpha8 > 204, background #000000,
    final lanczos resize to 1024x1024.

    Returns (cropped PIL RGB image, info dict).
    """
    info = {"inverted": False, "inverted_fallback": False, "empty_mask": False}
    img = torch.from_numpy(
        np.asarray(image_rgb).astype(np.float32) / 255.0
    ).permute(2, 0, 1).unsqueeze(0).clamp(0, 1)
    m = torch.from_numpy(mask.astype(np.float32)).unsqueeze(0).unsqueeze(0).clamp(0, 1)

    # Polarity correction: invert only when border and centre disagree.
    m2d = m[0, 0]
    hh, ww = m2d.shape
    border = torch.cat([m2d[0, :], m2d[-1, :], m2d[:, 0], m2d[:, -1]])
    center = m2d[hh // 4: hh - hh // 4, ww // 4: ww - ww // 4]
    if float(border.mean()) > 0.5 and float(center.mean()) < 0.5:
        m = 1.0 - m
        info["inverted"] = True

    # Threshold (source applies it before any downscale).
    m = torch.where(m < 0.05, torch.zeros_like(m), m)

    H, W = img.shape[-2:]
    if max(H, W) > 1024:
        scale = 1024 / max(H, W)
        new_w, new_h = int(W * scale), int(H * scale)
        img_pil = Image.fromarray(
            (img[0].permute(1, 2, 0).numpy() * 255.0).round().astype(np.uint8)
        )
        img_pil = _lanczos_resize_pil(img_pil, new_w, new_h)
        img = torch.from_numpy(
            np.asarray(img_pil).astype(np.float32) / 255.0
        ).permute(2, 0, 1).unsqueeze(0)
        mask_pil = Image.fromarray(m[0, 0].numpy(), mode="F")
        mask_pil = _lanczos_resize_pil(mask_pil, new_w, new_h)
        m = torch.from_numpy(np.asarray(mask_pil)).unsqueeze(0).unsqueeze(0)
        H, W = new_h, new_w
    info["scene_size"] = [W, H]

    alpha_u8 = (m[0, 0].clamp(0, 1) * 255.0).to(torch.uint8)
    fg = (alpha_u8 > 204).nonzero()
    if fg.numel() == 0:
        inv_fg = ((255 - alpha_u8) > 204).nonzero()
        if inv_fg.numel() > 0:
            m = 1.0 - m
            fg = inv_fg
            info["inverted_fallback"] = True
    if fg.numel() > 0:
        y_min, x_min = fg.min(dim=0).values.tolist()
        y_max, x_max = fg.max(dim=0).values.tolist()
        center_y, center_x = (y_min + y_max) / 2.0, (x_min + x_max) / 2.0
        bw = x_max - x_min + 1
        bh = y_max - y_min + 1
        # aspect_ratio = 1.0, pad_factor = 1.0 (graph node 5 values)
        if bw / max(bh, 1) >= 1.0:
            crop_w = int(bw * 1.0)
            crop_h = int(bw / 1.0 * 1.0)
        else:
            crop_h = int(bh * 1.0)
            crop_w = int(bh * 1.0 * 1.0)
        half_w = int(np.ceil(crop_w / 2))
        half_h = int(np.ceil(crop_h / 2))
        crop_x1 = int(center_x - half_w)
        crop_y1 = int(center_y - half_h)
        crop_x2 = crop_x1 + 2 * half_w
        crop_y2 = crop_y1 + 2 * half_h
    else:
        info["empty_mask"] = True
        crop_x1, crop_y1, crop_x2, crop_y2 = 0, 0, W, H
    info["crop_bbox"] = [crop_x1, crop_y1, crop_x2, crop_y2]

    pad_l = max(0, -crop_x1)
    pad_t = max(0, -crop_y1)
    pad_r = max(0, crop_x2 - W)
    pad_b = max(0, crop_y2 - H)
    if pad_l or pad_t or pad_r or pad_b:
        img = F.pad(img, (pad_l, pad_r, pad_t, pad_b), value=0.0)
        m = F.pad(m, (pad_l, pad_r, pad_t, pad_b), value=0.0)
        crop_x1 += pad_l
        crop_x2 += pad_l
        crop_y1 += pad_t
        crop_y2 += pad_t
    cropped_img = img[..., crop_y1:crop_y2, crop_x1:crop_x2]
    cropped_mask = m[..., crop_y1:crop_y2, crop_x1:crop_x2]
    # background #000000
    composite = (cropped_img * cropped_mask).clamp(0, 1)
    out_pil = Image.fromarray(
        (composite[0].permute(1, 2, 0).numpy() * 255.0).round().astype(np.uint8)
    )
    out_pil = _lanczos_resize_pil(out_pil, 1024, 1024)
    return out_pil, info


# ------------------------------------------------------------- pipeline ---

class _FixtureCondModel:
    """Placeholder image_cond_model for fixture runs (never called: the
    runner builds cond dicts from the fixture tensors directly)."""

    def to(self, *a, **k):
        return self

    def cpu(self, *a, **k):
        return self

    def __call__(self, *a, **k):
        raise RunnerRefusal(
            "conditioning_fixture",
            "fixture cond model was called; fixture runs must use the "
            "precomputed cond tensors",
        )


def build_pipeline(trellis2_src, weights_root, cond_model):
    """Manual construction replicating Trellis2ImageTo3DPipeline.
    from_pretrained's tail exactly, except: models load from local
    manifest-verified prefixes only (the base loader's hub fallback is
    never reachable), texture models are not loaded (shape-only scope),
    rembg_model is None (the runner performs the estate matte itself),
    and low_vram is pinned True (per-stage device shuttling, matching
    the oracle's memory posture).
    """
    sys.path.insert(0, trellis2_src)
    import trellis2.models as t2models
    from trellis2.pipelines import samplers as t2samplers
    from trellis2.pipelines.trellis2_image_to_3d import Trellis2ImageTo3DPipeline

    with open(os.path.join(weights_root, "trellis2-4b", "pipeline.json")) as f:
        args = json.load(f)["args"]

    models = {}
    for name, rel in MODEL_PREFIXES.items():
        models[name] = t2models.from_pretrained(os.path.join(weights_root, rel))

    pipe = Trellis2ImageTo3DPipeline(models=models)
    for attr, key in (
        ("sparse_structure_sampler", "sparse_structure_sampler"),
        ("shape_slat_sampler", "shape_slat_sampler"),
        ("tex_slat_sampler", "tex_slat_sampler"),
    ):
        sampler_cls = getattr(t2samplers, args[key]["name"])
        setattr(pipe, attr, sampler_cls(**args[key]["args"]))
    pipe.sparse_structure_sampler_params = args["sparse_structure_sampler"]["params"]
    pipe.shape_slat_sampler_params = args["shape_slat_sampler"]["params"]
    pipe.tex_slat_sampler_params = args["tex_slat_sampler"]["params"]
    # Upstream has no sparse-structure normalization (the SS stage works
    # in raw latent space); only shape/tex normalizations exist.
    pipe.shape_slat_normalization = args["shape_slat_normalization"]
    pipe.tex_slat_normalization = args["tex_slat_normalization"]
    pipe.image_cond_model = cond_model
    pipe.rembg_model = None
    pipe.low_vram = True
    pipe.default_pipeline_type = "1536_cascade"
    pipe.pbr_attr_layout = {
        "base_color": slice(0, 3),
        "metallic": slice(3, 4),
        "roughness": slice(4, 5),
        "alpha": slice(5, 6),
    }
    pipe._device = "cpu"
    pipe.to(torch.device("cuda"))
    return pipe, args


def adapt_dinov3_extractor(extractor):
    """Bridge the transformers-era layout change, runner-side.

    Upstream trellis2's DinoV3FeatureExtractor.extract_features iterates
    ``model.layer``. Under transformers 5.24.1 (the Phase 2 freeze),
    DINOv3ViTModel keeps the 24 layer modules at ``model.model.layer``
    and has no ``layer`` attribute — the era code raises AttributeError.
    Alias the attribute on the loaded model object (the upstream tree
    is never edited). Refuses by name if neither layout is present.
    Returns a description of the layout found.
    """
    model = extractor.model
    if hasattr(model, "layer"):
        return "native: model.layer present"
    inner = getattr(model, "model", None)
    if inner is not None and hasattr(inner, "layer"):
        model.layer = inner.layer
        return "aliased: model.layer <- model.model.layer (transformers 5.x layout)"
    raise RunnerRefusal(
        "dinov3_era_mismatch",
        "DINOv3ViTModel exposes no layer list at model.layer or "
        "model.model.layer; the conditioning path cannot run under "
        "this transformers version",
    )


def resolve_conditioning(args):
    """Returns (mode, cond_model, fixture_dict_or_None).

    Production conditioning requires the gated DINOv3 intake *and* a pin
    of record; both are Owner acts (PLAN section 1.3). Until they exist
    this refuses by name rather than substituting any other weights.
    """
    if args.cond_fixture:
        payload = torch.load(args.cond_fixture, map_location="cpu", weights_only=False)
        for key in ("cond_512", "cond_1024"):
            if key not in payload:
                raise RunnerRefusal(
                    "conditioning_fixture", "fixture file lacks %s" % key
                )
        return "fixture", _FixtureCondModel(), payload
    if args.dinov3_dir:
        pin_path = os.path.join(args.dinov3_dir, "intake-pin.json")
        weights = os.path.join(args.dinov3_dir, "model.safetensors")
        if not os.path.isfile(pin_path) or not os.path.isfile(weights):
            raise RunnerRefusal(
                "conditioning_unavailable",
                "DINOv3 directory %s lacks intake-pin.json and/or "
                "model.safetensors; the gated intake (PLAN 1.3) is not "
                "complete" % args.dinov3_dir,
            )
        with open(pin_path) as f:
            pin = json.load(f)
        digest = sha256_file(weights)
        if digest != pin.get("sha256") or os.path.getsize(weights) != pin.get("bytes"):
            raise RunnerRefusal(
                "conditioning_unavailable",
                "DINOv3 weights do not match the intake pin of record",
            )
        sys.path.insert(0, args.trellis2_src)
        from trellis2.modules.image_feature_extractor import DinoV3FeatureExtractor

        extractor = DinoV3FeatureExtractor(args.dinov3_dir)
        layout = adapt_dinov3_extractor(extractor)
        return "dinov3-gated", extractor, {"dinov3_layout": layout}
    raise RunnerRefusal(
        "conditioning_unavailable",
        "no conditioning source: the gated DINOv3 intake is absent "
        "(Owner acts, PLAN 1.3) and no --cond-fixture was given. The "
        "runner does not substitute the ComfyUI box file or any other "
        "weights for the gated encoder.",
    )


def upsample_and_quantize(pipe, slat):
    """Decoder upsample x4 + quantize, replicating the upstream cascade
    lines verbatim except CP-3: hr_resolution is pinned at 1536 and the
    token-cap step-down loop is not run.
    """
    decoder = pipe.models["shape_slat_decoder"]
    if pipe.low_vram:
        decoder.to(pipe.device)
        decoder.low_vram = True
    hr_coords = decoder.upsample(slat, upsample_times=4)
    if pipe.low_vram:
        decoder.cpu()
        decoder.low_vram = False
    quant = torch.cat(
        [
            hr_coords[:, :1],
            ((hr_coords[:, 1:] + 0.5) / LR_RESOLUTION * (HR_RESOLUTION // 16)).int(),
        ],
        dim=1,
    )
    return quant.unique(dim=0)


def write_glb(mesh, out_path):
    import trimesh

    verts = mesh.vertices.detach().cpu().numpy().astype(np.float32)
    faces = mesh.faces.detach().cpu().numpy().astype(np.int64)
    tm = trimesh.Trimesh(vertices=verts, faces=faces, process=False)
    tm.export(out_path)
    return {
        "path": out_path,
        "bytes": os.path.getsize(out_path),
        "sha256": sha256_file(out_path),
        "vertices": int(verts.shape[0]),
        "faces": int(faces.shape[0]),
        "bounds": [[float(x) for x in row] for row in tm.bounds.tolist()],
    }


# ----------------------------------------------------------------- main ---

def parse_args(argv=None):
    p = argparse.ArgumentParser(prog="trellis2_runner", description=__doc__)
    p.add_argument("--input", required=True, help="input image (design view)")
    p.add_argument("--output", required=True, help="output GLB path")
    p.add_argument("--record", required=True, help="run record JSON path")
    p.add_argument("--weights-root", default=DEFAULT_WEIGHTS_ROOT)
    p.add_argument("--manifest", default=DEFAULT_MANIFEST)
    p.add_argument("--trellis2-src", default=DEFAULT_TRELLIS2_SRC)
    p.add_argument("--birefnet-src", default=DEFAULT_BIREFNET_SRC)
    p.add_argument("--birefnet-weights", default=DEFAULT_BIREFNET_WEIGHTS)
    p.add_argument("--cond-fixture", default=None,
                   help="precomputed cond tensors (.pt with cond_512/cond_1024); "
                        "marks the run conditioning='fixture'")
    p.add_argument("--dinov3-dir", default=None,
                   help="gated DINOv3 intake dir (model.safetensors + intake-pin.json)")
    p.add_argument("--params-json", default=None,
                   help="optional JSON overriding seed_ss / seed_shape_lr / seed_shape_hr")
    p.add_argument("--allow-any-device", action="store_true")
    return p.parse_args(argv)


def main(argv=None):
    args = parse_args(argv)
    runner_dir = os.path.dirname(os.path.realpath(__file__))
    record = {
        "record_version": RUNNER_ID,
        "runner_file": os.path.realpath(__file__),
        "runner_sha256": sha256_file(os.path.realpath(__file__)),
        "argv": sys.argv[1:],
        "status": "started",
        "started_unix": time.time(),
    }
    exit_code = 0
    try:
        seeds = dict(DEFAULT_SEEDS)
        if args.params_json:
            with open(args.params_json) as f:
                overrides = json.load(f)
            for k in seeds:
                if k in overrides:
                    seeds[k] = int(overrides[k])
        record["seeds"] = seeds

        # --- startup assertions (fail-closed, before GPU work) ---
        record["stub"] = bootstrap_stub(runner_dir)
        record["weights"] = verify_weights(args.manifest, args.weights_root)
        record["birefnet_pin"] = verify_birefnet_pin(args.birefnet_weights)
        record["device"] = assert_device(args.allow_any_device)
        device = torch.device("cuda")

        try:
            upstream = subprocess.run(
                ["git", "-C", args.trellis2_src, "rev-parse", "HEAD"],
                capture_output=True, text=True, timeout=15,
            )
            record["trellis2_commit"] = upstream.stdout.strip() or None
        except Exception:
            record["trellis2_commit"] = None

        # --- conditioning boundary (refuses by name while gated) ---
        mode, cond_model, extra = resolve_conditioning(args)
        record["conditioning"] = mode
        fixture = None
        if mode == "fixture":
            fixture = extra
            record["cond_fixture"] = {
                "path": args.cond_fixture,
                "sha256": sha256_file(args.cond_fixture),
                "meta": fixture.get("meta"),
            }
        elif extra:
            record.update(extra)

        # --- input + estate matte + estate crop ---
        image = Image.open(args.input).convert("RGB")
        record["input"] = {
            "path": args.input, "sha256": sha256_file(args.input),
            "size": list(image.size),
        }
        t0 = time.time()
        biref = load_birefnet(args.birefnet_src, args.birefnet_weights, device)
        mask, mask_stats = estate_matte(biref, image, device)
        del biref
        torch.cuda.empty_cache()
        record["matte"] = {"seconds": time.time() - t0, **mask_stats}
        cropped, crop_info = estate_crop(image, mask)
        record["crop"] = crop_info
        artefact_stem = os.path.splitext(args.record)[0]
        matte_png = artefact_stem + ".matte.png"
        crop_png = artefact_stem + ".crop.png"
        Image.fromarray((mask * 255.0).round().astype(np.uint8)).save(matte_png)
        cropped.save(crop_png)
        record["matte_png"] = matte_png
        record["crop_png"] = crop_png
        record["crop_png_sha256"] = sha256_file(crop_png)

        # --- pipeline (local weights only, shape path) ---
        t0 = time.time()
        pipe, pargs = build_pipeline(args.trellis2_src, args.weights_root, cond_model)
        record["pipeline_build_seconds"] = time.time() - t0
        record["sampler_params"] = {
            "sparse_structure": {**pargs["sparse_structure_sampler"]["params"], **SS_OVERRIDES},
            "shape_lr": {**pargs["shape_slat_sampler"]["params"], **SHAPE_LR_OVERRIDES},
            "shape_hr": {**pargs["shape_slat_sampler"]["params"], **SHAPE_HR_OVERRIDES},
        }

        # --- conditioning tensors ---
        if mode == "fixture":
            cond_512 = {
                "cond": fixture["cond_512"].to(device),
                "neg_cond": torch.zeros_like(fixture["cond_512"]).to(device),
            }
            cond_1024 = {
                "cond": fixture["cond_1024"].to(device),
                "neg_cond": torch.zeros_like(fixture["cond_1024"]).to(device),
            }
        else:
            cond_512 = pipe.get_cond([cropped], LR_RESOLUTION)
            cond_1024 = pipe.get_cond([cropped], 1024)
        record["cond_shapes"] = {
            "cond_512": list(cond_512["cond"].shape),
            "cond_1024": list(cond_1024["cond"].shape),
        }

        # Phase 5 cure (decode memory, PHASE-5-RECORD.md S1): upstream's
        # entry points that reach these stages (run(), decode_latent) are
        # @torch.no_grad(); the stage-level replication originally dropped
        # that context, so autograd retained every intermediate of the
        # ~36-block shape decoder -- 43.32 GiB at 19,573 HR tokens (Phase 3
        # S5.4). Inference here never differentiates: hold the same
        # no-grad contract for the whole stage section. Numerics are
        # unchanged (same kernels, same order); the fixture gate proves
        # byte-identical output.
        with torch.no_grad():
            # --- stages (CP-2 orchestration; never run()) ---
            stages = {}
            record["stages"] = stages
            torch.manual_seed(seeds["seed_ss"])
            t0 = time.time()
            coords = pipe.sample_sparse_structure(
                cond_512, SS_RESOLUTION, 1, dict(SS_OVERRIDES)
            )
            stages["sparse_structure"] = {
                "seconds": time.time() - t0, "coords": int(coords.shape[0]),
            }
            if coords.shape[0] == 0:
                raise RunnerRefusal(
                    "empty_sparse_structure",
                    "sparse-structure sampling produced zero occupied voxels "
                    "(seed_ss=%d, conditioning=%s); the conditioning does not "
                    "drive the structure stage to any occupancy"
                    % (seeds["seed_ss"], mode),
                )

            torch.manual_seed(seeds["seed_shape_lr"])
            t0 = time.time()
            slat_lr = pipe.sample_shape_slat(
                cond_512, pipe.models["shape_slat_flow_model_512"], coords,
                dict(SHAPE_LR_OVERRIDES),
            )
            stages["shape_lr"] = {
                "seconds": time.time() - t0, "tokens": int(slat_lr.coords.shape[0]),
            }

            t0 = time.time()
            hr_coords = upsample_and_quantize(pipe, slat_lr)
            stages["upsample_quantize"] = {
                "seconds": time.time() - t0, "hr_tokens": int(hr_coords.shape[0]),
                "hr_resolution": HR_RESOLUTION,
            }
            if hr_coords.shape[0] == 0:
                raise RunnerRefusal(
                    "empty_hr_tokens",
                    "upsample+quantize produced zero HR tokens at the pinned "
                    "%d grid" % HR_RESOLUTION,
                )
            del slat_lr

            torch.manual_seed(seeds["seed_shape_hr"])
            t0 = time.time()
            slat = pipe.sample_shape_slat(
                cond_1024, pipe.models["shape_slat_flow_model_1024"], hr_coords,
                dict(SHAPE_HR_OVERRIDES),
            )
            stages["shape_hr"] = {
                "seconds": time.time() - t0, "tokens": int(slat.coords.shape[0]),
            }
            del hr_coords

            t0 = time.time()
            meshes, _subs = pipe.decode_shape_slat(slat, HR_RESOLUTION)
            stages["decode"] = {"seconds": time.time() - t0}

        # --- runner-owned GLB adapter (raw decoded mesh) ---
        record["output"] = write_glb(meshes[0], args.output)
        record["status"] = "pass"
    except RunnerRefusal as e:
        record["status"] = "refused"
        record["refusal"] = {"name": e.name, "detail": e.detail}
        print("RUNNER REFUSAL [%s]: %s" % (e.name, e.detail), file=sys.stderr)
        exit_code = 2
    except Exception as e:
        record["status"] = "error"
        record["error"] = {"type": type(e).__name__, "message": str(e),
                           "traceback": traceback.format_exc()}
        print("RUNNER ERROR: %s: %s" % (type(e).__name__, e), file=sys.stderr)
        exit_code = 1
    record["finished_unix"] = time.time()
    record["wall_seconds"] = record["finished_unix"] - record["started_unix"]
    with open(args.record, "w") as f:
        json.dump(record, f, indent=2, sort_keys=True)
    return exit_code


if __name__ == "__main__":
    sys.exit(main())
