"""Relight re-render of a crosswalk bake: the SAME baked action,
model and materials under the presenter lighting of record -
the Q5 trial's route-A scene (Blender Eevee, primo) - instead of
the flat verification lighting of a2f_crosswalk_render.py.

Owner ruling 2026-11-29 11:57 PT: "Re-render the same bake
under the presenter lighting for a fair read." The Owner found
the verification pack's face blown-out near-white (flat pale
base colour, no textures - a known property of the unfinished
asset); this render changes ONLY the lighting so the motion can
be read as fairly as the current asset allows. The quality
verdict on the transfer stays deferred until the asset reaches
finished tier (Owner framing, 2026-11-29).

What is reused, exactly:
- Lighting: the Key / Fill / Rim AREA light objects and the
  world "W" appended verbatim from the Q5 route-A scene file
  (scene_q5_route_a.blend, built by the trial's build_a.py:
  Key 320/1.5 at (1.4,-2.0,2.2); Fill 85/2.0 at (-1.8,-1.6,1.4);
  Rim 550/1.2 colour (0.75,0.85,1.0) at (-1.2,1.6,2.6), all
  aimed at (0,0,1.2); world Background (0.02,0.035,0.055)
  strength 1.0). Nothing about them is retuned here.
- Camera: NOT the route-A presenter camera. The pack's measured
  face framing from a2f_crosswalk_render.py is kept verbatim
  (same centroid maths, 50 mm, face-height x 2.6 distance), so
  the stills line up 1:1 with the verification pack and the
  deformation is the only thing being re-read.
- Bake, model, materials, render engine/settings: untouched -
  the baked blend is opened read-only in memory and never saved.

  blender -b <baked.blend> -noaudio --python a2f_crosswalk_relight.py -- \
      curves.json <out_dir> [TargetObject]
"""

import json
import math
import os
import sys

import bpy

ROUTE_A_BLEND = (
    "/home/phaedrus/.local/share/pax/presenter-q5-trial-20261129"
    "/route-a/scene_q5_route_a.blend"
)
STILL_W, STILL_H = 800, 1000
CLIP_W, CLIP_H = 480, 600
EYE_EPS = 0.004
FACE_EPS = 0.001
EXPECTED_BEATS = [
    ("01_first", 1),
    ("02_smile_peak", 207),
    ("03_funnel_peak", 189),
    ("04_pucker_peak", 192),
    ("05_jaw_peak", 211),
    ("06_stretch_peak", 212),
    ("07_quietest", 175),
]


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

    # --- transplant the route-A lighting, verbatim -----------------
    with bpy.data.libraries.load(ROUTE_A_BLEND) as (src, dst):
        dst.objects = ["Key", "Fill", "Rim"]
        dst.worlds = ["W"]
    for name in ("Key", "Fill", "Rim"):
        ob = bpy.data.objects[name]
        if ob.name not in scene.collection.objects:
            scene.collection.objects.link(ob)
    scene.world = bpy.data.worlds["W"]
    rig = {
        name: {
            "energy": bpy.data.objects[name].data.energy,
            "size": bpy.data.objects[name].data.size,
            "color": [round(v, 3) for v in bpy.data.objects[name].data.color],
            "loc": [round(v, 3) for v in bpy.data.objects[name].location],
        }
        for name in ("Key", "Fill", "Rim")
    }
    bg = scene.world.node_tree.nodes["Background"]
    rig["world_bg"] = [round(v, 4) for v in bg.inputs[0].default_value]
    rig["world_strength"] = round(bg.inputs[1].default_value, 3)
    print("LIGHTING " + json.dumps(rig))

    # --- pack face framing, verbatim from a2f_crosswalk_render -----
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
    anchor = bpy.data.objects.new("XwalkAnchor", None)
    anchor.location = target_pt
    scene.collection.objects.link(anchor)
    con = cam.constraints.new(type="TRACK_TO")
    con.target = anchor
    con.track_axis = "TRACK_NEGATIVE_Z"
    con.up_axis = "UP_Y"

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

    beat_list = beats(doc)
    if beat_list != EXPECTED_BEATS:
        raise RuntimeError(f"beats drifted from the verification pack: {beat_list}")

    scene.render.resolution_x = STILL_W
    scene.render.resolution_y = STILL_H
    for label, frame in beat_list:
        scene.frame_set(frame)
        scene.render.filepath = os.path.join(out_dir, f"{label}_f{frame:03d}.png")
        bpy.ops.render.render(write_still=True)
        print(f"STILL_OK {label} frame={frame}")

    scene.render.resolution_x = CLIP_W
    scene.render.resolution_y = CLIP_H
    scene.frame_start = 1
    scene.frame_end = int(doc["frame_count"])
    scene.render.filepath = os.path.join(frames_dir, "frame_")
    bpy.ops.render.render(animation=True)
    print("CLIP_FRAMES_OK")


if __name__ == "__main__":
    main()
