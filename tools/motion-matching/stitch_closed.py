#!/usr/bin/env python3
"""stitch_closed.py — the closed-loop stitch (trajectory-discipline
tranche, 2026-12-05).

drive_closed() is lane 6's mm_cli.drive() carried over line-for-line
except for the placement discipline (the blocks marked CLOSED-LOOP).
Search, features, database, continuation-bias pose block, FK controls,
census and freeze are the lane's own code, imported unmodified from
../motion-matching/tools (mm.py sha256 7b416e2e…, mm_cli.py sha256
cb0aacaf… at tranche time).

The baseline stitch is open-loop in three measured ways (corpus
programme RECORD §3, pick-log analysis in TRANCHE-RECORD.md):

  1. Anchor amnesia: each segment is placed from the realised root,
     but its travel is the source segment's, yaw-aligned to the
     query's instantaneous heading; the realised path's deviation
     from the query path never enters any later decision, so
     deviation persists verbatim through 100 frames of idle picks
     (reverse drive end_dev froze at 3.866 m).
  2. Heading snaps: the placement yaw dyaw is recomputed per pick
     from the query's instantaneous heading; on the spinning dance
     queries it jumps by up to ±2.95 rad between picks, and the
     6-frame crossfade then sweeps the feet (reverse drive's
     174.5 mm step sits in the t=450 pick window, dyaw jump +2.52 rad).
  3. Switch blends: a pick that changes clip crossfades two
     unrelated poses in the same BLEND=6 frames as a continuation.

The discipline (all at pick/switch time, all deterministic — same
inputs give byte-identical outputs):

  * Heading servo: dyaw is a servo state. Each pick moves it at most
    SLEW rad toward the baseline's raw alignment, wrapped to the
    nearest equivalent angle. The facing still tracks the query
    heading; it just cannot snap.
  * Trajectory servo: after baseline placement, the placed root path
    (xz only; y never touched) receives a constant correction
    velocity u over the segment: u = GAIN * E_pred / seg, clamped to
    U_MAX m/frame, where E_pred is the placed path's predicted
    deviation from the query root path at the end of the emitted
    window (placed[seg] vs query root at the same output time).
    placed[k] -= u*k, so the anchor frame itself never jumps and the
    correction the next crossfade sees is the corrected continuation.
  * Switch blend: a pick that changes clip crossfades over
    BLEND_SWITCH frames instead of BLEND — the same pose distance
    spread over the full segment.

Frozen parameters (swept on the two gate drives, see TRANCHE-RECORD):
  GAIN = 1.0 (full per-segment decay of predicted deviation),
  U_MAX = 0.040 m/frame (the corpus's own travel-rate scale),
  SLEW = 0.20 rad/pick, BLEND_SWITCH = 10 frames (= CADENCE).
"""
import math, sys, os
import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # G-7 tree landing: mm/mm_cli live beside this file
import mm_cli  # noqa: E402
from mm import DB, features_for, slerp, ROOT, CADENCE, BLEND, TRAJ_DIM  # noqa: E402
from mm import qmul, yaw_of  # noqa: E402

FK_MODE = mm_cli.FK_MODE
GAIN = 1.0
U_MAX = 0.040
SLEW = 0.20
BLEND_SWITCH = 10


def _wrap(a):
    return math.atan2(math.sin(a), math.cos(a))


