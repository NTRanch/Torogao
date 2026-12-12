#!/usr/bin/env python3
"""mm.py — engine-neutral Motion Matching prototype (estate lane 6).

Pose-Search-style database over torogao-motion-clip/2 freezes:
every frame of every admitted clip is a candidate, indexed by
  * trajectory features: root (Hips) xz positions at +10/+20/+30 frames,
    expressed in the frame's own root frame (yaw-normalised), + root xz velocity
  * pose features: FK foot positions relative to root, foot velocities,
    hip height
Features are z-normalised by the database's own per-feature std
(the Pose Search "normalization set" analogue).

Query: a desired future root trajectory + a current pose. Search cadence
every CADENCE frames; the continuing segment receives a continuation bias
(the Motion Matching node's "continue playing" behaviour). Winners are
stitched with a BLEND-frame quaternion slerp crossfade and the result is
frozen to a deterministic torogao-motion-clip/2 document.

Dual use: CLI (human) and importable functions (code) — same entry points.

Usage:
  mm.py census                     corpus census + characterisation table
  mm.py fkcheck                    FK ground control (feet near ground)
  mm.py build --out DB.json        build + save the feature database
  mm.py drive --query ayaka --out-clip OUT.clip.json --report REPORT.json
  mm.py census-clip CLIP.json      FD-K-style kinematic census of one clip
"""
import argparse, hashlib, json, math, sys
import numpy as np

ROOT = "mixamorig:Hips"
FEET = ["mixamorig:LeftFoot", "mixamorig:RightFoot"]
HORIZONS = (10, 20, 30)
CADENCE = 10
BLEND = 6

# ---------------------------------------------------------------- quaternions
def qnorm(q):
    q = np.asarray(q, dtype=np.float64)
    return q / np.linalg.norm(q, axis=-1, keepdims=True)

def qmul(a, b):
    ax, ay, az, aw = np.moveaxis(a, -1, 0); bx, by, bz, bw = np.moveaxis(b, -1, 0)
    return np.stack([aw*bx + ax*bw + ay*bz - az*by,
                     aw*by - ax*bz + ay*bw + az*bx,
                     aw*bz + ax*by - ay*bx + az*bw,
                     aw*bw - ax*bx - ay*by - az*bz], axis=-1)

def qinv(q):
    q = np.asarray(q, dtype=np.float64).copy(); q[..., :3] *= -1.0
    return q / np.sum(q*q, axis=-1, keepdims=True)

def qrot(q, v):
    qv = np.zeros(v.shape[:-1] + (4,)); qv[..., :3] = v; qv[..., 3] = 0.0
    return qmul(qmul(q, qv), qinv(q))[..., :3]

def slerp(a, b, t):
    a = qnorm(a); b = qnorm(b)
    d = np.sum(a*b, axis=-1, keepdims=True)
    b = np.where(d < 0, -b, b); d = np.abs(d)
    th = np.arccos(np.clip(d, -1, 1))
    s = np.sin(th)
    w0 = np.where(s < 1e-6, 1-t, np.sin((1-t)*th)/np.maximum(s, 1e-9))
    w1 = np.where(s < 1e-6, t,   np.sin(t*th)/np.maximum(s, 1e-9))
    return qnorm(a*w0 + b*w1)

# ---------------------------------------------------------------- clip i/o
def load_clip(path):
    with open(path) as f: return json.load(f)

def dense_track(keys, n, kind):
    """Resample one channel to n dense frames (slerp for quats, lerp else)."""
    fr = np.array([k["frame"] for k in keys]); 
    if kind == "rotation":
        val = qnorm(np.array([k["value"] for k in keys], dtype=np.float64))
    else:
        val = np.array([k["value"] for k in keys], dtype=np.float64)
        if val.ndim == 1: val = val[:, None]
    out = np.empty((n,) + val.shape[1:])
    idx = np.searchsorted(fr, np.arange(n), side="right") - 1
    idx = np.clip(idx, 0, len(fr)-2) if len(fr) > 1 else np.zeros(n, dtype=int)
    f0, f1 = fr[idx], fr[np.minimum(idx+1, len(fr)-1)]
    t = np.where(f1 > f0, (np.arange(n)-f0)/np.maximum(f1-f0, 1), 0.0)
    if kind == "rotation":
        out = slerp(val[idx], val[np.minimum(idx+1, len(fr)-1)], t[:, None])
    else:
        out = val[idx]*(1-t[:, None]) + val[np.minimum(idx+1, len(fr)-1)]*t[:, None]
    if len(fr) == 1: out[:] = val[0]
    return out

