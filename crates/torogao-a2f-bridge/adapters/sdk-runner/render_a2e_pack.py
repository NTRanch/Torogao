"""Gate 1 A2E verdict pack: stills of the baked test face at the
Audio2Emotion-fed Audio2Face curve peaks (Mark v2.3 + A2E v2.2,
gate1 test sentence). Construction-class evidence (procedural
test face). Beats measured from gate1-a2e/mark_weights_a2e.json
(Blender frame = json index + 1): browDown peak f185 and blink
peak f187 are the beats the emotion vector adds - the
zero-emotion Gate 1 capture has no such peaks (brow range
0.027, blink peak 0.030).

  blender -b <baked.blend> -noaudio --python render_a2e_pack.py -- <out_dir>
"""

import os
import sys

import bpy

# Beats measured from gate1/mark_weights.json (Blender frame = json index + 1)
BEATS = [
    ("01_first_f001", 1),
    ("02_quiet_f175", 175),
    ("03_brow_peak_f185", 185),
    ("04_blink_peak_f187", 187),
    ("05_funnel_peak_f189", 189),
    ("06_pucker_peak_f192", 192),
    ("07_jaw_peak_f211", 211),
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



main()
