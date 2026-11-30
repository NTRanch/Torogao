#!/usr/bin/env python3
"""T2-A proof driver: measures the production PSD morphs on the
tranche-2 carrier with the trials' method -- apply the PSD
weight law to the authored morph fields, measure surface verts.

Scenarios: seat (plane to 25 mm, hold), press (sphere r45 to
25 mm), press_probe on breast (40 mm, in-envelope by design)
and on upper_arm (40 mm against a 25 mm envelope: saturation
must clamp and REPORT), zero (control iii), and the planted
bone-falloff control morph through the seat gate (control ii).

Weights use the same law as torogao-rig's `psd_weights`:
weight = clamp(depth / max_depth), excess_mm =
max(0, depth - max_depth) * 1000. The Rust side gates the law
itself; this driver gates the authored geometry.

Stdlib only. Usage: proof_driver.py OUT.json
"""
import hashlib
import json
import math
import struct
import sys
from pathlib import Path

WORK = Path.home() / ".local/share/pax/softbody-tranche2-20261129"
CARRIER = WORK / "carrier-t2a.glb"
SIDECAR = WORK / "carrier-t2a-regions.json"

# --- load carrier ---------------------------------------------------
raw = CARRIER.read_bytes()
assert raw[:4] == b"glTF"
json_len = struct.unpack("<I", raw[12:16])[0]
gltf = json.loads(raw[20:20 + json_len])
bin_off = 20 + json_len
bin_len = struct.unpack("<I", raw[bin_off:bin_off + 4])[0]
bin_data = raw[bin_off + 8:bin_off + 8 + bin_len]
side = json.loads(SIDECAR.read_text())

def read_vec3(acc_i):
    acc = gltf["accessors"][acc_i]
    if "bufferView" not in acc:
        return [(0.0, 0.0, 0.0)] * acc["count"]
    bv = gltf["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    return [struct.unpack_from("<3f", bin_data, off + 12 * i)
            for i in range(acc["count"])]

prim = gltf["meshes"][0]["primitives"][0]
pos = read_vec3(prim["attributes"]["POSITION"])
names = gltf["meshes"][0]["extras"]["targetNames"]
deltas = {}
for name, target in zip(names, prim["targets"]):
    deltas[name] = read_vec3(target["POSITION"])

def psd_weight(depth_m, max_depth_m):
    """The binding's law, mirrored for measurement."""
    w = max(0.0, min(1.0, depth_m / max_depth_m))
    excess_mm = max(0.0, depth_m - max_depth_m) * 1000.0
    return w, excess_mm

def deform(morph, weight, indices):
    d = deltas[morph]
    return {i: tuple(pos[i][k] + weight * d[i][k] for k in range(3))
            for i in indices}

def finite(p):
    return all(math.isfinite(v) for v in p)

out = {"carrier_sha256": hashlib.sha256(raw).hexdigest(), "scenarios": {}}
traj = hashlib.sha256()

def feed(points):
    for p in points:
        traj.update(struct.pack("<3f", *p))

# --- seat: plane to 25 mm on both buttocks --------------------------
D_SEAT = 0.025
seat_res = {}
for region_name in ("buttock_l", "buttock_r"):
    e = side["regions"][region_name]
    env = side["seat_envelope_m"]["buttock"]
    w, excess = psd_weight(D_SEAT, env)
    Q = e["seat"]["patch_point"]
    plane_y = Q[1] + D_SEAT
    deformed = deform(e["seat"]["morph"], w, e["indices"])
    core = [i for i in e["indices"] if e["seat"]["falloff"][i] >= 0.5]
    residual = max(max(0.0, plane_y - deformed[i][1]) for i in core)
    assert all(finite(deformed[i]) for i in e["indices"])
    feed([deformed[i] for i in sorted(deformed)])
    seat_res[region_name] = {
        "weight": w, "excess_mm": excess, "core_verts": len(core),
        "core_residual_mm": residual * 1000.0}
out["scenarios"]["seat"] = seat_res

# CONTROL (ii): bone-falloff morph through the same seat gate.
ctrl_res = {}
env = side["seat_envelope_m"]["buttock"]
w, _ = psd_weight(D_SEAT, env)
for region_name in ("buttock_l", "buttock_r"):
    e = side["regions"][region_name]
    Q = e["seat"]["patch_point"]
    plane_y = Q[1] + D_SEAT
    deformed = deform(side["control"]["morph"], w, e["indices"])
    core = [i for i in e["indices"] if side["control"]["falloff"][i] >= 0.5]
    residual = max(max(0.0, plane_y - deformed[i][1]) for i in core)
    ctrl_res[region_name] = {"core_verts": len(core),
                             "core_residual_mm": residual * 1000.0}
out["scenarios"]["seat_control_bone_falloff"] = ctrl_res

# --- press: sphere r45 to 25 mm on breast_l --------------------------
def press_scenario(region_name, depth_m):
    e = side["regions"][region_name]
    kind = e["kind"]
    env = side["press_envelope_m"][kind]
    w, excess = psd_weight(depth_m, env)
    pr = e["press"]
    out_dir = tuple(-v for v in pr["dir"])
    C = tuple(pr["centre_rest"][k] - out_dir[k] * depth_m for k in range(3))
    Rs = side["sphere_radius_m"]
    deformed = deform(pr["morph"], w, e["indices"])
    cv = pr["contact_vert"]
    indent = sum((deformed[cv][k] - pos[cv][k]) * pr["dir"][k]
                 for k in range(3))
    resid_pen = 0.0
    for i in e["indices"]:
        pen = Rs - math.dist(deformed[i], C)
        resid_pen = max(resid_pen, pen)
    assert all(finite(deformed[i]) for i in e["indices"])
    feed([deformed[i] for i in sorted(deformed)])
    return {"weight": w, "excess_mm": excess,
            "indentation_mm": indent * 1000.0,
            "indentation_err_mm": indent * 1000.0 - depth_m * 1000.0,
            "residual_penetration_mm": resid_pen * 1000.0,
            "centre_residual_penetration_mm":
                max(0.0, Rs - math.dist(deformed[cv], C)) * 1000.0}

out["scenarios"]["press"] = press_scenario("breast_l", 0.025)
out["scenarios"]["press_probe_breast"] = press_scenario("breast_l", 0.040)
out["scenarios"]["press_probe_arm"] = press_scenario("upper_arm_l", 0.040)

# --- zero-depth control (iii) ----------------------------------------
w0, ex0 = psd_weight(0.0, side["press_envelope_m"]["breast"])
deformed0 = deform("SB_Breast_L_Press", w0,
                   side["regions"]["breast_l"]["indices"])
identical = all(deformed0[i] == pos[i] for i in deformed0)
out["scenarios"]["zero"] = {"weight": w0, "excess_mm": ex0,
                            "verts_identical_to_rest": identical}

out["trajectory_sha256"] = traj.hexdigest()
text = json.dumps(out, indent=1, sort_keys=True)
Path(sys.argv[1]).write_text(text)
print(text)
