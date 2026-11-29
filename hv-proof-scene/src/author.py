#!/usr/bin/env python3
"""HV proof scene author — animation as data (D-1397).

Emits, deterministically, into the scene dir:
  facecurves/prima.facecurves.json, facecurves/lux.facecurves.json
      (torogao-facecurves/1: per-frame Fac_ blendshape scalars, 24 fps)
  clips/prima-body.clip.json, clips/lux-body.clip.json
      (torogao-motion-clip/2 channel shape: joint rotation keys,
       quaternion values, linear interp, integer frames)
  scene.json  (shots, dialogue performance schedule, flash, fade)
  audio/envelope-prima.json (per-frame voice RMS for mouth flap)

Face targets are composed from local-nsfw-face-states bands:
F-16 defiance, F-14 trance vacant, and the governed expression-map
"trance" state for Prima/Lux. Dialogue performance follows
local-kinetic-ui: comma +4f, period +7f, ellipsis +12f pauses;
blip every 2 chars while typing; mouth flap only while speaking.
"""
import json, math, wave
import numpy as np
from pathlib import Path

W = Path("/home/phaedrus/.local/share/pax/hv-proof-scene-20261129/wt/hv-proof-scene")
FPS = 24
FRAMES = 1800  # 75.0 s

def smoothstep(a, b, x):
    if x <= a: return 0.0
    if x >= b: return 1.0
    t = (x - a) / (b - a)
    return t * t * (3 - 2 * t)

def lerp(a, b, t): return a + (b - a) * t

# ---------------------------------------------------------------- voice env
def voice_envelope(path):
    with wave.open(str(path), "rb") as wf:
        sr, n, ch = wf.getframerate(), wf.getnframes(), wf.getnchannels()
        raw = np.frombuffer(wf.readframes(n), dtype=np.int16).astype(np.float64)
    if ch > 1: raw = raw.reshape(-1, ch).mean(axis=1)
    spf = sr / FPS
    out = []
    for f in range(int(n / spf) + 1):
        seg = raw[int(f * spf): int((f + 1) * spf)]
        out.append(float(np.sqrt(np.mean(seg ** 2))) if len(seg) else 0.0)
    out = np.array(out)
    ref = np.percentile(out, 95) or 1.0
    out = np.clip(out / ref, 0, 1)
    out = np.convolve(out, np.ones(3) / 3, mode="same")
    return out

ENVS = {}
for i in (1, 2, 3, 4):
    ENVS[i] = voice_envelope(W / f"audio/prima-line-{i}.wav")
json.dump({str(k): [round(float(x), 4) for x in v] for k, v in ENVS.items()},
          open(W / "audio/envelopes.json", "w"), indent=1)

# ---------------------------------------------------------------- dialogue
# (speaker, kind, start_frame, text, voice_line_index|None)
DIALOGUE = [
    ("lux",   "text",    24, "You said you wanted to see how it works. Sit down, Prima.", None),
    ("prima", "voice",  144, "I know exactly how this works, Lux. It does not work on me.", 1),
    ("prima", "voice",  305, "I read the whole syllabus. Twice. I am completely immune.", 2),
    ("lux",   "text",   473, "Then watch the pendant. Reading is not the same as watching.", None),
    ("lux",   "text",   648, "Five... four... three... two...", None),
    ("prima", "voice",  816, "Still... not... working...", 3),
    ("lux",   "text",  1164, "Sleep.", None),
    ("lux",   "text",  1236, "Good. Now just breathe, and stay right there.", None),
    ("prima", "voice", 1368, "Yes. I am listening now.", 4),
]

def typing_schedule(text, start):
    """Per kinetic-ui: 1 char/frame; comma +4f, period +7f, ellipsis +12f.
    Returns (reveal_frame_per_char, typing_active_frames set, end_frame)."""
    reveal, t, i = [], start, 0
    active = set()
    while i < len(text):
        reveal.append(t); active.add(t)
        if text[i] == ",":
            t += 4
        elif text[i] == ".":
            if text[i:i + 3] == "...":
                # consume the whole ellipsis at the first dot
                for _ in range(2):
                    i += 1; reveal.append(t); active.add(t)
                t += 12
            else:
                t += 7
        t += 1; i += 1
    return reveal, active, t

