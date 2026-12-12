#!/usr/bin/env python3
"""mm_cli.py — build/drive/census driver for the mm.py prototype."""
import json, math, os, sys
import numpy as np
sys.path.insert(0, __file__.rsplit("/", 1)[0])
from mm import (Clip, Rig, DB, features_for, kinematic_census, slerp,
                ROOT, FEET, CADENCE, BLEND, TRAJ_DIM, sha256_file)

LANE = os.path.dirname(os.path.abspath(__file__))  # G-7 tree landing: this directory
CORPUS = [f"{LANE}/queries/wrenna-r6.frozen.clip.json",
          f"{LANE}/queries/ayaka3s-out5.clip.json"]
RIG = f"{LANE}/queries/canonical162.json"
FK_MODE = "raw"   # the format's own evaluator semantics (parent * key),
                  # identical to estate gt_score.fk_positions

def load_all():
    rig = Rig(RIG)
    clips = [Clip(json.load(open(p))) for p in CORPUS]
    return rig, clips

def fkcheck():
    """Positive controls for the FK convention itself.
    C1 rest reproduction: a synthetic clip with identity local rotations and
       Hips at its rest position must reproduce every rest position (<1e-6 m).
    C2 planted error: the same clip with Hips pitched 180 deg must put the
       feet ABOVE the hips — if it does not, the convention is wrong."""
    rig, clips = load_all()
    joints = sorted(set().union(*[set(c.rot) for c in clips]))
    from mm import qmul, qinv
    def rest_local(j):
        p = rig.parent[j]
        return rig.rest_quat[j] if p is None else qmul(qinv(rig.rest_quat[p]),
                                                       rig.rest_quat[j])
    def synth(hips_quat):
        doc = {"format": "torogao-motion-clip/2", "name": "synth",
               "rate": {"num": 30, "den": 1}, "range": {"start": 0, "end": 3},
               "loop": None, "rig": "synthetic", "channels": [], "op_log": []}
        for j in joints:
            q = hips_quat if j == ROOT else list(rest_local(j))
            doc["channels"].append({"target": {"kind": "joint", "name": j,
                "property": "rotation"},
                "keys": [{"frame": 0, "interp": "step", "value": q}]})
        doc["channels"].append({"target": {"kind": "joint", "name": ROOT,
            "property": "translation"},
            "keys": [{"frame": 0, "interp": "step",
                      "value": list(rig.rest_pos[ROOT])}]})
        return Clip(doc)
    c1 = synth(list(rest_local(ROOT)))
    pos, _ = rig.fk(c1, np.arange(c1.n), FK_MODE)
    err = max(float(np.abs(pos[j][0] - rig.rest_pos[j]).max())
              for j in joints if j in pos)
    c2 = synth(list(qmul(np.array([1., 0., 0., 0.]), rest_local(ROOT))))
    pos2, _ = rig.fk(c2, np.arange(c2.n), FK_MODE)
    flip = float(np.mean([pos2[f][0][1] for f in FEET])) > float(pos2[ROOT][0][1])
    return {"C1_rest_reproduction_max_err_m": err, "C1_pass": err < 1e-6,
            "C2_planted_flip_detected": bool(flip)}

