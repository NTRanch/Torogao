#!/usr/bin/env python3
# D-1001 hairline gate: close-up renders (crown + both temples) and a
# ray-cast seam metric for one built girl.
# Run: blender -b -Y --factory-startup --offline-mode -noaudio \
#        -P hairline_gate.py -- <blend> <spec.json> <outdir>
# Writes <outdir>/hairline_crown.png, hairline_temple_l.png,
# hairline_temple_r.png, hairline_metric.json.
# Seam metric: horizontal rays from the front (direction +Y) over a
# grid x in [-0.085, 0.085]*RS, canonical z in [1.590, 1.675]; the
# first-hit object class per ray is recorded. In build 2 the band
# canonical z 1.640..1.646 (fringe top .. cap rim ring 5) showed the
# forehead (Body) first; the D-1001 cut (1.632 -> 1.60) should move
# every band row's first hit to Hair.
import bpy
import json
import math
import os
import sys

from mathutils import Vector

argv = sys.argv[sys.argv.index("--") + 1:]
BLEND, SPECP, OUT = argv[0], argv[1], argv[2]
os.makedirs(OUT, exist_ok=True)
SPEC = json.load(open(SPECP))
ZS = SPEC.get("z_scale", 1.0)
RS = SPEC.get("radial_scale", 1.0)

bpy.ops.wm.open_mainfile(filepath=BLEND)
scene = bpy.context.scene
scene.render.engine = 'BLENDER_EEVEE'
scene.render.resolution_x = 768
scene.render.resolution_y = 768
scene.render.resolution_percentage = 100
scene.render.film_transparent = False
scene.world = bpy.data.worlds.new("W")
scene.world.use_nodes = True
scene.world.node_tree.nodes["Background"].inputs[0].default_value = \
    (0.55, 0.55, 0.6, 1)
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


def point_cam(target, offset):
    t = Vector(target)
    cam.location = t + Vector(offset)
    d = t - cam.location
    cam.rotation_euler = d.to_track_quat('-Z', 'Y').to_euler()


def render(name):
    scene.render.filepath = os.path.join(OUT, name)
    bpy.ops.render.render(write_still=True)


cam_data.lens = 70
# crown / front hairline: straight-on, slightly above
point_cam((0, -0.005 * RS, 1.618 * ZS), (0, -0.30 * RS, 0.085 * ZS))
render("hairline_crown.png")
# temples: three-quarter close views of each front-side hairline
point_cam((-0.056 * RS, -0.018 * RS, 1.606 * ZS),
          (-0.235 * RS, -0.175 * RS, 0.028 * ZS))
render("hairline_temple_l.png")
point_cam((0.056 * RS, -0.018 * RS, 1.606 * ZS),
          (0.235 * RS, -0.175 * RS, 0.028 * ZS))
render("hairline_temple_r.png")

# ---------------- ray-cast seam metric
dg = bpy.context.evaluated_depsgraph_get()
NX, NZ = 85, 86
rows = {}
band = {"hair": 0, "body": 0, "other": 0, "miss": 0}
full = {"hair": 0, "body": 0, "other": 0, "miss": 0}
for iz in range(NZ):
    cz = 1.590 + (1.675 - 1.590) * iz / (NZ - 1)
    z = cz * ZS
    counts = {"hair": 0, "body": 0, "other": 0, "miss": 0}
    for ix in range(NX):
        x = (-0.085 + 0.170 * ix / (NX - 1)) * RS
        hit, _loc, _nrm, _idx, ob, _mat = scene.ray_cast(
            dg, Vector((x, -0.60, z)), Vector((0.0, 1.0, 0.0)))
        if not hit:
            cls = "miss"
        elif "Hair" in ob.name:
            cls = "hair"
        elif "Body" in ob.name:
            cls = "body"
        else:
            cls = "other"
        counts[cls] += 1
        full[cls] += 1
        if 1.636 <= cz <= 1.652:
            band[cls] += 1
    rows["%.3f" % cz] = counts


def skin_frac(c):
    denom = c["hair"] + c["body"] + c["other"]
    return round(c["body"] / denom, 4) if denom else None


metric = {
    "blend": os.path.basename(BLEND),
    "z_scale": ZS,
    "radial_scale": RS,
    "grid": {"nx": NX, "nz": NZ, "x_range_rs": [-0.085, 0.085],
             "canon_z_range": [1.590, 1.675]},
    "band_canon_z": [1.636, 1.652],
    "band_counts": band,
    "band_skin_first_frac": skin_frac(band),
    "full_counts": full,
    "full_skin_first_frac": skin_frac(full),
    "rows": rows,
}
with open(os.path.join(OUT, "hairline_metric.json"), "w") as f:
    json.dump(metric, f, indent=1, sort_keys=True)
print("HAIRLINE DONE band_skin=%s full_skin=%s"
      % (metric["band_skin_first_frac"], metric["full_skin_first_frac"]))