lines_out = []
typing_active = {"lux": set(), "prima": set()}
blip_events = []          # (frame, speaker)
flap_gate = {"lux": np.zeros(FRAMES), "prima": np.zeros(FRAMES)}
for spk, kind, start, text, vi in DIALOGUE:
    if kind == "text":
        reveal, active, end = typing_schedule(text, start)
        typing_active[spk] |= active
        for ci, fr in enumerate(reveal):
            if ci % 2 == 0: blip_events.append((fr, spk))
        lines_out.append(dict(speaker=spk, kind=kind, start=start, end=end + 48,
                              text=text, reveal=reveal))
    else:
        dur = int(round(len(ENVS[vi]) ))
        end = start + dur
        # reveal text proportionally to voice progress
        reveal = [start + int(dur * (i + 1) / len(text)) for i in range(len(text))]
        env = ENVS[vi]
        for k in range(dur):
            fr = start + k
            if fr < FRAMES:
                flap_gate["prima"][fr] = float(env[k]) if k < len(env) else 0.0
        lines_out.append(dict(speaker=spk, kind=kind, start=start, end=end + 36,
                              text=text, reveal=reveal, voice=vi))

# Lux mouth flap: gated oscillation while her text types
for f in range(FRAMES):
    if f in typing_active["lux"]:
        flap_gate["lux"][f] = 0.55 + 0.45 * math.sin(2 * math.pi * 6 * f / FPS)
    elif f > 0:
        flap_gate["lux"][f] = flap_gate["lux"][f - 1] * 0.6

# ---------------------------------------------------------------- face states
FAC = ["Fac_Eye_Close","Fac_Eye_L_Open","Fac_Eye_R_Open","Fac_Eye_L_Wink","Fac_Eye_R_Wink",
 "Fac_Eye_HalfClose","Fac_Eye_Sad","Fac_Eye_Angry","Fac_Eye_MidUp","Fac_Eye_MidDown",
 "Fac_Eye_LowlidUp","Fac_Ebr_Up","Fac_Ebr_Down","Fac_Ebr_Angry","Fac_Ebr_Sad","Fac_Ebr_Relax",
 "Fac_Mth_Aa","Fac_Mth_Ii","Fac_Mth_Uu","Fac_Mth_Ee","Fac_Mth_Oo","Fac_Mth_Talk",
 "Fac_Mth_Laugh","Fac_Mth_Shout","Fac_Mth_Triangle","Fac_Mth_Smile","Fac_Mth_Open",
 "Fac_Mth_L_Up","Fac_Mth_L_Down","Fac_Mth_L_In","Fac_Mth_L_Out",
 "Fac_Mth_R_Up","Fac_Mth_R_Down","Fac_Mth_R_In","Fac_Mth_R_Out","Fac_Pupil_Heart"]

def state_track(segments, frames=FRAMES):
    """segments: (start, ramp_frames, target_dict). Value at frame =
    blend from previous segment end-target to target over ramp."""
    tracks = {c: np.zeros(frames) for c in FAC}
    prev = {c: 0.0 for c in FAC}
    for start, ramp, target in segments:
        cur = {c: float(target.get(c, 0.0)) for c in FAC}
        for f in range(start, frames):
            t = smoothstep(start, start + max(ramp, 1), f) if ramp else 1.0
            if t >= 1.0 and f > start + max(ramp, 1): break
            for c in FAC:
                tracks[c][f] = lerp(prev[c], cur[c], t)
        # fill remainder with cur until next segment start
        nxt = frames
        for s2, _, _ in segments:
            if s2 > start: nxt = min(nxt, s2)
        for f in range(start + max(ramp, 1), nxt):
            for c in FAC: tracks[c][f] = cur[c]
        prev = cur
    return tracks

ALERT   = {"Fac_Pupil_Heart": .55, "Fac_Ebr_Relax": .20, "Fac_Mth_Smile": .08}
DEFIANT = {"Fac_Ebr_Angry": .85, "Fac_Eye_Angry": .45, "Fac_Mth_Shout": .40,
           "Fac_Pupil_Heart": .70}
SOFTEN  = {"Fac_Ebr_Angry": .45, "Fac_Eye_Angry": .20, "Fac_Eye_HalfClose": .18,
           "Fac_Pupil_Heart": .80, "Fac_Mth_Open": .10}
TRANSIT = {"Fac_Ebr_Angry": .12, "Fac_Eye_HalfClose": .42, "Fac_Eye_MidDown": .25,
           "Fac_Mth_Open": .18, "Fac_Pupil_Heart": .90}
