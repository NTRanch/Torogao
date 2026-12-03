#!/usr/bin/env python3
"""derive_pen3 — derivation tool for posed-envelope/3 artefacts.

Emits a posed-envelope/3 artefact directory (artefact.json,
basis.f64le, model.bin) from frozen scene demands, following
DESIGN.md (posed-envelope-pose-dependent-20261203) section 1.2:
delta fields factored as an SVD basis of per-(vertex, frame)
oracle fields x a frozen pose->weights function. The weight
function is a tiny MLP in deformer-approx/1's shape with the
estate's rest-vanishing construction: inputs are rest-relative
rotation vectors of the driving joint chain; the feature
expansion vanishes at 0 componentwise; the network carries NO
bias terms (b1 = b2 = 0 structurally), so w(rest) = 0
identically, not by measurement.

Head fitting (pinned algorithm; a twin derivation on the
same host must be byte-identical -- cross-host, the fit
reproduces numerically but not byte-exactly: BLAS/LAPACK
ulp differences move W2 at the 1e-10 level; T2 control vi,
T2-RECORD.md):
  - W1 is drawn from splitmix64(seed) uniforms via Box-Muller,
    scaled by 1/sqrt(F); seed is a format constant (SPEC.md).
  - The output layer W2 is the ridge least-squares solution
    min ||Phi W2 - Wp||^2 + lam ||W2||^2 over ALL frames of the
    fitting scenes, where Phi is the tanh hidden activation
    matrix, Wp the SVD-projected oracle weights (0 on frames
    with no demands), and lam = 1e-6 * trace(Phi^T Phi) / H.

Demand collection reuses the envelope/2 seat's instruments
verbatim (derive_envelope2.py's demand model; pershell census
code) so derivation and gate share one instrument family.
Demands are cached (npz + header json) keyed by garment sha256
and scene freeze hashes; a cache hit skips collection.

Usage: derive_pen3.py <seat-dir> <artefact-out-dir> [k ...]
  seat-dir holds demands_cache.npz / demands_cache.json.
  k ladder defaults to 4 8.
"""
import hashlib
import json
import os
import sys
import time

import numpy as np
from scipy.spatial import cKDTree

sys.path.insert(0, "/home/phaedrus/.local/share/pax/capstone-20261202/p3h")
sys.path.insert(0, "/home/phaedrus/.local/share/pax/prima-armhole-20261202/tools")
sys.path.insert(0, "/home/phaedrus/.local/share/pax/envelope2-20261203/tools")
from glbkit import Glb, evaluate_clip, trs_matrix  # noqa: E402
from pershell_lib import _closest_dist_to_tris  # noqa: E402
from pershell_census import skin_node, garment_skin, points_inside_indexed  # noqa: E402
from fit_sim import closest_point_on_soup, rotvec  # noqa: E402

TARGET = 0.001
CAND = 0.015
GARMENT = ("/home/phaedrus/.local/share/pax/densified-gate-20261202/out/"
           "strip_prima_v4_a/garment.glb")
