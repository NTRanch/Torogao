"""Render the verdict pack for a baked test face.

Stills at the fixture's named beats + a full-range clip. The pack
is CONSTRUCTION-class evidence: a procedural test face driven by
the estate-authored synthetic fixture. It proves the adapter
moves the regions the channels name; it is not evidence about
Audio2Face's quality on an anime face (that gate is the Owner's
eye on a real SDK run, separately recorded).

  blender -b <baked.blend> -noaudio --python a2f_render_pack.py -- \
      <out_dir>
"""

import os
import sys

import bpy

BEATS = [
    ("01_neutral_f001", 1),
    ("02_jaw_peak_f014", 14),
    ("03_blink_f029", 29),
    ("04_smile_f075", 75),
    ("05_brow_beat_f084", 84),
    ("06_gaze_end_f090", 90),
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

    # Workbench with studio lighting: deterministic, no light
    # rig to mis-aim, diffuse colours carry the read. This pack
    # is construction-class evidence; shading quality is not
    # the claim.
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


if __name__ == "__main__":
    main()
