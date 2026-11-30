#!/usr/bin/env python3
# D-654 gate (a): census of the GLB + .blend, renders, channel-depth.
# Run: blender -b -Y --factory-startup -noaudio -P gate_blender.py -- <dir>
# <dir> holds vivienne.glb / vivienne.blend / build_record.json; evidence
# (PNGs + gate_blender.json) is written to <dir>/../evidence/.
import bpy
import json
import math
import os
import sys

from mathutils import Vector

argv = sys.argv[sys.argv.index("--") + 1:]
MDir = argv[0]
EV = os.path.join(MDir, "evidence")
os.makedirs(EV, exist_ok=True)
OUT = {}

with open(os.path.join(MDir, "build_record.json")) as f:
    REC = json.load(f)
ZS_ = REC.get("z_scale", 1.0)
RS_ = REC.get("radial_scale", 1.0)


def census_current(tag):
    c = {"objects": {}}
    total_v = 0
    total_f = 0
    for ob in bpy.context.scene.objects:
        if ob.type == 'MESH':
            me = ob.data
            entry = {
                "verts": len(me.vertices),
                "polys": len(me.polygons),
                "materials": [m.name if m else None for m in me.materials],
                "vertex_groups": len(ob.vertex_groups),
                "shape_keys": [],
            }
            if me.shape_keys:
                entry["shape_keys"] = [kb.name for kb in me.shape_keys.key_blocks]
            c["objects"][ob.name] = entry
            total_v += len(me.vertices)
            total_f += len(me.polygons)
        elif ob.type == 'ARMATURE':
            c["objects"][ob.name] = {"bones": len(ob.data.bones),
                                     "bone_names": [b.name for b in ob.data.bones]}
    c["total_verts"] = total_v
    c["total_polys"] = total_f
    OUT[tag] = c
    return c


# ---------------- census: GLB import into an empty scene
bpy.ops.wm.read_factory_settings(use_empty=True)
import glob as _glob
bpy.ops.import_scene.gltf(filepath=sorted(_glob.glob(os.path.join(MDir, "*.glb")))[0])
glb_c = census_current("glb_census")

# ---------------- census: the kept .blend
bpy.ops.wm.open_mainfile(filepath=sorted(_glob.glob(os.path.join(MDir, "*.blend")))[0])
blend_c = census_current("blend_census")

# agreement vs build record
body_glb = None
for name, e in glb_c["objects"].items():
    if "verts" in e and e["verts"] == REC["body"]["verts"]:
        body_glb = e
OUT["agreement"] = {
    "record_body_verts": REC["body"]["verts"],
    "record_body_faces": REC["body"]["faces"],
    "glb_body_match": body_glb is not None,
    "record_bones": REC["bones"],
    "blend_bones": blend_c["objects"].get("Armature", {}).get("bones"),
    "glb_bones": glb_c["objects"].get("Armature", {}).get("bones"),
}

# ---------------- renders + channel depth
scene = bpy.context.scene
scene.render.engine = 'BLENDER_EEVEE'
scene.render.resolution_x = 1024
scene.render.resolution_y = 1280
scene.render.resolution_percentage = 100
scene.render.film_transparent = False
scene.world = bpy.data.worlds.new("W")
scene.world.use_nodes = True
scene.world.node_tree.nodes["Background"].inputs[0].default_value = (0.55, 0.55, 0.6, 1)
scene.world.node_tree.nodes["Background"].inputs[1].default_value = 1.0

cam_data = bpy.data.cameras.new("Cam")
cam = bpy.data.objects.new("Cam", cam_data)
scene.collection.objects.link(cam)
scene.camera = cam
sun_data = bpy.data.lights.new("Sun", 'SUN')
sun_data.energy = 3.0
sun = bpy.data.objects.new("Sun", sun_data)
sun.rotation_euler = (math.radians(55), 0, math.radians(-25))
scene.collection.objects.link(sun)
fill_data = bpy.data.lights.new("Fill", 'SUN')
fill_data.energy = 1.2
fill = bpy.data.objects.new("Fill", fill_data)
fill.rotation_euler = (math.radians(70), 0, math.radians(140))
scene.collection.objects.link(fill)

arm = bpy.context.scene.objects["Armature"]
# Body selection contract (D-1183, the anim.py rule): the body is
# the ONE mesh whose shape keys carry every morph this gate drives
# (the set_morph calls below). The Fac_* facial set lives only on
# the body mesh; outfit/cage meshes carry fit keys, never the driven
# morphs. Selection is by key content, never by scene order -- the
# old last-keyed-mesh-wins loop picked a cage on post-D-1 blends and
# measured channel depth on a face that never moved. Exactly one
# mesh may qualify: zero or several fails loud here, by name.
DRIVEN_MORPHS = {"Fac_Eye_Close", "Fac_Eye_HalfClose",
                 "Fac_Pupil_Heart", "Fac_Mth_Aa"}
