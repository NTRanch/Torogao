#!/usr/bin/env python3
"""capture_graphs — M1 registry capture tool.

Captures each registered workflow's graph FROM ITS DRIVER OF RECORD
(the builder code that emits it), never from a hand transcription:

  qwen-edit/1          edit-local.py        qwen_graph(...)   faithful + turbo
  wai-img2img-nudge/1  edit-local.py        wai_graph(...)
  wai-manga-panel/1    generate_panels.py   build_workflow(...)  txt2img/img2img/ipadapter
  trellis2-blockout/1  build_submit.py      executed with the network stubbed:
                                            /object_info/SaveGLB answered from the
                                            clone's own nodes_save_3d.py schema,
                                            /prompt intercepted before any send
  trials-20261103/*    the D-675 trial JSON files, canonicalised as found

Every driver file's SHA-256 is verified against the pin in
capture_reference.json before its builder runs; a drifted driver refuses
the capture. Reference parameters live in capture_reference.json (the
manga gens are verbatim gen blocks from the MoonDeep doujin proof SPEC,
page-001.json, pinned by hash there).

Outputs: canonical graph JSON files in the registry layout plus a
capture-manifest.json (graph hashes, driver hashes, reference inputs)
in the registry root. Re-running the tool must reproduce identical
hashes; that reproduction is M1's verification gate.

Usage:
  capture_graphs.py --out <registry-dir> \
      [--edit-local PATH] [--generate-panels PATH] [--build-submit PATH] \
      [--trials-dir PATH]
Defaults point at the estate source locations (primo paths for
build_submit.py; run there or pass a hash-verified copy's path).
"""
import argparse
import importlib.util
import io
import json
import sys
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from registry_lib import canonical_bytes, sha256_bytes, sha256_file  # noqa: E402

HERE = Path(__file__).resolve().parent
REF = json.loads((HERE / "capture_reference.json").read_text(encoding="utf-8"))

DEFAULTS = {
    "edit_local": str(
        Path.home() / "workspace/primo-local-edit-route-20261127/edit-local.py"
    ),
    "generate_panels": str(
        Path.home()
        / "workspace/custom-skills/local-manga-pages/pipeline/generate_panels.py"
    ),
    "build_submit": "/home/phaedrus/.local/share/pax/"
    "img2-3d-blockout-proof-20261129/work/build_submit.py",
    "trials_dir": str(Path.home() / "workspace/comfyui-trials-20261103/workflows"),
}


def pinned_driver(path, pin_key):
    p = Path(path)
    digest = sha256_file(p)
    want = REF["sources"][pin_key]["sha256"]
    if digest != want:
        raise SystemExit(
            f"driver drift: {pin_key} at {p} hashes {digest}, pinned {want}"
        )
    return p, digest