class Clip:
    def __init__(self, doc):
        self.doc = doc; self.name = doc["name"]
        self.rate = doc["rate"]["num"] / doc["rate"]["den"]
        self.n = doc["range"]["end"] - doc["range"]["start"] + 1
        self.rot, self.trans = {}, None
        for c in doc["channels"]:
            t = c["target"]
            if t.get("kind") != "joint": continue
            if t["property"] == "rotation":
                self.rot[t["name"]] = dense_track(c["keys"], self.n, "rotation")
            elif t["property"] == "translation" and t["name"] == ROOT:
                self.trans = dense_track(c["keys"], self.n, "vec")
        if self.trans is None: self.trans = np.zeros((self.n, 3))
        self.joints = sorted(self.rot)

# ---------------------------------------------------------------- FK
class Rig:
    """canonical162: hierarchy + rest world pos/quat (from inverse bind)."""
    def __init__(self, path):
        d = load_clip(path)
        self.parent = {h["name"]: h["parent"] for h in d["hierarchy"]}
        self.rest_pos = {k: np.array(v["pos"]) for k, v in d["rest"].items()}
        self.rest_quat = {k: qnorm(np.array(v["quat_xyzw"])) for k, v in d["rest"].items()}
        self.order = []
        seen = set()
        def visit(j):
            if j in seen: return
            p = self.parent.get(j)
            if p: visit(p)
            seen.add(j); self.order.append(j)
        for j in self.parent: visit(j)
        # local bind offsets: child rest offset expressed in parent rest frame
        self.local_off = {}
        for j, p in self.parent.items():
            if p is None: self.local_off[j] = self.rest_pos[j]
            else: self.local_off[j] = qrot(qinv(self.rest_quat[p]),
                                           self.rest_pos[j] - self.rest_pos[p])

    def fk(self, clip, frames, mode):
        """World positions for all joints at `frames`.
        mode 'raw':   world_quat = parent_world * key
        mode 'bind':  world_quat = parent_world * rest_local * key
                      (rest_local = parent_rest^-1 * joint_rest)"""
        pos, quat = {}, {}
        for j in self.order:
            p = self.parent.get(j)
            key = clip.rot.get(j)
            kq = key[frames] if key is not None else np.tile(
                np.array([0., 0., 0., 1.]), (len(frames), 1))
            if p is None:
                quat[j] = kq if mode == "raw" else qmul(self.rest_quat[j], kq)
                pos[j] = clip.trans[frames] if j == ROOT else self.local_off[j][None, :]
            else:
                if mode == "bind":
                    rest_local = qmul(qinv(self.rest_quat[p]), self.rest_quat[j])
                    kq = qmul(rest_local, kq)
                quat[j] = qmul(quat[p], kq)
                pos[j] = pos[p] + qrot(quat[p], self.local_off[j][None, :])
        return pos, quat

# ---------------------------------------------------------------- features
def yaw_of(q):
    fwd = qrot(q, np.array([0., 0., 1.]))
    return math.atan2(float(fwd[0]), float(fwd[2]))

def features_for(clip, rig, fk_mode):
    """Feature matrix [n, D] + the root xz path. Frames whose horizon
    exceeds the clip are still computed with clamped horizon (database
    build excludes the tail; query side may clamp)."""
    n = clip.n
    pos, _ = rig.fk(clip, np.arange(n), fk_mode)
    root = clip.trans.copy()
    feet = np.stack([pos[f] for f in FEET], axis=1)          # [n,2,3]
    rootq = clip.rot[ROOT]
    feats = []
    for i in range(n):
        yaw = yaw_of(rootq[i]); c, s = math.cos(-yaw), math.sin(-yaw)
        def loc(v):  # world xz -> root-local xz
            return np.array([c*v[0] - s*v[2], s*v[0] + c*v[2]])
        row = []
        for h in HORIZONS:
            j = min(i + h, n - 1)
            row += list(loc(root[j] - root[i]))
        v = (root[min(i+1, n-1)] - root[max(i-1, 0)]) * (clip.rate / (min(i+1, n-1) - max(i-1, 0) or 1))
        row += list(loc(v))
        for fi in range(2):
            row += list(loc(feet[i, fi] - root[i])) + [feet[i, fi][1]]
            j = min(i + 1, n - 1)
            row += list((feet[j, fi] - feet[i, fi]) * clip.rate)
        row += [root[i][1]]
        feats.append(row)
    return np.array(feats), root, pos

