#!/usr/bin/env python3
"""derive_pen3x — derivation tool for posed-envelope/3
payload-version-2 artefacts (per-shell / dual-chain format
revision; SPEC.md "Payload PEN3 version 2",
FORMAT-REVISION-RECORD.md).

The v1 pinned algorithm (derive_pen3.py / derive_pen3_
holdout.py) applied per block: each block is an independent
v1-shaped field over its own shell's support, fitted from
that shell's demand rows only, driven by its own chain's
features. Demand attribution (which shell owns each cache
row) and the right chain's features come from
attribute_demands.py's output beside the cache — the cache
itself merges shells and stores only the left chain's
features, and is read, never written.

Modes:
  production — fit on all frames of both scenes.
  holdout    — fit restricted to one scene's frames at one
               index parity (the T2 split rule, unchanged);
               the manifest carries envelope: null and a
               fit.holdout block; a block whose fitting
               subset holds no demand against its shell is
               omitted (SPEC v2, derivation).

Per block: support = vertices with >= 1 attributed demand
in scope; oracle fields = stacked least-squares per
(vertex, frame) over the block's rows; SVD basis with the
v1 sign convention; W1 from splitmix64(20261203) via
Box-Muller scaled 1/sqrt(F); W2 the ridge solution with
lam = 1e-6 * trace(Phi^T Phi) / H over the fitting frames;
k ladder (default 4 8) under v1's selection rule (lowest
field RMSE; a k whose max |delta| exceeds 1.5x the BLOCK's
oracle max |delta| is disqualified).

Usage:
  derive_pen3x.py <pen3-seat> <rev-seat> <out-dir> [k ...]
  derive_pen3x.py <pen3-seat> <rev-seat> <out-dir>
                  --holdout <scene-name> <even|odd> [k ...]
  pen3-seat holds demands_cache.npz/.json; rev-seat holds
  attribution.npz (attribute_demands.py).
"""
import hashlib
import json
import os
import struct
import sys
import time
from collections import defaultdict

import numpy as np

TARGET = 0.001
CAND = 0.015
GARMENT = ("/home/phaedrus/.local/share/pax/densified-gate-20261202/out/"
           "strip_prima_v4_a/garment.glb")
SCENES = [
    ("/home/phaedrus/.local/share/pax/capstone-20261202/p3f/scene-integrated-frozen2.json",
     "capstone-47f77eaf"),
    ("/home/phaedrus/.local/share/pax/lane-ga-20261202/scene-frozen.json",
     "embrace-9cd2b4ec"),
]
BLOCKS = [
    {"name": "arm_l", "shell": "Prima_Body_Arm_L", "shell_idx": 0,
     "feat_off": 0,
     "chain": ["mixamorig:LeftShoulder", "mixamorig:LeftArm",
               "mixamorig:LeftForeArm"]},
    {"name": "arm_r", "shell": "Prima_Body_Arm_R", "shell_idx": 1,
     "feat_off": 9,
     "chain": ["mixamorig:RightShoulder", "mixamorig:RightArm",
               "mixamorig:RightForeArm"]},
]
W1_SEED = 20261203
HIDDEN = 16
RIDGE_REL = 1e-6
DELTA_SHA = "c58699a638a5dab6f20730b717a70a0c915eda3a69244a24b6cb0f2227c08283"


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def splitmix64_stream(seed):
    state = seed & 0xFFFFFFFFFFFFFFFF
    while True:
        state = (state + 0x9E3779B97F4A7C15) & 0xFFFFFFFFFFFFFFFF
        z = state
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & 0xFFFFFFFFFFFFFFFF
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & 0xFFFFFFFFFFFFFFFF
        yield (z ^ (z >> 31)) / 18446744073709551616.0


def draw_w1(fdim, hidden, seed):
    gen = splitmix64_stream(seed)
    n = fdim * hidden
    vals = []
    while len(vals) < n:
        u1 = max(next(gen), 1e-300)
        u2 = next(gen)
        r = np.sqrt(-2.0 * np.log(u1))
        vals.append(r * np.cos(2.0 * np.pi * u2))
        if len(vals) < n:
            vals.append(r * np.sin(2.0 * np.pi * u2))
    return (np.array(vals[:n]) / np.sqrt(fdim)).reshape(fdim, hidden)


def expand_features(x, lo, hi, scale):
    u = x / scale
    return np.concatenate([u, u ** 3, np.sin(np.pi * u)], axis=-1)


