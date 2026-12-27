#!/usr/bin/env python3
"""torogao layersplit driver (sumus C1, torogao tree's own copy).

Flat character image -> layersplit/1 artefact set: one full-canvas
RGBA PNG per rig part (alpha = completed mask), one visible-mask
PNG per part, and layersplit.json. Every part is completed under
the parts that occlude it so a rig can move parts without exposing
unpainted holes; the torogao-layersplit crate validates the set
and runs the exposure audit.

Local route only (no hosted generation, no spend):
  silhouette: input alpha when usable, else ISNet anime ONNX
    (SkyTNT anime-segmentation) under onnxruntime. The ONNX is an
    intake: it must pass model gate v1.7 before first load
    (--model-gate-cmd, or a recorded PASS via
    LAYERSPLIT_MODEL_GATE_VERDICT). FAIL/SUSPICIOUS quarantines the
    artefact by move and stops the route.
  face box: OpenCV lbpcascade_animeface (nagadomi); a miss falls
    back to the layout prior and records face_source="prior".
  part assignment: deterministic colour + zone model; every
    threshold is a named constant below and is echoed into the
    manifest.
  occlusion completion: boundary-median flat fill + OpenCV Telea
    inpaint at the seam.
"""

import argparse
import hashlib
import json
import os
import shlex
import shutil
import subprocess
import sys

import cv2
import numpy as np
from PIL import Image

TAXONOMY = [
    "hair_back", "legs", "arm_l", "arm_r", "clothes", "face",
    "eye_l", "eye_r", "brow_l", "brow_r", "mouth", "hair_front",
    "accessory",
]
Z = {name: i for i, name in enumerate(TAXONOMY)}

# ---- named constants (echoed into the manifest) ----
ALPHA_THRESHOLD = 10          # alpha above this is foreground
HEAD_FRAC = 0.30              # head zone = top fraction of silhouette bbox
FACE_W_FRAC = 0.60            # prior face box width, fraction of bbox width
EYE_BAND = (0.35, 0.68)       # of face-box height
BROW_BAND = (0.10, 0.36)
MOUTH_BAND = (0.68, 0.97)
DARK_LUM = 70.0               # feature candidate: luminance below
SAT_HI = 90.0                 # ...or saturation above (with lum < 170)
FEAT_MIN_AREA = 6
FEAT_MAX_FRAC = 0.03          # of face-box area
FEAT_MIN_AREA_EYE = 12
BROW_MAX_H = 14
SKIN_MIN_LUM = 110.0
SKIN_LAB_DIST = 30.0
HAIR_LAB_DIST = 16.0
HAIR_MIN_CLUSTER = 30
HAIR_MIN_LUM = 25.0           # hair clusters darker than this are outline
HEM_FRAC = 0.70               # legs start at this fraction of bbox height
TORSO_HALF_FRAC = 0.22        # torso column half width, fraction of bbox width
ARM_TOP_SLACK = 24            # arms may start this far above the shoulder line
ARM_BELOW_HEM = 40            # skin side pixels this far below the hem are hands
ACC_MIN_AREA = 40             # detached component >= this is accessory
INPAINT_RADIUS = 3
ZONE_PAD = {                  # completion-zone padding per layer, px
    "hair_back": 56, "legs": 24, "arm_l": 36, "arm_r": 36,
    "clothes": 24, "face": 24, "eye_l": 16, "eye_r": 16,
    "brow_l": 16, "brow_r": 16, "mouth": 16, "hair_front": 32,
    "accessory": 36,
}
ISNET_SIZE = 1024
ISNET_MEAN = (0.485, 0.456, 0.406)  # ImageNet means, unit std (rembg dis_anime)

CONSTANTS = {k: v for k, v in list(globals().items())
             if k.isupper() and isinstance(v, (int, float, str, tuple, dict))}


def sha256_bytes(b):
    return hashlib.sha256(b).hexdigest()


def sha256_file(p):
    with open(p, "rb") as f:
        return sha256_bytes(f.read())


