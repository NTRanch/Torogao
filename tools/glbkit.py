"""Shared GLB + motion-clip evaluation kit for Lane GA tools.

Pure numpy + stdlib. Evaluates torogao-motion-clip/2 channels
(step / linear / cubic Hermite, per torogao-format's
motion_clip_eval semantics: the segment's mode is the segment
START key's interp; cubic is Hermite over explicit tangents,
derivatives with respect to frames; quaternion cubic results
are renormalised; linear quaternions slerp; end values hold
outside the keyed span) and forward kinematics over a GLB
skin's node hierarchy.
"""
import json
import math
import struct

import numpy as np

# ---------- quaternions (x, y, z, w) ----------

def q_mul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return np.array([
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ])


def q_conj(q):
    return np.array([-q[0], -q[1], -q[2], q[3]])


def q_norm(q):
    n = float(np.linalg.norm(q))
    return q / n if n > 0 else np.array([0.0, 0.0, 0.0, 1.0])


def q_slerp(a, b, t):
    a = q_norm(a); b = q_norm(b)
    d = float(np.dot(a, b))
    if d < 0:
        b = -b; d = -d
    if d > 0.9995:
        return q_norm(a + t * (b - a))
    theta = math.acos(max(-1.0, min(1.0, d)))
    s = math.sin(theta)
    return (math.sin((1 - t) * theta) / s) * a + (math.sin(t * theta) / s) * b


def q_axis_angle(axis, angle):
    axis = np.asarray(axis, dtype=float)
    axis = axis / np.linalg.norm(axis)
    s = math.sin(angle / 2)
    return np.array([axis[0] * s, axis[1] * s, axis[2] * s, math.cos(angle / 2)])


def q_to_mat(q):
    x, y, z, w = q_norm(q)
    return np.array([
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
    ])


def mat_to_q(m):
    tr = m[0, 0] + m[1, 1] + m[2, 2]
    if tr > 0:
        s = math.sqrt(tr + 1.0) * 2
        return np.array([(m[2, 1] - m[1, 2]) / s, (m[0, 2] - m[2, 0]) / s,
                         (m[1, 0] - m[0, 1]) / s, 0.25 * s])
    i = int(np.argmax([m[0, 0], m[1, 1], m[2, 2]]))
    if i == 0:
        s = math.sqrt(1.0 + m[0, 0] - m[1, 1] - m[2, 2]) * 2
        return np.array([0.25 * s, (m[0, 1] + m[1, 0]) / s, (m[0, 2] + m[2, 0]) / s,
                         (m[2, 1] - m[1, 2]) / s])
    if i == 1:
        s = math.sqrt(1.0 + m[1, 1] - m[0, 0] - m[2, 2]) * 2
        return np.array([(m[0, 1] + m[1, 0]) / s, 0.25 * s, (m[1, 2] + m[2, 1]) / s,
                         (m[0, 2] - m[2, 0]) / s])
    s = math.sqrt(1.0 + m[2, 2] - m[0, 0] - m[1, 1]) * 2
    return np.array([(m[0, 2] + m[2, 0]) / s, (m[1, 2] + m[2, 1]) / s, 0.25 * s,
                     (m[1, 0] - m[0, 1]) / s])


def trs_matrix(t, q, s):
    m = np.eye(4)
    m[:3, :3] = q_to_mat(q) * np.asarray(s, dtype=float)
    m[:3, 3] = np.asarray(t, dtype=float)
    return m


# ---------- clip evaluation ----------

def _hermite(v0, v1, m0, m1, dt, t):
    t2 = t * t; t3 = t2 * t
    return ((2 * t3 - 3 * t2 + 1) * v0 + (t3 - 2 * t2 + t) * (m0 * dt)
            + (-2 * t3 + 3 * t2) * v1 + (t3 - t2) * (m1 * dt))