NEARVAC = {"Fac_Eye_HalfClose": .55, "Fac_Eye_MidDown": .45, "Fac_Ebr_Relax": .60,
           "Fac_Mth_Open": .35, "Fac_Mth_L_Down": .40, "Fac_Mth_R_Down": .40,
           "Fac_Pupil_Heart": 1.0}
VACANT  = {"Fac_Eye_HalfClose": .60, "Fac_Eye_Close": .10, "Fac_Eye_MidDown": .50,
           "Fac_Ebr_Relax": .70, "Fac_Mth_Open": .45, "Fac_Mth_L_Down": .50,
           "Fac_Mth_R_Down": .50, "Fac_Pupil_Heart": 1.0}
COMPLY  = dict(VACANT, **{"Fac_Mth_Smile": .25, "Fac_Eye_HalfClose": .50})

prima_seg = [(0, 1, ALERT), (288, 12, DEFIANT), (740, 52, SOFTEN),
             (792, 100, TRANSIT), (950, 82, NEARVAC), (1032, 48, VACANT),
             (1488, 60, COMPLY)]
prima_face = state_track(prima_seg)

CALM     = {"Fac_Ebr_Relax": .35, "Fac_Mth_Smile": .30, "Fac_Eye_HalfClose": .12}
DOMINANT = {"Fac_Ebr_Down": .35, "Fac_Ebr_Relax": .15, "Fac_Mth_Smile": .42,
            "Fac_Eye_HalfClose": .20}
SATISF   = {"Fac_Ebr_Relax": .45, "Fac_Mth_Smile": .48, "Fac_Eye_HalfClose": .15}
lux_seg = [(0, 1, CALM), (456, 12, DOMINANT), (1032, 60, CALM), (1200, 40, SATISF)]
lux_face = state_track(lux_seg)

# ---------------------------------------------------------------- blinks
def add_blinks(tracks, schedule):
    """schedule: (start_frame, width_frames) pulses onto Fac_Eye_Close."""
    close = tracks["Fac_Eye_Close"]
    for s, w in schedule:
        for k in range(w):
            f = s + k
            if f >= FRAMES: break
            up = smoothstep(0, w * 0.4, k); dn = 1 - smoothstep(w * 0.4, w, k)
            close[f] = max(close[f], min(up, dn + (1 - dn)) * min(up, 1.0) if k < w * 0.4 else dn)
    return tracks

def blink_pulse(tracks, s, w):
    close = tracks["Fac_Eye_Close"]
    for k in range(w):
        f = s + k
        if 0 <= f < FRAMES:
            ph = k / w
            v = math.sin(math.pi * min(max(ph, 0.0), 1.0)) ** 1.5
            close[f] = max(close[f], v)

prima_blinks = [(f, 5) for f in range(40, 620, 89)] + \
               [(700, 7), (830, 8), (985, 9), (1050, 12), (1230, 10),
                (1420, 10), (1620, 11), (1740, 10)]
for s, w in prima_blinks: blink_pulse(prima_face, s, w)
lux_blinks = [(f, 5) for f in range(65, 1750, 103)]
for s, w in lux_blinks: blink_pulse(lux_face, s, w)

# ---------------------------------------------------------------- mouth flap
def apply_flap(tracks, gate, amp=1.0):
    for f in range(FRAMES):
        e = float(gate[f]) * amp
        if e <= 0.01: continue
        tracks["Fac_Mth_Talk"][f] = max(tracks["Fac_Mth_Talk"][f], 0.50 * e)
        tracks["Fac_Mth_Aa"][f]   = max(tracks["Fac_Mth_Aa"][f],   0.55 * e)
        tracks["Fac_Mth_Open"][f] = max(tracks["Fac_Mth_Open"][f], 0.30 * e)

apply_flap(prima_face, flap_gate["prima"])
# Prima final line is soft: rescale flap contribution is already in gate;
# Lux flap from her typing gate:
apply_flap(lux_face, flap_gate["lux"], amp=0.8)

def write_facecurves(name, tracks):
    doc = {"format": "torogao-facecurves/1", "fps": FPS, "frame_count": FRAMES,
           "provenance": {"author": "hv-proof-scene author.py (D-1397)",
                          "states": "local-nsfw-face-states F-16/F-14 + governed trance map"},
           "channels": [{"name": c, "kind": "blendshape",
                         "values": [round(float(x), 4) for x in tracks[c]]} for c in FAC]}
    p = W / f"facecurves/{name}.facecurves.json"
    p.write_text(json.dumps(doc, indent=1))
    return p

