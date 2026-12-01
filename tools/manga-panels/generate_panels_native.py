#!/usr/bin/env python3
"""generate_panels_native.py — torogao-native panel generation (R-3).

Drop-in native replacement for the manga pipeline's generate_panels.py:
same caller contract (page SPEC in, panel PNGs + gen-log.json out), but
panels execute through torogao-gen (the torogao-gen-proof driver over
SdxlModel) instead of POSTing graphs to a ComfyUI instance.

Why a thin driver over torogao-gen-proof rather than the gen-broker:
the broker (:8195) is built but UNDEPLOYED (PARITY-CENSUS baseline),
and its native route wraps the same torogao-gen calls this driver
makes. Deploying a service to satisfy a batch caller would add a
daemon to keep alive for a contract that is, today, one process per
panel; the proof driver already emits a per-run JSON record. When the
broker deploys, this driver's per-panel call is the seam to swap.

Mode mapping (SPEC gen block -> torogao-gen):
  txt2img            -> GenParams (sampler dpmpp_2m, scheduler karras;
                        the oracle's dpmpp_2m_sde has no native SDE
                        variant in-tree — closest named sampler used)
  img2img            -> generate_img2img (Lane A), strength = denoise
  use_ipadapter      -> generate_conditioned IpSpec on txt2img,
                        --ip-scale = ipadapter_weight, reference = ref
  img2img+ipadapter  -> REFUSED by name: torogao-gen has no combined
                        init+IPAdapter path yet (Lane A record, NOT RUN
                        there too); the oracle graph allows it, so this
                        is a named native gap, never a silent fallback.

gen-log.json keeps the oracle's record shape per panel:
{prompt_id, queue_wait_s, gen_wall_s, bytes, panel, mode, seed} with
prompt_id carrying the native run id, plus additive fields
(engine, record) so existing bookkeeping still reads.
"""
import argparse
import json
import os
import subprocess
import sys
import time

CKPT = os.path.expanduser("~/.HF/models/strobe-gen/WAI.safetensors")
TOKENIZERS = os.path.expanduser("~/.local/share/torogao-factory/tokenizers")
IPADAPTER = os.path.expanduser(
    "~/.HF/models/conditioning/ipadapter/ip-adapter-plus_sdxl_vit-h.safetensors")
CLIP_VISION = os.path.expanduser(
    "~/.HF/models/conditioning/clip_vision/CLIP-ViT-H-14-laion2B-s32B-b79K.safetensors")
PROOF = os.environ.get("TOROGAO_GEN_PROOF", "torogao-gen-proof")


def run_panel(proof, gen, ref_path, out_path, record_path):
    run_id = "manga-" + gen["panel_id"]
    cmd = [proof, "--checkpoint", CKPT, "--tokenizers", TOKENIZERS,
           "--out", out_path, "--record", record_path, "--run-id", run_id,
           "--prompt", gen["prompt"], "--negative", gen["negative"],
           "--seed", str(gen["seed"]), "--steps", str(gen.get("steps", 28)),
           "--cfg", str(gen.get("cfg", 6.0)),
           "--width", str(gen["width"]), "--height", str(gen["height"]),
           "--sampler", "dpmpp_2m", "--scheduler", "karras"]
    if gen.get("use_ipadapter") and gen["mode"] == "img2img":
        raise RuntimeError(
            "native_gap: img2img+ipadapter has no torogao-gen path yet "
            f"(panel {gen['panel_id']}); refusing rather than dropping "
            "the identity conditioning")
    if gen["mode"] == "img2img":
        cmd += ["--init", ref_path, "--strength", str(gen.get("denoise", 0.5))]
    if gen.get("use_ipadapter"):
        cmd += ["--ipadapter", IPADAPTER, "--clip-vision", CLIP_VISION,
                "--reference", ref_path,
                "--ip-scale", str(gen.get("ipadapter_weight", 0.35))]
    t0 = time.time()
    proc = subprocess.run(cmd, capture_output=True, text=True)
    wall = round(time.time() - t0, 1)
    if proc.returncode != 0:
        raise RuntimeError(
            f"torogao-gen failed for {gen['panel_id']}: {proc.stderr[-800:]}")
    return {"prompt_id": run_id, "queue_wait_s": 0, "gen_wall_s": wall,
            "bytes": os.path.getsize(out_path), "engine": "torogao-gen",
            "record": os.path.basename(record_path)}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("spec")
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--proof", default=PROOF)
    ap.add_argument("--only", default=None)
    args = ap.parse_args(argv)
    with open(args.spec, encoding="utf-8") as fh:
        spec = json.load(fh)
    os.makedirs(args.out_dir, exist_ok=True)
    rec_dir = os.path.join(args.out_dir, "records")
    os.makedirs(rec_dir, exist_ok=True)
    only = set(args.only.split(",")) if args.only else None
    log = []
    for row in spec["rows"]:
        for panel in row["panels"]:
            gen = panel.get("gen")
            if not gen or (only and panel["id"] not in only):
                continue
            gen = dict(gen, panel_id=panel["id"])
            ref_path = None
            ref = gen.get("ref")
            if ref:
                ref_path = ref if os.path.isabs(ref) else os.path.join(
                    os.path.dirname(os.path.abspath(args.spec)), ref)
            out_name = os.path.basename(panel["art"]["file"])
            out_path = os.path.join(args.out_dir, out_name)
            print(f"[{panel['id']}] mode={gen['mode']} "
                  f"ipadapter={bool(gen.get('use_ipadapter'))} -> {out_name}",
                  flush=True)
            rec = run_panel(args.proof, gen, ref_path, out_path,
                            os.path.join(rec_dir, panel["id"] + ".json"))
            rec.update({"panel": panel["id"], "mode": gen["mode"],
                        "seed": gen["seed"]})
            log.append(rec)
            print(f"[{panel['id']}] done {rec}", flush=True)
    with open(os.path.join(args.out_dir, "gen-log.json"), "w",
              encoding="utf-8") as fh:
        json.dump(log, fh, indent=2)
    print(f"generated {len(log)} panels")
    return 0


if __name__ == "__main__":
    sys.exit(main())