def load_module(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def load_edit_local(path):
    """edit-local.py imports numpy/PIL at module top; the graph builders
    use neither. Stub them if the capture host lacks them."""
    try:
        return load_module(path, "edit_local")
    except ImportError:
        import types

        for name in ("numpy", "PIL", "PIL.Image", "PIL.ImageFilter"):
            sys.modules.setdefault(name, types.ModuleType(name))
        return load_module(path, "edit_local")


class CaptureDone(Exception):
    def __init__(self, payload):
        self.payload = payload


# The SaveGLB input schema exactly as the clone's source defines it
# (~/ComfyUI/comfy_extras/nodes_save_3d.py, class SaveGLB, ComfyUI
# 0.42.0): inputs are `mesh` (MultiType: MESH or any FILE_3D*) and
# `filename_prefix` (String). build_submit.py wires generically from
# the /object_info rendering of this schema; FILE_3D appears in the
# type list, so its rule binds mesh <- MeshToFile3D (node 23). The
# executed blockout GLB carries no embedded prompt metadata, which
# matches the File3D save path (SaveGLB stores File3D bytes as-is;
# the MESH path embeds the prompt in GLB metadata) — see
# trellis2-blockout/workflow.toml, capture note.
SAVEGLB_OBJECT_INFO = {
    "SaveGLB": {
        "input": {
            "required": {
                "mesh": [
                    [
                        "FILE_3D_GLB,FILE_3D_GLTF,FILE_3D_OBJ,FILE_3D_FBX,"
                        "FILE_3D_STL,FILE_3D_USDZ,FILE_3D_PLY,MESH"
                    ],
                    {},
                ],
                "filename_prefix": ["STRING", {"default": "3d/ComfyUI"}],
            }
        },
        "output": [],
    }
}


def capture_trellis(build_submit_path):
    captured = {}

    class FakeResp(io.BytesIO):
        def __enter__(self):
            return self

        def __exit__(self, *a):
            return False

    real_urlopen = urllib.request.urlopen

    def fake_urlopen(req, *a, **kw):
        url = req.full_url if hasattr(req, "full_url") else str(req)
        if "/object_info/SaveGLB" in url:
            return FakeResp(json.dumps(SAVEGLB_OBJECT_INFO).encode())
        if url.endswith("/prompt"):
            raise CaptureDone(json.loads(req.data.decode()))
        raise AssertionError(f"unexpected network call in capture: {url}")

    urllib.request.urlopen = fake_urlopen
    try:
        src = Path(build_submit_path).read_text(encoding="utf-8")
        try:
            exec(compile(src, str(build_submit_path), "exec"), {"__name__": "__main__"})
        except CaptureDone as done:
            captured["graph"] = done.payload["prompt"]
    finally:
        urllib.request.urlopen = real_urlopen
    if "graph" not in captured:
        raise SystemExit("trellis capture: builder never reached /prompt")
    return captured["graph"]


def emit(out_dir, rel, graph, manifest):
    data = canonical_bytes(graph)
    dest = out_dir / rel
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(data)
    manifest[rel] = sha256_bytes(data)
    print(f"  {rel}  sha256={manifest[rel]}")


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out", required=True)
    ap.add_argument("--edit-local", default=DEFAULTS["edit_local"])
    ap.add_argument("--generate-panels", default=DEFAULTS["generate_panels"])
    ap.add_argument("--build-submit", default=DEFAULTS["build_submit"])
    ap.add_argument("--trials-dir", default=DEFAULTS["trials_dir"])
    args = ap.parse_args()
    out = Path(args.out)
    manifest = {"drivers": {}, "graphs": {}}

    el_path, el_hash = pinned_driver(args.edit_local, "edit-local.py")
    gp_path, gp_hash = pinned_driver(args.generate_panels, "generate_panels.py")
    bs_path, bs_hash = pinned_driver(args.build_submit, "build_submit.py")
    manifest["drivers"] = {
        "edit-local.py": el_hash,
        "generate_panels.py": gp_hash,
        "build_submit.py": bs_hash,
    }

    el = load_edit_local(el_path)
    q = REF["qwen_edit"]
    emit(out, "qwen-edit/graph.json",
         el.qwen_graph(q["image"], q["prompt"], q["prefix"], q["seed"], None),
         manifest["graphs"])
    emit(out, "qwen-edit/variants/turbo.json",
         el.qwen_graph(q["image"], q["prompt"], q["prefix"], q["seed"], "turbo"),
         manifest["graphs"])
    w = REF["wai_img2img"]
    emit(out, "wai-img2img-nudge/graph.json",
         el.wai_graph(w["image"], w["prompt"], w["prefix"], w["seed"], w["denoise"]),
         manifest["graphs"])

    gp = load_module(gp_path, "generate_panels")
    m = REF["manga"]
    emit(out, "wai-manga-panel/graph.json",
         gp.build_workflow(m["txt2img"]["gen"], m["txt2img"]["ref_name"]),
         manifest["graphs"])
    emit(out, "wai-manga-panel/variants/img2img.json",
         gp.build_workflow(m["img2img"]["gen"], m["img2img"]["ref_name"]),
         manifest["graphs"])
    emit(out, "wai-manga-panel/variants/ipadapter.json",
         gp.build_workflow(m["ipadapter"]["gen"], m["ipadapter"]["ref_name"]),
         manifest["graphs"])

    emit(out, "trellis2-blockout/graph.json", capture_trellis(bs_path),
         manifest["graphs"])

    for trial in sorted(Path(args.trials_dir).glob("*.json")):
        graph = json.loads(trial.read_text(encoding="utf-8"))
        emit(out, f"trials-20261103/{trial.name}", graph, manifest["graphs"])

    (out / "capture-manifest.json").write_bytes(
        canonical_bytes(manifest) + b"\n"
    )
    print(f"capture complete: {len(manifest['graphs'])} graphs")
    return 0


if __name__ == "__main__":
    sys.exit(main())
