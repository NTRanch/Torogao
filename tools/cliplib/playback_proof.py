#!/usr/bin/env python3
"""T13 playback proof: sample a GLB's in-GLB animations directly (glTF
animation semantics: LINEAR slerp/lerp between keys), skin the vertices with
LBS from the GLB's own joints/weights/IBMs, and measure displacement vs the
rest pose. Also verifies loop closure (pose at t=0 vs t=duration).
Usage: playback_proof.py <glb> <anim_name> <t1> [<t2> ...]
"""
import json, math, struct, sys

import numpy as np

def load(p):
    d = open(p, "rb").read()
    ln = struct.unpack("<I", d[12:16])[0]
    j = json.loads(d[20:20 + ln])
    off = 20 + ln
    bln = struct.unpack("<I", d[off:off + 4])[0]
    return j, d[off + 8:off + 8 + bln]

def acc(j, b, ai):
    a = j["accessors"][ai]
    if "sparse" in a:
        ncomp = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[a["type"]]
        fmt = {5126: "f", 5123: "H", 5125: "I", 5121: "B"}[a["componentType"]]
        out = np.zeros((a["count"], ncomp))
        sp = a["sparse"]
        def raw(acc_, count, nc, ctype=None):
            bv = j["bufferViews"][acc_["bufferView"]]
            o = bv.get("byteOffset", 0) + acc_.get("byteOffset", 0)
            f2 = {5126: "f", 5123: "H", 5125: "I", 5121: "B"}[acc_.get("componentType", ctype)]
            return np.frombuffer(b[o:o + count * nc * struct.calcsize(f2)], dtype=f2).reshape(count, nc)
        idx = raw(sp["indices"], sp["count"], 1).reshape(-1).astype(int)
        vals = raw(sp["values"], sp["count"], ncomp, a["componentType"])
        out[idx] = vals.astype(np.float64) if fmt == "f" else vals
        return out
    bv = j["bufferViews"][a["bufferView"]]
    o = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
    ncomp = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[a["type"]]
    fmt = {5126: "f", 5123: "H", 5125: "I", 5121: "B"}[a["componentType"]]
    arr = np.frombuffer(b[o:o + a["count"] * ncomp * struct.calcsize(fmt)], dtype=fmt)
    return arr.reshape(a["count"], ncomp).astype(np.float64)

def qmat(q):
    x, y, z, w = q
    return np.array([[1-2*(y*y+z*z), 2*(x*y-z*w), 2*(x*z+y*w)],
                     [2*(x*y+z*w), 1-2*(x*x+z*z), 2*(y*z-x*w)],
                     [2*(x*z-y*w), 2*(y*z+x*w), 1-2*(x*x+y*y)]])

def slerp(a, bq, t):
    d = float(np.dot(a, bq))
    if d < 0:
        bq = -bq; d = -d
    if d > 0.9995:
        r = a + t * (bq - a)
        return r / np.linalg.norm(r)
    th = math.acos(min(1.0, d)); s = math.sin(th)
    return (math.sin((1-t)*th) * a + math.sin(t*th) * bq) / s

def sample_anim(j, b, anim, t):
    out = {}
    for ch in anim["channels"]:
        s = anim["samplers"][ch["sampler"]]
        times = acc(j, b, s["input"]).reshape(-1)
        vals = acc(j, b, s["output"])
        if t <= times[0]:
            v = vals[0]
        elif t >= times[-1]:
            v = vals[-1]
        else:
            i = int(np.searchsorted(times, t)) - 1
            f = (t - times[i]) / (times[i+1] - times[i])
            if s.get("interpolation") == "STEP":
                v = vals[i]
            elif ch["target"]["path"] == "rotation":
                v = slerp(vals[i], vals[i+1], f)
            else:
                v = vals[i] * (1-f) + vals[i+1] * f
        out[ch["target"]["node"]] = (ch["target"]["path"], v)
    return out

def skinned_positions(j, b, overrides):
    nodes = j["nodes"]
    parent = {}
    for i, n in enumerate(nodes):
        for c in n.get("children", []):
            parent[c] = i
    def local(i):
        n = nodes[i]
        t = np.array(n.get("translation", [0, 0, 0]), float)
        q = np.array(n.get("rotation", [0, 0, 0, 1]), float)
        s = np.array(n.get("scale", [1, 1, 1]), float)
        if i in overrides:
            path, v = overrides[i]
            if path == "rotation":
                q = v
            elif path == "translation":
                t = v
        M = np.eye(4); M[:3, :3] = qmat(q) * s; M[:3, 3] = t
        return M
    G = [None] * len(nodes)
    def comp(i):
        if G[i] is None:
            M = local(i)
            if i in parent:
                M = comp(parent[i]) @ M
            G[i] = M
        return G[i]
    for i in range(len(nodes)):
        comp(i)
    skin = j["skins"][0]
    joints = skin["joints"]
    ibms = acc(j, b, skin["inverseBindMatrices"]).reshape(-1, 4, 4).transpose(0, 2, 1)
    smats = np.array([G[ji] @ ibms[k] for k, ji in enumerate(joints)])
    result = {}
    for mi, m in enumerate(j["meshes"]):
        for pr in m["primitives"]:
            at = pr["attributes"]
            if "JOINTS_0" not in at:
                continue
            pos = acc(j, b, at["POSITION"])
            jj = acc(j, b, at["JOINTS_0"]).astype(int)
            ww = acc(j, b, at["WEIGHTS_0"])
            ph = np.concatenate([pos, np.ones((len(pos), 1))], axis=1)
            out = np.zeros_like(pos)
            for ji in np.unique(jj):
                wsel = np.where(jj == ji, ww, 0.0).sum(axis=1)
                sel = wsel > 0
                if sel.any():
                    out[sel] += wsel[sel, None] * (ph[sel] @ smats[ji].T)[:, :3]
            result[m.get("name", str(mi))] = out
    return result

path, anim_name = sys.argv[1], sys.argv[2]
times = [float(x) for x in sys.argv[3:]]
j, b = load(path)
anim = next(a for a in j["animations"] if a["name"] == anim_name)
dur = max(float(acc(j, b, s["input"]).max()) for s in anim["samplers"])
rest = skinned_positions(j, b, {})
report = {"anim": anim_name, "duration_s": dur, "samples": {}}
for t in times:
    posed = skinned_positions(j, b, sample_anim(j, b, anim, t))
    mx, tot, cnt = 0.0, 0.0, 0
    for name, arr in posed.items():
        d = np.linalg.norm(arr - rest[name], axis=1)
        mx = max(mx, float(d.max())); tot += float(d.sum()); cnt += len(d)
    report["samples"][str(t)] = {"max_disp_m": mx, "mean_disp_m": tot / cnt}
p0 = skinned_positions(j, b, sample_anim(j, b, anim, 0.0))
p1 = skinned_positions(j, b, sample_anim(j, b, anim, dur))
report["closure_max_abs_m"] = max(float(np.abs(p1[n] - p0[n]).max()) for n in p0)
print(json.dumps(report, indent=1))
