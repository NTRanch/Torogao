#!/usr/bin/env python3
"""build_corpus.py — authored clean locomotion corpus on canonical162.

Method: synthesise BlazePose-shaped landmark trajectories for each
locomotion behaviour (idle, starts, walks, jog, stops, turns) and run
them through the estate mocap pipeline's own retarget solver
(tools/mocap Retargeter, canonical162) + emit.build_clip — the same
construction path a mocap draft takes, with the root translation
authored directly (the cured pipeline's shape: real x/y/z travel).
Deterministic: no RNG anywhere; twin runs are byte-identical.

Gait model (landmark space, y-up, facing +z at heading 0):
  phase integrates stride frequency freq = v / (2 * step_len);
  feet alternate by pi; stance fraction by gait (walk .62, jog .38);
  swing return uses a trapezoidal velocity profile (peak factor
  ~1.33) so foot speed stays inside the FD-K step cap instrument
  (mm.kinematic_census max_joint_step_mm <= 120 mm/frame @30fps
  => 3.6 m/s; the cap implies a locomotion ceiling of ~1.7 m/s,
  recorded in the programme RECORD).
Dual use: importable build_all(outdir) + CLI.
"""
import json, math, os, sys
import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                "..", "mocap"))  # G-7 tree landing: the cured pipeline IS tools/mocap
from mocap import emit, retarget as rt  # noqa: E402

LANE = os.path.dirname(os.path.abspath(__file__))  # G-7 tree landing: this directory
RIG = json.load(open(os.path.join(LANE, "queries", "canonical162.json")))
REST = RIG["rest"]
HIP_Y = float(REST["mixamorig:Hips"]["pos"][1])       # 0.9987
ANKLE_Y = float(REST["mixamorig:LeftFoot"]["pos"][1])  # 0.1195
RATE = 30.0

# BlazePose indices used (from retarget.py)
NOSE, L_EYE, R_EYE, L_EAR, R_EAR = rt.NOSE, rt.L_EYE, rt.R_EYE, rt.L_EAR, rt.R_EAR
MOUTH_L, MOUTH_R = rt.MOUTH_L, rt.MOUTH_R
SHO_L, SHO_R, ELB_L, ELB_R, WRI_L, WRI_R = (rt.SHO_L, rt.SHO_R, rt.ELB_L,
                                           rt.ELB_R, rt.WRI_L, rt.WRI_R)
PIN_L, PIN_R, IDX_L, IDX_R = rt.PIN_L, rt.PIN_R, rt.IDX_L, rt.IDX_R
HIP_L, HIP_R, KNE_L, KNE_R, ANK_L, ANK_R = (rt.HIP_L, rt.HIP_R, rt.KNE_L,
                                           rt.KNE_R, rt.ANK_L, rt.ANK_R)
HEE_L, HEE_R, TOE_L, TOE_R = rt.HEE_L, rt.HEE_R, rt.TOE_L, rt.TOE_R


def smoothstep(u):
    u = min(max(u, 0.0), 1.0)
    return u * u * (3 - 2 * u)


def trap_frac(w):
    """Trapezoidal-velocity swing progress: accel 25%, cruise 50%,
    decel 25% of the swing; peak velocity factor 1/(1-0.25)=1.333."""
    if w <= 0.0:
        return 0.0
    if w >= 1.0:
        return 1.0
    a = 0.25
    if w < a:
        return (w * w) / (2 * a * (1 - a))
    if w > 1 - a:
        return 1 - ((1 - w) ** 2) / (2 * a * (1 - a))
    return (w - a / 2) / (1 - a)


