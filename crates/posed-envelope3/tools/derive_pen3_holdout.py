#!/usr/bin/env python3
"""derive_pen3_holdout — held-out split derivation for
posed-envelope/3 envelope confirmation (DESIGN.md section 4.3
tranche T2).

Fits a posed-envelope/3 artefact on a SUBSET of the cached
demands — one scene's frames at one index parity — using exactly
derive_pen3.py's pinned algorithm (same oracle solve, SVD sign
convention, feature expansion, seeded W1, ridge law, k ladder
rule), restricted to the fitting frames:

  - support = vertices with at least one demand in a fitting
    frame (a vertex the fitting subset never grazes carries no
    basis row — the honest held-out behaviour);
  - oracle fields, SVD basis, input lo/hi/scale, ridge target
    and lambda are all computed from fitting frames only;
  - the emitted manifest carries envelope: null (report-mode
    censuses only) and a fit.holdout block naming the split
    rule, so the split artefact can never be mistaken for the
    production artefact.

The demands cache is read, never written. The fit report adds a
range analysis: how many verdict (non-fitting) frames fall
outside the split artefact's fitted input range, per scene —
the PEN3-RANGE law makes a sweep all-or-nothing, so the census
plan needs those numbers before it runs.

Usage: derive_pen3_holdout.py <cache-seat-dir> <out-dir>
       <fit-scene-name> <even|odd> [k ...]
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
ARM_BONES = ["mixamorig:LeftShoulder", "mixamorig:LeftArm",
             "mixamorig:LeftForeArm"]
W1_SEED = 20261203
HIDDEN = 16
RIDGE_REL = 1e-6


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


def main():
    seat = sys.argv[1]
    out_dir = sys.argv[2]
    fit_scene = sys.argv[3]
    parity_name = sys.argv[4]
    assert parity_name in ("even", "odd")
    parity = 0 if parity_name == "even" else 1
    ladder = [int(x) for x in sys.argv[5:]] or [4, 8]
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
    features = z["features"]
    scene_of_frame = z["scene_of_frame"]
    frame_of_frame = z["frame_of_frame"]
    dem_v = z["dem_v"]; dem_f = z["dem_f"]
    dem_M = z["dem_M"]; dem_u = z["dem_u"]
    scene_names = [n for _, n in SCENES]
    Ftot = features.shape[0]

    # local (per-scene) frame indices, in cache order
    local_idx = np.zeros(Ftot, dtype=int)
    counters = defaultdict(int)
    for f in range(Ftot):
        s = int(scene_of_frame[f])
        local_idx[f] = counters[s]
        counters[s] += 1
    fit_si = scene_names.index(fit_scene)
    fit_frames = [f for f in range(Ftot)
                  if int(scene_of_frame[f]) == fit_si
                  and int(local_idx[f]) % 2 == parity]
    fit_set = set(fit_frames)
    fpos = {f: i for i, f in enumerate(fit_frames)}
    print(f"fit split: scene {fit_scene} parity {parity_name}: "
          f"{len(fit_frames)} fitting frames of {Ftot}", flush=True)

    keep = np.array([int(f) in fit_set for f in dem_f])
    kv, kf, kM, ku = dem_v[keep], dem_f[keep], dem_M[keep], dem_u[keep]
    support = sorted({int(v) for v in kv})
    S = len(support)
    sidx = {v: i for i, v in enumerate(support)}
    print(f"fitting demands {len(kv)}, support {S}", flush=True)

    by_vf = defaultdict(list)
    for r in range(len(kv)):
        by_vf[(int(kv[r]), int(kf[r]))].append(r)
    grazing = sorted({f for (_, f) in by_vf})
    G = len(grazing)
    gidx = {f: i for i, f in enumerate(grazing)}
    Fmat = np.zeros((S * 3, G))
    for (v, f), rows in by_vf.items():
        A = np.concatenate([kM[r] for r in rows], axis=0)
        uu = np.concatenate([ku[r] for r in rows], axis=0)
        sol, *_ = np.linalg.lstsq(A, uu, rcond=None)
        si = sidx[v]
        Fmat[si * 3:si * 3 + 3, gidx[f]] = sol
    print(f"oracle done: fitting grazing frames {G}", flush=True)

    U, sv, _ = np.linalg.svd(Fmat, full_matrices=False)
    for k in range(U.shape[1]):
        j = int(np.argmax(np.abs(U[:, k])))
        if U[j, k] < 0:
            U[:, k] = -U[:, k]

    Ffit = features[fit_frames]
    lo = Ffit.min(axis=0)
    hi = Ffit.max(axis=0)
    scale = np.maximum(np.abs(lo), np.abs(hi))
    scale = np.where(scale > 0, scale, 1.0)
    Phi_feats = expand_features(Ffit, lo, hi, scale)
    Fdim = Phi_feats.shape[1]
    W1 = draw_w1(Fdim, HIDDEN, W1_SEED)
    Hact = np.tanh(Phi_feats @ W1)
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
        fits[k] = (Uk, Wp, W2, What)
        print(f"k={k}: rmse {rmse*1000:.4f} mm, max|d| "
              f"{maxd*1000:.3f} mm", flush=True)
    oracle_maxd = float(np.linalg.norm(
        Fmat.T.reshape(G, S, 3), axis=2).max())
    ok = [r for r in ladder_rows if r["max_delta_m"] <= 1.5 * oracle_maxd]
    chosen = min(ok or ladder_rows, key=lambda r: r["field_rmse_m"])
    k = chosen["k"]
    Uk, Wp, W2, What = fits[k]
    print(f"chosen k={k} (fitting oracle max|d| "
          f"{oracle_maxd*1000:.3f} mm)", flush=True)

    basis = np.ascontiguousarray(Uk.T.reshape(k, S, 3))
    basis_bytes = basis.astype("<f8").tobytes()
    basis_sha = hashlib.sha256(basis_bytes).hexdigest()
    mb = bytearray()
    mb += b"PEN3"
    mb += struct.pack("<5I", 1, S, k, HIDDEN, 9)
    mb += struct.pack("<I", Fdim)
    for arr in (lo, hi, scale):
        mb += arr.astype("<f8").tobytes()
    mb += W1.astype("<f8").tobytes()
    mb += W2.astype("<f8").tobytes()
    mb += bytes.fromhex(basis_sha)
    model_sha = hashlib.sha256(bytes(mb)).hexdigest()
    with open(os.path.join(out_dir, "basis.f64le"), "wb") as fh:
        fh.write(basis_bytes)
    with open(os.path.join(out_dir, "model.bin"), "wb") as fh:
        fh.write(bytes(mb))

    # range analysis over verdict (non-fitting) frames, per scene
    range_analysis = {}
    for si, name in enumerate(scene_names):
        verdict = [f for f in range(Ftot)
                   if int(scene_of_frame[f]) == si
                   and f not in fit_set]
        if not verdict:
            continue
        X = features[verdict]
        out = (X < lo) | (X > hi)
        per_frame = out.any(axis=1)
        range_analysis[name] = {
            "verdict_frames": len(verdict),
            "out_of_range_frames": int(per_frame.sum()),
            "out_of_range_frame_numbers":
                [int(frame_of_frame[f]) for f, bad
                 in zip(verdict, per_frame) if bad],
            "in_range_frame_numbers":
                [int(frame_of_frame[f]) for f, bad
                 in zip(verdict, per_frame) if not bad],
        }

    weight_ranges = [[float(What[i].min()), float(What[i].max())]
                     for i in range(k)]
    scene_meta = []
    for si, name in enumerate(scene_names):
        mask = scene_of_frame == si
        scene_meta.append({
            "name": name,
            "freeze_sha256": freezes[
                [p for p, n in SCENES if n == name][0]],
            "frames": int(mask.sum()),
            "grazing_frames": int(len(
                [f for f in grazing if scene_of_frame[f] == si])),
        })
    manifest = {
        "format": "posed-envelope/3",
        "garment_glb_sha256": garment_sha,
        "base_field": {"format": "posed-envelope/2",
                       "delta_sha256":
                       "c58699a638a5dab6f20730b717a70a0c915eda3a69244a24b6cb0f2227c08283"},
        "region": {"vertex_count": S, "indices": support},
        "chain": ARM_BONES,
        "inputs": [f"{b}.rotvec.{ax}" for b in ARM_BONES
                   for ax in ("x", "y", "z")],
        "fitted_states": ["worn"],
        "scenes": scene_meta,
        "model": {"payload": "PEN3", "version": 1, "k": k,
                  "hidden": HIDDEN, "feature_dim": Fdim,
                  "w1_seed": W1_SEED, "ridge_lambda": lam,
                  "input_lo": [float(v) for v in lo],
                  "input_hi": [float(v) for v in hi],
                  "input_scale": [float(v) for v in scale],
                  "basis_sha256": basis_sha,
                  "model_sha256": model_sha},
        "fit": {"demands": int(len(kv)),
                "support_vertices": S,
                "oracle_max_delta_m": oracle_maxd,
                "ladder": ladder_rows,
                "chosen_k": k,
                "weight_ranges": weight_ranges,
                "max_delta_m": chosen["max_delta_m"],
                "field_rmse_m": chosen["field_rmse_m"],
                "holdout": {
                    "rule": "interleaved parity split within the "
                            "fit scene; the other scene is wholly "
                            "held out",
                    "fit_scene": fit_scene,
                    "fit_parity": parity_name,
                    "fit_frames": len(fit_frames),
                    "fit_grazing_frames": G,
                }},
        "envelope": None,
    }
    with open(os.path.join(out_dir, "artefact.json"), "w") as fh:
        json.dump(manifest, fh, indent=1, sort_keys=True)
    report = {"artefact_dir": out_dir, "garment_sha256": garment_sha,
              "fit_scene": fit_scene, "fit_parity": parity_name,
              "fit_frames": len(fit_frames),
              "fit_demands": int(len(kv)), "support": S,
              "fit_grazing_frames": G, "ladder": ladder_rows,
              "chosen_k": k, "basis_sha256": basis_sha,
              "model_sha256": model_sha,
              "range_analysis": range_analysis,
              "elapsed_s": time.time() - t0}
    with open(os.path.join(out_dir, "fit-report.json"), "w") as fh:
        json.dump(report, fh, indent=1)
    print(json.dumps(report, indent=1))
    print(f"done {time.time()-t0:.0f}s", flush=True)


if __name__ == "__main__":
    main()