write_facecurves("prima", prima_face)
write_facecurves("lux", lux_face)
print("facecurves written; dialogue lines:", len(lines_out))

# ---------------------------------------------------------------- body clips
def quat_from_euler_xyz(rx, ry, rz):
    """Blender Euler XYZ: q = qz * qy * qx (Hamilton). Verified against
    Blender in the build step (positive control in BUILD-LOG)."""
    qx = (math.sin(rx / 2), 0, 0, math.cos(rx / 2))
    qy = (0, math.sin(ry / 2), 0, math.cos(ry / 2))
    qz = (0, 0, math.sin(rz / 2), math.cos(rz / 2))
    def mul(a, b):
        ax, ay, az, aw = a; bx, by, bz, bw = b
        return (aw * bx + ax * bw + ay * bz - az * by,
                aw * by - ax * bz + ay * bw + az * bx,
                aw * bz + ax * by - ay * bx + az * bw,
                aw * bw - ax * bx - ay * by - az * bz)
    x, y, z, w = mul(qz, mul(qy, qx))
    return [round(x, 6), round(y, 6), round(z, 6), round(w, 6)]

def sample_keys(fn, step, extra=()):
    frames = sorted(set(range(0, FRAMES, step)) | {FRAMES - 1} | set(extra))
    return [{"frame": f, "interp": "linear",
             "value": quat_from_euler_xyz(*[math.radians(a) for a in fn(f)])}
            for f in frames]

def D(d):  # degrees tuple helper
    return d

# ---- Prima body
def prima_bone(name):
    base = {
        "mixamorig:LeftUpLeg": (-88, 0, 2), "mixamorig:RightUpLeg": (-88, 0, -2),
        "mixamorig:LeftLeg": (86, 0, 0), "mixamorig:RightLeg": (86, 0, 0),
        "mixamorig:LeftFoot": (-4, 0, 0), "mixamorig:RightFoot": (-4, 0, 0),
        "mixamorig:Spine": (4, 0, 0), "mixamorig:Spine1": (3, 0, 0),
        "mixamorig:Spine2": (2, 0, 0), "mixamorig:Neck": (-3, 0, 0),
        "mixamorig:Head": (-5, 0, 0),
        "mixamorig:LeftShoulder": (0, 0, -4), "mixamorig:RightShoulder": (0, 0, 4),
        "mixamorig:LeftArm": (-22, 0, 6), "mixamorig:RightArm": (-22, 0, -6),
        "mixamorig:LeftForeArm": (-46, 30, 0), "mixamorig:RightForeArm": (-46, -34, 0),
        "mixamorig:LeftHand": (-6, 0, 0), "mixamorig:RightHand": (-6, 0, 0),
        "mixamorig:LeftEye": (0, 0, 0), "mixamorig:RightEye": (0, 0, 0),
        "mixamorig:Hips": (0, 0, 0),
    }[name]
    bx, by, bz = base
    def fn(f):
        rx, ry, rz = bx, by, bz
        s = smoothstep(792, 1031, f)           # the slump (transition)
        u = smoothstep(1200, 1248, f)          # arms unfold (compliance)
        if name in ("mixamorig:Spine", "mixamorig:Spine1", "mixamorig:Spine2"):
            amp = {"mixamorig:Spine": .15, "mixamorig:Spine1": .35, "mixamorig:Spine2": .8}[name]
            slow = smoothstep(1000, 1100, f)
            per = lerp(101, 132, slow); a = amp * lerp(1.0, 1.4, slow)
            rx += a * math.sin(2 * math.pi * f / per)
            if name != "mixamorig:Spine": rx += lerp(0, 3, s) if name == "mixamorig:Spine2" else lerp(0, 2, s)
            if name == "mixamorig:Spine": rx += lerp(0, 2, s)
        if name == "mixamorig:Neck": rx += lerp(0, 6, s)
        if name == "mixamorig:Head":
            rx += 0.5 * math.sin(2 * math.pi * f / 197 + 1) + lerp(0, 11, s)
            rz += 1.2 * math.sin(2 * math.pi * f / 151) + lerp(0, 5, s)
            if 356 <= f <= 380:  # the "Twice." head-shake
                ry += 5 * math.sin(2 * math.pi * (f - 356) / 8) * (1 - (f - 356) / 24)
        if name in ("mixamorig:LeftEye", "mixamorig:RightEye"):
            g = smoothstep(900, 1080, f)
            ry = lerp(-7, 0, g); rx = lerp(-1, 7, g)
            if f > 1080: ry += 0.8 * math.sin(2 * math.pi * f / 211)
            return (rx, ry, 0.0)
        if name == "mixamorig:LeftForeArm": ry = lerp(by, -2, u); rx = lerp(bx, -22, u)
        if name == "mixamorig:RightForeArm": ry = lerp(by, 2, u); rx = lerp(bx, -22, u)
        if name == "mixamorig:LeftArm": rz = lerp(bz, 5, u)
        if name == "mixamorig:RightArm": rz = lerp(bz, -5, u)
        return (rx, ry, rz)
    return fn

