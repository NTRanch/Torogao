#!/usr/bin/env python3
"""Build the tranche-2 production softbody carrier (stage T2-A).

A COPY of Lana's admitted six-dial rig (sha256 2ff391ba...) plus:
  * the full PLAN SS8 template auxiliary bone set (breast L/R,
    buttock L/R, thigh-soft L/R, belly, upper-arm L/R chains,
    Nipple_L/R anchors, SeatAnchor),
  * production PSD morphs for the press + seat families across
    all five region kinds, authored analytically with
    SURFACE falloff: each vertex's morph weight derives from
    its signed distance to the region's contact-patch surface
    at rest (sphere patch for press, plane patch for seat) --
    never distance-to-bone (the trial defect this cures),
  * one deliberately bone-falloff-authored control morph
    (CTRL_SeatBone) the proof gate must FAIL,
  * the full softbody declaration in GLB extensions, with
    per-region PSD links (tranche-2 binding).

Fleet morph naming convention: SB_<Kind>_<Side>_Press /
SB_<Kind>_<Side>_Seat; centre regions omit the side
(SB_Belly_Press). A new girl re-runs this script with her own
region table (patch geometry + dial-derived sizes); nothing
here is a hand edit.

Stdlib only. The admitted rig is READ-ONLY; verified by hash.
"""
import hashlib
import json
import math
import struct
import sys
from pathlib import Path

WORK = Path.home() / ".local/share/pax/softbody-tranche2-20261129"
SRC = (Path.home() / ".local/share/pax/lana-proportion-dials-tier1-20261129"
       / "work/lana_candidate_tier1.glb")
DST = WORK / "carrier-t2a.glb"
REGIONS_OUT = WORK / "carrier-t2a-regions.json"
EXPECTED_SHA = "2ff391ba6db782b5e7b38220528d1a426b05292e0b05bbd53c402f8ac28fe5f5"

# ------------------------------------------------------------------
# Region table (the parameterization). Patch geometry is stated
# per region; envelopes (metres) are set from the trial data:
# press must cover the trial's 40 mm probe in-envelope for
# breast; seat envelopes cover the 25 mm trial depth with
# margin. Reasoning lives in the stage record.
# ------------------------------------------------------------------
PRESS_ENVELOPE = {"breast": 0.045, "buttock": 0.040, "thigh": 0.035,
                  "belly": 0.040, "upper_arm": 0.025}
SEAT_ENVELOPE = {"buttock": 0.030, "thigh": 0.030}
SPHERE_R = 0.045  # press indenter radius (the trial's r45 sphere)

# (region name, kind, chain root name, select radius, z filter)
REGION_DEFS = [
    ("breast_l", "breast", "Breast_L", 0.105, "front"),
    ("breast_r", "breast", "Breast_R", 0.105, "front"),
    ("buttock_l", "buttock", "Buttock_L", 0.115, "back"),
    ("buttock_r", "buttock", "Buttock_R", 0.115, "back"),
    ("thigh_l", "thigh", "ThighSoft_L", 0.088, None),
    ("thigh_r", "thigh", "ThighSoft_R", 0.088, None),
    ("belly", "belly", "Belly", 0.100, "front_loose"),
    ("upper_arm_l", "upper_arm", "UpperArmSoft_L", 0.062, None),
    ("upper_arm_r", "upper_arm", "UpperArmSoft_R", 0.062, None),
]
PRESS_DIR = {  # unit vector INTO the body at the contact patch
    "breast": (0.0, 0.0, -1.0), "buttock": (0.0, 0.0, 1.0),
    "thigh": (0.0, 0.0, -1.0), "belly": (0.0, 0.0, -1.0),
    "upper_arm_l": (-1.0, 0.0, 0.0), "upper_arm_r": (1.0, 0.0, 0.0),
}
# Seat patch: (plane normal pointing OUT of the body surface,
# squash direction INTO the body). Buttock sits on its underside
# (normal -Y out, squash +Y); thigh seats on its posterior
# (normal -Z out, squash +Z).
SEAT_PATCH = {"buttock": ((0.0, -1.0, 0.0), (0.0, 1.0, 0.0), 0.085),
              "thigh": ((0.0, 0.0, -1.0), (0.0, 0.0, 1.0), 0.075)}
