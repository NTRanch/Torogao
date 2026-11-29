"""Verdict-pack renders for a crosswalk bake: judged-size face
stills at the source curves' own speech peaks, plus the full
frame sequence for a clip. CONSTRUCTION class evidence - the
estate face under a first-pass crosswalk, not a finished shot.

Framing is measured, not eyeballed: the camera targets the
midpoint between the eye-key and mouth-key displacement
centroids of the target mesh, at a distance derived from the
face-key displacement bounding box, looking along the
horizontal direction from the head centroid to the eye
centroid.

  blender -b <baked.blend> -noaudio --python a2f_crosswalk_render.py -- \
      curves.json <out_dir> [TargetObject]
"""

import json
import math
import os
import sys

import bpy

STILL_W, STILL_H = 800, 1000
CLIP_W, CLIP_H = 480, 600
EYE_EPS = 0.004
FACE_EPS = 0.001


def centroid(points):
    n = len(points)
    return (
        sum(p[0] for p in points) / n,
        sum(p[1] for p in points) / n,
        sum(p[2] for p in points) / n,
    )


def displaced_verts(key_blocks, names, eps):
    basis = key_blocks["Basis"]
    basis_co = [tuple(v.co) for v in basis.data]
    out = set()
    for name in names:
        kb = key_blocks.get(name)
        if kb is None:
            continue
        for i, v in enumerate(kb.data):
            dx = v.co.x - basis_co[i][0]
            dy = v.co.y - basis_co[i][1]
            dz = v.co.z - basis_co[i][2]
            if math.sqrt(dx * dx + dy * dy + dz * dz) > eps:
                out.add(i)
    return [basis_co[i] for i in sorted(out)], basis_co


def beats(doc):
    ch = {c["name"]: c["values"] for c in doc["channels"]}
    frames = int(doc["frame_count"])

    def argmax(vals):
        return max(range(frames), key=lambda i: vals[i]) + 1

    stretch = [(a + b) / 2 for a, b in zip(ch["mouthStretchLeft"], ch["mouthStretchRight"])]
    energy = [
        ch["jawOpen"][i] + ch["mouthPucker"][i] + ch["mouthFunnel"][i] + stretch[i]
        for i in range(frames)
    ]
    quiet = min(range(30, frames), key=lambda i: energy[i]) + 1
    return [
        ("01_first", 1),
        ("02_smile_peak", argmax([(a + b) / 2 for a, b in zip(ch["mouthSmileLeft"], ch["mouthSmileRight"])])),
        ("03_funnel_peak", argmax(ch["mouthFunnel"])),
        ("04_pucker_peak", argmax(ch["mouthPucker"])),
        ("05_jaw_peak", argmax(ch["jawOpen"])),
        ("06_stretch_peak", argmax(stretch)),
        ("07_quietest", quiet),
    ]


