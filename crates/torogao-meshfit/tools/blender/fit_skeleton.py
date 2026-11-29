"""S2 armature construction — the crate's fit, made a rig.

The crate's S2 (skeleton.rs) computes the fitted joint
positions and residuals; this stage builds the Blender
armature at exactly those positions so downstream Blender
stages (weight transfer, bend battery) have a rig to work on.
The skeleton definition comes from a JSON document the crate
emits — names, parents, fitted positions in glTF coordinates —
never from a table duplicated here.

glTF is Y-up right-handed; Blender is Z-up right-handed. The
conversion used throughout the estate's stages is
(x, y, z)_gltf -> (x, -z, y)_blender.

Usage: --skeleton skeleton.json --out fitted.glb
       --sidecar fit.json
Skeleton JSON: {"joints": [{"name": ..., "parent": <name|null>,
"position": [x, y, z]}, ...]} in canonical order.
"""

import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402
from mathutils import Vector  # noqa: E402

from _stage_common import require, sha256_file, stage_flags, write_sidecar  # noqa: E402

SWITCHES = {"export": {"export_format": "GLB", "export_apply": True, "export_yup": True}}


def to_blender(position):
    x, y, z = position
    return Vector((x, -z, y))


def main():
    flags = stage_flags()
    skeleton_path = require(flags, "skeleton")
    out_path = require(flags, "out")
    sidecar_path = require(flags, "sidecar")

    with open(skeleton_path, encoding="utf-8") as handle:
        skeleton = json.load(handle)
    joints = skeleton["joints"]
    positions = {joint["name"]: to_blender(joint["position"]) for joint in joints}
    children = {}
    for joint in joints:
        children.setdefault(joint["parent"], []).append(joint["name"])

    bpy.ops.wm.read_factory_settings(use_empty=True)
    armature_data = bpy.data.armatures.new("canonical")
    armature = bpy.data.objects.new("canonical", armature_data)
    bpy.context.collection.objects.link(armature)
    bpy.context.view_layer.objects.active = armature
    bpy.ops.object.mode_set(mode="EDIT")
    bones = {}
    for joint in joints:
        bone = armature_data.edit_bones.new(joint["name"])
        head = positions[joint["name"]]
        kids = [name for name in children.get(joint["name"], [])]
        if kids:
            tail = positions[kids[0]]
            if (tail - head).length < 1e-6:
                tail = head + Vector((0.0, 0.0, 0.05))
        elif joint["parent"] is not None:
            direction = head - positions[joint["parent"]]
            if direction.length < 1e-6:
                direction = Vector((0.0, 0.0, 1.0))
            tail = head + direction.normalized() * 0.05
        else:
            tail = head + Vector((0.0, 0.0, 0.05))
        bone.head = head
        bone.tail = tail
        bones[joint["name"]] = bone
    for joint in joints:
        if joint["parent"] is not None:
            bones[joint["name"]].parent = bones[joint["parent"]]
    bpy.ops.object.mode_set(mode="OBJECT")

    bpy.ops.export_scene.gltf(filepath=out_path, **SWITCHES["export"])
    write_sidecar(sidecar_path, {
        "stage": "S2-armature",
        "switches": SWITCHES,
        "joint_count": len(joints),
        "joints": [joint["name"] for joint in joints],
        "input": sha256_file(skeleton_path),
        "output": sha256_file(out_path),
    })


if __name__ == "__main__":
    main()