SIZE_FIRM = {  # (size_norm from her dials, firmness authored)
    "breast": (0.62, 0.55), "buttock": (0.58, 0.5), "thigh": (0.5, 0.5),
    "belly": (0.45, 0.45), "upper_arm": (0.4, 0.5),
}

# --- mat4 helpers (column-major, glTF order) --------------------

def mat_mul(a, b):
    out = [0.0] * 16
    for c in range(4):
        for r in range(4):
            out[c * 4 + r] = sum(a[k * 4 + r] * b[c * 4 + k] for k in range(4))
    return out

def mat_from_trs(t, q, s):
    x, y, z, w = q
    xx, yy, zz = x * x, y * y, z * z
    xy, xz, yz = x * y, x * z, y * z
    wx, wy, wz = w * x, w * y, w * z
    return [
        (1 - 2 * (yy + zz)) * s[0], 2 * (xy + wz) * s[0], 2 * (xz - wy) * s[0], 0,
        2 * (xy - wz) * s[1], (1 - 2 * (xx + zz)) * s[1], 2 * (yz + wx) * s[1], 0,
        2 * (xz + wy) * s[2], 2 * (yz - wx) * s[2], (1 - 2 * (xx + yy)) * s[2], 0,
        t[0], t[1], t[2], 1,
    ]

def mat_inverse_affine(m):
    a, b, c = m[0], m[4], m[8]
    d, e, f = m[1], m[5], m[9]
    g, h, i = m[2], m[6], m[10]
    det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
    if abs(det) < 1e-12:
        raise ValueError("singular matrix")
    idet = 1.0 / det
    inv3 = [
        (e * i - f * h) * idet, (c * h - b * i) * idet, (b * f - c * e) * idet,
        (f * g - d * i) * idet, (a * i - c * g) * idet, (c * d - a * f) * idet,
        (d * h - e * g) * idet, (b * g - a * h) * idet, (a * e - b * d) * idet,
    ]
    t = [m[12], m[13], m[14]]
    it = [-(inv3[0] * t[0] + inv3[1] * t[1] + inv3[2] * t[2]),
          -(inv3[3] * t[0] + inv3[4] * t[1] + inv3[5] * t[2]),
          -(inv3[6] * t[0] + inv3[7] * t[1] + inv3[8] * t[2])]
    return [inv3[0], inv3[3], inv3[6], 0, inv3[1], inv3[4], inv3[7], 0,
            inv3[2], inv3[5], inv3[8], 0, it[0], it[1], it[2], 1]

def smoothstep(a, b, x):
    t = max(0.0, min(1.0, (x - a) / (b - a)))
    return t * t * (3 - 2 * t)

def seg_point(p, a, b):
    ab = [b[k] - a[k] for k in range(3)]
    t = sum((p[k] - a[k]) * ab[k] for k in range(3)) / max(1e-12, sum(v * v for v in ab))
    t = max(0.0, min(1.0, t))
    q = tuple(a[k] + t * ab[k] for k in range(3))
    return math.dist(p, q), q

# --- load + verify ------------------------------------------------

raw = SRC.read_bytes()
sha = hashlib.sha256(raw).hexdigest()
if sha != EXPECTED_SHA:
    sys.exit(f"source rig hash mismatch: {sha} != {EXPECTED_SHA}")
assert raw[:4] == b"glTF", "not a GLB"
json_len = struct.unpack("<I", raw[12:16])[0]
gltf = json.loads(raw[20:20 + json_len])
bin_off = 20 + json_len
bin_len = struct.unpack("<I", raw[bin_off:bin_off + 4])[0]
bin_data = bytearray(raw[bin_off + 8:bin_off + 8 + bin_len])

