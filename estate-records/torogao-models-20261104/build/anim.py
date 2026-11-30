# anim.py — Blender-side animation proof / arc renderer for the Torogao
# cast rigs. Run:
#   blender -b -Y --factory-startup --offline-mode -noaudio \
#     -P anim.py -- <girl_dir> <show.json> <outdir>
# Opens <girl>.blend from girl_dir, applies the show (pose/morph keys,
# outfit plan, set + props), measures posed strain at stage frames,
# renders the PNG sequence to <outdir>/frames/, writes anim_gate.json.
# Silent: no audio anywhere (AUDIO SILENCE RULE).
import bpy
import json
import math
import os
import sys
from mathutils import Vector

argv = sys.argv[sys.argv.index("--") + 1:]
GDIR, SHOWP, OUT = argv[0], argv[1], argv[2]
SHOW = json.load(open(SHOWP))
os.makedirs(os.path.join(OUT, "frames"), exist_ok=True)
import glob as _g
BLEND = sorted(_g.glob(os.path.join(GDIR, "*.blend")))[0]
REC = json.load(open(os.path.join(GDIR, "build_record.json")))
ZS = REC.get("z_scale", 1.0)
RS = REC.get("radial_scale", 1.0)
bpy.ops.wm.open_mainfile(filepath=BLEND)
scene = bpy.context.scene
scene.render.engine = 'BLENDER_EEVEE'
scene.render.resolution_x = 512
scene.render.resolution_y = 640
scene.render.resolution_percentage = 100
scene.render.image_settings.file_format = 'PNG'
scene.frame_start = 0
scene.frame_end = SHOW["frames"] - 1

world = bpy.data.worlds.new("W")
scene.world = world
world.use_nodes = True
world.node_tree.nodes["Background"].inputs[0].default_value = (0.16, 0.15, 0.19, 1)
world.node_tree.nodes["Background"].inputs[1].default_value = 1.0


def mat(name, color, emission=None, estr=0.0, rough=0.85):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*color, 1.0)
    b.inputs["Roughness"].default_value = rough
    if emission is not None:
        b.inputs["Emission Color"].default_value = (*emission, 1.0)
        b.inputs["Emission Strength"].default_value = estr
    return m


MATS = {
    "floor": mat("AFloor", (0.10, 0.09, 0.12)),
    "sheet": mat("ASheet", (0.62, 0.58, 0.62)),
    "blanket": mat("ABlanket", (0.30, 0.16, 0.30)),
    "couch": mat("ACouch", (0.23, 0.12, 0.24)),
    "dark": mat("ADark", (0.05, 0.05, 0.06)),
    "pink": mat("APink", (0.85, 0.30, 0.50), rough=0.4),
    "metal": mat("AMetal", (0.45, 0.45, 0.5), rough=0.35),
    "screen": mat("AScreen", (0.10, 0.02, 0.10), emission=(1.0, 0.15, 0.55), estr=1.6),
    "ring": mat("ARing", (0.2, 0.02, 0.1), emission=(1.0, 0.35, 0.75), estr=2.2),
    "red": mat("ARed", (0.4, 0.02, 0.02), emission=(1.0, 0.05, 0.05), estr=2.5),
    "flame": mat("AFlame", (0.5, 0.2, 0.02), emission=(1.0, 0.55, 0.1), estr=3.0),
    "wax": mat("AWax", (0.85, 0.8, 0.7)),
    "paper": mat("APaper", (0.88, 0.86, 0.8)),
    "glass": mat("AGlass", (0.6, 0.75, 0.8), rough=0.2),
}


def box(name, loc, scale, material):
    bpy.ops.mesh.primitive_cube_add(location=loc)
    ob = bpy.context.object
    ob.name = name
    ob.scale = scale
    if material:
        ob.data.materials.append(MATS[material])
    return ob


def cyl(name, loc, radius, depth, material, rot=(0, 0, 0)):
    bpy.ops.mesh.primitive_cylinder_add(radius=radius, depth=depth,
                                        location=loc, rotation=rot)
    ob = bpy.context.object
    ob.name = name
    if material:
        ob.data.materials.append(MATS[material])
    return ob


def sph(name, loc, scale, material):
    bpy.ops.mesh.primitive_uv_sphere_add(location=loc)
    ob = bpy.context.object
    ob.name = name
    ob.scale = scale
    if material:
        ob.data.materials.append(MATS[material])
    return ob


