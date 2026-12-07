#!/usr/bin/env python3
"""T13: freeze motion-clip/2 documents INTO a candidate GLB as in-GLB animations.

Deterministic: animation data appended to the BIN chunk in a fixed order
(clips sorted by name, channels in document order), float32 little-endian,
4-byte alignment with zero padding. Twin runs are byte-identical.

Rotation channel values in a clip are pose DELTAS (binder of record:
rest * delta); glTF animation values are absolute, so each key is composed
rest * delta here. Translation values are already absolute glTF-local.
With --zero, every rotation key is replaced by the rest rotation and every
translation by the rest translation: the planted zero-amplitude control.
"""
import hashlib, json, math, struct, sys

import numpy as np

src_path, out_path = sys.argv[1], sys.argv[2]
clip_paths = sys.argv[3:]
zero = "--zero" in clip_paths
clip_paths = [p for p in clip_paths if p != "--zero"]

def load_glb(p):
    d = open(p, "rb").read()
    assert d[:4] == b"glTF"
    ln = struct.unpack("<I", d[12:16])[0]
    j = json.loads(d[20:20 + ln])
    off = 20 + ln
    bln = struct.unpack("<I", d[off:off + 4])[0]
    return j, bytearray(d[off + 8:off + 8 + bln])

def qmul(a, b):
    ax, ay, az, aw = a; bx, by, bz, bw = b
    return [aw*bx + ax*bw + ay*bz - az*by, aw*by - ax*bz + ay*bw + az*bx,
            aw*bz + ax*by - ay*bx + az*bw, aw*bw - ax*bx - ay*by - az*bz]

j, b = load_glb(src_path)
nodes = j["nodes"]
name2idx = {n.get("name"): i for i, n in enumerate(nodes)}

def add_accessor(data_bytes, ctype, atype, count, mn=None, mx=None):
    while len(b) % 4:
        b.append(0)
    off = len(b)
    b.extend(data_bytes)
    bv = len(j["bufferViews"])
    j["bufferViews"].append({"buffer": 0, "byteOffset": off, "byteLength": len(data_bytes)})
    acc = {"bufferView": bv, "componentType": ctype, "type": atype, "count": count}
    if mn is not None:
        acc["min"] = mn; acc["max"] = mx
    j["accessors"].append(acc)
    return len(j["accessors"]) - 1

clips = [json.load(open(p)) for p in clip_paths]
clips.sort(key=lambda c: c["name"])

animations = []
for doc in clips:
    rate = doc["rate"]["num"] / doc["rate"]["den"]
    samplers, channels = [], []
    for ch in doc["channels"]:
        tgt = ch["target"]
        ni = name2idx[tgt["name"]]
        node = nodes[ni]
        keys = ch["keys"]
        times = np.array([k["frame"] / rate for k in keys], dtype="<f4")
        if tgt["property"] == "rotation":
            rest = node.get("rotation", [0, 0, 0, 1])
            vals = []
            for k in keys:
                v = rest if zero else qmul(rest, k["value"])
                n = math.sqrt(sum(x * x for x in v))
                vals.append([x / n for x in v])
            arr = np.array(vals, dtype="<f4")
            path = "rotation"
        elif tgt["property"] == "translation":
            rest = node.get("translation", [0, 0, 0])
            vals = [rest if zero else k["value"] for k in keys]
            arr = np.array(vals, dtype="<f4")
            path = "translation"
        else:
            raise SystemExit(f"unsupported property {tgt['property']}")
        tacc = add_accessor(times.tobytes(), 5126, "SCALAR", len(keys),
                            [float(times.min())], [float(times.max())])
        vacc = add_accessor(arr.tobytes(), 5126, "VEC4" if path == "rotation" else "VEC3", len(keys))
        interp = "STEP" if all(k["interp"] == "step" for k in keys) else "LINEAR"
        samplers.append({"input": tacc, "output": vacc, "interpolation": interp})
        channels.append({"sampler": len(samplers) - 1,
                         "target": {"node": ni, "path": path}})
    animations.append({"name": doc["name"], "samplers": samplers, "channels": channels})

j["animations"] = animations
j["buffers"][0]["byteLength"] = len(b)
js = json.dumps(j, separators=(",", ":")).encode()
js += b" " * ((4 - len(js) % 4) % 4)
res = b"glTF" + struct.pack("<II", 2, 12 + 8 + len(js) + 8 + len(b))
res += struct.pack("<I", len(js)) + b"JSON" + js
res += struct.pack("<I", len(b)) + b"BIN\x00" + bytes(b)
open(out_path, "wb").write(res)
print("INJECT-OK", out_path, hashlib.sha256(res).hexdigest(),
      [(a["name"], len(a["channels"])) for a in animations])
