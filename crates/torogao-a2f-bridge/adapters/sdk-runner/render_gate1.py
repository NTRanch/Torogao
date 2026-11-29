"""Gate 1 verdict pack: stills of the baked test face at the REAL
Audio2Face curve peaks (Mark v2.3, gate1 test sentence), plus a
full-range clip. Construction-class evidence (procedural test face).

  blender -b <baked.blend> -noaudio --python render_gate1.py -- <out_dir>
"""

import os
import sys

import bpy

# Beats measured from gate1/mark_weights.json (Blender frame = json index + 1)
BEATS = [
    ("01_first_f001", 1),
    ("02_smile_peak_f083", 83),
    ("03_quiet_f106", 106),
    ("04_funnel_peak_f189", 189),
    ("05_pucker_peak_f192", 192),
    ("06_jaw_peak_f211", 211),
]


def main():
    argv = sys.argv[sys.argv.index("--") + 1:]
    out_dir = argv[0]
    os.makedirs(out_dir, exist_ok=True)
    scene = bpy.context.scene

    head = bpy.data.objects["A2FTestFace"]
    mat = bpy.data.materials.new("TestSkin")
    mat.diffuse_color = (0.92, 0.76, 0.66, 1.0)
    head.data.materials.append(mat)
    eye_mat = bpy.data.materials.new("EyeWhite")
    eye_mat.diffuse_color = (0.95, 0.95, 0.97, 1.0)
    for name in ("EyeLeftMesh", "EyeRightMesh"):
        bpy.data.objects[name].data.materials.append(eye_mat)

    cam_data = bpy.data.cameras.new("Cam")
    cam = bpy.data.objects.new("Cam", cam_data)
    cam.location = (0.0, -4.4, 0.05)
    cam.rotation_euler = (1.5708, 0.0, 0.0)
    cam_data.lens = 42
    scene.collection.objects.link(cam)
    scene.camera = cam

    light_data = bpy.data.lights.new("Key", type="AREA")
    light_data.energy = 900
    light_data.shape = "DISK"
    light_data.size = 2.0
    light = bpy.data.objects.new("Key", light_data)
    light.location = (1.6, -2.4, 2.0)
    light.rotation_euler = (0.9, 0.0, 0.6)
    scene.collection.objects.link(light)

    scene.render.engine = "BLENDER_WORKBENCH"
    scene.display.shading.light = "STUDIO"
    scene.display.shading.color_type = "VERTEX"
    scene.render.resolution_x = 640
    scene.render.resolution_y = 640
    scene.render.image_settings.file_format = "PNG"

    for label, frame in BEATS:
        scene.frame_set(frame)
        scene.render.filepath = os.path.join(out_dir, label + ".png")
        bpy.ops.render.render(write_still=True)
        print(f"STILL_OK {label}")

    scene.render.filepath = os.path.join(out_dir, "clip_")
    bpy.ops.render.render(animation=True)
    print("CLIP_FRAMES_OK")


main()