TRAJ_DIM = 2 * len(HORIZONS) + 2   # trajectory block width (rest = pose)

# ---------------------------------------------------------------- database
class DB:
    def __init__(self, clips, rig, fk_mode):
        self.entries, blocks = [], []
        self.admission = {}
        for ci, clip in enumerate(clips):
            F, root, pos = features_for(clip, rig, fk_mode)
            usable = clip.n - max(HORIZONS)
            # database admission screen (the Pose Search "Exclude From
            # Database" analogue): a frame is a candidate only if the whole
            # horizon window stays inside physical bounds.
            feet_y = np.stack([pos[f][:, 1] for f in FEET])       # [2, n]
            hip_y = root[:, 1]
            ok = np.ones(clip.n, dtype=bool)
            for i in range(clip.n):
                w = slice(i, min(i + max(HORIZONS), clip.n))
                ok[i] = (hip_y[w].min() >= 0.55 and hip_y[w].max() <= 1.15
                         and feet_y[:, w].min() >= -0.06)
            self.admission[clip.name] = (int(ok[:usable].sum()), usable)
            for i in range(usable):
                if not ok[i]: continue
                self.entries.append((ci, i)); blocks.append(F[i])
            setattr(self, f"root_{ci}", root); setattr(self, f"pos_{ci}", pos)
        self.F = np.array(blocks)
        self.mu = self.F.mean(axis=0); self.sd = self.F.std(axis=0) + 1e-9
        self.Z = (self.F - self.mu) / self.sd
        self.clips = clips

    def query(self, qfeat, w_traj=1.0, w_pose=1.0, exclude=None):
        z = (qfeat - self.mu) / self.sd
        d = self.Z - z
        cost = (w_traj * np.sum(d[:, :TRAJ_DIM]**2, axis=1)
                + w_pose * np.sum(d[:, TRAJ_DIM:]**2, axis=1))
        if exclude is not None: cost[exclude] = np.inf
        k = int(np.argmin(cost))
        return k, float(cost[k])

# ---------------------------------------------------------------- census
def kinematic_census(clip, rig, fk_mode):
    n = clip.n
    pos, _ = rig.fk(clip, np.arange(n), fk_mode)
    names = [j for j in pos if j in clip.rot]
    P = np.stack([pos[j] for j in names])
    step = np.linalg.norm(np.diff(P, axis=1), axis=2) * 1000.0   # mm / frame
    feet = np.stack([pos[f] for f in FEET])
    ground = np.percentile(feet[:, :, 1], 2)
    lift = (feet[:, :, 1] - ground)
    peaks = 0
    for s in range(2):
        L = lift[:, s]
        peaks += int(np.sum((L[1:-1] > L[:-2]) & (L[1:-1] >= L[2:]) & (L[1:-1] > 0.03)))
    # contact slide: frames with a foot within 20mm of ground, horizontal speed
    spd = np.linalg.norm(np.diff(feet[:, :, [0, 2]], axis=0), axis=2) * clip.rate * 1000
    contact = lift[:-1] < 0.02
    slide = spd[contact] if contact.any() else np.array([0.0])
    return {
        "frames": n, "rate": clip.rate, "joints_fk": len(names),
        "max_joint_step_mm": round(float(step.max()), 1),
        "max_joint_step_joint": names[int(np.unravel_index(np.argmax(step), step.shape)[0])],
        "step_peaks_feet": peaks,
        "ankle_lift_p95_norm": round(float(np.percentile(lift, 95)), 3),
        "contact_slide_p90_mm_s": round(float(np.percentile(slide, 90)), 1),
        "root_travel_xz_m": round(float(np.sum(np.linalg.norm(np.diff(clip.trans[:, [0, 2]], axis=0), axis=1))), 3),
        "hip_height_mean_m": round(float(np.mean(clip.trans[:, 1])), 3),
    }

def sha256_file(path):
    return hashlib.sha256(open(path, "rb").read()).hexdigest()
