#!/usr/bin/env python3
"""Generate show JSONs (neutral proof + solo arc) for the Torogao cast rigs.
A show is a dense key table (every 6 frames) consumed by anim.py (Blender)
and gen_clip.py (torogao-motion-clip export). Poses are complete dicts of
bone -> [rx, ry, rz] degrees in pose-bone local space; morphs are complete
Fac_ weight dicts. Stage poses lerp with smoothstep transitions."""
import json
import math
import os
import sys

M = "mixamorig:"


def B(name):
    return M + name


# ---------------------------------------------------------------- poses
STAND = {
    B("LeftArm"): [0, 0, 6], B("RightArm"): [0, 0, -6],
    B("LeftForeArm"): [-4, 0, 0], B("RightForeArm"): [-4, 0, 0],
}
SEAT = {
    B("Hips"): [0, 0, 0],
    B("LeftUpLeg"): [-78, 0, -4], B("RightUpLeg"): [-78, 0, 4],
    B("LeftLeg"): [-2, 0, 0], B("RightLeg"): [-2, 0, 0],
    B("LeftFoot"): [-55, 0, 0], B("RightFoot"): [-55, 0, 0],
    B("Spine"): [5, 0, 0], B("Spine1"): [3, 0, 0], B("Neck"): [2, 0, 0],
    B("Head"): [6, 0, 0],
    B("LeftArm"): [-38, 0, 10], B("LeftForeArm"): [-18, 0, 0],
    B("RightArm"): [-38, 0, -10], B("RightForeArm"): [-18, 0, 0],
}
RECLINE = {
    B("Hips"): [-14, 0, 0],
    B("LeftUpLeg"): [-38, 0, -6], B("RightUpLeg"): [-38, 0, 6],
    B("LeftLeg"): [-26, 0, 0], B("RightLeg"): [-26, 0, 0],
    B("LeftFoot"): [-20, 0, 0], B("RightFoot"): [-20, 0, 0],
    B("Spine"): [-13, 0, 0], B("Spine1"): [-8, 0, 0], B("Neck"): [-6, 0, 0],
    B("Head"): [-8, 0, 0],
    B("LeftArm"): [-30, 0, 12], B("LeftForeArm"): [-24, 0, 0],
    B("RightArm"): [-46, 0, -14], B("RightForeArm"): [-34, 0, 0],
}
SPRAWL = {
    B("Hips"): [-78, 0, 0],
    B("LeftUpLeg"): [-16, 0, -16], B("RightUpLeg"): [-16, 0, 16],
    B("LeftLeg"): [-6, 0, 0], B("RightLeg"): [-6, 0, 0],
    B("LeftFoot"): [10, 0, 0], B("RightFoot"): [10, 0, 0],
    B("LeftToeBase"): [18, 0, 0], B("RightToeBase"): [18, 0, 0],
    B("Spine"): [-6, 0, 0], B("Spine1"): [-4, 0, 0], B("Neck"): [-4, 0, 0],
    B("Head"): [-6, 0, 0],
    B("LeftArm"): [-8, 0, 58], B("LeftForeArm"): [-6, 0, 10],
    B("RightArm"): [-8, 0, -58], B("RightForeArm"): [-6, 0, -10],
}
ARCH = {  # peak overlay, blended over SPRAWL
    B("Hips"): [-70, 0, 0],
    B("LeftUpLeg"): [-14, 0, -22], B("RightUpLeg"): [-14, 0, 22],
    B("LeftLeg"): [-6, 0, 0], B("RightLeg"): [-6, 0, 0],
    B("LeftToeBase"): [30, 0, 0], B("RightToeBase"): [30, 0, 0],
    B("Spine"): [-15, 0, 0], B("Spine1"): [-11, 0, 0], B("Neck"): [-9, 0, 0],
    B("Head"): [-17, 0, 0],
    B("LeftArm"): [-14, 0, 52], B("LeftForeArm"): [-16, 0, 6],
    B("RightArm"): [-14, 0, -52], B("RightForeArm"): [-16, 0, -6],
}
LOTUS = {  # Sloane BUILD
    B("Hips"): [0, 0, 0],
    B("LeftUpLeg"): [-68, 0, -38], B("RightUpLeg"): [-68, 0, 38],
    B("LeftLeg"): [-100, 0, -10], B("RightLeg"): [-100, 0, 10],
    B("LeftFoot"): [-30, 0, 0], B("RightFoot"): [-30, 0, 0],
    B("Spine"): [3, 0, 0], B("Spine1"): [2, 0, 0], B("Head"): [8, 0, 0],
    B("LeftArm"): [-30, 0, 20], B("LeftForeArm"): [-40, 0, 0],
    B("RightArm"): [-30, 0, -20], B("RightForeArm"): [-40, 0, 0],
}
KNEEL = {  # Piper BUILD / BUILD II
    B("Hips"): [0, 0, 0],
    B("LeftUpLeg"): [-10, 0, -5], B("RightUpLeg"): [-10, 0, 5],
    B("LeftLeg"): [-108, 0, 0], B("RightLeg"): [-108, 0, 0],
    B("LeftFoot"): [-20, 0, 0], B("RightFoot"): [-20, 0, 0],
    B("Spine"): [2, 0, 0], B("Spine1"): [1, 0, 0], B("Neck"): [4, 0, 0],
    B("Head"): [10, 0, 0],
    B("LeftArm"): [-24, 0, 8], B("LeftForeArm"): [-52, 0, 0],
    B("RightArm"): [-24, 0, -8], B("RightForeArm"): [-52, 0, 0],
}
HIPS_LOC = {  # stage -> hips pose-bone location offset
    "stand": [0, 0, 0], "seat": [0, -0.40, 0.03], "recline": [0, -0.30, 0.16],
    "sprawl": [0, -0.64, 0.10], "lotus": [0, -0.44, 0.02], "kneel": [0, -0.50, 0.03],
}
FINGERS = []
for side in ("Left", "Right"):
    for fing in ("Thumb", "Index", "Middle", "Ring", "Pinky"):
        for j in (1, 2, 3):
            FINGERS.append(B("%sHand%s%d" % (side, fing, j)))