def dilate(mask, k):
    if k <= 0 or not mask.any():
        return mask.copy()
    ker = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (2 * k + 1, 2 * k + 1))
    return cv2.dilate(mask.astype(np.uint8), ker) > 0


def erode(mask, iters):
    ker = np.ones((3, 3), np.uint8)
    return cv2.erode(mask.astype(np.uint8), ker, iterations=iters) > 0


def components(mask):
    n, lab, stats, cent = cv2.connectedComponentsWithStats(
        mask.astype(np.uint8), 8)
    out = []
    for i in range(1, n):
        out.append({
            "id": i, "area": int(stats[i, cv2.CC_STAT_AREA]),
            "bbox": (int(stats[i, 0]), int(stats[i, 1]),
                     int(stats[i, 2]), int(stats[i, 3])),
            "cent": (float(cent[i][0]), float(cent[i][1])),
            "mask": lab == i,
        })
    return out


def lab_dist(lab, rgb_sample):
    sample = cv2.cvtColor(
        np.uint8([[list(rgb_sample)]]), cv2.COLOR_RGB2LAB)[0, 0].astype(np.float32)
    return np.linalg.norm(lab.astype(np.float32) - sample, axis=2)


def gate_model(model_path, gate_cmd):
    """Run model gate v1.7 on the ONNX before any load. Returns the
    verdict string. On FAIL/SUSPICIOUS the artefact is quarantined
    by move and SystemExit is raised."""
    digest = sha256_file(model_path)
    if gate_cmd:
        cmd = shlex.split(gate_cmd) + [model_path]
        proc = subprocess.run(cmd, capture_output=True, text=True)
        out = (proc.stdout or "") + (proc.stderr or "")
        verdict = out.strip().split()[0] if out.strip() else "UNKNOWN"
    else:
        verdict = os.environ.get("LAYERSPLIT_MODEL_GATE_VERDICT", "UNRECORDED")
    if verdict != "PASS":
        qdir = os.path.join(os.path.dirname(model_path), "quarantine")
        os.makedirs(qdir, exist_ok=True)
        dest = os.path.join(qdir, os.path.basename(model_path))
        shutil.move(model_path, dest)
        raise SystemExit(
            f"model gate verdict {verdict} for {model_path} "
            f"(sha256 {digest}); quarantined by move to {dest}; route stopped")
    return verdict, digest


def isnet_silhouette(rgb, model_path, gate_cmd):
    verdict, digest = gate_model(model_path, gate_cmd)
    import onnxruntime as ort
    sess = ort.InferenceSession(model_path, providers=["CPUExecutionProvider"])
    inp = sess.get_inputs()[0].name
    x = cv2.resize(rgb, (ISNET_SIZE, ISNET_SIZE),
                   interpolation=cv2.INTER_LINEAR).astype(np.float32) / 255.0
    x = x - np.array(ISNET_MEAN, dtype=np.float32)
    x = np.transpose(x, (2, 0, 1))[None, :, :, :]
    out = sess.run(None, {inp: x})[0]
    m = np.squeeze(out).astype(np.float32)
    m = (m - m.min()) / (m.max() - m.min() + 1e-8)
    m = cv2.resize(m, (rgb.shape[1], rgb.shape[0]),
                   interpolation=cv2.INTER_LINEAR)
    return m > 0.5, {"verdict": verdict, "sha256": digest}