def main():
    argv = sys.argv[sys.argv.index("--") + 1:]
    curves_path, out_dir = argv[0], argv[1]
    target_name = argv[2] if len(argv) > 2 else "Wrenna_Body"
    os.makedirs(out_dir, exist_ok=True)
    frames_dir = os.path.join(out_dir, "frames")
    os.makedirs(frames_dir, exist_ok=True)

    with open(curves_path) as fh:
        doc = json.load(fh)

    scene = bpy.context.scene
    target = bpy.data.objects[target_name]
    key_blocks = target.data.shape_keys.key_blocks
    all_fac = [kb.name for kb in key_blocks if kb.name.startswith("Fac_")]

    face_pts, basis_co = displaced_verts(key_blocks, all_fac, FACE_EPS)
    eye_pts, _ = displaced_verts(key_blocks, ["Fac_Eye_Close"], EYE_EPS)
    mouth_pts, _ = displaced_verts(key_blocks, ["Fac_Mth_Open", "Fac_Mth_Aa"], FACE_EPS)
    eye_c = centroid(eye_pts)
    mouth_c = centroid(mouth_pts)
    z_top = max(p[2] for p in basis_co)
    head_pts = [p for p in basis_co if p[2] > z_top - 0.30]
    head_c = centroid(head_pts)

    # Front: horizontal direction head centre -> eye centroid.
    fx, fy = eye_c[0] - head_c[0], eye_c[1] - head_c[1]
    fl = math.sqrt(fx * fx + fy * fy)
    if fl < 1e-6:
        raise RuntimeError("could not derive facing direction from eye centroid")
    front = (fx / fl, fy / fl, 0.0)

    target_pt = (
        eye_c[0] + (mouth_c[0] - eye_c[0]) * 0.35,
        eye_c[1] + (mouth_c[1] - eye_c[1]) * 0.35,
        eye_c[2] + (mouth_c[2] - eye_c[2]) * 0.35,
    )
    face_h = max(p[2] for p in face_pts) - min(p[2] for p in face_pts)
    dist = face_h * 2.6

    cam_data = bpy.data.cameras.new("XwalkCam")
    cam_data.lens = 50
    cam = bpy.data.objects.new("XwalkCam", cam_data)
    cam.location = (
        target_pt[0] + front[0] * dist,
        target_pt[1] + front[1] * dist,
        target_pt[2] + face_h * 0.05,
    )
    scene.collection.objects.link(cam)
    scene.camera = cam
    # Aim the camera: use a track-to constraint on a throwaway empty.
    anchor = bpy.data.objects.new("XwalkAnchor", None)
    anchor.location = target_pt
    scene.collection.objects.link(anchor)
    con = cam.constraints.new(type="TRACK_TO")
    con.target = anchor
    con.track_axis = "TRACK_NEGATIVE_Z"
    con.up_axis = "UP_Y"

    def add_area(name, energy, size, off_right, off_up):
        data = bpy.data.lights.new(name, type="AREA")
        data.energy = energy
        data.shape = "DISK"
        data.size = size
        ob = bpy.data.objects.new(name, data)
        right = (-front[1], front[0], 0.0)
        ob.location = (
            target_pt[0] + front[0] * dist * 0.9 + right[0] * off_right,
            target_pt[1] + front[1] * dist * 0.9 + right[1] * off_right,
            target_pt[2] + off_up,
        )
        scene.collection.objects.link(ob)
        c = ob.constraints.new(type="TRACK_TO")
        c.target = anchor
        c.track_axis = "TRACK_NEGATIVE_Z"
        c.up_axis = "UP_Y"
        return ob

    add_area("XwalkKey", 20.0, 0.30, 0.18, 0.16)
    add_area("XwalkFill", 6.0, 0.30, -0.20, 0.02)

    world = bpy.data.worlds.new("XwalkWorld")
    world.use_nodes = True
    bg = world.node_tree.nodes["Background"]
    bg.inputs[0].default_value = (0.55, 0.58, 0.62, 1.0)
    bg.inputs[1].default_value = 0.3
    scene.world = world

    scene.render.engine = "BLENDER_EEVEE"  # 5.3 enum name (not _NEXT)
    scene.render.image_settings.file_format = "PNG"
    print(
        "ANCHORS "
        + json.dumps(
            {
                "eye_centroid": [round(v, 4) for v in eye_c],
                "mouth_centroid": [round(v, 4) for v in mouth_c],
                "front": [round(v, 3) for v in front],
                "face_height": round(face_h, 4),
                "cam_distance": round(dist, 4),
            }
        )
    )

    scene.render.resolution_x = STILL_W
    scene.render.resolution_y = STILL_H
    for label, frame in beats(doc):
        scene.frame_set(frame)
        scene.render.filepath = os.path.join(out_dir, f"{label}_f{frame:03d}.png")
        bpy.ops.render.render(write_still=True)
        print(f"STILL_OK {label} frame={frame}")

    scene.render.resolution_x = CLIP_W
    scene.render.resolution_y = CLIP_H
    scene.render.filepath = os.path.join(frames_dir, "frame_")
    bpy.ops.render.render(animation=True)
    print("CLIP_FRAMES_OK")


if __name__ == "__main__":
    main()
