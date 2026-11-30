#!/usr/bin/env python3
# place_anchors.py — Torogao fleet tool (SIX-GIRL-STANDARD S6.5).
# (Re-)derives the 7 Anchor_Fluid_* empties of one girl from her evaluated
# body at a chosen bust parameter m, per the S6.2 geometric rules — anchors
# are never placed from stored coordinates (S4.4 derivation rule).
#
# Run inside Blender 5.2 headless:
#   blender -b -Y --factory-startup --offline-mode -noaudio \
#       -P place_anchors.py -- <girl_dir> [m] [--dry-run]
# <girl_dir> holds <girl>.blend + <girl>_spec.json + build_record.json.
# Default m = 1.00 (canon). Without --dry-run the .blend is saved with the
# anchors (re)placed; with --dry-run only a JSON report is printed between
# ANCHORS_JSON_BEGIN / ANCHORS_JSON_END markers and nothing is saved.
# Band widths (mouth 0.025*ZS, pelvis 0.012*ZS) reproduce the D-1 audit's
# S6.4 landmark values to <=0.07 mm on all six build-3 rigs.
import json
import math
import os
import sys

import bpy
from mathutils import Matrix, Vector

MOUTH_BAND = 0.025   # x ZS, half-width around spec face.mouth_z
PELVIS_BAND = 0.012  # x ZS, half-width around 0.86*ZS

ANCHOR_DEFS = [
    ("Anchor_Fluid_Nipple.L", "mixamorig:Spine2"),
    ("Anchor_Fluid_Nipple.R", "mixamorig:Spine2"),
    ("Anchor_Fluid_Mouth", "mixamorig:Head"),
    ("Anchor_Fluid_Chest", "mixamorig:Spine2"),
    ("Anchor_Fluid_Pelvis", "mixamorig:Hips"),
    ("Anchor_Fluid_Hand.L", "mixamorig:LeftHand"),
    ("Anchor_Fluid_Hand.R", "mixamorig:RightHand"),
]


def compute_anchor_points(positions, spec_raw, ZS, RS, arm):
    bust = spec_raw["bust"]
    mu, sig = bust["z"] * ZS, bust["sigma"] * ZS
    mz = spec_raw["face"]["mouth_z"] * ZS

    def front(pred):
        cand = [p for p in positions if pred(p)]
        return min(cand, key=lambda p: p.y)

    # Centreline guard (see nsfix run record): exclude |x| <= 0.005*RS or
    # the .R anchor seats on the front-centre ring vert (x a hair < 0).
    nip_l = front(lambda p: abs(p.z - mu) <= sig and p.x > 0.005 * RS)
    nip_r = front(lambda p: abs(p.z - mu) <= sig and p.x < -0.005 * RS)
    mouth = front(lambda p: abs(p.x) <= 0.02 * RS
                  and abs(p.z - mz) <= MOUTH_BAND * ZS)
    chest = front(lambda p: abs(p.x) <= 0.01 * RS and abs(p.z - mu) <= sig)
    pelvis = front(lambda p: abs(p.x) <= 0.03 * RS
                   and abs(p.z - 0.86 * ZS) <= PELVIS_BAND * ZS)
    out = {
        "Anchor_Fluid_Nipple.L": nip_l + Vector((0.0, -0.002, 0.0)),
        "Anchor_Fluid_Nipple.R": nip_r + Vector((0.0, -0.002, 0.0)),
        "Anchor_Fluid_Mouth": mouth + Vector((0.0, -0.002, 0.0)),
        "Anchor_Fluid_Chest": Vector(chest),
        "Anchor_Fluid_Pelvis": pelvis + Vector((0.0, -0.002, 0.0)),
    }
    for name, bone in (("Anchor_Fluid_Hand.L", "mixamorig:LeftHand"),
                       ("Anchor_Fluid_Hand.R", "mixamorig:RightHand")):
        out[name] = arm.matrix_world @ arm.data.bones[bone].head_local
    return out