BODY = "/home/phaedrus/.local/share/pax/ao-adoption-20261202/r2/prima_flip_successor.glb"
SCENES = [
    ("/home/phaedrus/.local/share/pax/capstone-20261202/p3f/scene-integrated-frozen2.json",
     "capstone-47f77eaf", "Prima_Body_Arm_L"),
    ("/home/phaedrus/.local/share/pax/capstone-20261202/p3f/scene-integrated-frozen2.json",
     "capstone-47f77eaf", "Prima_Body_Arm_R"),
    ("/home/phaedrus/.local/share/pax/lane-ga-20261202/scene-frozen.json",
     "embrace-9cd2b4ec", "Prima_Body_Arm_L"),
    ("/home/phaedrus/.local/share/pax/lane-ga-20261202/scene-frozen.json",
     "embrace-9cd2b4ec", "Prima_Body_Arm_R"),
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
    """x: (..., 9) rest-relative rotvec components. Returns
    (..., 27): per input [u, u^3, sin(pi u)], u = x / scale.
    Every component vanishes at x = 0."""
    u = x / scale
    return np.concatenate([u, u ** 3, np.sin(np.pi * u)], axis=-1)


def collect_scene_demands(garment, body, scene_path, shell_names):
    """fit_sim Phase A, generalised to a scene + shell set.
    Returns (demands, features, frames): demands maps
    vert -> list of (frame_index_global_placeholder, M, u) with
    frame indices local to this scene's range."""
    scene = json.load(open(scene_path))
    inst = [i for i in scene["instances"] if i["id"] == "prima"][0]
    pl = inst["placement"]
    placement = trs_matrix(pl["translation"],
                           np.asarray(pl["rotation"], dtype=float),
                           [1.0, 1.0, 1.0])
    clip = inst["clip"]
    start, end = scene["range"]["start"], scene["range"]["end"]
    frames = list(range(start, end + 1))
    F = len(frames)
    shell_idx = {n.get("name"): ni for ni, n in enumerate(body.nodes)
                 if "mesh" in n and n.get("name") in shell_names}
    rest_q = {}
    for name in ARM_BONES:
        node = body.nodes[body.name_to_idx[name]]
        rest_q[name] = np.asarray(node.get("rotation", [0, 0, 0, 1]),
                                  dtype=float)

    pose0 = evaluate_clip(clip, start)
    gw0 = garment.fk(pose0, placement)
    _, prims, bind_pos = garment_skin(garment, gw0)
    prim0 = garment.json["meshes"][0]["primitives"][0]
    jts = garment.accessor(prim0["attributes"]["JOINTS_0"]).astype(int)
    wts = garment.accessor(prim0["attributes"]["WEIGHTS_0"])

    def pose_features(pose):
        feats = []
        for name in ARM_BONES:
            q = None
            for (kind, nm, prop), val in pose.items():
                if nm == name and prop == "rotation":
                    q = np.asarray(val, dtype=float)
                    break
            if q is None:
                q = rest_q[name]
            qr = q / np.linalg.norm(q)
            rr = rest_q[name] / np.linalg.norm(rest_q[name])
            x, y, z, w = qr
            a, b, c, d = rr
            rel = np.array([
                w * (-a) + x * d + y * (-c) - z * (-b),
                w * (-b) - x * (-c) + y * d + z * (-a),
                w * (-c) + x * (-b) - y * (-a) + z * d,
                w * d + x * a + y * b + z * c])
            feats.append(rotvec(rel))
        return np.concatenate(feats)

    demands = {}
    features = np.zeros((F, 9))
    for fi, f in enumerate(frames):
        pose = evaluate_clip(clip, f)
        features[fi] = pose_features(pose)
        bw = body.fk(pose, placement)
        gw = garment.fk(pose, placement)
        gpos, _, _ = garment_skin(garment, gw)
        skin_mats = np.array([gw[garment.joints[j]] @ garment.ibm[j]
                              for j in range(len(garment.joints))])
        for shell_name in shell_names:
            sverts, stris = skin_node(body, bw, shell_idx[shell_name])
            tree = cKDTree(sverts)
            dist, _ = tree.query(gpos, k=1)
            cand = np.where(dist < CAND)[0]
            if len(cand) == 0:
                continue
            tris_xyz = sverts[stris]
            inside = points_inside_indexed(gpos[cand], sverts, stris)
            dclose = _closest_dist_to_tris(gpos[cand], tris_xyz)
            sd = np.where(inside, -dclose, dclose)
            bad = np.where(sd < TARGET)[0]
            for bi in bad:
                vi = int(cand[bi])
                p = gpos[vi]
                cpnt, dlen = closest_point_on_soup(p, tris_xyz)
                if dlen < 1e-12:
                    continue
                u = (cpnt - p) / dlen * (TARGET - float(sd[bi]))
                M = np.zeros((3, 3))
                for k in range(4):
                    M += wts[vi, k] * skin_mats[jts[vi, k]][:3, :3]
                demands.setdefault(vi, []).append((fi, M, u))
        if fi % 48 == 0:
            print(f"  frame {f} done, support "
                  f"{len(demands)}", flush=True)
    return demands, features, frames, scene["freeze"]["sha256"]


def main():
    seat = sys.argv[1]
    out_dir = sys.argv[2]
    ladder = [int(x) for x in sys.argv[3:]] or [4, 8]
    t0 = time.time()
    os.makedirs(seat, exist_ok=True)
    os.makedirs(out_dir, exist_ok=True)
    garment_sha = sha256_file(GARMENT)
    scene_files = sorted({p for p, _, _ in SCENES})
    freezes = {p: json.load(open(p))["freeze"]["sha256"]
               for p in scene_files}
    cache_npz = os.path.join(seat, "demands_cache.npz")
    cache_hdr = os.path.join(seat, "demands_cache.json")
    want_hdr = {"garment_sha256": garment_sha,
                "scene_freezes": freezes,
                "target_m": TARGET, "candidate_m": CAND}
    have = None
    if os.path.exists(cache_npz) and os.path.exists(cache_hdr):
        have = json.load(open(cache_hdr))
    garment = Glb(GARMENT)
    body = Glb(BODY)

    scene_names = []
    for _, n, _ in SCENES:
        if n not in scene_names:
            scene_names.append(n)

    if have == want_hdr:
        print("demands cache HIT", flush=True)
        z = np.load(cache_npz)
        support = [int(v) for v in z["support"]]
        features = z["features"]            # (Ftot, 9)
        scene_of_frame = z["scene_of_frame"]
        frame_of_frame = z["frame_of_frame"]
        dem_v = z["dem_v"]; dem_f = z["dem_f"]
        dem_M = z["dem_M"]; dem_u = z["dem_u"]
    else:
        print("demands cache MISS — collecting", flush=True)
        per_scene = {}
        for path, name, shell in SCENES:
            per_scene.setdefault(name, (path, []))[1].append(shell)
        all_features = []
        scene_of_frame = []
        frame_of_frame = []
        rows_v, rows_f, rows_M, rows_u = [], [], [], []
        support_set = set()
        goff = 0
        for name in scene_names:
            path, shells = per_scene[name]
            print(f"collecting {name} shells {shells}", flush=True)
            dem, feats, frames, _fr = collect_scene_demands(
                garment, body, path, shells)
            all_features.append(feats)
            scene_of_frame += [scene_names.index(name)] * len(frames)
            frame_of_frame += frames
            for v, lst in dem.items():
                support_set.add(v)
                for fi, M, u in lst:
                    rows_v.append(v)
                    rows_f.append(goff + fi)
                    rows_M.append(M)
                    rows_u.append(u)
            goff += len(frames)
            print(f"  {name}: frames {len(frames)}, support so far "
                  f"{len(support_set)}, demands so far {len(rows_v)}, "
                  f"{time.time()-t0:.0f}s", flush=True)
        features = np.concatenate(all_features, axis=0)
        scene_of_frame = np.array(scene_of_frame)
        frame_of_frame = np.array(frame_of_frame)
        support = sorted(support_set)
        dem_v = np.array(rows_v); dem_f = np.array(rows_f)
        dem_M = np.array(rows_M); dem_u = np.array(rows_u)
        np.savez(cache_npz, support=np.array(support),
                 features=features, scene_of_frame=scene_of_frame,
                 frame_of_frame=frame_of_frame, dem_v=dem_v,
                 dem_f=dem_f, dem_M=dem_M, dem_u=dem_u)
        json.dump(want_hdr, open(cache_hdr, "w"), indent=1)
        print(f"cache written: {time.time()-t0:.0f}s", flush=True)

    Ftot = features.shape[0]
    S = len(support)
    sidx = {v: i for i, v in enumerate(support)}
    print(f"frames {Ftot}, support {S}, demands {len(dem_v)}",
          flush=True)

    # ---- oracle fields per (frame, support vert): stack all
    # demands at the same (v, f) into one least-squares solve.
    from collections import defaultdict
    by_vf = defaultdict(list)
    for r in range(len(dem_v)):
        by_vf[(int(dem_v[r]), int(dem_f[r]))].append(r)
    grazing = sorted({f for (_, f) in by_vf})
    G = len(grazing)
    gidx = {f: i for i, f in enumerate(grazing)}
    Fmat = np.zeros((S * 3, G))
    for (v, f), rows in by_vf.items():
        A = np.concatenate([dem_M[r] for r in rows], axis=0)
        uu = np.concatenate([dem_u[r] for r in rows], axis=0)
        sol, *_ = np.linalg.lstsq(A, uu, rcond=None)
        si = sidx[v]
        Fmat[si * 3:si * 3 + 3, gidx[f]] = sol
    print(f"oracle done: grazing frames {G}, {time.time()-t0:.0f}s",
          flush=True)

    U, sv, _ = np.linalg.svd(Fmat, full_matrices=False)
    for k in range(U.shape[1]):
        j = int(np.argmax(np.abs(U[:, k])))
        if U[j, k] < 0:
            U[:, k] = -U[:, k]

    lo = features.min(axis=0)
    hi = features.max(axis=0)
    scale = np.maximum(np.abs(lo), np.abs(hi))
    scale = np.where(scale > 0, scale, 1.0)
    Phi_feats = expand_features(features, lo, hi, scale)
    Fdim = Phi_feats.shape[1]
    W1 = draw_w1(Fdim, HIDDEN, W1_SEED)
    Hact = np.tanh(Phi_feats @ W1)          # (Ftot, H), b1 = 0
    lam = RIDGE_REL * float(np.trace(Hact.T @ Hact)) / HIDDEN

    ladder_rows = []
    fits = {}
    for k in ladder:
        Uk = U[:, :k]
        Wp = np.zeros((k, Ftot))
        Wp[:, grazing] = Uk.T @ Fmat        # projected weights
        A = Hact.T @ Hact + lam * np.eye(HIDDEN)
        W2 = np.linalg.solve(A, Hact.T @ Wp.T)   # (H, k), b2 = 0
        What = (Hact @ W2).T                     # (k, Ftot)
        # field-space error on grazing frames
        D_pred = (Uk @ What[:, grazing]).T.reshape(G, S, 3)
        D_or = Fmat.T.reshape(G, S, 3)
        rmse = float(np.sqrt(np.mean((D_pred - D_or) ** 2)))
        maxd = float(np.linalg.norm(D_pred, axis=2).max())
        ss_res = np.sum((Wp[:, grazing] - What[:, grazing]) ** 2,
                        axis=1)
        ss_tot = np.sum(Wp[:, grazing] ** 2, axis=1)
        r2 = 1.0 - ss_res / np.where(ss_tot > 0, ss_tot, 1.0)
        ladder_rows.append({"k": k, "field_rmse_m": rmse,
                            "max_delta_m": maxd,
                            "weight_r2": [float(x) for x in r2]})
        fits[k] = (Uk, Wp, W2, What)
        print(f"k={k}: rmse {rmse*1000:.4f} mm, max|d| "
              f"{maxd*1000:.3f} mm, R2 {[round(float(x),3) for x in r2]}",
              flush=True)
    # ladder rule: lowest field RMSE wins; a k whose max|delta|
    # exceeds 1.5x the oracle max|delta| is disqualified (tail
    # discipline, DESIGN section 3 amendment).
    oracle_maxd = float(np.linalg.norm(
        Fmat.T.reshape(G, S, 3), axis=2).max())
    ok = [r for r in ladder_rows if r["max_delta_m"] <= 1.5 * oracle_maxd]
    chosen = min(ok or ladder_rows, key=lambda r: r["field_rmse_m"])
    k = chosen["k"]
    Uk, Wp, W2, What = fits[k]
    print(f"chosen k={k} (oracle max|d| {oracle_maxd*1000:.3f} mm)",
          flush=True)

    basis = np.ascontiguousarray(Uk.T.reshape(k, S, 3))
    basis_bytes = basis.astype("<f8").tobytes()
    basis_sha = hashlib.sha256(basis_bytes).hexdigest()

    import struct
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

    weight_ranges = [[float(What[i].min()), float(What[i].max())]
                     for i in range(k)]
    scene_meta = []
    for si, name in enumerate(scene_names):
        mask = scene_of_frame == si
        scene_meta.append({
            "name": name,
            "freeze_sha256": freezes[
                [p for p, n, _ in SCENES if n == name][0]],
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
        "fit": {"demands": int(len(dem_v)),
                "support_vertices": S,
                "oracle_max_delta_m": oracle_maxd,
                "ladder": ladder_rows,
                "chosen_k": k,
                "weight_ranges": weight_ranges,
                "max_delta_m": chosen["max_delta_m"],
                "field_rmse_m": chosen["field_rmse_m"]},
        "envelope": None,
    }
    with open(os.path.join(out_dir, "artefact.json"), "w") as fh:
        json.dump(manifest, fh, indent=1, sort_keys=True)
    report = {"artefact_dir": out_dir, "garment_sha256": garment_sha,
              "frames_total": int(Ftot), "support": S,
              "demands": int(len(dem_v)), "grazing_frames": G,
              "ladder": ladder_rows, "chosen_k": k,
              "basis_sha256": basis_sha, "model_sha256": model_sha,
              "elapsed_s": time.time() - t0}
    with open(os.path.join(out_dir, "fit-report.json"), "w") as fh:
        json.dump(report, fh, indent=1)
    print(json.dumps(report, indent=1))
    print(f"done {time.time()-t0:.0f}s", flush=True)


if __name__ == "__main__":
    main()