def torus(name, loc, major, minor, material, rot=(0, 0, 0)):
    bpy.ops.mesh.primitive_torus_add(location=loc, rotation=rot,
                                     major_radius=major, minor_radius=minor)
    ob = bpy.context.object
    ob.name = name
    if material:
        ob.data.materials.append(MATS[material])
    return ob


def vis(ob, toggles):
    """toggles: sorted [(frame, bool visible)] starting at frame 0."""
    for f, v in toggles:
        ob.hide_render = not v
        ob.keyframe_insert("hide_render", frame=f)


# ---------------------------------------------------------------- set
box("Floor", (0, 0.3, -0.02), (4.0, 4.0, 0.02), "floor")
PROPS = SHOW.get("props", [])
if "couch" in PROPS:
    # chaise longue: wide flat base, low raised end — a sprawled body
    # lies along it (the sheet's couch, staged for the full arc)
    box("CouchBase", (0, 0.15, 0.14), (0.85, 1.15, 0.14), "couch")
    box("CouchBack", (0, 1.22, 0.30), (0.85, 0.16, 0.30), "couch")
else:
    box("BedBase", (0, 0.25, 0.13), (0.58, 1.15, 0.13), "sheet")
    box("BedBlanket", (0, -0.25, 0.27), (0.56, 0.62, 0.035), "blanket")
    box("Pillow", (0, 1.02, 0.30), (0.34, 0.22, 0.07), "sheet")
if "screen" in PROPS:
    scr = box("HypnoScreen", (0, 1.30, 1.02), (0.68, 0.02, 0.44), "screen")
    rings = [torus("HypnoRing%d" % i, (0, 1.27, 1.02), r, 0.008, "ring",
                   rot=(math.radians(90), 0, 0)) for i, r in
             enumerate((0.10, 0.19, 0.28))]
    vis(scr, [(0, True), (90, False)])
    for r in rings:
        vis(r, [(0, True), (90, False)])
if "bar" in PROPS:
    bar = cyl("SpreaderBar", (0, -0.46, 0.30), 0.016, 0.62, "metal",
              rot=(0, math.radians(90), 0))
    vis(bar, [(0, False), (90, True), (270, False)])
if "pumps" in PROPS:
    for s, nm in ((1.0, "PumpL"), (-1.0, "PumpR")):
        bpy.ops.mesh.primitive_cone_add(radius1=0.058, radius2=0.012,
                                        depth=0.075,
                                        location=(s * 0.095, -0.17, 1.03),
                                        rotation=(math.radians(-68), 0, 0))
        ob = bpy.context.object
        ob.name = nm
        ob.data.materials.append(MATS["glass"])
        vis(ob, [(0, False), (90, True), (180, False)])
if "candles" in PROPS:
    for i, (x, y) in enumerate(((0.75, 0.9), (-0.75, 0.9), (0.8, -0.5))):
        cyl("Candle%d" % i, (x, y, 0.06), 0.026, 0.12, "wax")
        sph("Flame%d" % i, (x, y, 0.145), (0.012, 0.012, 0.02), "flame")
if "machine" in PROPS:
    box("MachineBase", (0, -0.86, 0.40), (0.17, 0.15, 0.20), "dark")
    arm_o = cyl("MachineArm", (0, -0.68, 0.46), 0.016, 0.34, "metal",
                rot=(math.radians(72), 0, 0))
    tip = sph("MachineTip", (0, -0.545, 0.545), (0.020, 0.020, 0.045), "pink")
    for ob in (arm_o, tip):
        base_loc = list(ob.location)
        for f in range(0, SHOW["frames"], 2):
            if 90 <= f < 180:
                off = 0.035 * math.sin(2 * math.pi * f / 18.0)
            elif 180 <= f < 270:
                off = 0.05 * math.sin(2 * math.pi * f / 11.0)
            else:
                off = 0.0
            ob.location = (base_loc[0], base_loc[1] + off * 0.83,
                           base_loc[2] + off * 0.55)
            ob.keyframe_insert("location", frame=f)
        ob.location = base_loc