PRIMA_BONES = ["mixamorig:Hips", "mixamorig:Spine", "mixamorig:Spine1", "mixamorig:Spine2",
    "mixamorig:Neck", "mixamorig:Head", "mixamorig:LeftEye", "mixamorig:RightEye",
    "mixamorig:LeftShoulder", "mixamorig:RightShoulder", "mixamorig:LeftArm",
    "mixamorig:RightArm", "mixamorig:LeftForeArm", "mixamorig:RightForeArm",
    "mixamorig:LeftHand", "mixamorig:RightHand", "mixamorig:LeftUpLeg",
    "mixamorig:RightUpLeg", "mixamorig:LeftLeg", "mixamorig:RightLeg",
    "mixamorig:LeftFoot", "mixamorig:RightFoot"]
FINE = {"mixamorig:Head", "mixamorig:LeftEye", "mixamorig:RightEye"}
STATIC = {"mixamorig:Hips", "mixamorig:LeftUpLeg", "mixamorig:RightUpLeg",
          "mixamorig:LeftLeg", "mixamorig:RightLeg", "mixamorig:LeftFoot",
          "mixamorig:RightFoot", "mixamorig:LeftHand", "mixamorig:RightHand",
          "mixamorig:LeftShoulder", "mixamorig:RightShoulder"}

def lux_bone(name):
    base = {
        "mixamorig:LeftUpLeg": (0, 0, 3), "mixamorig:RightUpLeg": (0, 0, -3),
        "mixamorig:LeftLeg": (0, 0, 0), "mixamorig:RightLeg": (0, 0, 0),
        "mixamorig:LeftFoot": (0, 0, 0), "mixamorig:RightFoot": (0, 0, 0),
        "mixamorig:Spine": (2, 0, 0), "mixamorig:Spine1": (1.5, 0, 0),
        "mixamorig:Spine2": (1, 0, 0), "mixamorig:Neck": (1, 0, 0),
        "mixamorig:Head": (2, 16, 0),
        "mixamorig:LeftShoulder": (0, 0, -3), "mixamorig:RightShoulder": (0, 0, 3),
        "mixamorig:LeftArm": (-4, 0, 7), "mixamorig:RightArm": (-14, 0, -20),
        "mixamorig:LeftForeArm": (-14, 0, 0), "mixamorig:RightForeArm": (-54, -6, 0),
        "mixamorig:LeftHand": (-4, 0, 0), "mixamorig:RightHand": (-12, 0, 0),
        "mixamorig:LeftEye": (0, -4, 0), "mixamorig:RightEye": (0, -4, 0),
        "mixamorig:Hips": (0, 0, 0),
    }[name]
    bx, by, bz = base
    def fn(f):
        rx, ry, rz = bx, by, bz
        u = smoothstep(1230, 1280, f)
        if name in ("mixamorig:Spine1", "mixamorig:Spine2"):
            rx += (0.3 if name == "mixamorig:Spine1" else 0.6) * math.sin(2 * math.pi * f / 113)
        if name == "mixamorig:Head":
            rz += 0.8 * math.sin(2 * math.pi * f / 167)
            if 1158 <= f <= 1184:  # the nod on "Sleep."
                rx += 4 * math.sin(math.pi * (f - 1158) / 26)
        if name == "mixamorig:RightForeArm": rx = lerp(bx, -16, u)
        if name == "mixamorig:RightArm": rz = lerp(bz, -9, u)
        return (rx, ry, rz)
    return fn

LUX_BONES = [b for b in PRIMA_BONES if b not in ("mixamorig:LeftFoot", "mixamorig:RightFoot")] + \
            ["mixamorig:LeftFoot", "mixamorig:RightFoot"]

