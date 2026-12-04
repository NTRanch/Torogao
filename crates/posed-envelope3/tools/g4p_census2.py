#!/usr/bin/env python3
"""g4p_census2 — g4p_census generalised for PEN3 payload
version 2 (per-shell blocks; FORMAT-REVISION-RECORD.md).

Differences from g4p_census.py, and only these:
  - the feature chains are read from the artefact manifest
    (v1: manifest["chain"]; v2: manifest["blocks"][].chain,
    concatenated in block order) instead of the hardcoded
    left chain;
  - the per-frame feature vector is 9 * n_chains wide;
  - field placement accumulates per-entry displacements
    with np.add.at, so a vertex named by more than one
    block receives the SUM of its blocks' displacements
    (SPEC v2 semantics). For disjoint regions — every v1
    artefact, and the Prima v2 witness, whose block regions
    are measured disjoint — the placement is bit-identical
    to g4p_census.py's assignment.
Everything else — the census instrument, the verdict logic,
the zero-mode control — is verbatim.

g4p_census — G4-P prototype harness (DESIGN section 2).

Evaluates a garment WITH a posed-envelope/3 correction inside
the evaluation and runs the per-shell vertices census on the
instrument of record (pershell_census.py code, verbatim from
the envelope/2 seat). The correction fields are produced by
the Rust evaluator of record (pen3-eval sweep); this harness
never blends weights itself.

Modes:
  (default)  census one scene; if the artefact manifest
             declares an envelope for (scene, shell), verdict
             against it in both directions:
               worse  -> GWB-CHECK-POSED-ENVELOPE (fail)
               better beyond tolerance -> GWB-CHECK-POSED-ABSENT
               (fail: the fitted mechanism evidently did not run)
  --zero     correction disabled: the census must reproduce
             the /2 static census of record digit-exactly
             (control v). Expected values come from
             --expect-vf / --expect-worst-mm.

Output: one JSON object on stdout.
"""
import argparse
import json
import os
import subprocess
import sys
import tempfile

import numpy as np
from scipy.spatial import cKDTree

sys.path.insert(0, "/home/phaedrus/.local/share/pax/capstone-20261202/p3h")
sys.path.insert(0, "/home/phaedrus/.local/share/pax/prima-armhole-20261202/tools")
sys.path.insert(0, "/home/phaedrus/.local/share/pax/envelope2-20261203/tools")
from glbkit import Glb, evaluate_clip, trs_matrix  # noqa: E402
from pershell_lib import _closest_dist_to_tris  # noqa: E402
from pershell_census import skin_node, garment_skin, points_inside_indexed  # noqa: E402
from fit_sim import rotvec  # noqa: E402

TARGET = 0.001
APPROACH = 0.02