_keyed = [ob for ob in bpy.context.scene.objects
          if ob.type == 'MESH' and ob.data.shape_keys]
_bodies = [ob for ob in _keyed
           if DRIVEN_MORPHS <= {kb.name for kb in
                                ob.data.shape_keys.key_blocks}]
if len(_bodies) != 1:
    raise RuntimeError(
        "gate_fleet.py: body selection failed: expected exactly 1 "
        f"mesh carrying all driven morphs {sorted(DRIVEN_MORPHS)}, "
        f"found {len(_bodies)}: {[ob.name for ob in _bodies]} "
        f"(keyed meshes: {[ob.name for ob in _keyed]})")
body_ob = _bodies[0]
print(f"gate_fleet.py: body = {body_ob.name} "
      f"({len(DRIVEN_MORPHS)} driven morphs, "
      f"{len(_keyed)} keyed meshes)")


def point_cam(cam_ob, target, dist, height):
    t = Vector(target)
    cam_ob.location = t + Vector((0.0, -dist, height))
    d = t - cam_ob.location
    cam_ob.rotation_euler = d.to_track_quat('-Z', 'Y').to_euler()


def render(name):
    scene.render.filepath = os.path.join(EV, name)
    bpy.ops.render.render(write_still=True)


def set_morph(name, value):
    for kb in body_ob.data.shape_keys.key_blocks:
        if kb.name == name:
            kb.value = value


def reset_morphs():
    for kb in body_ob.data.shape_keys.key_blocks:
        kb.value = 0.0


# bust framing: face ~0.30 of frame height (D-650 discipline)
point_cam(cam, (0, 0, 1.33 * ZS_), 1.55, 0.05)
cam_data.lens = 58
render("bust_neutral.png")

# measure the head's pixel rows in the neutral bust
import numpy as np  # noqa: E402

img = bpy.data.images.load(os.path.join(EV, "bust_neutral.png"))
w, h = img.size
px = np.empty(w * h * 4, dtype=np.float32)
img.pixels.foreach_get(px)
px = px.reshape(h, w, 4)
# skin-ish rows: use the hair colour band (dark violet) to find head extent
dark = (px[:, :, 0] < 0.35) & (px[:, :, 2] > px[:, :, 0])
rows = np.where(dark.any(axis=1))[0]
if len(rows):
    head_rows = int(rows.max() - rows.min())
    OUT["bust_face_frac_est"] = round(head_rows / h, 3)
bpy.data.images.remove(img)

# full body
point_cam(cam, (0, 0, 0.86 * ZS_), 2.6, 0.06)
cam_data.lens = 50
render("fullbody.png")

# ---------------- channel depth (the V-2 law, made measurable)
point_cam(cam, (0, 0, 1.47 * ZS_), 0.62, 0.10)
cam_data.lens = 62
render("face_neutral.png")
set_morph("Fac_Eye_Close", 1.0)
render("face_blink.png")
reset_morphs()
set_morph("Fac_Eye_HalfClose", 1.0)
set_morph("Fac_Pupil_Heart", 1.0)
set_morph("Fac_Mth_Aa", 0.7)
render("face_threshold.png")
reset_morphs()
# gaze: eye bones yaw
arm.pose.bones["mixamorig:LeftEye"].rotation_mode = 'XYZ'
arm.pose.bones["mixamorig:RightEye"].rotation_mode = 'XYZ'
render("face_gaze_rest.png")
arm.pose.bones["mixamorig:LeftEye"].rotation_euler = (0, 0, 0.30)
arm.pose.bones["mixamorig:RightEye"].rotation_euler = (0, 0, 0.30)
bpy.context.view_layer.update()
render("face_gaze_right.png")
arm.pose.bones["mixamorig:LeftEye"].rotation_euler = (0, 0, 0)
arm.pose.bones["mixamorig:RightEye"].rotation_euler = (0, 0, 0)
bpy.context.view_layer.update()
# head turn
arm.pose.bones["mixamorig:Head"].rotation_mode = 'XYZ'
arm.pose.bones["mixamorig:Head"].rotation_euler = (0, 0, 0.35)
bpy.context.view_layer.update()
render("face_headturn.png")
arm.pose.bones["mixamorig:Head"].rotation_euler = (0, 0, 0)
bpy.context.view_layer.update()


def load_px(name):
    im = bpy.data.images.load(os.path.join(EV, name))
    ww, hh = im.size
    arr = np.empty(ww * hh * 4, dtype=np.float32)
    im.pixels.foreach_get(arr)
    arr = arr.reshape(hh, ww, 4)
    bpy.data.images.remove(im)
    return arr


