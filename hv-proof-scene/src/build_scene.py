#!/usr/bin/env python3
"""HV proof scene — Blender stage + render (official Blender 5.3 build).

Loads the frozen documents (scene.json, clips, facecurves) and applies
them per frame through a frame_change_pre handler: the documents are
the animation (D-1397); this file is only the stage and the camera.

Usage:
  blender -b --python build_scene.py -- --probe
  blender -b --python build_scene.py -- --frames 10,300,470,700,900,1100,1300,1600
  blender -b --python build_scene.py -- --render 0 1799
"""
import bpy, json, math, sys
from pathlib import Path
from mathutils import Vector, Quaternion

W = Path("/home/phaedrus/.local/share/pax/hv-proof-scene-20261129/wt/hv-proof-scene")
PRIMA_BLEND = "/home/phaedrus/.local/share/pax/prima-finish-20261112/prima-finished.blend"
LUX_BLEND = "/home/phaedrus/.local/share/pax/nsfix-stage/fleet/lux/lux.blend"
ARGS = sys.argv[sys.argv.index("--") + 1:]

scene_doc = json.loads((W / "scene.json").read_text())
FPS = scene_doc["fps"]; FRAMES = scene_doc["frames"]

def load_clip(name):
    d = json.loads((W / f"clips/{name}.clip.json").read_text())
    out = {}
    for ch in d["channels"]:
        out[ch["target"]["name"]] = [(k["frame"], k["value"]) for k in ch["keys"]]
    return out

def load_face(name):
    d = json.loads((W / f"facecurves/{name}.facecurves.json").read_text())
    return {c["name"]: c["values"] for c in d["channels"]}

CLIPS = {"prima": load_clip("prima-body"), "lux": load_clip("lux-body")}
FACES = {"prima": load_face("prima"), "lux": load_face("lux")}

def slerp_keys(keys, f):
    """Clip docs store quaternions as [x,y,z,w]; Blender wants (w,x,y,z).
    Returns Blender order, ready for pose_bone.rotation_quaternion."""
    def bq(v): return Quaternion((v[3], v[0], v[1], v[2]))
    if f <= keys[0][0]: return bq(keys[0][1])
    if f >= keys[-1][0]: return bq(keys[-1][1])
    for i in range(len(keys) - 1):
        f0, v0 = keys[i]; f1, v1 = keys[i + 1]
        if f0 <= f <= f1:
            t = 0.0 if f1 == f0 else (f - f0) / (f1 - f0)
            return bq(v0).slerp(bq(v1), t)
    return bq(keys[-1][1])

# ---------------------------------------------------------------- stage build
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene

def append_char(blend, want):
    with bpy.data.libraries.load(blend) as (src, dst):
        dst.objects = [n for n in src.objects if n in want]
    objs = {}
    for ob in dst.objects:
        if ob is None: continue
        sc.collection.objects.link(ob)
        objs[ob.name.split(".")[0]] = ob
    return objs

prima_objs = append_char(PRIMA_BLEND, ["Prima_Body", "Prima_Hair", "Prima_Outfit",
                                       "Prima_OutfitEnd", "Armature"])
lux_objs = append_char(LUX_BLEND, ["Lux_Body", "Lux_Hair", "Lux_Outfit",
                                   "Lux_OutfitEnd", "Armature"])

def find_rig(objs, body_key):
    body = objs[body_key]
    arm = None
    for mod in body.modifiers:
        if mod.type == "ARMATURE": arm = mod.object
    return arm, body

CHARS = {}
CHARS["prima"] = find_rig(prima_objs, "Prima_Body")
CHARS["lux"] = find_rig(lux_objs, "Lux_Body")
RIG = {}
for key, (arm, body) in CHARS.items():
    place = scene_doc["placement"][key]
    arm.location = place["loc"]
    arm.rotation_euler = (0, 0, math.radians(place["yaw_deg"]))
    for pb in arm.pose.bones:
        pb.rotation_mode = "QUATERNION"
    kb = body.data.shape_keys.key_blocks if body.data.shape_keys else {}
    RIG[key] = {"arm": arm, "body": body, "kb": kb}
    print(f"RIG {key}: arm={arm.name} body={body.name} keys={len(kb)}")