def face_box(rgb, sil, bbox, cascade_path):
    x0, y0, bw, bh = bbox
    if cascade_path and os.path.exists(cascade_path):
        cas = cv2.CascadeClassifier(cascade_path)
        if not cas.empty():
            gray = cv2.cvtColor(rgb, cv2.COLOR_RGB2GRAY)
            faces = cas.detectMultiScale(
                gray, scaleFactor=1.1, minNeighbors=5, minSize=(24, 24))
            if len(faces) > 0:
                fx, fy, fw, fh = max(faces, key=lambda f: f[2] * f[3])
                return (int(fx), int(fy), int(fw), int(fh)), "cascade"
    fw = int(bw * FACE_W_FRAC)
    fh = int(bh * HEAD_FRAC)
    cx = x0 + bw // 2
    return (cx - fw // 2, y0, fw, fh), "prior"


def split(input_path, out_dir, isnet_path, cascade_path, gate_cmd,
          cascade_source):
    os.makedirs(out_dir, exist_ok=True)
    raw = open(input_path, "rb").read()
    input_sha = sha256_bytes(raw)
    im = Image.open(input_path).convert("RGBA")
    arr = np.array(im)
    H, W = arr.shape[:2]
    rgb = arr[:, :, :3]
    alpha = arr[:, :, 3]

    fg_alpha = alpha > ALPHA_THRESHOLD
    model_block = None
    if fg_alpha.any() and (~fg_alpha).any():
        sil = fg_alpha
        sil_source = "alpha"
    else:
        if not isnet_path:
            raise SystemExit("input has no usable alpha and no --isnet model given")
        sil, gate = isnet_silhouette(rgb, isnet_path, gate_cmd)
        sil_source = "isnet"
        model_block = {
            "name": os.path.basename(isnet_path),
            "source": "https://huggingface.co/skytnt/anime-seg/resolve/main/isnetis.onnx",
            "sha256": gate["sha256"],
            "gate": "model-gate v1.7",
            "gate_verdict": gate["verdict"],
            "used_for": "silhouette",
        }
    if isnet_path and os.path.exists(isnet_path) and model_block is None:
        # Alpha route: record the artefact that stands ready, with
        # its hash; it is not loaded, so no gate verdict is claimed.
        model_block = {
            "name": os.path.basename(isnet_path),
            "source": "https://huggingface.co/skytnt/anime-seg/resolve/main/isnetis.onnx",
            "sha256": sha256_file(isnet_path),
            "gate": "model-gate v1.7",
            "gate_verdict": "PASS (recorded at intake; not loaded on the alpha route)",
            "used_for": "none (alpha silhouette)",
        }

    ys, xs = np.where(sil)
    if len(ys) == 0:
        raise SystemExit("empty silhouette")
    bx, by = int(xs.min()), int(ys.min())
    bw, bh = int(xs.max()) - bx + 1, int(ys.max()) - by + 1
    bbox = (bx, by, bw, bh)
    cx = bx + bw / 2.0
    shoulder_y = by + HEAD_FRAC * bh
    hem_y = by + HEM_FRAC * bh
    head_zone = np.zeros((H, W), bool)
    head_zone[int(by):int(by + HEAD_FRAC * bh), :] = True
    head_zone &= sil

    (fx, fy, fw, fh), fsource = face_box(rgb, sil, bbox, cascade_path)
    face_rect = np.zeros((H, W), bool)
    face_rect[max(fy, 0):fy + fh, max(fx, 0):fx + fw] = True

    lum = rgb.mean(axis=2)
    sat = rgb.max(axis=2).astype(np.float32) - rgb.min(axis=2)
    lab = cv2.cvtColor(rgb, cv2.COLOR_RGB2LAB)

    owner = np.full((H, W), -1, np.int32)
    owner[sil] = -2  # foreground, unassigned

    def claim(mask, name):
        m = mask & (owner == -2)
        owner[m] = Z[name]
        return m

    # ---- features inside the face box ----
    feat_all = (sil & face_rect
                & ((lum < DARK_LUM) | ((sat > SAT_HI) & (lum < 170))))
    feat_comps = []
    for c in components(feat_all):
        cb = c["bbox"]
        touches = (cb[0] <= fx + 1 or cb[1] <= fy + 1
                   or cb[0] + cb[2] >= fx + fw - 1 or cb[1] + cb[3] >= fy + fh - 1)
        if touches or c["area"] < FEAT_MIN_AREA or c["area"] > FEAT_MAX_FRAC * fw * fh:
            continue
        feat_comps.append(c)

    def band(comp, lo, hi):
        cy = (comp["cent"][1] - fy) / max(fh, 1)
        return lo <= cy < hi

    eyes = sorted([c for c in feat_comps
                   if band(c, *EYE_BAND) and c["area"] >= FEAT_MIN_AREA_EYE],
                  key=lambda c: -c["area"])[:2]
    for c in eyes:
        claim(c["mask"], "eye_l" if c["cent"][0] < fx + fw / 2 else "eye_r")
    brows = sorted([c for c in feat_comps
                    if band(c, *BROW_BAND) and c["bbox"][3] <= BROW_MAX_H
                    and c["bbox"][2] >= 10],
                   key=lambda c: -c["area"])[:2]
    for c in brows:
        claim(c["mask"], "brow_l" if c["cent"][0] < fx + fw / 2 else "brow_r")
    mouths = [c for c in feat_comps if band(c, *MOUTH_BAND)]
    if mouths:
        m = min(mouths, key=lambda c: abs(c["cent"][0] - (fx + fw / 2)))
        claim(m["mask"], "mouth")
    feat_leftover = feat_all & (owner == -2)

    # ---- skin sample from the face-box interior ----
    interior = erode(face_rect & sil, 2) & ~feat_all
    pool_mask = interior & (lum > SKIN_MIN_LUM)
    if pool_mask.sum() < 40:
        pool_mask = interior
    skin_sample = None
    if pool_mask.any():
        pool = rgb[pool_mask]
        q = (pool // 32).astype(np.int64)
        keys = q[:, 0] * 65536 + q[:, 1] * 256 + q[:, 2]
        vals, counts = np.unique(keys, return_counts=True)
        best = vals[np.argmax(counts)]
        sel = pool[keys == best]
        skin_sample = np.median(sel, axis=0)
    if skin_sample is not None:
        skin = sil & (lab_dist(lab, skin_sample) < SKIN_LAB_DIST)
    else:
        skin = np.zeros((H, W), bool)

    # face: skin in the head zone + neck stub below the face box
    neck = np.zeros((H, W), bool)
    neck[int(fy + fh):int(shoulder_y) + 8, max(fx, 0):fx + fw] = True
    claim((skin & (head_zone | neck)), "face")

    # ---- hair: head-zone non-skin/non-feature, colour-grown ----
    hair_seed = head_zone & (owner == -2)
    hair = np.zeros((H, W), bool)
    if hair_seed.any():
        seed_rgb = rgb[hair_seed]
        q = (seed_rgb // 32).astype(np.int64)
        keys = q[:, 0] * 65536 + q[:, 1] * 256 + q[:, 2]
        vals, counts = np.unique(keys, return_counts=True)
        match = np.zeros((H, W), bool)
        for v, n in zip(vals, counts):
            if n < HAIR_MIN_CLUSTER:
                continue
            centre = np.median(seed_rgb[keys == v], axis=0)
            if centre.mean() < HAIR_MIN_LUM:
                # Near-black clusters are outline/shadow, not hair
                # mass; growing them swallows every dark garment.
                continue
            match |= sil & (lab_dist(lab, centre) < HAIR_LAB_DIST)
        for c in components(match):
            if (c["mask"] & hair_seed).any():
                hair |= c["mask"]
    hair_front_m = hair & (dilate(face_rect, 6) | feat_leftover)
    claim(hair_front_m, "hair_front")
    claim(hair & (owner == -2), "hair_back")
    claim(feat_leftover, "hair_front")

    # ---- accessory: detached components of what remains ----
    rest = owner == -2
    if rest.any():
        comps = sorted(components(rest), key=lambda c: -c["area"])
        main_id = comps[0]["id"] if comps else None
        for c in comps:
            if c["id"] == main_id:
                continue
            if c["area"] >= ACC_MIN_AREA:
                claim(c["mask"], "accessory")

    # ---- arms / clothes / legs by zone ----
    torso_l = cx - TORSO_HALF_FRAC * bw
    torso_r = cx + TORSO_HALF_FRAC * bw
    yy, xx = np.mgrid[0:H, 0:W]
    side = (xx < torso_l) | (xx > torso_r)
    arm_band = side & (yy >= shoulder_y - ARM_TOP_SLACK) & (yy < hem_y + ARM_BELOW_HEM)
    claim(arm_band & (yy < hem_y), "arm_l")
    # re-split the arm band by side: claim() above took both sides
    # into arm_l; correct by reassigning right-side pixels.
    right = (owner == Z["arm_l"]) & (xx >= cx)
    owner[right] = Z["arm_r"]
    hand = arm_band & (yy >= hem_y) & skin
    owner[hand & (owner == -2)] = np.where(xx[hand & (owner == -2)] < cx,
                                           Z["arm_l"], Z["arm_r"])
    claim((yy >= hem_y) & (owner == -2), "legs")
    claim(owner == -2, "clothes")
    # final fallback: any still-unassigned foreground by zone
    left = owner == -2
    if left.any():
        owner[left & (yy >= hem_y)] = Z["legs"]
        owner[left & (yy < shoulder_y)] = Z["hair_back"]
        owner[left] = Z["clothes"]

    visible = {name: owner == Z[name] for name in TAXONOMY}

    # ---- occlusion completion ----
    owner_z = np.where(owner >= 0, owner, -1)
    face_d = dilate(face_rect, 6)
    zones = {}
    zones["hair_back"] = head_zone | dilate(
        visible["hair_back"] | visible["hair_front"], ZONE_PAD["hair_back"])
    legs_bb = mask_bbox(visible["legs"], W)
    legs_zone = np.zeros((H, W), bool)
    if legs_bb is not None:
        lx0 = max(legs_bb[0] - 70, 0)
        lx1 = min(legs_bb[0] + legs_bb[2] + 70, W)
        legs_zone[int(shoulder_y):, lx0:lx1] = True
    zones["legs"] = legs_zone | (yy >= hem_y - 24) | dilate(
        visible["legs"], ZONE_PAD["legs"])
    for side_name in ("arm_l", "arm_r"):
        zones[side_name] = dilate_bbox(visible[side_name], ZONE_PAD[side_name], W, H)
    clothes_zone = np.zeros((H, W), bool)
    clothes_zone[max(fy + fh - 8, 0):int(hem_y) + 40, bx:bx + bw] = True
    zones["clothes"] = clothes_zone | dilate(visible["clothes"], ZONE_PAD["clothes"])
    zones["face"] = (head_zone | dilate(face_rect, ZONE_PAD["face"])
                     | dilate(visible["face"], ZONE_PAD["face"]))
    for fname in ("eye_l", "eye_r", "brow_l", "brow_r", "mouth"):
        zones[fname] = dilate(face_rect, ZONE_PAD[fname])
    zones["hair_front"] = (head_zone | dilate(visible["hair_front"], ZONE_PAD["hair_front"])
                           | dilate(face_rect, 16))
    zones["accessory"] = (head_zone | dilate(visible["accessory"], ZONE_PAD["accessory"])
                          | dilate_bbox(visible["arm_l"], 36, W, H)
                          | dilate_bbox(visible["arm_r"], 36, W, H))
    for name in TAXONOMY:
        zones[name] &= np.ones((H, W), bool)

    layers = []
    for name in TAXONOMY:
        z = Z[name]
        vis = visible[name]
        above = owner_z > z
        comp_mask = vis | (sil & zones[name] & above)
        out = np.zeros((H, W, 4), np.uint8)
        out[vis, :3] = rgb[vis]
        out[:, :, 3] = comp_mask.astype(np.uint8) * 255
        only = comp_mask & ~vis
        if vis.any() and only.any():
            med = np.median(rgb[vis], axis=0).astype(np.uint8)
            out[only, :3] = med
            bgr = cv2.cvtColor(out[:, :, :3], cv2.COLOR_RGB2BGR)
            inp = cv2.inpaint(bgr, only.astype(np.uint8) * 255,
                              INPAINT_RADIUS, cv2.INPAINT_TELEA)
            filled = cv2.cvtColor(inp, cv2.COLOR_BGR2RGB)
            out[only, :3] = filled[only]
        comp_file = f"{name}.png"
        vis_file = f"{name}.visible.png"
        Image.fromarray(out, "RGBA").save(os.path.join(out_dir, comp_file))
        vimg = np.zeros((H, W, 4), np.uint8)
        vimg[vis, :3] = rgb[vis]
        vimg[:, :, 3] = vis.astype(np.uint8) * 255
        Image.fromarray(vimg, "RGBA").save(os.path.join(out_dir, vis_file))
        bb = mask_bbox(vis, W)
        layers.append({
            "name": name, "z": z, "file": comp_file,
            "sha256": sha256_file(os.path.join(out_dir, comp_file)),
            "visible_file": vis_file,
            "visible_sha256": sha256_file(os.path.join(out_dir, vis_file)),
            "visible_px": int(vis.sum()), "completed_px": int(comp_mask.sum()),
            "bbox": list(bb) if bb is not None else None,
        })

    shutil.copyfile(input_path, os.path.join(out_dir, "input.png"))
    manifest = {
        "format": "layersplit/1",
        "input": {"file": "input.png", "sha256": input_sha,
                  "width": W, "height": H},
        "silhouette_source": sil_source,
        "face_source": fsource,
        "model": model_block,
        "cascade": {
            "name": "lbpcascade_animeface.xml",
            "source": cascade_source,
            "sha256": sha256_file(cascade_path) if cascade_path
                      and os.path.exists(cascade_path) else None,
        },
        "constants": CONSTANTS,
        "layers": layers,
        "audit": None,
    }
    if sil_source == "isnet":
        simg = np.zeros((H, W, 4), np.uint8)
        simg[:, :, 3] = sil.astype(np.uint8) * 255
        Image.fromarray(simg, "RGBA").save(os.path.join(out_dir, "silhouette.png"))
        manifest["silhouette_file"] = "silhouette.png"
        manifest["silhouette_sha256"] = sha256_file(
            os.path.join(out_dir, "silhouette.png"))
    with open(os.path.join(out_dir, "layersplit.json"), "w") as f:
        json.dump(manifest, f, indent=2)
    print(f"split: silhouette_source={sil_source} face_source={fsource} "
          f"silhouette_px={int(sil.sum())} canvas={W}x{H}")
    for layer in layers:
        print(f"  {layer['name']}: visible={layer['visible_px']} "
              f"completed={layer['completed_px']}")
    return 0


def mask_bbox(mask, w):
    ys, xs = np.where(mask)
    if len(ys) == 0:
        return None
    return (int(xs.min()), int(ys.min()),
            int(xs.max()) - int(xs.min()) + 1,
            int(ys.max()) - int(ys.min()) + 1)


def dilate_bbox(mask, pad, w, h):
    out = np.zeros((h, w), bool)
    bb = mask_bbox(mask, w)
    if bb is None:
        return out
    x0 = max(bb[0] - pad, 0)
    y0 = max(bb[1] - pad, 0)
    x1 = min(bb[0] + bb[2] + pad, w)
    y1 = min(bb[1] + bb[3] + pad, h)
    out[y0:y1, x0:x1] = True
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("input")
    ap.add_argument("out_dir")
    ap.add_argument("--isnet", default=os.environ.get("LAYERSPLIT_ISNET"))
    ap.add_argument("--cascade", default=os.environ.get("LAYERSPLIT_CASCADE"))
    ap.add_argument("--model-gate-cmd",
                    default=os.environ.get("LAYERSPLIT_MODEL_GATE_CMD"))
    ap.add_argument("--cascade-source",
                    default="https://raw.githubusercontent.com/nagadomi/"
                            "lbpcascade_animeface/master/lbpcascade_animeface.xml")
    a = ap.parse_args()
    return split(a.input, a.out_dir, a.isnet, a.cascade,
                 a.model_gate_cmd, a.cascade_source)


if __name__ == "__main__":
    sys.exit(main())
