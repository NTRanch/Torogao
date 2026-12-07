#!/usr/bin/env python3
"""T13: author Solenne motion-clip/2 source documents (code-authored, D-1397).

Rotation values are pose-delta quaternions composing onto the node rest
rotation (rest * delta), per the binder of record (torogao-trial-ui rig.rs,
bind_idle.py). Hips translation is absolute glTF-local. Euler convention:
XYZ intrinsic, q = qx * qy * qz (the lbs_pose.py precedent convention).
No events: on landed main the event vocabulary is the closed 8-name combat
fixture set; idle/wave carry no genuine sync point in that vocabulary and
events are not invented to decorate. No morph channels: expression content
is out of this tranche (rule 10 gate not claimed).
"""
import json, math, os, sys

OUT = sys.argv[1]
RIG_SHA = "e4f2b4c5873de957a9fdb74ed272825761ff91a4e924664dd1a87a0323d0df60"
HIPS_Y = 0.9410714507102966

def qmul(a, b):
    ax, ay, az, aw = a; bx, by, bz, bw = b
    return [aw*bx + ax*bw + ay*bz - az*by,
            aw*by - ax*bz + ay*bw + az*bx,
            aw*bz + ax*by - ay*bx + az*bw,
            aw*bw - ax*bx - ay*by - az*bz]

def euler_quat(xd, yd, zd):
    x, y, z = (math.radians(v) for v in (xd, yd, zd))
    qx = [math.sin(x/2), 0, 0, math.cos(x/2)]
    qy = [0, math.sin(y/2), 0, math.cos(y/2)]
    qz = [0, 0, math.sin(z/2), math.cos(z/2)]
    return qmul(qmul(qx, qy), qz)

def rot_channel(name, keys):
    ks = []
    for i, (f, e) in enumerate(keys):
        ks.append({"frame": f, "value": euler_quat(*e),
                   "interp": "step" if i == len(keys) - 1 else "linear"})
    return {"target": {"kind": "joint", "name": name, "property": "rotation"}, "keys": ks}

def trans_channel(name, keys):
    ks = []
    for i, (f, v) in enumerate(keys):
        ks.append({"frame": f, "value": v,
                   "interp": "step" if i == len(keys) - 1 else "linear"})
    return {"target": {"kind": "joint", "name": name, "property": "translation"}, "keys": ks}

def clip(name, end, loop, channels):
    return {"format": "torogao-motion-clip/2", "name": name, "rig": RIG_SHA,
            "rate": {"num": 60, "den": 1}, "range": {"start": 0, "end": end},
            "loop": loop, "channels": channels,
            "op_log": [{"seq": 0, "actor": "agent", "session": "t13-cliplib-20261207", "op": "author"}]}

idle = clip("solenne_idle", 120, {"start": 0, "end": 120}, [
    trans_channel("mixamorig:Hips", [(0, [0, HIPS_Y, 0]), (30, [0, HIPS_Y + 0.004, 0]),
                                     (60, [0, HIPS_Y, 0]), (90, [0, HIPS_Y + 0.004, 0]),
                                     (120, [0, HIPS_Y, 0])]),
    rot_channel("mixamorig:Spine", [(0, (0, 0, 0)), (30, (1.5, 0, 0)), (60, (0, 0, 0)),
                                    (90, (1.5, 0, 0)), (120, (0, 0, 0))]),
    rot_channel("mixamorig:Head", [(0, (2, 0, 4)), (30, (2.5, 0, 5)), (60, (2, 0, 4)),
                                   (90, (1.5, 0, 3)), (120, (2, 0, 4))]),
    rot_channel("mixamorig:LeftArm", [(0, (0, 0, 4)), (30, (0, 0, 5)), (60, (0, 0, 4)),
                                      (90, (0, 0, 3)), (120, (0, 0, 4))]),
    rot_channel("mixamorig:RightArm", [(0, (0, 0, -4)), (30, (0, 0, -5)), (60, (0, 0, -4)),
                                       (90, (0, 0, -3)), (120, (0, 0, -4))]),
    rot_channel("mixamorig:LeftForeArm", [(0, (0, 0, 0)), (30, (2, 0, 0)), (60, (0, 0, 0)),
                                          (90, (2, 0, 0)), (120, (0, 0, 0))]),
    rot_channel("mixamorig:RightForeArm", [(0, (0, 0, 0)), (30, (2, 0, 0)), (60, (0, 0, 0)),
                                           (90, (2, 0, 0)), (120, (0, 0, 0))]),
])

wave = clip("solenne_wave", 90, None, [
    rot_channel("mixamorig:RightArm", [(0, (0, 0, 0)), (15, (0, 0, -120)), (25, (0, 0, -155)),
                                       (65, (0, 0, -155)), (80, (0, 0, -60)), (90, (0, 0, 0))]),
    rot_channel("mixamorig:RightForeArm", [(0, (0, 0, 0)), (15, (0, 0, -15)), (25, (0, 0, -25)),
                                           (65, (0, 0, -25)), (90, (0, 0, 0))]),
    rot_channel("mixamorig:RightHand", [(0, (0, 0, 0)), (25, (0, 0, -15)), (35, (0, 0, -35)),
                                        (45, (0, 0, 5)), (55, (0, 0, -35)), (65, (0, 0, -15)),
                                        (90, (0, 0, 0))]),
    rot_channel("mixamorig:Head", [(0, (0, 0, 0)), (25, (-3, 0, -3)), (65, (-3, 0, -3)), (90, (0, 0, 0))]),
    rot_channel("mixamorig:Spine1", [(0, (0, 0, 0)), (25, (0, 0, -2)), (65, (0, 0, -2)), (90, (0, 0, 0))]),
    rot_channel("mixamorig:LeftArm", [(0, (0, 0, 0)), (25, (0, 0, 10)), (65, (0, 0, 10)), (90, (0, 0, 0))]),
])

manifest = {"format": "torogao-segment-manifest/1", "name": "solenne-library-chain",
            "clip": "solenne_idle", "entry": "Idle",
            "segments": [
                {"name": "Idle", "clip": "solenne_idle", "loop_mode": "loop"},
                {"name": "Wave", "clip": "solenne_wave", "loop_mode": "once", "jump_to": "Idle"},
            ]}

os.makedirs(OUT, exist_ok=True)
for doc, fn in ((idle, "solenne_idle.clip.json"), (wave, "solenne_wave.clip.json"),
                (manifest, "solenne_library.manifest.json")):
    with open(os.path.join(OUT, fn), "w") as fh:
        json.dump(doc, fh, indent=2)
        fh.write("\n")
    print("authored", fn)