import hashlib
def write_clip(name, bones, bone_fn):
    rig = hashlib.sha256("|".join(sorted(bones)).encode()).hexdigest()
    channels = []
    for b in bones:
        step = 6 if b in FINE else (FRAMES if b in STATIC else 12)
        keys = sample_keys(bone_fn(b), step) if step < FRAMES else \
               sample_keys(bone_fn(b), FRAMES)
        channels.append({"target": {"kind": "joint", "name": b, "property": "rotation"},
                         "keys": keys})
    doc = {"format": "torogao-motion-clip/2", "name": name,
           "rate": {"num": FPS, "den": 1}, "range": {"start": 0, "end": FRAMES - 1},
           "loop": False, "rig": rig, "channels": channels,
           "op_log": ["authored by hv-proof-scene/src/author.py from F-code state "
                      "segments + pose functions; linear interp; scene freeze hash "
                      "recorded in BUILD-LOG (format freeze compiler not run — named gap)"]}
    p = W / f"clips/{name}.clip.json"
    p.write_text(json.dumps(doc, indent=1))
    return p

write_clip("prima-body", PRIMA_BONES, prima_bone)
write_clip("lux-body", LUX_BONES, lux_bone)

# ---------------------------------------------------------------- pendant
pend = []
for f in range(FRAMES):
    if f < 456:
        pend.append([0.0, 0.0])
    else:
        decay = 1.0 if f < 700 else max(0.22, math.exp(-(f - 700) / 260))
        rz = 9.0 * math.sin(2 * math.pi * (f - 456) / 38.4) * decay
        rx = 3.0 * math.sin(2 * math.pi * (f - 456) / 38.4 - 1.1) * decay
        pend.append([round(rx, 3), round(rz, 3)])

# ---------------------------------------------------------------- scene
scene = {
  "title": "The Pendant — HV grammar proof scene",
  "fps": FPS, "frames": FRAMES, "resolution": [1280, 720],
  "shots": [
    {"id": "A-wide",    "start": 0,    "end": 288,  "camera": "wide"},
    {"id": "B-primaCU", "start": 288,  "end": 456,  "camera": "primaCU"},
    {"id": "C-luxCU",   "start": 456,  "end": 624,  "camera": "luxCU"},
    {"id": "D-insert",  "start": 624,  "end": 792,  "camera": "insert"},
    {"id": "E-primaCU", "start": 792,  "end": 1032, "camera": "primaCU"},
    {"id": "F-eye",     "start": 1032, "end": 1200, "camera": "eye"},
    {"id": "G-wide",    "start": 1200, "end": 1488, "camera": "wide"},
    {"id": "H-finalCU", "start": 1488, "end": 1800, "camera": "finalCU"},
  ],
  "cameras": {
    "wide":    {"loc": [0.25, -2.70, 1.30], "look": [-0.15, 0.0, 1.0], "lens": 38},
    "primaCU": {"loc": [0.16, -0.55, 1.16], "look": [0.0, 0.29, 1.10], "lens": 62},
    "luxCU":   {"loc": [-0.30, -1.25, 1.52], "look": [-0.57, -0.51, 1.49], "lens": 62},
    "insert":  {"loc": [-0.43, -1.45, 0.80], "look": [-0.454, -0.794, 0.68], "lens": 85, "dof_fstop": 1.6},
    "eye":     {"loc": [0.03, -0.28, 1.20], "loc_end": [0.02, -0.20, 1.19],
                "look": [0.0, 0.20, 1.13], "lens": 105},
    "finalCU": {"loc": [0.13, -0.80, 1.14], "look": [0.0, 0.29, 1.09], "lens": 55},
  },
  "placement": {
    "prima": {"loc": [0.0, 0.35, 0.0], "yaw_deg": 0.0, "hips_drop": 0.37},
    "lux":   {"loc": [-0.62, -0.50, 0.0], "yaw_deg": 52.0, "hips_drop": 0.0},
  },
  "pendant_swing": pend,
  "dialogue": lines_out,
  "blips": [{"frame": fr, "speaker": spk} for fr, spk in sorted(blip_events)],
  "flash": {"start": 1172, "up": 3, "hold": 1, "down": 5, "alpha": 0.85},
  "fade_out": {"start": 1786, "end": 1799},
}
(W / "scene.json").write_text(json.dumps(scene, indent=1))
print("scene.json written;", len(blip_events), "blip events")