def sample_channel(keys, frame):
    """keys: list of clip key dicts. Returns np.array value or str."""
    if frame <= keys[0]["frame"]:
        return _val(keys[0])
    if frame >= keys[-1]["frame"]:
        return _val(keys[-1])
    for i in range(len(keys) - 1):
        k0, k1 = keys[i], keys[i + 1]
        if k0["frame"] <= frame < k1["frame"]:
            mode = k0.get("interp", "step")
            if mode == "step":
                return _val(k0)
            t = (frame - k0["frame"]) / (k1["frame"] - k0["frame"])
            v0, v1 = _val(k0), _val(k1)
            if isinstance(v0, str):
                return v0
            if mode == "linear":
                if len(v0) == 4 and _is_quat_channel(k0):
                    return q_slerp(v0, v1, t)
                return v0 + t * (v1 - v0)
            # cubic Hermite
            m0 = np.asarray(k0.get("out_tangent") or [0.0] * len(v0), dtype=float)
            m1 = np.asarray(k1.get("in_tangent") or [0.0] * len(v0), dtype=float)
            out = _hermite(v0, v1, m0, m1, float(k1["frame"] - k0["frame"]), t)
            if len(v0) == 4 and _is_quat_channel(k0):
                return q_norm(out)
            return out
    return _val(keys[-1])


def _is_quat_channel(key):
    return key.get("_quat", False)


def _val(key):
    v = key["value"]
    if isinstance(v, str):
        return v
    return np.asarray(v, dtype=float)


def evaluate_clip(clip, frame):
    """Returns {(kind, name, property): value} at an integer frame."""
    out = {}
    for ch in clip["channels"]:
        tgt = ch["target"]
        keys = [dict(k) for k in ch["keys"]]
        if tgt["property"] == "rotation":
            for k in keys:
                k["_quat"] = True
        out[(tgt["kind"], tgt["name"], tgt["property"])] = sample_channel(keys, frame)
    return out


# ---------- GLB ----------

_COMP = {5120: ("b", 1), 5121: ("B", 1), 5122: ("h", 2), 5123: ("H", 2),
         5125: ("I", 4), 5126: ("f", 4)}
_NCOMP = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