# ---------------------------------------------------------------- the room
def mat(name, rgb, rough=0.95, emit=None, emit_strength=0.0):
    m = bpy.data.materials.new(name); m.use_nodes = True
    bsdf = m.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (*rgb, 1)
    bsdf.inputs["Roughness"].default_value = rough
    if emit:
        bsdf.inputs["Emission Color"].default_value = (*emit, 1)
        bsdf.inputs["Emission Strength"].default_value = emit_strength
    return m

def box(name, loc, scale, material, rot=(0, 0, 0)):
    bpy.ops.mesh.primitive_cube_add(location=loc, rotation=rot)
    ob = bpy.context.active_object; ob.name = name
    ob.scale = scale; bpy.ops.object.transform_apply(scale=True)
    if material: ob.data.materials.append(material)
    return ob

FLOOR_M = mat("Floor", (0.045, 0.038, 0.032))
WALL_M = mat("Wall", (0.018, 0.030, 0.038))
COUCH_M = mat("Couch", (0.016, 0.085, 0.095), 1.0)
RUG_M = mat("Rug", (0.075, 0.028, 0.026), 1.0)
SHADE_M = mat("Shade", (0.2, 0.12, 0.05), 0.8, emit=(1.0, 0.55, 0.25), emit_strength=2.2)
SCREEN_M = mat("Screen", (0.01, 0.03, 0.03), 0.4, emit=(0.10, 0.45, 0.45), emit_strength=0.4)
DARK_M = mat("Dark", (0.02, 0.02, 0.022), 0.9)

box("Floor", (0, 0.6, -0.01), (4.5, 3.4, 0.01), FLOOR_M)
box("BackWall", (0, 1.25, 1.5), (4.5, 0.03, 1.6), WALL_M)
box("Rug", (0, -0.25, 0.004), (1.5, 1.05, 0.004), RUG_M)
COUCH_SEAT_Z = 0.56
box("CouchBase", (0, 0.42, COUCH_SEAT_Z - 0.14), (1.02, 0.44, 0.14), COUCH_M)
box("CouchBack", (0, 0.80, COUCH_SEAT_Z + 0.28), (1.02, 0.10, 0.42), COUCH_M,
    rot=(math.radians(-8), 0, 0))
box("CouchArmL", (-1.06, 0.42, COUCH_SEAT_Z + 0.08), (0.10, 0.44, 0.22), COUCH_M)
box("CouchArmR", (1.06, 0.42, COUCH_SEAT_Z + 0.08), (0.10, 0.44, 0.22), COUCH_M)
box("CushionL", (-0.5, 0.40, COUCH_SEAT_Z + 0.015), (0.48, 0.40, 0.035), COUCH_M)
box("CushionR", (0.5, 0.40, COUCH_SEAT_Z + 0.015), (0.48, 0.40, 0.035), COUCH_M)
bpy.ops.mesh.primitive_cylinder_add(location=(1.35, 0.62, 0.75), radius=0.016, depth=1.5)
pole = bpy.context.active_object; pole.data.materials.append(DARK_M)
bpy.ops.mesh.primitive_cone_add(location=(1.35, 0.62, 1.52), radius1=0.16, radius2=0.10, depth=0.22)
shade = bpy.context.active_object; shade.data.materials.append(SHADE_M)
box("ScreenPanel", (-0.55, 1.21, 1.62), (0.62, 0.012, 0.38), SCREEN_M)
box("SideTable", (1.32, 0.30, 0.26), (0.26, 0.26, 0.26), DARK_M)

def light(name, loc, energy, color, size=1.4, typ="AREA"):
    ld = bpy.data.lights.new(name, typ); ld.energy = energy; ld.color = color
    if typ == "AREA": ld.shape = "DISK"; ld.size = size
    ob = bpy.data.objects.new(name, ld); ob.location = loc
    sc.collection.objects.link(ob)
    ob.rotation_euler = (Vector((0, 0, 1.1)) - Vector(loc)).to_track_quat("-Z", "Y").to_euler()
    return ob