nodes = gltf["nodes"]
by_name = {n.get("name"): i for i, n in enumerate(nodes)}
parents = {}
for i, n in enumerate(nodes):
    for child in n.get("children", []):
        parents[child] = i

def local_mat(n):
    return mat_from_trs(n.get("translation", [0.0, 0.0, 0.0]),
                        n.get("rotation", [0.0, 0.0, 0.0, 1.0]),
                        n.get("scale", [1.0, 1.0, 1.0]))

world = [None] * len(nodes)
def world_of(i):
    if world[i] is None:
        m = local_mat(nodes[i])
        if i in parents:
            m = mat_mul(world_of(parents[i]), m)
        world[i] = m
    return world[i]

for i in range(len(nodes)):
    world_of(i)

# Upper-arm chains follow the MESH: the mixamorig arm axis runs
# shoulder (0.17, 1.415) -> elbow (0.244, 1.141), so the soft
# chain's world targets sit on that line and the local
# translations are solved from the parent arms' world rotations.
def _rot_t(m, v):
    return [sum(m[r * 4 + c] * v[r] for r in range(3)) for c in range(3)]

def _arm_locals(arm_name, t1, t2):
    m = world[by_name[arm_name]]
    apos = (m[12], m[13], m[14])
    l1 = _rot_t(m, [t1[k] - apos[k] for k in range(3)])
    l2 = _rot_t(m, [t2[k] - t1[k] for k in range(3)])
    eo = _rot_t(m, [(t2[k] - t1[k]) * 0.6 for k in range(3)])
    return l1, l2, eo

UA_L = _arm_locals("mixamorig:LeftArm", (0.196, 1.344, 0.0), (0.226, 1.233, 0.0))
UA_R = _arm_locals("mixamorig:RightArm", (-0.196, 1.344, 0.0), (-0.226, 1.233, 0.0))
ARM_END = {"UpperArmSoft_L": UA_L[2], "UpperArmSoft_R": UA_R[2]}

# --- append the full SS8 template bone set -------------------------
# (name, parent_name, translation); chain joints first.
NEW_NODES = [
    ("Breast_L_1", "mixamorig:Spine2", [0.085, 0.02, 0.09]),
    ("Breast_L_2", "Breast_L_1", [0.0, -0.045, 0.02]),
    ("Breast_R_1", "mixamorig:Spine2", [-0.085, 0.02, 0.09]),
    ("Breast_R_2", "Breast_R_1", [0.0, -0.045, 0.02]),
    ("Buttock_L_1", "mixamorig:Hips", [0.085, -0.03, -0.06]),
    ("Buttock_L_2", "Buttock_L_1", [0.0, -0.05, -0.015]),
    ("Buttock_R_1", "mixamorig:Hips", [-0.085, -0.03, -0.06]),
    ("Buttock_R_2", "Buttock_R_1", [0.0, -0.05, -0.015]),
    ("ThighSoft_L_1", "mixamorig:LeftUpLeg", [0.005, -0.055, 0.01]),
    ("ThighSoft_L_2", "ThighSoft_L_1", [0.0, -0.065, 0.005]),
    ("ThighSoft_R_1", "mixamorig:RightUpLeg", [-0.005, -0.055, 0.01]),
    ("ThighSoft_R_2", "ThighSoft_R_1", [0.0, -0.065, 0.005]),
    ("Belly_1", "mixamorig:Spine1", [0.0, 0.01, 0.07]),
    ("Belly_2", "Belly_1", [0.0, -0.05, 0.012]),
    ("UpperArmSoft_L_1", "mixamorig:LeftArm", UA_L[0]),
    ("UpperArmSoft_L_2", "UpperArmSoft_L_1", UA_L[1]),
    ("UpperArmSoft_R_1", "mixamorig:RightArm", UA_R[0]),
    ("UpperArmSoft_R_2", "UpperArmSoft_R_1", UA_R[1]),
    ("Nipple_L", "Breast_L_2", [0.0, -0.045, 0.02]),
    ("Nipple_R", "Breast_R_2", [0.0, -0.045, 0.02]),
    ("SeatAnchor", "Armature", [0.0, 0.45, 0.0]),
]
END_OFF = {
    "Breast": (0.0, -0.04, 0.015), "Buttock": (0.0, -0.045, -0.01),
    "ThighSoft": (0.0, -0.055, 0.0), "Belly": (0.0, -0.04, 0.01),
    "UpperArmSoft": (0.045, -0.005, 0.0),
}
CHAIN_JOINTS = [name for name, _, _ in NEW_NODES[:18]]