def drive_closed(query_name="ayaka3s", out_frames=None, control=None,
                 gain=GAIN, u_max=U_MAX, slew=SLEW,
                 blend_switch=BLEND_SWITCH):
    rig, clips = mm_cli.load_all()
    chk = mm_cli.fkcheck()
    assert chk["C1_pass"] and chk["C2_planted_flip_detected"], chk
    qi = next(i for i, c in enumerate(clips) if c.name == query_name)
    dbclips = [c for i, c in enumerate(clips) if i != qi]
    db = DB(dbclips, rig, FK_MODE)
    qclip = clips[qi]
    if out_frames is None:
        out_frames = qclip.n
    qF, qroot, _ = features_for(qclip, rig, FK_MODE)
    dbF = {c.name: features_for(c, rig, FK_MODE)[0] for c in dbclips}
    joints = sorted(set().union(*[set(c.rot) for c in dbclips]))
    out_rot = {j: np.tile(np.array([0., 0., 0., 1.]), (out_frames, 1)) for j in joints}
    out_trans = np.zeros((out_frames, 3))
    picks, costs = [], []
    prev = None            # (clip_idx, last emitted source frame)
    prev_placed = None     # (rot dict, trans array) covering out [t0, t0+len)
    dyaw_state = 0.0       # CLOSED-LOOP: heading servo state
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
        ext = seg + max(BLEND, blend_switch)
        if prev is None:
            base = src.trans[f].copy(); dyaw_raw = 0.0
        else:
            base = out_trans[t - 1].copy()
            dyaw_raw = yaw_of(qclip.rot[ROOT][min(t, qclip.n - 1)]) - yaw_of(src.rot[ROOT][f])
        # CLOSED-LOOP: heading servo (slew-limited toward raw alignment)
        dyaw = dyaw_state + float(np.clip(_wrap(dyaw_raw - dyaw_state),
                                          -slew, slew))
        dyaw_state = dyaw
        q_yaw = np.array([0., math.sin(dyaw / 2), 0., math.cos(dyaw / 2)])
        cy, sy = math.cos(dyaw), math.sin(dyaw)
        def place(p, f0=f, base=base, cy=cy, sy=sy, src=src):
            d = p - src.trans[f0]
            return base + np.array([cy * d[0] + sy * d[2], d[1],
                                    -sy * d[0] + cy * d[2]])
        idx = [min(f + s, src.n - 1) for s in range(ext)]
        placed_trans = np.array([place(src.trans[i]) for i in idx])
        # CLOSED-LOOP: trajectory servo on the placed root path (xz).
        # placed[k] is emitted at output time t+k (placed[0] = the
        # anchor value out_trans[t-1], emitted at time t — the
        # baseline's hold-frame). E_pred is the placed path's deviation
        # from the query root path at k = seg; u removes GAIN of it,
        # spread constantly over the segment, clamped to U_MAX.
        tgt = np.array([qroot[min(t + k, qclip.n - 1)][[0, 2]]
                        for k in range(ext)])
        e_pred = placed_trans[seg][[0, 2]] - tgt[seg]
        u = gain * e_pred / seg
        un = float(np.linalg.norm(u))
        if un > u_max:
            u = u * (u_max / un)
        for k in range(ext):
            placed_trans[k][[0, 2]] -= u * k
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
            # CLOSED-LOOP: switch-time blend discipline — a pick that
            # changes clip crossfades over blend_switch frames instead
            # of BLEND (same pose distance, more frames).
            bl = blend_switch if ci != prev[0] else BLEND
            for s in range(min(bl, seg)):
                w = (s + 1) / (bl + 1)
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
    doc = mm_cli.freeze_doc(out_rot, out_trans, joints)
    report = {"fk_controls": chk, "query_clip": query_name,
              "db_clips": [c.name for c in dbclips], "db_frames": len(db.entries),
              "db_admission": {k: f"{a}/{b}" for k, (a, b) in db.admission.items()},
              "out_frames": out_frames, "picks": picks,
              "mean_pick_cost": round(float(np.mean(costs)), 3) if costs else None,
              "root_path_rmse_m": round(float(np.sqrt(np.mean(err ** 2))), 4),
              "root_path_err_p95_m": round(float(np.percentile(err, 95)), 4),
              "control": control,
              "stitch": {"gain": gain, "u_max_m_per_frame": u_max,
                         "slew_rad_per_pick": slew,
                         "blend_switch_frames": blend_switch}}
    return doc, report, rig