def lerp(a, b, t):
    return a + (b - a) * t


def sstep(t):
    t = max(0.0, min(1.0, t))
    return t * t * (3.0 - 2.0 * t)


def blend_pose(pa, pb, t):
    out = {}
    for k in set(pa) | set(pb):
        va = pa.get(k, [0, 0, 0])
        vb = pb.get(k, [0, 0, 0])
        out[k] = [lerp(va[i], vb[i], t) for i in range(3)]
    return out


def stage_pose(stages, f):
    """stages: list of (start, end, pose, loc_key). Returns (pose, loc)."""
    for (s, e, pose, loc) in stages:
        if s <= f < e:
            return pose, HIPS_LOC[loc]
    s, e, pose, loc = stages[-1]
    return pose, HIPS_LOC[loc]


def trans_pose(stages, f, width=14):
    """Pose at frame f with smoothstep transitions at stage boundaries."""
    cur = stage_pose(stages, f)
    for i in range(1, len(stages)):
        b = stages[i][0]
        if b - width // 2 <= f < b + width // 2:
            prev = stage_pose(stages, b - 1)
            t = sstep((f - (b - width // 2)) / width)
            pose = blend_pose(prev[0], cur[0], t)
            loc = [lerp(prev[1][j], cur[1][j], t) for j in range(3)]
            return pose, loc
    return cur


# ---------------------------------------------------------------- morphs
def morph_track(table, f):
    """table: sorted [(frame, {name: value})]; lerp between, hold ends."""
    names = set()
    for _, d in table:
        names |= set(d)
    out = {n: 0.0 for n in names}
    if f <= table[0][0]:
        out.update(table[0][1])
        return out
    if f >= table[-1][0]:
        out.update(table[-1][1])
        return out
    for i in range(len(table) - 1):
        f0, d0 = table[i]
        f1, d1 = table[i + 1]
        if f0 <= f <= f1:
            t = (f - f0) / max(1, f1 - f0)
            for n in names:
                out[n] = lerp(d0.get(n, 0.0), d1.get(n, 0.0), t)
            return out
    return out


def blink(f, spikes):
    v = 0.0
    for s in spikes:
        d = abs(f - s)
        if d <= 3:
            v = max(v, 1.0 - d / 3.0)
    return v


# ---------------------------------------------------------------- girls
GIRLS = {
    "prima": dict(heart=True, outfit_plan=[[0, 1], [90, 2]],
                  build_pose="seat", apart=True,
                  props=["couch", "screen", "bar", "toy"],
                  build_morph={"Fac_Mth_Smile": 0.35}),
    "yui": dict(heart=True, outfit_plan=[[0, 2]],
                build_pose="seat", knees_in=True,
                props=["bed", "toy"],
                build_morph={"Fac_Mth_L_Down": 0.2, "Fac_Mth_R_Down": 0.2}),
    "alma": dict(heart=True, outfit_plan=[[0, 1]],
                 build_pose="seat",
                 props=["bed", "pumps", "toy"],
                 build_morph={"Fac_Mth_Smile": 0.4, "Fac_Ebr_Relax": 0.3}),
    "sloane": dict(heart=False, outfit_plan=[[0, 2]],
                   build_pose="lotus",
                   props=["bed", "candles", "machine", "toy"],
                   build_morph={"Fac_Eye_HalfClose": 0.2, "Fac_Mth_Smile": 0.2}),
    "lux": dict(heart=False, outfit_plan=[[0, 1], [90, 2]],
                build_pose="seat",
                props=["bed", "camera", "toy"],
                build_morph={"Fac_Mth_Smile": 0.45, "Fac_Ebr_Up": 0.2}),
    "piper": dict(heart=False, outfit_plan=[[0, 2]],
                  build_pose="kneel",
                  props=["bed", "cushion", "ledger", "toy"],
                  build_morph={"Fac_Mth_Smile": 0.15}),
}


def arc_show(slug):
    g = GIRLS[slug]
    heart = {"Fac_Pupil_Heart": 1.0} if g["heart"] else {}
    build_pose = {"seat": SEAT, "lotus": LOTUS, "kneel": KNEEL}[g["build_pose"]]
    build_loc = g["build_pose"]
    stages = [(0, 90, build_pose, build_loc),
              (90, 180, RECLINE, "recline"),
              (180, 270, SPRAWL, "sprawl"),
              (270, 360, SPRAWL, "sprawl")]
    mtable = [
        (0, dict(g["build_morph"])),
        (45, {**g["build_morph"], "Fac_Eye_HalfClose": 0.35, "Fac_Mth_Aa": 0.12}),
        (90, {"Fac_Eye_HalfClose": 0.48, "Fac_Mth_Aa": 0.18, "Fac_Ebr_Sad": 0.22,
              **({"Fac_Pupil_Heart": 0.35} if g["heart"] else {})}),
        (135, {"Fac_Eye_HalfClose": 0.62, "Fac_Mth_Aa": 0.32, "Fac_Mth_Oo": 0.18,
               "Fac_Ebr_Sad": 0.35, "Fac_Mth_L_Down": 0.2, "Fac_Mth_R_Down": 0.2,
               **({"Fac_Pupil_Heart": 0.6} if g["heart"] else {})}),
        (180, {"Fac_Eye_HalfClose": 0.7, "Fac_Mth_Aa": 0.45,
               **({"Fac_Pupil_Heart": 0.85} if g["heart"] else {})}),
        (225, {"Fac_Eye_Close": 0.30, "Fac_Mth_Aa": 0.65, "Fac_Mth_Shout": 0.35,
               "Fac_Ebr_Up": 0.55, "Fac_Mth_Triangle": 0.2, **heart}),
        (258, {"Fac_Eye_Close": 0.22, "Fac_Mth_Aa": 0.55, "Fac_Mth_Shout": 0.25,
               "Fac_Ebr_Up": 0.45, **heart}),
        (270, {"Fac_Eye_HalfClose": 0.55, "Fac_Mth_Aa": 0.3, **heart}),
        (300, {"Fac_Eye_HalfClose": 0.8, "Fac_Mth_Open": 0.45,
               "Fac_Mth_Triangle": 0.5, "Fac_Mth_Smile": 0.35,
               "Fac_Ebr_Relax": 0.5, **heart}),
        (359, {"Fac_Eye_HalfClose": 0.78, "Fac_Mth_Open": 0.4,
               "Fac_Mth_Triangle": 0.45, "Fac_Mth_Smile": 0.4,
               "Fac_Ebr_Relax": 0.55, **heart}),
    ]
    keys = []
    for f in range(0, 360, 6):
        pose, loc = trans_pose(stages, f)
        pose = {k: list(v) for k, v in pose.items()}
        loc = list(loc)
        # peak arch overlay 186..264
        if 180 <= f < 270:
            t = math.sin(math.pi * (f - 180) / 90.0) ** 1.5
            arch = blend_pose(SPRAWL, ARCH, 1.0)
            base = blend_pose(SPRAWL, ARCH, t)
            for k, v in base.items():
                pose[k] = v
        # breathing (Spine1 x) + stage amplitude
        if f < 90:
            amp, per = 1.2, 96.0
        elif f < 180:
            amp, per = 2.2, 72.0
        elif f < 270:
            amp, per = 3.2, 30.0
        else:
            amp, per = 1.8, 120.0
        br = amp * math.sin(2 * math.pi * f / per)
        pose[B("Spine1")] = [pose.get(B("Spine1"), [0, 0, 0])[0] + br, 0, 0]
        if 180 <= f < 270:  # tremor
            pose[B("Spine")] = [pose.get(B("Spine"), [0, 0, 0])[0]
                                + 0.8 * math.sin(2 * math.pi * f / 7.0)
                                + 0.5 * math.sin(2 * math.pi * f / 5.0), 0, 0]
        # self-touch rhythm: right forearm pump in BUILD II / PEAK
        if 90 <= f < 180:
            pose[B("RightForeArm")][0] += -6 * math.sin(2 * math.pi * f / 18.0)
            pose[B("RightArm")][0] += 3 * math.sin(2 * math.pi * f / 18.0)
        elif 180 <= f < 270:
            pose[B("RightForeArm")][0] += -8 * math.sin(2 * math.pi * f / 11.0)
        # Prima: legs held apart by the bar from BUILD II
        if g.get("apart") and f >= 90:
            pose[B("LeftUpLeg")][2] = -16.0
            pose[B("RightUpLeg")][2] = 16.0
        # Yui: knees clamped in BUILD II (edging)
        if g.get("knees_in") and 90 <= f < 180:
            pose[B("LeftUpLeg")][2] = 7.0
            pose[B("RightUpLeg")][2] = -7.0
        # finger curl builds to PEAK, releases in AFTERGLOW
        curl = 6.0
        if 90 <= f < 180:
            curl = 14.0
        elif 180 <= f < 270:
            curl = 28.0
        elif f >= 270:
            curl = 8.0
        for fb in FINGERS:
            pose[fb] = [curl, 0, 0]
        # eyes: downcast build, rolled peak, crossed afterglow
        if f < 180:
            ex = 0.14 + 0.10 * (f / 180.0)
            pose[B("LeftEye")] = [math.degrees(ex), 0, 0]
            pose[B("RightEye")] = [math.degrees(ex), 0, 0]
        elif f < 270:
            t = sstep((f - 180) / 24.0)
            pose[B("LeftEye")] = [lerp(8, -32, t), 0, 0]
            pose[B("RightEye")] = [lerp(8, -32, t), 0, 0]
        else:
            pose[B("LeftEye")] = [-10, 0, 14]
            pose[B("RightEye")] = [-10, 0, -14]
        morphs = morph_track(mtable, f)
        bk = blink(f, (42, 132, 318))
        if bk > 0:
            morphs["Fac_Eye_Close"] = max(morphs.get("Fac_Eye_Close", 0.0), bk)
        keys.append({"f": f, "pose": pose, "hips_loc": loc, "morphs":
                     {k: round(v, 4) for k, v in morphs.items() if v > 0.001}})
    return {"kind": "arc", "girl": slug, "fps": 24, "frames": 360,
            "stages": {"BUILD": [0, 89], "BUILD II": [90, 179],
                       "PEAK": [180, 269], "AFTERGLOW": [270, 359]},
            "outfit_plan": g["outfit_plan"], "props": g["props"], "keys": keys}


def neutral_show(slug):
    g = GIRLS[slug]
    stages = [(0, 24, STAND, "stand"), (24, 48, SEAT, "seat"),
              (48, 72, RECLINE, "recline"), (72, 96, SPRAWL, "sprawl")]
    mtable = [
        (0, {}),
        (30, {"Fac_Eye_HalfClose": 0.55, "Fac_Ebr_Sad": 0.45, "Fac_Mth_Aa": 0.25}),
        (48, {"Fac_Eye_HalfClose": 0.75, "Fac_Mth_Oo": 0.35,
              **({"Fac_Pupil_Heart": 0.5} if g["heart"] else {})}),
        (66, {"Fac_Eye_HalfClose": 0.9, "Fac_Mth_Aa": 0.35,
              **({"Fac_Pupil_Heart": 1.0} if g["heart"] else {})}),
        (84, {"Fac_Eye_Close": 0.9, "Fac_Mth_Smile": 0.45,
              **({"Fac_Pupil_Heart": 1.0} if g["heart"] else {})}),
        (95, {"Fac_Eye_Close": 0.9, "Fac_Mth_Smile": 0.45,
              **({"Fac_Pupil_Heart": 1.0} if g["heart"] else {})}),
    ]
    keys = []
    for f in range(0, 96, 4):
        pose, loc = trans_pose(stages, f, width=10)
        pose = {k: list(v) for k, v in pose.items()}
        pose[B("Spine1")] = [pose.get(B("Spine1"), [0, 0, 0])[0]
                             + 1.5 * math.sin(2 * math.pi * f / 48.0), 0, 0]
        if f >= 72:  # gaze alive in the last pose: eyes yaw right
            pose[B("LeftEye")] = [0, 0, 17]
            pose[B("RightEye")] = [0, 0, 17]
        morphs = morph_track(mtable, f)
        bk = blink(f, (14, 58))
        if bk > 0:
            morphs["Fac_Eye_Close"] = max(morphs.get("Fac_Eye_Close", 0.0), bk)
        keys.append({"f": f, "pose": pose, "hips_loc": loc, "morphs":
                     {k: round(v, 4) for k, v in morphs.items() if v > 0.001}})
    return {"kind": "neutral", "girl": slug, "fps": 24, "frames": 96,
            "stages": {"stand": [0, 23], "seated": [24, 47],
                       "reclined": [48, 71], "sprawled": [72, 95]},
            "outfit_plan": [[0, 1]], "props": ["bed"], "keys": keys}


if __name__ == "__main__":
    outdir = sys.argv[1]
    os.makedirs(outdir, exist_ok=True)
    for slug in GIRLS:
        for fn, show in (("arc", arc_show(slug)), ("neutral", neutral_show(slug))):
            with open(os.path.join(outdir, "%s-%s.json" % (slug, fn)), "w") as fh:
                json.dump(show, fh)
            print(slug, fn, "keys", len(show["keys"]))