class Glb:
    def __init__(self, path):
        data = open(path, "rb").read()
        assert data[:4] == b"glTF", path
        jlen = struct.unpack("<I", data[12:16])[0]
        self.json = json.loads(data[20:20 + jlen])
        boff = 20 + jlen
        blen = struct.unpack("<I", data[boff:boff + 4])[0]
        self.bin = data[boff + 8:boff + 8 + blen]
        self.nodes = self.json["nodes"]
        self.parent = {}
        for i, n in enumerate(self.nodes):
            for c in n.get("children", []):
                self.parent[c] = i
        self.name_to_idx = {n.get("name"): i for i, n in enumerate(self.nodes)}
        skin = self.json["skins"][0]
        self.joints = skin["joints"]
        self.ibm = self.accessor(skin["inverseBindMatrices"]).reshape(-1, 4, 4).transpose(0, 2, 1)

    def accessor(self, idx):
        acc = self.json["accessors"][idx]
        bv = self.json["bufferViews"][acc["bufferView"]]
        off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
        fmt, size = _COMP[acc["componentType"]]
        n = _NCOMP[acc["type"]]
        count = acc["count"]
        stride = bv.get("byteStride")
        if stride and stride != size * n:
            out = np.empty((count, n), dtype=np.float64 if fmt == "f" else np.int64)
            for i in range(count):
                vals = struct.unpack_from("<" + fmt * n, self.bin, off + i * stride)
                out[i] = vals
            return out
        arr = np.frombuffer(self.bin, dtype=np.dtype(fmt).newbyteorder("<"),
                            count=count * n, offset=off)
        return arr.reshape(count, n).astype(np.float64) if n > 1 else arr.astype(np.float64)

    def rest_local(self, idx):
        n = self.nodes[idx]
        if "matrix" in n:
            m = np.asarray(n["matrix"], dtype=float).reshape(4, 4).T
            return m
        t = n.get("translation", [0.0, 0.0, 0.0])
        q = n.get("rotation", [0.0, 0.0, 0.0, 1.0])
        s = n.get("scale", [1.0, 1.0, 1.0])
        return trs_matrix(t, np.asarray(q, dtype=float), s)

    def fk(self, pose=None, placement=None):
        """World matrices per node index. pose: evaluate_clip output.
        placement: 4x4 scene placement applied above the roots."""
        pose = pose or {}
        world = {}
        roots = [i for i in range(len(self.nodes)) if i not in self.parent]
        order = []
        stack = list(roots)
        while stack:
            i = stack.pop()
            order.append(i)
            stack.extend(self.nodes[i].get("children", []))
        for i in order:
            n = self.nodes[i]
            name = n.get("name")
            local = self.rest_local(i)
            if name is not None:
                t = pose.get(("joint", name, "translation"))
                r = pose.get(("joint", name, "rotation"))
                s = pose.get(("joint", name, "scale"))
                if t is not None or r is not None or s is not None:
                    rn = self.nodes[i]
                    lt = t if t is not None else rn.get("translation", [0.0, 0.0, 0.0])
                    lr = r if r is not None else rn.get("rotation", [0.0, 0.0, 0.0, 1.0])
                    ls = s if s is not None else rn.get("scale", [1.0, 1.0, 1.0])
                    local = trs_matrix(np.asarray(lt, dtype=float),
                                       np.asarray(lr, dtype=float),
                                       np.asarray(ls, dtype=float))
            if i in self.parent:
                world[i] = world[self.parent[i]] @ local
            else:
                world[i] = (placement @ local) if placement is not None else local
        return world

    def joint_world_pos(self, world, name):
        idx = self.name_to_idx[name]
        return world[idx][:3, 3].copy()

    def skinned_vertices(self, world, prim_filter, max_samples=1500):
        """Sampled skinned vertex positions (world space) over the
        mesh prims whose node name passes prim_filter."""
        pts = []
        tris = []
        base = 0
        for ni, n in enumerate(self.nodes):
            if "mesh" not in n or not prim_filter(n.get("name", "")):
                continue
            mesh = self.json["meshes"][n["mesh"]]
            node_world = world[ni]
            for prim in mesh["primitives"]:
                pos = self.accessor(prim["attributes"]["POSITION"])
                if "JOINTS_0" in prim["attributes"] and "WEIGHTS_0" in prim["attributes"]:
                    jts = self.accessor(prim["attributes"]["JOINTS_0"]).astype(int)
                    wts = self.accessor(prim["attributes"]["WEIGHTS_0"])
                    skin_mats = np.array([world[self.joints[j]] @ self.ibm[j]
                                          for j in range(len(self.joints))])
                    hom = np.concatenate([pos, np.ones((len(pos), 1))], axis=1)
                    acc = np.zeros((len(pos), 3))
                    for k in range(4):
                        m = skin_mats[jts[:, k]]
                        sk = np.einsum("nij,nj->ni", m, hom)[:, :3]
                        acc += wts[:, k:k + 1] * sk
                    world_pos = acc
                else:
                    hom = np.concatenate([pos, np.ones((len(pos), 1))], axis=1)
                    world_pos = (node_world @ hom.T).T[:, :3]
                idx = None
                if "indices" in prim:
                    idx = self.accessor(prim["indices"]).astype(int).reshape(-1, 3)
                pts.append(world_pos)
                if idx is not None:
                    tris.append(idx + base)
                base += len(world_pos)
        if not pts:
            return np.zeros((0, 3)), np.zeros((0, 3), dtype=int)
        verts = np.concatenate(pts)
        tri = np.concatenate(tris) if tris else np.zeros((0, 3), dtype=int)
        if len(verts) > max_samples:
            step = int(math.ceil(len(verts) / max_samples))
            keep = np.arange(0, len(verts), step)
            remap = -np.ones(len(verts), dtype=int)
            remap[keep] = np.arange(len(keep))
            tri = tri[np.all(remap[tri] >= 0, axis=1)]
            tri = remap[tri]
            verts = verts[keep]
        return verts, tri
