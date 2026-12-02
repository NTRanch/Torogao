#!/usr/bin/env python3
"""author_embrace — the Phase-1 contact-solving authoring aid
(G-A item A3, lite) and proof-scene author for Lane GA.

Authors a short embrace/hold paired scene for Prima + Wrenna:

- instance placements are solved so the two bodies stand
  facing, chests close, sampled torso separation >= 0.01 m;
- the approach is an integer-frame ramp (smoothstep over
  frames 6..42 of 0..72 at 24/1) carried on the Hips
  translation channels;
- three arm chains are solved by deterministic CCD
  (bounded iterations, fixed order, no randomness) so the
  declared contact endpoints land on their aim points at the
  hold; the solved joint rotations are baked as ordinary
  motion-clip/2 keys (linear/slerp) every 3 frames — the
  solver is authoring-time only, its output is frozen clip
  data, exactly as DESIGN.md requires of authoring aids;
- a loss report records, per solved chain, the CCD residual
  at every key frame, and names every channel family the
  author did NOT write (fingers, spine, head, morph targets):
  nothing was dropped by a compiler, those channels simply
  carry no keys in this clip.

Deterministic: same inputs -> same document bytes.
"""
import hashlib
import json
import math
import sys

import numpy as np

sys.path.insert(0, __file__.rsplit("/", 1)[0])
from glbkit import (Glb, evaluate_clip, mat_to_q, q_conj, q_mul, q_norm,  # noqa: E402
                    q_to_mat, trs_matrix)

PRIMA_GLB = "/home/phaedrus/.local/share/pax/finish-programme-20261201/out/prima_finished_dh1_hairgrad.glb"
WRENNA_GLB = "/home/phaedrus/.local/share/pax/fleet-buildout-20261201/wrenna/wrenna_finished_vc_hairbound_ornbound.glb"

RATE = {"num": 24, "den": 1}
RANGE = {"start": 0, "end": 72}
KEY_STEP = 3
APPROACH = (6, 42)
EXTRA_START = 0.30  # metres of extra separation at frame 0 for instance B


def rig_identity(glb):
    names = [glb.nodes[j].get("name", "") for j in glb.joints]
    return hashlib.sha256("\n".join(names).encode()).hexdigest()


def smoothstep(t):
    t = max(0.0, min(1.0, t))
    return t * t * (3 - 2 * t)


def approach_s(frame):
    a, b = APPROACH
    return smoothstep((frame - a) / (b - a))


def world_rot(world, idx):
    return mat_to_q(world[idx][:3, :3])


class Rig:
    def __init__(self, path):
        self.glb = Glb(path)
        self.rest_world = self.glb.fk()
        self.rest_local_q = {}
        self.rest_local_t = {}
        for i, n in enumerate(self.glb.nodes):
            self.rest_local_q[i] = np.asarray(n.get("rotation", [0, 0, 0, 1]), dtype=float)
            self.rest_local_t[i] = np.asarray(n.get("translation", [0, 0, 0]), dtype=float)

    def joint_pos(self, world, name):
        return self.glb.joint_world_pos(world, name)

    def forward(self):
        foot = self.joint_pos(self.rest_world, "mixamorig:LeftFoot")
        toe = self.joint_pos(self.rest_world, "mixamorig:LeftToeBase")
        f = toe - foot
        f[1] = 0.0
        return f / np.linalg.norm(f)