def fit_block(name, rows_v, rows_f, rows_M, rows_u, feats9,
              fit_frames, ladder):
    """One block's pinned fit. rows_* are the block's demand
    rows (already restricted to fitting frames); feats9 is
    (len(fit_frames), 9) — the block chain's features over
    the fitting frames, in fit_frames order."""
    fpos = {f: i for i, f in enumerate(fit_frames)}
    support = sorted({int(v) for v in rows_v})
    S = len(support)
    sidx = {v: i for i, v in enumerate(support)}
    by_vf = defaultdict(list)
    for r in range(len(rows_v)):
        by_vf[(int(rows_v[r]), int(rows_f[r]))].append(r)
    grazing = sorted({f for (_, f) in by_vf})
    G = len(grazing)
    gidx = {f: i for i, f in enumerate(grazing)}
    Fmat = np.zeros((S * 3, G))
    for (v, f), rows in by_vf.items():
        A = np.concatenate([rows_M[r] for r in rows], axis=0)
        uu = np.concatenate([rows_u[r] for r in rows], axis=0)
        sol, *_ = np.linalg.lstsq(A, uu, rcond=None)
        si = sidx[v]
        Fmat[si * 3:si * 3 + 3, gidx[f]] = sol
    print(f"  block {name}: support {S}, demands {len(rows_v)}, "
          f"grazing frames {G}", flush=True)

    U, sv, _ = np.linalg.svd(Fmat, full_matrices=False)
    for k in range(U.shape[1]):
        j = int(np.argmax(np.abs(U[:, k])))
        if U[j, k] < 0:
            U[:, k] = -U[:, k]

    lo = feats9.min(axis=0)
    hi = feats9.max(axis=0)
    scale = np.maximum(np.abs(lo), np.abs(hi))
    scale = np.where(scale > 0, scale, 1.0)
    Phi = expand_features(feats9, lo, hi, scale)
    Fdim = Phi.shape[1]
    W1 = draw_w1(Fdim, HIDDEN, W1_SEED)
    Hact = np.tanh(Phi @ W1)
    lam = RIDGE_REL * float(np.trace(Hact.T @ Hact)) / HIDDEN
    Ff = len(fit_frames)

    ladder_rows = []
    fits = {}
    for k in ladder:
        Uk = U[:, :k]
        Wp = np.zeros((k, Ff))
        for f in grazing:
            Wp[:, fpos[f]] = (Uk.T @ Fmat)[:, gidx[f]]
        A = Hact.T @ Hact + lam * np.eye(HIDDEN)
        W2 = np.linalg.solve(A, Hact.T @ Wp.T)
        What = (Hact @ W2).T
        graz_pos = [fpos[f] for f in grazing]
        D_pred = (Uk @ What[:, graz_pos]).T.reshape(G, S, 3)
        D_or = Fmat.T.reshape(G, S, 3)
        rmse = float(np.sqrt(np.mean((D_pred - D_or) ** 2)))
        maxd = float(np.linalg.norm(D_pred, axis=2).max())
        ss_res = np.sum((Wp[:, graz_pos] - What[:, graz_pos]) ** 2,
                        axis=1)
        ss_tot = np.sum(Wp[:, graz_pos] ** 2, axis=1)
        r2 = 1.0 - ss_res / np.where(ss_tot > 0, ss_tot, 1.0)
        ladder_rows.append({"k": k, "field_rmse_m": rmse,
                            "max_delta_m": maxd,
                            "weight_r2": [float(x) for x in r2]})
        fits[k] = (Uk, W2, What)
        print(f"    k={k}: rmse {rmse*1000:.4f} mm, max|d| "
              f"{maxd*1000:.3f} mm", flush=True)
    oracle_maxd = float(np.linalg.norm(
        Fmat.T.reshape(G, S, 3), axis=2).max())
    ok = [r for r in ladder_rows if r["max_delta_m"] <= 1.5 * oracle_maxd]
    chosen = min(ok or ladder_rows, key=lambda r: r["field_rmse_m"])
    k = chosen["k"]
    Uk, W2, What = fits[k]
    print(f"    chosen k={k} (block oracle max|d| "
          f"{oracle_maxd*1000:.3f} mm)", flush=True)
    basis = np.ascontiguousarray(Uk.T.reshape(k, S, 3))
    basis_bytes = basis.astype("<f8").tobytes()
    return {
        "support": support, "grazing": grazing,
        "demands": int(len(rows_v)),
        "oracle_max_delta_m": oracle_maxd,
        "ladder": ladder_rows, "chosen": chosen, "k": k,
        "lo": lo, "hi": hi, "scale": scale, "W1": W1, "W2": W2,
        "ridge_lambda": lam,
        "weight_ranges": [[float(What[i].min()), float(What[i].max())]
                          for i in range(k)],
        "basis_bytes": basis_bytes,
        "basis_sha256": hashlib.sha256(basis_bytes).hexdigest(),
    }