def gait_landmarks(n, speed, heading, gait):
    """speed, heading: callables of frame -> (m/s, rad).
    gait: dict(step_len, stance, lift, bob, arm_swing).
    Returns (landmarks (n,33,3), root_trans (n,3))."""
    dt = 1.0 / RATE
    phase = 0.0
    pos = np.zeros(3)
    lm = np.zeros((n, 33, 3))
    trans = np.zeros((n, 3))
    for i in range(n):
        v, th = speed(i), heading(i)
        step_len = gait["step_len"](v)
        freq = v / (2 * step_len) if step_len > 1e-6 and v > 1e-6 else 0.0
        phase += 2 * math.pi * freq * dt
        F = np.array([math.sin(th), 0.0, math.cos(th)])
        L = np.array([math.cos(th), 0.0, -math.sin(th)])
        amp = smoothstep(v / 0.9) if v > 0 else 0.0   # gait fades in/out
        bob = gait["bob"] * amp * abs(math.sin(phase)) if v > 0 else 0.0
        hip_y = HIP_Y - gait["crouch"] - bob + \
            (0.004 * math.sin(2 * math.pi * i / (4 * RATE)) if v == 0 else 0.0)
        root = pos + np.array([0.0, hip_y, 0.0])
        sway = 0.010 * math.sin(phase) * amp
        pelvis_yaw = th + 0.07 * math.sin(phase) * amp
        sho_yaw = th - 0.10 * math.sin(phase) * amp
        Fp = np.array([math.sin(pelvis_yaw), 0.0, math.cos(pelvis_yaw)])
        Lp = np.array([math.cos(pelvis_yaw), 0.0, -math.sin(pelvis_yaw)])
        Fs = np.array([math.sin(sho_yaw), 0.0, math.cos(sho_yaw)])
        Ls = np.array([math.cos(sho_yaw), 0.0, -math.sin(sho_yaw)])
        P = lm[i]
        hip_c = root + L * sway
        # UpLeg joint sits at (+-0.0865, -0.0442, 0) from Hips at rest
        P[HIP_L] = hip_c + Lp * 0.0865 + np.array([0.0, -0.0442, 0.0])
        P[HIP_R] = hip_c - Lp * 0.0865 + np.array([0.0, -0.0442, 0.0])
        sho_c = root + np.array([0.0, 0.475, 0.0]) + L * sway * 0.4
        P[SHO_L] = sho_c + Ls * 0.19
        P[SHO_R] = sho_c - Ls * 0.19
        # Feet + knees: proper two-bone geometry. The rig's leg
        # (UpLeg->Leg 0.4016 + Leg->Foot 0.4336 = 0.8352 reach) is
        # FULLY STRAIGHT at rest, so the ankle landmark is placed by
        # leg extension, not by an independent height: extension
        # R = 0.830 keeps the knee 4+ cm off the straight-line
        # singularity (a midpoint/sqrt knee rule teleports the knee
        # joint — measured 140 mm steps on v1 of this builder).
        L1, L2, R_EXT = 0.4016, 0.4336, 0.830
        for side, (hip_i, kne_i, ank_i, hee_i, toe_i, sgn) in {
            "L": (HIP_L, KNE_L, ANK_L, HEE_L, TOE_L, 1.0),
            "R": (HIP_R, KNE_R, ANK_R, HEE_R, TOE_R, -1.0)}.items():
            phi = phase + (0.0 if side == "L" else math.pi)
            u = (phi / (2 * math.pi)) % 1.0
            st = gait["stance"]
            hipj = P[hip_i]
            fxr = sgn * (0.10 - 0.0865)
            if u < st:
                w = u / st
                fz = step_len * (0.5 - w) * amp
                lift_now = 0.0
            else:
                w = (u - st) / (1 - st)
                fz = step_len * (-0.5 + trap_frac(w)) * amp
                lift_now = gait["lift"] * amp * \
                    math.sin(math.pi * min(max(w, 0.0), 1.0))
            dy = math.sqrt(max(R_EXT ** 2 - fz ** 2 - fxr ** 2, 0.0016))
            ankle = hipj + F * fz + Lp * fxr \
                + np.array([0.0, -dy + lift_now, 0.0])
            P[ank_i] = ankle
            dvec = ankle - hipj
            d = float(np.linalg.norm(dvec))
            dirv = dvec / max(d, 1e-9)
            a = (L1 ** 2 - L2 ** 2 + d ** 2) / (2 * max(d, 1e-9))
            h = math.sqrt(max(L1 ** 2 - a ** 2, 0.0009))
            perp = F - dirv * float(np.dot(F, dirv))
            pn = float(np.linalg.norm(perp))
            perp = perp / pn if pn > 1e-6 else np.array([0.0, 0.0, 1.0])
            P[kne_i] = hipj + a * dirv + h * perp
            P[toe_i] = ankle + F * 0.135 + np.array(
                [0.0, -max(ankle[1] - 0.035, 0.0) * 0.72, 0.0])
            P[hee_i] = ankle - F * 0.055 + np.array([0.0, -0.008, 0.0])
        # arms (swing opposite the same-side leg)
        for side, (sho_i, elb_i, wri_i, pin_i, idx_i, sgn) in {
            "L": (SHO_L, ELB_L, WRI_L, PIN_L, IDX_L, 1.0),
            "R": (SHO_R, ELB_R, WRI_R, PIN_R, IDX_R, -1.0)}.items():
            phi = phase + (math.pi if side == "L" else 0.0)
            swing = gait["arm_swing"] * amp * math.sin(phi)
            sho = P[sho_i]
            elb = sho + np.array([0.0, -0.285, 0.0]) + Fs * (-swing) \
                + Ls * (sgn * 0.03)
            wri = elb + np.array([0.0, -0.265, 0.0]) + Fs * (-swing * 0.55 - 0.10)
            P[elb_i], P[wri_i] = elb, wri
            P[idx_i] = wri + np.array([0.0, -0.15, 0.0]) + Ls * (sgn * 0.028)
            P[pin_i] = wri + np.array([0.0, -0.15, 0.0]) - Ls * (sgn * 0.028)
            P[21 if side == "L" else 22] = wri + np.array([0.0, -0.06, 0.0]) \
                + Fs * 0.05
        # head (offsets mirror retarget.synth_rest_landmarks)
        head = sho_c + np.array([0.0, 0.245, 0.0])
        up = np.array([0.0, 1.0, 0.0])
        P[NOSE] = head + Fs * 0.105 + up * 0.01
        P[L_EYE] = head + Ls * 0.036 + Fs * 0.045 + up * 0.066
        P[R_EYE] = head - Ls * 0.036 + Fs * 0.045 + up * 0.066
        P[L_EAR] = head + Ls * 0.085 - Fs * 0.005 + up * 0.055
        P[R_EAR] = head - Ls * 0.085 - Fs * 0.005 + up * 0.055
        P[MOUTH_L] = head + Fs * 0.09 - up * 0.05 + Ls * 0.028
        P[MOUTH_R] = head + Fs * 0.09 - up * 0.05 - Ls * 0.028
        P[1], P[3], P[4], P[6] = P[L_EYE], P[L_EYE], P[R_EYE], P[R_EYE]
        trans[i] = root
        pos = pos + F * v * dt
    return lm, trans