def ccd_solve(rig, pose, chain_names, target_local, iters=80, tol=0.0015):
    """pose: dict {(kind,name,prop): value} mutated in place.
    chain_names: [shoulder, elbow, wrist] joint names.
    target_local: aim point in rig-local (pre-placement) space.
    Returns final residual (metres)."""
    glb = rig.glb
    idx = [glb.name_to_idx[n] for n in chain_names]
    for _ in range(iters):
        world = glb.fk(pose)
        end = world[idx[-1]][:3, 3]
        err = target_local - end
        if np.linalg.norm(err) < tol:
            break
        for j in reversed(idx[:-1]):
            world = glb.fk(pose)
            jp = world[j][:3, 3]
            end = world[idx[-1]][:3, 3]
            v1 = end - jp
            v2 = target_local - jp
            n1 = np.linalg.norm(v1); n2 = np.linalg.norm(v2)
            if n1 < 1e-9 or n2 < 1e-9:
                continue
            v1 /= n1; v2 /= n2
            axis = np.cross(v1, v2)
            s = np.linalg.norm(axis)
            if s < 1e-9:
                continue
            axis /= s
            angle = math.asin(max(-1.0, min(1.0, s)))
            if np.dot(v1, v2) < 0:
                angle = math.pi - angle
            dq = np.array([axis[0] * math.sin(angle / 2), axis[1] * math.sin(angle / 2),
                           axis[2] * math.sin(angle / 2), math.cos(angle / 2)])
            parent = glb.parent.get(j)
            pq = world_rot(world, parent) if parent is not None else np.array([0, 0, 0, 1.0])
            name = chain_names[idx.index(j)]
            key = ("joint", name, "rotation")
            cur = pose.get(key, rig.rest_local_q[j])
            newq = q_mul(q_conj(pq), q_mul(dq, q_mul(pq, cur)))
            pose[key] = q_norm(newq)
    world = glb.fk(pose)
    return float(np.linalg.norm(target_local - world[idx[-1]][:3, 3]))