def evaluated_body_positions(body):
    deps = bpy.context.evaluated_depsgraph_get()
    ev = body.evaluated_get(deps)
    me = ev.to_mesh()
    pos = [ev.matrix_world @ v.co for v in me.vertices]
    ev.to_mesh_clear()
    return pos


def main():
    argv = sys.argv[sys.argv.index("--") + 1:]
    girl_dir = argv[0]
    m = float(argv[1]) if len(argv) > 1 and not argv[1].startswith("--") else 1.0
    dry = "--dry-run" in argv
    import glob as _g
    blend = sorted(_g.glob(os.path.join(girl_dir, "*.blend")))
    blend = [b for b in blend if "build3" not in b and "hairline" not in b][0]
    spec = json.load(open(sorted(_g.glob(os.path.join(girl_dir, "*_spec.json")))[0]))
    rec = json.load(open(os.path.join(girl_dir, "build_record.json")))
    ZS, RS = rec["z_scale"], rec["radial_scale"]
    bpy.ops.wm.open_mainfile(filepath=blend)
    bodies = []
    arm = None
    for ob in bpy.context.scene.objects:
        if ob.type == "MESH" and ob.data.shape_keys and \
                "Fac_Eye_Close" in ob.data.shape_keys.key_blocks:
            bodies.append(ob)
        if ob.type == "ARMATURE":
            arm = ob
    # Uniqueness hardening (D-1183): the Fac_Eye_Close predicate is
    # a singleton only by rig invariant (the facial set lives on
    # the body alone). Enforce it instead of assuming it -- a
    # second qualifying mesh is a build error, never a silent
    # last-wins pick.
    if len(bodies) != 1:
        raise RuntimeError(
            "place_anchors.py: body selection failed: expected "
            "exactly 1 mesh carrying Fac_Eye_Close, found "
            f"{len(bodies)}: {[ob.name for ob in bodies]}")
    body = bodies[0]
    kb = body.data.shape_keys.key_blocks.get("Body_Bust_Size")
    if kb is None:
        print("ERROR: Body_Bust_Size key missing — run the S4 fix first")
        sys.exit(2)
    kb.value = 2.0 * (m - 1.0)
    bpy.context.view_layer.update()
    pos = evaluated_body_positions(body)
    points = compute_anchor_points(pos, spec, ZS, RS, arm)
    report = {"girl_dir": girl_dir, "m": m, "dry_run": dry, "anchors": {}}
    for name, bone_name in ANCHOR_DEFS:
        pt = points[name]
        ob = bpy.context.scene.objects.get(name)
        if ob is None:
            ob = bpy.data.objects.new(name, None)
            bpy.context.collection.objects.link(ob)
        ob.empty_display_type = "PLAIN_AXES"
        ob.empty_display_size = 0.02
        ob.parent = arm
        ob.parent_type = "BONE"
        ob.parent_bone = bone_name
        # Bone-parent child space originates at the bone TAIL (Blender
        # convention): assign matrix_world after parenting; exact.
        ob.matrix_parent_inverse = Matrix.Identity(4)
        ob.matrix_world = Matrix.Translation(pt)
        report["anchors"][name] = [round(c, 5) for c in pt]
    bpy.context.view_layer.update()
    for name, _b in ANCHOR_DEFS:
        got = bpy.context.scene.objects[name].matrix_world.translation
        want = Vector(report["anchors"][name])
        report["anchors"][name + " |err_mm"] = round(1000.0 * (got - want).length, 4)
    print("ANCHORS_JSON_BEGIN")
    print(json.dumps(report, indent=1, sort_keys=True))
    print("ANCHORS_JSON_END")
    if not dry:
        bpy.ops.wm.save_as_mainfile(filepath=blend)
        print("ANCHORS_SAVED", blend)
    else:
        print("ANCHORS_DRY_RUN (not saved)")


main()
