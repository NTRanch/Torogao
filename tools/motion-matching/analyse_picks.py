#!/usr/bin/env python3
"""analyse_picks.py — pick/switch-log measurement, the same way the
corpus programme's RECORD measured the stitch failure:

  * per-pick travel vs query: over each emitted segment window
    [t, t+CADENCE), the output root's xz displacement vs the query
    root's xz displacement over the same window, plus the window-end
    deviation of the output root from the query root.
  * transition step distribution: per-frame max FK joint step
    (mm.kinematic_census's own construction), split into frames
    inside pick-switch windows (BLEND frames from a segment start
    whose pick changed clip), frames at other searches, and all
    remaining frames; max / p99 / count over the 120 mm cap.

Usage: analyse_picks.py DRIVE.clip.json DRIVE.report.json QUERY.clip.json
Prints one JSON object.
"""
import json, os, sys
import numpy as np
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # G-7 tree landing
from mm import Clip, Rig, CADENCE, BLEND  # noqa: E402

LANE = os.path.dirname(os.path.abspath(__file__))
rig = Rig(f"{LANE}/queries/canonical162.json")


def step_matrix(clip):
    pos, _ = rig.fk(clip, np.arange(clip.n), "raw")
    names = [j for j in pos if j in clip.rot]
    P = np.stack([pos[j] for j in names])
    return names, np.linalg.norm(np.diff(P, axis=1), axis=2) * 1000.0


def stats(mx, idx):
    if len(idx) == 0:
        return None
    v = mx[np.array(sorted(idx))]
    return {"max_mm": round(float(v.max()), 1),
            "p99_mm": round(float(np.percentile(v, 99)), 1),
            "n_over_120": int((v > 120).sum()), "n": int(len(idx))}


def main():
    doc = Clip(json.load(open(sys.argv[1])))
    rep = json.load(open(sys.argv[2]))
    q = Clip(json.load(open(sys.argv[3])))
    out_xz = doc.trans[:, [0, 2]]
    q_xz = q.trans[:doc.n, [0, 2]]
    picks = rep["picks"]
    starts = [0] + [p["t"] for p in picks]
    rows = []
    for si, t0 in enumerate(starts):
        t1 = min(t0 + CADENCE, doc.n)
        ref = t0 - 1 if t0 > 0 else 0
        pick = picks[si - 1] if si > 0 else {"clip": "(initial)", "frame": 0}
        rows.append({
            "t": t0, "clip": pick["clip"], "frame": pick.get("frame"),
            "out_travel_m": round(float(np.linalg.norm(out_xz[t1 - 1] - out_xz[ref])), 3),
            "query_travel_m": round(float(np.linalg.norm(q_xz[t1 - 1] - q_xz[ref])), 3),
            "end_dev_m": round(float(np.linalg.norm(out_xz[t1 - 1] - q_xz[t1 - 1])), 3),
        })
    names, S = step_matrix(doc)
    mx = S.max(axis=0)
    switch_idx, search_idx = set(), set()
    prev_clip = rows[0]["clip"]
    for si, t0 in enumerate(starts):
        if si == 0:
            continue
        win = range(t0 - 1, min(t0 - 1 + BLEND + 1, len(mx)))
        search_idx.update(win)
        if rows[si]["clip"] != prev_clip:
            switch_idx.update(win)
        prev_clip = rows[si]["clip"]
    other_idx = set(range(len(mx))) - switch_idx
    top = np.argsort(mx)[::-1][:5]
    print(json.dumps({
        "frames": doc.n,
        "root_travel_xz_m": round(float(np.sum(np.linalg.norm(np.diff(out_xz, axis=0), axis=1))), 3),
        "query_travel_xz_m": round(float(np.sum(np.linalg.norm(np.diff(q_xz, axis=0), axis=1))), 3),
        "picks": rows,
        "step_all": stats(mx, set(range(len(mx)))),
        "step_at_clip_switches": stats(mx, switch_idx),
        "step_at_searches": stats(mx, search_idx),
        "step_elsewhere": stats(mx, other_idx),
        "top_steps": [{"frame": int(i + 1), "mm": round(float(mx[i]), 1),
                       "joint": names[int(np.argmax(S[:, i]))]} for i in top],
    }, indent=1))


if __name__ == "__main__":
    main()