def analyse():
    """Channel depth measured inside small crops around the PROJECTED
    eye centres (the only region whose content is known). Iris mask is
    relative (blue-dominant), robust to colour-space scaling."""
    from bpy_extras.object_utils import world_to_camera_view
    res = {}
    neu = load_px("face_neutral.png")
    blk = load_px("face_blink.png")
    hh, ww = neu.shape[:2]

    iris_rgb = None
    try:
        import glob as _g2
        sp = json.load(open(sorted(_g2.glob(os.path.join(MDir, "*_spec.json")))[0]))
        iris_rgb = sp["palette"]["Iris"][:3]
    except Exception:
        iris_rgb = None

    def iris_mask(arr):
        r, g, b = arr[:, :, 0], arr[:, :, 1], arr[:, :, 2]
        m = (b > r + 0.08) & (b > g + 0.05) & (b > 0.30)
        if iris_rgb is not None:
            ir, ig, ib = iris_rgb
            dist = np.sqrt((r - ir) ** 2 + (g - ig) ** 2 + (b - ib) ** 2)
            lum = r + g + b
            ilum = ir + ig + ib
            m = m | ((dist < 0.26) & (lum > 0.5 * ilum) & (lum < 1.25 * ilum))
        return m

    crops = []
    for sx in (0.0325, -0.0325):
        ndc = world_to_camera_view(scene, cam, Vector((sx * RS_, -0.054 * RS_, 1.578 * ZS_)))
        cx, cy = int(ndc.x * ww), int(ndc.y * hh)
        crops.append((max(0, cx - 48), min(ww, cx + 48),
                      max(0, cy - 48), min(hh, cy + 48)))
    res["eye_crops"] = crops

    def crop_stats(arr):
        tot = 0
        rows = []
        cols = []
        for (x0, x1, y0, y1) in crops:
            m = iris_mask(arr[y0:y1, x0:x1])
            ys, xs = np.where(m)
            tot += int(m.sum())
            rows.extend((ys + y0).tolist())
            cols.extend((xs + x0).tolist())
        cen = (float(np.mean(cols)), float(np.mean(rows))) if rows else None
        return tot, cen

    n_neu, c_neu = crop_stats(neu)
    n_blk, _ = crop_stats(blk)
    cd = []
    for (x0, x1, y0, y1) in crops:
        d = np.abs(blk[y0:y1, x0:x1, :3].astype(float)
                   - neu[y0:y1, x0:x1, :3].astype(float)).sum(axis=2)
        cd.append(float((d > 0.08).mean()))
    res["blink_crop_diff_frac"] = round(float(np.mean(cd)), 4) if cd else None
    # colour-free blink metric: bright neutral-cool "eye white" area
    # (sclera material is identical for every girl) inside the crops.
    def white_px(arr):
        tot = 0
        for (x0, x1, y0, y1) in crops:
            c = arr[y0:y1, x0:x1]
            lum = c[:, :, :3].mean(axis=2)
            tot += int(((lum > 0.74) & (c[:, :, 2] >= c[:, :, 0] - 0.02)).sum())
        return tot
    w_neu, w_blk = white_px(neu), white_px(blk)
    res["white_px_neutral"] = w_neu
    res["white_px_blink"] = w_blk
    if w_neu > 20:
        res["white_occlusion_ratio"] = round(1.0 - w_blk / w_neu, 4)
    res["iris_px_neutral"] = n_neu
    res["iris_px_blink"] = n_blk
    if n_neu > 20:
        res["iris_occlusion_ratio"] = round(1.0 - n_blk / n_neu, 4)
    # lash-line travel: dark-pixel centroid row within the crops' middle
    def lash_row(arr):
        vals = []
        for (x0, x1, y0, y1) in crops:
            crop = arr[y0:y1, x0:x1]
            dark = (crop[:, :, 0] < 0.30) & (crop[:, :, 1] < 0.30) \
                & (crop[:, :, 2] < 0.38)
            mid = dark[crop.shape[0] // 4: 3 * crop.shape[0] // 4, :]
            ys, _ = np.where(mid)
            if len(ys):
                vals.append(float(ys.mean()) + crop.shape[0] // 4 + y0)
        return float(np.mean(vals)) if vals else None

    ln, lb = lash_row(neu), lash_row(blk)
    res["lash_row_neutral"] = ln
    res["lash_row_blink"] = lb
    if ln is not None and lb is not None:
        res["lash_travel_px"] = round(abs(lb - ln), 2)
    # gaze: iris centroid x shift between rest and yawed
    gr = load_px("face_gaze_rest.png")
    gy = load_px("face_gaze_right.png")
    _, c0 = crop_stats(gr)
    _, c1 = crop_stats(gy)
    if c0 and c1:
        res["gaze_centroid_shift_px"] = round(abs(c1[0] - c0[0]), 2)
    # head turn: face-region pixel difference magnitude
    ht = load_px("face_headturn.png")
    diff = np.abs(ht[:, :, :3] - neu[:, :, :3]).sum(axis=2)
    res["headturn_changed_px_frac"] = round(float((diff > 0.08).mean()), 4)
    return res


OUT["channel_depth"] = analyse()
with open(os.path.join(EV, "gate_blender.json"), "w") as f:
    json.dump(OUT, f, indent=1, sort_keys=True)
print("GATE-BLENDER DONE")