if "camera" in PROPS:
    for i, dx in enumerate((-0.16, 0.16, 0.0)):
        cyl("Tripod%d" % i, (dx * 0.7, -1.55 + (0.06 if i == 2 else -0.02), 0.42),
            0.012, 0.85, "dark", rot=(math.radians(12 if i < 2 else -14),
                                      0, math.radians(dx * 40)))
    box("CameraBody", (0, -1.55, 0.92), (0.085, 0.11, 0.06), "dark")
    cyl("CameraLens", (0, -1.47, 0.92), 0.028, 0.07, "dark",
        rot=(math.radians(90), 0, 0))
    sph("RecLight", (0.06, -1.50, 1.0), (0.011, 0.011, 0.011), "red")
    torus("RingLight", (0, -1.62, 1.30), 0.27, 0.012, "ring")
if "cushion" in PROPS:
    cyl("Cushion", (0, -0.28, 0.045), 0.30, 0.09, "blanket")
if "ledger" in PROPS:
    led = box("Ledger", (0.44, 0.30, 0.315), (0.16, 0.011, 0.12), "paper")
    vis(led, [(0, True), (180, False)])
if "toy" in PROPS:
    toy = sph("Toy", (0.06, -0.30, 0.52), (0.021, 0.021, 0.055), "pink")
    toy.rotation_euler = (math.radians(64), 0, 0)
    spots = [(0, (0.06, -0.30, 0.52)), (90, (0.06, -0.335, 0.335)),
             (180, (0.06, -0.30, 0.17)), (270, (0.38, -0.05, 0.315))]
    for f, loc in spots:
        toy.location = loc
        toy.keyframe_insert("location", frame=f)

# ---------------------------------------------------------------- rig
arm = bpy.context.scene.objects["Armature"]

# Body selection contract: the body is the ONE mesh whose shape keys
# carry every morph this show drives. The Fac_* facial set lives only
# on the body mesh; outfit meshes carry fit keys, never the driven
# morphs. Selection is by key content, never by scene order (the old
# last-keyed-mesh-wins loop picked an outfit post-D-1 and died on the
# first morph lookup). Exactly one mesh may qualify: zero or several
# is a build error and fails loud here, by name.
all_morphs = set()
for k in SHOW["keys"]:
    all_morphs |= set(k["morphs"])
outfits = {}
keyed = []
for ob in bpy.context.scene.objects:
    if ob.name.endswith("_Outfit"):
        outfits[1] = ob
    if ob.name.endswith("_OutfitEnd"):
        outfits[2] = ob
    if ob.type == 'MESH' and ob.data.shape_keys:
        keyed.append(ob)
bodies = [ob for ob in keyed
          if all_morphs <= {kb.name for kb in ob.data.shape_keys.key_blocks}]
if len(bodies) != 1:
    raise RuntimeError(
        "anim.py: body selection failed: expected exactly 1 mesh "
        f"carrying all {len(all_morphs)} show morphs, found "
        f"{len(bodies)}: {[ob.name for ob in bodies]}")
body_ob = bodies[0]
print(f"anim.py: body = {body_ob.name} "
      f"({len(all_morphs)} show morphs, {len(keyed)} keyed meshes)")
for (f, idx) in SHOW["outfit_plan"]:
    for k, ob in outfits.items():
        ob.hide_render = (k != idx)
        ob.keyframe_insert("hide_render", frame=f)

kbs = {kb.name: kb for kb in body_ob.data.shape_keys.key_blocks}
bones = set()
for k in SHOW["keys"]:
    bones |= set(k["pose"])
pbs = {}
for bn in bones:
    pb = arm.pose.bones[bn]
    pb.rotation_mode = 'XYZ'
    pbs[bn] = pb
hips = arm.pose.bones["mixamorig:Hips"]
for k in SHOW["keys"]:
    f = k["f"]
    scene.frame_set(f)
    for bn, pb in pbs.items():
        r = k["pose"].get(bn, [0, 0, 0])
        pb.rotation_euler = tuple(math.radians(x) for x in r)
        pb.keyframe_insert("rotation_euler", frame=f)
    hips.location = tuple(k["hips_loc"])
    hips.keyframe_insert("location", frame=f)
    for mn in all_morphs:
        kb = kbs[mn]
        kb.value = k["morphs"].get(mn, 0.0)
        kb.keyframe_insert("value", frame=f)

# ---------------------------------------------------------------- strain
me = body_ob.data
edges = set()
for poly in me.polygons:
    vs = list(poly.vertices)
    for i in range(len(vs)):
        a, b = vs[i], vs[(i + 1) % len(vs)]
        edges.add((min(a, b), max(a, b)))
rest = {}
for (a, b) in edges:
    rest[(a, b)] = (me.vertices[a].co - me.vertices[b].co).length