for name, parent_name, translation in NEW_NODES:
    idx = len(nodes)
    parent_idx = by_name[parent_name]
    nodes.append({"name": name, "translation": translation})
    nodes[parent_idx].setdefault("children", []).append(idx)
    by_name[name] = idx
    parents[idx] = parent_idx
    world.append(mat_mul(world[parent_idx],
                         mat_from_trs(translation, [0, 0, 0, 1], [1, 1, 1])))

def node_pos(name):
    m = world[by_name[name]]
    return (m[12], m[13], m[14])

# --- skin: append chain joints with computed IBMs ------------------
skin = gltf["skins"][0]
old_joints = list(skin["joints"])
old_ibm_acc = gltf["accessors"][skin["inverseBindMatrices"]]
old_bv = gltf["bufferViews"][old_ibm_acc["bufferView"]]
old_off = old_bv.get("byteOffset", 0) + old_ibm_acc.get("byteOffset", 0)
old_ibms = bytes(bin_data[old_off:old_off + old_ibm_acc["count"] * 64])
assert len(old_ibms) == len(old_joints) * 64
new_ibm = bytearray(old_ibms)
for name in CHAIN_JOINTS:
    new_ibm += struct.pack("<16f", *mat_inverse_affine(world[by_name[name]]))
while len(bin_data) % 4:
    bin_data.append(0)
seg_off = len(bin_data)
bin_data += new_ibm
gltf["bufferViews"].append({"buffer": 0, "byteOffset": seg_off,
                            "byteLength": len(new_ibm)})
gltf["accessors"].append({
    "bufferView": len(gltf["bufferViews"]) - 1, "componentType": 5126,
    "count": len(old_joints) + len(CHAIN_JOINTS), "type": "MAT4"})
skin["inverseBindMatrices"] = len(gltf["accessors"]) - 1
skin["joints"] = old_joints + [by_name[n] for n in CHAIN_JOINTS]

# --- body mesh rest positions ---------------------------------------
prim = gltf["meshes"][0]["primitives"][0]
pos_acc = gltf["accessors"][prim["attributes"]["POSITION"]]
pbv = gltf["bufferViews"][pos_acc["bufferView"]]
poff = pbv.get("byteOffset", 0) + pos_acc.get("byteOffset", 0)
pos = [struct.unpack_from("<3f", bin_data, poff + 12 * i)
       for i in range(pos_acc["count"])]
n_verts = len(pos)
print(f"body verts: {n_verts}")

def chain_points(prefix):
    root = node_pos(f"{prefix}_1")
    tip = node_pos(f"{prefix}_2")
    fam = prefix.split("_")[0]
    eo = ARM_END[prefix] if prefix in ARM_END else END_OFF[fam]
    m = world[by_name[f"{prefix}_2"]]
    end = tuple(m[k * 4 + 3] * 0 + sum(m[r * 4 + k] * eo[r] for r in range(3)) + tip[k]
                for k in range(3))
    return root, tip, end