def manifest_chains(manifest):
    """Feature chains in evaluation order: v1 artefacts
    carry one chain; v2 artefacts carry one per block."""
    if manifest.get("blocks"):
        return [list(b["chain"]) for b in manifest["blocks"]]
    return [list(manifest["chain"])]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--artefact", required=True)
    ap.add_argument("--pen3-eval", required=True)
    ap.add_argument("--scene", required=True)
    ap.add_argument("--scene-name", required=True)
    ap.add_argument("--garment", required=True)
    ap.add_argument("--body", required=True)
    ap.add_argument("--shell", required=True)
    ap.add_argument("--zero", action="store_true")
    ap.add_argument("--expect-vf", type=int, default=None)
    ap.add_argument("--expect-worst-mm", type=float, default=None)
    ap.add_argument("--frames", default=None,
                    help="comma list of frame indices to census "
                         "(default: the scene's full range)")
    args = ap.parse_args()

    manifest = json.load(open(os.path.join(args.artefact,
                                           "artefact.json")))
    region = manifest["region"]["indices"]
    R = len(region)
    region_pos = {v: i for i, v in enumerate(region)}
    chains = manifest_chains(manifest)
    all_bones = [b for ch in chains for b in ch]

    scene = json.load(open(args.scene))
    inst = [i for i in scene["instances"] if i["id"] == "prima"][0]
    pl = inst["placement"]
    placement = trs_matrix(pl["translation"],
                           np.asarray(pl["rotation"], dtype=float),
                           [1.0, 1.0, 1.0])
    clip = inst["clip"]
    start, end = scene["range"]["start"], scene["range"]["end"]
    frames = list(range(start, end + 1))
    if args.frames:
        want = {int(x) for x in args.frames.split(",")}
        frames = [f for f in frames if f in want]

    garment = Glb(args.garment)
    body = Glb(args.body)
    shell_idx = {n.get("name"): ni for ni, n in enumerate(body.nodes)
                 if "mesh" in n and n.get("name") == args.shell}
    rest_q = {}
    for name in all_bones:
        node = body.nodes[body.name_to_idx[name]]
        rest_q[name] = np.asarray(node.get("rotation", [0, 0, 0, 1]),
                                  dtype=float)
    pose0 = evaluate_clip(clip, frames[0])
    gw0 = garment.fk(pose0, placement)
    garment_skin(garment, gw0)
    prim0 = garment.json["meshes"][0]["primitives"][0]
    jts = garment.accessor(prim0["attributes"]["JOINTS_0"]).astype(int)
    wts = garment.accessor(prim0["attributes"]["WEIGHTS_0"])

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
            x, y, z, w = qr
            a, b, c, d = rr
            rel = np.array([
                w * (-a) + x * d + y * (-c) - z * (-b),
                w * (-b) - x * (-c) + y * d + z * (-a),
                w * (-c) + x * (-b) - y * (-a) + z * d,
                w * d + x * a + y * b + z * c])
            feats.append(rotvec(rel))
        return np.concatenate(feats)

    def pose_features(pose):
        return np.concatenate([chain_features(pose, ch)
                               for ch in chains])

    # ---- features per frame; fields from the evaluator ----
    feats = np.zeros((len(frames), 9 * len(chains)))
    for fi, f in enumerate(frames):
        feats[fi] = pose_features(evaluate_clip(clip, f))
    fields = np.zeros((len(frames), R, 3))
    replay = None
    if not args.zero:
        with tempfile.TemporaryDirectory() as td:
            grid = os.path.join(td, "grid.txt")
            outp = os.path.join(td, "fields.f64le")
            with open(grid, "w") as fh:
                for row in feats:
                    fh.write(" ".join(repr(float(v)) for v in row) + "\n")
            proc = subprocess.run(
                [args.pen3_eval, "sweep", args.artefact, grid, outp],
                capture_output=True, text=True)
            if proc.returncode != 0:
                print(json.dumps({"refusal": proc.stderr.strip()}))
                return 2
            for line in proc.stdout.splitlines():
                if "replay_sha256" in line:
                    replay = line.split()[-1]
            raw = np.fromfile(outp, dtype="<f8")
            fields = raw.reshape(len(frames), R, 3)

    # ---- census (instrument of record) ----
    sup = region
    total_vf = 0
    total_worst = 0.0
    sup_vf = 0
    sup_below = 0
    sup_worst = 0.0
    max_delta = 0.0
    for fi, f in enumerate(frames):
        pose = evaluate_clip(clip, f)
        bw = body.fk(pose, placement)
        gw = garment.fk(pose, placement)
        gpos, _, _ = garment_skin(garment, gw)
        skin_mats = np.array([gw[garment.joints[j]] @ garment.ibm[j]
                              for j in range(len(garment.joints))])
        sverts, stris = skin_node(body, bw, shell_idx[args.shell])
        tris_xyz = sverts[stris]
        tree = cKDTree(sverts)
        # displaced positions for region verts
        p0 = gpos[sup]
        Msup = np.zeros((R, 3, 3))
        for ri, v in enumerate(sup):
            for k in range(4):
                Msup[ri] += wts[v, k] * skin_mats[jts[v, k]][:3, :3]
        disp = np.einsum("nij,nj->ni", Msup, fields[fi])
        if len(disp):
            max_delta = max(max_delta,
                            float(np.linalg.norm(fields[fi], axis=1).max()))
        p_corr = p0 + disp
        # full-garment census: region verts corrected, others
        # as-is. Displacements accumulate per vertex (v2 sum
        # semantics); identical to assignment when the
        # region has no duplicate vertex.
        delta_full = np.zeros_like(gpos)
        np.add.at(delta_full, sup, disp)
        gcorr = gpos + delta_full
        dist, _ = tree.query(gcorr, k=1)
        cand = np.where(dist < APPROACH)[0]
        if len(cand):
            inside = points_inside_indexed(gcorr[cand], sverts, stris)
            if inside.any():
                in_idx = cand[inside]
                dc = _closest_dist_to_tris(gcorr[in_idx], tris_xyz)
                total_vf += len(in_idx)
                if len(dc):
                    total_worst = max(total_worst, float(dc.max()))
        # support-only detail
        dist, _ = tree.query(p_corr, k=1)
        near = np.where(dist < 0.30)[0]
        if len(near):
            inside = points_inside_indexed(p_corr[near], sverts, stris)
            dc = _closest_dist_to_tris(p_corr[near], tris_xyz)
            sd = np.where(inside, -dc, dc)
            sup_vf += int((sd < 0).sum())
            sup_below += int((sd < TARGET).sum())
            if len(sd):
                sup_worst = max(sup_worst, float(-sd.min()))

    result = {
        "scene": args.scene_name, "shell": args.shell,
        "frames": len(frames), "zero": bool(args.zero),
        "total_vf_inside": int(total_vf),
        "total_worst_mm": total_worst * 1000.0,
        "support_vf_inside": int(sup_vf),
        "support_vf_below_target": int(sup_below),
        "support_worst_mm": sup_worst * 1000.0,
        "max_delta_mm": max_delta * 1000.0,
        "replay_sha256": replay,
    }

    if args.zero:
        ok = (args.expect_vf is not None
              and result["total_vf_inside"] == args.expect_vf
              and args.expect_worst_mm is not None
              and abs(result["total_worst_mm"] - args.expect_worst_mm) < 1e-9)
        result["control_v"] = "PASS" if ok else "FAIL"
        print(json.dumps(result, indent=1))
        return 0 if ok else 1

    env = (manifest.get("envelope") or {}).get(
        f"{args.scene_name}|{args.shell}")
    if env is not None:
        vf = result["support_vf_inside"]
        worst = result["support_worst_mm"]
        if vf > env["max_vf_inside"] or worst > env["max_worst_m"] * 1000.0:
            result["verdict"] = "FAIL GWB-CHECK-POSED-ENVELOPE"
            print(json.dumps(result, indent=1))
            return 1
        if (vf < env["max_vf_inside"] - env["tolerance_vf"]
                or worst < env["max_worst_m"] * 1000.0
                - env["tolerance_worst_m"] * 1000.0):
            result["verdict"] = "FAIL GWB-CHECK-POSED-ABSENT"
            print(json.dumps(result, indent=1))
            return 1
        result["verdict"] = "PASS"
    else:
        result["verdict"] = "REPORT (no envelope declared)"
    print(json.dumps(result, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