light("Key", (1.7, -1.3, 2.3), 150, (1.0, 0.88, 0.74))
light("Fill", (-2.1, -1.1, 1.7), 45, (0.65, 0.80, 1.0))
light("Rim", (0.4, 1.9, 2.5), 130, (0.75, 0.9, 1.0))
pl = bpy.data.lights.new("LampGlow", "POINT"); pl.energy = 9; pl.color = (1.0, 0.62, 0.3)
plo = bpy.data.objects.new("LampGlow", pl); plo.location = (1.35, 0.55, 1.45)
sc.collection.objects.link(plo)

w = bpy.data.worlds.new("W"); sc.world = w; w.use_nodes = True
w.node_tree.nodes["Background"].inputs[0].default_value = (0.010, 0.017, 0.024, 1)
w.node_tree.nodes["Background"].inputs[1].default_value = 0.3

# pendant (pivot empty + chain + gem)
pivot = bpy.data.objects.new("PendantPivot", None); sc.collection.objects.link(pivot)
bpy.ops.mesh.primitive_cylinder_add(location=(0, 0, -0.17), radius=0.0035, depth=0.34)
chain = bpy.context.active_object; chain.data.materials.append(DARK_M)
bpy.ops.mesh.primitive_ico_sphere_add(location=(0, 0, -0.372), radius=0.024, subdivisions=2)
gem = bpy.context.active_object
GEM_M = mat("Gem", (0.02, 0.10, 0.10), 0.25, emit=(0.15, 0.75, 0.70), emit_strength=1.4)
gem.data.materials.append(GEM_M)
for ob in (chain, gem):
    ob.parent = pivot

# cameras
CAMS = {}
for name, spec in scene_doc["cameras"].items():
    cd = bpy.data.cameras.new(name); cd.lens = spec["lens"]
    if "dof_fstop" in spec:
        cd.dof.use_dof = True; cd.dof.aperture_fstop = spec["dof_fstop"]
    ob = bpy.data.objects.new(f"Cam_{name}", cd); sc.collection.objects.link(ob)
    ob.location = spec["loc"]
    ob.rotation_euler = (Vector(spec["look"]) - Vector(spec["loc"])).to_track_quat("-Z", "Y").to_euler()
    CAMS[name] = ob
sc.camera = CAMS["wide"]

SHOT_OF = {}
for s in scene_doc["shots"]:
    for f in range(s["start"], s["end"]): SHOT_OF[f] = s

# ---------------------------------------------------------------- per-frame apply
def apply_frame(f):
    bf = f  # 0-based document frame
    for key in ("prima", "lux"):
        rig = RIG[key]; arm = rig["arm"]
        for bone, keys in CLIPS[key].items():
            pb = arm.pose.bones.get(bone)
            if pb: pb.rotation_quaternion = slerp_keys(keys, bf)
        kb = rig["kb"]
        for ch_name, values in FACES[key].items():
            if ch_name in kb: kb[ch_name].value = values[bf]
    pa = RIG["prima"]["arm"]
    hips = pa.pose.bones.get("mixamorig:Hips")
    if hips: hips.location = (0.0, -scene_doc["placement"]["prima"]["hips_drop"], 0.0)
    bpy.context.view_layer.update()
    la = RIG["lux"]["arm"]
    hand = la.pose.bones.get("mixamorig:RightHand")
    if hand:
        pivot.location = la.matrix_world @ hand.matrix.translation
    rx, rz = scene_doc["pendant_swing"][bf]
    pivot.rotation_euler = (math.radians(rx), 0, math.radians(rz))
    shot = SHOT_OF.get(bf)
    if shot:
        cam = CAMS[shot["camera"]]
        sc.camera = cam
        spec = scene_doc["cameras"][shot["camera"]]
        if "loc_end" in spec:
            t = (bf - shot["start"]) / max(shot["end"] - shot["start"] - 1, 1)
            t = t * t * (3 - 2 * t)
            cam.location = [a + (b - a) * t for a, b in zip(spec["loc"], spec["loc_end"])]
            cam.rotation_euler = (Vector(spec["look"]) - cam.location).to_track_quat("-Z", "Y").to_euler()
        if shot["camera"] == "insert":
            cam.data.dof.focus_object = gem