def morph_name(kind, region_name, family):
    side = ""
    if region_name.endswith("_l"):
        side = "_L"
    elif region_name.endswith("_r"):
        side = "_R"
    kind_tok = {"breast": "Breast", "buttock": "Buttock", "thigh": "Thigh",
                "belly": "Belly", "upper_arm": "UpperArm"}[kind]
    return f"SB_{kind_tok}{side}_{family}"

# --- author the production morphs -----------------------------------
morphs = {}   # name -> per-vert delta list
sidecar = {"press_envelope_m": PRESS_ENVELOPE, "seat_envelope_m": SEAT_ENVELOPE,
           "sphere_radius_m": SPHERE_R, "regions": {}}

for region_name, kind, prefix, radius, zfilt in REGION_DEFS:
    root, tip, end = chain_points(prefix)
    idx = []
    for i, p in enumerate(pos):
        if zfilt == "front" and p[2] < 0.01:
            continue
        if zfilt == "front_loose" and p[2] < 0.02:
            continue
        if zfilt == "back" and p[2] > -0.01:
            continue
        d = min(seg_point(p, root, tip)[0], seg_point(p, tip, end)[0])
        if d < radius:
            idx.append(i)
    centre = tuple(sum(pos[i][k] for i in idx) / len(idx) for k in range(3))
    entry = {"kind": kind, "indices": idx, "centre": list(centre),
             "root": list(root), "tip": list(tip), "end": list(end)}

    # PRESS family: sphere patch. Contact point = the selected
    # vert furthest along the outward direction; the indenter
    # sphere (r = SPHERE_R) touches it at rest.
    d_in = PRESS_DIR.get(region_name) or PRESS_DIR[kind]
    out = tuple(-v for v in d_in)
    p0 = max(idx, key=lambda i: sum(pos[i][k] * out[k] for k in range(3)))
    P0 = pos[p0]
    C0 = tuple(P0[k] + out[k] * SPHERE_R for k in range(3))
    max_d = PRESS_ENVELOPE[kind]
    Cmax = tuple(C0[k] - out[k] * max_d for k in range(3))
    press_delta = [[0.0, 0.0, 0.0] for _ in range(n_verts)]
    press_fall = [0.0] * n_verts
    for i in idx:
        p = pos[i]
        dist_c = math.dist(p, C0)
        sd = abs(dist_c - SPHERE_R)  # signed distance to patch surface
        fall = 1.0 - smoothstep(0.012, 0.045, sd)
        pen = max(0.0, SPHERE_R - math.dist(p, Cmax))
        if pen <= 0.0 and fall <= 0.0:
            continue
        press_fall[i] = fall
        axial = pen * fall
        for k in range(3):
            press_delta[i][k] += d_in[k] * axial
        # lateral bulge: perpendicular offset from the press axis
        rel = [p[k] - P0[k] for k in range(3)]
        along = sum(rel[k] * d_in[k] for k in range(3))
        perp = [rel[k] - along * d_in[k] for k in range(3)]
        plen = math.sqrt(sum(v * v for v in perp))
        if plen > 1e-6:
            for k in range(3):
                press_delta[i][k] += (perp[k] / plen) * 0.45 * axial
    pname = morph_name(kind, region_name, "Press")
    morphs[pname] = press_delta
    entry["press"] = {"morph": pname, "contact_vert": p0,
                      "contact_point": list(P0), "dir": list(d_in),
                      "centre_rest": list(C0), "falloff": press_fall}
    print(f"{region_name}: {len(idx)} verts, press {pname} "
          f"(core fall>=0.5: {sum(1 for i in idx if press_fall[i] >= 0.5)})")

    # SEAT family (buttock + thigh): plane patch.
    if kind in SEAT_PATCH:
        n_out, d_squash, disc_r = SEAT_PATCH[kind]
        # Patch point Q: on the region's outer surface along n_out.
        q_vert = max(idx, key=lambda i: sum(pos[i][k] * n_out[k] for k in range(3)))
        Q = pos[q_vert]
        seat_max = SEAT_ENVELOPE[kind]
        seat_delta = [[0.0, 0.0, 0.0] for _ in range(n_verts)]
        seat_fall = [0.0] * n_verts
        for i in idx:
            p = pos[i]
            s = sum((p[k] - Q[k]) * (-n_out[k]) for k in range(3))  # depth into body from patch surface
            radial_vec = [p[k] - Q[k] + s * n_out[k] for k in range(3)]
            radial = math.sqrt(sum(v * v for v in radial_vec))
            fall = (1.0 - smoothstep(0.016, 0.030, s)) * \
                   (1.0 - smoothstep(0.8 * disc_r, disc_r, radial))
            seat_fall[i] = fall
            comp = max(0.0, seat_max - s)
            if comp <= 0.0:
                continue
            # Contact lift: verts the plane actually reaches get
            # full compensation regardless of radial taper --
            # the plane pushes all surface it touches. Still a
            # pure function of signed distance to the patch.
            contact = 1.0 - smoothstep(seat_max - 0.002, seat_max + 0.002, s)
            lift = max(fall, contact)
            for k in range(3):
                seat_delta[i][k] += d_squash[k] * comp * lift
                seat_delta[i][k] += radial_vec[k] / max(radial, 1e-6) \
                    * 0.5 * comp * fall if radial > 1e-6 else 0.0
        sname = morph_name(kind, region_name, "Seat")
        morphs[sname] = seat_delta
        entry["seat"] = {"morph": sname, "patch_point": list(Q),
                         "normal_out": list(n_out), "dir": list(d_squash),
                         "disc_radius": disc_r, "falloff": seat_fall}
        print(f"{region_name}: seat {sname} "
              f"(core fall>=0.5: {sum(1 for i in idx if seat_fall[i] >= 0.5)})")
    sidecar["regions"][region_name] = entry