def main():
    args = sys.argv[1:]
    seat, rev_seat, out_dir = args[0], args[1], args[2]
    rest = args[3:]
    holdout = None
    if rest and rest[0] == "--holdout":
        holdout = (rest[1], rest[2])
        assert rest[2] in ("even", "odd")
        rest = rest[3:]
    ladder = [int(x) for x in rest] or [4, 8]
    t0 = time.time()
    os.makedirs(out_dir, exist_ok=True)

    garment_sha = sha256_file(GARMENT)
    freezes = {p: json.load(open(p))["freeze"]["sha256"]
               for p, _ in SCENES}
    want_hdr = {"garment_sha256": garment_sha,
                "scene_freezes": freezes,
                "target_m": TARGET, "candidate_m": CAND}
    have = json.load(open(os.path.join(seat, "demands_cache.json")))
    assert have == want_hdr, "demands cache header mismatch — refuse"
    z = np.load(os.path.join(seat, "demands_cache.npz"))
    scene_of_frame = z["scene_of_frame"]
    frame_of_frame = z["frame_of_frame"]
    dem_v = z["dem_v"]; dem_f = z["dem_f"]
    dem_M = z["dem_M"]; dem_u = z["dem_u"]
    az = np.load(os.path.join(rev_seat, "attribution.npz"))
    row_shell = az["row_shell"]
    features18 = az["features18"]
    assert (row_shell >= 0).all(), "unattributed demand rows — refuse"
    scene_names = [n for _, n in SCENES]
    Ftot = features18.shape[0]

    local_idx = np.zeros(Ftot, dtype=int)
    counters = defaultdict(int)
    for f in range(Ftot):
        s = int(scene_of_frame[f])
        local_idx[f] = counters[s]
        counters[s] += 1
    if holdout is None:
        fit_frames = list(range(Ftot))
        mode = "production (all frames)"
    else:
        fit_scene, parity_name = holdout
        parity = 0 if parity_name == "even" else 1
        fit_si = scene_names.index(fit_scene)
        fit_frames = [f for f in range(Ftot)
                      if int(scene_of_frame[f]) == fit_si
                      and int(local_idx[f]) % 2 == parity]
        mode = f"holdout split: {fit_scene} {parity_name}"
    fit_set = set(fit_frames)
    print(f"fit mode: {mode}: {len(fit_frames)} fitting frames "
          f"of {Ftot}", flush=True)

    blocks_out = []
    fit_blocks = {}
    total_demands = 0
    for blk in BLOCKS:
        keep = np.array([row_shell[r] == blk["shell_idx"]
                         and int(dem_f[r]) in fit_set
                         for r in range(len(dem_v))])
        kv, kf = dem_v[keep], dem_f[keep]
        kM, ku = dem_M[keep], dem_u[keep]
        if len(kv) == 0:
            print(f"  block {blk['name']}: no fitting demands — "
                  f"block omitted", flush=True)
            fit_blocks[blk["name"]] = {"omitted": True,
                                       "reason": "no fitting demands"}
            continue
        off = blk["feat_off"]
        feats9 = features18[fit_frames][:, off:off + 9]
        res = fit_block(blk["name"], kv, kf, kM, ku, feats9,
                        fit_frames, ladder)
        res["blk"] = blk
        blocks_out.append(res)
        total_demands += res["demands"]
        fit_blocks[blk["name"]] = {
            "demands": res["demands"],
            "support_vertices": len(res["support"]),
            "grazing_frames": len(res["grazing"]),
            "oracle_max_delta_m": res["oracle_max_delta_m"],
            "ladder": res["ladder"], "chosen_k": res["k"],
            "weight_ranges": res["weight_ranges"],
            "max_delta_m": res["chosen"]["max_delta_m"],
            "field_rmse_m": res["chosen"]["field_rmse_m"],
            "ridge_lambda": res["ridge_lambda"],
            "basis_sha256": res["basis_sha256"],
        }
    assert blocks_out, "no block fitted — refuse"

    # ---- payload v2 assembly ----
    basis_all = b"".join(r["basis_bytes"] for r in blocks_out)
    basis_file_sha = hashlib.sha256(basis_all).hexdigest()
    mb = bytearray()
    mb += b"PEN3"
    mb += struct.pack("<2I", 2, len(blocks_out))
    for r in blocks_out:
        S = len(r["support"])
        mb += struct.pack("<5I", S, r["k"], HIDDEN, 9, 27)
        for arr in (r["lo"], r["hi"], r["scale"]):
            mb += arr.astype("<f8").tobytes()
        mb += r["W1"].astype("<f8").tobytes()
        mb += r["W2"].astype("<f8").tobytes()
        mb += bytes.fromhex(r["basis_sha256"])
    mb += bytes.fromhex(basis_file_sha)
    model_sha = hashlib.sha256(bytes(mb)).hexdigest()
    with open(os.path.join(out_dir, "basis.f64le"), "wb") as fh:
        fh.write(basis_all)
    with open(os.path.join(out_dir, "model.bin"), "wb") as fh:
        fh.write(bytes(mb))

    # ---- range analysis (holdout only) ----
    range_analysis = None
    if holdout is not None:
        range_analysis = {}
        for si, name in enumerate(scene_names):
            verdict = [f for f in range(Ftot)
                       if int(scene_of_frame[f]) == si
                       and f not in fit_set]
            if not verdict:
                continue
            out_flags = np.zeros(len(verdict), dtype=bool)
            for r in blocks_out:
                off = r["blk"]["feat_off"]
                X = features18[verdict][:, off:off + 9]
                out_flags |= ((X < r["lo"]) | (X > r["hi"])).any(axis=1)
            range_analysis[name] = {
                "verdict_frames": len(verdict),
                "out_of_range_frames": int(out_flags.sum()),
                "out_of_range_frame_numbers":
                    [int(frame_of_frame[f]) for f, bad
                     in zip(verdict, out_flags) if bad],
                "in_range_frame_numbers":
                    [int(frame_of_frame[f]) for f, bad
                     in zip(verdict, out_flags) if not bad],
            }

    # ---- manifest ----
    region_idx = []
    blocks_meta = []
    for r in blocks_out:
        blk = r["blk"]
        region_idx += r["support"]
        blocks_meta.append({
            "name": blk["name"], "shell": blk["shell"],
            "chain": blk["chain"],
            "inputs": [f"{b}.rotvec.{ax}" for b in blk["chain"]
                       for ax in ("x", "y", "z")],
            "region": {"vertex_count": len(r["support"]),
                       "indices": r["support"]},
            "k": r["k"], "hidden": HIDDEN, "feature_dim": 27,
            "basis_sha256": r["basis_sha256"],
        })
    all_grazing = sorted({f for r in blocks_out for f in r["grazing"]})
    scene_meta = []
    for si, name in enumerate(scene_names):
        mask = scene_of_frame == si
        scene_meta.append({
            "name": name,
            "freeze_sha256": freezes[
                [p for p, n in SCENES if n == name][0]],
            "frames": int(mask.sum()),
            "grazing_frames": int(len(
                [f for f in all_grazing if scene_of_frame[f] == si])),
        })
    fit_section = {"demands": int(total_demands),
                   "support_vertices": len(region_idx),
                   "blocks": fit_blocks,
                   "max_delta_m": max(r["chosen"]["max_delta_m"]
                                      for r in blocks_out)}
    if holdout is not None:
        fit_section["holdout"] = {
            "rule": "interleaved parity split within the fit "
                    "scene; the other scene is wholly held out",
            "fit_scene": holdout[0], "fit_parity": holdout[1],
            "fit_frames": len(fit_frames),
        }
    manifest = {
        "format": "posed-envelope/3",
        "garment_glb_sha256": garment_sha,
        "base_field": {"format": "posed-envelope/2",
                       "delta_sha256": DELTA_SHA},
        "region": {"vertex_count": len(region_idx),
                   "indices": region_idx},
        "blocks": blocks_meta,
        "fitted_states": ["worn"],
        "scenes": scene_meta,
        "model": {"payload": "PEN3", "version": 2,
                  "basis_sha256": basis_file_sha,
                  "model_sha256": model_sha},
        "fit": fit_section,
        "envelope": None,
    }
    with open(os.path.join(out_dir, "artefact.json"), "w") as fh:
        json.dump(manifest, fh, indent=1, sort_keys=True)
    report = {"artefact_dir": out_dir, "mode": mode,
              "garment_sha256": garment_sha,
              "fit_frames": len(fit_frames),
              "blocks": {r["blk"]["name"]:
                         {"support": len(r["support"]),
                          "demands": r["demands"],
                          "chosen_k": r["k"],
                          "basis_sha256": r["basis_sha256"]}
                         for r in blocks_out},
              "omitted_blocks": [b["name"] for b in BLOCKS
                                 if fit_blocks[b["name"]].get(
                                     "omitted")],
              "basis_sha256": basis_file_sha,
              "model_sha256": model_sha,
              "range_analysis": range_analysis,
              "elapsed_s": time.time() - t0}
    with open(os.path.join(out_dir, "fit-report.json"), "w") as fh:
        json.dump(report, fh, indent=1)
    print(json.dumps(report, indent=1))
    print(f"done {time.time()-t0:.0f}s", flush=True)


if __name__ == "__main__":
    main()