W_L = Vector((REC["arm_wrist"][0], REC["arm_wrist"][1], REC["arm_wrist"][2])) \
    if "arm_wrist" in REC else Vector((0.276, 0.008, 0.878))
S_L = Vector((0.316, 0.0, 1.398))


def zone_of(a, b):
    va, vb = me.vertices[a].co, me.vertices[b].co
    if 1.435 * ZS <= va.z <= 1.470 * ZS and 1.435 * ZS <= vb.z <= 1.470 * ZS:
        return "neck_weld"
    if (va - W_L).length < 0.05 and (vb - W_L).length < 0.05:
        return "wrist_weld_L"
    if (va - S_L).length < 0.12 and (vb - S_L).length < 0.12:
        return "shoulder_L"
    if 0.80 * ZS <= va.z <= 0.93 * ZS and 0.80 * ZS <= vb.z <= 0.93 * ZS \
            and va.x > 0.04 and vb.x > 0.04:
        return "hip_L"
    return "all"


strain = {}
sample_frames = sorted({min(fr, SHOW["frames"] - 1)
                        for fr in (0, 45, 135, 225, 315, 24, 60, 84)})
for f in sample_frames:
    scene.frame_set(f)
    bpy.context.view_layer.update()
    dg = bpy.context.evaluated_depsgraph_get()
    ev = body_ob.evaluated_get(dg)
    em = ev.to_mesh()
    posed = [Vector(v.co) for v in em.vertices]  # copies: to_mesh_clear frees the sources
    ev.to_mesh_clear()
    per = {}
    worst_e = None
    for (a, b), rl in rest.items():
        if rl <= 0:
            continue
        st = abs((posed[a] - posed[b]).length - rl) / rl
        z = zone_of(a, b)
        for key in (z, "all"):
            if st > per.get(key, 0.0):
                per[key] = round(st, 4)
        if worst_e is None or st > worst_e[0]:
            worst_e = (st, a, b)
    strain[str(f)] = per
    strain[str(f)]["displaced_verts_gt_3m"] = int(sum(
        1 for v in posed if v.length > 3.0))
    strain[str(f)]["vert11"] = [round(c, 3) for c in posed[11]]
    strain[str(f)]["vert35"] = [round(c, 3) for c in posed[35]]
    if worst_e:
        st, a, b = worst_e
        strain[str(f)]["worst_edge"] = {
            "strain": round(st, 3), "verts": [a, b],
            "rest_a": [round(c, 3) for c in me.vertices[a].co],
            "rest_b": [round(c, 3) for c in me.vertices[b].co],
            "rest_len": round(rest[(a, b)], 5)}

# ---------------------------------------------------------------- camera
cam_data = bpy.data.cameras.new("Cam")
cam = bpy.data.objects.new("Cam", cam_data)
scene.collection.objects.link(cam)
scene.camera = cam
cam_data.lens = 52
target = Vector((0, 0.30, 0.62))
cam.location = target + Vector((1.80, -2.90, 0.95))
cam.rotation_euler = (target - cam.location).to_track_quat('-Z', 'Y').to_euler()
sun = bpy.data.objects.new("Sun", bpy.data.lights.new("SunD", 'SUN'))
sun.data.energy = 3.0
sun.rotation_euler = (math.radians(55), 0, math.radians(-25))
scene.collection.objects.link(sun)
fill = bpy.data.objects.new("Fill", bpy.data.lights.new("FillD", 'SUN'))
fill.data.energy = 1.1
fill.rotation_euler = (math.radians(70), 0, math.radians(140))
scene.collection.objects.link(fill)

rendered = 0
for f in range(0 if os.environ.get("ANIM_NO_RENDER") else SHOW["frames"]):
    scene.frame_set(f)
    scene.render.filepath = os.path.join(OUT, "frames", "f_%04d.png" % f)
    bpy.ops.render.render(write_still=True)
    rendered += 1
with open(os.path.join(OUT, "anim_gate.json"), "w") as fh:
    json.dump({"girl": SHOW["girl"], "kind": SHOW["kind"],
               "frames_rendered": rendered, "fps": SHOW["fps"],
               "strain": strain, "stages": SHOW["stages"],
               "outfit_plan": SHOW["outfit_plan"], "props": PROPS},
              fh, indent=1, sort_keys=True)
print("ANIM DONE", rendered, "frames; strain:", strain)
