"""A10.1 bend battery driver — the M3 evidence producer.

Poses the rigged character at the battery angles and renders
every pose at judging size. The renders are the evidence; the
deformation verdict (collapse, candy-wrapper, volume loss) is
read from them under the M3/M6 discipline — this script
measures what is mechanical (applied rotations echoed back,
bounding boxes, surface areas) and never grades its own work.

Battery (torogao A10.1): elbow, knee, shoulder, hip, spine at
the angles below, both sides where the skeleton is bilateral.

Usage: --rig rigged.glb --out-dir battery/ --sidecar m3.json
       [--bone-map map.json]  (canonical -> rig joint name;
       per-character rigs carry their own name space — the
       Phase 2 target set's prefix — so the driver maps the
       battery table onto the rig's names and the sidecar
       records both)
"""

import json
import math
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402
from mathutils import Vector  # noqa: E402

from _stage_common import require, sha256_file, stage_flags, write_sidecar  # noqa: E402

# (bone, axis index 0=X/1=Y/2=Z, degrees) — the battery table.
BATTERY = [
    ("LeftForeArm", 0, 45.0), ("LeftForeArm", 0, 90.0), ("LeftForeArm", 0, 120.0),
    ("RightForeArm", 0, 90.0),
    ("LeftLeg", 0, 45.0), ("LeftLeg", 0, 90.0), ("LeftLeg", 0, 120.0),
    ("RightLeg", 0, 90.0),
    ("LeftArm", 2, 45.0), ("LeftArm", 2, 90.0), ("RightArm", 2, 90.0),
    ("LeftUpLeg", 0, 45.0), ("LeftUpLeg", 0, 90.0), ("RightUpLeg", 0, 90.0),
    ("Spine1", 0, 20.0), ("Spine1", 0, 35.0),
]

RENDER_SIZE = 512


def ensure_camera_and_light():
    if not any(obj.type == "CAMERA" for obj in bpy.data.objects):
        camera_data = bpy.data.cameras.new("battery_camera")
        camera = bpy.data.objects.new("battery_camera", camera_data)
        bpy.context.collection.objects.link(camera)
        camera.location = Vector((0.0, -3.2, 1.1))
        direction = Vector((0.0, 0.0, 0.9)) - camera.location
        camera.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
        bpy.context.scene.camera = camera
    if not any(obj.type == "LIGHT" for obj in bpy.data.objects):
        light_data = bpy.data.lights.new("battery_sun", type="SUN")
        light_data.energy = 3.0
        light = bpy.data.objects.new("battery_sun", light_data)
        bpy.context.collection.objects.link(light)
        light.rotation_euler = (math.radians(50.0), 0.0, math.radians(30.0))


def mesh_stats():
    depsgraph = bpy.context.evaluated_depsgraph_get()
    total_area = 0.0
    mins = [float("inf")] * 3
    maxs = [float("-inf")] * 3
    for obj in bpy.data.objects:
        if obj.type != "MESH":
            continue
        evaluated = obj.evaluated_get(depsgraph)
        mesh = evaluated.to_mesh()
        for polygon in mesh.polygons:
            total_area += polygon.area
        for corner in evaluated.bound_box:
            world = evaluated.matrix_world @ Vector(corner)
            for axis in range(3):
                mins[axis] = min(mins[axis], world[axis])
                maxs[axis] = max(maxs[axis], world[axis])
        evaluated.to_mesh_clear()
    return {"surface_area": total_area, "bbox_min": mins, "bbox_max": maxs}


def main():
    flags = stage_flags()
    rig_path = require(flags, "rig")
    out_dir = require(flags, "out-dir")
    sidecar_path = require(flags, "sidecar")
    bone_map = {}
    if "bone-map" in flags:
        with open(flags["bone-map"], encoding="utf-8") as handle:
            bone_map = json.load(handle)
    os.makedirs(out_dir, exist_ok=True)

    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=rig_path)
    armature = next((obj for obj in bpy.data.objects if obj.type == "ARMATURE"), None)
    if armature is None:
        raise SystemExit("rig carries no armature")

    ensure_camera_and_light()
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_EEVEE_NEXT"
    scene.render.resolution_x = RENDER_SIZE
    scene.render.resolution_y = RENDER_SIZE
    scene.render.image_settings.file_format = "PNG"

    bpy.context.view_layer.objects.active = armature
    bpy.ops.object.mode_set(mode="POSE")
    rest_stats = None
    records = []
    poses = [("rest", None, 0, 0.0)] + [
        (f"{bone}_{int(degrees)}", bone, axis, degrees) for bone, axis, degrees in BATTERY
    ]
    for label, bone_name, axis, degrees in poses:
        for pose_bone in armature.pose.bones:
            pose_bone.rotation_mode = "XYZ"
            pose_bone.rotation_euler = (0.0, 0.0, 0.0)
        rig_bone_name = None
        if bone_name is not None:
            rig_bone_name = bone_map.get(bone_name, bone_name)
            if rig_bone_name not in armature.pose.bones:
                records.append({
                    "pose": label, "bone": bone_name, "rig_bone": rig_bone_name,
                    "status": f"missing bone {rig_bone_name}",
                })
                continue
            rotation = [0.0, 0.0, 0.0]
            rotation[axis] = math.radians(degrees)
            armature.pose.bones[rig_bone_name].rotation_euler = rotation
        bpy.context.view_layer.update()
        stats = mesh_stats()
        if label == "rest":
            rest_stats = stats
        scene.render.filepath = os.path.join(out_dir, f"{label}.png")
        bpy.ops.render.render(write_still=True)
        records.append({
            "pose": label,
            "bone": bone_name,
            "rig_bone": rig_bone_name,
            "degrees": degrees,
            "render": scene.render.filepath,
            "surface_area": stats["surface_area"],
            "area_delta_vs_rest": (
                None if rest_stats is None
                else stats["surface_area"] - rest_stats["surface_area"]
            ),
        })
    bpy.ops.object.mode_set(mode="OBJECT")
    write_sidecar(sidecar_path, {
        "stage": "A10.1-bend-battery",
        "render_size": RENDER_SIZE,
        "poses": records,
        "verdict": "NOT JUDGED HERE — deformation verdicts read the renders (M3/M6)",
        "input": sha256_file(rig_path),
    })
    print(json.dumps({"poses": len(records)}))


if __name__ == "__main__":
    main()