def main():
    out_scene = sys.argv[1]
    out_loss = sys.argv[2]
    prima = Rig(PRIMA_GLB)
    wrenna = Rig(WRENNA_GLB)
    fA = prima.forward()
    fB = wrenna.forward()
    print("prima forward", fA, "wrenna forward", fB)
    print("prima head y", prima.joint_pos(prima.rest_world, "mixamorig:Head")[1],
          "hips", prima.joint_pos(prima.rest_world, "mixamorig:Hips"))

    # --- placement for Wrenna: yaw so her forward faces Prima's.
    # Yaw about +Y: find theta with R_y(theta) @ fB == -fA.
    def yaw_of(v):
        return math.atan2(v[0], v[2])
    theta = yaw_of(-fA) - yaw_of(fB)
    q_yaw = np.array([0.0, math.sin(theta / 2), 0.0, math.cos(theta / 2)])
    rot_yaw = q_to_mat(q_yaw)

    # --- choose facing distance: smallest d with torso-sample
    # separation >= 0.01 m at rest pose.
    def torso_filter(name):
        return any(tok in name for tok in ("Body", "Torso", "Pelvis"))

    chosen = None
    for d in np.arange(0.30, 0.701, 0.01):
        place_b = trs_matrix([fA[0] * d, 0.0, fA[2] * d], q_yaw, [1, 1, 1])
        wa = prima.glb.fk(None, None)
        wb = wrenna.glb.fk(None, place_b)
        va, _ = prima.glb.skinned_vertices(wa, torso_filter, 800)
        vb, _ = wrenna.glb.skinned_vertices(wb, torso_filter, 800)
        dd = va[:, None, :] - vb[None, :, :]
        mind = float(np.sqrt(np.min(np.sum(dd * dd, axis=2))))
        if mind >= 0.01:
            chosen = (float(d), mind, place_b)
            break
    if chosen is None:
        print("NO facing distance found")
        return 1
    dist_facing, torso_sep, place_b = chosen
    print(f"facing distance {dist_facing:.2f} m, rest torso separation {torso_sep:.4f} m")

    place_a = np.eye(4)
    hips_a = "mixamorig:Hips"
    hips_parent_world_q = {}
    for rig in (prima, wrenna):
        p = rig.glb.parent[rig.glb.name_to_idx[hips_a]]
        hips_parent_world_q[id(rig)] = world_rot(rig.rest_world, p)

    def hips_pose(rig, world_offset):
        """Pose dict with only the Hips translation set so the
        rig's world-space hips shift by world_offset (local space)."""
        pq = hips_parent_world_q[id(rig)]
        local_off = q_to_mat(q_conj(pq)) @ world_offset
        rest_t = rig.rest_local_t[rig.glb.name_to_idx[hips_a]]
        return {("joint", hips_a, "translation"): rest_t + local_off}

    # Chains: (rig, chain joint names, end joint)
    arm = ["mixamorig:{}Arm", "mixamorig:{}ForeArm", "mixamorig:{}Hand"]

    loss = {"chains": {}, "channels_not_authored": [
        "finger joint rotations (all): no keys authored in this proof clip",
        "spine/head rotations: no keys authored; the embrace is carried by root approach + arm chains",
        "morph target (Fac_) channels: no keys authored; no expression claim is made for this clip",
        "cloth/hair spring joints: no keys authored; spring payloads are presentation, not clip data",
    ]}

    key_frames = list(range(RANGE["start"], RANGE["end"] + 1, KEY_STEP))
    # solved[rig_id][joint_name] = {frame: quat}
    solved = {"prima": {}, "wrenna": {}}
    residuals = {}

    for f in key_frames:
        s = approach_s(f)
        # Poses with hips offsets only, for target computation.
        off_a = fA * (s * 0.04)
        off_b = fA * (-(1 - s) * EXTRA_START)
        pose_a = hips_pose(prima, off_a)
        pose_b = hips_pose(wrenna, off_b)
        wa = prima.glb.fk(pose_a, place_a)
        wb = wrenna.glb.fk(pose_b, place_b)
        # Aim points (world).
        sh_l = wrenna.glb.joint_world_pos(wb, "mixamorig:LeftArm")
        sh_r = wrenna.glb.joint_world_pos(wb, "mixamorig:RightArm")
        spine_w = wrenna.glb.joint_world_pos(wb, "mixamorig:Spine")
        out_l = sh_l - spine_w; out_l /= np.linalg.norm(out_l)
        out_r = sh_r - spine_w; out_r /= np.linalg.norm(out_r)
        spine_a = prima.glb.joint_world_pos(wa, "mixamorig:Spine")
        t1 = sh_l + out_l * (0.03 + 0.07 + 0.01)   # Prima R hand -> Wrenna L shoulder (locked)
        t3 = sh_r + out_r * (0.03 + 0.07 + 0.03)   # Prima L hand -> Wrenna R shoulder (sliding)
        # Wrenna R hand -> Prima L upper arm (resting). A
        # back-centre aim was measured unreachable on both
        # rigs (0.52-0.63 m needed vs 0.45-0.51 m arm reach);
        # the upper-arm aim is 0.37 m and is what a front
        # embrace's resting hand actually does.
        arm_a = prima.glb.joint_world_pos(wa, "mixamorig:LeftArm")
        spine2_a = prima.glb.joint_world_pos(wa, "mixamorig:Spine2")
        out_a = arm_a - spine2_a; out_a /= np.linalg.norm(out_a)
        t2 = arm_a + out_a * (0.03 + 0.06 + 0.02)
        # Blend each aim from the hand's current rest position
        # by the approach parameter, so arms raise into the
        # hold instead of locking out at frame 0.
        hr_a_r = prima.glb.joint_world_pos(wa, "mixamorig:RightHand")
        hr_a_l = prima.glb.joint_world_pos(wa, "mixamorig:LeftHand")
        hr_b_r = wrenna.glb.joint_world_pos(wb, "mixamorig:RightHand")
        t1 = (1 - s) * hr_a_r + s * t1
        t3 = (1 - s) * hr_a_l + s * t3
        t2 = (1 - s) * hr_b_r + s * t2
        # Convert aims to each rig's local space.
        t1_local = (np.linalg.inv(place_a) @ np.append(t1, 1.0))[:3]
        t3_local = (np.linalg.inv(place_a) @ np.append(t3, 1.0))[:3]
        t2_local = (np.linalg.inv(place_b) @ np.append(t2, 1.0))[:3]
        # Solve Prima's two chains (sequential, deterministic).
        for chain, target, label in (
            ([n.format("Right") for n in arm], t1_local, "prima-right-arm"),
            ([n.format("Left") for n in arm], t3_local, "prima-left-arm"),
        ):
            r = ccd_solve(prima, pose_a, chain, target)
            residuals.setdefault(label, []).append((f, r))
            for n in chain:
                solved["prima"].setdefault(n, {})[f] = pose_a.get(("joint", n, "rotation"), prima.rest_local_q[prima.glb.name_to_idx[n]])
        # Wrenna's right chain.
        chain = [n.format("Right") for n in arm]
        r = ccd_solve(wrenna, pose_b, chain, t2_local)
        residuals.setdefault("wrenna-right-arm", []).append((f, r))
        for n in chain:
            solved["wrenna"].setdefault(n, {})[f] = pose_b.get(("joint", n, "rotation"), wrenna.rest_local_q[wrenna.glb.name_to_idx[n]])
        # Hips translations ride along.
        solved["prima"].setdefault(hips_a, {})[f] = pose_a[("joint", hips_a, "translation")]
        solved["wrenna"].setdefault(hips_a, {})[f] = pose_b[("joint", hips_a, "translation")]

    for label, rows in residuals.items():
        loss["chains"][label] = {
            "solver": "CCD, 80 iterations max, tolerance 0.0015 m, deterministic order",
            "max_residual_m": max(r for _, r in rows),
            "residual_at_hold_m": rows[-1][1],
        }
        print(label, "max residual", loss["chains"][label]["max_residual_m"])

    def build_clip(rig, rig_id, name):
        channels = []
        for joint, per_frame in sorted(solved[rig_id].items()):
            prop = "translation" if joint == hips_a else "rotation"
            keys = []
            prev = None
            for f in key_frames:
                v = per_frame[f]
                if prop == "rotation":
                    v = q_norm(np.asarray(v, dtype=float))
                    if prev is not None and np.dot(v, prev) < 0:
                        v = -v
                    prev = v
                keys.append({"frame": f, "interp": "linear" if f != key_frames[-1] else "step",
                             "key_type": "keyframe",
                             "value": [float(x) for x in np.asarray(v, dtype=float)]})
            channels.append({"target": {"kind": "joint", "name": joint, "property": prop},
                             "keys": keys})
        return {
            "format": "torogao-motion-clip/2",
            "name": name,
            "rig": rig_identity(rig.glb),
            "rate": RATE,
            "range": RANGE,
            "loop": None,
            "channels": channels,
            "op_log": [{"seq": 0, "actor": "agent", "session": "lane-ga-author-20261202",
                        "op": "author embrace proof clip: hips approach + CCD-solved arm chains baked as keys"}],
        }

    clip_a = build_clip(prima, "prima", "prima-embrace-a")
    clip_b = build_clip(wrenna, "wrenna", "wrenna-embrace-b")

    scene = {
        "format": "torogao-paired-scene/1",
        "name": "prima-wrenna-embrace-proof",
        "rate": RATE,
        "range": RANGE,
        "instances": [
            {"id": "prima", "rig": rig_identity(prima.glb),
             "artefact_sha256": hashlib.sha256(open(PRIMA_GLB, "rb").read()).hexdigest(),
             "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
             "clip": clip_a},
            {"id": "wrenna", "rig": rig_identity(wrenna.glb),
             "artefact_sha256": hashlib.sha256(open(WRENNA_GLB, "rb").read()).hexdigest(),
             "placement": {"translation": [float(fA[0] * dist_facing), 0.0, float(fA[2] * dist_facing)],
                           "rotation": [float(x) for x in q_yaw]},
             "clip": clip_b},
        ],
        "contact_sheet": [
            {"name": "prima-r-hand-on-wrenna-l-shoulder",
             "a": {"instance": "prima", "joint": "mixamorig:RightHand", "radius_m": 0.03},
             "b": {"instance": "wrenna", "joint": "mixamorig:LeftArm", "radius_m": 0.07},
             "frames": {"start": 45, "end": 72}, "band_m": {"min": 0.0, "max": 0.05},
             "stiffness": "locked", "waiver": None},
            {"name": "wrenna-r-hand-on-prima-l-upper-arm",
             "a": {"instance": "wrenna", "joint": "mixamorig:RightHand", "radius_m": 0.03},
             "b": {"instance": "prima", "joint": "mixamorig:LeftArm", "radius_m": 0.06},
             "frames": {"start": 45, "end": 72}, "band_m": {"min": 0.0, "max": 0.08},
             "stiffness": "resting", "waiver": None},
            {"name": "prima-l-hand-on-wrenna-r-shoulder",
             "a": {"instance": "prima", "joint": "mixamorig:LeftHand", "radius_m": 0.03},
             "b": {"instance": "wrenna", "joint": "mixamorig:RightArm", "radius_m": 0.07},
             "frames": {"start": 39, "end": 72}, "band_m": {"min": 0.0, "max": 0.10},
             "stiffness": "sliding", "waiver": None},
        ],
        "op_log": [{"seq": 0, "actor": "agent", "session": "lane-ga-author-20261202",
                    "op": "author paired embrace proof scene via author_embrace.py (A3-lite CCD solve)"}],
    }
    json.dump(scene, open(out_scene, "w"), indent=1)
    json.dump(loss, open(out_loss, "w"), indent=1)
    print("wrote", out_scene)
    return 0


if __name__ == "__main__":
    sys.exit(main())