# CONTROL morph: the trial defect, deliberately -- buttock seat
# authored with distance-to-BONE falloff (trials' proof authoring).
ctrl = [[0.0, 0.0, 0.0] for _ in range(n_verts)]
ctrl_fall = [0.0] * n_verts
for region_name in ("buttock_l", "buttock_r"):
    e = sidecar["regions"][region_name]
    root, tip, end = e["root"], e["tip"], e["end"]
    ys = [pos[i][1] for i in e["indices"]]
    bot, top = min(ys), max(ys)
    for i in e["indices"]:
        p = pos[i]
        d = min(seg_point(p, root, tip)[0], seg_point(p, tip, end)[0])
        f = 1.0 - smoothstep(0.115 * 0.45, 0.115, d)
        under = 1.0 - smoothstep(bot, top, p[1])
        dy = 0.030 * f * (0.25 + 0.75 * under)
        ctrl[i][1] = dy
        ctrl[i][0] = 0.5 * dy * (1.0 if p[0] >= e["centre"][0] else -1.0)
        ctrl[i][2] = -0.3 * dy * f
        ctrl_fall[i] = f
morphs["CTRL_SeatBone"] = ctrl
sidecar["control"] = {"morph": "CTRL_SeatBone", "falloff": ctrl_fall,
                      "note": "bone-distance falloff; the seat gate must FAIL this"}

# --- append morph targets to the body primitive ---------------------

def append_vec3_target(deltas):
    while len(bin_data) % 4:
        bin_data.append(0)
    off = len(bin_data)
    flat = [v for d in deltas for v in d]
    bin_data.extend(struct.pack(f"<{len(flat)}f", *flat))
    mn = [min(d[k] for d in deltas) for k in range(3)]
    mx = [max(d[k] for d in deltas) for k in range(3)]
    gltf["bufferViews"].append({"buffer": 0, "byteOffset": off,
                                "byteLength": len(flat) * 4})
    gltf["accessors"].append({
        "bufferView": len(gltf["bufferViews"]) - 1, "componentType": 5126,
        "count": n_verts, "type": "VEC3", "min": mn, "max": mx})
    return len(gltf["accessors"]) - 1