def drive(query_name="ayaka3s", out_frames=None, control=None):
    """Leave-one-performance-out: query trajectory = held-out clip's root
    path; database = the other clip only. Re-query every CADENCE frames;
    the pose block of the query is the last emitted pose, so the continuing
    segment is the zero-pose-cost candidate (continuation bias)."""
    rig, clips = load_all()
    chk = fkcheck(); assert chk["C1_pass"] and chk["C2_planted_flip_detected"], chk
    qi = next(i for i, c in enumerate(clips) if c.name == query_name)
    dbclips = [c for i, c in enumerate(clips) if i != qi]
    db = DB(dbclips, rig, FK_MODE)
    qclip = clips[qi]
    if out_frames is None: out_frames = qclip.n
    qF, qroot, _ = features_for(qclip, rig, FK_MODE)
    dbF = {c.name: features_for(c, rig, FK_MODE)[0] for c in dbclips}
    joints = sorted(set().union(*[set(c.rot) for c in dbclips]))
    out_rot = {j: np.tile(np.array([0., 0., 0., 1.]), (out_frames, 1)) for j in joints}
    out_trans = np.zeros((out_frames, 3))
    picks, costs = [], []
    from mm import qmul, yaw_of
    prev = None            # (clip_idx, last emitted source frame)
    prev_placed = None     # (rot dict, trans array) covering out [t0, t0+len)
    t = 0
    while t < out_frames:
        seg = min(CADENCE, out_frames - t)
        if prev is None:
            ci, f = 0, 0
        else:
            pci, pend = prev
            qfeat = qF[min(t, qclip.n - 1)].copy()
            qfeat[TRAJ_DIM:] = dbF[dbclips[pci].name][min(pend, dbclips[pci].n - 1)][TRAJ_DIM:]
            if control == "shuffle":
                rng = np.random.default_rng(12345)
                qfeat = qfeat[rng.permutation(len(qfeat))]
            k, cost = db.query(qfeat)
            ci, f = db.entries[k]
            picks.append({"t": t, "clip": dbclips[ci].name, "frame": f,
                          "cost": round(cost, 3)})
            costs.append(cost)
        src = dbclips[ci]
        # root-motion integration: segment root deltas replayed from the
        # current output root, yaw-aligned to the query heading at t —
        # absolute source positions are never copied (that teleports).
        ext = seg + BLEND
        if prev is None:
            base = src.trans[f].copy(); dyaw = 0.0
        else:
            base = out_trans[t - 1].copy()
            dyaw = yaw_of(qclip.rot[ROOT][min(t, qclip.n - 1)]) - yaw_of(src.rot[ROOT][f])
        q_yaw = np.array([0., math.sin(dyaw / 2), 0., math.cos(dyaw / 2)])
        cy, sy = math.cos(dyaw), math.sin(dyaw)
        def place(p, f0=f, base=base, cy=cy, sy=sy, src=src):
            d = p - src.trans[f0]
            return base + np.array([cy * d[0] + sy * d[2], d[1],
                                    -sy * d[0] + cy * d[2]])
        idx = [min(f + s, src.n - 1) for s in range(ext)]
        placed_trans = np.array([place(src.trans[i]) for i in idx])
        placed_rot = {}
        for j in joints:
            if j in src.rot:
                placed_rot[j] = src.rot[j][idx]
        if ROOT in placed_rot:
            placed_rot[ROOT] = qmul(q_yaw[None, :], placed_rot[ROOT])
        for s in range(seg):
            for j in joints:
                if j in placed_rot: out_rot[j][t + s] = placed_rot[j][s]
            out_trans[t + s] = placed_trans[s]
        if prev_placed is not None:
            prot, ptrans = prev_placed
            for s in range(min(BLEND, seg)):
                w = (s + 1) / (BLEND + 1)
                for j in joints:
                    if j in prot and j in placed_rot:
                        out_rot[j][t + s] = slerp(prot[j][CADENCE + s][None, :],
                                                  out_rot[j][t + s][None, :],
                                                  np.array([w]))[0]
                out_trans[t + s] = (1 - w) * ptrans[CADENCE + s] + w * out_trans[t + s]
        prev_placed = (placed_rot, placed_trans)
        prev = (ci, f + seg - 1)
        t += seg
    err = np.linalg.norm(out_trans[:, [0, 2]] - qroot[:out_frames, [0, 2]], axis=1)
    doc = freeze_doc(out_rot, out_trans, joints)
    report = {"fk_controls": chk, "query_clip": query_name,
              "db_clips": [c.name for c in dbclips], "db_frames": len(db.entries),
              "db_admission": {k: f"{a}/{b}" for k, (a, b) in db.admission.items()},
              "out_frames": out_frames, "picks": picks,
              "mean_pick_cost": round(float(np.mean(costs)), 3) if costs else None,
              "root_path_rmse_m": round(float(np.sqrt(np.mean(err ** 2))), 4),
              "root_path_err_p95_m": round(float(np.percentile(err, 95)), 4),
              "control": control}
    return doc, report, rig

def freeze_doc(out_rot, out_trans, joints, rate=30):
    n = len(out_trans); chans = []
    for j in joints:
        chans.append({"target": {"kind": "joint", "name": j, "property": "rotation"},
                      "keys": [{"frame": i, "interp": "linear" if i < n - 1 else "step",
                                "value": [round(float(v), 6) for v in out_rot[j][i]]}
                               for i in range(n)]})
    chans.append({"target": {"kind": "joint", "name": ROOT, "property": "translation"},
                  "keys": [{"frame": i, "interp": "linear" if i < n - 1 else "step",
                            "value": [round(float(v), 6) for v in out_trans[i]]}
                           for i in range(n)]})
    return {"format": "torogao-motion-clip/2", "name": "wrenna-mm-drive-001",
            "rate": {"num": rate, "den": 1}, "range": {"start": 0, "end": n - 1},
            "loop": None, "rig": "a570e608f574d0968be507ec18ea77403b2d16aa366489cff962d5024d33754e",  # G-7: full hierarchy SHA-256; lane 6 wrote a 16-hex prefix, which the validator refuses by name (TG-CLIP-RIG-IDENTITY), so no drive output could ever be frozen
            "channels": chans,
            "op_log": [{"actor": "agent", "seq": 0,
                        "op": "motion-matching drive: pose-search over locomotion corpus, trajectory query, slerp stitch",  # G-7: <=128-byte op field (TG-CLIP-FIELD-TOO-LONG); lane 6 text was 132 bytes
                        "session": "industry-methods lane 6, 2026-12-04; G-7 tree landing 2026-12-11"}]}

def write_doc(doc, path):
    with open(path, "w") as f:
        json.dump(doc, f, indent=1); f.write("\n")

if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "fkcheck":
        print(json.dumps(fkcheck(), indent=1))
    elif cmd == "drive":
        control = sys.argv[2] if len(sys.argv) > 2 and sys.argv[2] in ("shuffle",) else None
        qname = sys.argv[3] if len(sys.argv) > 3 else "ayaka3s"
        doc, rep, rig = drive(query_name=qname, control=control)
        tag = (f"-{control}" if control else "") + ("" if qname == "ayaka3s" else f"-q-{qname}")
        cp = f"{LANE}/eval/wrenna-mm-drive-001{tag}.clip.json"
        write_doc(doc, cp)
        rep["output_census"] = kinematic_census(Clip(doc), rig, FK_MODE)
        rep["output_sha256"] = sha256_file(cp)
        rp = f"{LANE}/eval/drive-report{tag}.json"
        json.dump(rep, open(rp, "w"), indent=1)
        print(json.dumps(rep, indent=1))
    elif cmd == "census":
        rig, clips = load_all()
        for c in clips: print(c.name, json.dumps(kinematic_census(c, rig, FK_MODE)))
        oc = Clip(json.load(open(sys.argv[2])))
        print(oc.name, json.dumps(kinematic_census(oc, rig, FK_MODE)))
