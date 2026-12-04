#!/usr/bin/env python3
"""attribute_demands — per-shell demand attribution + dual-chain
features for the posed-envelope/3 format revision (per-shell /
dual-chain fields; FORMAT-REVISION-RECORD.md).

The T1 demands cache merges both arm shells' demand rows into
one stream (derive_pen3.py's collect_scene_demands loops shells
inside one call). A per-shell fit needs every cache row's owning
shell, and the dual-chain head needs the right arm chain's
features, which the cache never stored. This tool recomputes
both, exactly, with the collection's own instruments:

  - per (frame, support vertex, shell): the collection's
    signed-distance test (skin_node / points_inside_indexed /
    _closest_dist_to_tris, TARGET bar) and, where it fires, the
    exit demand u (closest_point_on_soup) — restricted to
    (frame, vertex) pairs present in the cache, which changes
    no per-vertex result (every computation is per-vertex);
  - each cache row is matched to the shell whose recomputed u
    agrees (max-abs deviation reported; a row matching no shell
    or both shells is a named discrepancy, counted, never
    silently assigned);
  - features for BOTH chains (left = cache's chain, right =
    mixamorig RightShoulder/RightArm/RightForeArm) via the
    collection's pose_features arithmetic; the left block is
    verified against the cache's stored features (max-abs
    deviation reported).

Outputs (in <out-dir>): attribution.npz (row_shell int8 per
cache row: 0 = Arm_L, 1 = Arm_R; features18 (Ftot, 18) =
[left9, right9] in cache frame order) and
attribution-report.json (counts per (scene, shell), support
per shell, overlap vertices, match deviations, feature check).

The demands cache is read, never written.

Usage: attribute_demands.py <cache-seat-dir> <out-dir>
"""
import hashlib
import json
import os
import sys
import time
from collections import defaultdict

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
     "capstone-47f77eaf", ["Prima_Body_Arm_L", "Prima_Body_Arm_R"]),
    ("/home/phaedrus/.local/share/pax/lane-ga-20261202/scene-frozen.json",
     "embrace-9cd2b4ec", ["Prima_Body_Arm_L", "Prima_Body_Arm_R"]),
]
CHAINS = [
    ["mixamorig:LeftShoulder", "mixamorig:LeftArm",
     "mixamorig:LeftForeArm"],
    ["mixamorig:RightShoulder", "mixamorig:RightArm",
     "mixamorig:RightForeArm"],
]
SHELLS = ["Prima_Body_Arm_L", "Prima_Body_Arm_R"]


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main():
    seat = sys.argv[1]
    out_dir = sys.argv[2]
    t0 = time.time()
    os.makedirs(out_dir, exist_ok=True)

    garment_sha = sha256_file(GARMENT)
    freezes = {p: json.load(open(p))["freeze"]["sha256"]
               for p, _, _ in SCENES}
    want_hdr = {"garment_sha256": garment_sha,
                "scene_freezes": freezes,
                "target_m": TARGET, "candidate_m": CAND}
    have = json.load(open(os.path.join(seat, "demands_cache.json")))
    assert have == want_hdr, "demands cache header mismatch — refuse"
    z = np.load(os.path.join(seat, "demands_cache.npz"))
    support = [int(v) for v in z["support"]]
    cache_feats = z["features"]
    scene_of_frame = z["scene_of_frame"]
    dem_v = z["dem_v"]; dem_f = z["dem_f"]
    dem_M = z["dem_M"]; dem_u = z["dem_u"]
    Ftot = cache_feats.shape[0]
    sup_set = set(support)
    print(f"cache: frames {Ftot}, support {len(support)}, "
          f"demands {len(dem_v)}", flush=True)

    # cache rows grouped by global frame
    rows_at = defaultdict(list)
    for r in range(len(dem_v)):
        rows_at[int(dem_f[r])].append(r)

    garment = Glb(GARMENT)
    body = Glb(BODY)
    rest_q = {}
    for chain in CHAINS:
        for name in chain:
            node = body.nodes[body.name_to_idx[name]]
            rest_q[name] = np.asarray(node.get("rotation", [0, 0, 0, 1]),
                                      dtype=float)

    def chain_features(pose, chain):
        feats = []
        for name in chain:
            q = None
            for (kind, nm, prop), val in pose.items():
                if nm == name and prop == "rotation":
                    q = np.asarray(val, dtype=float)
                    break
            if q is None:
                q = rest_q[name]
            qr = q / np.linalg.norm(q)
            rr = rest_q[name] / np.linalg.norm(rest_q[name])
            x, y, z_, w = qr
            a, b, c, d = rr
            rel = np.array([
                w * (-a) + x * d + y * (-c) - z_ * (-b),
                w * (-b) - x * (-c) + y * d + z_ * (-a),
                w * (-c) + x * (-b) - y * (-a) + z_ * d,
                w * d + x * a + y * b + z_ * c])
            feats.append(rotvec(rel))
        return np.concatenate(feats)

    features18 = np.zeros((Ftot, 18))
    row_shell = np.full(len(dem_v), -1, dtype=np.int8)
    stats = {"rows_matched_L": 0, "rows_matched_R": 0,
             "rows_matched_both": 0, "rows_matched_none": 0,
             "recomputed_rows_extra": 0,
             "max_u_dev": 0.0, "max_M_dev": 0.0}
    per_scene_shell = defaultdict(int)
    goff = 0
    for si, (scene_path, scene_name, shells) in enumerate(SCENES):
        scene = json.load(open(scene_path))
        inst = [i for i in scene["instances"] if i["id"] == "prima"][0]
        pl = inst["placement"]
        placement = trs_matrix(pl["translation"],
                               np.asarray(pl["rotation"], dtype=float),
                               [1.0, 1.0, 1.0])
        clip = inst["clip"]
        start, end = scene["range"]["start"], scene["range"]["end"]
        frames = list(range(start, end + 1))
        shell_idx = {n.get("name"): ni for ni, n in enumerate(body.nodes)
                     if "mesh" in n and n.get("name") in shells}
        pose0 = evaluate_clip(clip, start)
        gw0 = garment.fk(pose0, placement)
        _, prims, bind_pos = garment_skin(garment, gw0)
        prim0 = garment.json["meshes"][0]["primitives"][0]
        jts = garment.accessor(prim0["attributes"]["JOINTS_0"]).astype(int)
        wts = garment.accessor(prim0["attributes"]["WEIGHTS_0"])

        for fi, f in enumerate(frames):
            gf = goff + fi
            pose = evaluate_clip(clip, f)
            features18[gf, :9] = chain_features(pose, CHAINS[0])
            features18[gf, 9:] = chain_features(pose, CHAINS[1])
            rows = rows_at.get(gf, [])
            if not rows:
                continue
            bw = body.fk(pose, placement)
            gw = garment.fk(pose, placement)
            gpos, _, _ = garment_skin(garment, gw)
            skin_mats = np.array([gw[garment.joints[j]] @ garment.ibm[j]
                                  for j in range(len(garment.joints))])
            # recomputed demands per shell, restricted to the
            # vertices that carry cache rows at this frame
            want_verts = sorted({int(dem_v[r]) for r in rows})
            recomp = {}   # (vert, shell_i) -> u
            for shi, shell_name in enumerate(shells):
                sverts, stris = skin_node(body, bw, shell_idx[shell_name])
                tree = cKDTree(sverts)
                dist, _ = tree.query(gpos[want_verts], k=1)
                cand_local = [i for i in range(len(want_verts))
                              if dist[i] < CAND]
                if not cand_local:
                    continue
                cand_v = [want_verts[i] for i in cand_local]
                tris_xyz = sverts[stris]
                inside = points_inside_indexed(gpos[cand_v], sverts, stris)
                dclose = _closest_dist_to_tris(gpos[cand_v], tris_xyz)
                sd = np.where(inside, -dclose, dclose)
                for bi in np.where(sd < TARGET)[0]:
                    vi = int(cand_v[bi])
                    p = gpos[vi]
                    cpnt, dlen = closest_point_on_soup(p, tris_xyz)
                    if dlen < 1e-12:
                        continue
                    u = (cpnt - p) / dlen * (TARGET - float(sd[bi]))
                    recomp[(vi, shi)] = u
            # match cache rows
            matched_recomp = set()
            for r in rows:
                v = int(dem_v[r])
                M = np.zeros((3, 3))
                for k in range(4):
                    M += wts[v, k] * skin_mats[jts[v, k]][:3, :3]
                stats["max_M_dev"] = max(
                    stats["max_M_dev"],
                    float(np.abs(M - dem_M[r]).max()))
                hits = []
                for shi in (0, 1):
                    u = recomp.get((v, shi))
                    if u is not None:
                        dev = float(np.abs(u - dem_u[r]).max())
                        if dev < 1e-9:
                            hits.append((shi, dev))
                if len(hits) == 1:
                    shi, dev = hits[0]
                    row_shell[r] = shi
                    matched_recomp.add((v, shi))
                    stats["max_u_dev"] = max(stats["max_u_dev"], dev)
                    stats["rows_matched_L" if shi == 0
                          else "rows_matched_R"] += 1
                    per_scene_shell[(scene_name, SHELLS[shi])] += 1
                elif len(hits) == 2:
                    stats["rows_matched_both"] += 1
                else:
                    stats["rows_matched_none"] += 1
            stats["recomputed_rows_extra"] += (
                len(recomp) - len(matched_recomp))
            if fi % 48 == 0:
                print(f"  {scene_name} frame {f} done "
                      f"({time.time()-t0:.0f}s)", flush=True)
        goff += len(frames)
        print(f"{scene_name}: done ({time.time()-t0:.0f}s)", flush=True)

    feat_dev = float(np.abs(features18[:, :9] - cache_feats).max())
    sup_L = sorted({int(dem_v[r]) for r in range(len(dem_v))
                    if row_shell[r] == 0})
    sup_R = sorted({int(dem_v[r]) for r in range(len(dem_v))
                    if row_shell[r] == 1})
    overlap = sorted(set(sup_L) & set(sup_R))
    report = {
        "cache_demands": int(len(dem_v)),
        "rows_per_scene_shell": {f"{k[0]}|{k[1]}": v
                                 for k, v in sorted(
                                     per_scene_shell.items())},
        "support_L": len(sup_L), "support_R": len(sup_R),
        "support_union": len(set(sup_L) | set(sup_R)),
        "overlap_vertices": overlap,
        "left_feature_max_abs_dev_vs_cache": feat_dev,
        "stats": stats,
        "elapsed_s": time.time() - t0,
    }
    np.savez(os.path.join(out_dir, "attribution.npz"),
             row_shell=row_shell, features18=features18,
             support_L=np.array(sup_L), support_R=np.array(sup_R))
    with open(os.path.join(out_dir, "attribution-report.json"), "w") as fh:
        json.dump(report, fh, indent=1)
    print(json.dumps(report, indent=1))
    print(f"done {time.time()-t0:.0f}s", flush=True)


if __name__ == "__main__":
    main()