WALK = {"step_len": lambda v: 0.34 + 0.26 * v, "stance": 0.62,
        "lift": 0.085, "bob": 0.020, "arm_swing": 0.15, "crouch": 0.035}
JOG = {"step_len": lambda v: 0.52 + 0.20 * v, "stance": 0.38,
       "lift": 0.150, "bob": 0.034, "arm_swing": 0.20, "crouch": 0.055}
IDLE = {"step_len": lambda v: 0.5, "stance": 0.62, "lift": 0.0,
        "bob": 0.0, "arm_swing": 0.0, "crouch": 0.030}


def ramp(v0, v1, f0, f1):
    def f(i):
        return v0 + (v1 - v0) * smoothstep((i - f0) / max(f1 - f0, 1))
    return f


def const(v):
    return lambda i: v


def turn(total_rad, f0, f1):
    def f(i):
        return total_rad * smoothstep((i - f0) / max(f1 - f0, 1))
    return f


CLIPS = [
    ("loco_idle",        90,  const(0.0),            const(0.0),              IDLE),
    ("loco_walk_start",  75,  ramp(0.0, 1.25, 8, 62), const(0.0),             WALK),
    ("loco_walk_slow",   150, const(0.75),           const(0.0),              WALK),
    ("loco_walk_mid",    180, const(1.15),           const(0.0),              WALK),
    ("loco_walk_fast",   150, const(1.28),           const(0.0),              WALK),
    ("loco_walk_stop",   75,  ramp(1.25, 0.0, 8, 62), const(0.0),             WALK),
    ("loco_jog",         150, const(1.65),           const(0.0),              JOG),
    ("loco_jog_start",   75,  ramp(0.0, 1.65, 8, 62), const(0.0),             JOG),
    ("loco_jog_stop",    75,  ramp(1.65, 0.0, 8, 62), const(0.0),             JOG),
    ("loco_turn_left90", 120, const(1.05),           turn(math.pi / 2, 12, 108), WALK),
    ("loco_turn_right90", 120, const(1.05),          turn(-math.pi / 2, 12, 108), WALK),
    ("loco_turn_180",    120, const(0.95),           turn(math.pi, 12, 108),  WALK),
    ("loco_walk_long",   240, const(1.15),           const(0.0),              WALK),
]

CFG = {"rate_num": 30, "rate_den": 1}


def build_all(outdir):
    os.makedirs(outdir, exist_ok=True)
    solver = rt.Retargeter(RIG)
    written = []
    for name, n, spd, hdg, gait in CLIPS:
        lm, trans = gait_landmarks(n, spd, hdg, gait)
        solved = solver.solve(lm)
        # G-7: op text kept <=128 bytes (TG-CLIP-FIELD-TOO-LONG); the
        # 2026-12-05 text was 136 bytes and no corpus clip could validate.
        ops = [{"seq": 0, "actor": "converter",
                "session": "mocap-pipeline/0.1.0+loco-corpus-20261205",
                "op": "authored landmark gait -> estate retarget solver "
                      "(canonical162); root translation authored, "
                      "full x/y/z travel"}]
        doc = emit.build_clip(name, solved, trans, None, [], RIG, CFG, ops)
        path = os.path.join(outdir, f"{name}.clip.json")
        with open(path, "w") as f:
            json.dump(doc, f, sort_keys=True)
        written.append(path)
    return written


if __name__ == "__main__":
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(LANE, "corpus")
    for p in build_all(out):
        print(p)