names = gltf["meshes"][0].setdefault("extras", {}).setdefault("targetNames", [])
for mname in sorted(morphs):
    acc = append_vec3_target(morphs[mname])
    prim.setdefault("targets", []).append({"POSITION": acc})
    names.append(mname)
gltf["buffers"][0]["byteLength"] = len(bin_data)
print(f"morph targets now {len(prim['targets'])} (added {len(morphs)})")

# --- the declaration -------------------------------------------------

def region(name, kind, chain, joints, end_offset, groups, psd):
    size, firm = SIZE_FIRM[kind]
    r = {"name": name, "kind": kind, "params": {},
         "chains": [{"name": chain, "joints": joints, "end_offset": end_offset}],
         "collider_groups": groups, "size_norm": size, "firmness": firm}
    if psd:
        r["psd"] = psd
    return r

def psd(kind, region_name, with_seat):
    link = {"press_morph": morph_name(kind, region_name, "Press"),
            "press_max_depth_m": PRESS_ENVELOPE[kind]}
    if with_seat:
        link["seat_morph"] = morph_name(kind, region_name, "Seat")
        link["seat_max_depth_m"] = SEAT_ENVELOPE[kind]
    return link

declaration = {
    "version": 1,
    "collider_groups": [
        {"name": "body_guard", "colliders": [
            {"kind": "sphere", "node": "mixamorig:Spine2",
             "offset": [0, 0, 0], "radius": 0.10},
            # F1 cure (2026-11-30): the capsule as first authored
            # (r 0.11, reach 0.14 with hit radius) swallowed the
            # thigh and belly chains' REST geometry -- their
            # points sit 82-92 mm from the spine axis, inside the
            # reach, so both regions rested at press weight
            # 1.000 with 7.51 / 10.33 mm envelope excess. The
            # guard must sit INSIDE the body volume it guards
            # (the tranche-1 lesson): mesh cross-sections at
            # capsule heights measure z half-depth <= 0.045, so
            # r 0.04 centred on the axis is inside the torso
            # core, and the segment is lifted (+0.02..+0.13)
            # clear of the hip-level chain roots. Verified by
            # the --rest-census authoring gate: zero excess,
            # zero rest press/seat weight, all nine regions.
            {"kind": "capsule", "node": "mixamorig:Spine",
             "offset": [0, 0.02, 0], "tail": [0, 0.13, 0], "radius": 0.04}]},
        {"name": "seat", "colliders": [
            {"kind": "plane", "node": "SeatAnchor",
             "offset": [0, 0, 0], "normal": [0, 1, 0]}]},
    ],
    "regions": [
        region("breast_l", "breast", "breast_l_chain",
               ["Breast_L_1", "Breast_L_2"], [0, -0.04, 0.015],
               ["body_guard"], psd("breast", "breast_l", False)),
        region("breast_r", "breast", "breast_r_chain",
               ["Breast_R_1", "Breast_R_2"], [0, -0.04, 0.015],
               ["body_guard"], psd("breast", "breast_r", False)),
        region("buttock_l", "buttock", "buttock_l_chain",
               ["Buttock_L_1", "Buttock_L_2"], [0, -0.045, -0.01],
               ["body_guard", "seat"], psd("buttock", "buttock_l", True)),
        region("buttock_r", "buttock", "buttock_r_chain",
               ["Buttock_R_1", "Buttock_R_2"], [0, -0.045, -0.01],
               ["body_guard", "seat"], psd("buttock", "buttock_r", True)),
        region("thigh_l", "thigh", "thigh_l_chain",
               ["ThighSoft_L_1", "ThighSoft_L_2"], [0, -0.055, 0.0],
               ["body_guard", "seat"], psd("thigh", "thigh_l", True)),
        region("thigh_r", "thigh", "thigh_r_chain",
               ["ThighSoft_R_1", "ThighSoft_R_2"], [0, -0.055, 0.0],
               ["body_guard", "seat"], psd("thigh", "thigh_r", True)),
        region("belly", "belly", "belly_chain",
               ["Belly_1", "Belly_2"], [0, -0.04, 0.01],
               ["body_guard"], psd("belly", "belly", False)),
        region("upper_arm_l", "upper_arm", "upper_arm_l_chain",
               ["UpperArmSoft_L_1", "UpperArmSoft_L_2"], UA_L[2],
               ["body_guard"], psd("upper_arm", "upper_arm_l", False)),
        region("upper_arm_r", "upper_arm", "upper_arm_r_chain",
               ["UpperArmSoft_R_1", "UpperArmSoft_R_2"], UA_R[2],
               ["body_guard"], psd("upper_arm", "upper_arm_r", False)),
    ],
    "garments": [
        {"name": "nude", "default": True, "envelopes": []},
        {"name": "skirt_loose", "envelopes": [
            {"region_kind": "buttock", "amplitude": 1.0,
             "stiffness": 1.0, "damping": 1.0},
            {"region_kind": "thigh", "amplitude": 1.0,
             "stiffness": 1.0, "damping": 1.0}]},
        {"name": "leather_pants", "envelopes": [
            {"region_kind": "buttock", "amplitude": 0.35,
             "stiffness": 1.7, "damping": 1.35},
            {"region_kind": "thigh", "amplitude": 0.5,
             "stiffness": 1.5, "damping": 1.3}]},
    ],
    "impulse_profiles": [
        {"name": "spank",
         "targets": [{"region_kind": "buttock", "scale": 1.0},
                     {"region_kind": "thigh", "scale": 0.35},
                     {"region_kind": "belly", "scale": 0.15}],
         "dent": [{"region_kind": "buttock", "scale": 1.0, "decay_s": 0.28}]},
    ],
    "lactation": {
        "anchors": {"left": "Nipple_L", "right": "Nipple_R"},
        "morphs": {"fullness": "Bust_Fullness", "letdown": "Bust_Letdown",
                   "droplet": "Nipple_Droplet"},
        "wetness_channel": "lact_wetness",
    },
    "reaction": {
        "state_param": "arousal", "tiers": [0.25, 0.55, 0.8],
        "tremor": {"channel": "tremor", "max_amplitude": 0.012,
                   "frequency_hz": 9.0},
        "arch": {"channel": "arch", "gain": 1.0},
        "recoil": {"profile": "spank", "gain": 0.6},
    },
}
gltf.setdefault("extensions", {})["ai.qompass.torogao.softbody"] = declaration
used = gltf.setdefault("extensionsUsed", [])
if "ai.qompass.torogao.softbody" not in used:
    used.append("ai.qompass.torogao.softbody")

# --- serialize --------------------------------------------------------

json_bytes = json.dumps(gltf, separators=(",", ":")).encode()
json_bytes += b" " * ((4 - len(json_bytes) % 4) % 4)
total = 12 + 8 + len(json_bytes) + 8 + len(bin_data)
out = bytearray()
out += b"glTF" + struct.pack("<II", 2, total)
out += struct.pack("<I", len(json_bytes)) + b"JSON" + json_bytes
out += struct.pack("<I", len(bin_data)) + b"BIN\x00" + bin_data
DST.write_bytes(bytes(out))
sidecar["carrier_sha256"] = hashlib.sha256(bytes(out)).hexdigest()
sidecar["source_sha256"] = EXPECTED_SHA
REGIONS_OUT.write_text(json.dumps(sidecar))
print(f"wrote {DST} ({len(out)} bytes)")
print(f"carrier sha256 {sidecar['carrier_sha256']}")
print(f"wrote {REGIONS_OUT}")