def on_frame(scene_, _deps=None):
    apply_frame(scene_.frame_current - 1)

bpy.app.handlers.frame_change_pre.append(on_frame)

sc.render.engine = "BLENDER_EEVEE"
sc.render.resolution_x, sc.render.resolution_y = scene_doc["resolution"]
sc.render.fps = FPS
sc.view_settings.view_transform = "AgX"
sc.view_settings.exposure = -0.35
try: sc.eevee.taa_render_samples = 32
except Exception: pass
sc.render.image_settings.file_format = "PNG"

if "--probe" in ARGS:
    # Positive control: author.py quat_from_euler_xyz vs Blender Euler XYZ.
    # (Function copied verbatim from author.py to avoid importing its main.)
    def qfe(rx, ry, rz):
        qx = (math.sin(rx / 2), 0, 0, math.cos(rx / 2))
        qy = (0, math.sin(ry / 2), 0, math.cos(ry / 2))
        qz = (0, 0, math.sin(rz / 2), math.cos(rz / 2))
        def mul(a, b):
            ax, ay, az, aw = a; bx, by, bz, bw = b
            return (aw * bx + ax * bw + ay * bz - az * by,
                    aw * by - ax * bz + ay * bw + az * bx,
                    aw * bz + ax * by - ay * bx + az * bw,
                    aw * bw - ax * bx - ay * by - az * bz)
        return mul(qz, mul(qy, qx))
    arm = RIG["prima"]["arm"]; pb = arm.pose.bones["mixamorig:Head"]
    from mathutils import Euler
    for deg in ((20, 0, 0), (0, 35, 0), (0, 0, 50), (20, 35, 50), (-88, 0, 2)):
        q = qfe(*[math.radians(a) for a in deg])  # clip order [x,y,z,w]
        pb.rotation_quaternion = (q[3], q[0], q[1], q[2])  # Blender (w,x,y,z)
        bpy.context.view_layer.update()
        rel = pb.bone.matrix_local.to_3x3().inverted() @ pb.matrix.to_3x3()
        want = Euler([math.radians(a) for a in deg], "XYZ").to_matrix()
        err = max(abs(rel[i][j] - want[i][j]) for i in range(3) for j in range(3))
        print(f"QUATCTRL {deg} max_err={err:.6f}")
    sc.frame_set(1); apply_frame(0)
    bpy.context.view_layer.update()
    for key in ("prima", "lux"):
        arm = RIG[key]["arm"]
        for bname in ("mixamorig:Hips", "mixamorig:Head", "mixamorig:LeftFoot",
                      "mixamorig:RightHand", "mixamorig:LeftEye"):
            pb = arm.pose.bones.get(bname)
            if pb:
                wpos = arm.matrix_world @ pb.matrix.translation
                print(f"PROBE {key} {bname} world=({wpos.x:.3f},{wpos.y:.3f},{wpos.z:.3f})")
    print("PROBE pendant pivot:", tuple(round(v, 3) for v in pivot.location))
    sys.exit(0)

if "--frames" in ARGS:
    fl = [int(x) for x in ARGS[ARGS.index("--frames") + 1].split(",")]
    outdir = W / "renders" / "stills"; outdir.mkdir(parents=True, exist_ok=True)
    for f in fl:
        sc.frame_set(f + 1)
        sc.render.filepath = str(outdir / f"f{f:04d}.png")
        bpy.ops.render.render(write_still=True)
        print("STILL", f)
    sys.exit(0)

if "--render" in ARGS:
    a, b = int(ARGS[ARGS.index("--render") + 1]), int(ARGS[ARGS.index("--render") + 2])
    outdir = W / "renders" / "frames"; outdir.mkdir(parents=True, exist_ok=True)
    sc.render.filepath = str(outdir / "f_")
    sc.frame_start, sc.frame_end = a + 1, b + 1
    bpy.ops.render.render(animation=True)
    print("RENDER-DONE", a, b)
    sys.exit(0)
